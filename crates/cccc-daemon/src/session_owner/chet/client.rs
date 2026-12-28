//! A single Web attachment to a daemon-owned Chet generation. Only the
//! observation loop reconnects. A lost command reply never resends work.
use super::*;
use cccc_client::DaemonClient;
use serde::de::DeserializeOwned;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::broadcast;

pub(crate) struct Remote {
    home: HomeLayout,
    pub info: Description,
    state: Mutex<State>,
    interrupt: AtomicBool,
    gone: AtomicBool,
    events: broadcast::Sender<AnalystLifecycleEvent>,
    observer: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        if let Some(task) = self
            .observer
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            task.abort()
        }
    }
}

#[derive(Debug)]
pub struct OwnerUnavailable;
impl std::fmt::Display for OwnerUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Chet's session owner could not be confirmed")
    }
}
impl std::error::Error for OwnerUnavailable {}

#[derive(Debug)]
pub enum LaunchRejection {
    SettingsChanged,
    SettingsUnavailable,
    UntrustedWorkspace(std::path::PathBuf),
}
impl std::fmt::Display for LaunchRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::SettingsChanged => "Chet's launch settings changed",
            Self::SettingsUnavailable => "Chet's launch settings are unavailable",
            Self::UntrustedWorkspace(_) => "Claude Code has not trusted this workspace",
        })
    }
}
impl std::error::Error for LaunchRejection {}

async fn call(home: &HomeLayout, request: Request) -> Result<Value> {
    let launch = matches!(request, Request::Launch { .. });
    let response = DaemonClient::new(home.clone())
        .without_voice_origin()
        .with_timeout(Duration::from_secs(125))
        .call(&DaemonRequest {
            v: 1,
            op: OP.into(),
            args: serde_json::Map::from_iter([
                ("by".into(), json!("user")),
                ("command".into(), serde_json::to_value(request)?),
            ]),
        })
        .await
        .context(OwnerUnavailable)?;
    if !response.ok {
        return Err(match response.error.as_ref().map(|e| e.code.as_str()) {
            Some("chet_settings_changed") => LaunchRejection::SettingsChanged.into(),
            Some("chet_settings_unavailable") => LaunchRejection::SettingsUnavailable.into(),
            _ => OwnerUnavailable.into(),
        });
    }
    let mut reply = response
        .result
        .get("reply")
        .cloned()
        .context(OwnerUnavailable)?;
    if let Some(code) = reply.get("failure").and_then(Value::as_str) {
        if launch && let Ok(problem) = serde_json::from_value::<ProgramProblem>(reply.clone()) {
            return Err(problem.into());
        }
        if let Some(reason) = AcpAuthenticationRequired::from_code(code) {
            return Err(reason.into_io().into());
        }
        use HermesLaunchFailure as Failure;
        for failure in [
            Failure::EntryConflict,
            Failure::MissingCli,
            Failure::Profile,
            Failure::Setup,
            Failure::Gateway,
            Failure::Start,
        ] {
            if failure.code() == code {
                return Err(io::Error::other(failure).into());
            }
        }
        if code == "claude_workspace_untrusted" {
            return Err(
                LaunchRejection::UntrustedWorkspace(codex_voice_settings::workdir(home)?).into(),
            );
        }
        if code == "timeout" {
            return Err(io::Error::from(io::ErrorKind::TimedOut).into());
        }
        if code == "owner_unavailable" {
            return Err(OwnerUnavailable.into());
        }
        bail!("Chet operation failed ({code})")
    }
    if reply.is_null() {
        return Ok(Value::Null);
    }
    Ok(reply.get_mut("value").context(OwnerUnavailable)?.take())
}

impl Remote {
    pub(crate) async fn identity(home: &HomeLayout, fingerprint: [u8; 32]) -> Result<String> {
        let value = call(home, Request::Identity { fingerprint }).await?;
        Ok(serde_json::from_value(value)?)
    }

    pub(crate) async fn start(
        home: &HomeLayout,
        config: LaunchConfig,
        resume_identity: Option<String>,
    ) -> Result<Self> {
        let resolved = ResolvedAgentRuntime {
            runtime: config.runtime,
            runtime_mode: config.runtime_mode,
            command: config.command,
            environment: config.environment,
        };
        let attempt = Uuid::new_v4();
        let response = call(
            home,
            Request::Launch {
                attempt,
                fingerprint: resolved.fingerprint(),
                resume_thread_id: config.resume_thread_id,
                resume_identity,
                grok_workspace: config.grok_resume_workspace_path,
            },
        )
        .await;
        match response.and_then(|value| Self::new(home, value)) {
            Err(error) if error.is::<OwnerUnavailable>() => {
                // A reply can be lost after the holder has started the provider.
                // Never repeat Launch, or attach this request to a different start.
                Self::discover(home)
                    .await?
                    .filter(|r| r.info.launch.attempt == attempt)
                    .ok_or(error)
            }
            result => result,
        }
    }

    pub(crate) async fn discover(home: &HomeLayout) -> Result<Option<Self>> {
        let response = call(home, Request::Discover).await?;
        if response.is_null() {
            return Ok(None);
        }
        Self::new(home, response).map(Some)
    }

    fn new(home: &HomeLayout, response: Value) -> Result<Self> {
        let info: Description = serde_json::from_value(response).context(OwnerUnavailable)?;
        Ok(Self {
            home: home.clone(),
            state: Mutex::new(info.state.clone()),
            info,
            interrupt: AtomicBool::new(false),
            gone: AtomicBool::new(false),
            events: broadcast::channel(1024).0,
            observer: Mutex::new(None),
        })
    }

    pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) async fn control<T: DeserializeOwned>(&self, action: Action) -> Result<T> {
        let response = call(
            &self.home,
            Request::Control {
                generation: self.info.generation.clone(),
                action,
            },
        )
        .await?;
        Ok(serde_json::from_value(response)?)
    }

    pub(crate) fn gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    pub(crate) async fn ready_for_chet_input(&self) -> bool {
        // This observation belongs to a single submission. Only subscribe()
        // advances the event cursor and updates the cached state.
        self.control::<Observation>(Action::Observe {
            after: self.info.cursor,
            before_input: true,
        })
        .await
        .is_ok_and(|answer| !answer.state.disconnected && answer.input_ready == Some(true))
    }

    pub(crate) fn set_interrupt(&self, value: bool) {
        self.interrupt.store(value, Ordering::Release);
    }

    pub(crate) async fn stop(&self) -> Result<()> {
        match self
            .control::<bool>(Action::Stop {
                interrupt: self.interrupt.load(Ordering::Acquire),
            })
            .await
        {
            Ok(failed) => self.state().failed |= failed,
            Err(error)
                if error.is::<OwnerUnavailable>()
                    && Self::discover(&self.home).await?.is_none() =>
            {
                // The process is gone. Its last history acknowledgment was not observed.
                self.state().failed = true;
            }
            Err(error) => return Err(error),
        }
        self.gone.store(true, Ordering::Release);
        let _ = self.events.send(AnalystLifecycleEvent::Retired);
        Ok(())
    }

    pub(crate) fn subscribe(self: &Arc<Self>) -> broadcast::Receiver<AnalystLifecycleEvent> {
        let receiver = self.events.subscribe();
        let weak = Arc::downgrade(self);
        self.observer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| {
                let mut after = self.info.cursor;
                let home = self.home.clone();
                let generation = self.info.generation.clone();
                tokio::spawn(async move {
                    loop {
                        let result = call(
                            &home,
                            Request::Control {
                                generation: generation.clone(),
                                action: Action::Observe {
                                    after,
                                    before_input: false,
                                },
                            },
                        )
                        .await;
                        let Some(handle) = weak.upgrade() else { return };
                        match result.and_then(|v| Ok(serde_json::from_value::<Observation>(v)?)) {
                            Ok(update) => {
                                after = update.cursor;
                                *handle.state() = update.state;
                                for event in update.events {
                                    let done = matches!(event, AnalystLifecycleEvent::Retired);
                                    let _ = handle.events.send(event);
                                    if done {
                                        handle.gone.store(true, Ordering::Release);
                                        return;
                                    }
                                }
                            }
                            Err(_) => {
                                handle.state().in_flight = None;
                                if let Ok(observed) = Self::discover(&home).await
                                    && observed
                                        .as_ref()
                                        .is_none_or(|r| r.info.generation != generation)
                                {
                                    handle.gone.store(true, Ordering::Release);
                                    handle.state().disconnected = true;
                                    let _ = handle.events.send(AnalystLifecycleEvent::Disconnected);
                                    let _ = handle.events.send(AnalystLifecycleEvent::Retired);
                                    return;
                                }
                                drop(handle);
                                tokio::time::sleep(Duration::from_secs(1)).await;
                            }
                        }
                    }
                })
            });
        receiver
    }
}
