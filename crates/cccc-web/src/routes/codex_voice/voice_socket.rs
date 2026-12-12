use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use cccc_contracts::codex_voice::VoiceProvider;
use cccc_core::chet_history::{Transcript, TranscriptRole};
use cccc_daemon::experimental_codex_voice::{
    AnalystCompletionSource, AnalystLifecycleEvent, CodexVoiceCall, VoiceDelegationAdmission,
    parse_provider_delegation_for, realtime_greeting_commands, realtime_notice_commands,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt::Display;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::AppState;

use super::realtime::{Connection, Realtime};
use super::voice_relay::RelayWork;

const MAX_BROWSER_EVENT_BYTES: usize = 128 * 1024;
const RECORDING_LEASE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(10);
type TranscriptWrite = (Uuid, Transcript);
type TranscriptReceipt = (Uuid, &'static str);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserTranscript {
    #[serde(rename = "type")]
    kind: String,
    id: Uuid,
    turn_id: String,
    seq: u64,
    role: TranscriptRole,
    text: String,
    final_update: bool,
    complete: bool,
}

fn transcript_writer(
    state: &AppState,
) -> (
    mpsc::Sender<TranscriptWrite>,
    mpsc::Receiver<TranscriptReceipt>,
) {
    let (sender, mut receiver) = mpsc::channel::<TranscriptWrite>(32);
    let (receipts, received) = mpsc::channel(32);
    let client = cccc_client::DaemonClient::new(state.home.clone())
        .without_voice_origin()
        .with_timeout(Duration::from_secs(5));
    let sessions = Arc::clone(&state.codex_voice);
    tokio::spawn(async move {
        while let Some((id, transcript)) = receiver.recv().await {
            let args = json!({"by":"user","id":id,"transcript":transcript});
            let result = match client
                .call(&cccc_contracts::DaemonRequest {
                    v: 1,
                    op: "chet_history_transcript".into(),
                    args: args.as_object().expect("fixed object").clone(),
                })
                .await
            {
                Ok(response)
                    if response.ok
                        && response.result["registration"]
                            .as_str()
                            .is_some_and(|value| matches!(value, "inserted" | "existing")) =>
                {
                    "saved"
                }
                Ok(response)
                    if !response.ok
                        && response.error.as_ref().is_some_and(|error| {
                            matches!(
                                error.code.as_str(),
                                "invalid_args" | "chet_history_id_conflict"
                            )
                        }) =>
                {
                    "not_saved"
                }
                _ => "unconfirmed",
            };
            if result != "saved" {
                sessions.mark_chet_history_write_failed();
            }
            // If the socket closed, continue draining already accepted records;
            // the browser correctly treats any missing receipt as unconfirmed.
            let _ = receipts.send((id, result)).await;
        }
    });
    (sender, received)
}

struct RecordingLeaseHeartbeat {
    failure: oneshot::Receiver<String>,
    task: JoinHandle<()>,
}

impl RecordingLeaseHeartbeat {
    fn start(call: Arc<CodexVoiceCall>, generation: String) -> Self {
        Self::start_with(RECORDING_LEASE_HEARTBEAT_INTERVAL, move || {
            call.heartbeat(&generation)
        })
    }

    fn start_with<F, E>(interval: Duration, mut heartbeat: F) -> Self
    where
        F: FnMut() -> Result<(), E> + Send + 'static,
        E: Display + Send + 'static,
    {
        let (failure_sender, failure) = oneshot::channel();
        let task = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticker.tick().await;
                // A file lock can outlast a socket request. Keep it off the
                // async worker even on a single-worker Web host.
                let joined = tokio::task::spawn_blocking(move || {
                    let result = heartbeat().map_err(|error| error.to_string());
                    (heartbeat, result)
                })
                .await;
                let (next_heartbeat, result) = match joined {
                    Ok(result) => result,
                    Err(_) => {
                        let _ = failure_sender
                            .send("recording lease heartbeat worker failed".to_owned());
                        return;
                    }
                };
                heartbeat = next_heartbeat;
                if let Err(error) = result {
                    let _ = failure_sender.send(error);
                    return;
                }
            }
        });
        Self { failure, task }
    }

    async fn failed(&mut self) -> String {
        (&mut self.failure)
            .await
            .unwrap_or_else(|_| "recording lease heartbeat task stopped unexpectedly".to_owned())
    }

    async fn stop(mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
    }
}

impl Drop for RecordingLeaseHeartbeat {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(super) async fn serve(
    mut socket: WebSocket,
    state: AppState,
    attachment: crate::codex_voice::SessionAttachment,
    principal: crate::auth::Principal,
) {
    let started = Instant::now();
    let session = Arc::clone(attachment.session());
    let info = session.info();
    let generation = info.generation.clone();
    let call = Arc::clone(session.call());
    if !principal.current_admin(&state.home).unwrap_or(false) {
        finish(&state, attachment).await;
        return;
    }
    let mut realtime = session
        .realtime()
        .map(|binding| Realtime::new(&binding.current().0.view));
    let mut relay = RelayWork::new();
    let mut ledger = realtime
        .as_ref()
        .map(|_| state.ledger_events.subscribe_global());
    let mut lifecycle_events = None;
    let mut lifecycle_generation = None;
    let mut shutdown = state.shutdown.subscribe();
    // Analyst admission can outlast the recording TTL, so renewal must not share its event loop.
    let mut lease_heartbeat = RecordingLeaseHeartbeat::start(Arc::clone(&call), generation.clone());
    let mut socket_heartbeat = tokio::time::interval(RECORDING_LEASE_HEARTBEAT_INTERVAL);
    let mut control_tick = tokio::time::interval(Duration::from_millis(500));
    let mut notification_status = session.notification_status();
    let (transcripts, mut transcript_receipts) = transcript_writer(&state);
    control_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut output_failed = false;
    socket_heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    if !send_json(
        &mut socket,
        json!({"type":"ready","call":super::payload::info_value(info.clone())}),
    )
    .await
    {
        log_disconnect(
            &generation,
            info.analyst_generation.as_deref(),
            "ready_write_failed",
            started,
            None,
        );
        lease_heartbeat.stop().await;
        finish(&state, attachment).await;
        return;
    }
    // A Group input may have paused notifications before this socket was
    // attached. A new watch receiver treats that value as already seen, so
    // send the current paused state once before waiting for changes.
    let already_paused = *notification_status.borrow_and_update();
    if already_paused
        && !send_json(
            &mut socket,
            json!({"type":"notification_status", "paused":true}),
        )
        .await
    {
        log_disconnect(
            &generation,
            info.analyst_generation.as_deref(),
            "notification_status_write_failed",
            started,
            None,
        );
        lease_heartbeat.stop().await;
        finish(&state, attachment).await;
        return;
    }
    let greeting = if realtime.is_some() {
        realtime_notice_commands(crate::codex_voice::realtime::GREETING)
    } else {
        realtime_greeting_commands(call.application_context())
    };
    for command in greeting {
        if !send_provider_command(&mut socket, command).await {
            log_disconnect(
                &generation,
                info.analyst_generation.as_deref(),
                "greeting_write_failed",
                started,
                None,
            );
            lease_heartbeat.stop().await;
            finish(&state, attachment).await;
            return;
        }
    }

    if realtime.is_none() {
        session.start_notifications(
            state.home.clone(),
            state.ledger_events.clone(),
            principal.clone(),
        );
    }
    let mut end_reason = "browser_write_failed";
    let mut close_code = None;
    let connection_ended = || {
        if !principal.current_admin(&state.home).unwrap_or(false) {
            Some("authorization_lost")
        } else if !session.info().connected {
            Some("call_stopped")
        } else {
            None
        }
    };
    'session: loop {
        let analyst = call.analyst();
        let bound_generation = analyst.as_ref().map(|analyst| analyst.generation());
        if lifecycle_generation.as_deref() != bound_generation {
            if realtime.is_some() && bound_generation.is_none() && lifecycle_generation.is_some() {
                if !principal.current_admin(&state.home).unwrap_or(false) {
                    end_reason = "authorization_lost";
                    break;
                }
                let info = session.info();
                if !info.connected {
                    end_reason = "call_stopped";
                    break;
                }
                if !send_json(
                    &mut socket,
                    json!({"type":"call_updated", "call":super::payload::info_value(info)}),
                )
                .await
                {
                    break;
                }
            }
            lifecycle_events = analyst
                .as_ref()
                .map(|analyst| analyst.subscribe_lifecycle());
            lifecycle_generation = bound_generation.map(str::to_owned);
        }
        tokio::select! {
            output = relay.next() => {
                if let Some(reason) = connection_ended() {
                    end_reason = reason;
                    break;
                }
                if !send_json(&mut socket, output.browser).await { break; }
                for command in realtime_notice_commands(&output.provider) {
                    if !send_provider_command(&mut socket, command).await { break 'session; }
                }
                if let Some(realtime) = realtime.as_mut() {
                    let mut conn = Connection { socket: &mut socket, state: &state, session: &session, relay: &mut relay, principal: &principal };
                    if let Err(reason) = realtime.flush_replies(&mut conn).await { end_reason = reason; break; }
                }
            }
            finished = async {
                match realtime.as_mut() {
                    Some(realtime) => realtime.next_chet().await,
                    None => std::future::pending().await,
                }
            } => {
                let mut conn = Connection { socket: &mut socket, state: &state, session: &session, relay: &mut relay, principal: &principal };
                if let Err(reason) = realtime.as_mut().expect("formal Chet submission").settle_chet(&mut conn, finished).await {
                    end_reason = reason;
                    break;
                }
            }
            event = async {
                match ledger.as_mut() {
                    Some(ledger) => ledger.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                match event {
                    Ok(event) => {
                        if !principal.current_admin(&state.home).unwrap_or(false) {
                            end_reason = "authorization_lost";
                            break;
                        }
                        if !session.info().connected { end_reason = "call_stopped"; break; }
                        let mut conn = Connection { socket: &mut socket, state: &state, session: &session, relay: &mut relay, principal: &principal };
                        if let Err(reason) = realtime.as_mut().expect("formal reply observer").observe_reply(&mut conn, event).await {
                            end_reason = reason;
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => { ledger = None; }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                }
            }
            Some((id, result)) = transcript_receipts.recv() => {
                if !send_json(&mut socket, json!({"type":"transcript_receipt","id":id,"result":result})).await { break; }
            }
            changed = notification_status.changed() => {
                if changed.is_err() { end_reason = "notification_stream_closed"; break; }
                let paused = *notification_status.borrow_and_update();
                if !send_json(&mut socket, json!({"type":"notification_status", "paused":paused})).await { break; }
            }
            _ = control_tick.tick() => {
                if !principal.current_admin(&state.home).unwrap_or(false) { end_reason = "authorization_lost"; break; }
                if !session.info().connected { end_reason = "call_stopped"; break; }
                if let Some(realtime) = realtime.as_mut() {
                    let mut conn = Connection { socket: &mut socket, state: &state, session: &session, relay: &mut relay, principal: &principal };
                    if let Err(reason) = realtime.poll(&mut conn).await {
                        end_reason = reason;
                        break;
                    }
                    if let Err(reason) = realtime.scan_reports(&mut conn).await {
                        end_reason = reason;
                        break;
                    }
                    if !realtime.can_report() || *notification_status.borrow() { continue; }
                } else if let Some(runtime) = session.analyst() {
                    for (id, mut command) in runtime.manual_results_for_call(&generation) {
                        if info.provider == VoiceProvider::Grok {
                            command["_cccc_report_id"] = Value::String(id.clone());
                        }
                        if !send_provider_command(&mut socket, command).await { break 'session; }
                        runtime.manual_result_projected(&id);
                    }
                } else {
                    continue;
                }
                let report_window = realtime.as_ref().and_then(super::realtime::Realtime::report_window);
                match send_notification_results(&mut socket, &state.home, &session, report_window).await {
                    Ok(()) => output_failed = false,
                    Err(error) if !output_failed => {
                        output_failed = true;
                        tracing::warn!(%error, "Voice notification output failed; source references retained");
                        let _ = send_error(&mut socket, "actor_result_return_failed", "A message update could not be returned. Its source message is retained.").await;
                    }
                    Err(_) => {}
                }
            }
            _ = shutdown.recv() => { end_reason = "server_shutdown"; break; },
            error = lease_heartbeat.failed() => {
                if !session.info().connected { end_reason = "call_stopped"; break; }
                end_reason = "recording_lease_lost";
                tracing::warn!(%error, "Codex Voice recording lease heartbeat failed");
                let _ = send_error(&mut socket, "recording_lease_lost", "The Codex Voice recording lease was lost.").await;
                break;
            }
            _ = socket_heartbeat.tick() => {
                // Keep proxy and browser stacks from reclaiming an otherwise idle connection.
                if !send_json(&mut socket, json!({"type":"heartbeat"})).await { break; }
            }
            browser = socket.recv() => {
                if let Some(reason) = connection_ended() { end_reason = reason; break; }
                let browser = match browser {
                    Some(Ok(browser)) => browser,
                    Some(Err(_)) => { end_reason = "browser_read_failed"; break; },
                    None => { end_reason = "browser_stream_ended"; break; },
                };
                let text = match browser {
                    Message::Text(text) => text,
                    Message::Close(frame) => {
                        end_reason = "browser_close";
                        close_code = frame.map(|frame| frame.code);
                        break;
                    },
                    _ => continue,
                };
                if text.len() > MAX_BROWSER_EVENT_BYTES {
                    end_reason = "event_too_large";
                    let _ = send_error(&mut socket, "event_too_large", "Codex Voice browser event is oversized.").await;
                    break;
                }
                let value: Value = match serde_json::from_str(&text) {
                    Ok(value) => value,
                    Err(_) => {
                        if !send_error(&mut socket, "invalid_event", "Codex Voice browser event must be JSON.").await { break; }
                        continue;
                    }
                };
                if let Some(realtime) = realtime.as_mut()
                    && matches!(value["type"].as_str(), Some("media_ready" | "switch_target" | "provider_turn" | "provider_receipt" | "provider_event"))
                {
                    let mut conn = Connection { socket: &mut socket, state: &state, session: &session, relay: &mut relay, principal: &principal };
                    if let Err(reason) = realtime.browser(&mut conn, &value).await {
                        end_reason = reason;
                        break;
                    }
                    continue;
                }
                match value["type"].as_str().unwrap_or_default() {
                    "transcript" => {
                        let parsed = serde_json::from_value::<BrowserTranscript>(value.clone());
                        let valid = parsed.ok().filter(|part| {
                            part.kind == "transcript" && !part.id.is_nil() && !part.turn_id.trim().is_empty()
                                && part.turn_id.len() <= 256 && part.seq > 0 && part.text.len() <= 32 * 1024
                                && (!part.complete || part.final_update)
                        });
                        if let Some(part) = valid {
                            let id = part.id;
                            let may_save = realtime.as_ref().map_or(analyst.is_some(), |voice| {
                                voice.can_save_transcript(&part.turn_id, &part.role, &part.text, part.complete)
                            });
                            let record = Transcript {
                                call_id: generation.clone(), turn_id: part.turn_id, seq: part.seq,
                                role: part.role, text: part.text, final_update: part.final_update,
                                complete: part.complete,
                            };
                            if !may_save || transcripts.try_send((id, record)).is_err() {
                                if may_save { state.codex_voice.mark_chet_history_write_failed(); }
                                if !send_json(&mut socket, json!({"type":"transcript_receipt","id":id,"result":"not_saved"})).await { break; }
                            }
                        } else {
                            if realtime.is_none() && analyst.is_some() { state.codex_voice.mark_chet_history_write_failed(); }
                            if let Some(id) = value["id"].as_str() {
                                if !send_json(&mut socket, json!({"type":"transcript_receipt","id":id,"result":"not_saved"})).await { break; }
                            } else if !send_error(&mut socket, "invalid_transcript", "Voice transcript could not be recorded.").await { break; }
                        }
                    }
                    "notification_output_submitted" if analyst.is_some() || realtime.is_some() => {
                        if let Some(id) = value["result_id"].as_str().filter(|id| id.len() <= 256)
                            && let Err(error) = cccc_core::voice_notifications::output_submitted(&state.home, id, &generation)
                        {
                            tracing::warn!(%error, "invalid Voice output submission observation");
                        } else if let Some(id) = value["result_id"].as_str().filter(|id| id.len() <= 256) {
                            tracing::info!(%generation, result_id = id, "Voice notification submitted to provider");
                        }
                    }
                    "notification_output_not_submitted" if analyst.is_some() || realtime.is_some() => {
                        if let Ok(ids) = serde_json::from_value::<Vec<String>>(value["result_ids"].clone())
                            && let Err(error) = cccc_core::voice_notifications::output_not_submitted(&state.home, &ids, &generation)
                        {
                            tracing::warn!(%error, "invalid unsent Voice output observation");
                        }
                    }
                    "provider_error" => {
                        log_provider_error(&generation, &value["error"]);
                    }
                    "provider_receipt" => {
                        // Browser transport diagnostics only: these counters neither
                        // authorize Analyst work nor prove that every fact was spoken.
                        tracing::info!(
                            %generation,
                            sent = value["sent"].as_u64(),
                            acknowledged = value["acknowledged"].as_u64(),
                            pending = value["pending"].as_u64(),
                            speech_turns_completed = value["speech_turns_completed"].as_u64(),
                            queued = value["queued"].as_u64(),
                            buffered_bytes = value["buffered_bytes"].as_u64(),
                            prepare_failures = value["prepare_failures"].as_u64(),
                            blocked = value["blocked"].as_str().filter(|reason| matches!(*reason, "preparing" | "retrying" | "connection" | "backpressure")),
                            "Codex Voice provider delivery receipt"
                        );
                    }
                    "notification_output_submitted" | "notification_output_not_submitted" | "provider_turn" | "media_ready" => {},
                    "provider_event" => {
                        if analyst.is_none() {
                            // No payload parsing, logging or execution in a persona call.
                            tracing::debug!(%generation, "Ignored provider event in persona call");
                            continue;
                        }
                        let provider_event = &value["event"];
                        let provider = match parse_provider_delegation_for(call.provider(), provider_event) {
                            Ok(provider) => provider,
                            Err(error) => {
                                tracing::warn!(%error, "invalid Realtime delegation event");
                                if let Some(id) = provider_event["call_id"].as_str().filter(|id| !id.is_empty() && id.len() <= 256)
                                    && !send_delegation_receipt(&mut socket, call.provider(), id, false).await { break; }
                                if !send_error(&mut socket, "invalid_provider_event", "Codex Voice received an invalid delegation event.").await { break; }
                                continue;
                            }
                        };
                        let Some(provider) = provider else { continue; };
                        let conversation = match value.get("context") {
                            Some(context) => serde_json::from_value::<cccc_contracts::codex_voice::VoiceHandoffContext>(context.clone()),
                            None => Ok(Default::default()),
                        };
                        let conversation = match conversation {
                            Ok(context) => context,
                            Err(_) => {
                                if !send_delegation_receipt(&mut socket, call.provider(), &provider.id, false).await { break; }
                                if !send_error(&mut socket, "invalid_provider_event", "Realtime Voice received invalid conversation context.").await { break; }
                                continue;
                            }
                        };
                        if session.analyst().expect("assistant call").restart_required() {
                            if !send_delegation_receipt(&mut socket, call.provider(), &provider.id, false).await { break; }
                            if !send_error(&mut socket, "chet_restart_required", "Restart Chet to apply its updated Runtime Profile.").await { break; }
                            continue;
                        }
                        // Record what the Voice provider asked the Analyst to do;
                        // it is distinct from the user's spoken transcript. Queue
                        // this before admission so lifecycle facts stay correlated.
                        if !session.analyst().expect("assistant call")
                            .record_voice_delegation(call.provider(), &generation, &provider).await {
                            state.codex_voice.mark_chet_history_write_failed();
                        }
                        match call.route_provider_event(&generation, provider_event, &conversation).await {
                            Ok(Some(VoiceDelegationAdmission::NativeInput { delegation_id, text })) => {
                                let delivery = session.analyst().expect("assistant call").submit_native_voice_input(&delegation_id, &text).await;
                                if !matches!(delivery, Ok(true)) {
                                    let rolled_back = call
                                        .reject_native_delegation(&generation, &delegation_id)
                                        .await
                                        .unwrap_or(true);
                                    // A failing terminal write can race the Runtime's authoritative
                                    // input echo. Once correlated, the delegation was accepted and
                                    // must neither be rejected nor replayed.
                                    if !rolled_back {
                                        if !send_delegation_receipt(&mut socket, call.provider(), &provider.id, true).await { break; }
                                        continue;
                                    }
                                    let error = match delivery {
                                        Ok(false) => "the native Runtime terminal rejected the input".to_owned(),
                                        Err(error) => error.to_string(),
                                        Ok(true) => unreachable!(),
                                    };
                                    tracing::warn!(%error, %delegation_id, "Voice Analyst native input delivery failed");
                                    if !send_delegation_receipt(&mut socket, call.provider(), &provider.id, false).await { break; }
                                    for command in realtime_notice_commands(
                                        "I couldn't confirm that request was received. Please check my activity in CCCC.",
                                    ) {
                                        if !send_provider_command(&mut socket, command).await { break 'session; }
                                    }
                                    if !send_error(
                                        &mut socket,
                                        "analyst_delivery_failed",
                                        "Chet could not confirm that the request was accepted.",
                                    ).await { break; }
                                } else if !send_delegation_receipt(&mut socket, call.provider(), &provider.id, true).await { break; }
                            }
                            Ok(Some(VoiceDelegationAdmission::Turn(_)
                                | VoiceDelegationAdmission::NativeInputPending | VoiceDelegationAdmission::Queued{..}))
                            | Ok(None) => {
                                if !send_delegation_receipt(&mut socket, call.provider(), &provider.id, true).await { break; }
                            }
                            Err(error) => {
                                if !send_delegation_receipt(&mut socket, call.provider(), &provider.id, false).await { break; }
                                for command in realtime_notice_commands(
                                    "I couldn't confirm that request was received. Please check my activity in CCCC.",
                                ) {
                                    if !send_provider_command(&mut socket, command).await { break 'session; }
                                }
                                tracing::warn!(%error, "Voice Analyst investigation delivery failed");
                                if !send_error(
                                    &mut socket,
                                    "analyst_delivery_failed",
                                    "Chet could not confirm that the request was accepted.",
                                ).await { break; }
                            }
                        }
                    }
                    "cancel_current" | "cancel" if analyst.is_none() => {},
                    "cancel_current" | "cancel" => match call.cancel_current(&generation).await {
                        Ok(true) => {
                            if !send_json(&mut socket, json!({"type":"analyst_cancelling"})).await { break; }
                        }
                        Ok(false) => {
                            if !send_error(&mut socket, "analyst_not_working", "Chet has no active work.").await { break; }
                        }
                        Err(error) => {
                            tracing::warn!(%error, "Voice Analyst cancellation failed");
                            if !send_error(&mut socket, "cancel_failed", "Chet could not cancel the current work.").await { break; }
                        }
                    },
                    "heartbeat" => {
                        if !send_json(&mut socket, json!({"type":"heartbeat"})).await { break; }
                    }
                    "stop" => { end_reason = "client_stop"; break; },
                    _ => {
                        if !send_error(&mut socket, "invalid_event", "Unknown Codex Voice browser event.").await { break; }
                    }
                }
            }
            lifecycle = async {
                match lifecycle_events.as_mut() {
                    Some(events) => events.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                if let Some(reason) = connection_ended() {
                    end_reason = reason;
                    break;
                }
                if realtime.is_some() {
                    if session.info().analyst_generation != lifecycle_generation {
                        continue;
                    }
                    let lost: Option<(&str, &str)> = match &lifecycle {
                        Ok(AnalystLifecycleEvent::NeedsAttention { code }) => Some((
                            code, "Chet encountered an incompatible approval or protocol request.",
                        )),
                        Ok(AnalystLifecycleEvent::Disconnected)
                        | Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            Some(("analyst_disconnected", "Chet disconnected."))
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => Some((
                            "analyst_event_gap", "Chet's activity stream lost state.",
                        )),
                        _ => None,
                    };
                    if let Some((code, message)) = lost {
                        if let Some(analyst) = &analyst {
                            session.detach_realtime_analyst(analyst.generation());
                        }
                        lifecycle_events = None;
                        lifecycle_generation = None;
                        if !send_json(&mut socket, json!({
                            "type":"call_updated", "call":super::payload::info_value(session.info()),
                        })).await || !send_error(&mut socket, code, message).await { break; }
                        continue;
                    }
                }
                match lifecycle {
                Ok(AnalystLifecycleEvent::Queued{delegation_id,position})=>{
                    if !send_json(&mut socket,json!({"type":"analyst_queued","delegation_id":delegation_id,"position":position})).await { break; }
                }
                Ok(AnalystLifecycleEvent::Started { receipt, origin }) => {
                    if origin.speakable() {
                        call.follow_analyst_turn(&receipt).await;
                    }
                    if !send_json(&mut socket, json!({"type":"analyst_working"})).await { break; }
                }
                Ok(AnalystLifecycleEvent::Associated { receipt, origin }) => {
                    if origin.speakable() {
                        call.follow_analyst_turn(&receipt).await;
                    }
                    if !send_json(&mut socket, json!({"type":"analyst_working"})).await { break; }
                }
                Ok(AnalystLifecycleEvent::Progress { turn_id, text, speakable }) => {
                    if speakable {
                        if !send_json(&mut socket, json!({"type":"analyst_progress","text":text})).await { break; }
                        if realtime.is_some() { continue; }
                        match call.project_analyst_delta(&generation, &turn_id, &text).await {
                            Ok(commands) => for command in commands {
                                if !send_provider_command(&mut socket, command).await { break 'session; }
                            },
                            Err(error) => {
                                tracing::warn!(%error, "Voice Analyst progress projection failed");
                                end_reason = "analyst_projection_failed";
                                let _ = send_error(&mut socket, "analyst_projection_failed", "Chet's result could not be returned to the voice conversation.").await;
                                break;
                            }
                        }
                    }
                }
                Ok(AnalystLifecycleEvent::Completed { source, turn_id, delegation_id, delegation_ids, status, result, speakable, .. }) => {
                    // Source-bearing turns take one durable path, including mixed user answers.
                    // The warm monitor also records them after a call stops; insertion is idempotent.
                    let has_sources = delegation_ids.iter().any(|id| id.starts_with("voice-result:"));
                    if has_sources {
                        if source != AnalystCompletionSource::HostUnconfirmed
                            && let Err(error) = cccc_core::voice_notifications::processed(
                                &state.home, &delegation_ids, analyst.expect("assistant lifecycle").generation(), &turn_id,
                                &crate::codex_voice::notification_result_text(&status, &result),
                            )
                        {
                            tracing::warn!(%error, "failed to persist source-bearing Voice result");
                            let _ = send_error(&mut socket, "actor_result_return_failed", "The message result could not be retained. Check its source messages.").await;
                        }
                        let _ = call.settle_without_projection(&generation, &turn_id).await;
                    }
                    let speakable = speakable && !has_sources && realtime.is_none();
                    if realtime.is_some() {
                        let _ = call.settle_without_projection(&generation, &turn_id).await;
                    }
                    if status == "completed" && !result.trim().is_empty() {
                        if speakable {
                            match call.take_final_projection(
                                &generation, &delegation_id, &turn_id, &result,
                            ).await {
                                Ok(Some(projection)) => for command in projection.commands {
                                    if !send_provider_command(&mut socket, command).await { break 'session; }
                                },
                                Ok(None) => {}
                                Err(error) => {
                                    tracing::warn!(%error, "Voice Analyst final projection failed");
                                    end_reason = "analyst_projection_failed";
                                    let _ = send_error(&mut socket, "analyst_projection_failed", "Chet's result could not be returned to the voice conversation.").await;
                                    break;
                                }
                            }
                        }
                        if !send_json(&mut socket, json!({"type":"analyst_result","text":result})).await { break; }
                    } else {
                        let _ = call.settle_without_projection(&generation, &turn_id).await;
                        if status == "result_too_large" && !send_error(
                            &mut socket,
                            "analyst_result_too_large",
                            "Chet's result is too long for voice. Check the activity or ask for a shorter answer.",
                        ).await { break; }
                        if speakable {
                            let notice = if source == AnalystCompletionSource::HostUnconfirmed {
                                "The outcome of the work could not be confirmed. Do not claim it succeeded or failed; please check Chet's activity in CCCC."
                            } else if status == "result_too_large" {
                                "The work finished, but the result is too long for voice. Do not present earlier partial updates as the complete result. The user can check the activity or ask for a shorter answer."
                            } else {
                                "The work did not complete. Please check Chet's activity in CCCC."
                            };
                            for command in realtime_notice_commands(notice) {
                                if !send_provider_command(&mut socket, command).await { break 'session; }
                            }
                        }
                    }
                    if !send_json(&mut socket, json!({"type":"analyst_terminal","status":status})).await { break; }
                }
                Ok(AnalystLifecycleEvent::NeedsAttention { code }) => {
                    end_reason = "analyst_needs_attention";
                    let _ = send_error(
                        &mut socket, code,
                        "Chet encountered an incompatible approval or protocol request.",
                    ).await;
                    break;
                }
                Ok(AnalystLifecycleEvent::Disconnected) => {
                    end_reason = "analyst_disconnected";
                    let _ = send_error(&mut socket, "analyst_disconnected", "Chet disconnected.").await;
                    break;
                }
                Ok(AnalystLifecycleEvent::Retired) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    end_reason = "analyst_event_gap";
                    tracing::warn!(
                        skipped,
                        "Codex Voice WebSocket fell behind Analyst lifecycle; closing the unreplayable stream"
                    );
                    let _ = send_error(
                        &mut socket,
                        "analyst_event_gap",
                        "Chet's activity stream lost state and must reconnect.",
                    ).await;
                    break;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => { end_reason = "analyst_stream_closed"; break; },
                }
            }
        }
    }
    if let Some(binding) = session.realtime() {
        binding
            .cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        // Cancel before a PTY write starts. Once admitted, let the holder
        // finish that input transaction before releasing the lease.
        drop(binding.admission.lock().await);
    }
    // The shutdown subscriber may retire the call before the socket loop
    // receives the same broadcast.
    if end_reason == "call_stopped"
        && matches!(
            shutdown.try_recv(),
            Ok(()) | Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))
        )
    {
        end_reason = "server_shutdown";
    }
    if matches!(end_reason, "call_stopped" | "server_shutdown") {
        // A slow or disconnected browser must not hold Web shutdown or lease cleanup.
        let frame = Message::Close(Some(CloseFrame {
            code: close_code::NORMAL,
            reason: end_reason.into(),
        }));
        let _ = tokio::time::timeout(Duration::from_millis(250), socket.send(frame)).await;
    }
    drop(realtime);
    drop(relay);
    // A member call can acquire or release Chet after the socket opens.
    log_disconnect(
        &generation,
        session.info().analyst_generation.as_deref(),
        end_reason,
        started,
        close_code,
    );
    lease_heartbeat.stop().await;
    finish(&state, attachment).await;
}

fn log_disconnect(
    generation: &str,
    analyst_generation: Option<&str>,
    code: &'static str,
    started: Instant,
    close_code: Option<u16>,
) {
    // One structural record per closed control stream, including normal closure,
    // to distinguish browser loss from an earlier Analyst failure. Never log
    // frame contents, peer close reasons, provider responses or credentials.
    let diagnostic = json!({
        "stage":"voice_control", "generation":generation, "analyst_generation":analyst_generation, "code":code,
        "close_code":close_code, "elapsed_ms":started.elapsed().as_millis() as u64,
        "time_unix_ms":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,
    });
    cccc_runtime::diagnostic(format_args!(
        "[cccc] Codex Voice control ended: {diagnostic}"
    ));
}

async fn finish(state: &AppState, attachment: crate::codex_voice::SessionAttachment) {
    let info = attachment.session().info();
    if let Err(error) = state.codex_voice.stop(&info.generation).await {
        tracing::warn!(%error, generation = %info.generation, "Codex Voice connection cleanup failed");
    }
    drop(attachment);
}

pub(super) async fn send_provider_command(socket: &mut WebSocket, command: Value) -> bool {
    send_json(socket, json!({"type":"provider_command","message":command})).await
}

async fn send_delegation_receipt(
    socket: &mut WebSocket,
    provider: cccc_contracts::codex_voice::VoiceProvider,
    call_id: &str,
    accepted: bool,
) -> bool {
    if provider != cccc_contracts::codex_voice::VoiceProvider::Grok {
        return true;
    }
    send_provider_command(
        socket,
        json!({"type":"cccc.delegation.receipt", "call_id":call_id, "accepted":accepted}),
    )
    .await
}

async fn send_notification_results(
    socket: &mut WebSocket,
    home: &cccc_core::HomeLayout,
    session: &crate::codex_voice::ActiveSession,
    report_window: Option<Arc<cccc_core::voice_notifications::DirectReportWindow>>,
) -> anyhow::Result<()> {
    use cccc_core::voice_notifications as store;
    let generation = session.call().generation();
    let formal = report_window.is_some();
    for result in store::snapshot(home)?.results {
        if result.output_call.is_some()
            || result.output_submitted
            || result.output_suppressed
            || formal != result.direct_source.is_some()
        {
            continue;
        }
        let reserved = if let Some(window) = report_window.clone() {
            super::realtime::with_report_lease(home, session.call(), move |home, generation| {
                store::reserve_direct_output(home, &window, &result.id, generation)
            })
            .await
            .map_err(anyhow::Error::msg)??
        } else {
            store::reserve_output(home, &result.id, generation)?
        };
        let Some(result) = reserved else {
            continue;
        };
        let text = if formal {
            // The browser pulls the current, authorized excerpt at actual submission time.
            "CCCC message to report".into()
        } else if let Some(text) = store::prepare_output(home, &result.id, generation)? {
            text
        } else {
            continue;
        };
        if !send_json(socket, json!({"type":"provider_command","result_id":result.id,"wait_for_idle":formal,
            "message":{"type":"session.context.append","channel":"speakable","content":[{"type":"input_text","text":text}]}})).await {
            anyhow::bail!("browser did not accept Voice output command");
        }
        tracing::info!(%generation, result_id = %result.id, "Voice notification sent to browser");
    }
    Ok(())
}

fn log_provider_error(generation: &str, error: &Value) {
    // Browser-reported transport diagnostics, not Analyst lifecycle authority.
    // Never log the provider explanation: it can quote user input or secrets.
    tracing::warn!(
        %generation,
        provider_code = provider_error_identifier(&error["code"]),
        provider_error_type = provider_error_identifier(&error["type"]),
        provider_event_id = provider_error_identifier(&error["event_id"]),
        provider_param = provider_error_identifier(&error["param"]),
        "Codex Realtime Voice provider error"
    );
}

fn provider_error_identifier(value: &Value) -> &str {
    let text = value.as_str().unwrap_or_default().trim();
    if !text.is_empty()
        && text.len() <= 128
        && text.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'[' | b']' | b'-')
        })
    {
        text
    } else {
        ""
    }
}

pub(super) async fn send_error(socket: &mut WebSocket, code: &str, message: &str) -> bool {
    send_json(
        socket,
        json!({"type":"error","code":code,"message":message}),
    )
    .await
}

pub(super) async fn send_json(socket: &mut WebSocket, value: Value) -> bool {
    socket
        .send(Message::Text(value.to_string().into()))
        .await
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    #[test]
    fn provider_error_log_has_call_identity_but_no_explanation_or_extra_payload() {
        let mut output = tempfile::tempfile().expect("diagnostic capture");
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(output.try_clone().expect("capture writer"))
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            log_provider_error(
                "voice-call-1",
                &json!({
                    "code":"rate_limit_exceeded",
                    "type":"invalid_request_error",
                    "event_id":"event-1",
                    "message":"private provider explanation",
                    "authorization":"private-token"
                }),
            );
        });
        output.rewind().expect("rewind diagnostic");
        let mut text = String::new();
        output.read_to_string(&mut text).expect("read diagnostic");
        for expected in [
            "voice-call-1",
            "rate_limit_exceeded",
            "invalid_request_error",
            "event-1",
        ] {
            assert!(text.contains(expected), "missing {expected}: {text}");
        }
        assert!(!text.contains("private"));
    }

    #[test]
    fn provider_error_identifiers_are_bounded_and_cannot_inject_log_lines() {
        for text in [
            "rate_limit_exceeded",
            "HTTP:429",
            "content[0].text",
            "event-ab_cd",
        ] {
            let value = json!(text);
            assert_eq!(provider_error_identifier(&value), text);
        }
        for value in [
            Value::Null,
            json!({"code":"nested"}),
            json!("x".repeat(129)),
            json!("bad\ninjected"),
            json!("Bearer private-value"),
            json!("https://example.com/?token=private-value"),
        ] {
            assert_eq!(provider_error_identifier(&value), "");
        }
    }

    #[tokio::test]
    async fn recording_lease_heartbeat_keeps_running_while_socket_work_waits() {
        let ticks = Arc::new(AtomicUsize::new(0));
        let reached_three_ticks = Arc::new(Notify::new());
        let observed_ticks = Arc::clone(&ticks);
        let observed_notification = Arc::clone(&reached_three_ticks);
        let heartbeat = RecordingLeaseHeartbeat::start_with(
            Duration::from_millis(5),
            move || -> Result<(), &'static str> {
                if observed_ticks.fetch_add(1, Ordering::SeqCst) + 1 == 3 {
                    observed_notification.notify_one();
                }
                Ok(())
            },
        );

        tokio::time::timeout(Duration::from_secs(1), reached_three_ticks.notified())
            .await
            .expect("independent heartbeat must continue during long socket work");
        assert!(ticks.load(Ordering::SeqCst) >= 3);
        heartbeat.stop().await;
    }

    #[tokio::test]
    async fn recording_lease_heartbeat_reports_real_lease_loss() {
        let mut heartbeat = RecordingLeaseHeartbeat::start_with(
            Duration::from_millis(1),
            || -> Result<(), &'static str> { Err("lease lost") },
        );

        let failure = tokio::time::timeout(Duration::from_secs(1), heartbeat.failed())
            .await
            .expect("lease failure must be reported promptly");
        assert_eq!(failure, "lease lost");
        heartbeat.stop().await;
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn recording_lease_heartbeat_keeps_web_responsive_while_file_lock_is_held() {
        use cccc_contracts::codex_voice::{VoiceApplicationContext, VoiceCallMode};

        let temp = tempfile::tempdir().expect("temporary home");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("initialize home");
        let context = VoiceApplicationContext::new_with_mode(
            "fixture".into(),
            "local test".into(),
            VoiceCallMode::Persona,
        )
        .expect("persona context");
        let call = Arc::new(
            CodexVoiceCall::start(&home, None, Some(context))
                .await
                .expect("acquire lease"),
        );
        let generation = call.generation().to_owned();
        let path = home
            .root()
            .join("state/voice_secretary_recording_lease.json.lock");
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .expect("open fixture lock");
        fs2::FileExt::lock_exclusive(&lock).expect("hold fixture lock");
        let (release, wait) = std::sync::mpsc::channel();
        // The deadline also releases the lock if a broken implementation
        // blocks the single async worker before it can send the release.
        let holder = std::thread::spawn(move || {
            let _ = wait.recv_timeout(Duration::from_secs(3));
            fs2::FileExt::unlock(&lock).expect("unlock fixture");
        });

        let heartbeat = RecordingLeaseHeartbeat::start(Arc::clone(&call), generation.clone());
        let started = Instant::now();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let elapsed = started.elapsed();
        let _ = release.send(());
        holder.join().expect("lock holder exits");
        heartbeat.stop().await;
        call.stop_for_web(&generation).await.expect("release lease");
        assert!(
            elapsed < Duration::from_secs(2),
            "Web runtime stalled for {elapsed:?}"
        );
    }
}
