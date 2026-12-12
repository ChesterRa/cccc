use super::events::normalized_completion_status;
use super::*;
use crate::ops::codex_voice_analyst::WorkspaceBinding;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_tungstenite::{accept_async, tungstenite::Message};

#[tokio::test]
async fn in_flight_snapshot_includes_starting_native_and_active_inputs_without_waiting() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut state = lifecycle.state.lock().await;
    state.pending = Some(PendingStart {
        delegation_id: "starting".into(),
        origin: AnalystTurnOrigin::Voice,
        cancelling: false,
    });
    state.native_pending.push_back(PendingStart {
        delegation_id: "native".into(),
        origin: AnalystTurnOrigin::Terminal,
        cancelling: false,
    });
    state.queue.push_back(queue::QueuedInput::new(
        "queued",
        "later",
        AnalystTurnOrigin::Terminal,
    ));
    state.active = Some(ActiveTurn {
        turn_id: "turn".into(),
        latest_delegation_id: "active".into(),
        delegation_ids: vec!["active".into()],
        origin: AnalystTurnOrigin::Terminal,
        cancelling: false,
        deltas: String::new(),
        completed_text: String::new(),
        result_overflowed: false,
    });
    assert!(
        lifecycle.try_in_flight().is_none(),
        "locked is unknown, not empty"
    );
    drop(state);
    let (queued, working) = lifecycle.try_in_flight().expect("unlocked");
    assert_eq!(queued, ["starting", "native", "queued"]);
    assert_eq!(working, ["active"]);
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn invalidation_reports_queued_inputs_as_never_started() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    lifecycle
        .state
        .lock()
        .await
        .queue
        .push_back(queue::QueuedInput::new(
            "queued",
            "later",
            AnalystTurnOrigin::Terminal,
        ));
    lifecycle.invalidate().await;
    match events.recv().await.expect("not started") {
        AnalystLifecycleEvent::Completed {
            source,
            delegation_id,
            status,
            ..
        } => {
            assert_eq!(source, AnalystCompletionSource::HostNotStarted);
            assert_eq!(delegation_id, "queued");
            assert_eq!(status, "cancelled");
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(matches!(
        events.recv().await.expect("disconnected"),
        AnalystLifecycleEvent::Disconnected
    ));
    assert!(lifecycle.state.lock().await.queue.is_empty());
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn busy_input_is_not_requeued_after_invalidation() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    let mut state = lifecycle.state.lock().await;
    lifecycle.requeue_after_busy(
        queue::QueuedInput::new("live", "later", AnalystTurnOrigin::Terminal),
        &mut state,
    );
    assert_eq!(
        state
            .queue
            .pop_front()
            .expect("live input requeued")
            .delegation_id,
        "live"
    );
    lifecycle
        .queue_len
        .store(0, std::sync::atomic::Ordering::Release);
    assert!(events.try_recv().is_err());
    state.invalidated = true;
    lifecycle.requeue_after_busy(
        queue::QueuedInput::new("busy", "later", AnalystTurnOrigin::Terminal),
        &mut state,
    );
    assert!(state.queue.is_empty());
    drop(state);
    assert!(matches!(
        events.recv().await.expect("not started"),
        AnalystLifecycleEvent::Completed {
            source: AnalystCompletionSource::HostNotStarted,
            delegation_id,
            ..
        } if delegation_id == "busy"
    ));
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn invalidated_lifecycle_refuses_native_input_registration() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut state = lifecycle.state.lock().await;
    state.invalidated = true;
    let error = lifecycle
        .register_native_input("late", "question", AnalystTurnOrigin::Voice, state)
        .await
        .expect_err("an invalidated owner cannot register native input");
    assert!(error.to_string().contains("lifecycle ended"));
    assert!(lifecycle.state.lock().await.native_pending.is_empty());
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn late_receipt_after_invalidation_does_not_revive_queued_work() {
    let (session, server, start_seen, release_start) = test_session_with_delayed_start().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    lifecycle
        .state
        .lock()
        .await
        .queue
        .push_back(queue::QueuedInput::new(
            "late",
            "question",
            AnalystTurnOrigin::Terminal,
        ));
    lifecycle.queue_notify.notify_one();
    tokio::time::timeout(Duration::from_secs(3), start_seen)
        .await
        .expect("start request deadline")
        .expect("fake provider saw start");
    lifecycle.invalidate().await;
    release_start.send(()).expect("release receipt");
    assert!(matches!(
        events.recv().await.expect("disconnected"),
        AnalystLifecycleEvent::Disconnected
    ));
    let event = tokio::time::timeout(Duration::from_secs(3), events.recv())
        .await
        .expect("completion deadline")
        .expect("completion event");
    assert!(matches!(
        event,
        AnalystLifecycleEvent::Completed {
            source: AnalystCompletionSource::HostUnconfirmed,
            delegation_id,
            ..
        } if delegation_id == "late"
    ));
    assert!(
        events.try_recv().is_err(),
        "no Started may follow invalidation"
    );
    let state = lifecycle.state.lock().await;
    assert!(state.invalidated && state.active.is_none() && state.queue.is_empty());
    drop(state);
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn group_and_other_inputs_wait_for_each_other_and_then_start() {
    for (active_origin, arriving_origin) in [
        (AnalystTurnOrigin::Terminal, AnalystTurnOrigin::Group),
        (AnalystTurnOrigin::Group, AnalystTurnOrigin::Terminal),
        (AnalystTurnOrigin::Voice, AnalystTurnOrigin::Group),
        (AnalystTurnOrigin::Group, AnalystTurnOrigin::Voice),
        (
            AnalystTurnOrigin::ActorResult { speakable: false },
            AnalystTurnOrigin::Group,
        ),
        (
            AnalystTurnOrigin::Group,
            AnalystTurnOrigin::ActorResult { speakable: false },
        ),
    ] {
        let (session, server, start_seen, release_start) = test_session_with_delayed_start().await;
        let session = Arc::new(session);
        let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
        let mut events = lifecycle.subscribe();
        session.publish_event_for_test(json!({
            "method":"turn/started", "params":{"threadId":"thread-lifecycle","turn":{"id":"busy"}}
        }));
        events.recv().await.expect("active turn");
        lifecycle
            .state
            .lock()
            .await
            .active
            .as_mut()
            .expect("active")
            .origin = active_origin;
        let admission = lifecycle
            .admit_input("next", "separate input", arriving_origin)
            .await
            .expect("enqueue");
        assert!(matches!(admission, VoiceDelegationAdmission::Queued { .. }));
        assert!(matches!(
            events.recv().await.expect("queued"),
            AnalystLifecycleEvent::Queued { .. }
        ));
        assert!(
            lifecycle
                .state
                .lock()
                .await
                .active
                .as_ref()
                .expect("active")
                .delegation_ids
                .iter()
                .all(|id| id != "next")
        );

        session.publish_event_for_test(json!({
            "method":"turn/completed", "params":{"turn":{"id":"busy","status":"completed"}}
        }));
        assert!(matches!(
            events.recv().await.expect("old completion"),
            AnalystLifecycleEvent::Completed { .. }
        ));
        tokio::time::timeout(Duration::from_secs(3), start_seen)
            .await
            .expect("queue started next input")
            .expect("fake saw start");
        release_start.send(()).expect("release next turn");
        assert!(
            matches!(tokio::time::timeout(Duration::from_secs(3), events.recv()).await
            .expect("new start deadline").expect("started"),
            AnalystLifecycleEvent::Started { receipt, origin }
                if receipt.delegation_id == "next" && origin == arriving_origin)
        );
        session.stop(session.generation()).await.expect("stop");
        server.await.expect("fake server");
    }
}

#[tokio::test]
async fn group_and_other_inputs_also_wait_during_an_unresolved_start() {
    for (starting_origin, arriving_origin) in [
        (AnalystTurnOrigin::Terminal, AnalystTurnOrigin::Group),
        (AnalystTurnOrigin::Group, AnalystTurnOrigin::Terminal),
        (AnalystTurnOrigin::Voice, AnalystTurnOrigin::Group),
        (AnalystTurnOrigin::Group, AnalystTurnOrigin::Voice),
        (
            AnalystTurnOrigin::ActorResult { speakable: false },
            AnalystTurnOrigin::Group,
        ),
        (
            AnalystTurnOrigin::Group,
            AnalystTurnOrigin::ActorResult { speakable: false },
        ),
    ] {
        let (session, server, start_seen, release_start) = test_session_with_delayed_start().await;
        let session = Arc::new(session);
        let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
        let mut events = lifecycle.subscribe();
        let starting = Arc::clone(&lifecycle);
        let start = tokio::spawn(async move {
            starting
                .admit_input("first", "starting input", starting_origin)
                .await
        });
        tokio::time::timeout(Duration::from_secs(3), start_seen)
            .await
            .expect("start request")
            .expect("fake saw start");
        assert!(matches!(
            lifecycle
                .admit_input("next", "separate input", arriving_origin)
                .await
                .expect("enqueue"),
            VoiceDelegationAdmission::Queued { .. }
        ));
        assert!(matches!(
            events.recv().await.expect("queued"),
            AnalystLifecycleEvent::Queued { .. }
        ));
        release_start.send(()).expect("release first turn");
        assert!(matches!(
            start.await.expect("start task").expect("first accepted"),
            VoiceDelegationAdmission::Turn(_)
        ));
        assert!(matches!(events.recv().await.expect("started"),
            AnalystLifecycleEvent::Started { receipt, origin }
                if receipt.delegation_id == "first" && origin == starting_origin));
        let state = lifecycle.state.lock().await;
        assert_eq!(
            state
                .queue
                .front()
                .expect("next still queued")
                .delegation_id,
            "next"
        );
        assert!(
            state
                .active
                .as_ref()
                .expect("first active")
                .delegation_ids
                .iter()
                .all(|id| id != "next")
        );
        drop(state);
        session.stop(session.generation()).await.expect("stop");
        server.await.expect("fake server");
    }
}

#[tokio::test]
async fn group_and_other_inputs_remain_separate_during_native_admission() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    lifecycle
        .state
        .lock()
        .await
        .native_pending
        .push_back(PendingStart {
            delegation_id: "group".into(),
            origin: AnalystTurnOrigin::Group,
            cancelling: false,
        });

    assert!(matches!(
        lifecycle
            .begin_actor_result("old-voice-reply", "other source", false)
            .await
            .expect("queue notification"),
        VoiceDelegationAdmission::Queued { .. }
    ));
    let state = lifecycle.state.lock().await;
    assert_eq!(state.native_pending.len(), 1);
    assert_eq!(
        state.queue.front().expect("queued").delegation_id,
        "old-voice-reply"
    );
    drop(state);
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn cancelling_user_work_keeps_a_queued_group_request() {
    let (session, server, interrupt_seen, release_interrupt) =
        test_session_with_delayed_interrupt().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    session.publish_event_for_test(json!({
        "method":"turn/started", "params":{"threadId":"thread-lifecycle","turn":{"id":"user-turn"}}
    }));
    events.recv().await.expect("started");
    assert!(matches!(
        lifecycle
            .admit_group("group", "independent request")
            .await
            .expect("group"),
        VoiceDelegationAdmission::Queued { .. }
    ));
    assert!(matches!(
        events.recv().await.expect("queued"),
        AnalystLifecycleEvent::Queued { .. }
    ));
    let cancel_lifecycle = Arc::clone(&lifecycle);
    let cancel = tokio::spawn(async move { cancel_lifecycle.cancel_current().await });
    tokio::time::timeout(Duration::from_secs(3), interrupt_seen)
        .await
        .expect("cancel deadline")
        .expect("fake saw cancel");
    assert_eq!(
        lifecycle
            .state
            .lock()
            .await
            .queue
            .front()
            .expect("group retained")
            .delegation_id,
        "group"
    );
    assert!(
        events.try_recv().is_err(),
        "the group request was not cancelled"
    );
    release_interrupt.send(()).expect("release cancel");
    assert!(
        cancel
            .await
            .expect("cancel task")
            .expect("cancel succeeded")
    );
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn cancelling_while_user_native_input_is_pending_keeps_group_work() {
    for origin in [AnalystTurnOrigin::Voice, AnalystTurnOrigin::Terminal] {
        let (session, server) = test_session().await;
        let session = Arc::new(session);
        let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
        let mut events = lifecycle.subscribe();
        lifecycle
            .state
            .lock()
            .await
            .native_pending
            .push_back(PendingStart {
                delegation_id: "user-input".into(),
                origin,
                cancelling: false,
            });
        assert!(matches!(
            lifecycle
                .admit_group("group", "independent request")
                .await
                .expect("group"),
            VoiceDelegationAdmission::Queued { .. }
        ));
        assert!(matches!(
            events.recv().await.expect("queued"),
            AnalystLifecycleEvent::Queued { .. }
        ));
        assert!(
            !lifecycle.cancel_current().await.expect("cancel"),
            "no user cancellation was confirmed"
        );
        let state = lifecycle.state.lock().await;
        assert_eq!(
            state.queue.front().expect("group retained").delegation_id,
            "group"
        );
        assert_eq!(
            state
                .native_pending
                .front()
                .expect("user still pending")
                .delegation_id,
            "user-input"
        );
        assert_eq!(lifecycle.queued_inputs(), 1);
        drop(state);
        assert!(
            events.try_recv().is_err(),
            "the group input was not cancelled"
        );
        session.stop(session.generation()).await.expect("stop");
        server.await.expect("fake server");
    }
}

#[tokio::test]
async fn cancelling_a_queued_user_input_still_starts_the_waiting_group_input() {
    let (session, server, start_seen, release_start) = test_session_with_delayed_start().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    {
        let mut state = lifecycle.state.lock().await;
        for (id, origin) in [
            ("user-input", AnalystTurnOrigin::Terminal),
            ("group", AnalystTurnOrigin::Group),
        ] {
            state
                .queue
                .push_back(queue::QueuedInput::new(id, id, origin));
        }
        lifecycle
            .queue_len
            .store(2, std::sync::atomic::Ordering::Release);
    }
    assert!(
        lifecycle
            .cancel_current()
            .await
            .expect("cancel queued user input")
    );
    assert!(matches!(
        events.recv().await.expect("user cancellation"),
        AnalystLifecycleEvent::Completed {
            source: AnalystCompletionSource::HostNotStarted,
            delegation_id,
            ..
        } if delegation_id == "user-input"
    ));
    tokio::time::timeout(Duration::from_secs(3), start_seen)
        .await
        .expect("retained Group starts")
        .expect("fake saw start");
    release_start.send(()).expect("release start");
    assert!(matches!(
        events.recv().await.expect("group started"),
        AnalystLifecycleEvent::Started { receipt, origin: AnalystTurnOrigin::Group }
            if receipt.delegation_id == "group"
    ));
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn waiting_user_requests_precede_group_inputs_without_reordering_each_other() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    session.publish_event_for_test(json!({
        "method":"turn/started", "params":{"threadId":"thread-lifecycle","turn":{"id":"voice"}}
    }));
    events.recv().await.expect("started");
    lifecycle
        .state
        .lock()
        .await
        .active
        .as_mut()
        .expect("active")
        .origin = AnalystTurnOrigin::Group;
    assert!(matches!(
        lifecycle
            .admit_group("next-group", "member input")
            .await
            .expect("group"),
        VoiceDelegationAdmission::Queued { .. }
    ));
    for (index, (id, origin)) in [
        ("voice-first", AnalystTurnOrigin::Voice),
        ("typed-second", AnalystTurnOrigin::Terminal),
        ("voice-third", AnalystTurnOrigin::Voice),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(matches!(
            lifecycle
                .admit_input(id, "user request", origin)
                .await
                .expect("user input"),
            VoiceDelegationAdmission::Queued { .. }
        ));
        assert_eq!(
            lifecycle.queued_inputs(),
            index + 2,
            "the queue count includes the Group input behind the user"
        );
    }
    let state = lifecycle.state.lock().await;
    let active = state.active.as_ref().expect("active");
    assert_eq!(active.origin, AnalystTurnOrigin::Group);
    assert!(
        active
            .delegation_ids
            .iter()
            .all(|id| !id.starts_with("voice-"))
    );
    assert_eq!(
        state
            .queue
            .iter()
            .map(|input| input.delegation_id.as_str())
            .collect::<Vec<_>>(),
        ["voice-first", "typed-second", "voice-third", "next-group"]
    );
    drop(state);
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

pub(crate) async fn collect_normalized_events_for_test(
    events: Vec<AnalystEvent>,
    pending: Option<&str>,
) -> Vec<AnalystLifecycleEvent> {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut receiver = lifecycle.subscribe();
    lifecycle.state.lock().await.pending = pending.map(|delegation| PendingStart {
        delegation_id: delegation.into(),
        origin: AnalystTurnOrigin::Voice,
        cancelling: false,
    });
    for mut event in events {
        event.generation = session.generation().to_owned();
        event.message["params"]["threadId"] = json!(session.thread_id());
        lifecycle.handle(event).await;
    }
    let result = std::iter::from_fn(|| receiver.try_recv().ok()).collect();
    session
        .stop(session.generation())
        .await
        .expect("stop fixture");
    server.await.expect("fixture server exit");
    result
}

#[tokio::test]
async fn actor_results_and_voice_share_busy_native_admission_and_all_completion_sources() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    session.publish_event_for_test(json!({
        "method":"turn/started", "params":{"threadId":"thread-lifecycle","turn":{"id":"mixed"}}
    }));
    events.recv().await.expect("started");
    lifecycle
        .state
        .lock()
        .await
        .active
        .as_mut()
        .expect("active")
        .cancelling = true;
    assert!(matches!(
        lifecycle
            .admit_voice("voice-first", "user followup")
            .await
            .expect("voice"),
        VoiceDelegationAdmission::NativeInput { .. }
    ));
    assert!(matches!(
        lifecycle
            .begin_actor_result("reply-second", "Actor data", false)
            .await
            .expect("reply"),
        VoiceDelegationAdmission::NativeInput { .. }
    ));
    for id in ["voice-first", "reply-second"] {
        session.publish_event_with_delegation_for_test(
            json!({
                "method":crate::ops::codex_voice_analyst::MANAGED_AGENT_DELEGATION_ATTACHED_METHOD,
                "params":{"threadId":"thread-lifecycle","turnId":"mixed"}
            }),
            Some(id.into()),
        );
        assert!(matches!(
            events.recv().await.expect("association"),
            AnalystLifecycleEvent::Associated { .. }
        ));
    }
    session.publish_event_for_test(json!({
        "method":"item/completed", "params":{"turnId":"mixed","item":{"type":"agentMessage","text":"Combined answer"}}
    }));
    session.publish_event_for_test(json!({
        "method":"turn/completed", "params":{"turn":{"id":"mixed","status":"completed"}}
    }));
    let AnalystLifecycleEvent::Completed {
        delegation_ids,
        speakable,
        ..
    } = events.recv().await.expect("completed")
    else {
        panic!("completion required")
    };
    assert_eq!(delegation_ids, ["voice-first", "reply-second"]);
    assert!(
        speakable,
        "a non-speaking background update must not silence the user answer"
    );
    session.stop(session.generation()).await.expect("stop");
    server.await.expect("fake server");
}

#[tokio::test]
async fn oversized_results_are_explicit_and_a_bounded_authoritative_final_can_recover() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    for (index, final_text, expected_status) in [
        (0, String::new(), "result_too_large"),
        (1, "An authoritative short result.".into(), "completed"),
        (2, "界".repeat(32 * 1024), "result_too_large"),
    ] {
        let turn_id = format!("oversized-{index}");
        session.publish_event_for_test(json!({
            "method":"turn/started",
            "params":{"threadId":"thread-lifecycle","turn":{"id":turn_id}}
        }));
        events.recv().await.expect("turn started");
        session.publish_event_for_test(json!({
            "method":"item/agentMessage/delta",
            "params":{"turnId":turn_id,"delta":"a".repeat(32 * 1024)}
        }));
        assert!(matches!(
            events.recv().await.expect("bounded progress event"),
            AnalystLifecycleEvent::Progress { .. }
        ));
        session.publish_event_for_test(json!({
            "method":"item/agentMessage/delta",
            "params":{"turnId":turn_id,"delta":"MUST_NOT_SILENTLY_DISAPPEAR"}
        }));
        session.publish_event_for_test(json!({
            "method":"item/completed",
            "params":{"turnId":turn_id,"item":{"type":"agentMessage","text":final_text}}
        }));
        session.publish_event_for_test(json!({
            "method":"turn/completed",
            "params":{"turn":{"id":turn_id,"status":"completed"}}
        }));
        let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .expect("completion timeout")
            .expect("completion event");
        let AnalystLifecycleEvent::Completed { status, result, .. } = event else {
            panic!("expected completion, got {event:?}");
        };
        assert_eq!(status, expected_status);
        if status == "result_too_large" {
            assert!(
                result.is_empty(),
                "never present a truncated result as authoritative"
            );
        } else {
            assert_eq!(result, final_text);
        }
        assert!(!lifecycle.is_busy().await);
    }
    session
        .stop(session.generation())
        .await
        .expect("stop test session");
    server.await.expect("test server exit");
}

#[tokio::test]
async fn a_missing_native_receipt_does_not_silence_a_hundred_later_results() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    lifecycle
        .state
        .lock()
        .await
        .native_pending
        .push_back(PendingStart {
            delegation_id: "unconfirmed-old-input".into(),
            origin: AnalystTurnOrigin::Voice,
            cancelling: false,
        });
    tokio::time::timeout(Duration::from_secs(5), async {
        for index in 0..100 {
            let id = format!("confirmed-input-{index}");
            let turn = format!("confirmed-turn-{index}");
            let answer = format!("synthetic result {index}");
            lifecycle
                .state
                .lock()
                .await
                .native_pending
                .push_back(PendingStart {
                    delegation_id: id.clone(),
                    origin: AnalystTurnOrigin::Voice,
                    cancelling: false,
                });
            session.publish_event_with_delegation_for_test(
                json!({
                    "method":"turn/started",
                    "params":{"threadId":"thread-lifecycle","turn":{"id":turn}}
                }),
                Some(id.clone()),
            );
            let AnalystLifecycleEvent::Started { receipt, origin } =
                events.recv().await.expect("native lifecycle event")
            else {
                panic!("a confirmed later input must start")
            };
            assert_eq!(receipt.delegation_id, id);
            assert_eq!(origin, AnalystTurnOrigin::Voice);
            session.publish_event_for_test(json!({
                "method":"item/agentMessage/delta",
                "params":{"turnId":turn,"delta":answer}
            }));
            let AnalystLifecycleEvent::Progress {
                text, speakable, ..
            } = events.recv().await.expect("native lifecycle event")
            else {
                panic!("a confirmed later input must retain progress")
            };
            assert!(speakable);
            assert_eq!(text, answer);
            session.publish_event_for_test(json!({
                "method":"turn/completed",
                "params":{"turn":{"id":turn,"status":"completed"}}
            }));
            let AnalystLifecycleEvent::Completed {
                delegation_id,
                result,
                status,
                speakable,
                ..
            } = events.recv().await.expect("native lifecycle event")
            else {
                panic!("a confirmed later input must retain its result")
            };
            assert!(speakable);
            assert_eq!(delegation_id, id);
            assert_eq!(result, answer);
            assert_eq!(status, "completed");
            let state = lifecycle.state.lock().await;
            assert_eq!(state.native_pending.len(), 1);
            assert_eq!(
                state.native_pending[0].delegation_id,
                "unconfirmed-old-input"
            );
        }
    })
    .await
    .expect("one missing receipt must not stall subsequent results");
    session
        .stop(session.generation())
        .await
        .expect("stop fake Analyst");
    server.await.expect("fake app-server");
}

#[tokio::test]
async fn web_disconnect_releases_unwritten_native_inputs_without_disturbing_the_running_turn() {
    use crate::ops::codex_voice_controller::CodexVoiceAnalyst;
    use crate::session_owner::chet::terminal::Terminal;

    let (session, server, start_seen, release_start) = test_session_with_delayed_start().await;
    let owner = Arc::new(CodexVoiceAnalyst::from_session(session));
    let terminal = Terminal::default();
    let first = Arc::clone(&owner);
    let starting = tokio::spawn(async move { first.submit_chet_text("first", "work").await });
    tokio::time::timeout(Duration::from_secs(3), start_seen)
        .await
        .expect("start deadline")
        .expect("the Runtime is starting the first turn");

    for id in ["detached", "stale", "rejected", "orphaned"] {
        let epoch = terminal.epoch();
        let admission = owner
            .submit_chet_text(id, "follow-up")
            .await
            .expect("admit");
        let VoiceDelegationAdmission::NativeInput {
            delegation_id,
            text,
        } = admission
        else {
            panic!("expected a native submission while the first turn is starting");
        };
        assert_eq!(delegation_id, id);
        if id == "stale" {
            terminal.detach_all();
        }
        let registration = terminal.reserve_pending(&owner, epoch, id, &text).await;
        if id == "stale" {
            assert!(registration.is_err());
            continue;
        }
        registration.expect("reserve");
        if id == "detached" {
            terminal.detach_all();
        } else if id == "rejected" {
            assert!(terminal.reject_pending(&owner, id).await.expect("reject"));
            assert!(terminal.reject_pending(&owner, id).await.is_err());
        }
    }
    release_start.send(()).expect("release start");
    assert!(matches!(
        starting.await.expect("start task").expect("start"),
        VoiceDelegationAdmission::Turn(_)
    ));
    for expected in [vec!["orphaned"], vec![]] {
        if expected.is_empty() {
            // A crashed Web worker cannot send Detach or RejectNative.
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(126)).await;
            tokio::time::resume();
        }
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some((queued, working)) = owner.try_in_flight()
                    && queued == expected
                {
                    assert_eq!(working, ["first"]);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("only unwritten native admissions are released");
    }
    owner.shutdown().await.expect("stop");
    server.await.expect("fake Runtime");
}

#[tokio::test]
async fn an_undelivered_native_voice_input_rolls_back_without_reclassifying_terminal_work() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();

    session.publish_event_for_test(json!({
        "method":"turn/started",
        "params":{"threadId":"thread-lifecycle","turn":{"id":"turn-tui"}}
    }));
    let started = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("terminal start timeout")
        .expect("terminal start event");
    assert!(matches!(
        started,
        AnalystLifecycleEvent::Started {
            origin: AnalystTurnOrigin::Terminal,
            ..
        }
    ));
    assert!(
        session.tui_ready(),
        "the native TUI is attachable before any turn starts"
    );
    lifecycle
        .state
        .lock()
        .await
        .active
        .as_mut()
        .expect("active terminal turn")
        .cancelling = true;
    assert_eq!(
        lifecycle
            .admit_voice("voice-parallel", "deliver through the Runtime")
            .await
            .expect("native route"),
        VoiceDelegationAdmission::NativeInput {
            delegation_id: "voice-parallel".into(),
            text: "deliver through the Runtime".into(),
        }
    );
    assert!(
        lifecycle
            .reject_native_voice("voice-parallel")
            .await
            .expect("roll back failed terminal delivery")
    );

    session.publish_event_for_test(json!({
        "method":"turn/completed",
        "params":{
            "threadId":"thread-lifecycle",
            "turn":{"id":"turn-tui","status":"completed"}
        }
    }));
    let completed = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("terminal completion timeout")
        .expect("terminal completion event");
    assert!(matches!(
        completed,
        AnalystLifecycleEvent::Completed {
            speakable: false,
            ..
        }
    ));
    assert!(!lifecycle.is_busy().await);

    session
        .stop(session.generation())
        .await
        .expect("stop test session");
    server.await.expect("test app-server");
}

#[tokio::test]
async fn native_runtime_input_rebinds_an_active_turn_to_the_exact_voice_delegation() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();

    session.publish_event_for_test(json!({
        "method":"turn/started",
        "params":{"threadId":"thread-lifecycle","turn":{"id":"turn-native"}}
    }));
    assert!(matches!(
        events.recv().await.expect("terminal start"),
        AnalystLifecycleEvent::Started {
            origin: AnalystTurnOrigin::Terminal,
            ..
        }
    ));
    lifecycle
        .state
        .lock()
        .await
        .active
        .as_mut()
        .expect("active terminal turn")
        .cancelling = true;

    assert_eq!(
        lifecycle
            .admit_voice("voice-native", "do not lose this correction")
            .await
            .expect("native admission"),
        VoiceDelegationAdmission::NativeInput {
            delegation_id: "voice-native".into(),
            text: "do not lose this correction".into(),
        }
    );
    session.publish_event_with_delegation_for_test(
        json!({
            "method":crate::ops::codex_voice_analyst::MANAGED_AGENT_DELEGATION_ATTACHED_METHOD,
            "params":{"threadId":"thread-lifecycle","turnId":"turn-native"}
        }),
        Some("voice-native".into()),
    );
    let associated = events.recv().await.expect("delegation association");
    assert!(matches!(
        associated,
        AnalystLifecycleEvent::Associated {
            receipt: TurnReceipt { ref delegation_id, ref turn_id, .. },
            origin: AnalystTurnOrigin::Voice,
        } if delegation_id == "voice-native" && turn_id == "turn-native"
    ));

    session.publish_event_for_test(json!({
        "method":"item/agentMessage/delta",
        "params":{"threadId":"thread-lifecycle","turnId":"turn-native","delta":"accepted"}
    }));
    assert!(matches!(
        events.recv().await.expect("speakable progress"),
        AnalystLifecycleEvent::Progress {
            speakable: true,
            ..
        }
    ));
    session.publish_event_for_test(json!({
        "method":"turn/completed",
        "params":{"threadId":"thread-lifecycle","turn":{"id":"turn-native","status":"completed"}}
    }));
    assert!(matches!(
        events.recv().await.expect("speakable completion"),
        AnalystLifecycleEvent::Completed {
            ref delegation_id,
            speakable: true,
            ..
        } if delegation_id == "voice-native"
    ));
    assert!(!lifecycle.is_busy().await);

    session
        .stop(session.generation())
        .await
        .expect("stop test session");
    server.await.expect("test app-server");
}

#[tokio::test]
async fn a_competing_tui_start_cannot_claim_a_pending_voice_delegation() {
    let (session, server) = test_session_with_competing_tui_start().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();

    let starting = {
        let lifecycle = Arc::clone(&lifecycle);
        tokio::spawn(async move {
            lifecycle
                .admit_voice("voice-pending", "must remain Voice-owned")
                .await
        })
    };
    let disconnected = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("competing start timeout")
        .expect("competing start event");
    assert!(matches!(disconnected, AnalystLifecycleEvent::Disconnected));
    assert!(starting.await.expect("start task").is_err());
    assert!(!lifecycle.is_busy().await);
    server.await.expect("test app-server");
}

#[tokio::test]
async fn delayed_interrupt_does_not_block_authoritative_turn_completion() {
    let (session, server, interrupt_seen, release_interrupt) =
        test_session_with_delayed_interrupt().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();

    session.publish_event_for_test(json!({
        "method":"turn/started",
        "params":{"threadId":"thread-lifecycle","turn":{"id":"turn-cancel"}}
    }));
    tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("terminal start timeout")
        .expect("terminal start event");

    let cancelling = {
        let lifecycle = Arc::clone(&lifecycle);
        tokio::spawn(async move { lifecycle.cancel_current().await })
    };
    interrupt_seen.await.expect("interrupt request");

    session.publish_event_for_test(json!({
        "method":"turn/completed",
        "params":{
            "threadId":"thread-lifecycle",
            "turn":{"id":"turn-cancel","status":"interrupted"}
        }
    }));
    let completed = tokio::time::timeout(Duration::from_millis(250), events.recv())
        .await
        .expect("completion must not wait for interrupt RPC")
        .expect("terminal completion event");
    assert!(matches!(completed, AnalystLifecycleEvent::Completed { .. }));
    assert!(!lifecycle.is_busy().await);

    release_interrupt.send(()).expect("release interrupt");
    assert!(
        cancelling
            .await
            .expect("cancellation task")
            .expect("interrupt response")
    );
    session
        .stop(session.generation())
        .await
        .expect("stop test session");
    server.await.expect("test app-server");
}

#[tokio::test]
async fn completion_before_start_response_does_not_reactivate_the_turn() {
    let (session, server, release_response) = test_session_with_fast_completion().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    let starting = {
        let lifecycle = Arc::clone(&lifecycle);
        tokio::spawn(async move {
            lifecycle
                .admit_voice("voice-fast", "finish before the RPC response")
                .await
        })
    };

    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if lifecycle.state.lock().await.pending.is_some() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("pending start must become observable");
    assert!(
        lifecycle.terminal_input_allowed().await,
        "the Runtime, rather than CCCC, owns input typed during admission"
    );

    release_response.send(()).expect("release start response");

    let started = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("fast start timeout")
        .expect("fast start event");
    assert!(matches!(started, AnalystLifecycleEvent::Started { .. }));
    let completed = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("fast completion timeout")
        .expect("fast completion event");
    assert!(matches!(completed, AnalystLifecycleEvent::Completed { .. }));

    let admission = starting
        .await
        .expect("start task")
        .expect("completed start admission");
    let VoiceDelegationAdmission::Turn(receipt) = admission else {
        panic!("new work must use the controlled Runtime path")
    };
    assert_eq!(receipt.turn_id, "turn-fast");
    assert!(!lifecycle.is_busy().await);

    session
        .stop(session.generation())
        .await
        .expect("stop test session");
    server.await.expect("test app-server");
}

#[tokio::test]
async fn an_unreplayable_event_gap_invalidates_the_lifecycle() {
    let (session, server) = test_session().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    let state_guard = lifecycle.state.lock().await;
    for index in 0..3_000 {
        session.publish_event_for_test(json!({
            "method":"item/agentMessage/delta",
            "params":{"threadId":"thread-lifecycle","turnId":"turn-gap","delta":index.to_string()}
        }));
    }
    drop(state_guard);

    let disconnected = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("event gap timeout")
        .expect("event gap signal");
    assert!(matches!(disconnected, AnalystLifecycleEvent::Disconnected));
    assert!(
        lifecycle.terminal_input_allowed().await,
        "an invalidated control lifecycle must release the still-live native terminal to the user"
    );
    assert!(
        lifecycle
            .admit_voice("after-gap", "must fail closed")
            .await
            .is_err()
    );
    server.await.expect("test app-server");
}

#[tokio::test]
async fn failed_interrupt_allows_a_real_retry() {
    let (session, server, second_interrupt_seen) = test_session_with_retryable_interrupt().await;
    let session = Arc::new(session);
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();

    session.publish_event_for_test(json!({
        "method":"turn/started",
        "params":{"threadId":"thread-lifecycle","turn":{"id":"turn-retry-cancel"}}
    }));
    tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("retry start timeout")
        .expect("retry start event");

    assert!(lifecycle.cancel_current().await.is_err());
    assert!(lifecycle.cancel_current().await.expect("retry interrupt"));
    tokio::time::timeout(Duration::from_secs(2), second_interrupt_seen)
        .await
        .expect("second interrupt timeout")
        .expect("second interrupt signal");

    session.publish_event_for_test(json!({
        "method":"turn/completed",
        "params":{
            "threadId":"thread-lifecycle",
            "turn":{"id":"turn-retry-cancel","status":"interrupted"}
        }
    }));
    tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("retry completion timeout")
        .expect("retry completion event");
    session
        .stop(session.generation())
        .await
        .expect("stop test session");
    server.await.expect("test app-server");
}

#[test]
fn result_origin_and_completion_status_are_consistent() {
    assert!(!AnalystTurnOrigin::ActorResult { speakable: false }.speakable());
    assert!(AnalystTurnOrigin::ActorResult { speakable: true }.speakable());
    assert!(
        AnalystTurnOrigin::Terminal
            .merged(AnalystTurnOrigin::Voice)
            .speakable()
    );
    assert_eq!(
        normalized_completion_status("completed", "", AnalystTurnOrigin::Voice),
        "failed"
    );
    assert!(AnalystTurnOrigin::RealtimeVoice.speakable());
    assert_eq!(
        normalized_completion_status("completed", "", AnalystTurnOrigin::RealtimeVoice),
        "completed"
    );
    assert_eq!(
        normalized_completion_status("completed", "", AnalystTurnOrigin::Terminal),
        "completed"
    );
    assert_eq!(
        normalized_completion_status("completed", "answer", AnalystTurnOrigin::Voice),
        "completed"
    );
}

pub(crate) async fn test_session() -> (AnalystSession, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = accept_async(stream).await.expect("websocket");
        while let Some(frame) = socket.next().await {
            let Message::Text(text) = frame.expect("frame") else {
                continue;
            };
            let request: Value = serde_json::from_str(&text).expect("request");
            let Some(id) = request["id"].as_u64() else {
                continue;
            };
            let result = match request["method"].as_str().expect("method") {
                "initialize" | "thread/name/set" | "turn/steer" => json!({}),
                "thread/start" => json!({"thread":{"id":"thread-lifecycle"}}),
                "thread/read" => json!({"thread":{"id":"thread-lifecycle","turns":[]}}),
                method => panic!("unexpected lifecycle test method: {method}"),
            };
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":id,"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .expect("response");
        }
    });
    let session = AnalystSession::connect_for_test(
        WorkspaceBinding {
            root: PathBuf::from("/tmp"),
        },
        "generation-lifecycle".into(),
        endpoint,
        PathBuf::from("codex"),
    )
    .await
    .expect("connect test Analyst");
    (session, server)
}

async fn test_session_with_delayed_start() -> (
    AnalystSession,
    JoinHandle<()>,
    oneshot::Receiver<()>,
    oneshot::Sender<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
    let (seen_tx, seen_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = accept_async(stream).await.expect("websocket");
        let mut start_gate = Some((seen_tx, release_rx));
        while let Some(frame) = socket.next().await {
            let Message::Text(text) = frame.expect("frame") else {
                continue;
            };
            let request: Value = serde_json::from_str(&text).expect("request");
            let Some(id) = request["id"].as_u64() else {
                continue;
            };
            let result = match request["method"].as_str().expect("method") {
                "initialize" | "thread/name/set" | "turn/steer" => json!({}),
                "thread/start" => json!({"thread":{"id":"thread-lifecycle"}}),
                "thread/read" => json!({"thread":{"id":"thread-lifecycle","turns":[]}}),
                "turn/start" => {
                    let (seen, release) = start_gate.take().expect("single start");
                    seen.send(()).expect("notify start");
                    release.await.expect("release start");
                    json!({"turn":{"id":"late-turn"}})
                }
                method => panic!("unexpected lifecycle test method: {method}"),
            };
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":id,"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .expect("response");
        }
    });
    let session = AnalystSession::connect_for_test(
        WorkspaceBinding {
            root: PathBuf::from("/tmp"),
        },
        "generation-lifecycle".into(),
        endpoint,
        PathBuf::from("codex"),
    )
    .await
    .expect("connect test Analyst");
    (session, server, seen_rx, release_tx)
}

async fn test_session_with_delayed_interrupt() -> (
    AnalystSession,
    JoinHandle<()>,
    oneshot::Receiver<()>,
    oneshot::Sender<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
    let (interrupt_seen_tx, interrupt_seen_rx) = oneshot::channel();
    let (release_interrupt_tx, release_interrupt_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = accept_async(stream).await.expect("websocket");
        let mut interrupt_seen_tx = Some(interrupt_seen_tx);
        let mut release_interrupt_rx = Some(release_interrupt_rx);
        while let Some(frame) = socket.next().await {
            let Message::Text(text) = frame.expect("frame") else {
                continue;
            };
            let request: Value = serde_json::from_str(&text).expect("request");
            let Some(id) = request["id"].as_u64() else {
                continue;
            };
            let result = match request["method"].as_str().expect("method") {
                "initialize" | "thread/name/set" => json!({}),
                "thread/start" => json!({"thread":{"id":"thread-lifecycle"}}),
                "thread/read" => json!({"thread":{"id":"thread-lifecycle","turns":[]}}),
                "turn/interrupt" => {
                    interrupt_seen_tx
                        .take()
                        .expect("single interrupt")
                        .send(())
                        .expect("observe interrupt");
                    release_interrupt_rx
                        .take()
                        .expect("single interrupt gate")
                        .await
                        .expect("release interrupt response");
                    json!({})
                }
                method => panic!("unexpected lifecycle test method: {method}"),
            };
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":id,"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .expect("response");
        }
    });
    let session = AnalystSession::connect_for_test(
        WorkspaceBinding {
            root: PathBuf::from("/tmp"),
        },
        "generation-lifecycle".into(),
        endpoint,
        PathBuf::from("codex"),
    )
    .await
    .expect("connect test Analyst");
    (session, server, interrupt_seen_rx, release_interrupt_tx)
}

async fn test_session_with_fast_completion() -> (AnalystSession, JoinHandle<()>, oneshot::Sender<()>)
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
    let (release_response_tx, release_response_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = accept_async(stream).await.expect("websocket");
        let mut release_response_rx = Some(release_response_rx);
        while let Some(frame) = socket.next().await {
            let Message::Text(text) = frame.expect("frame") else {
                continue;
            };
            let request: Value = serde_json::from_str(&text).expect("request");
            let Some(id) = request["id"].as_u64() else {
                continue;
            };
            let result = match request["method"].as_str().expect("method") {
                "initialize" | "thread/name/set" => json!({}),
                "thread/start" => json!({"thread":{"id":"thread-lifecycle"}}),
                "thread/read" => json!({"thread":{"id":"thread-lifecycle","turns":[]}}),
                "turn/start" => {
                    for event in [
                        json!({
                            "jsonrpc":"2.0",
                            "method":"turn/started",
                            "params":{"threadId":"thread-lifecycle","turn":{"id":"turn-fast"}}
                        }),
                        json!({
                            "jsonrpc":"2.0",
                            "method":"turn/completed",
                            "params":{
                                "threadId":"thread-lifecycle",
                                "turn":{"id":"turn-fast","status":"completed"}
                            }
                        }),
                    ] {
                        socket
                            .send(Message::Text(event.to_string().into()))
                            .await
                            .expect("lifecycle notification");
                    }
                    release_response_rx
                        .take()
                        .expect("single start response gate")
                        .await
                        .expect("release start response");
                    json!({"turn":{"id":"turn-fast"}})
                }
                method => panic!("unexpected lifecycle test method: {method}"),
            };
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":id,"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .expect("response");
        }
    });
    let session = AnalystSession::connect_for_test(
        WorkspaceBinding {
            root: PathBuf::from("/tmp"),
        },
        "generation-lifecycle".into(),
        endpoint,
        PathBuf::from("codex"),
    )
    .await
    .expect("connect test Analyst");
    (session, server, release_response_tx)
}

async fn test_session_with_competing_tui_start() -> (AnalystSession, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = accept_async(stream).await.expect("websocket");
        while let Some(frame) = socket.next().await {
            let Ok(Message::Text(text)) = frame else {
                // The production client deliberately invalidates this conflicted session, so an
                // ungraceful peer close is the expected terminal condition for this fake server.
                break;
            };
            let request: Value = serde_json::from_str(&text).expect("request");
            let Some(id) = request["id"].as_u64() else {
                continue;
            };
            let result = match request["method"].as_str().expect("method") {
                "initialize" | "thread/name/set" => json!({}),
                "thread/start" => json!({"thread":{"id":"thread-lifecycle"}}),
                "thread/read" => json!({"thread":{"id":"thread-lifecycle","turns":[]}}),
                "turn/start" => {
                    socket
                        .send(Message::Text(
                            json!({
                                "jsonrpc":"2.0",
                                "method":"turn/started",
                                "params":{"threadId":"thread-lifecycle","turn":{"id":"turn-tui"}}
                            })
                            .to_string()
                            .into(),
                        ))
                        .await
                        .expect("competing TUI start");
                    json!({"turn":{"id":"turn-voice"}})
                }
                method => panic!("unexpected lifecycle test method: {method}"),
            };
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":id,"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .expect("response");
        }
    });
    let session = AnalystSession::connect_for_test(
        WorkspaceBinding {
            root: PathBuf::from("/tmp"),
        },
        "generation-lifecycle".into(),
        endpoint,
        PathBuf::from("codex"),
    )
    .await
    .expect("connect test Analyst");
    (session, server)
}

async fn test_session_with_retryable_interrupt()
-> (AnalystSession, JoinHandle<()>, oneshot::Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let endpoint = format!("ws://{}", listener.local_addr().expect("address"));
    let (second_interrupt_tx, second_interrupt_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept");
        let mut socket = accept_async(stream).await.expect("websocket");
        let mut interrupts = 0_u8;
        let mut second_interrupt_tx = Some(second_interrupt_tx);
        while let Some(frame) = socket.next().await {
            let Message::Text(text) = frame.expect("frame") else {
                continue;
            };
            let request: Value = serde_json::from_str(&text).expect("request");
            let Some(id) = request["id"].as_u64() else {
                continue;
            };
            let method = request["method"].as_str().expect("method");
            if method == "turn/interrupt" {
                interrupts += 1;
                if interrupts == 1 {
                    socket
                        .send(Message::Text(
                            json!({
                                "jsonrpc":"2.0",
                                "id":id,
                                "error":{"code":-32000,"message":"interrupt unavailable"}
                            })
                            .to_string()
                            .into(),
                        ))
                        .await
                        .expect("interrupt error response");
                    continue;
                }
                second_interrupt_tx
                    .take()
                    .expect("single second interrupt")
                    .send(())
                    .expect("signal second interrupt");
            }
            let result = match method {
                "initialize" | "thread/name/set" => json!({}),
                "thread/start" => json!({"thread":{"id":"thread-lifecycle"}}),
                "thread/read" => json!({"thread":{"id":"thread-lifecycle","turns":[]}}),
                "turn/interrupt" => json!({}),
                method => panic!("unexpected lifecycle test method: {method}"),
            };
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":id,"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .expect("response");
        }
    });
    let session = AnalystSession::connect_for_test(
        WorkspaceBinding {
            root: PathBuf::from("/tmp"),
        },
        "generation-lifecycle".into(),
        endpoint,
        PathBuf::from("codex"),
    )
    .await
    .expect("connect test Analyst");
    (session, server, second_interrupt_rx)
}

#[tokio::test]
async fn inconsistent_opencode_association_suppresses_all_result_text_and_drains_the_queue() {
    let (session, server) = test_session().await;
    let lifecycle = AnalystLifecycle::start(Arc::new(session.into_opencode_lifecycle_fixture()));
    let mut stream = lifecycle.subscribe();
    {
        let mut state = lifecycle.state.lock().await;
        state.active = Some(ActiveTurn {
            turn_id: "T".into(),
            latest_delegation_id: "G".into(),
            delegation_ids: vec!["G".into()],
            origin: AnalystTurnOrigin::Group,
            cancelling: false,
            deltas: String::new(),
            completed_text: "fixture result".into(),
            result_overflowed: false,
        });
        state.native_pending.push_back(PendingStart {
            delegation_id: "P".into(),
            origin: AnalystTurnOrigin::Terminal,
            cancelling: false,
        });
        state.queue.push_back(queue::QueuedInput::new(
            "waiting",
            "fixture",
            AnalystTurnOrigin::Group,
        ));
    }
    let gen_id = lifecycle.session.generation().to_owned();
    lifecycle
        .handle(AnalystEvent {
            generation: gen_id.clone(),
            requested_delegation_id: Some("P".into()),
            message: json!({"method":"turn/started","params":{"turn":{"id":"T"}}}),
        })
        .await;
    lifecycle.handle(AnalystEvent{
        generation:gen_id, requested_delegation_id:None,
        message:json!({"method":"turn/completed","params":{"turn":{"id":"T","status":"completed"}}}),
    }).await;
    let state = lifecycle.state.lock().await;
    assert!(
        state.invalidated
            && state.active.is_none()
            && state.native_pending.is_empty()
            && state.queue.is_empty()
    );
    drop(state);
    assert!(
        matches!(stream.recv().await.expect("queued Group completion"), AnalystLifecycleEvent::Completed {
        source:AnalystCompletionSource::HostNotStarted,delegation_id,result,..}
        if delegation_id=="waiting" && result.is_empty())
    );
    assert!(matches!(
        stream.recv().await.expect("lifecycle disconnection"),
        AnalystLifecycleEvent::Disconnected
    ));
    assert!(stream.try_recv().is_err());
    drop(lifecycle);
    server.abort();
}

#[test]
fn queued_private_chat_can_resume_a_held_inbox_after_the_group_leaves() {
    let mut state = LifecycleState::default();
    state.native_pending.push_back(PendingStart {
        delegation_id: "held-private".into(),
        origin: AnalystTurnOrigin::ChetText,
        cancelling: false,
    });
    // User input can be ordered ahead of a Group while remaining fenced.
    state.queue.push_back(queue::QueuedInput::new(
        "next-private",
        "continue",
        AnalystTurnOrigin::ChetText,
    ));
    state.queue.push_back(queue::QueuedInput::new(
        "waiting-group",
        "question",
        AnalystTurnOrigin::Group,
    ));
    assert!(!queue::can_dispatch_front(&state));
    state.queue.pop_back();
    assert!(queue::can_dispatch_front(&state));
    state
        .native_pending
        .front_mut()
        .expect("pending private input")
        .origin = AnalystTurnOrigin::Voice;
    assert!(!queue::can_dispatch_front(&state));
}

#[tokio::test]
async fn opencode_private_inputs_precede_a_waiting_group_only_while_a_group_is_running() {
    let (session, server) = test_session().await;
    let session = Arc::new(session.into_opencode_lifecycle_fixture());
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    session.publish_event_for_test(json!({
        "method":"turn/started", "params":{"threadId":"thread-lifecycle","turn":{"id":"busy"}}
    }));
    events.recv().await.expect("active turn");
    lifecycle
        .state
        .lock()
        .await
        .active
        .as_mut()
        .expect("active")
        .origin = AnalystTurnOrigin::Group;
    lifecycle
        .admit_group("next-group", "question")
        .await
        .expect("queue Group");
    lifecycle
        .admit_chet_text("first-private", "first")
        .await
        .expect("queue private during Group");
    lifecycle
        .state
        .lock()
        .await
        .active
        .as_mut()
        .expect("active")
        .origin = AnalystTurnOrigin::ChetText;
    lifecycle
        .admit_chet_text("later-private", "later")
        .await
        .expect("queue private during private turn");
    let state = lifecycle.state.lock().await;
    let order: Vec<_> = state
        .queue
        .iter()
        .map(|input| input.delegation_id.as_str())
        .collect();
    assert_eq!(order, ["first-private", "next-group", "later-private"]);
    drop(state);
    drop(lifecycle);
    server.abort();
}

#[tokio::test]
async fn delayed_group_dispatch_keeps_each_sources_observed_inbox_deadline() {
    let (session, server) = test_session().await;
    let lifecycle = AnalystLifecycle::start(Arc::new(session.into_opencode_lifecycle_fixture()));
    let at = tokio::time::Instant::now() + std::time::Duration::from_secs(600);
    let first = GroupWaitDeadline::new(at);
    let second = GroupWaitDeadline::new(at + std::time::Duration::from_secs(1));
    lifecycle.observe_group_wait(&first).await;
    lifecycle.observe_group_wait(&second).await;
    {
        let mut state = lifecycle.state.lock().await;
        // A private input was admitted while both sources awaited the same
        // serial worker. Its withdrawal falls between their two deadlines.
        state.native_pending.push_back(PendingStart {
            delegation_id: "private".into(),
            origin: AnalystTurnOrigin::ChetText,
            cancelling: false,
        });
        queue::update_group_waits(&mut state, at);
        state.native_pending.clear();
        // A Voice turn keeps the host busy without blocking the private inbox.
        state.native_pending.push_back(PendingStart {
            delegation_id: "voice".into(),
            origin: AnalystTurnOrigin::Voice,
            cancelling: false,
        });
        queue::update_group_waits(&mut state, at + std::time::Duration::from_secs(2));
        assert!(state.source_waits.is_empty());
    }
    lifecycle
        .admit_group_until("one", "first", &first)
        .await
        .expect("admit the first Group request");
    lifecycle
        .admit_group_until("two", "second", &second)
        .await
        .expect("admit the second Group request");
    // The second deadline elapsed with an empty private inbox, before the
    // serial worker admitted this Group. A later blocker cannot change that.
    {
        let mut state = lifecycle.state.lock().await;
        state.resumed_inbox_pending = true;
        queue::update_group_waits(&mut state, at + Duration::from_secs(30));
    }
    assert!(lifecycle.group_wait_expired("one").await);
    assert!(!lifecycle.group_wait_expired("two").await);
    drop(lifecycle);
    server.abort();
}

#[tokio::test]
async fn opencode_group_expiry_reserves_only_unsent_work_until_persisted() {
    let (session, server) = test_session().await;
    let lifecycle = AnalystLifecycle::start(Arc::new(session.into_opencode_lifecycle_fixture()));
    let mut events = lifecycle.subscribe();
    // The intake owner computes absolute deadlines from two distinct source events.
    let start = tokio::time::Instant::now();
    let deadline = start + std::time::Duration::from_secs(600);
    {
        let mut state = lifecycle.state.lock().await;
        state.native_pending.push_back(PendingStart {
            delegation_id: "private".into(),
            origin: AnalystTurnOrigin::ChetText,
            cancelling: false,
        });
    }
    for (id, due) in [
        ("group-one", deadline),
        ("group-two", deadline + std::time::Duration::from_secs(1)),
    ] {
        lifecycle
            .admit_group_until(id, "request", &GroupWaitDeadline::new(due))
            .await
            .expect("admit the Group request with its source deadline");
    }
    {
        let mut state = lifecycle.state.lock().await;
        assert_eq!(
            queue::update_group_waits(&mut state, start + std::time::Duration::from_secs(599)),
            Some(deadline)
        );
        assert!(!state.queue[0].wait_expired());
        assert_eq!(
            queue::update_group_waits(&mut state, deadline),
            Some(deadline + std::time::Duration::from_secs(1))
        );
        assert!(state.queue[0].wait_expired());
        // The private input is consumed after the first deadline, before the second.
        state.native_pending.clear();
        assert_eq!(
            queue::update_group_waits(&mut state, deadline),
            Some(deadline + Duration::from_secs(1))
        );
        assert!(state.queue[0].wait_expired());
        assert!(!state.queue[1].wait_expired());
        // Simulate a long running tool after the private inbox item is consumed.
        queue::update_group_waits(&mut state, deadline + std::time::Duration::from_secs(900));
        assert!(!state.queue[1].wait_expired());
        // A private input entering the inbox now did not hold this Group
        // request at its deadline, regardless of its host queue position.
        state.native_pending.push_back(PendingStart {
            delegation_id: "later-private".into(),
            origin: AnalystTurnOrigin::ChetText,
            cancelling: false,
        });
        queue::update_group_waits(&mut state, deadline + Duration::from_secs(901));
        assert!(!state.queue[1].wait_expired());
    }
    assert!(lifecycle.group_wait_expired("group-one").await);
    lifecycle.invalidate().await;
    assert!(lifecycle.group_wait_expired("group-one").await);
    lifecycle
        .settle_group_wait("group-one", AnalystCompletionSource::HostGroupWaitExpired)
        .await;
    lifecycle
        .settle_group_wait("group-one", AnalystCompletionSource::HostGroupWaitExpired)
        .await;
    assert!(!lifecycle.group_wait_expired("group-one").await);
    let mut persisted = vec![];
    while let Ok(event) = events.try_recv() {
        if let AnalystLifecycleEvent::Completed {
            source: AnalystCompletionSource::HostGroupWaitExpired,
            delegation_id,
            ..
        } = event
        {
            persisted.push(delegation_id);
        }
    }
    assert_eq!(persisted, ["group-one"]);
    server.abort();
}
