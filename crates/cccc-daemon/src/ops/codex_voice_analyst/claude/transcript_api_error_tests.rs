use super::{tests::harness, *};

fn user(prompt_id: &str, text: &str) -> Value {
    json!({"type":"user","sessionId":"session-1","promptId":prompt_id,"message":{"content":text}})
}

/// The message Claude Code writes when an API error ends a turn. Claude Code 2.1.330 writes no
/// turn_duration after it.
fn api_error(code: &str, text: &str) -> Value {
    json!({
        "type":"assistant","sessionId":"session-1","isApiErrorMessage":true,"error":code,
        "message":{"model":"<synthetic>","content":[{"type":"text","text":text}]}
    })
}

fn turn_duration() -> Value {
    json!({"type":"system","sessionId":"session-1","subtype":"turn_duration"})
}

fn completions(events: &mut broadcast::Receiver<AnalystEvent>) -> Vec<Value> {
    std::iter::from_fn(|| events.try_recv().ok())
        .filter(|event| event.message["method"] == "turn/completed")
        .map(|event| event.message["params"]["turn"].clone())
        .collect()
}

#[test]
fn an_api_error_ends_the_turn_without_a_duration_record() {
    let (mut state, mut events) = harness();
    state
        .ingest(&user("prompt-1", "work"), None)
        .expect("start");
    state
        .ingest(
            &api_error("rate_limit", "API Error: Request rejected (429)"),
            None,
        )
        .expect("api error");
    let turns = completions(&mut events);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["id"], "claude-prompt-1");
    assert_eq!(turns[0]["status"], "failed");
    assert!(
        turns[0]["error"]
            .as_str()
            .is_some_and(|error| error.contains("rate_limit"))
    );
    assert!(state.active_turn_id().is_none());

    // A duration record read while no turn is active settles nothing.
    state.ingest(&turn_duration(), None).expect("late duration");
    assert!(completions(&mut events).is_empty());
}

#[test]
fn error_fields_without_the_synthetic_message_shape_wait_for_the_duration_record() {
    for record in [
        // The flag on a message that names a real model.
        json!({"type":"assistant","sessionId":"session-1","isApiErrorMessage":true,
            "error":"server_error","message":{"model":"claude-opus-5-5",
            "content":[{"type":"text","text":"partial"}]}}),
        // An error field without the flag.
        json!({"type":"assistant","sessionId":"session-1","error":"server_error",
            "message":{"model":"<synthetic>","content":[{"type":"text","text":"partial"}]}}),
    ] {
        let (mut state, mut events) = harness();
        state
            .ingest(&user("prompt-1", "work"), None)
            .expect("start");
        state.ingest(&record, None).expect("error fields");
        assert!(completions(&mut events).is_empty());
        assert_eq!(state.active_turn_id(), Some("claude-prompt-1"));
        state.ingest(&turn_duration(), None).expect("duration");
        let turns = completions(&mut events);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0]["status"], "failed");
    }
}

#[test]
fn the_prompt_after_an_api_error_runs_as_its_own_clean_turn() {
    let (mut state, mut events) = harness();
    state
        .ingest(&user("prompt-1", "work"), None)
        .expect("start");
    state
        .ingest(
            &api_error("server_error", "API Error: 529 Overloaded"),
            None,
        )
        .expect("api error");
    assert_eq!(completions(&mut events).len(), 1);

    state
        .ingest(&user("prompt-2", "again"), None)
        .expect("next start");
    state
        .ingest(
            &json!({"type":"assistant","sessionId":"session-1",
                "message":{"content":[{"type":"text","text":"again"}]}}),
            None,
        )
        .expect("answer");
    state.ingest(&turn_duration(), None).expect("duration");
    let turns = completions(&mut events);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["id"], "claude-prompt-2");
    assert_eq!(turns[0]["status"], "completed");
    assert!(turns[0]["error"].is_null());
}

#[test]
fn an_api_error_in_a_turn_for_hidden_input_also_ends_it() {
    let (mut state, mut events) = harness();
    state
        .ingest(
            &json!({"type":"user","sessionId":"session-1","promptId":"hidden-1","isMeta":true,
                "message":{"content":"scheduled check"}}),
            None,
        )
        .expect("hidden input");
    state
        .ingest(&api_error("authentication_failed", "Not logged in"), None)
        .expect("api error");
    let turns = completions(&mut events);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["id"], "claude-hidden-1");
    assert_eq!(turns[0]["status"], "failed");
    assert!(state.active_turn_id().is_none());
}

#[test]
fn a_sidechain_api_error_leaves_the_main_turn_running() {
    let (mut state, mut events) = harness();
    state
        .ingest(&user("prompt-1", "delegate"), None)
        .expect("start");
    let mut sidechain = api_error("server_error", "API Error: 529 Overloaded");
    sidechain["isSidechain"] = json!(true);
    state.ingest(&sidechain, None).expect("sidechain error");
    assert!(completions(&mut events).is_empty());
    assert_eq!(state.active_turn_id(), Some("claude-prompt-1"));
}
