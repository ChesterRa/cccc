#![cfg(unix)]

//! Follow-up sequences through the daemon ops: release one reply at a time,
//! intermediate-reply wake suppression markers, stop/only gates, cancel of
//! any part, and replay safety. Actors are never started; a reply to a part
//! is itself the delivery proof the release barrier needs.

use cccc_contracts::{DaemonRequest, DaemonResponse, Event};
use cccc_core::{GroupStore, HomeLayout, ledger};
use serde_json::{Map, Value, json};

fn call_raw(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    let request = DaemonRequest {
        v: 1,
        op: op.into(),
        args: args.as_object().cloned().unwrap_or_else(Map::new),
    };
    cccc_daemon::handle_request(home, &request)
}

fn call(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    let response = call_raw(home, op, args);
    assert!(
        response.ok,
        "{op} failed: {:?}",
        response.error.as_ref().map(|error| &error.message)
    );
    response
}

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    group_id: String,
}

fn fixture(title: &str) -> Fixture {
    let temp = tempfile::tempdir().expect("tempdir");
    let scope = temp.path().join("scope");
    std::fs::create_dir_all(&scope).expect("scope");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let group_id = call(&home, "group_create", json!({"title":title,"by":"user"})).result["group"]
        ["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    call(
        &home,
        "attach",
        json!({"group_id":group_id,"path":scope,"by":"user"}),
    );
    for actor in ["alice", "bob"] {
        call(
            &home,
            "actor_add",
            json!({
                "group_id":group_id,"actor_id":actor,"runtime":"custom",
                "command":["/bin/true"],"by":"user"
            }),
        );
    }
    Fixture {
        _temp: temp,
        home,
        group_id,
    }
}

impl Fixture {
    fn events(&self) -> Vec<Event> {
        let store = GroupStore::new(self.home.clone()).expect("store");
        let path = store.ledger_path(&self.group_id).expect("ledger path");
        ledger::read_all(&path).expect("ledger")
    }

    fn parts(&self, sequence_id: &str) -> Vec<Event> {
        self.events()
            .into_iter()
            .filter(|event| {
                event.data.get("follow_up_of").and_then(Value::as_str) == Some(sequence_id)
            })
            .collect()
    }

    fn send(&self, by: &str, to: &str, text: &str, extra: Value) -> DaemonResponse {
        let mut args = json!({
            "group_id":self.group_id,"by":by,"to":[to],"text":text,"message_mode":"send"
        });
        args.as_object_mut()
            .expect("args")
            .extend(extra.as_object().cloned().unwrap_or_default());
        call(&self.home, "send", args)
    }

    fn reply(&self, by: &str, reply_to: &str, text: &str) -> DaemonResponse {
        call(
            &self.home,
            "reply",
            json!({"group_id":self.group_id,"by":by,"reply_to":reply_to,"text":text}),
        )
    }

    fn start_sequence(&self, follow_ups: Value) -> String {
        let sent = self.send(
            "alice",
            "bob",
            "one",
            json!({"follow_ups":follow_ups,"message_mode":"request_reply"}),
        );
        let sequence_id = sent.result["sequence_id"]
            .as_str()
            .expect("sequence id")
            .to_owned();
        assert_eq!(
            sequence_id,
            sent.result["event"]["id"].as_str().expect("id")
        );
        sequence_id
    }
}

fn suppressed_for(event: &Event) -> Option<&str> {
    event
        .data
        .get("_cccc_follow_up_suppress_wake_for")
        .and_then(Value::as_str)
}

#[test]
fn three_part_chain_releases_one_reply_at_a_time() {
    let fixture = fixture("follow-up-chain");
    let sequence = fixture.start_sequence(json!(["two", "three"]));
    let events = fixture.events();
    let first = events
        .iter()
        .find(|event| event.id == sequence)
        .expect("part 1 in ledger");
    // The obligation moved to the final part; parts are stored normalized.
    assert_eq!(first.data["message_mode"], json!("send"));
    assert_eq!(first.data["follow_up_final_mode"], json!("request_reply"));
    assert_eq!(first.data["follow_ups"][0], json!({"text":"two"}));

    // A plain new message from the recipient is not a reply to part 1 and
    // releases nothing: the chain is keyed on `reply_to` alone.
    fixture.send("bob", "alice", "done one", json!({}));
    assert!(fixture.parts(&sequence).is_empty());

    let reply = fixture.reply("bob", &sequence, "done one, properly threaded");
    assert_eq!(
        reply.result["event"]["data"]["_cccc_follow_up_suppress_wake_for"],
        json!("alice"),
        "an intermediate reply must not wake the sequence sender"
    );
    let parts = fixture.parts(&sequence);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].data["part"], json!(2));
    assert_eq!(parts[0].data["text"], json!("two"));
    assert_eq!(parts[0].data["message_mode"], json!("send"));
    assert_eq!(parts[0].by, "alice");
    let part2 = parts[0].id.clone();

    // Replies to an older part no longer count.
    fixture.reply("bob", &sequence, "again");
    assert_eq!(fixture.parts(&sequence).len(), 1);

    let reply2 = fixture.reply("bob", &part2, "done two");
    assert_eq!(
        reply2.result["event"]["data"]["_cccc_follow_up_suppress_wake_for"],
        json!("alice")
    );
    let parts = fixture.parts(&sequence);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[1].data["part"], json!(3));
    assert_eq!(parts[1].data["message_mode"], json!("request_reply"));
    let part3 = parts[1].id.clone();

    // The final reply wakes the sender: no suppression marker.
    // Delivering the reply to the sender also records a `runtime.delivery`
    // event; only chat messages show whether a part was released.
    let messages = |fixture: &Fixture| {
        fixture
            .events()
            .iter()
            .filter(|event| event.kind == "chat.message")
            .count()
    };
    let messages_before = messages(&fixture);
    let reply3 = fixture.reply("bob", &part3, "done three");
    assert!(
        reply3.result["event"]["data"]
            .get("_cccc_follow_up_suppress_wake_for")
            .is_none()
    );
    assert_eq!(messages(&fixture), messages_before + 1);

    // Rebuilding the projection from the same ledger (a restart) and
    // re-entering the release pass append no second copy of any part: a
    // late extra reply re-runs the pass against the completed sequence.
    fixture.reply("bob", &part3, "late extra reply");
    let parts = fixture.parts(&sequence);
    assert_eq!(parts.len(), 2);
    assert_eq!(
        parts[0].data["client_id"],
        json!(format!("follow-up:{sequence}:2"))
    );
    let projection = cccc_core::follow_ups::FollowUps::from_events(&fixture.events());
    let delivered = [sequence.clone(), part2, part3].into_iter().collect();
    assert_eq!(
        projection.status(&sequence, &delivered),
        Some(cccc_core::follow_ups::Status::Completed)
    );
}

#[test]
fn stop_if_holds_the_chain_and_wakes_the_sender() {
    let fixture = fixture("follow-up-stop");
    let sequence = fixture.start_sequence(json!([{"text":"two","stop_if":"abort"}]));
    let reply = fixture.reply("bob", &sequence, "please ABORT this");
    assert!(fixture.parts(&sequence).is_empty());
    assert!(
        reply.result["event"]["data"]
            .get("_cccc_follow_up_suppress_wake_for")
            .is_none(),
        "a stopping reply wakes the sender"
    );
    fixture.reply("bob", &sequence, "changed my mind, continue");
    assert!(fixture.parts(&sequence).is_empty());
}

#[test]
fn only_if_pauses_until_a_reply_qualifies() {
    let fixture = fixture("follow-up-only-if");
    let sequence = fixture.start_sequence(json!([{"text":"two","only_if":"GREEN"}]));
    let reply = fixture.reply("bob", &sequence, "still red");
    assert!(fixture.parts(&sequence).is_empty());
    assert_eq!(
        suppressed_for(
            &fixture
                .events()
                .into_iter()
                .find(|event| {
                    event.id == reply.result["event"]["id"].as_str().expect("reply id")
                })
                .expect("reply event")
        ),
        Some("alice"),
        "a non-qualifying intermediate reply stays quiet"
    );
    fixture.reply("bob", &sequence, "now green");
    assert_eq!(fixture.parts(&sequence).len(), 1);
}

#[test]
fn cancel_of_any_part_fences_every_later_part() {
    let fixture = fixture("follow-up-cancel");
    let sequence = fixture.start_sequence(json!(["two", "three"]));
    fixture.reply("bob", &sequence, "done one");
    let parts = fixture.parts(&sequence);
    assert_eq!(parts.len(), 1);
    let part2 = parts[0].id.clone();
    // Part 2 is an ordinary send, not request_reply: cancel still accepts it.
    let cancelled = call(
        &fixture.home,
        "reply_request_cancel",
        json!({"group_id":fixture.group_id,"by":"alice","source_event_id":part2}),
    );
    assert_eq!(
        cancelled.result["event"]["kind"],
        json!("chat.reply_request.cancelled")
    );
    // A racing second cancel of the same part replays, never double-appends.
    let again = call(
        &fixture.home,
        "reply_request_cancel",
        json!({"group_id":fixture.group_id,"by":"alice","source_event_id":part2}),
    );
    assert_eq!(again.result["duplicate"], json!(true));
    fixture.reply("bob", &part2, "done two");
    assert_eq!(fixture.parts(&sequence).len(), 1, "part 3 must stay fenced");
}

#[test]
fn invalid_sequences_are_rejected_before_any_append() {
    let fixture = fixture("follow-up-invalid");
    let before = fixture.events().len();
    for args in [
        json!({"group_id":fixture.group_id,"by":"alice","to":["bob","alice"],
               "text":"one","message_mode":"send","follow_ups":["two"]}),
        json!({"group_id":fixture.group_id,"by":"alice","to":["user"],
               "text":"one","message_mode":"send","follow_ups":["two"]}),
        json!({"group_id":fixture.group_id,"by":"alice","to":["bob"],
               "text":"one","message_mode":"send","follow_ups":[]}),
        json!({"group_id":fixture.group_id,"by":"alice","to":["bob"],
               "text":"one","message_mode":"send",
               "follow_ups":["a","b","c","d","e","f"]}),
    ] {
        assert!(!call_raw(&fixture.home, "send", args).ok);
    }
    assert_eq!(fixture.events().len(), before);
    // Cross-group sends refuse follow-ups outright.
    let other = call(
        &fixture.home,
        "group_create",
        json!({"title":"follow-up-other","by":"user"}),
    )
    .result["group"]["group_id"]
        .as_str()
        .expect("other group")
        .to_owned();
    assert!(
        !call_raw(
            &fixture.home,
            "send_cross_group",
            json!({"group_id":fixture.group_id,"dst_group_id":other,"by":"alice",
               "text":"one","message_mode":"send","follow_ups":["two"]}),
        )
        .ok
    );
}

cccc_daemon::session_owner_test_entry!();
