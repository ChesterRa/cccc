use cccc_contracts::{ActorRuntime, DaemonRequest, DaemonResponse};
use cccc_core::{
    HomeLayout,
    voice_notifications::{ORIGIN_ARG, register_origin},
};
use serde_json::{Value, json};

const PRIVATE: &str = "synthetic private wording";

#[test]
fn a_reply_quotes_only_what_its_author_and_every_recipient_can_read() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let group = group(&home, "quotes", &["lead", "peer", "other"]);
    let private = send(&home, &group, "user", json!(["lead"]), PRIVATE);
    let shared = send(&home, &group, "user", json!(["lead", "peer"]), PRIVATE);

    let open = send(&home, &group, "user", json!(["@all"]), PRIVATE);

    let quote = |parent: &str, by: &str, to: Value| {
        let mut args = json!({"group_id":group,"reply_to":parent,"by":by,"text":"noted","message_mode":"send"});
        if !to.is_null() {
            args["to"] = to;
        }
        let reply = call(&home, "reply", args);
        assert_eq!(reply["event"]["data"]["reply_to"], parent);
        reply["event"]["data"]["quote_text"].clone()
    };

    for (parent, by, to, quoted) in [
        (&private, "lead", json!(["user"]), true),
        (&private, "lead", Value::Null, true),
        (&private, "lead", json!(["peer"]), false),
        (&private, "lead", json!(["@peers"]), false),
        (&private, "lead", json!(["@all"]), false),
        (&private, "peer", json!(["user"]), false),
        (&private, "peer", Value::Null, false),
        (&shared, "lead", json!(["peer"]), true),
        // "other" could be made foreman later and read the reply then.
        (&shared, "peer", json!(["@foreman"]), false),
        (&open, "peer", json!(["@foreman"]), true),
        (&open, "lead", json!(["@peers"]), true),
        (&shared, "lead", json!(["@chet"]), true),
        (&shared, "lead", json!(["peer", "other"]), false),
        (&private, "user", json!(["peer"]), true),
    ] {
        let expected = if quoted { json!(PRIVATE) } else { Value::Null };
        assert_eq!(quote(parent, by, to.clone()), expected, "{by} to {to}");
    }
}

#[test]
fn chet_quotes_only_what_the_members_it_reaches_can_read() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let group = group(&home, "chet", &["lead", "peer"]);
    let private = send(&home, &group, "user", json!(["lead"]), PRIVATE);
    let origin = "0123456789abcdef0123456789abcdef";
    register_origin(&home, origin, "generation", "thread", ActorRuntime::Codex).expect("origin");

    for (to, quoted) in [("lead", true), ("peer", false), ("user", true)] {
        let reply = call(
            &home,
            "reply",
            json!({"group_id":group,"reply_to":private,"by":"user",(ORIGIN_ARG):origin,
                "to":[to],"text":"noted","message_mode":"send"}),
        );
        assert_eq!(reply["event"]["by"], "svc:chet");
        assert_eq!(
            reply["event"]["data"]["quote_text"],
            if quoted { json!(PRIVATE) } else { Value::Null },
            "to {to}"
        );
    }
}

#[test]
fn retrying_a_question_without_its_quote_returns_the_first_event() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let group = group(&home, "question", &["lead", "peer"]);
    let private = send(&home, &group, "user", json!(["lead"]), PRIVATE);
    let ask = || {
        call(
            &home,
            "send",
            json!({"group_id":group,"by":"peer","to":["user"],"text":"","message_mode":"request_reply",
                "client_id":"ask-1","reply_to":private,"quote_text":PRIVATE,
                "question":{"v":1,"prompt":"Which one?"}}),
        )
    };
    let first = ask();
    assert_eq!(first["event"]["data"].get("quote_text"), None);
    assert_eq!(ask()["event"]["id"], first["event"]["id"]);
}

#[test]
fn a_member_added_later_gets_no_quote_of_an_earlier_message() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let group = group(&home, "joined later", &["lead", "peer"]);
    let earlier = send(&home, &group, "user", json!(["@all"]), PRIVATE);
    add_actor(&home, &group, "late");
    let later = send(&home, &group, "user", json!(["@all"]), PRIVATE);

    for (parent, to, quoted) in [
        (&earlier, json!(["peer"]), true),
        (&earlier, json!(["late"]), false),
        (&earlier, json!(["@all"]), false),
        (&earlier, json!(["@peers"]), false),
        (&later, json!(["late"]), true),
        (&later, json!(["@all"]), true),
    ] {
        let reply = call(
            &home,
            "reply",
            json!({"group_id":group,"reply_to":parent,"by":"lead","to":to,"text":"noted","message_mode":"send"}),
        );
        assert_eq!(
            reply["event"]["data"]["quote_text"],
            if quoted { json!(PRIVATE) } else { Value::Null },
            "to {to}"
        );
    }
}

#[test]
fn a_relayed_reply_quotes_only_what_its_author_can_read() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
    let source = group(&home, "source", &["lead", "peer"]);
    let destination = group(&home, "destination", &["remote", "bystander"]);
    let sent = call(
        &home,
        "send_cross_group",
        json!({"group_id":source,"dst_group_id":destination,"by":"lead","to":["remote"],
            "text":PRIVATE,"message_mode":"send","insight":"synthetic"}),
    );
    let (record, copy) = (&sent["src_event"]["id"], &sent["dst_event"]["id"]);

    for (by, to, quoted) in [
        ("remote", Value::Null, true),
        ("bystander", Value::Null, false),
        ("remote", json!([format!("{source}::peer")]), false),
    ] {
        let mut args = json!({"group_id":destination,"reply_to":copy,"by":by,"text":"answer","message_mode":"send"});
        if !to.is_null() {
            args["to"] = to.clone();
        }
        let reply = call(&home, "reply", args);
        assert_eq!(
            reply["dst_event"]["data"]["quote_text"],
            if quoted { json!(PRIVATE) } else { Value::Null },
            "{by} to {to}"
        );
        if by == "bystander" {
            assert_eq!(reply["event"]["data"].get("quote_text"), None);
        }
    }

    // Another member's record of what it sent is not this member's to quote.
    for (by, quoted) in [("lead", true), ("peer", false)] {
        let next = call(
            &home,
            "send_cross_group",
            json!({"group_id":source,"dst_group_id":destination,"by":by,"to":["remote"],
                "reply_to":record,"text":"more","message_mode":"send","insight":"synthetic"}),
        );
        for event in ["src_event", "dst_event"] {
            assert_eq!(
                next[event]["data"]["quote_text"],
                if quoted { json!(PRIVATE) } else { Value::Null },
                "{event} by {by}"
            );
        }
    }
}

fn group(home: &HomeLayout, title: &str, actors: &[&str]) -> String {
    let created = call(home, "group_create", json!({"title":title}));
    let id = created["group"]["group_id"].as_str().expect("group id");
    for actor in actors {
        add_actor(home, id, actor);
    }
    id.to_owned()
}

fn add_actor(home: &HomeLayout, group: &str, actor: &str) {
    call(
        home,
        "actor_add",
        json!({"group_id":group,"actor_id":actor,"by":"user"}),
    );
}

fn send(home: &HomeLayout, group: &str, by: &str, to: Value, text: &str) -> String {
    let sent = call(
        home,
        "send",
        json!({"group_id":group,"by":by,"to":to,"text":text,"message_mode":"send"}),
    );
    sent["event"]["id"].as_str().expect("event id").to_owned()
}

fn call(home: &HomeLayout, op: &str, args: Value) -> Value {
    let response: DaemonResponse = cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().expect("args"),
        },
    );
    assert!(response.ok, "{op}: {:?}", response.error);
    json!(response.result)
}
