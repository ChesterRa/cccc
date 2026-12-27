//! Scoped files sent through MCP, with the real daemon IPC.
use cccc_client::DaemonClient;
use cccc_contracts::{Actor, DaemonRequest};
use cccc_core::{GroupStore, HomeLayout, actors};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    client: DaemonClient,
    root: PathBuf,
    outside: PathBuf,
    group_id: String,
    destination_id: String,
    server: tokio::task::JoinHandle<()>,
}

impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let root = temp.path().join("project");
        std::fs::create_dir_all(root.join("shots")).expect("project");
        for name in ["desktop", "phone", "tablet"] {
            std::fs::write(root.join(format!("shots/{name}.png")), name).expect("file");
        }
        let outside = temp.path().join("outside.txt");
        std::fs::write(&outside, b"outside").expect("file");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("Files", "").expect("group");
        actors::add(&mut group, Actor::new("worker")).expect("worker");
        actors::add(&mut group, Actor::new("lead")).expect("lead");
        group.scopes.push(cccc_core::group::Scope {
            scope_key: "project".into(),
            url: root.to_string_lossy().into(),
            label: String::new(),
            git_remote: String::new(),
        });
        group.active_scope_key = "project".into();
        group.state = cccc_contracts::GroupState::Paused;
        store.save(&group).expect("group");
        let mut destination = store.create("Destination", "").expect("destination");
        actors::add(&mut destination, Actor::new("reviewer")).expect("reviewer");
        destination.state = cccc_contracts::GroupState::Paused;
        store.save(&destination).expect("destination");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("IPC listener");
        let paths = cccc_daemon::DaemonPaths::new(home.clone());
        cccc_core::fs::write_json(&paths.address,&json!({"v":1,"transport":"tcp","path":"","host":"127.0.0.1","port":listener.local_addr().expect("address").port(),"pid":std::process::id(),"version":env!("CARGO_PKG_VERSION"),"ts":chrono::Utc::now().to_rfc3339()})).expect("IPC address");
        let server_home = home.clone();
        let server = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.expect("accept");
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.expect("request");
                let request: DaemonRequest = serde_json::from_str(&line).expect("JSON request");
                let response = cccc_daemon::handle_request(&server_home, &request);
                let mut bytes = serde_json::to_vec(&response).expect("JSON response");
                bytes.push(b'\n');
                stream.get_mut().write_all(&bytes).await.expect("response");
            }
        });
        let client = DaemonClient::new(home.clone());
        Self {
            _temp: temp,
            home,
            client,
            root,
            outside,
            group_id: group.group_id,
            destination_id: destination.group_id,
            server,
        }
    }

    async fn send(&self, extra: Value) -> Result<Value, crate::ToolCallError> {
        let mut arguments = json!({
            "to":["lead"],"mode":"send","text":"Screens",
            "insight":"The same screen at each size."
        })
        .as_object()
        .expect("args")
        .clone();
        arguments.extend(extra.as_object().expect("extra").clone());
        self.call(Value::Object(arguments)).await
    }

    /// The tool called by `worker` with exactly these arguments.
    async fn call(&self, arguments: Value) -> Result<Value, crate::ToolCallError> {
        self.call_tool("cccc_file_send", arguments).await
    }

    async fn call_tool(&self, name: &str, arguments: Value) -> Result<Value, crate::ToolCallError> {
        crate::router::call_with_context(
            &self.home,
            &self.client,
            name,
            arguments.as_object().expect("args").clone(),
            Some(crate::RequestContext {
                native_binding: None,
                binding: None,
                group_id: &self.group_id,
                actor_id: "worker",
            }),
            false,
        )
        .await
    }

    fn blobs(&self, group_id: &str) -> usize {
        let state = GroupStore::new(self.home.clone())
            .expect("store")
            .state_dir(group_id)
            .expect("state");
        std::fs::read_dir(state.join("blobs")).map_or(0, Iterator::count)
    }

    fn messages(&self, group_id: &str) -> usize {
        let ledger = GroupStore::new(self.home.clone())
            .expect("store")
            .ledger_path(group_id)
            .expect("ledger");
        std::fs::read_to_string(ledger)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains("\"chat.message\""))
            .count()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn shot(root: &Path, name: &str) -> PathBuf {
    root.join(format!("shots/{name}.png"))
}

fn reviewed_body(path: &str, text: &str, key: &str) -> Value {
    json!({
        "to": "user", "mode": "send", "idempotency_key": key,
        "reviewed_body": {"path": path, "sha256": format!("{:x}", Sha256::digest(text.as_bytes()))},
    })
}

#[tokio::test]
async fn reviewed_text_requires_a_canonical_member_as_author() {
    let fixture = Fixture::new().await;
    let text = "Approved text";
    std::fs::write(fixture.root.join("approved.md"), text).expect("reviewed file");
    for by in [" worker ", "system", "user"] {
        let request = reviewed_body("approved.md", text, "author");
        let mut arguments = request.as_object().expect("arguments").clone();
        arguments.insert("group_id".into(), json!(fixture.group_id));
        arguments.insert("by".into(), json!(by));
        let refused = crate::reviewed_body::prepare(&fixture.home, &fixture.client, &mut arguments)
            .await
            .expect_err("a scoped file cannot be sent with this author");
        assert_eq!(refused.code, "invalid_args", "{by:?}");
        assert!(refused.message.contains("requires a local Group member"));
        assert!(!arguments.contains_key("text"));
    }
    assert_eq!(fixture.messages(&fixture.group_id), 0);
}

#[tokio::test]
async fn reviewed_text_with_refs_or_a_question_says_how_to_send_it() {
    let fixture = Fixture::new().await;
    // No file exists: a read before the shape check would fail with another error.
    for extra in [
        json!({"refs": [{"kind": "task_ref", "task_id": "T1"}]}),
        json!({"mode": "request_reply", "question": {"v": 1, "prompt": "Ship it?"}}),
    ] {
        let request = reviewed_body("missing.md", "Approved text", "extra");
        let mut arguments = request.as_object().expect("arguments").clone();
        arguments.insert("group_id".into(), json!(fixture.group_id));
        arguments.insert("by".into(), json!("worker"));
        arguments.extend(extra.as_object().expect("extra").clone());
        let refused = crate::reviewed_body::prepare(&fixture.home, &fixture.client, &mut arguments)
            .await
            .expect_err("reviewed text goes in a message of its own");
        assert_eq!(refused.code, "invalid_args", "{extra}");
        assert!(
            refused.message.ends_with(
                "Use to=user and mode=send; only insight and idempotency_key may accompany it, \
                 so send a question as a separate message."
            ),
            "{}",
            refused.message
        );
        assert!(!arguments.contains_key("text"));
    }
    assert_eq!(fixture.messages(&fixture.group_id), 0);
}

#[tokio::test]
async fn reviewed_text_is_recorded_unchanged_and_replays_only_the_same_send() {
    let fixture = Fixture::new().await;
    let text = "Approved 日本語\r\nKeep trailing space \n";
    let path = fixture.root.join("approved.md");
    std::fs::write(&path, text).expect("reviewed file");
    let request = reviewed_body("approved.md", text, " reviewed ");
    let sent = fixture
        .call_tool("cccc_message_send", request.clone())
        .await
        .expect("send reviewed text");
    let receipt = &sent["structuredContent"];
    let id = receipt["event"]["id"].as_str().expect("event id");
    assert_eq!(receipt["mcp_omitted_fields"]["event"], json!(["text"]));
    let ledger_path = GroupStore::new(fixture.home.clone())
        .expect("store")
        .ledger_path(&fixture.group_id)
        .expect("ledger path");
    let event = cccc_core::ledger::read_all(&ledger_path)
        .expect("ledger")
        .into_iter()
        .find(|event| event.id == id)
        .expect("sent event");
    assert_eq!(event.data["text"], text);
    assert!(receipt["continuation"].is_string());
    assert!(!event.data.contains_key("continuation"));
    assert!(!event.data.contains_key("reviewed_body"));
    assert!(!event.data.contains_key("path"));

    let replayed = fixture
        .call_tool("cccc_message_send", request.clone())
        .await
        .expect("replay verified message");
    assert_eq!(replayed["structuredContent"]["event"]["id"], id);
    assert_eq!(replayed["structuredContent"]["duplicate"], true);
    assert_eq!(
        replayed["structuredContent"]["continuation"],
        receipt["continuation"]
    );

    let missing = fixture
        .call_tool(
            "cccc_message_send",
            json!({"to":"user", "mode":"send", "idempotency_key":"reviewed"}),
        )
        .await
        .expect_err("a key alone cannot replay a message");
    assert_eq!(missing.code, "invalid_args");
    assert!(missing.message.contains("Supply text or reviewed_body"));

    let revised = text.trim_end_matches('\n');
    std::fs::write(&path, revised).expect("change the reviewed file");
    let mismatch = fixture
        .call_tool("cccc_message_send", request)
        .await
        .expect_err("the approved digest still includes the final newline");
    assert_eq!(mismatch.code, "reviewed_body_mismatch");
    let conflict = fixture
        .call_tool(
            "cccc_message_send",
            reviewed_body("approved.md", revised, "reviewed"),
        )
        .await
        .expect_err("a new digest cannot replay the old text");
    assert_eq!(conflict.code, "idempotency_conflict");
    assert_eq!(conflict.details["event_id"], id);
    assert_eq!(fixture.messages(&fixture.group_id), 1);
}

#[tokio::test]
async fn reviewed_text_checks_the_path_input_shape_and_actual_recipient() {
    let fixture = Fixture::new().await;
    let outside = reviewed_body("../outside.txt", "outside", "outside");
    assert!(
        fixture
            .call_tool("cccc_message_send", outside)
            .await
            .is_err()
    );
    let mut cross_group = reviewed_body("missing.md", "Reviewed text", "cross-group");
    cross_group["dst_group_id"] = json!(fixture.group_id);
    let refused = fixture
        .call_tool("cccc_message_send", cross_group)
        .await
        .expect_err("even the same group id selects the relay route");
    assert_eq!(refused.code, "invalid_args");
    assert!(refused.message.contains("new local Send"));

    let mut two_bodies = reviewed_body("missing.md", "Reviewed text", "two-bodies");
    two_bodies["text"] = json!("Inline text");
    let refused = fixture
        .call_tool("cccc_message_send", two_bodies)
        .await
        .expect_err("only one body, checked before the file is read");
    assert_eq!(refused.code, "invalid_args");
    assert!(refused.message.contains("takes the place of text"));
    assert_eq!(fixture.messages(&fixture.group_id), 0);

    let text = "Existing different audience";
    std::fs::write(fixture.root.join("approved.md"), text).expect("reviewed file");
    let prior = fixture
        .call_tool(
            "cccc_message_send",
            json!({"to":["lead"],"mode":"send","text":text,
                   "idempotency_key":"peer-first","insight":"Existing message for the peer."}),
        )
        .await
        .expect("ordinary message");
    let conflict = fixture
        .call_tool(
            "cccc_message_send",
            reviewed_body("approved.md", text, "peer-first"),
        )
        .await
        .expect_err("the same text to another person is a different message");
    assert_eq!(conflict.code, "idempotency_conflict");
    assert_eq!(
        conflict.details["event_id"],
        prior["structuredContent"]["event"]["id"]
    );
    assert_eq!(fixture.messages(&fixture.group_id), 1);
}

#[tokio::test]
async fn reviewed_text_replays_only_the_same_send_shape() {
    let fixture = Fixture::new().await;
    // The same key, words and recipient on an ordinary Send that also carried
    // references is another message: its replay must not confirm the file,
    // also when a reference looks like the one the daemon derives.
    let install = "/install owner/repo";
    let look_alike = json!({"kind":"text","title":"slash_command","command":"/install"});
    for (key, text, reference) in [
        (
            "with-refs",
            "Approved with the same words",
            json!({"kind":"text","title":"note","text":"An extra reference"}),
        ),
        (
            "look-alike",
            "Approved with the same words",
            look_alike.clone(),
        ),
        ("install-extra", install, look_alike),
    ] {
        let file = format!("{key}.md");
        std::fs::write(fixture.root.join(&file), text).expect("reviewed file");
        let prior = fixture
            .call_tool(
                "cccc_message_send",
                json!({"to":"user","mode":"send","text":text,"idempotency_key":key,
                       "refs":[reference]}),
            )
            .await
            .expect("ordinary message with a reference");
        let conflict = fixture
            .call_tool("cccc_message_send", reviewed_body(&file, text, key))
            .await
            .expect_err(key);
        assert_eq!(conflict.code, "idempotency_conflict", "{key}");
        assert_eq!(
            conflict.details["event_id"], prior["structuredContent"]["event"]["id"],
            "{key}"
        );
    }

    // The reference the daemon derives from the text itself is the same shape,
    // on the first write and on its replay.
    std::fs::write(fixture.root.join("install.md"), install).expect("reviewed file");
    let request = reviewed_body("install.md", install, "install");
    let sent = fixture
        .call_tool("cccc_message_send", request.clone())
        .await
        .expect("send with the derived reference");
    let replayed = fixture
        .call_tool("cccc_message_send", request)
        .await
        .expect("replay with the derived reference");
    assert_eq!(
        replayed["structuredContent"]["event"]["id"],
        sent["structuredContent"]["event"]["id"]
    );
    assert_eq!(fixture.messages(&fixture.group_id), 4);
}

#[tokio::test]
async fn reviewed_text_refuses_a_file_it_cannot_send_whole() {
    let fixture = Fixture::new().await;
    let whole = "complete non-empty UTF-8 text file";
    for (name, bytes, expected) in [
        ("large.md", vec![b'a'; 200_001], whole),
        ("blank.md", b" \n\t".to_vec(), whole),
        (
            "image.png",
            b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec(),
            whole,
        ),
        ("latin1.md", b"caf\xe9".to_vec(), "UTF-8 text"),
    ] {
        std::fs::write(fixture.root.join(name), &bytes).expect("file");
        let request = json!({
            "to": "user", "mode": "send", "idempotency_key": name,
            "reviewed_body": {"path": name, "sha256": format!("{:x}", Sha256::digest(&bytes))},
        });
        let refused = fixture
            .call_tool("cccc_message_send", request)
            .await
            .expect_err(name);
        assert!(
            refused.message.contains(expected),
            "{name}: {}",
            refused.message
        );
    }
    assert_eq!(fixture.messages(&fixture.group_id), 0);
}

#[test]
fn reviewed_receipt_names_an_unconfirmed_write_and_ignores_daemon_fields() {
    let arguments = json!({"group_id":"g_files","by":"worker","to":"user","mode":"send",
                           "text":"Approved","insight":" Checked "});
    let arguments = arguments.as_object().expect("arguments");
    let receipt = |data: Value, duplicate: bool| {
        json!({"event":{"id":"evt_1","kind":"chat.message","group_id":"g_files","by":"worker",
                        "data":data},"duplicate":duplicate})
        .as_object()
        .expect("receipt")
        .clone()
    };
    let base = json!({"text":"Approved","message_mode":"send","to":["user"],"format":"plain",
                      "insight":"Checked","sender_title":"Worker","im_visibility":"internal"});
    assert!(crate::reviewed_body::verify_receipt(arguments, &receipt(base.clone(), false)).is_ok());

    for (field, value) in [
        ("text", json!("Changed")),
        ("format", json!("markdown")),
        ("suggested_user_message", json!("Continue")),
        (
            "refs",
            json!([{"kind":"text","title":"note","text":"extra"}]),
        ),
        (
            "refs",
            json!([{"kind":"text","title":"slash_command","command":"/install"}]),
        ),
        ("path", json!("docs")),
    ] {
        let mut data = base.clone();
        data[field] = value;
        let unconfirmed =
            crate::reviewed_body::verify_receipt(arguments, &receipt(data.clone(), false))
                .expect_err(field);
        assert_eq!(unconfirmed.code, "reviewed_body_unconfirmed", "{field}");
        assert_eq!(unconfirmed.details["event_id"], "evt_1", "{field}");
        let conflict =
            crate::reviewed_body::verify_receipt(arguments, &receipt(data, true)).expect_err(field);
        assert_eq!(conflict.code, "idempotency_conflict", "{field}");
    }
}

#[test]
fn reviewed_receipt_keeps_the_first_insight_and_only_the_derived_reference() {
    let receipt = |data: Value, duplicate: bool| {
        json!({"event":{"id":"evt_1","kind":"chat.message","group_id":"g_files","by":"worker",
                        "data":data},"duplicate":duplicate})
        .as_object()
        .expect("receipt")
        .clone()
    };
    // Only the body is reviewed: a replay keeps the first event's insight,
    // whether this request changes or omits it.
    let arguments = json!({"group_id":"g_files","by":"worker","to":"user","mode":"send",
                           "text":"Approved","insight":"Checked"});
    let arguments = arguments.as_object().expect("arguments");
    for insight in [json!("Another judgment"), Value::Null] {
        let mut data =
            json!({"text":"Approved","message_mode":"send","to":["user"],"format":"plain"});
        if !insight.is_null() {
            data["insight"] = insight;
        }
        for duplicate in [false, true] {
            assert!(
                crate::reviewed_body::verify_receipt(arguments, &receipt(data.clone(), duplicate))
                    .is_ok()
            );
        }
    }

    // The reference the text itself derives matches only exactly, and alone.
    let text = "/install owner/repo";
    let arguments =
        json!({"group_id":"g_files","by":"worker","to":"user","mode":"send","text":text});
    let arguments = arguments.as_object().expect("arguments");
    let derived = cccc_core::install_command::derived_ref(text).expect("derived reference");
    let data = |refs: Option<Value>| {
        let mut data = json!({"text":text,"message_mode":"send","to":["user"],"format":"plain"});
        if let Some(refs) = refs {
            data["refs"] = refs;
        }
        data
    };
    assert!(
        crate::reviewed_body::verify_receipt(
            arguments,
            &receipt(data(Some(json!([derived.clone()]))), true)
        )
        .is_ok()
    );
    let mut other_target = derived.clone();
    other_target["target"] = json!("other/repo");
    for refs in [
        None,
        Some(json!([])),
        Some(json!([derived.clone(), derived.clone()])),
        Some(json!([other_target])),
        Some(json!([{"kind":"text","title":"slash_command","command":"/install"}])),
    ] {
        let conflict =
            crate::reviewed_body::verify_receipt(arguments, &receipt(data(refs.clone()), true))
                .expect_err("another reference set");
        assert_eq!(conflict.code, "idempotency_conflict", "{refs:?}");
    }
}

fn file_question() -> Value {
    json!({
        "to":"user", "mode":"request_reply", "text":"Compare the two layouts.",
        "question":{"v":1,"prompt":"Which layout should we use?"},
        "question_files":["shots/desktop.png","shots/phone.png"],
        "idempotency_key":"layout"
    })
}

#[tokio::test]
async fn file_send_directs_questions_to_message_send_before_uploading() {
    let f = Fixture::new().await;
    let error = f
        .call(json!({
            "to": ["user"], "path": "shots/desktop.png",
            "question": {"v": 1, "prompt": "Which layout should we use?"}
        }))
        .await
        .expect_err("a question with a file belongs in a new message");
    assert_eq!(error.code, "invalid_question");
    assert_eq!(
        error.to_string(),
        r#"invalid_question: send_files cannot carry a question. Use cccc_message_send with to=["user"], mode="request_reply", question and question_files."#
    );
    assert_eq!(f.blobs(&f.group_id), 0);
    assert_eq!(f.messages(&f.group_id), 0);
}

#[tokio::test]
async fn a_question_with_files_keeps_the_message_receipt_and_replays_the_original_files() {
    let f = Fixture::new().await;
    let mut args = file_question();
    args["question_files"][0] = json!(shot(&f.root, "desktop"));
    let sent = f
        .call_tool("cccc_message_send", args.clone())
        .await
        .expect("ask");
    let receipt = &sent["structuredContent"];
    let event = &receipt["event"];
    assert!(receipt.get("continuation").is_none());
    assert_eq!(event["scope_key"], "project");
    assert_eq!(event["by"], "worker");
    let data = &event["data"];
    assert_eq!(data["question"]["context"], "Compare the two layouts.");
    assert_eq!(data["attachments"][0]["title"], "desktop.png");
    assert_eq!(data["attachments"][1]["title"], "phone.png");
    assert!(data.get("question_files").is_none());
    assert!(data.get("paths").is_none());
    std::fs::remove_file(shot(&f.root, "desktop")).expect("remove");
    std::fs::write(shot(&f.root, "phone"), b"changed").expect("replace");
    let retry = f
        .call_tool("cccc_message_send", args.clone())
        .await
        .expect("retry");
    assert_eq!(retry["structuredContent"]["duplicate"], true);
    assert_eq!(&retry["structuredContent"]["event"], event);
    args["question"]["prompt"] = json!("Changed?");
    let conflict = f
        .call_tool("cccc_message_send", args)
        .await
        .expect_err("different question");
    assert_eq!(conflict.code, "idempotency_conflict");
    assert_eq!(f.messages(&f.group_id), 1);
    assert_eq!(f.blobs(&f.group_id), 2);
}

#[tokio::test]
async fn unused_question_files_are_absent_and_one_path_works_as_for_file_send() {
    let f = Fixture::new().await;
    for empty in [Value::Null, json!([])] {
        let args = json!({"to":"user","text":"Update", "question_files":empty});
        let sent = f
            .call_tool("cccc_message_send", args)
            .await
            .expect("plain message");
        let data = &sent["structuredContent"]["event"]["data"];
        assert!(data.get("question_files").is_none());
        assert!(data.get("attachments").is_none());
    }
    let mut input = file_question();
    input["question_files"] = json!("shots/phone.png");
    let sent = f
        .call_tool("cccc_message_send", input)
        .await
        .expect("one file");
    let files = &sent["structuredContent"]["event"]["data"]["attachments"];
    assert_eq!(files[0]["title"], "phone.png");
    assert_eq!(files.as_array().expect("attachments").len(), 1);
}

#[tokio::test]
async fn question_files_require_a_local_question_and_a_valid_list_before_any_upload() {
    let f = Fixture::new().await;
    for (key, value) in [
        ("question", Value::Null),
        ("question_files", json!(["shots/phone.png", " "])),
        ("question_files", json!(vec!["shots/desktop.png"; 11])),
        ("question_files", json!(["shots/phone.png", "missing.txt"])),
        ("question_files", json!(["shots/phone.png", f.outside])),
        ("question_files", json!(["state/blobs/example"])),
        ("paths", json!(["shots/tablet.png"])),
        ("attachments", json!([])),
        ("event_id", json!("parent")),
        ("dst_group_id", json!(f.destination_id)),
        ("dst_instance_id", json!("remote")),
        ("mode", json!("send")),
        ("to", json!("lead")),
    ] {
        let mut args = file_question();
        args[key] = value;
        f.call_tool("cccc_message_send", args).await.expect_err(key);
    }
    let no_question = f
        .call_tool(
            "cccc_message_send",
            json!({
                "to":"user", "text":"Plain", "question_files":["shots/desktop.png"]
            }),
        )
        .await
        .expect_err("no question");
    assert_eq!(no_question.code, "invalid_args");
    assert!(no_question.message.contains("cccc_file_send"));
    let mut other_tool = file_question();
    other_tool["path"] = other_tool
        .as_object_mut()
        .expect("args")
        .remove("question_files")
        .expect("files");
    assert_eq!(
        f.call(other_tool).await.expect_err("wrong tool").code,
        "invalid_question"
    );
    assert_eq!(f.messages(&f.group_id), 0);
    assert_eq!(f.messages(&f.destination_id), 0);
    assert_eq!(f.blobs(&f.group_id), 0);
}

#[tokio::test]
async fn file_send_carries_several_files_in_one_message_after_checking_all() {
    let fixture = Fixture::new().await;
    let group = fixture.group_id.clone();
    let sent = fixture
        .send(json!({"path":["shots/desktop.png", shot(&fixture.root, "phone")]}))
        .await
        .expect("two files");
    let receipt = &sent["structuredContent"];
    assert_eq!(receipt["attachments"].as_array().map(Vec::len), Some(2));
    assert!(receipt.get("attachment").is_none());
    let attachments = &receipt["result"]["event"]["data"]["attachments"];
    assert_eq!(attachments.as_array().map(Vec::len), Some(2));
    assert_eq!(
        fixture.messages(&group),
        1,
        "one message carries both files"
    );

    // A file outside the workspace, a blank entry or too many files send nothing.
    for path in [
        json!(["shots/desktop.png", fixture.outside]),
        json!(["shots/desktop.png", "../outside.txt"]),
        json!(["shots/desktop.png", " "]),
        json!(["shots/desktop.png", "shots/missing.png"]),
        json!(vec!["shots/desktop.png"; 11]),
        json!([]),
    ] {
        assert!(fixture.send(json!({"path":path})).await.is_err(), "{path}");
        assert_eq!(fixture.messages(&group), 1, "{path}");
    }

    // The receipt follows the input's shape, not the number of files.
    let listed = fixture
        .send(json!({"path":["shots/phone.png"]}))
        .await
        .expect("one listed file");
    assert_eq!(
        listed["structuredContent"]["attachments"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    let single = fixture
        .send(json!({"path":"shots/phone.png"}))
        .await
        .expect("one file");
    assert_eq!(single["structuredContent"]["attachment"]["kind"], "image");
    assert_eq!(fixture.messages(&group), 3);
}

#[tokio::test]
async fn a_file_without_a_mode_is_sent_to_the_user_and_mailed_to_agents() {
    let fixture = Fixture::new().await;
    let group = fixture.group_id.clone();
    let file = |path: &str, to: Value| json!({"path":path,"to":to,"text":"Screens","insight":"The default mode follows the recipient."});
    let mode = |sent: &Value| {
        let result = &sent["structuredContent"]["result"];
        result
            .get("dst_event")
            .filter(|event| !event.is_null())
            .unwrap_or(&result["event"])["data"]["message_mode"]
            .clone()
    };
    // The user has no Inbox: without a mode, a file for the user is sent, in this Group or another.
    for to in [json!(["user"]), json!("@user")] {
        let sent = fixture.call(file("shots/phone.png", to.clone())).await;
        assert_eq!(mode(&sent.expect("file for the user")), "send", "{to}");
    }
    let mut elsewhere = file("shots/phone.png", json!(["user"]));
    elsewhere["dst_group_id"] = json!(fixture.destination_id);
    let sent = fixture
        .call(elsewhere)
        .await
        .expect("file for the user elsewhere");
    assert_eq!(mode(&sent), "send");
    // A managed member's file for agents keeps Mail as the default.
    let sent = fixture.call(file("shots/phone.png", json!(["lead"]))).await;
    assert_eq!(mode(&sent.expect("file for an agent")), "mail");

    // Refused calls send and store nothing; the file is one not stored yet.
    let (messages, blobs) = (fixture.messages(&group), fixture.blobs(&group));
    let mut mail = file("shots/tablet.png", json!(["user"]));
    mail["mode"] = json!("mail");
    let mut null_mode = file("shots/tablet.png", json!(["lead"]));
    null_mode["mode"] = Value::Null;
    let mut paths = file("shots/tablet.png", json!(["user"]));
    paths["paths"] = json!(["shots/desktop.png"]);
    // A malformed list is refused even beside an explicit mode.
    let mut named_send = file("shots/tablet.png", json!(["lead", 42]));
    named_send["mode"] = json!("send");
    for (arguments, code) in [
        (mail, "mail_requires_actor_recipient"),
        (
            file("shots/tablet.png", json!(["user", 42])),
            "invalid_recipient",
        ),
        (named_send, "invalid_recipient"),
        (null_mode, "invalid_args"),
        (paths, "invalid_args"),
    ] {
        let error = fixture.call(arguments.clone()).await.expect_err("refused");
        assert_eq!(error.error_value()["code"], code, "{arguments}");
    }
    assert_eq!(fixture.messages(&group), messages);
    assert_eq!(fixture.blobs(&group), blobs);
}

#[tokio::test]
async fn files_sent_as_mail_say_which_recipients_cannot_act_on_them_yet() {
    let fixture = Fixture::new().await;
    let sent = fixture
        .send(json!({"path":"shots/phone.png","mode":"mail"}))
        .await
        .expect("mail with a file");
    let receipt = &sent["structuredContent"];
    assert_eq!(receipt["attachment"]["kind"], "image");
    assert_eq!(receipt["result"]["message_mode"], "mail");
    assert_eq!(
        receipt["result"]["mail_recipient_advisories"],
        json!([{"actor_id":"lead","reasons":["group_paused"]}])
    );
    assert!(
        receipt["result"]["mail_advisory"]
            .as_str()
            .is_some_and(|note| note.contains("Writing Mail does not start an Actor"))
    );
    // Some clients read the text form of the result.
    assert!(
        sent["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains("mail_recipient_advisories"))
    );
}

#[tokio::test]
async fn a_file_send_retry_key_returns_the_first_message_even_after_a_source_is_removed() {
    let fixture = Fixture::new().await;
    for (destination, key) in [
        (None, "local-screens"),
        (Some(fixture.destination_id.clone()), "cross-group-screens"),
    ] {
        let name = if destination.is_some() {
            "tablet"
        } else {
            "desktop"
        };
        let mut extra = json!({
            "path":[format!("shots/{name}.png"), "shots/phone.png"],
            "idempotency_key":key
        });
        let counted = match &destination {
            Some(group_id) => {
                extra["dst_group_id"] = json!(group_id);
                extra["to"] = json!(["reviewer"]);
                group_id.clone()
            }
            None => fixture.group_id.clone(),
        };
        let before = fixture.messages(&counted);
        let first = fixture.send(extra.clone()).await.expect("first send");
        assert_eq!(fixture.messages(&counted), before + 1, "{key}");
        std::fs::remove_file(shot(&fixture.root, name)).expect("remove a source");
        let retry = fixture.send(extra).await.expect("retry after removal");
        assert_eq!(fixture.messages(&counted), before + 1, "{key}: one message");
        let event = |value: &Value| {
            let result = &value["structuredContent"]["result"];
            result
                .get("dst_event")
                .filter(|event| !event.is_null())
                .unwrap_or(&result["event"])["id"]
                .clone()
        };
        assert_eq!(event(&retry), event(&first), "{key}: the same message");
    }
}
