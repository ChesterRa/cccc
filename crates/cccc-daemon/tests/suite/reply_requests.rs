#![cfg(unix)]

// Included by the crate-level integration test harness.

use cccc_contracts::{DaemonError, DaemonRequest, DaemonResponse, Event};
use cccc_core::{GroupStore, HomeLayout, ledger};
use serde_json::{Map, Value, json};

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    group_id: String,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let created = call(&home, "group_create", json!({"title": "reply requests"}));
        let group_id = created.result["group"]["group_id"]
            .as_str()
            .expect("group id")
            .to_owned();
        let fixture = Self {
            _temp: temp,
            home,
            group_id,
        };
        fixture.add_actor("lead");
        fixture
    }

    fn add_actor(&self, actor_id: &str) {
        self.ok(
            "actor_add",
            json!({"actor_id": actor_id, "runtime": "custom", "by": "user"}),
        );
    }

    fn args(&self, args: Value) -> Value {
        let mut args = args.as_object().cloned().expect("args");
        args.insert("group_id".into(), json!(self.group_id));
        Value::Object(args)
    }

    fn ok(&self, op: &str, args: Value) -> Map<String, Value> {
        call(&self.home, op, self.args(args)).result
    }

    fn fail(&self, op: &str, args: Value) -> DaemonError {
        let response = handle(&self.home, op, self.args(args));
        assert!(!response.ok, "{op} should fail: {:?}", response.result);
        response.error.expect("error")
    }

    fn ask(&self, question: Value) -> String {
        let sent = self.ok(
            "send",
            json!({
                "by": "lead",
                "to": ["user"],
                "message_mode": "request_reply",
                "text": "The TUI is narrow.",
                "question": question,
            }),
        );
        sent["event"]["id"].as_str().expect("id").to_owned()
    }

    fn ask_plain(&self, text: &str) -> String {
        let sent = self.ok(
            "send",
            json!({"by": "lead", "to": ["user"], "message_mode": "request_reply", "text": text}),
        );
        sent["event"]["id"].as_str().expect("id").to_owned()
    }

    fn answer(&self, source: &str, client_id: &str, answer: Value) -> Map<String, Value> {
        self.ok(
            "reply_request_answer",
            json!({"source_event_id": source, "by": "user", "client_id": client_id, "answer": answer}),
        )
    }

    fn status(&self, event_id: &str) -> Value {
        self.ok("ledger_statuses", json!({"event_ids": [event_id]}))["statuses"][event_id].clone()
    }

    fn ledger_path(&self) -> std::path::PathBuf {
        GroupStore::new(self.home.clone())
            .expect("store")
            .ledger_path(&self.group_id)
            .expect("ledger")
    }

    fn legacy_remove_actor(&self, actor_id: &str) {
        let store = GroupStore::new(self.home.clone()).expect("store");
        store
            .mutate(&self.group_id, |group| {
                cccc_core::actors::remove(group, actor_id)?;
                Ok(())
            })
            .expect("remove from Group");
        // Older removals committed this record without closing reply requests.
        let mut event = Event::new("actor.remove", &self.group_id);
        event.by = "user".into();
        event.data.insert("actor_id".into(), json!(actor_id));
        ledger::append(&self.ledger_path(), &event).expect("record historical removal");
    }
}

#[test]
fn a_reply_never_substitutes_a_title_for_a_departed_participant_id() {
    let f = Fixture::new();
    f.add_actor("former");
    let from = f.ok(
        "send",
        json!({
            "by":"former", "to":["user"], "message_mode":"send", "text":"From former"
        }),
    )["event"]["id"]
        .clone();
    let own = f.ok(
        "send",
        json!({
            "by":"user", "to":["former"], "message_mode":"mail", "text":"To former"
        }),
    )["event"]["id"]
        .clone();
    let mut reply = json!({
        "by":"user", "reply_to":from, "text":"Thanks", "message_mode":"mail", "client_id":"accepted"
    });
    let accepted = f.ok("reply", reply.clone());
    assert_eq!(accepted["event"]["data"]["to"], json!(["former"]));
    let mut upload =
        json!({"operation":"reply", "by":"user", "reply_to":from, "has_attachments":true});
    assert_eq!(
        f.ok("message_upload_preflight", upload.clone())["ready"],
        true
    );

    f.ok("actor_remove", json!({"actor_id":"former","by":"user"}));
    f.ok(
        "actor_add",
        json!({"actor_id":"other","title":"Former","by":"user","runtime":"custom"}),
    );
    let groups = GroupStore::new(f.home.clone()).expect("store");
    groups
        .mutate(&f.group_id, |group| {
            group.state = cccc_contracts::GroupState::Paused;
            group
                .actors
                .iter_mut()
                .find(|a| a.id == "other")
                .expect("new member")
                .enabled = false;
            Ok(())
        })
        .expect("pause");
    let before = std::fs::read(f.ledger_path()).expect("ledger");

    // An already accepted request keeps its original receipt.
    assert_eq!(f.ok("reply", reply.clone())["event"], accepted["event"]);
    upload["client_id"] = json!("accepted");
    assert_eq!(
        f.ok("message_upload_preflight", upload.clone())["duplicate"],
        true
    );
    upload
        .as_object_mut()
        .expect("upload request")
        .remove("client_id");
    assert_eq!(
        f.fail("message_upload_preflight", upload.clone()).code,
        "invalid_recipient"
    );
    reply["client_id"] = json!("new");
    assert_eq!(f.fail("reply", reply.clone()).code, "invalid_recipient");
    for (parent, to) in [
        (from.clone(), json!(["former"])),
        (from.clone(), json!(["@former"])),
        (from.clone(), json!(["lead", "former"])),
        (own.clone(), json!(["former"])),
    ] {
        for op in ["reply", "send"] {
            let args =
                json!({"by":"user","text":"Check","message_mode":"send","reply_to":parent,"to":to});
            let mut check = args.clone();
            check["operation"] = json!(op);
            check["has_attachments"] = json!(true);
            assert_eq!(
                f.fail("message_upload_preflight", check).code,
                "invalid_recipient"
            );
            assert_eq!(f.fail(op, args).code, "invalid_recipient");
        }
    }
    reply["reply_to"] = own;
    assert_eq!(f.fail("reply", reply.clone()).code, "invalid_recipient");
    assert_eq!(std::fs::read(f.ledger_path()).expect("ledger"), before);
    let unchanged = groups.load(&f.group_id).expect("group");
    assert_eq!(unchanged.state, cccc_contracts::GroupState::Paused);
    assert!(
        !cccc_core::actors::find(&unchanged, "other")
            .expect("member after rejected reply")
            .enabled
    );

    // A deliberate redirect by ID and a fresh send by title still work.
    reply["to"] = json!(["other"]);
    assert_eq!(
        f.ok("reply", reply)["event"]["data"]["to"],
        json!(["other"])
    );
    let fresh = f.ok(
        "send",
        json!({"by":"user","text":"New","message_mode":"mail","to":["former"]}),
    );
    assert_eq!(fresh["event"]["data"]["to"], json!(["other"]));
}

fn choice() -> Value {
    json!({
        "v": 1,
        "prompt": "Where should the task count go?",
        "options": [
            {"label": "Group page only", "consequence": "the main screen stays simple"},
            {"label": "Add a column"}
        ],
        "recommended": {"option_id": "A", "reason": "60 columns is a hard limit"}
    })
}

#[test]
fn a_question_to_the_user_is_stored_with_the_text_it_generates() {
    let f = Fixture::new();
    let id = f.ask(choice());
    let status = f.status(&id);
    assert_eq!(status["user_request"]["question"], "valid");
    assert_eq!(status["user_request"]["requester"], "available");
    let event = f.ok("ledger_tail", json!({"kind": "chat", "limit": 1}))["events"][0].clone();
    assert_eq!(event["id"], json!(id));
    assert_eq!(event["data"]["question"]["context"], "The TUI is narrow.");
    assert_eq!(event["data"]["question"]["options"][1]["id"], "B");
    assert_eq!(
        event["data"]["text"],
        "The TUI is narrow.\n\nWhere should the task count go?\n\n\
         A. Group page only — the main screen stays simple\n\
         B. Add a column\n\
         Recommended: A — 60 columns is a hard limit\n\n\
         Reply with A, B, or your own answer."
    );

    f.add_actor("peer");
    for (args, code) in [
        (
            json!({"by": "lead", "to": ["peer"], "message_mode": "request_reply", "text": "", "question": choice()}),
            "invalid_question",
        ),
        (
            json!({"by": "lead", "to": ["user"], "message_mode": "send", "text": "", "question": choice()}),
            "invalid_question",
        ),
        (
            json!({"by": "lead", "to": ["user"], "message_mode": "request_reply", "text": "", "question": {"v": 1, "prompt": "p", "options": [{"label": "only"}]}}),
            "invalid_question",
        ),
        (
            json!({"by": "lead", "to": ["user"], "message_mode": "send", "text": "forged", "answer": {"v": 1, "option_id": "A"}}),
            "invalid_args",
        ),
        // Neither could ever be listed among the user's open requests.
        (
            json!({"by": "user", "to": ["user"], "message_mode": "request_reply", "text": "", "question": choice()}),
            "invalid_question",
        ),
        (
            json!({"by": "lead", "to": ["user"], "message_mode": "request_reply", "text": "", "question": choice(), "dst_group_id": "g_elsewhere"}),
            "invalid_question",
        ),
    ] {
        assert_eq!(f.fail("send", args.clone()).code, code, "{args}");
    }
    let too_long = f.fail(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "request_reply", "text": "", "question": {"v": 1, "prompt": "é".repeat(501)}}),
    );
    assert_eq!(too_long.details["field"], "question.prompt");
    assert_eq!(too_long.details["limit"], 500);
    assert_eq!(too_long.details["actual"], 501);
    assert_eq!(
        f.fail(
            "reply",
            json!({"by": "lead", "reply_to": id, "text": "", "question": choice()})
        )
        .code,
        "invalid_question"
    );
    assert_eq!(
        f.fail(
            "send_cross_group",
            json!({"by": "lead", "dst_group_id": f.group_id, "to": ["user"], "text": "x", "question": choice()})
        )
        .code,
        "invalid_question"
    );
}

#[test]
fn an_answer_closes_the_request_once_and_reaches_the_requester() {
    let f = Fixture::new();
    let id = f.ask(choice());
    let answered = f.answer(&id, "first", json!({"v": 1, "option_id": "B"}));
    let event = &answered["event"];
    assert_eq!(event["by"], "user");
    assert_eq!(event["data"]["reply_to"], json!(id));
    assert_eq!(event["data"]["to"], json!(["lead"]));
    assert_eq!(event["data"]["text"], "Selected B: Add a column");
    assert_eq!(event["data"]["answer"], json!({"v": 1, "option_id": "B"}));
    // The quote names the question, which a long context would push out.
    assert_eq!(
        event["data"]["quote_text"],
        "Where should the task count go?"
    );
    let status = f.status(&id);
    assert_eq!(status["obligation_status"]["user"]["replied"], true);
    assert_eq!(status["user_request"]["reply_event_id"], event["id"]);

    let retry = f.answer(&id, "first", json!({"v": 1, "option_id": "B"}));
    assert_eq!(retry["duplicate"], true);
    assert_eq!(retry["event"]["id"], event["id"]);
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": id, "client_id": "first", "answer": {"v": 1, "option_id": "A"}})
        )
        .code,
        "idempotency_conflict"
    );
    let closed = f.fail(
        "reply_request_answer",
        json!({"source_event_id": id, "client_id": "second", "answer": {"v": 1, "option_id": "A"}}),
    );
    assert_eq!(closed.code, "reply_request_closed");
    assert_eq!(closed.details["state"], "answered");

    let long = f.ok(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "request_reply",
               "text": "Background. ".repeat(40), "question": choice()}),
    );
    let long = long["event"]["id"].as_str().expect("id");
    let answered = f.answer(long, "long", json!({"v": 1, "option_id": "A"}));
    assert_eq!(
        answered["event"]["data"]["quote_text"],
        "Where should the task count go?"
    );

    // Free text is delivered exactly as written.
    let other = f.ask(choice());
    let written = "  both, but the group page first\n";
    let answered = f.answer(&other, "other", json!({"v": 1, "text": written}));
    assert_eq!(
        answered["event"]["data"]["text"],
        format!("Other: {written}")
    );
    assert_eq!(answered["event"]["data"]["answer"]["text"], written);

    // A request without a question gets an ordinary reply in the user's words.
    let plain = f.ask_plain("Which directory should I use?");
    assert_eq!(f.status(&plain)["user_request"]["question"], "none");
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": plain, "client_id": "plain-choice", "answer": {"v": 1, "option_id": "A"}})
        )
        .code,
        "invalid_answer"
    );
    let replied = f.answer(&plain, "plain", json!({"v": 1, "text": "/srv/data"}));
    assert_eq!(replied["event"]["data"]["text"], "/srv/data");
    assert!(replied["event"]["data"].get("answer").is_none());

    let cancelled = f.ask(choice());
    f.ok(
        "reply_request_cancel",
        json!({"source_event_id": cancelled, "by": "lead"}),
    );
    let error = f.fail(
        "reply_request_answer",
        json!({"source_event_id": cancelled, "client_id": "late", "answer": {"v": 1, "option_id": "A"}}),
    );
    assert_eq!(error.details["state"], "cancelled");
}

#[test]
fn a_choice_with_note_is_recorded_once_and_retries_compare_the_entire_answer() {
    let f = Fixture::new();
    let id = f.ask(choice());
    let note = "  Keep the narrow view.\n中文说明\n";
    let answer = json!({"v": 2, "option_id": "B", "note": note});
    for invalid in [
        json!({"v": 2, "option_id": "C", "note": "not offered"}),
        json!({"v": 2, "option_id": "B", "note": " \n "}),
        json!({"v": 1, "option_id": "B", "note": "wrong version"}),
    ] {
        assert_eq!(
            f.fail(
                "reply_request_answer",
                json!({"source_event_id": id, "client_id": "invalid", "answer": invalid}),
            )
            .code,
            "invalid_answer"
        );
    }
    let result = f.answer(&id, "note-first", answer.clone());
    let event = &result["event"];
    assert_eq!(event["by"], "user");
    assert_eq!(event["data"]["reply_to"], json!(id));
    assert_eq!(event["data"]["to"], json!(["lead"]));
    assert_eq!(event["data"]["answer"], answer);
    assert_eq!(
        event["data"]["text"],
        format!("Selected B: Add a column\n\nNote: {note}")
    );
    assert_eq!(
        event["data"]["quote_text"],
        "Where should the task count go?"
    );
    assert_eq!(f.status(&id)["user_request"]["reply_event_id"], event["id"]);

    let retry = f.answer(&id, "note-first", answer);
    assert_eq!(retry["duplicate"], true);
    assert_eq!(retry["event"]["id"], event["id"]);
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": id, "client_id": "note-first", "answer":
                {"v": 2, "option_id": "B", "note": "different"}}),
        )
        .code,
        "idempotency_conflict"
    );
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": id, "client_id": "note-second", "answer":
                {"v": 2, "option_id": "A", "note": "later"}}),
        )
        .code,
        "reply_request_closed"
    );
}

#[test]
fn an_answer_carries_its_files_and_a_replay_compares_them() {
    let f = Fixture::new();
    let id = f.ask(choice());
    let shot = cccc_core::blobs::store(&f.home, &f.group_id, b"screenshot").expect("blob");
    let other = cccc_core::blobs::store(&f.home, &f.group_id, b"another").expect("blob");
    let file = |info: &cccc_core::blobs::BlobInfo, title: &str| json!({"kind":"file","path":info.path,"title":title,"mime_type":"image/png","bytes":info.bytes,"sha256":info.sha256});
    let answer = json!({"v": 2, "option_id": "A", "note": "See the picture."});
    let args = |client_id: &str, files: Option<Value>| {
        let mut args =
            json!({"source_event_id": id, "by": "user", "client_id": client_id, "answer": answer});
        if let Some(files) = files {
            args["attachments"] = files;
        }
        args
    };
    let lines = || {
        std::fs::read_to_string(f.ledger_path())
            .expect("ledger")
            .lines()
            .count()
    };

    // A file outside this Group's blob store is refused before anything is written.
    let before = lines();
    let missing = format!("state/blobs/{}", "0".repeat(64));
    assert_eq!(
        f.fail(
            "reply_request_answer",
            args(
                "missing",
                Some(json!([{"path": missing, "title": "gone.png"}]))
            )
        )
        .code,
        "invalid_attachments"
    );
    assert_eq!(lines(), before);

    let recorded = f.ok(
        "reply_request_answer",
        args("files", Some(json!([file(&shot, "shot.png")]))),
    );
    let event = &recorded["event"];
    assert_eq!(
        event["data"]["attachments"],
        json!([file(&shot, "shot.png")])
    );
    assert_eq!(event["data"]["answer"], answer);
    assert_eq!(event["data"]["to"], json!(["lead"]));
    assert_eq!(f.status(&id)["user_request"]["reply_event_id"], event["id"]);

    // The same files replay the answer; other files, a renamed file or none conflict.
    let replay = f.ok(
        "reply_request_answer",
        args("files", Some(json!([file(&shot, "shot.png")]))),
    );
    assert_eq!(replay["event"]["id"], event["id"]);
    assert_eq!(replay["duplicate"], true);
    for files in [
        Some(json!([file(&other, "shot.png")])),
        Some(json!([file(&shot, "renamed.png")])),
        Some(json!([file(&shot, "shot.png"), file(&other, "more.png")])),
        Some(json!([])),
        None,
    ] {
        assert_eq!(
            f.fail("reply_request_answer", args("files", files.clone()))
                .code,
            "idempotency_conflict",
            "{files:?}"
        );
    }
    // An answer recorded without files is not replayed by one that brings some.
    let plain = f.ask(choice());
    f.answer(&plain, "plain", json!({"v": 1, "option_id": "B"}));
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": plain, "by": "user", "client_id": "plain",
                   "answer": {"v": 1, "option_id": "B"}, "attachments": [file(&shot, "shot.png")]})
        )
        .code,
        "idempotency_conflict"
    );
}

#[test]
fn a_staged_answer_upload_is_checked_without_writing_or_resolving_files() {
    let f = Fixture::new();
    let id = f.ask(choice());
    let answer = json!({"v": 1, "option_id": "A"});
    // Identities of staged files: not in the blob store yet, and never looked up.
    let staged = json!([{"path": format!("state/blobs/{}", "a".repeat(64)), "title": "shot.png"}]);
    let preflight = |source: &str, client_id: &str, files: &Value| {
        json!({"operation": "answer", "source_event_id": source, "by": "user", "client_id": client_id,
               "answer": answer, "has_attachments": true, "attachments": files})
    };
    let lines = || {
        std::fs::read_to_string(f.ledger_path())
            .expect("ledger")
            .lines()
            .count()
    };
    let before = lines();
    assert_eq!(
        f.ok(
            "message_upload_preflight",
            preflight(&id, "upload", &staged)
        ),
        json!({"ready": true}).as_object().cloned().expect("ready")
    );
    let mut extra = preflight(&id, "upload", &staged);
    extra["text"] = json!("not an answer argument");
    assert_eq!(
        f.fail("message_upload_preflight", extra).code,
        "invalid_args"
    );
    let mut wrong = preflight(&id, "upload", &staged);
    wrong["answer"] = json!({"v": 1, "option_id": "Z"});
    assert_eq!(
        f.fail("message_upload_preflight", wrong).code,
        "invalid_answer"
    );
    assert_eq!(lines(), before, "a preflight writes nothing");

    // Once the answer is written with the stored file, the same identity replays it.
    let stored = cccc_core::blobs::store(&f.home, &f.group_id, b"screenshot").expect("blob");
    let written = f.ok(
        "reply_request_answer",
        json!({"source_event_id": id, "by": "user", "client_id": "upload", "answer": answer,
               "attachments": [{"kind":"file","path":stored.path,"title":"shot.png","bytes":stored.bytes,"sha256":stored.sha256}]}),
    );
    // Delivery of the answer above may still append receipts during the
    // checks below. No other event may change, even if the count stays equal.
    let answer_id = written["event"]["id"].as_str().expect("answer ID");
    let without_answer_receipts = || {
        ledger::read_all(&f.ledger_path())
            .expect("ledger")
            .into_iter()
            .filter(|event| {
                event.kind != "runtime.delivery"
                    || event.data.get("source_event_id").and_then(Value::as_str) != Some(answer_id)
            })
            .collect::<Vec<_>>()
    };
    let after = without_answer_receipts();
    let identity = json!([{"path": stored.path, "title": "shot.png"}]);
    let replay = f.ok(
        "message_upload_preflight",
        preflight(&id, "upload", &identity),
    );
    assert_eq!(replay["ready"], false);
    assert_eq!(replay["duplicate"], true);
    assert_eq!(replay["result"]["event"]["id"], written["event"]["id"]);
    assert_eq!(replay["result"]["duplicate"], true);
    assert_eq!(
        f.fail(
            "message_upload_preflight",
            preflight(&id, "upload", &staged)
        )
        .code,
        "idempotency_conflict"
    );
    assert_eq!(
        f.fail(
            "message_upload_preflight",
            preflight(&id, "another", &staged)
        )
        .code,
        "reply_request_closed"
    );
    assert_eq!(
        without_answer_receipts(),
        after,
        "a preflight writes nothing"
    );
}

#[test]
fn files_for_a_requester_on_a_paired_device_are_refused_before_anything_is_written() {
    // A session on a paired device receives text only: an answer with files would close the
    // request and never reach it. The files are refused; the same answer in words is recorded.
    let f = Fixture::new();
    let id = f.ask(choice());
    GroupStore::new(f.home.clone())
        .expect("store")
        .mutate(&f.group_id, |group| {
            let lead = group
                .actors
                .iter_mut()
                .find(|actor| actor.id == "lead")
                .expect("lead");
            lead.external_session_id = format!(
                "{}device-1:claude",
                cccc_contracts::session_node::REMOTE_SOURCE_PREFIX
            );
            Ok(())
        })
        .expect("bind the requester to a paired device");
    let stored = cccc_core::blobs::store(&f.home, &f.group_id, b"screenshot").expect("blob");
    let answer = json!({"v": 1, "option_id": "A"});
    let lines = || {
        std::fs::read_to_string(f.ledger_path())
            .expect("ledger")
            .lines()
            .count()
    };
    let before = lines();
    // Refused in the upload's preflight, before its staged files are kept, and where it is written.
    assert_eq!(
        f.fail(
            "message_upload_preflight",
            json!({"operation": "answer", "source_event_id": id, "by": "user", "client_id": "files",
                   "answer": answer, "has_attachments": true,
                   "attachments": [{"path": stored.path, "title": "shot.png"}]})
        )
        .code,
        "attachments_unsupported"
    );
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": id, "by": "user", "client_id": "files", "answer": answer,
                   "attachments": [{"kind":"file","path":stored.path,"title":"shot.png","bytes":stored.bytes,"sha256":stored.sha256}]})
        )
        .code,
        "attachments_unsupported"
    );
    assert_eq!(lines(), before, "a refused answer writes nothing");
    let recorded = f.answer(&id, "words", answer.clone());
    assert_eq!(recorded["event"]["data"]["to"], json!(["lead"]));
    assert!(recorded["event"]["data"].get("attachments").is_none());
}

#[test]
fn chet_answers_once_for_the_current_period_and_followups_stay_in_the_thread() {
    use cccc_core::user_requests::CHET_ANSWER_FOR_FIELD;
    use cccc_core::voice_notifications::{ORIGIN_ARG, register_origin};

    let f = Fixture::new();
    let origin = uuid::Uuid::new_v4().simple().to_string();
    register_origin(
        &f.home,
        &origin,
        "fixture-generation",
        "fixture-thread",
        cccc_contracts::ActorRuntime::Codex,
    )
    .expect("Chet origin");
    let set_unattended = |enabled| {
        call(
            &f.home,
            "unattended_update",
            json!({"by":"user","enabled":enabled}),
        );
    };
    let answer_args = |source: &str, client_id: &str| {
        let mut args = json!({
            "reply_to":source,"by":"user","actor_id":"user","message_mode":"send",
            "client_id":client_id,"require_peer_insight":true,
            "answer":{"v":2,"option_id":"A","note":"Use the existing page."}
        });
        args[ORIGIN_ARG] = json!(origin);
        args
    };

    let old = f.ask(choice());
    set_unattended(true);
    assert_eq!(
        f.fail("reply", answer_args(&old, "old")).code,
        "unattended_unavailable"
    );
    let current = f.ask(choice());
    let later = f.ask(choice());
    let mut no_origin = answer_args(&current, "answer");
    no_origin
        .as_object_mut()
        .expect("arguments")
        .remove(ORIGIN_ARG);
    assert_eq!(f.fail("reply", no_origin).code, "invalid_args");
    let mut from_member = answer_args(&current, "member");
    from_member["by"] = json!("lead");
    assert_eq!(f.fail("reply", from_member).code, "permission_denied");
    let mut with_question = answer_args(&current, "question");
    with_question["question"] = choice();
    assert_eq!(f.fail("reply", with_question).code, "invalid_question");
    // Files come only with the user's own answer, even when they are stored.
    let stored = cccc_core::blobs::store(&f.home, &f.group_id, b"chet file").expect("blob");
    let mut with_files = answer_args(&current, "files");
    with_files["attachments"] = json!([{"kind":"file","path":stored.path,"title":"chet.txt"}]);
    assert_eq!(f.fail("reply", with_files).code, "invalid_args");
    let ordinary = f.ok(
        "reply",
        json!({"reply_to":current,"by":"user",(ORIGIN_ARG):origin,"text":"I'll check."}),
    );
    assert_eq!(ordinary["event"]["by"], "svc:chet");
    assert_eq!(
        f.status(&current)["obligation_status"]["user"]["replied"],
        false
    );

    let args = answer_args(&current, "answer");
    let answer = f.ok("reply", args.clone());
    let event = &answer["event"];
    assert_eq!(event["by"], "svc:chet");
    assert_eq!(event["data"]["to"], json!(["lead"]));
    assert_eq!(event["data"][CHET_ANSWER_FOR_FIELD], "user");
    assert_eq!(event["data"]["answer"], args["answer"]);
    assert!(event["data"].get(ORIGIN_ARG).is_none());
    let status = f.status(&current);
    assert_eq!(status["obligation_status"]["user"]["replied"], true);
    assert_eq!(status["user_request"]["reply_event_id"], event["id"]);
    assert_eq!(status["user_request"]["reply_by"], "svc:chet");
    assert_eq!(
        f.ok("user_reply_requests", json!({"by":"user"}))["total"],
        2
    );
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({
                "source_event_id":current,"client_id":"answer","answer":{"v":1,"option_id":"B"}
            })
        )
        .code,
        "reply_request_closed"
    );

    set_unattended(false);
    let retry = f.ok("reply", args);
    assert_eq!(retry["duplicate"], true);
    assert_eq!(retry["event"]["id"], event["id"]);
    let followup = f.ok(
        "reply",
        json!({"reply_to":event["id"],"by":"lead","text":"Understood."}),
    );
    assert_eq!(followup["event"]["data"]["to"], json!(["user"]));
    let correction = f.ok(
        "reply",
        json!({"reply_to":event["id"],"by":"user","text":"Please use the other option."}),
    );
    assert_eq!(correction["event"]["data"]["to"], json!(["lead"]));
    assert_eq!(
        f.fail("reply", answer_args(&later, "after-off")).code,
        "unattended_unavailable"
    );
    set_unattended(true);
    assert_eq!(
        f.fail("reply", answer_args(&later, "previous-period")).code,
        "unattended_unavailable"
    );
}

#[test]
fn a_retry_returns_only_the_answer_the_requester_received() {
    let f = Fixture::new();
    f.add_actor("other");
    // An ordinary reply that used the client_id is not this answer, even with
    // the same text: here one to another Actor and one sent as Mail.
    let id = f.ask_plain("Which directory should I use?");
    f.ok(
        "reply",
        json!({"by": "user", "reply_to": id, "to": ["other"], "text": "/srv", "client_id": "to-other"}),
    );
    f.ok(
        "reply",
        json!({"by": "user", "reply_to": id, "to": ["lead"], "message_mode": "mail",
               "text": "/srv", "client_id": "as-mail"}),
    );
    for client_id in ["to-other", "as-mail"] {
        let error = f.fail(
            "reply_request_answer",
            json!({"source_event_id": id, "client_id": client_id, "answer": {"v": 1, "text": "/srv"}}),
        );
        assert_eq!(error.code, "idempotency_conflict");
    }

    // An answer to a question is the structured one, not the same words sent
    // to the requester as an ordinary reply.
    let id = f.ask(choice());
    f.ok(
        "reply",
        json!({"by": "user", "reply_to": id, "to": ["lead"], "text": "both", "client_id": "words"}),
    );
    let error = f.fail(
        "reply_request_answer",
        json!({"source_event_id": id, "client_id": "words", "answer": {"v": 1, "text": "both"}}),
    );
    assert_eq!(error.code, "idempotency_conflict");

    // A stored answer is returned only with the text that answer generates,
    // which is what the requester reads; an imported record may differ.
    let id = f.ask(choice());
    let mut imported = cccc_contracts::Event::new("chat.message", &f.group_id);
    imported.by = "user".into();
    imported.data = json!({
        "reply_to": id, "to": ["lead"], "message_mode": "send", "client_id": "imported",
        "answer": {"v": 1, "option_id": "A"}, "text": "Selected B: Add a column"
    })
    .as_object()
    .cloned()
    .expect("data");
    let store = GroupStore::new(f.home.clone()).expect("store");
    cccc_core::ledger::append(&store.ledger_path(&f.group_id).expect("ledger"), &imported)
        .expect("append");
    let error = f.fail(
        "reply_request_answer",
        json!({"source_event_id": id, "client_id": "imported", "answer": {"v": 1, "option_id": "A"}}),
    );
    assert_eq!(error.code, "idempotency_conflict");

    // The answer itself comes back on retry after its requester left.
    let id = f.ask(choice());
    let answered = f.answer(&id, "kept", json!({"v": 1, "option_id": "A"}));
    f.ok("actor_remove", json!({"actor_id": "lead", "by": "user"}));
    let retry = f.answer(&id, "kept", json!({"v": 1, "option_id": "A"}));
    assert_eq!(retry["duplicate"], true);
    assert_eq!(retry["event"]["id"], answered["event"]["id"]);

    // The lookup comes before the request's checks, so a later refusal proves
    // that nothing was recorded. A used client_id whose request cannot be
    // found is unconfirmed rather than refused as a bad source.
    let error = f.fail(
        "reply_request_answer",
        json!({"source_event_id": "missing", "client_id": "kept", "answer": {"v": 1, "option_id": "A"}}),
    );
    assert_eq!(error.code, "idempotency_unavailable");
    let error = f.fail(
        "reply_request_answer",
        json!({"source_event_id": "missing", "client_id": "fresh", "answer": {"v": 1, "option_id": "A"}}),
    );
    assert_eq!(error.code, "invalid_source_event");
}

#[test]
fn question_files_are_part_of_one_answerable_request_and_survive_a_retry() {
    let f = Fixture::new();
    let scope = f._temp.path().join("scope");
    std::fs::create_dir_all(&scope).expect("scope");
    std::fs::write(scope.join("plan.txt"), b"plan").expect("file");
    std::fs::write(scope.join("图.png"), b"image").expect("file");
    f.ok("attach", json!({"path": scope, "by": "user"}));
    let request = json!({
        "by":"lead", "to":["user"], "message_mode":"request_reply", "question":choice(),
        "client_id":" decision ", "paths":["图.png", "plan.txt"]
    });
    let first = f.ok("send_files", request.clone());
    let event = &first["event"];
    let data = &event["data"];
    assert_eq!(data["client_id"], "decision");
    assert_eq!(data["attachments"][0]["kind"], "image");
    assert_eq!(data["attachments"][1]["title"], "plan.txt");
    assert!(data.get("paths").is_none());
    assert!(data["question"].get("context").is_none());
    assert!(
        data["text"]
            .as_str()
            .expect("text")
            .starts_with("Where should")
    );
    assert!(!event["scope_key"].as_str().expect("scope").is_empty());
    let id = event["id"].as_str().expect("id");
    let pending = || f.ok("user_reply_requests", json!({"by":"user"}));
    assert_eq!(pending()["events"], json!([event]));
    assert_eq!(f.status(id)["user_request"]["question"], "valid");

    std::fs::remove_file(scope.join("图.png")).expect("remove");
    let retry = f.ok("send_files", request.clone());
    assert_eq!(retry["duplicate"], true);
    assert_eq!(&retry["event"], event);
    let mut changed = request.clone();
    changed["question"]["prompt"] = json!("Another question?");
    assert_eq!(f.fail("send_files", changed).code, "idempotency_conflict");
    let mut changed = request.clone();
    changed["text"] = json!("Another context");
    assert_eq!(f.fail("send_files", changed).code, "idempotency_conflict");
    let mut plain = request;
    plain.as_object_mut().expect("request").remove("paths");
    assert_eq!(f.fail("send", plain).code, "idempotency_conflict");
    f.answer(id, "answer", json!({"v":1, "option_id":"A"}));
    assert_eq!(pending()["total"], 0);
}

#[test]
fn file_questions_check_the_request_and_key_before_reading_or_storing_files() {
    let f = Fixture::new();
    f.add_actor("other");
    let scope = f._temp.path().join("scope");
    std::fs::create_dir_all(&scope).expect("scope");
    std::fs::write(scope.join("plan.txt"), b"plan").expect("file");
    f.ok("attach", json!({"path": scope, "by": "user"}));
    f.ok(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "send", "text": "status", "client_id": "k"}),
    );
    let request = json!({
        "by":"lead", "to":["user"], "message_mode":"request_reply",
        "question":choice(), "client_id":"k", "paths":["missing.txt"]
    });
    let before = std::fs::read(f.ledger_path()).expect("ledger");
    assert_eq!(
        f.fail("send_files", request.clone()).code,
        "idempotency_conflict"
    );
    for (key, value) in [
        ("to", json!(["other"])),
        ("to", json!(["user", 42])),
        ("by", json!("user")),
        ("by", json!("system")),
        ("dst_group_id", json!("elsewhere")),
        ("message_mode", json!("send")),
        ("question", json!({"v":1,"prompt":""})),
        ("answer", json!({"v":1,"text":"yes"})),
    ] {
        let mut bad = request.clone();
        bad[key] = value;
        let error = f.fail("send_files", bad);
        assert!(
            matches!(error.code.as_str(), "invalid_question" | "invalid_args"),
            "{key}: {error:?}"
        );
    }
    let mut mixed = request;
    mixed["client_id"] = json!("fresh");
    mixed["paths"] = json!(["plan.txt", "missing.txt"]);
    assert_eq!(f.fail("send_files", mixed.clone()).code, "not_found");
    assert_eq!(std::fs::read(f.ledger_path()).expect("ledger"), before);
    let blobs = GroupStore::new(f.home.clone())
        .expect("store")
        .state_dir(&f.group_id)
        .expect("state")
        .join("blobs");
    assert_eq!(std::fs::read_dir(&blobs).map_or(0, Iterator::count), 0);

    // A previously occupied blob name does not guarantee a readable file.
    let (digest, _) = cccc_core::blobs::digest_file(&scope.join("plan.txt")).expect("digest");
    std::fs::create_dir_all(blobs.join(digest)).expect("unusable blob");
    mixed["paths"] = json!(["plan.txt"]);
    assert_eq!(f.fail("send_files", mixed).code, "invalid_attachments");
    assert_eq!(std::fs::read(f.ledger_path()).expect("ledger"), before);
}

#[test]
fn a_null_question_or_answer_counts_as_absent() {
    let f = Fixture::new();
    let sent = f.ok(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "send", "text": "status",
               "question": null, "answer": null}),
    );
    assert!(sent["event"]["data"].get("answer").is_none());
    let id = sent["event"]["id"].as_str().expect("id");
    let replied = f.ok(
        "reply",
        json!({"by": "user", "reply_to": id, "text": "ok", "question": null, "answer": null}),
    );
    assert!(replied["event"]["data"].get("answer").is_none());
    let error = f.fail(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "send", "text": "status",
               "answer": {"v": 1, "text": "x"}}),
    );
    assert_eq!(error.code, "invalid_args");
}

#[test]
fn removing_an_actor_closes_its_open_local_requests() {
    let f = Fixture::new();
    f.add_actor("peer");
    f.add_actor("reviewer");
    let groups = GroupStore::new(f.home.clone()).expect("store");
    groups
        .mutate(&f.group_id, |group| {
            // Prevent the dispatcher from writing delivery facts over the fixture receipts.
            group.state = cccc_contracts::GroupState::Paused;
            Ok(())
        })
        .expect("pause fixture delivery");
    let previous = f.ask_plain("Question from the earlier registration");
    f.legacy_remove_actor("lead");
    f.add_actor("lead");

    let question = f.ask(choice());
    let answered = f.ask(choice());
    f.answer(
        &answered,
        "answer-before-removal",
        json!({"v": 1, "option_id": "A"}),
    );
    let withdrawn = f.ask_plain("Already withdrawn");
    f.ok(
        "reply_request_cancel",
        json!({"source_event_id": withdrawn, "by": "user"}),
    );

    let partial = f.ok(
        "send",
        json!({"by":"lead","to":["peer","reviewer"],"message_mode":"request_reply","text":"Please review"}),
    );
    let partial_id = partial["event"]["id"].as_str().expect("partial request");
    f.ok(
        "reply",
        json!({"by":"peer","reply_to":partial_id,"text":"Reviewed"}),
    );
    let addressed_to_leaving = f.ok(
        "send",
        json!({"by":"peer","to":["lead"],"message_mode":"request_reply","text":"Please check too"}),
    );
    let addressed_id = addressed_to_leaving["event"]["id"]
        .as_str()
        .expect("request to leaving member");
    let unaffected = f.ok(
        "send",
        json!({"by":"peer","to":["reviewer"],"message_mode":"request_reply","text":"An independent review"}),
    );
    let unaffected_id = unaffected["event"]["id"]
        .as_str()
        .expect("unaffected request");

    // Both requests to reviewer would be due for the usual reply notice.
    let ledger_path = f.ledger_path();
    for source_event_id in [partial_id, unaffected_id] {
        let mut receipt = Event::new("runtime.delivery", &f.group_id);
        receipt.by = "system".into();
        receipt.ts = (chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
        receipt.data =
            json!({"source_event_id":source_event_id,"actor_id":"reviewer","state":"accepted"})
                .as_object()
                .expect("receipt data")
                .clone();
        ledger::append(&ledger_path, &receipt).expect("delivery receipt");
    }

    let removed = f.ok("actor_remove", json!({"actor_id": "lead", "by":"user"}));
    assert_eq!(removed["reply_cleanup"], json!({"closed": 3, "failed": 0}));
    assert_eq!(
        f.ok("user_reply_requests", json!({"by":"user"}))["total"],
        0
    );
    for source_event_id in [&previous, &question] {
        let status = f.status(source_event_id);
        assert_eq!(status["obligation_status"]["user"]["cancelled"], true);
        assert_eq!(status["user_request"]["cancel_reason"], "requester_removed");
    }
    assert_eq!(
        f.status(&answered)["obligation_status"]["user"]["replied"],
        true
    );
    assert!(
        f.status(&answered)["user_request"]
            .get("cancel_reason")
            .is_none()
    );
    assert!(
        f.status(&withdrawn)["user_request"]
            .get("cancel_reason")
            .is_none()
    );
    assert_eq!(
        f.status(partial_id)["obligation_status"]["peer"]["replied"],
        true
    );
    assert_eq!(
        f.status(partial_id)["obligation_status"]["peer"]["cancelled"],
        false
    );
    assert_eq!(
        f.status(partial_id)["obligation_status"]["reviewer"]["cancelled"],
        true
    );
    assert_eq!(f.status(addressed_id)["obligation_status"], json!({}));

    let events = ledger::read_all(&ledger_path).expect("ledger");
    let removed_id = removed["event"]["id"].as_str().expect("removal event");
    let retirement_cancels = events
        .iter()
        .skip_while(|event| event.id != removed_id)
        .filter(|event| event.kind == "chat.reply_request.cancelled")
        .map(|event| {
            assert_eq!(event.by, "system");
            assert_eq!(event.data["reason"], "requester_removed");
            assert_eq!(event.data["actor_id"], "lead");
            event.data["source_event_id"]
                .as_str()
                .expect("source event")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        retirement_cancels,
        [previous.as_str(), question.as_str(), partial_id]
    );

    assert_eq!(
        f.status(unaffected_id)["obligation_status"]["reviewer"]["delivery_state"],
        "accepted"
    );
    groups
        .mutate(&f.group_id, |group| {
            // Inspect the due notices without starting a runtime or resetting receipt ages.
            group.state = cccc_contracts::GroupState::Idle;
            Ok(())
        })
        .expect("allow fixture notices");
    let tick = cccc_core::automation::tick_group(&f.home, &f.group_id, true).expect("notices");
    assert!(tick.unread_failure.is_none(), "{:?}", tick.unread_failure);
    let notices = tick
        .notifications
        .iter()
        .filter(|event| event.data["kind"] == "reply_notice")
        .collect::<Vec<_>>();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].data["context"]["source_event_ids"],
        json!([unaffected_id])
    );
}

#[test]
fn removing_an_actor_leaves_cross_group_requests_alone() {
    let f = Fixture::new();
    f.add_actor("peer");
    let path = f.ledger_path();
    for metadata in [
        json!({"src_group_id":"g_elsewhere"}),
        json!({"src_instance_id":"elsewhere"}),
        json!({"dst_group_id":"g_elsewhere","dst_message_mode":"request_reply"}),
        json!({"connect_message":{}}),
    ] {
        // Same author ID and request fields as a local message, with relay provenance.
        let mut event = Event::new("chat.message", &f.group_id);
        event.by = "lead".into();
        event.data = metadata.as_object().expect("relay metadata").clone();
        event
            .data
            .insert("message_mode".into(), json!("request_reply"));
        event.data.insert("to".into(), json!(["peer"]));
        event.data.insert("text".into(), json!("Relayed request"));
        ledger::append(&path, &event).expect("relay record");
    }
    let removed = f.ok("actor_remove", json!({"actor_id": "lead", "by": "user"}));
    assert_eq!(removed["reply_cleanup"], json!({"closed": 0, "failed": 0}));
    assert!(
        ledger::read_all(&path)
            .expect("ledger")
            .iter()
            .all(|event| { event.kind != "chat.reply_request.cancelled" })
    );
}

#[test]
fn an_answer_never_reaches_a_different_registration_of_the_requester() {
    let f = Fixture::new();
    let id = f.ask(choice());
    f.legacy_remove_actor("lead");
    assert_eq!(f.status(&id)["user_request"]["requester"], "unavailable");
    f.add_actor("lead");
    assert_eq!(f.status(&id)["user_request"]["requester"], "unavailable");
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": id, "client_id": "a", "answer": {"v": 1, "option_id": "A"}})
        )
        .code,
        "requester_unavailable"
    );

    // An add that stopped after saving the Group but before its event leaves
    // the ledger's latest registration older than the Group's Actor.
    let second = f.ask(choice());
    let store = GroupStore::new(f.home.clone()).expect("store");
    store
        .mutate(&f.group_id, |group| {
            let actor = group
                .actors
                .iter_mut()
                .find(|actor| actor.id == "lead")
                .expect("lead");
            actor.generation = "unrecorded".into();
            Ok(())
        })
        .expect("replace generation");
    assert_eq!(f.status(&second)["user_request"]["requester"], "unknown");
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": second, "client_id": "b", "answer": {"v": 1, "option_id": "A"}})
        )
        .code,
        "requester_unknown"
    );

    // A sender the ledger never registered is unproven, not relayed: only a
    // relay field sends the user to an ordinary reply.
    let ghost = f.ok(
        "send",
        json!({"by": "ghost", "to": ["user"], "message_mode": "request_reply", "text": "Which port?"}),
    );
    let ghost = ghost["event"]["id"].as_str().expect("id");
    let status = f.status(ghost);
    assert_eq!(status["user_request"]["requester"], "unknown");
    assert!(status["user_request"].get("reply_route").is_none());
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": ghost, "client_id": "c", "answer": {"v": 1, "text": "8080"}})
        )
        .code,
        "requester_unknown"
    );
}

#[test]
fn an_answer_leaves_a_paused_or_stopped_group_and_a_disabled_requester_as_they_are() {
    fn lead_enabled(group: &Map<String, Value>) -> Value {
        group["group"]["actors"]
            .as_array()
            .and_then(|actors| actors.iter().find(|actor| actor["id"] == "lead"))
            .map(|actor| actor["enabled"].clone())
            .expect("lead")
    }
    for case in ["paused", "stopped", "disabled"] {
        let f = Fixture::new();
        let question = f.ask(choice());
        let plain = f.ask_plain("Which port?");
        match case {
            "paused" => f.ok("group_set_state", json!({"by": "user", "state": "paused"})),
            "stopped" => f.ok("group_stop", json!({"by": "user"})),
            _ => f.ok(
                "actor_update",
                json!({"actor_id": "lead", "by": "user", "patch": {"enabled": false}}),
            ),
        };
        let before = f.ok("group_show", json!({}));
        f.answer(&question, "choice", json!({"v": 1, "option_id": "A"}));
        f.answer(&plain, "words", json!({"v": 1, "text": "8080"}));
        let after = f.ok("group_show", json!({}));
        assert_eq!(after["group"]["state"], before["group"]["state"], "{case}");
        assert_eq!(
            after["group"]["running"], before["group"]["running"],
            "{case}"
        );
        assert_eq!(lead_enabled(&after), lead_enabled(&before), "{case}");
        // Both are recorded and closed; delivery waits until the user resumes.
        for id in [&question, &plain] {
            assert_eq!(
                f.status(id)["obligation_status"]["user"]["replied"],
                true,
                "{case}"
            );
        }
    }
}

#[test]
fn a_request_relayed_from_another_group_is_answered_with_an_ordinary_reply() {
    let f = Fixture::new();
    let created = call(&f.home, "group_create", json!({"title": "elsewhere"}));
    let elsewhere = created.result["group"]["group_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    let sent = f.ok(
        "send_cross_group",
        json!({"by": "lead", "dst_group_id": elsewhere, "to": ["user"],
               "message_mode": "request_reply", "text": "Which port?"}),
    );
    let relayed = sent["dst_event"]["id"].as_str().expect("relayed id");
    let statuses = call(
        &f.home,
        "ledger_statuses",
        json!({"group_id": elsewhere, "event_ids": [relayed]}),
    );
    let request = &statuses.result["statuses"][relayed]["user_request"];
    assert_eq!(request["requester"], "unsupported");
    assert_eq!(request["reply_route"], "composer");
    let refused = handle(
        &f.home,
        "reply_request_answer",
        json!({"group_id": elsewhere, "source_event_id": relayed, "by": "user",
               "client_id": "r", "answer": {"v": 1, "text": "8080"}}),
    );
    let error = refused.error.expect("refused");
    assert_eq!(error.code, "unsupported_request_source");
    assert_eq!(error.details["reply_route"], "composer");
}

#[test]
fn a_question_that_no_longer_matches_its_text_is_answered_only_in_words() {
    let f = Fixture::new();
    let id = f.ask(choice());
    let event = f.ok("ledger_tail", json!({"kind": "chat", "limit": 1}))["events"][0].clone();
    let mut copy: Event = serde_json::from_value(event).expect("original question event");
    copy.id = "imported-request".into();
    copy.data.insert(
        "text".into(),
        json!("An edited text that offers different choices"),
    );
    ledger::append(&f.ledger_path(), &copy).expect("append imported question");
    assert_eq!(f.status(&id)["user_request"]["question"], "valid");
    assert_eq!(
        f.status("imported-request")["user_request"]["question"],
        "unavailable"
    );
    assert_eq!(
        f.fail(
            "reply_request_answer",
            json!({"source_event_id": "imported-request", "client_id": "c", "answer": {"v": 1, "option_id": "A"}})
        )
        .code,
        "question_unavailable"
    );
    let replied = f.answer(
        "imported-request",
        "d",
        json!({"v": 1, "text": "Neither; ask again"}),
    );
    assert_eq!(replied["event"]["data"]["text"], "Neither; ask again");
    assert!(replied["event"]["data"].get("answer").is_none());
}

#[test]
fn only_the_user_reads_and_pages_open_requests() {
    let f = Fixture::new();
    // Only a missing `by` means the user; a wrong type never defaults to it.
    for by in [
        json!("lead"),
        json!(null),
        json!(""),
        json!(1),
        json!(["user"]),
    ] {
        for (op, args) in [
            ("user_reply_requests", json!({"by": by})),
            ("user_reply_requests_summary", json!({"by": by})),
            (
                "user_message_seen",
                json!({"by": by, "web_reader":"admin", "event_id":"x"}),
            ),
            (
                "reply_request_answer",
                json!({"by": by, "source_event_id": "x", "client_id": "x", "answer": {"v": 1, "text": "x"}}),
            ),
        ] {
            assert_eq!(f.fail(op, args).code, "permission_denied", "{op} {by}");
        }
    }
    for op in ["user_reply_requests_summary", "user_message_seen"] {
        let args =
            json!({"web_reader":"admin","event_id":"x","_cccc_web_binding":{"actor_id":"lead"}});
        assert_eq!(f.fail(op, args).code, "permission_denied");
    }
    let ids = (0..3)
        .map(|index| f.ask_plain(&format!("request {index}")))
        .collect::<Vec<_>>();
    let first = f.ok("user_reply_requests", json!({"by": "user", "limit": 2}));
    assert_eq!(first["total"], 3);
    assert_eq!(first["has_more"], true);
    assert_eq!(
        first["events"]
            .as_array()
            .expect("events")
            .iter()
            .map(|event| event["id"].clone())
            .collect::<Vec<_>>(),
        [json!(ids[1]), json!(ids[2])]
    );
    assert_eq!(
        first["statuses"][&ids[2]]["user_request"]["requester"],
        "available"
    );
    f.answer(&ids[1], "close-cursor", json!({"v": 1, "text": "done"}));
    let second = f.ok(
        "user_reply_requests",
        json!({"before": first["before"], "limit": 2}),
    );
    assert_eq!(second["events"][0]["id"], json!(ids[0]));
    assert_eq!(second["has_more"], false);
    assert_eq!(
        f.fail("user_reply_requests", json!({"before": "v1.bad"}))
            .code,
        "invalid_cursor"
    );

    let summary = f.ok(
        "user_reply_requests_summary",
        json!({"group_ids": [f.group_id, "g_missing"]}),
    );
    assert_eq!(summary["groups"][0]["state"], "fresh");
    assert_eq!(summary["groups"][0]["pending"], 2);
    assert_eq!(summary["groups"][1]["state"], "unknown");
    assert!(summary["groups"][1]["pending"].is_null());

    let tail = f.ok(
        "ledger_tail",
        json!({"kind": "chat", "limit": 1, "with_obligation_status": true}),
    );
    // The latest chat event is the user's reply; the request before it carries
    // the user's side of its obligation.
    let window = f.ok(
        "ledger_tail",
        json!({"kind": "chat", "limit": 5, "with_obligation_status": true}),
    );
    assert!(tail["events"][0].get("_user_request").is_none());
    assert!(
        window["events"]
            .as_array()
            .expect("events")
            .iter()
            .any(|event| event["id"] == json!(ids[2])
                && event["_user_request"]["question"] == "none")
    );
}

fn handle(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    cccc_daemon::handle_request(
        home,
        &DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().unwrap_or_else(Map::new),
        },
    )
}

fn call(home: &HomeLayout, op: &str, args: Value) -> DaemonResponse {
    let response = handle(home, op, args);
    assert!(response.ok, "{op}: {:?}", response.error);
    response
}

#[test]
fn a_damaged_line_makes_the_users_requests_unknown_instead_of_open() {
    let damaged: [&[u8]; 3] = [
        b"{\"kind\": \"chat.reply_request.cancelled\", broken\n",
        b"{\"not\": \"an event\"}\n",
        b"{\"kind\": \"chat.reply_request.cancelled\", \"data\": {}}\n",
    ];
    for line in damaged {
        let f = Fixture::new();
        let id = f.ask(choice());
        let ledger = GroupStore::new(f.home.clone())
            .expect("store")
            .ledger_path(&f.group_id)
            .expect("ledger");
        {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&ledger)
                .expect("ledger");
            file.write_all(line).expect("damaged line");
        }
        let summary = f.ok(
            "user_reply_requests_summary",
            json!({"group_ids": [f.group_id]}),
        );
        assert_eq!(
            summary["groups"][0]["state"],
            "unknown",
            "{}",
            String::from_utf8_lossy(line)
        );
        assert_eq!(
            f.fail("user_reply_requests", json!({})).code,
            "ledger_unreadable"
        );
        assert_eq!(
            f.fail(
                "reply_request_answer",
                json!({"source_event_id": id, "client_id": "after-damage", "answer": {"v": 1, "option_id": "A"}})
            )
            .code,
            "ledger_unreadable"
        );
        // The damaged record could be the first send of a retried question.
        assert_eq!(
            f.fail(
                "send",
                json!({"by": "lead", "to": ["user"], "message_mode": "request_reply", "text": "",
                       "client_id": "after-damage", "question": {"v": 1, "prompt": "Which port?"}})
            )
            .code,
            "idempotency_unavailable"
        );
    }
}

#[test]
fn a_question_reuses_its_client_id_only_for_the_same_question() {
    let f = Fixture::new();
    let plain = f.ok(
        "send",
        json!({"by": "lead", "to": ["user"], "message_mode": "send", "text": "status", "client_id": "k1"}),
    );
    let question = |client_id: &str, prompt: &str| {
        json!({
            "by": "lead", "to": ["user"], "message_mode": "request_reply", "text": "",
            "client_id": client_id,
            "question": {"v": 1, "prompt": prompt},
        })
    };
    // An earlier, different message under the same client_id is a conflict,
    // not a question that was already created.
    assert_eq!(
        f.fail("send", question("k1", "Which directory?")).code,
        "idempotency_conflict"
    );
    let first = f.ok("send", question("k2", "Which directory?"));
    let retry = f.ok("send", question("k2", "Which directory?"));
    assert_eq!(retry["duplicate"], true);
    assert_eq!(retry["event"]["id"], first["event"]["id"]);
    assert_eq!(
        f.fail("send", question("k2", "Which port?")).code,
        "idempotency_conflict"
    );
    // A retry repeats the whole request, not only its question: a mode or
    // audience a question cannot have is refused as such, and any other
    // change to what was sent conflicts.
    f.add_actor("peer");
    for (field, value, code) in [
        ("message_mode", json!("send"), "invalid_question"),
        ("to", json!(["peer"]), "invalid_question"),
        (
            "insight",
            json!("The port is taken."),
            "idempotency_conflict",
        ),
    ] {
        let mut changed = question("k2", "Which directory?");
        changed[field] = value;
        assert_eq!(f.fail("send", changed).code, code, "{field}");
    }
    assert_ne!(first["event"]["id"], plain["event"]["id"]);
    // The key is looked up and stored as the same trimmed value, and a key
    // given explicitly must be one.
    let padded = f.ok("send", question(" k3 ", "Which branch?"));
    for client_id in [" k3 ", "k3"] {
        let retry = f.ok("send", question(client_id, "Which branch?"));
        assert_eq!(retry["duplicate"], true, "{client_id:?}");
        assert_eq!(retry["event"]["id"], padded["event"]["id"]);
    }
    for client_id in [json!(""), json!("  "), json!(7)] {
        let mut invalid = question("unused", "Which tag?");
        invalid["client_id"] = client_id.clone();
        assert_eq!(f.fail("send", invalid).code, "invalid_args", "{client_id}");
    }
    let open = f.ok("user_reply_requests", json!({}));
    assert_eq!(open["total"], 2);
}

#[test]
fn summary_unattended_breakdown_classifies_waiting_handed_back_rebuilt_and_corrupt() {
    let f = Fixture::new();
    f.add_actor("peer");
    f.add_actor("rebuilt");

    // 1. Legacy request created BEFORE unattended mode was turned on -> needs_user.
    let before = f.ok(
        "send",
        json!({
            "by": "peer",
            "to": ["user"],
            "text": "Before unattended",
            "message_mode": "request_reply",
        }),
    );
    let before_id = before["event"]["id"].as_str().expect("before id");

    // While unattended mode is OFF, include_chet_breakdown=true omits chet_breakdown.
    let off_summary = f.ok(
        "user_reply_requests_summary",
        json!({"include_chet_breakdown": true}),
    );
    assert!(
        off_summary["groups"][0].get("chet_breakdown").is_none(),
        "off mode should omit chet_breakdown: {off_summary:?}"
    );

    // Invalid arg type (including null) and bound caller authorization checks.
    for invalid_value in [json!("yes"), json!(null), json!(1)] {
        assert_eq!(
            f.fail(
                "user_reply_requests_summary",
                json!({"include_chet_breakdown": invalid_value}),
            )
            .code,
            "invalid_args"
        );
    }
    assert_eq!(
        f.fail(
            "user_reply_requests_summary",
            json!({
                "include_chet_breakdown": true,
                "_cccc_web_binding": {"actor_id": "peer"},
            }),
        )
        .code,
        "permission_denied"
    );

    // Turn unattended mode ON.
    let _ = f.ok("unattended_update", json!({"by": "user", "enabled": true}));
    std::thread::sleep(std::time::Duration::from_millis(5));

    // 2. Waiting unregistered request -> waiting_unregistered.
    let _unreg = f.ok(
        "send",
        json!({
            "by": "peer",
            "to": ["user"],
            "text": "Fresh request waiting registration",
            "message_mode": "request_reply",
        }),
    );

    // 3. Waiting registered GroupInput -> waiting.
    let reg_wait = f.ok(
        "send",
        json!({
            "by": "peer",
            "to": ["user"],
            "text": "Queued in chet history",
            "message_mode": "request_reply",
        }),
    );
    let reg_wait_id = reg_wait["event"]["id"]
        .as_str()
        .expect("wait id")
        .to_owned();

    // 4. Dispatched GroupInput without Result -> dispatched_input_ids.
    let disp = f.ok(
        "send",
        json!({
            "by": "peer",
            "to": ["user"],
            "text": "Dispatched to Chet",
            "message_mode": "request_reply",
        }),
    );
    let disp_id = disp["event"]["id"].as_str().expect("disp id").to_owned();

    // 5. Chet finished turn (Result) without answering -> needs_user.
    let finished = f.ok(
        "send",
        json!({
            "by": "peer",
            "to": ["user"],
            "text": "Chet finished without answering",
            "message_mode": "request_reply",
        }),
    );
    let finished_id = finished["event"]["id"]
        .as_str()
        .expect("finished id")
        .to_owned();

    // 6. Chet posted a normal Group reply in current generation -> needs_user (handed back).
    let handed = f.ok(
        "send",
        json!({
            "by": "peer",
            "to": ["user"],
            "text": "Chet replied in group handing back",
            "message_mode": "request_reply",
        }),
    );
    let handed_id = handed["event"]["id"]
        .as_str()
        .expect("handed id")
        .to_owned();

    // 7. Request sent by an actor that is later removed and recreated with the same ID -> needs_user.
    let from_old = f.ok(
        "send",
        json!({
            "by": "rebuilt",
            "to": ["user"],
            "text": "From old actor generation",
            "message_mode": "request_reply",
        }),
    );
    let _from_old_id = from_old["event"]["id"].as_str().expect("old actor id");
    f.legacy_remove_actor("rebuilt");
    f.add_actor("rebuilt");

    let group = cccc_core::GroupStore::new(f.home.clone())
        .expect("store")
        .load(&f.group_id)
        .expect("group");
    let group_gen = cccc_core::connect_groups::generation(&group);
    let peer = cccc_core::actors::find(&group, "peer").expect("peer");
    let peer_gen = cccc_core::actors::generation_identity(peer);
    let history = cccc_core::chet_history::Store::new(f.home.root());
    let mk_input = |event_id: String| cccc_contracts::chet::GroupInput {
        group_id: f.group_id.clone(),
        group_generation: group_gen.clone(),
        event_id,
        sender: cccc_contracts::chet::GroupInputSender::Actor {
            actor_id: "peer".into(),
            actor_generation: peer_gen.clone(),
        },
        reply_to: None,
    };
    let (_wait_uuid, _) = history
        .register_group_input(mk_input(reg_wait_id))
        .expect("register wait");
    let (disp_uuid, _) = history
        .register_group_input(mk_input(disp_id))
        .expect("register disp");
    history.claim_group_input(disp_uuid).expect("claim disp");
    let (fin_uuid, _) = history
        .register_group_input(mk_input(finished_id))
        .expect("register finished");
    history.claim_group_input(fin_uuid).expect("claim finished");
    history
        .record_result(
            uuid::Uuid::new_v4(),
            vec![fin_uuid],
            cccc_core::chet_history::Outcome {
                generation: "g".into(),
                turn_id: "t".into(),
                status: "completed".into(),
                text: "Wait for user".into(),
                error: String::new(),
            },
        )
        .expect("record result");

    // Append Chet's normal (non-answering) handback reply to the Group ledger.
    let mut chet_reply = cccc_contracts::Event::new("chat.message", &f.group_id);
    chet_reply.by = cccc_core::actors::CHET_SERVICE_PRINCIPAL.into();
    chet_reply.data.insert("to".into(), json!(["peer"]));
    chet_reply.data.insert("reply_to".into(), json!(handed_id));
    chet_reply
        .data
        .insert("text".into(), json!("Please wait for the user."));
    chet_reply.data.insert("message_mode".into(), json!("send"));
    chet_reply.data.insert(
        cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD.into(),
        json!(group_gen),
    );
    let ledger_path = cccc_core::GroupStore::new(f.home.clone())
        .expect("store")
        .ledger_path(&f.group_id)
        .expect("ledger");
    cccc_core::ledger::append(&ledger_path, &chet_reply).expect("append chet handback");

    let summary = f.ok(
        "user_reply_requests_summary",
        json!({"include_chet_breakdown": true}),
    );
    let row = &summary["groups"][0];
    assert_eq!(row["state"], "fresh");
    assert_eq!(row["pending"], 7);
    let bd = &row["chet_breakdown"];
    assert_eq!(bd["state"], "fresh", "{row}");
    // needs_user: before(1) + finished(1) + handed(1) + rebuilt-old-gen(1) = 4
    assert_eq!(bd["needs_user"], 4, "{row}");
    assert_eq!(bd["waiting"], 1, "{row}");
    assert_eq!(bd["waiting_unregistered"], 1, "{row}");
    assert_eq!(bd["dispatched_input_ids"], json!([disp_uuid.to_string()]));

    f.ok("user_snooze_set", snooze_request(before_id));
    f.ok(
        "user_snooze_set",
        snooze_request(disp["event"]["id"].as_str().expect("dispatched ID")),
    );
    let with_snoozes = f.ok(
        "user_reply_requests_summary",
        json!({"by":"user","web_reader":"admin",
        "include_chet_breakdown":true,"include_snoozes":true}),
    );
    let filtered = &with_snoozes["groups"][0];
    assert_eq!(filtered["chet_breakdown"], *bd);
    assert_eq!(filtered["snooze"]["pending"], 5);
    assert_eq!(
        filtered["snooze"]["chet_breakdown"],
        json!({"state":"fresh","needs_user":3,
        "waiting":1,"waiting_unregistered":1,"dispatched_input_ids":[]})
    );

    // Corrupting chet history degrades only chet_breakdown to unknown, never outer pending
    // and never blocks answering a request.
    std::fs::write(
        f.home.root().join("state/chet/history.jsonl"),
        b"not-json\n",
    )
    .expect("corrupt chet history");
    let corrupt_summary = f.ok(
        "user_reply_requests_summary",
        json!({"include_chet_breakdown": true}),
    );
    assert_eq!(corrupt_summary["groups"][0]["state"], "fresh");
    assert_eq!(corrupt_summary["groups"][0]["pending"], 7);
    assert_eq!(
        corrupt_summary["groups"][0]["chet_breakdown"]["state"],
        "unknown"
    );
    let answer = f.ok(
        "reply_request_answer",
        json!({
            "source_event_id": handed_id,
            "client_id": "user-answer-under-corrupt-chet-history",
            "answer": {"v": 1, "text": "Approved"},
        }),
    );
    assert!(answer["event"]["id"].is_string());
}

fn snooze_request(id: &str) -> Value {
    json!({"by":"user","web_reader":"admin","kind":"request","id":id,
           "duration_seconds":10800,"if_until":null})
}

fn snooze_summary(f: &Fixture) -> Value {
    f.ok(
        "user_reply_requests_summary",
        json!({"by":"user","web_reader":"admin",
        "group_ids":[f.group_id],"include_user_tasks":true,"include_snoozes":true}),
    )["groups"][0]
        .clone()
}

#[test]
fn snooze_filters_before_paging_and_does_not_answer_or_change_the_ledger() {
    let f = Fixture::new();
    let first = f.ask(choice());
    let other = f.ask_plain(&format!("\n {}\nsecret second line", "文".repeat(130)));
    let last = f.ask_plain("last");
    let before = std::fs::read(f.ledger_path()).expect("ledger before");
    let raw = f.ok("user_reply_requests_summary", json!({}))["groups"][0].clone();
    assert!(raw.get("snooze").is_none());
    assert_eq!(snooze_summary(&f)["snooze"]["pending"], 3);
    let page = || {
        f.ok(
            "user_reply_requests",
            json!({"view":"now","by":"user","web_reader":"admin","limit":1}),
        )
    };
    let set = f.ok("user_snooze_set", snooze_request(&last));
    assert_eq!(set["id"], last);
    assert!(set["until"].is_string());
    let next = page();
    assert_eq!(next["events"][0]["id"], other);
    assert_eq!(next["total"], 2);
    let previous = f.ok(
        "user_reply_requests",
        json!({"view":"now","by":"user","web_reader":"admin","limit":1,"before":next["before"]}),
    );
    assert_eq!(previous["events"][0]["id"], first);
    assert_eq!(previous["has_more"], false);
    f.ok("user_snooze_set", snooze_request(&other));
    assert_eq!(page()["events"][0]["id"], first);
    f.ok("user_snooze_set", snooze_request(&first));
    let row = snooze_summary(&f);
    assert_eq!(row["pending"], 3);
    assert_eq!(row["revision"], raw["revision"]);
    assert_eq!(row["snooze"]["pending"], 0);
    assert_eq!(row["snooze"]["task_count"], 0);
    let items = row["snooze"]["items"].as_array().expect("snoozed items");
    let item = |id: &str| items.iter().find(|i| i["id"] == id).expect("snoozed ID");
    assert_eq!(item(&first)["preview"], "Where should the task count go?");
    assert_eq!(
        item(&other)["preview"]
            .as_str()
            .expect("preview")
            .chars()
            .count(),
        120
    );
    assert_eq!(item(&other)["by"], "lead");
    assert_eq!(page()["total"], 0);
    assert_eq!(f.ok("user_reply_requests", json!({}))["total"], 3);
    assert_eq!(
        std::fs::read(f.ledger_path()).expect("ledger after"),
        before
    );
    f.answer(&last, "answer", json!({"v":1,"text":"done"}));
    assert_eq!(
        snooze_summary(&f)["snooze"]["items"]
            .as_array()
            .expect("remaining snoozes")
            .len(),
        2
    );
    assert_eq!(
        f.fail("user_snooze_set", snooze_request(&last)).code,
        "snooze_conflict"
    );
}

#[test]
fn snooze_rejects_untrusted_or_stale_writes_and_keeps_damage_visible() {
    let f = Fixture::new();
    let id = f.ask_plain("first line\nmore");
    let write = snooze_request(&id);
    let file = f.home.root().join("state/user_snoozes.json");
    for bad in [
        json!({"kind":"other"}),
        json!({"if_task_rev":1}),
        json!({"if_until":"yesterday"}),
        json!({"duration_seconds":null}),
        json!({"duration_seconds":0}),
        json!({"duration_seconds":3600}),
        json!({"unexpected":null}),
        json!({"by":"peer"}),
        json!({"_cccc_web_binding":{}}),
        json!({"web_reader":"missing"}),
        json!({"actor_id":"lead"}),
    ] {
        let mut args = write.clone();
        args.as_object_mut()
            .expect("args")
            .extend(bad.as_object().expect("bad fields").clone());
        f.fail("user_snooze_set", args);
    }
    for key in ["by", "if_until", "duration_seconds", "web_reader"] {
        let mut args = write.clone();
        args.as_object_mut().expect("args").remove(key);
        f.fail("user_snooze_set", args);
    }
    assert!(!file.exists());
    let page = json!({"view":"now","by":"user","web_reader":"admin"});
    for bad in [
        json!({"view":"now"}),
        json!({"by":"user","view":"later","web_reader":"admin"}),
        json!({"by":"user","view":"now","web_reader":"missing"}),
    ] {
        f.fail("user_reply_requests", bad);
    }
    f.fail(
        "user_reply_requests_summary",
        json!({"by":"user","include_snoozes":null}),
    );
    f.fail(
        "user_reply_requests_summary",
        json!({"include_snoozes":true,"web_reader":"admin"}),
    );
    let until = f.ok("user_snooze_set", write.clone())["until"].clone();
    assert_eq!(
        f.fail("user_snooze_set", write.clone()).code,
        "snooze_conflict"
    );
    let mut record: Value = cccc_core::fs::read_json(&file).expect("snoozes");
    assert!(!record.to_string().contains("first line"));
    assert_eq!(record["groups"][&f.group_id]["requests"][&id], until);
    record["groups"][&f.group_id]["requests"][&id] = json!("2000-01-01T00:00:00Z");
    cccc_core::fs::write_json(&file, &record).expect("expire");
    assert_eq!(snooze_summary(&f)["snooze"]["pending"], 1);
    assert_eq!(f.ok("user_reply_requests", page.clone())["total"], 1);
    assert_eq!(
        cccc_core::fs::read_json::<Value>(&file).expect("unchanged snoozes"),
        record
    );
    f.ok("user_snooze_set", write.clone());
    std::fs::write(&file, b"{").expect("damage");
    let row = snooze_summary(&f);
    assert_eq!(row["pending"], 1);
    assert_eq!(row["snooze"], json!({"state":"unknown"}));
    f.fail("user_reply_requests", page);
    assert_eq!(f.ok("user_reply_requests", json!({}))["total"], 1);
    f.fail("user_snooze_set", write);
    assert_eq!(std::fs::read(&file).expect("preserve damaged bytes"), b"{");
}
