use super::*;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
use tokio::sync::{broadcast, watch};

/// Only launch and retirement are exclusive. In particular a long observation
/// or terminal read must never keep the user from answering or cancelling.
#[derive(Default)]
pub(crate) struct Holder {
    lifecycle: Mutex<()>,
    current: Mutex<Option<Arc<Running>>>,
    starting: AtomicBool,
}

#[derive(Default)]
struct Projection {
    manual: manual::Snapshot,
    entries: VecDeque<(u64, usize, AnalystLifecycleEvent)>,
    bytes: usize,
}

impl Projection {
    fn push(&mut self, sequence: u64, event: AnalystLifecycleEvent) {
        self.manual.project(&event);
        let size = serde_json::to_vec(&event).map_or(0, |bytes| bytes.len());
        self.bytes += size;
        self.entries.push_back((sequence, size, event));
        while self.entries.len() > 1 && (self.entries.len() > 256 || self.bytes > 4 * 1024 * 1024) {
            if let Some((_, bytes, _)) = self.entries.pop_front() {
                self.bytes -= bytes;
            }
        }
    }
}

struct Running {
    analyst: Arc<CodexVoiceAnalyst>,
    expiry: expiry::Expiries,
    writer: history::Writer,
    terminal: terminal::Terminal,
    info: HeldLaunch,
    workdir: PathBuf,
    disconnected: AtomicBool,
    waits: Mutex<HashMap<String, GroupWaitDeadline>>,
    events: Mutex<Projection>,
    tail: watch::Sender<u64>,
    reader: tokio::task::JoinHandle<()>,
    retiring: AtomicBool,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Holder {
    fn session(&self) -> Option<Arc<Running>> {
        self.current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    pub(crate) fn generation(&self) -> Option<String> {
        if self.starting.load(Ordering::Acquire) {
            return Some("starting".into());
        }
        self.session().map(|r| r.analyst.generation().into())
    }
    pub(crate) fn detach(&self) {
        if let Some(r) = self.session() {
            r.terminal.detach_all();
            r.analyst.revoke_group_terminal();
        }
    }
    pub(crate) fn stop(&self) -> io::Result<()> {
        if self.stop_matching(None, false).map_err(io::Error::other)? == Value::Bool(true) {
            tracing::warn!("Chet stopped with unconfirmed history");
        }
        Ok(())
    }
    fn stop_matching(&self, generation: Option<&str>, interrupt: bool) -> Result<Value> {
        let _gate = self.lifecycle.lock().map_err(|_| OwnerUnavailable)?;
        let Some(current) = self.session() else {
            if generation.is_some() {
                return Err(OwnerUnavailable.into());
            }
            return Ok(Value::Null);
        };
        if generation.is_some_and(|g| g != current.analyst.generation()) {
            return Err(OwnerUnavailable.into());
        }
        codex_voice_analyst::managed_runtime().block_on(current.stop(interrupt))?;
        self.current.lock().map_err(|_| OwnerUnavailable)?.take();
        Ok(json!(current.writer.failed() || current.expiry.failed()))
    }

    pub(crate) fn execute(&self, home: &HomeLayout, command: Value) -> io::Result<Value> {
        let launch = is_launch(&command);
        Ok(match self.run(home, command) {
            Ok(value) => json!({"value":value}),
            Err(e) if e.is::<OwnerUnavailable>() => json!({"failure":"owner_unavailable"}),
            Err(e) => match ProgramProblem::from_error(&e).filter(|_| launch) {
                Some(problem) => json!(problem),
                None => json!({"failure":error_code(&e)}),
            },
        })
    }
    fn run(&self, home: &HomeLayout, mut command: Value) -> Result<Value> {
        let runtime = codex_voice_analyst::managed_runtime();
        if is_launch(&command) {
            let _gate = self.lifecycle.lock().map_err(|_| OwnerUnavailable)?;
            if self.session().is_some() {
                return Err(OwnerUnavailable.into());
            }
            let launch: Launch = serde_json::from_value(command["launch"].take())?;
            self.starting.store(true, Ordering::Release);
            let home = home.clone();
            let task =
                codex_voice_analyst::spawn_launch(
                    async move { Running::launch(&home, launch).await },
                );
            let result = runtime
                .block_on(task)
                .unwrap_or_else(|error| Err(anyhow::anyhow!("Chet launch task failed: {error}")));
            if let Ok(session) = &result {
                *self.current.lock().map_err(|_| OwnerUnavailable)? = Some(session.clone());
            }
            self.starting.store(false, Ordering::Release);
            return serde_json::to_value(result?.description()).map_err(Into::into);
        }
        match serde_json::from_value(command)? {
            Request::Discover => {
                let _gate = self.lifecycle.lock().map_err(|_| OwnerUnavailable)?;
                let Some(current) = self.session() else {
                    return Ok(Value::Null);
                };
                // A daemon restart revokes all invitations. Re-register the live
                // instance before the user can explicitly invite it again.
                if !current.disconnected.load(Ordering::Acquire)
                    && !current.retiring.load(Ordering::Acquire)
                {
                    runtime.block_on(current.analyst.renew_lease(home));
                }
                Ok(serde_json::to_value(current.description())?)
            }
            Request::Control {
                generation,
                action: Action::Stop { interrupt },
            } => self.stop_matching(Some(&generation), interrupt),
            Request::Control { generation, action } => {
                let live = self
                    .session()
                    .filter(|s| s.analyst.generation() == generation)
                    .context(OwnerUnavailable)?;
                runtime.block_on(live.control(action))
            }
            Request::Launch { .. } | Request::Identity { .. } => bail!("missing prepared launch"),
        }
    }
}

impl Running {
    async fn launch(home: &HomeLayout, launch: Launch) -> Result<Arc<Self>> {
        let Launch { config, host, info } = launch;
        let workdir = config.workdir.clone();
        let analyst = Arc::new(CodexVoiceAnalyst::launch_local(home, config, host).await?);
        let writer = history::Writer::start(home, &analyst);
        let mut events = writer.subscribe();
        let session = Arc::new_cyclic(|weak: &std::sync::Weak<Self>| {
            let source = weak.clone();
            let reader = tokio::spawn(async move {
                loop {
                    let event = match events.recv().await {
                        Ok(event) => event,
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            AnalystLifecycleEvent::NeedsAttention {
                                code: "analyst_event_gap",
                            }
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    };
                    let Some(r) = source.upgrade() else { break };
                    if matches!(
                        event,
                        AnalystLifecycleEvent::Disconnected
                            | AnalystLifecycleEvent::NeedsAttention {
                                code: "analyst_event_gap"
                            }
                    ) {
                        r.disconnected.store(true, Ordering::Release);
                        r.analyst.revoke_group_terminal();
                    }
                    let sequence = *r.tail.borrow() + 1;
                    let mut log = r
                        .events
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    log.push(sequence, event);
                    r.tail.send_replace(sequence);
                }
            });
            Self {
                analyst,
                expiry: expiry::Expiries::new(home),
                writer,
                info,
                workdir,
                disconnected: AtomicBool::new(false),
                reader,
                events: Mutex::default(),
                tail: watch::channel(0).0,
                terminal: Default::default(),
                waits: Mutex::default(),
                retiring: AtomicBool::new(false),
            }
        });
        Ok(session)
    }

    fn state(&self) -> State {
        let mut in_flight = self.analyst.try_in_flight();
        if let Some((_, working)) = &mut in_flight {
            working.extend(self.writer.settling());
            working.sort_unstable();
            working.dedup();
        }
        State {
            permissions: self.analyst.permissions(),
            queued: self.analyst.queued_inputs(),
            in_flight,
            lost: self.analyst.opencode_connection_lost(),
            disconnected: self.disconnected.load(Ordering::Acquire)
                || self.retiring.load(Ordering::Acquire),
            voice: self.writer.voice_map(),
            failed: self.writer.failed() || self.expiry.failed(),
            materialized: self.writer.materialized(),
            resumable: self.analyst.resumable(),
        }
    }
    fn description(&self) -> Description {
        // The projection and its cursor form one observation. A turn finishing
        // here must be in the snapshot or in the next page of events.
        let (manual, cursor) = {
            let log = self
                .events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (log.manual.clone(), *self.tail.borrow())
        };
        Description {
            manual,
            generation: self.analyst.generation().into(),
            thread_id: self.analyst.thread_id().into(),
            launch: self.info.clone(),
            tui_ready: self.analyst.tui_ready(),
            structured: self.analyst.structured_only(),
            checks_claude_input: self.info.runtime == ActorRuntime::Claude,
            cursor,
            state: self.state(),
        }
    }

    async fn observe(&self, after: u64) -> Result<Value> {
        let mut tail = self.tail.subscribe();
        if *tail.borrow_and_update() <= after {
            let _ = tokio::time::timeout(Duration::from_millis(800), tail.changed()).await;
        }
        let (mut cursor, mut events) = (after, Vec::new());
        {
            let log = self.events.lock().map_err(|_| OwnerUnavailable)?;
            if log
                .entries
                .front()
                .is_some_and(|(s, _, _)| *s > after.saturating_add(1))
            {
                events.push(AnalystLifecycleEvent::NeedsAttention {
                    code: "analyst_event_gap",
                });
            }
            let mut bytes = 0;
            for (seq, size, event) in log.entries.iter().filter(|(seq, _, _)| *seq > after) {
                bytes += *size;
                if bytes > 1024 * 1024 && cursor > after {
                    break;
                }
                events.push(event.clone());
                cursor = *seq;
            }
        }
        Ok(serde_json::to_value(Observation {
            state: self.state(),
            events,
            cursor,
            input_ready: None,
        })?)
    }

    async fn retire(&self) -> Result<()> {
        self.analyst
            .begin_retirement(|| {
                self.retiring.store(true, Ordering::Release);
                self.terminal.detach_all();
                Ok::<_, anyhow::Error>(())
            })
            .await
    }
    async fn stop(&self, interrupt: bool) -> Result<()> {
        self.retire().await?;
        self.expiry.finish().await?;
        let protocol = self.analyst.finish_retirement().await;
        let terminal = self.terminal.stop(&self.analyst, interrupt).await;
        protocol?;
        terminal?;
        self.writer.finish().await?;
        Ok(())
    }

    async fn control(&self, action: Action) -> Result<Value> {
        let a = &self.analyst;
        let generation = a.generation();
        if (self.retiring.load(Ordering::Acquire) || self.disconnected.load(Ordering::Acquire))
            && !matches!(
                action,
                Action::Observe { .. }
                    | Action::Busy { .. }
                    | Action::InFlight { .. }
                    | Action::Admitted { .. }
                    | Action::Retire
                    | Action::Expired { .. }
                    | Action::SettleWait { .. }
                    | Action::Detach
            )
        {
            return Err(OwnerUnavailable.into());
        }
        match action {
            Action::Observe {
                after,
                before_input: false,
            } => return self.observe(after).await,
            Action::Observe {
                after,
                before_input: true,
            } => {
                let ready = a.ready_for_chet_input().await;
                return Ok(serde_json::to_value(Observation {
                    state: self.state(),
                    events: Vec::new(),
                    cursor: after,
                    input_ready: Some(ready),
                })?);
            }
            Action::Permission { id, allow } => {
                a.respond_permission(generation, &id, allow).await?
            }
            Action::Interaction { id, reply } => {
                a.respond_interaction(generation, &id, reply).await?
            }
            Action::Manual {
                id,
                text,
                call_generation,
                input,
            } => {
                anyhow::ensure!(
                    a.structured_only() && id.starts_with("manual-input:"),
                    "Expected a manual Chet investigation"
                );
                let fresh = self
                    .events
                    .lock()
                    .map_err(|_| OwnerUnavailable)?
                    .manual
                    .register(&id, &text, call_generation.as_deref())?;
                let result = if fresh && a.input_was_admitted(&id).await {
                    Err(anyhow::anyhow!("Manual input was already admitted"))
                } else {
                    a.submit_input(&id, &input).await
                };
                if fresh && result.is_err() {
                    self.events
                        .lock()
                        .map_err(|_| OwnerUnavailable)?
                        .manual
                        .remove(&id);
                }
                return Ok(serde_json::to_value(result?)?);
            }
            Action::Submit {
                id,
                text,
                origin,
                wait,
            } => {
                let epoch = self.terminal.epoch();
                let admission = if let Some((group_id, deadline)) = wait {
                    let wait = self
                        .waits
                        .lock()
                        .map_err(|_| OwnerUnavailable)?
                        .remove(&id)
                        .unwrap_or_else(|| deadline.deadline());
                    if self.info.runtime == ActorRuntime::Opencode {
                        self.expiry.submit(a, &id, &group_id, &text, &wait).await?
                    } else {
                        a.submit_group_input_until(&id, &text, &wait).await?
                    }
                } else {
                    a.admit_input(&id, &text, origin).await?
                };
                if let crate::ops::codex_voice_lifecycle::VoiceDelegationAdmission::NativeInput {
                    delegation_id,
                    text,
                } = &admission
                {
                    self.terminal
                        .reserve_pending(a, epoch, delegation_id, text)
                        .await?;
                }
                return Ok(serde_json::to_value(admission)?);
            }
            Action::RecordVoice { key, delegation } => {
                self.writer.record_voice(key, delegation).await?
            }
            Action::ObserveWait { id, wait } => {
                if self.info.runtime != ActorRuntime::Opencode {
                    return Ok(json!(false));
                }
                let wait = self
                    .waits
                    .lock()
                    .map_err(|_| OwnerUnavailable)?
                    .entry(id)
                    .or_insert_with(|| wait.deadline())
                    .clone();
                a.observe_group_wait(&wait).await;
                return Ok(json!(wait.expired()));
            }
            Action::Expired { id } => {
                let observed = self
                    .waits
                    .lock()
                    .map_err(|_| OwnerUnavailable)?
                    .get(&id)
                    .is_some_and(GroupWaitDeadline::expired);
                return Ok(json!(observed || a.group_wait_expired(&id).await));
            }
            Action::SettleWait { id, expired } => {
                self.waits.lock().map_err(|_| OwnerUnavailable)?.remove(&id);
                if expired {
                    a.confirm_group_wait_expiry(&id).await
                } else {
                    a.release_group_wait_unconfirmed(&id).await
                }
            }
            Action::InFlight { id } => {
                return Ok(json!(
                    self.state()
                        .in_flight
                        .is_none_or(|(q, w)| q.iter().chain(&w).any(|i| i == &id))
                ));
            }
            Action::Admitted { id } => return Ok(json!(a.input_was_admitted(&id).await)),
            Action::RejectNative { id } => {
                return Ok(json!(self.terminal.reject_pending(a, &id).await?));
            }
            Action::Busy { replacement } => {
                return Ok(json!(if replacement {
                    a.is_busy_for_replacement().await
                } else {
                    a.is_busy().await
                }));
            }
            Action::TerminalAllowed => return Ok(json!(a.terminal_input_allowed().await)),
            Action::Terminal(command) => {
                return self
                    .terminal
                    .execute(a, &self.workdir, self.info.runtime, command)
                    .await;
            }
            Action::Cancel => return Ok(json!(a.cancel_current().await?)),
            Action::Retire => self.retire().await?,
            Action::Detach => self.terminal.detach_all(),
            Action::Stop { .. } => unreachable!("retirement is serialized at the holder"),
        }
        Ok(Value::Null)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Grok exits with the thread that started it, and request threads end
    /// after a few idle seconds.
    #[test]
    fn a_launch_starts_programs_from_the_managed_runtimes_threads() {
        let temp = tempfile::tempdir().expect("tempdir");
        // A launch needs the CCCC program, which only the environment can give a test.
        if std::env::var_os("CCCC_LAUNCHER_PATH").is_none() {
            let launcher = temp.path().join("cccc");
            std::fs::write(&launcher, "").expect("launcher");
            let test = "session_owner::chet::resource::tests::a_launch_starts_programs_from_the_managed_runtimes_threads";
            let status = std::process::Command::new(std::env::current_exe().expect("test program"))
                .args(["--exact", test, "--nocapture"])
                .env("CCCC_LAUNCHER_PATH", launcher)
                .status()
                .expect("child test");
            assert!(status.success());
            return;
        }
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let started_by = temp.path().join("started-by");
        let program = temp.path().join("codex");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nfor task in /proc/$PPID/task/*; do\n  case \" $(cat \"$task/children\") \" in\n    *\" $$ \"*) cat \"$task/comm\" > '{}' ;;\n  esac\ndone\nexit 1\n",
                started_by.display()
            ),
        )
        .expect("program");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let launch = json!({"op":"launch","launch":Launch {
            config: LaunchConfig {
                workdir: temp.path().into(),
                runtime: ActorRuntime::Codex,
                runtime_mode: Default::default(),
                command: vec![program.to_string_lossy().into_owned()],
                environment: BTreeMap::new(),
                resume_thread_id: None,
                grok_resume_workspace_path: None,
            },
            host: cccc_runtime::unicode_environment().collect(),
            info: HeldLaunch {
                runtime: ActorRuntime::Codex,
                mode: Default::default(),
                fingerprint: [0; 32],
                linked: false,
                grok_workspace: None,
                identity: String::new(),
                attempt: Uuid::new_v4(),
            },
        }});
        let result = Holder::default().execute(&home, launch).expect("reply");
        assert!(result.get("failure").is_some(), "{result}");
        let thread = std::fs::read_to_string(&started_by).expect("the program ran");
        // The kernel keeps 15 characters of "cccc-managed-agent".
        assert_eq!(thread.trim(), "cccc-managed-ag");
    }
}
