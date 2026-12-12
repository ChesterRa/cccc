//! Project correlated work into the Chet console.
use cccc_daemon::experimental_codex_voice::AnalystLifecycleEvent;
use cccc_daemon::session_owner::chet::history::resolve_input_id;
pub(super) use cccc_daemon::session_owner::chet::history::{HistoryCommand, voice_input_id};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LivePhase {
    Queued,
    Working,
}

pub(super) fn voice_command(
    provider: cccc_contracts::codex_voice::VoiceProvider,
    call_id: &str,
    delegation: &cccc_daemon::experimental_codex_voice::ProviderDelegation,
) -> HistoryCommand {
    // Keep this key aligned with CodexVoiceCall::route_provider_event: Grok
    // namespaces its provider ID by call, while Codex currently uses it raw.
    let key = if provider == cccc_contracts::codex_voice::VoiceProvider::Grok {
        format!("grok:{call_id}:{}", delegation.id)
    } else {
        delegation.id.clone()
    };
    HistoryCommand::Voice {
        key,
        delegation: cccc_core::chet_history::VoiceDelegation {
            call_id: call_id.to_owned(),
            delegation_id: delegation.id.clone(),
            text: delegation.text.clone(),
        },
    }
}

pub(super) fn clear_live(runtime: &super::AnalystRuntime) -> bool {
    let mut voice = runtime
        .chet_voice
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut live = runtime
        .chet_live
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let had_live = !live.is_empty();
    live.clear();
    voice.clear();
    had_live
}

pub(super) fn update_live(runtime: &super::AnalystRuntime, event: &AnalystLifecycleEvent) {
    let mut voice = runtime
        .chet_voice
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut live = runtime
        .chet_live
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    project_live(&mut live, event, &voice);
    match event {
        AnalystLifecycleEvent::Completed { delegation_ids, .. } => {
            for id in delegation_ids {
                voice.remove(id);
            }
        }
        AnalystLifecycleEvent::Disconnected
        | AnalystLifecycleEvent::Retired
        | AnalystLifecycleEvent::NeedsAttention { .. } => voice.clear(),
        _ => {}
    }
}

fn project_live(
    live: &mut std::collections::HashMap<Uuid, LivePhase>,
    event: &AnalystLifecycleEvent,
    voice: &HashMap<String, Uuid>,
) {
    match event {
        AnalystLifecycleEvent::Queued { delegation_id, .. } => {
            if let Some(id) = resolve_input_id(delegation_id, voice) {
                live.insert(id, LivePhase::Queued);
            }
        }
        AnalystLifecycleEvent::Started { receipt, .. }
        | AnalystLifecycleEvent::Associated { receipt, .. } => {
            if let Some(id) = resolve_input_id(&receipt.delegation_id, voice) {
                live.insert(id, LivePhase::Working);
            }
        }
        AnalystLifecycleEvent::Completed { delegation_ids, .. } => {
            for id in delegation_ids
                .iter()
                .filter_map(|id| resolve_input_id(id, voice))
            {
                live.remove(&id);
            }
        }
        AnalystLifecycleEvent::Disconnected
        | AnalystLifecycleEvent::Retired
        | AnalystLifecycleEvent::NeedsAttention { .. } => {
            live.clear();
        }
        AnalystLifecycleEvent::Progress { .. } => {}
    }
}

pub(super) fn in_flight_status(
    live: &HashMap<Uuid, LivePhase>,
    voice: &HashMap<String, Uuid>,
    pending: &[String],
    active: &[String],
) -> (Vec<Uuid>, Vec<Uuid>) {
    let mut queued: Vec<_> = live
        .iter()
        .filter_map(|(id, phase)| (*phase == LivePhase::Queued).then_some(*id))
        .chain(
            pending
                .iter()
                .filter_map(|key| resolve_input_id(key, voice)),
        )
        .collect();
    let mut working: Vec<_> = live
        .iter()
        .filter_map(|(id, phase)| (*phase == LivePhase::Working).then_some(*id))
        .chain(active.iter().filter_map(|key| resolve_input_id(key, voice)))
        .collect();
    queued.sort_unstable();
    queued.dedup();
    working.sort_unstable();
    working.dedup();
    queued.retain(|id| working.binary_search(id).is_err());
    (queued, working)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_daemon::experimental_codex_voice::{AnalystCompletionSource, AnalystTurnOrigin};

    #[test]
    fn lifecycle_status_merges_starting_and_native_work_by_correlated_input() {
        let text = Uuid::new_v4();
        let voice_id = Uuid::new_v4();
        let active = Uuid::new_v4();
        let voice = HashMap::from([("voice-key".to_owned(), voice_id)]);
        let live = HashMap::from([(active, LivePhase::Working), (text, LivePhase::Queued)]);
        let pending = vec![
            format!("chet-input:{text}"),
            "voice-key".into(),
            "unrelated".into(),
        ];
        let active_ids = vec![format!("chet-group:{active}"), format!("chet-input:{text}")];
        let (queued, working) = in_flight_status(&live, &voice, &pending, &active_ids);
        assert_eq!(queued, vec![voice_id]);
        assert_eq!(working.len(), 2);
        assert!(working.contains(&text) && working.contains(&active));
    }

    #[test]
    fn live_status_tracks_this_input_not_an_unrelated_busy_turn() {
        let id = Uuid::new_v4();
        let delegation = format!("chet-input:{id}");
        let mut live = std::collections::HashMap::new();
        let voice = HashMap::new();
        project_live(
            &mut live,
            &AnalystLifecycleEvent::Queued {
                delegation_id: delegation.clone(),
                position: 1,
            },
            &voice,
        );
        assert_eq!(live.get(&id), Some(&LivePhase::Queued));
        project_live(
            &mut live,
            &AnalystLifecycleEvent::Started {
                receipt: cccc_daemon::experimental_codex_voice::TurnReceipt {
                    delegation_id: delegation.clone(),
                    thread_id: "thread".into(),
                    turn_id: "turn".into(),
                },
                origin: AnalystTurnOrigin::Terminal,
            },
            &voice,
        );
        assert_eq!(live.get(&id), Some(&LivePhase::Working));
        project_live(
            &mut live,
            &AnalystLifecycleEvent::Completed {
                source: AnalystCompletionSource::Runtime,
                turn_id: "other".into(),
                delegation_id: "other".into(),
                delegation_ids: vec!["other".into()],
                status: "completed".into(),
                error: String::new(),
                result: String::new(),
                speakable: false,
            },
            &voice,
        );
        assert_eq!(live.get(&id), Some(&LivePhase::Working));
        project_live(&mut live, &AnalystLifecycleEvent::Disconnected, &voice);
        assert!(!live.contains_key(&id));
    }

    #[test]
    fn voice_status_uses_the_same_history_id() {
        let key = "grok:call:provider-id".to_owned();
        let id = voice_input_id("generation", &key);
        let voice = HashMap::from([(key.clone(), id)]);
        let mut live = HashMap::new();
        project_live(
            &mut live,
            &AnalystLifecycleEvent::Queued {
                delegation_id: key.clone(),
                position: 1,
            },
            &voice,
        );
        assert_eq!(live.get(&id), Some(&LivePhase::Queued));
        project_live(
            &mut live,
            &AnalystLifecycleEvent::Started {
                receipt: cccc_daemon::experimental_codex_voice::TurnReceipt {
                    delegation_id: key.clone(),
                    thread_id: "thread".into(),
                    turn_id: "turn".into(),
                },
                origin: AnalystTurnOrigin::Voice,
            },
            &voice,
        );
        assert_eq!(live.get(&id), Some(&LivePhase::Working));
        project_live(
            &mut live,
            &AnalystLifecycleEvent::Completed {
                source: AnalystCompletionSource::Runtime,
                turn_id: "turn".into(),
                delegation_id: key.clone(),
                delegation_ids: vec![key],
                status: "completed".into(),
                error: String::new(),
                result: "answer".into(),
                speakable: true,
            },
            &voice,
        );
        assert!(!live.contains_key(&id));
    }
}
