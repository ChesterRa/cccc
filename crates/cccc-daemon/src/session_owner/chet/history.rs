//! Chet execution facts remain with the running session until the daemon
//! confirms their append. The daemon alone owns private history.
use crate::ops::codex_voice_controller::CodexVoiceAnalyst;
use crate::ops::codex_voice_lifecycle::{AnalystCompletionSource, AnalystLifecycleEvent};
use anyhow::{Context, Result, bail};
use cccc_client::{ClientError, DaemonClient};
use cccc_contracts::DaemonRequest;
use cccc_core::HomeLayout;
use cccc_core::chet_history::VoiceDelegation;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use uuid::Uuid;

pub enum HistoryCommand {
    Lifecycle(AnalystLifecycleEvent),
    Voice {
        key: String,
        delegation: VoiceDelegation,
    },
}

fn input_id(value: &str) -> Option<Uuid> {
    let raw = value
        .strip_prefix("chet-input:")
        .or_else(|| value.strip_prefix("chet-group:"))?;
    Uuid::parse_str(raw).ok()
}

pub fn resolve_input_id(key: &str, voice: &HashMap<String, Uuid>) -> Option<Uuid> {
    match (input_id(key), voice.get(key).copied()) {
        // Ambiguous identities must not be attributed to either input.
        (Some(_), Some(_)) => None,
        (Some(id), None) | (None, Some(id)) => Some(id),
        (None, None) => None,
    }
}

fn event_id(kind: &str, generation: &str, turn_id: &str, input: Option<Uuid>) -> Uuid {
    let mut digest = Sha256::new();
    for part in [kind, generation, turn_id] {
        digest.update((part.len() as u64).to_be_bytes());
        digest.update(part.as_bytes());
    }
    if let Some(input) = input {
        digest.update(input.as_bytes());
    }
    let digest = digest.finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    Uuid::from_bytes(bytes)
}

pub fn voice_input_id(generation: &str, key: &str) -> Uuid {
    event_id("voice-input", generation, key, None)
}

fn operations(
    generation: &str,
    event: &AnalystLifecycleEvent,
    voice: &HashMap<String, Uuid>,
) -> Vec<(&'static str, Value)> {
    let resolve = |key: &str| resolve_input_id(key, voice);
    match event {
        AnalystLifecycleEvent::Started { receipt, .. }
        | AnalystLifecycleEvent::Associated { receipt, .. } => {
            let Some(input) = resolve(&receipt.delegation_id) else {
                return Vec::new();
            };
            vec![(
                "chet_history_receipt",
                json!({
                    "by":"user",
                    "id":event_id("receipt", generation, &receipt.turn_id, Some(input)),
                    "input_id":input,
                    "receipt":{"generation":generation,"turn_id":receipt.turn_id}
                }),
            )]
        }
        AnalystLifecycleEvent::Completed {
            source,
            turn_id,
            delegation_ids,
            status,
            error,
            result,
            ..
        } => {
            // The Group owner records an expiry before the Runtime lets go of
            // the input, so there is nothing left to write.
            if matches!(
                source,
                AnalystCompletionSource::HostUnconfirmed
                    | AnalystCompletionSource::HostGroupWaitExpired
            ) {
                return Vec::new();
            }
            let mut seen = HashSet::new();
            delegation_ids
                .iter()
                .filter_map(|key| resolve(key))
                .filter(|id| seen.insert(*id))
                .map(|input| {
                    // The host never handed it over, or the Runtime withdrew that
                    // exact input before running it.
                    if matches!(
                        source,
                        AnalystCompletionSource::HostNotStarted
                            | AnalystCompletionSource::RuntimeNotStarted
                    ) {
                        (
                            "chet_history_not_started",
                            json!({"by":"user",
                            "id":event_id("cancelled", generation, turn_id, Some(input)),
                            "input_id":input,"reason":"cancelled"}),
                        )
                    } else {
                        (
                            "chet_history_result",
                            json!({
                                "by":"user",
                                "id":event_id("result", generation, turn_id, Some(input)),
                                "input_ids":[input],
                                "outcome":{"generation":generation,"turn_id":turn_id,
                                           "status":status,"text":result,"error":error}
                            }),
                        )
                    }
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

pub fn is_history_event(event: &AnalystLifecycleEvent) -> bool {
    matches!(
        event,
        AnalystLifecycleEvent::Started { .. }
            | AnalystLifecycleEvent::Associated { .. }
            | AnalystLifecycleEvent::Completed { .. }
    )
}

/// Project a completed Group input into the existing Voice notification path.
/// Group history remains the only owner of the model turn; this only makes its
/// result available to Voice's normal viewed and subscription checks.
async fn persist_group_voice_result(
    home: &HomeLayout,
    generation: &str,
    event: &AnalystLifecycleEvent,
    voice: &HashMap<String, Uuid>,
) -> Result<()> {
    let AnalystLifecycleEvent::Completed {
        source,
        turn_id,
        delegation_ids,
        status,
        result,
        ..
    } = event
    else {
        return Ok(());
    };
    if *source == AnalystCompletionSource::HostUnconfirmed {
        return Ok(());
    }
    let mut inputs = HashSet::new();
    for key in delegation_ids
        .iter()
        .filter(|key| key.starts_with("chet-group:"))
    {
        let Some(id) = resolve_input_id(key, voice) else {
            bail!("ambiguous or invalid Chet Group input identity");
        };
        inputs.insert(id);
    }
    if inputs.is_empty() {
        return Ok(());
    }

    let home = home.clone();
    let generation = generation.to_owned();
    let turn_id = turn_id.clone();
    let text = if *source == AnalystCompletionSource::Runtime && status == "completed" {
        result.clone()
    } else {
        format!(
            "The work on this update did not complete ({status}). Check the source messages; do not report it as completed."
        )
    };
    tokio::task::spawn_blocking(move || -> Result<()> {
        // Most Group inputs have no Voice handoff. It was bound before
        // submission, so without a pending handoff in this generation there
        // is no Voice result to project and no reason to scan Chet history.
        if !cccc_core::voice_notifications::snapshot(&home)?
            .messages
            .iter()
            .any(|message| {
                !message.processed
                    && message
                        .handoff
                        .as_ref()
                        .is_some_and(|handoff| handoff.analyst_generation == generation)
            })
        {
            return Ok(());
        }
        let records = cccc_core::chet_history::Store::new(home.root())
            .find_group_inputs(&inputs)
            .context("resolve Group inputs for Voice")?;
        if records.len() != inputs.len() {
            bail!("Chet Group input is missing from history");
        }
        let correlations: Vec<_> = records
            .into_iter()
            .filter_map(|record| match record {
                cccc_core::chet_history::Record::GroupInput { input, .. } => Some(
                    cccc_contracts::voice_notifications::VoiceMessageRef {
                        group_id: input.group_id,
                        event_id: input.event_id,
                    }
                    .correlation_id(),
                ),
                _ => None,
            })
            .collect();
        cccc_core::voice_notifications::processed(
            &home,
            &correlations,
            &generation,
            &turn_id,
            &text,
        )
        .context("persist Group Voice notification result")?;
        Ok(())
    })
    .await
    .context("join Group Voice notification writer")??;
    Ok(())
}

pub fn notification_result_text(status: &str, result: &str) -> String {
    if status == "completed" && !result.trim().is_empty() {
        return result.to_owned();
    }
    // Source-bearing updates need a readable answer even when a formal
    // request joined the turn and Chet's history records a true completion.
    let status = if status == "completed" {
        "failed"
    } else {
        status
    };
    format!(
        "The work on this update did not complete ({status}). Check the source messages; do not report it as completed."
    )
}

/// All history writes use repeatable append IDs. Only those exact appends may
/// be retried when a daemon goes away in the middle of a retained turn.
pub struct Recorder {
    home: HomeLayout,
    generation: String,
    voice: HashMap<String, Uuid>,
    retained: Option<Arc<State>>,
}

impl Recorder {
    pub fn new(home: HomeLayout, generation: String) -> Self {
        Self {
            home,
            generation,
            voice: HashMap::new(),
            retained: None,
        }
    }

    async fn append(&self, op: &str, args: Value) -> Result<()> {
        let request = DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().expect("fixed object").clone(),
        };
        let mut delay = Duration::from_millis(100);
        loop {
            // The replacement daemon may publish a different address.
            let client = DaemonClient::new(self.home.clone())
                .without_voice_origin()
                .with_timeout(Duration::from_secs(5));
            match client.call(&request).await {
                Ok(reply) if reply.ok => return Ok(()),
                Err(error)
                    if self.retained.as_ref().is_some_and(|state| {
                        !state.draining.load(Ordering::Acquire) && retryable(&error)
                    }) =>
                {
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(1));
                }
                _ => bail!("daemon did not confirm the Chet history write"),
            }
        }
    }

    pub async fn record(&mut self, command: &HistoryCommand) -> Result<()> {
        match command {
            HistoryCommand::Voice { key, delegation } => {
                let id = voice_input_id(&self.generation, key);
                self.voice.insert(key.clone(), id);
                if input_id(key).is_some() {
                    bail!("Voice delegation ID collides with a Chet text input ID");
                }
                self.append(
                    "chet_history_voice_delegation",
                    json!({"by":"user","id":id,"delegation":delegation}),
                )
                .await
            }
            HistoryCommand::Lifecycle(event) => {
                let mut failed = false;
                for (op, args) in operations(&self.generation, event, &self.voice) {
                    if self.append(op, args).await.is_err() {
                        failed = true;
                    }
                }
                if failed {
                    bail!("daemon did not confirm the Chet history write");
                }
                Ok(())
            }
        }
    }

    pub async fn project_group_result(&self, event: &AnalystLifecycleEvent) -> Result<()> {
        persist_group_voice_result(&self.home, &self.generation, event, &self.voice).await
    }
}

fn retryable(error: &ClientError) -> bool {
    use std::io::ErrorKind;
    match error {
        ClientError::AddressUnavailable(_)
        | ClientError::Timeout
        | ClientError::OutcomeUnknown { .. } => true,
        ClientError::Transport(error) => matches!(
            error.kind(),
            ErrorKind::NotFound
                | ErrorKind::ConnectionRefused
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::UnexpectedEof
                | ErrorKind::BrokenPipe
                | ErrorKind::TimedOut
        ),
        ClientError::InvalidAddress(_) | ClientError::Protocol(_) => false,
    }
}

#[derive(Default)]
struct State {
    failed: AtomicBool,
    materialized: AtomicBool,
    draining: AtomicBool,
    voice: Mutex<HashMap<String, Uuid>>,
    settling: Mutex<HashSet<String>>,
}

impl State {
    fn failure(&self) {
        self.failed.store(true, Ordering::Release);
        tracing::warn!("Chet lifecycle history could not be confirmed");
    }

    fn settled(&self, event: &AnalystLifecycleEvent) {
        if let AnalystLifecycleEvent::Completed { delegation_ids, .. } = event {
            let mut voice = self
                .voice
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut settling = self
                .settling
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for id in delegation_ids {
                settling.remove(id);
                voice.remove(id);
            }
        }
    }
}

/// Lives as long as the execution itself. Disconnecting a control client
/// neither ends the subscription nor loses appends awaiting acknowledgement.
pub(crate) struct Writer {
    generation: String,
    state: Arc<State>,
    events: broadcast::Sender<AnalystLifecycleEvent>,
    commands: mpsc::Sender<HistoryCommand>,
    task: tokio::sync::Mutex<Option<JoinHandle<()>>>,
}

impl Writer {
    pub(crate) fn start(home: &HomeLayout, analyst: &CodexVoiceAnalyst) -> Self {
        Self::listen(home, analyst.generation(), analyst.subscribe_lifecycle())
    }

    fn listen(
        home: &HomeLayout,
        generation: &str,
        source: broadcast::Receiver<AnalystLifecycleEvent>,
    ) -> Self {
        let state = Arc::new(State::default());
        // Only history facts enter this queue, never streaming text. Leave room
        // for both the host and provider queues to drain while the daemon is down.
        let (commands, receiver) = mpsc::channel(256);
        let (events, _) = broadcast::channel(1024);
        let mut recorder = Recorder::new(home.clone(), generation.to_owned());
        recorder.retained = Some(state.clone());
        let task = {
            let state = state.clone();
            let events = events.clone();
            let commands = commands.clone();
            tokio::spawn(async move {
                tokio::join!(
                    observe(source, &commands, &state, &events),
                    save(receiver, recorder, &state, &events)
                );
                let _ = events.send(AnalystLifecycleEvent::Retired);
            })
        };
        Self {
            generation: generation.to_owned(),
            state,
            events,
            commands,
            task: tokio::sync::Mutex::new(Some(task)),
        }
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<AnalystLifecycleEvent> {
        self.events.subscribe()
    }

    pub(crate) fn failed(&self) -> bool {
        self.state.failed.load(Ordering::Acquire)
    }

    pub(crate) fn materialized(&self) -> bool {
        self.state.materialized.load(Ordering::Acquire)
    }

    pub(crate) fn voice_map(&self) -> HashMap<String, Uuid> {
        self.state
            .voice
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn settling(&self) -> Vec<String> {
        self.state
            .settling
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }

    /// This must be queued before admitting the corresponding turn. A slow
    /// history append must not delay the live call or change admission.
    pub(crate) async fn record_voice(
        &self,
        key: String,
        delegation: VoiceDelegation,
    ) -> Result<()> {
        if self.state.draining.load(Ordering::Acquire) {
            bail!("Chet history is retiring");
        }
        let permit = self.commands.try_reserve().map_err(|_| {
            self.state.failure();
            anyhow::anyhow!("Chet history queue is unavailable")
        })?;
        let id = voice_input_id(&self.generation, &key);
        self.state
            .voice
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.clone(), id);
        permit.send(HistoryCommand::Voice { key, delegation });
        Ok(())
    }

    /// Called only after explicit retirement, never on a maintenance handoff.
    pub(crate) async fn finish(&self) -> Result<()> {
        self.state.draining.store(true, Ordering::Release);
        let mut task = self.task.lock().await;
        if let Some(worker) = task.as_mut() {
            let finished = tokio::time::timeout(Duration::from_secs(15), worker)
                .await
                .context("Chet history did not drain before the stop deadline")?;
            task.take();
            finished.context("Chet history task failed")?;
        }
        Ok(())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.state.draining.store(true, Ordering::Release);
    }
}

/// Observe the whole stream even when writing a single receipt is blocked.
/// A completion stays listed as working until either its append succeeds
/// or the failure flag is visible.
async fn observe(
    mut source: broadcast::Receiver<AnalystLifecycleEvent>,
    commands: &mpsc::Sender<HistoryCommand>,
    state: &State,
    events: &broadcast::Sender<AnalystLifecycleEvent>,
) {
    use broadcast::error::RecvError;
    loop {
        let event = match source.recv().await {
            Ok(AnalystLifecycleEvent::Retired) | Err(RecvError::Closed) => break,
            Err(RecvError::Lagged(_)) => {
                state.failure();
                let _ = events.send(AnalystLifecycleEvent::NeedsAttention {
                    code: "analyst_event_gap",
                });
                continue;
            }
            Ok(event) => event,
        };
        if matches!(event, AnalystLifecycleEvent::Started { .. }) {
            state.materialized.store(true, Ordering::Release);
        }
        if let AnalystLifecycleEvent::Completed { delegation_ids, .. } = &event {
            state
                .settling
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(delegation_ids.iter().cloned());
        }
        if is_history_event(&event)
            && commands
                .try_send(HistoryCommand::Lifecycle(event.clone()))
                .is_err()
        {
            state.failure();
            state.settled(&event);
        }
        let _ = events.send(event);
    }
    let _ = commands
        .send(HistoryCommand::Lifecycle(AnalystLifecycleEvent::Retired))
        .await;
}

async fn save(
    mut commands: mpsc::Receiver<HistoryCommand>,
    mut recorder: Recorder,
    state: &State,
    events: &broadcast::Sender<AnalystLifecycleEvent>,
) {
    while let Some(command) = commands.recv().await {
        if matches!(
            command,
            HistoryCommand::Lifecycle(AnalystLifecycleEvent::Retired)
        ) {
            break;
        }
        let saved = recorder.record(&command).await.is_ok();
        if !saved {
            state.failure();
        }
        let HistoryCommand::Lifecycle(
            event @ AnalystLifecycleEvent::Completed {
                source,
                turn_id,
                delegation_ids,
                status,
                result,
                ..
            },
        ) = &command
        else {
            continue;
        };
        let source_failed = *source != AnalystCompletionSource::HostUnconfirmed
            && delegation_ids
                .iter()
                .any(|key| key.starts_with("voice-result:"))
            && cccc_core::voice_notifications::processed(
                &recorder.home,
                delegation_ids,
                &recorder.generation,
                turn_id,
                &notification_result_text(status, result),
            )
            .is_err();
        let group_failed = saved && recorder.project_group_result(event).await.is_err();
        if source_failed || group_failed {
            tracing::warn!("Chet Voice result could not be confirmed");
            let _ = events.send(AnalystLifecycleEvent::NeedsAttention {
                code: "actor_result_return_failed",
            });
        }
        state.settled(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experimental_codex_voice::{AnalystTurnOrigin, TurnReceipt};

    async fn voice_turn_without_daemon(
        home: &HomeLayout,
    ) -> (Writer, broadcast::Sender<AnalystLifecycleEvent>, Uuid) {
        let (source, receiver) = broadcast::channel(8);
        let writer = Writer::listen(home, "generation", receiver);
        let mut projection = writer.subscribe();
        let key = "realtime:a:001";
        let id = voice_input_id("generation", key);
        writer
            .record_voice(
                key.to_owned(),
                VoiceDelegation {
                    call_id: "a".into(),
                    delegation_id: key.into(),
                    text: "fixture".into(),
                },
            )
            .await
            .expect("register voice input");
        source
            .send(AnalystLifecycleEvent::Started {
                receipt: TurnReceipt {
                    delegation_id: key.into(),
                    thread_id: "thread".into(),
                    turn_id: "turn".into(),
                },
                origin: AnalystTurnOrigin::RealtimeVoice,
            })
            .expect("started");
        source
            .send(AnalystLifecycleEvent::Completed {
                source: AnalystCompletionSource::Runtime,
                turn_id: "turn".into(),
                delegation_id: key.into(),
                delegation_ids: vec![key.into()],
                status: "completed".into(),
                error: String::new(),
                result: "answer".into(),
                speakable: true,
            })
            .expect("completed");
        tokio::time::timeout(Duration::from_secs(2), async {
            assert!(matches!(
                projection.recv().await,
                Ok(AnalystLifecycleEvent::Started { .. })
            ));
            assert!(matches!(
                projection.recv().await,
                Ok(AnalystLifecycleEvent::Completed { .. })
            ));
        })
        .await
        .expect("no daemon needed for the live projection");
        assert!(writer.materialized());
        assert_eq!(writer.settling(), [key]);
        assert_eq!(writer.voice_map().get(key), Some(&id));
        assert!(!writer.failed());
        (writer, source, id)
    }

    #[tokio::test]
    async fn retained_voice_turn_settles_in_order_after_a_gap_and_a_lost_acknowledgement() {
        use cccc_core::chet_history::{Record, Store};
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let dir = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(dir.path().join("cccc")).expect("home");
        home.initialize().expect("initialize");
        let (writer, source, id) = voice_turn_without_daemon(&home).await;
        // Publish the daemon address only after the Runtime has completed.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        cccc_core::fs::write_json(&cccc_client::address_path(&home), &json!({
            "v":1, "transport":"tcp","host":"127.0.0.1","port":listener.local_addr().expect("address").port(),
            "pid":std::process::id(),"version":"test","ts":"test"
        })).expect("publish");
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut lost_ack = None;
            for (index, expected) in [
                "chet_history_voice_delegation",
                "chet_history_receipt",
                "chet_history_result",
                "chet_history_result",
            ]
            .into_iter()
            .enumerate()
            {
                let mut stream = BufReader::new(listener.accept().await.expect("accept").0);
                let mut line = String::new();
                stream.read_line(&mut line).await.expect("read request");
                let request: DaemonRequest = serde_json::from_str(&line).expect("decode");
                assert_eq!(request.op, expected);
                let reply = crate::handle_request(&home, &request);
                assert!(reply.ok);
                if index == 2 {
                    lost_ack = Some(request);
                    continue;
                }
                if index == 3 {
                    assert_eq!(Some(request), lost_ack);
                    assert_eq!(reply.result["registration"], "existing");
                }
                let mut data = serde_json::to_vec(&reply).expect("reply");
                data.push(b'\n');
                stream.write_all(&data).await.expect("write response");
            }
        })
        .await
        .expect("retained facts reconnected");
        source.send(AnalystLifecycleEvent::Retired).expect("retire");
        writer.finish().await.expect("drained");
        assert!(!writer.failed());
        assert!(writer.settling().is_empty() && writer.voice_map().is_empty());
        let facts = Store::new(home.root())
            .find_input(id)
            .expect("lookup")
            .expect("records");
        assert!(matches!(
            &facts[..],
            [
                Record::VoiceDelegation { .. },
                Record::Receipt { .. },
                Record::Result { .. }
            ]
        ));
    }

    #[tokio::test]
    async fn explicit_stop_does_not_wait_for_a_replacement_daemon() {
        let dir = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(dir.path().join("cccc")).expect("home");
        let (writer, source, _) = voice_turn_without_daemon(&home).await;
        source.send(AnalystLifecycleEvent::Retired).expect("stop");
        tokio::time::timeout(Duration::from_secs(3), writer.finish())
            .await
            .expect("bounded stop")
            .expect("writer finished");
        assert!(writer.failed());
        assert!(writer.settling().is_empty());
    }

    #[test]
    fn projects_only_correlated_inputs_and_keeps_receipt_distinct_from_result() {
        let id = Uuid::new_v4();
        let turn = TurnReceipt {
            delegation_id: format!("chet-input:{id}"),
            thread_id: "thread".into(),
            turn_id: "turn".into(),
        };
        let started = AnalystLifecycleEvent::Started {
            receipt: turn,
            origin: AnalystTurnOrigin::Terminal,
        };
        let voice = HashMap::new();
        let (op, receipt) = operations("generation", &started, &voice)
            .pop()
            .expect("receipt");
        assert_eq!(op, "chet_history_receipt");
        assert_eq!(receipt["input_id"], id.to_string());
        assert_eq!(receipt["receipt"]["turn_id"], "turn");
        let done = AnalystLifecycleEvent::Completed {
            source: AnalystCompletionSource::Runtime,
            turn_id: "turn".into(),
            delegation_id: format!("chet-input:{id}"),
            delegation_ids: vec!["not-a-chet-input".into(), format!("chet-input:{id}")],
            status: "completed".into(),
            error: String::new(),
            result: "answer".into(),
            speakable: false,
        };
        let (op, result) = operations("generation", &done, &voice)
            .pop()
            .expect("result");
        assert_eq!(op, "chet_history_result");
        assert_eq!(result["input_ids"], json!([id]));
        assert_eq!(result["outcome"]["text"], "answer");
        assert_eq!(
            operations("generation", &done, &voice),
            operations("generation", &done, &voice)
        );
    }

    #[test]
    fn mixed_text_and_voice_turn_has_one_result_per_correlated_input() {
        let text = Uuid::new_v4();
        let voice_id = Uuid::new_v4();
        let voice = HashMap::from([("voice-raw".to_owned(), voice_id)]);
        let done = AnalystLifecycleEvent::Completed {
            source: AnalystCompletionSource::Runtime,
            turn_id: "turn".into(),
            delegation_id: "voice-raw".into(),
            delegation_ids: vec!["voice-raw".into(), format!("chet-input:{text}")],
            status: "completed".into(),
            error: String::new(),
            result: "answer".into(),
            speakable: true,
        };
        let records = operations("generation", &done, &voice);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].1["input_ids"], json!([voice_id]));
        assert_eq!(records[1].1["input_ids"], json!([text]));
        assert_ne!(records[0].1["id"], records[1].1["id"]);
    }

    #[test]
    fn host_delivery_failure_does_not_become_a_runtime_result() {
        let input = Uuid::new_v4();
        let event = |source| AnalystLifecycleEvent::Completed {
            source,
            turn_id: "host".into(),
            delegation_id: format!("chet-input:{input}"),
            delegation_ids: vec![format!("chet-input:{input}")],
            status: "failed".into(),
            error: "no receipt".into(),
            result: String::new(),
            speakable: false,
        };
        let voice = HashMap::new();
        assert!(
            operations(
                "generation",
                &event(AnalystCompletionSource::HostUnconfirmed),
                &voice
            )
            .is_empty()
        );
        let records = operations(
            "generation",
            &event(AnalystCompletionSource::HostNotStarted),
            &voice,
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].0, "chet_history_not_started");
        assert_eq!(records[0].1["reason"], "cancelled");
    }

    #[tokio::test]
    async fn uncertain_and_ambiguous_group_completions_do_not_create_voice_results() {
        let dir = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(dir.path().join("cccc")).expect("home");
        let id = Uuid::new_v4();
        let key = format!("chet-group:{id}");
        let event = |source| AnalystLifecycleEvent::Completed {
            source,
            turn_id: "turn".into(),
            delegation_id: key.clone(),
            delegation_ids: vec![key.clone()],
            status: "completed".into(),
            error: String::new(),
            result: "must not be published".into(),
            speakable: false,
        };
        persist_group_voice_result(
            &home,
            "generation",
            &event(AnalystCompletionSource::HostUnconfirmed),
            &HashMap::new(),
        )
        .await
        .expect("unconfirmed is not a result");
        assert!(!home.root().exists());

        persist_group_voice_result(
            &home,
            "generation",
            &event(AnalystCompletionSource::Runtime),
            &HashMap::new(),
        )
        .await
        .expect("an ordinary Group result needs no Voice state");
        assert!(!home.root().exists());

        let collision = HashMap::from([(key.clone(), Uuid::new_v4())]);
        assert!(
            persist_group_voice_result(
                &home,
                "generation",
                &event(AnalystCompletionSource::Runtime),
                &collision,
            )
            .await
            .is_err(),
            "an ambiguous provider ID must not be attributed to a Group input"
        );
        assert!(!home.root().exists());
    }
}
