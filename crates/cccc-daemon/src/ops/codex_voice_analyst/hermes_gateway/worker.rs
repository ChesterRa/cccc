use super::connection::{Connection, Launch};
use super::projection::{self, Outcome, TurnEvent};
use super::{
    CancelTarget, CancelledBeforeStart, Command, Permission, PromptState, Reply, SessionExecution,
};
use crate::ops::codex_voice_analyst::{
    AnalystEvent, MANAGED_AGENT_DISCONNECTED_METHOD, SessionPurpose,
};
use crate::ops::runtime_session::native_acp::PromptReceipt;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{Instant, sleep_until, timeout_at};

const RECONNECT_ATTEMPT: Duration = Duration::from_secs(4);
const RECONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const RECONNECT_INTERVAL: Duration = Duration::from_millis(750);

struct Admission {
    id: String,
    delegation: String,
    execution: Option<u64>,
    start_reply: Option<Reply<String>>,
}

pub(super) struct Worker {
    launch: Launch,
    connection: Connection,
    session_id: String,
    generation: String,
    purpose: SessionPurpose,
    events: broadcast::Sender<AnalystEvent>,
    prompt_state: watch::Sender<PromptState>,
    pub(super) session_execution: watch::Sender<SessionExecution>,
    receipt: Arc<PromptReceipt>,
    permissions: Arc<Mutex<BTreeMap<String, Permission>>>,
    admission: Option<Admission>,
    cancelled_before_submit: Option<String>,
    accepting: bool,
    replay_epoch: String,
    sequence: u64,
}

impl Worker {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        launch: Launch,
        connection: Connection,
        snapshot: &Value,
        session_id: String,
        generation: String,
        purpose: SessionPurpose,
        events: broadcast::Sender<AnalystEvent>,
        prompt_state: watch::Sender<PromptState>,
        receipt: Arc<PromptReceipt>,
        permissions: Arc<Mutex<BTreeMap<String, Permission>>>,
    ) -> io::Result<Self> {
        let (replay_epoch, sequence) = watermark(snapshot)?;
        let execution = projection::running_execution(snapshot);
        if execution.is_some() {
            record_session_turn(&receipt);
        }
        Ok(Self {
            launch,
            connection,
            session_id,
            generation,
            purpose,
            events,
            prompt_state,
            session_execution: watch::channel(SessionExecution::new(execution)).0,
            receipt,
            permissions,
            admission: None,
            cancelled_before_submit: None,
            accepting: true,
            replay_epoch,
            sequence,
        })
    }

    pub(super) async fn run(mut self, mut commands: mpsc::Receiver<Command>) {
        let mut expected_close = false;
        loop {
            let event = tokio::select! {
                command = commands.recv() => {
                    match command {
                        Some(Command::Close) | None => { expected_close = true; break; }
                        Some(command) => self.handle_command(command).await,
                    }
                }
                frame = self.connection.next_event() => match frame {
                    Ok(event) => self.observe(event).await,
                    Err(error) => Err(error),
                },
            };
            if event.is_err() && self.reconnect().await.is_none() {
                break;
            }
        }
        self.finish_unknown();
        self.emit(MANAGED_AGENT_DISCONNECTED_METHOD, json!({
            "threadId":self.session_id, "reason":"Hermes Gateway client closed", "expected":expected_close,
        }), None);
    }

    async fn handle_command(&mut self, command: Command) -> io::Result<()> {
        match command {
            Command::Submit {
                delegation,
                text,
                reply,
            } => self.submit(delegation, text, reply).await,
            Command::Cancel { target, reply } => send_reply(reply, self.cancel(target).await),
            Command::Permission {
                request_id,
                allow,
                reply,
            } => send_reply(reply, self.respond_permission(&request_id, allow).await),
            Command::Close => Ok(()),
        }
    }

    async fn submit(
        &mut self,
        delegation: String,
        text: String,
        reply: Reply<String>,
    ) -> io::Result<()> {
        if !self.accepting || self.cancelled_before_submit.as_deref() == Some(delegation.as_str()) {
            self.cancelled_before_submit = None;
            return send_reply(
                reply,
                Err(cancelled_before_start(CancelledBeforeStart::Host)),
            );
        }
        if reply.is_closed() {
            return Ok(());
        }
        if self.admission.is_some() {
            let _ = reply.send(Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Hermes already has a host prompt",
            )));
            return Ok(());
        }
        if let Err(error) = self.receipt.mark_attempted() {
            let _ = reply.send(Err(error));
            return Ok(());
        }
        self.prompt_state.send_replace(PromptState::Open);
        let receipt = match self.request_admission(&text).await {
            Ok(receipt)
                if self.same_session(&receipt)
                    && (receipt["status"] == "terminal"
                        || receipt["authority_epoch"].as_u64()
                            == Some(self.connection.authority.authority_epoch)) =>
            {
                receipt
            }
            Ok(_) => {
                self.prompt_state.send_replace(PromptState::Unconfirmed);
                return send_reply(
                    reply,
                    Err(io::Error::other(
                        "Hermes did not confirm this session's admission",
                    )),
                );
            }
            Err(error) => {
                self.prompt_state.send_replace(PromptState::Unconfirmed);
                return send_reply(reply, Err(error));
            }
        };
        let Some(id) = receipt["admission_id"]
            .as_str()
            .filter(|value| !value.is_empty())
        else {
            self.prompt_state.send_replace(PromptState::Unconfirmed);
            return send_reply(
                reply,
                Err(io::Error::other("Hermes returned no admission id")),
            );
        };
        let mut admission = Admission {
            id: id.to_owned(),
            delegation,
            execution: None,
            start_reply: Some(reply),
        };
        if self.purpose == SessionPurpose::Actor
            && matches!(receipt["status"].as_str(), Some("queued" | "started"))
        {
            let _ = admission
                .start_reply
                .take()
                .expect("new admission reply")
                .send(Ok(admission.id.clone()));
        }
        self.admission = Some(admission);
        self.apply_receipt(&receipt);
        Ok(())
    }

    async fn request_admission(&mut self, text: &str) -> io::Result<Value> {
        let submission = uuid::Uuid::new_v4().simple().to_string();
        let received = self
            .connection
            .call(
                "prompt.submit",
                json!({
                    "session_id":self.session_id, "submission_id":submission, "text":text,
                }),
            )
            .await;
        let error = match received {
            Err(error) if transport_failed(&error) => error,
            other => return other,
        };
        let Some(snapshot) = self.reconnect().await else {
            self.accepting = false;
            return Err(error);
        };
        // The write might have succeeded before the socket closed. Recover only
        // a still-visible admission with this submission's exact input id.
        let admission = snapshot["pending"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|record| record["input_id"] == submission && self.same_session(record));
        let Some(id) = admission
            .and_then(|record| record["admission_id"].as_str())
            .filter(|id| !id.is_empty())
        else {
            return Err(io::Error::other(
                "Hermes could not confirm the submitted prompt after reconnecting",
            ));
        };
        self.read_receipt(id).await
    }

    fn same_session(&self, receipt: &Value) -> bool {
        receipt["ref"]["session_id"] == self.session_id
            && receipt["ref"]["profile_id"] == self.connection.authority.profile_id
    }

    async fn read_receipt(&mut self, id: &str) -> io::Result<Value> {
        let receipt = self
            .connection
            .call(
                "prompt.receipt",
                json!({
                    "session_id":self.session_id,"admission_id":id,"include_result":true,
                }),
            )
            .await?;
        if self.same_session(&receipt) && receipt["admission_id"] == id {
            return Ok(receipt);
        }
        Err(io::Error::other(
            "Hermes returned a different prompt receipt",
        ))
    }

    fn apply_receipt(&mut self, receipt: &Value) {
        let execution = receipt["execution_generation"].as_u64();
        let current_execution = self
            .admission
            .as_ref()
            .and_then(|admission| admission.execution);
        let is_live =
            receipt["authority_epoch"].as_u64() == Some(self.connection.authority.authority_epoch);
        if current_execution.is_some() && current_execution != execution {
            self.finish_unknown();
            return;
        }
        match receipt["status"].as_str() {
            Some("queued") if is_live && execution.is_none() => {}
            Some("started") if is_live => {
                if let Some(execution) = execution {
                    self.started(execution);
                } else {
                    self.finish_unknown();
                }
            }
            Some("terminal") => {
                let outcome = Outcome::from_gateway(receipt["outcome"].as_str());
                let text = receipt["result"]["final_response"].as_str();
                if outcome == Outcome::Unconfirmed
                    || (outcome == Outcome::Completed && text.is_none())
                {
                    self.finish_unknown();
                } else if let Some(execution) = execution {
                    self.started(execution);
                    self.finish(outcome, text);
                } else if outcome == Outcome::Cancelled {
                    self.cancelled_before_start();
                } else {
                    self.finish_unknown();
                }
            }
            _ => self.finish_unknown(),
        }
    }

    async fn cancel(&mut self, target: CancelTarget) -> io::Result<bool> {
        if matches!(target, CancelTarget::Stop) {
            self.accepting = false;
        }
        if let CancelTarget::Delegation(delegation) = &target
            && self
                .admission
                .as_ref()
                .is_none_or(|current| current.delegation != *delegation)
        {
            // The lifecycle publishes pending state before it can send Submit.
            self.cancelled_before_submit = Some(delegation.clone());
            return Ok(true);
        }
        let Some(current) = self.admission.as_ref() else {
            return Ok(false);
        };
        let matches = match target {
            CancelTarget::Current | CancelTarget::Stop => true,
            CancelTarget::Admission(id) => current.id == id,
            CancelTarget::Delegation(id) => current.delegation == id,
        };
        if !matches {
            return Ok(false);
        }
        let id = current.id.clone();
        let receipt = self
            .connection
            .call(
                "prompt.cancel",
                json!({
                    "session_id":self.session_id, "admission_id":id,
                }),
            )
            .await?;
        if !self.same_session(&receipt) || receipt["admission_id"] != id {
            return Err(io::Error::other(
                "Hermes Gateway returned a different cancellation receipt",
            ));
        }
        if receipt["status"] == "terminal" {
            let durable = self.read_receipt(&id).await?;
            self.apply_receipt(&durable);
        }
        Ok(true)
    }

    async fn respond_permission(&mut self, request_id: &str, allow: bool) -> io::Result<()> {
        let permission = self
            .permissions
            .lock()
            .ok()
            .and_then(|pending| pending.get(request_id).cloned())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "Hermes approval is no longer pending",
                )
            })?;
        if (allow && !permission.allows_once) || (!allow && !permission.allows_deny) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Hermes did not offer this approval choice",
            ));
        }
        let answer = self.connection.call("approval.respond", json!({
            "session_id":self.session_id, "prompt_id":request_id, "execution_generation":permission.execution,
            "choice":if allow { "once" } else { "deny" },
        })).await;
        let answer = answer?;
        if answer["prompt_id"] != request_id
            || !matches!(
                answer["status"].as_str(),
                Some("resolved" | "already_resolved")
            )
        {
            return Err(io::Error::other(
                "Hermes did not settle the requested approval",
            ));
        }
        self.remove_permission(request_id, Some(permission.execution));
        Ok(())
    }

    async fn observe(&mut self, event: Value) -> io::Result<()> {
        if event["type"] == "session.replay_gap" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Hermes reported an event gap",
            ));
        }
        if let Some(epoch) = event["replay_epoch"].as_str()
            && epoch != self.replay_epoch
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Hermes changed the session event epoch",
            ));
        }
        if let Some(sequence) = event["seq"].as_u64() {
            if sequence <= self.sequence {
                return Ok(());
            }
            self.sequence = sequence;
        }
        // The terminal shares this session. Track its execution before filtering
        // events down to the admission whose results belong to this client.
        if event["authority_epoch"].as_u64() == Some(self.connection.authority.authority_epoch) {
            let execution = event["execution_generation"].as_u64();
            if event["type"] == "message.start" {
                if execution.is_some() {
                    self.observe_execution(execution);
                }
                record_session_turn(&self.receipt);
            } else if event["type"] == "message.complete"
                && execution.is_some()
                && self.session_execution.borrow().generation == execution
            {
                self.observe_execution(None);
            }
        }
        if event["type"] == "approval.settled"
            && let Some(prompt) = event["payload"]["prompt_id"].as_str()
        {
            // A settled approval may carry no admission stamp after the
            // Gateway releases its claim. Match the observed prompt and its generation.
            self.remove_permission(prompt, event["payload"]["execution_generation"].as_u64());
            return Ok(());
        }
        let Some(current) = self.admission.as_ref() else {
            return Ok(());
        };
        let id = current.id.clone();
        let projected = projection::for_admission(
            &event,
            &id,
            self.connection.authority.authority_epoch,
            current.execution,
        );
        match projected {
            Some(TurnEvent::Started(execution)) => self.started(execution),
            Some(TurnEvent::Delta(text)) => self.emit(
                "item/agentMessage/delta",
                json!({
                    "threadId":self.session_id,"turnId":id,"delta":text,
                }),
                None,
            ),
            Some(TurnEvent::Completed {
                execution,
                outcome,
                text,
            }) => {
                if outcome == Outcome::Unconfirmed {
                    self.finish_unknown();
                } else {
                    self.started(execution);
                    self.finish(outcome, text);
                }
            }
            Some(TurnEvent::CancelledBeforeStart) => self.cancelled_before_start(),
            Some(TurnEvent::Approval(payload)) => self.approval(&id, payload).await?,
            Some(TurnEvent::ToolActivity {
                tool_id,
                name,
                phase,
            }) => self.emit(
                "cccc/toolActivity",
                json!({
                    "threadId":self.session_id, "turnId":id, "itemId":tool_id,
                    "title":name, "phase":phase, "itemType":"toolCall",
                }),
                None,
            ),
            None => {}
        }
        Ok(())
    }

    async fn approval(&mut self, id: &str, payload: &Value) -> io::Result<()> {
        let (Some(prompt), Some(execution), Some(choices)) = (
            payload["prompt_id"]
                .as_str()
                .filter(|prompt| !prompt.is_empty()),
            payload["execution_generation"].as_u64(),
            payload["choices"].as_array(),
        ) else {
            return Ok(());
        };
        if self
            .admission
            .as_ref()
            .and_then(|admission| admission.execution)
            != Some(execution)
        {
            return Ok(());
        }
        let title = payload["description"]
            .as_str()
            .filter(|title| !title.is_empty())
            .unwrap_or("Hermes requests permission");
        let permission = Permission {
            execution,
            title: crate::ops::codex_voice_analyst::sanitize_diagnostic(
                title,
                &self.launch.private_values,
            )
            .chars()
            .take(400)
            .collect(),
            allows_once: choices.iter().any(|choice| choice == "once"),
            allows_deny: choices.iter().any(|choice| choice == "deny"),
        };
        let may_auto_allow = self.launch.allow_once && permission.allows_once;
        if let Ok(mut pending) = self.permissions.lock() {
            pending.insert(prompt.to_owned(), permission);
        }
        if may_auto_allow {
            match self.respond_permission(prompt, true).await {
                Ok(()) => return Ok(()),
                Err(error) if transport_failed(&error) => return Err(error),
                Err(_) => {} // The native TUI can still answer the exact prompt.
            }
        }
        self.approval_status(true);
        self.emit(
            "cccc/approvalRequired",
            json!({"threadId":self.session_id,"turnId":id}),
            None,
        );
        Ok(())
    }

    fn started(&mut self, execution: u64) {
        let Some(current) = self.admission.as_mut() else {
            return;
        };
        if current.execution.is_some() {
            return;
        }
        current.execution = Some(execution);
        let id = current.id.clone();
        let delegation = current.delegation.clone();
        let reply = current.start_reply.take();
        self.emit(
            "turn/started",
            json!({"threadId":self.session_id,"turn":{"id":id}}),
            Some(delegation),
        );
        if let Some(reply) = reply {
            let _ = reply.send(Ok(id));
        }
    }

    fn finish(&mut self, outcome: Outcome, text: Option<&str>) {
        let Some(current) = self.admission.take() else {
            return;
        };
        self.clear_permissions();
        self.prompt_state
            .send_replace(if outcome == Outcome::Unconfirmed {
                PromptState::Unconfirmed
            } else {
                PromptState::Settled
            });
        if let Some(reply) = current.start_reply {
            let _ = reply.send(Err(io::Error::other(
                "Hermes did not confirm the prompt could start",
            )));
        }
        if current.execution.is_some() {
            if let Some(text) = text.filter(|_| outcome == Outcome::Completed) {
                self.emit("item/completed", json!({
                    "threadId":self.session_id,"turnId":current.id,"item":{"type":"agentMessage","text":text},
                }), None);
            }
            self.emit("turn/completed", json!({
                "threadId":self.session_id,"turn":{"id":current.id,"status":outcome.status(),
                    "error":(outcome == Outcome::Unconfirmed).then_some("Hermes could not confirm the turn outcome")},
            }), None);
        }
    }

    fn cancelled_before_start(&mut self) {
        if let Some(current) = self.admission.take() {
            self.clear_permissions();
            self.prompt_state.send_replace(PromptState::Settled);
            if let Some(reply) = current.start_reply {
                let _ = reply.send(Err(cancelled_before_start(CancelledBeforeStart::Runtime)));
            }
        }
    }

    fn finish_unknown(&mut self) {
        self.finish(Outcome::Unconfirmed, None);
    }

    async fn reconnect(&mut self) -> Option<Value> {
        self.clear_permissions();
        let profile = self.connection.authority.profile_id.clone();
        let deadline = Instant::now() + RECONNECT_TIMEOUT;
        while self.accepting && Instant::now() < deadline {
            let connection = timeout_at(
                deadline.min(Instant::now() + RECONNECT_ATTEMPT),
                Connection::attach(&self.launch, &self.session_id, Some(&profile)),
            )
            .await;
            match connection {
                Ok(Ok((connection, snapshot))) => {
                    match timeout_at(deadline, self.restore(connection, &snapshot)).await {
                        Ok(Ok(())) => return Some(snapshot),
                        Ok(Err(error)) => {
                            tracing::debug!(%error, "Hermes Gateway could not restore its session")
                        }
                        Err(_) => {}
                    }
                }
                Ok(Err(error)) => {
                    tracing::debug!(%error, "Hermes Gateway reattachment attempt failed")
                }
                _ => {}
            }
            // A discovery refusal can be immediate while Hermes is still
            // starting its replacement. Keep one overall recovery window.
            sleep_until(deadline.min(Instant::now() + RECONNECT_INTERVAL)).await;
        }
        None
    }

    fn observe_execution(&self, generation: Option<u64>) {
        if self.session_execution.borrow().generation != generation {
            self.session_execution
                .send_replace(SessionExecution::new(generation));
        }
    }

    async fn restore(&mut self, connection: Connection, snapshot: &Value) -> io::Result<()> {
        let (epoch, sequence) = watermark(snapshot)?;
        self.connection = connection;
        self.replay_epoch = epoch;
        self.sequence = sequence;
        let execution = projection::running_execution(snapshot);
        if execution.is_some() {
            record_session_turn(&self.receipt);
        }
        self.observe_execution(execution);
        self.clear_permissions();
        let Some(id) = self
            .admission
            .as_ref()
            .map(|admission| admission.id.clone())
        else {
            return Ok(());
        };
        match self.read_receipt(&id).await {
            Ok(receipt) => self.apply_receipt(&receipt),
            Err(error) if transport_failed(&error) => return Err(error),
            Err(_) => self.finish_unknown(),
        }
        if let Some(execution) = execution
            && self.admission.as_ref().and_then(|active| active.execution) == Some(execution)
            && let Some(prompts) = snapshot["prompts"].as_array()
        {
            for prompt in prompts.iter().filter(|prompt| prompt["kind"] == "approval") {
                self.approval(&id, prompt).await?;
            }
        }
        self.approval_status(
            self.permissions
                .lock()
                .is_ok_and(|pending| !pending.is_empty()),
        );
        Ok(())
    }

    fn clear_permissions(&self) {
        if let Ok(mut pending) = self.permissions.lock() {
            pending.clear();
        }
    }

    fn remove_permission(&self, id: &str, execution: Option<u64>) {
        if let Ok(mut pending) = self.permissions.lock()
            && pending
                .get(id)
                .is_some_and(|permission| Some(permission.execution) == execution)
        {
            pending.remove(id);
            self.approval_status(!pending.is_empty());
        }
    }

    fn approval_status(&self, waiting: bool) {
        let flags: &[&str] = if waiting { &["waitingOnApproval"] } else { &[] };
        self.emit(
            "thread/status/changed",
            json!({"threadId":self.session_id,
                "status":{"type":"active","activeFlags":flags},
            }),
            None,
        );
    }

    fn emit(&self, method: &str, params: Value, delegation_id: Option<String>) {
        let _ = self.events.send(AnalystEvent {
            generation: self.generation.clone(),
            message: json!({"method":method,"params":params}),
            requested_delegation_id: delegation_id,
        });
    }
}

fn watermark(snapshot: &Value) -> io::Result<(String, u64)> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Hermes Gateway resume has no event watermark",
        )
    };
    let epoch = snapshot["replay_epoch"]
        .as_str()
        .filter(|epoch| !epoch.is_empty())
        .ok_or_else(invalid)?;
    Ok((
        epoch.to_owned(),
        snapshot["last_sequence"].as_u64().ok_or_else(invalid)?,
    ))
}

fn send_reply<T>(reply: Reply<T>, result: io::Result<T>) -> io::Result<()> {
    let transport_failed = result.as_ref().err().is_some_and(transport_failed);
    let _ = reply.send(result);
    if transport_failed {
        return Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "Hermes Gateway transport was interrupted",
        ));
    }
    Ok(())
}

// The first observed turn may be a snapshot after reconnect, with its
// message.start already behind the replay watermark.
fn record_session_turn(receipt: &PromptReceipt) {
    if let Err(error) = receipt.mark_attempted() {
        tracing::warn!(kind = ?error.kind(), "could not record the Hermes session's first observable turn");
    }
}

fn transport_failed(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::BrokenPipe | io::ErrorKind::TimedOut | io::ErrorKind::InvalidData
    )
}

fn cancelled_before_start(source: CancelledBeforeStart) -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, source)
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn native_turns_guard_replacement_without_becoming_chet_prompts() {
    use crate::ops::local_headless::gateway_fixture::GatewayFixture;
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().expect("fixture");
    let root = temp.path().canonicalize().expect("workspace");
    let home = cccc_core::HomeLayout::from_path(root.join("cccc")).expect("home");
    home.initialize().expect("initialize");
    let gateway = GatewayFixture::start(root.clone());
    let cli = root.join("hermes");
    std::fs::write(&cli, include_str!("../native_acp/v3_fixture.py")).expect("Hermes fixture");
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).expect("executable");
    let launch = Launch {
        executable: cli.to_string_lossy().into_owned(),
        profile: None,
        environment: BTreeMap::from([
            ("HOME".into(), root.display().to_string()),
            (
                "HERMES_HOME".into(),
                root.join("profile").display().to_string(),
            ),
            (
                "CODEX_HOME".into(),
                root.join("codex").display().to_string(),
            ),
            ("CCCC_HOME".into(), home.root().display().to_string()),
            ("CCCC_GATEWAY_FIXTURE_PORT".into(), gateway.port.to_string()),
        ]),
        workspace: root,
        editor: json!({}),
        allow_once: false,
        private_values: vec![],
    };
    let session = "native-test";
    let (connection, mut snapshot) = Connection::attach(&launch, session, None)
        .await
        .expect("attach");
    snapshot["running"] = json!(false);
    let path = home.daemon_dir().join("codex_voice_analyst.json");
    cccc_core::fs::write_json(&path, &json!({"thread_id":session,"materialized":false}))
        .expect("empty session");
    let (events, mut projected) = broadcast::channel(8);
    let (prompt, prompt_state) = watch::channel(PromptState::Idle);
    let mut worker = Worker::new(
        launch,
        connection,
        &snapshot,
        session.into(),
        "owner".into(),
        SessionPurpose::VoiceAnalyst,
        events,
        prompt,
        Arc::new(PromptReceipt::voice(&home, session.into(), false)),
        Default::default(),
    )
    .expect("worker");
    let event = |seq: u64, authority: u64, execution: u64, kind: &str| {
        json!({
            "session_id":session,"replay_epoch":"fixture-replay","seq":seq,"authority_epoch":authority,
            "type":kind,"execution_generation":execution,"admission_id":format!("manual-{execution}"),"payload":{},
        })
    };
    let observed = worker.session_execution.subscribe();
    assert!(!worker.receipt.resumable());
    let (connection, mut running) = Connection::attach(&worker.launch, session, None)
        .await
        .expect("reconnect during the first native turn");
    running["running"] = json!(true);
    running["execution_generation"] = json!(2);
    worker
        .restore(connection, &running)
        .await
        .expect("restore turn");
    assert!(worker.receipt.resumable());
    assert_eq!(
        cccc_core::fs::read_json::<Value>(&path).expect("updated receipt")["materialized"],
        true
    );
    assert_eq!(observed.borrow().generation, Some(2));
    for (frame, expected) in [
        (event(1, 1, 2, "message.complete"), None),
        (event(2, 1, 3, "message.start"), Some(3)),
        (event(2, 1, 3, "message.complete"), Some(3)), // replay
        (event(3, 0, 3, "message.complete"), Some(3)), // previous authority
        (event(4, 1, 2, "message.complete"), Some(3)), // previous turn
    ] {
        worker.observe(frame).await.expect("session event");
        assert_eq!(observed.borrow().generation, expected);
    }
    assert!(
        !worker
            .cancel(CancelTarget::Current)
            .await
            .expect("no CCCC prompt")
    );
    worker
        .observe(event(5, 1, 3, "message.complete"))
        .await
        .expect("manual completion");
    assert_eq!(observed.borrow().generation, None);

    // Turns can start or end while the socket is down, with no CCCC
    // admission to reconcile on either reconnect.
    for running in [true, false] {
        let (connection, mut snapshot) = Connection::attach(&worker.launch, session, None)
            .await
            .expect("reattach");
        snapshot["running"] = json!(running);
        snapshot["execution_generation"] = json!(4);
        snapshot["last_sequence"] = json!(6);
        worker
            .restore(connection, &snapshot)
            .await
            .expect("restore");
        worker
            .observe(event(6, 1, 4, "message.complete"))
            .await
            .expect("replay");
        assert_eq!(observed.borrow().generation, running.then_some(4));
    }
    assert!(*prompt_state.borrow() == PromptState::Idle);
    assert!(matches!(
        projected.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
}
