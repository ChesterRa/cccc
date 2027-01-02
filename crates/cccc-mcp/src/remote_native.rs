//! Native source routing is explicit and never falls back across machines.
use super::*;
use cccc_contracts::{
    local_session::LocalSessionRuntime,
    session_node::{LEGACY_DEVICE_SESSION_RUNTIMES, supports_device_runtime},
};
use cccc_core::local_sessions::NativeHost;

pub(super) async fn route(
    home: &HomeLayout,
    source: &cccc_core::local_sessions::NativeSession,
    hub: Option<&str>,
    name: &str,
    args: &Map<String, Value>,
) -> std::result::Result<Option<Value>, ToolCallError> {
    let group_id = args
        .get("group_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if hub.is_none()
        && (group_id.is_empty() || !LEGACY_DEVICE_SESSION_RUNTIMES.contains(&source.runtime))
    {
        return Ok(None);
    }
    let Some(saved) = cccc_core::session_nodes::saved_client(home).map_err(|error| {
        ToolCallError::new(
            "session_node_connector_state_unreadable",
            format!(
                "{error}. Check its permissions or restore the saved device connector state before retrying"
            ),
            Map::new(),
        )
    })? else {
        if hub.is_some() {
            return Err("This native host has no remote-session connector".into());
        }
        return Ok(None);
    };
    let remote = saved
        .memberships
        .iter()
        .filter(|membership| {
            membership.source_id == source.source_id
                && membership.source_revision == source.revision
                && membership.group_id == group_id
        })
        .collect::<Vec<_>>();
    if hub.is_none() && remote.is_empty() {
        return Ok(None);
    }
    if hub.is_some_and(|hub| hub != saved.endpoint.endpoint_id) {
        return Err("Unknown remote hub_id; select it from cccc_session list".into());
    }
    if remote.len() != 1 {
        return Err(
            "This native source has no unambiguous membership in the selected remote Group".into(),
        );
    }
    let local = cccc_core::GroupStore::new(home.clone())
        .and_then(|store| store.load(group_id))
        .is_ok_and(|group| {
            group
                .actors
                .iter()
                .any(|actor| actor.external_session_id == source.source_id)
        });
    if hub.is_none() && local {
        return Err("Group ID exists locally and remotely; pass hub_id from cccc_session list to select the remote Group".into());
    }
    if !remote[0].enabled {
        return Err("Remote Group access is paused; ask the user to resume this member".into());
    }
    if args.contains_key("reviewed_body") {
        return Err("invalid_args: reviewed_body requires a local CCCC workspace".into());
    }
    if args.contains_key("question_files") {
        remote_request_allowed(name, args)?;
    }
    let parent_read = name == "cccc_task" && crate::mapping::validate_task_args(args)?;
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
    let response =
        cccc_client::session_node::call(&saved, &source.source_id, &source.revision, request)
            .await
            .map_err(|error| format!("Remote-session tool failed: {error}"))?;
    checked_result(&response, parent_read).map(Some)
}

fn checked_result(response: &Value, parent_read: bool) -> Result<Value, ToolCallError> {
    let result = response
        .get("result")
        .ok_or("Remote-session tool returned no result")?;
    // The Hub already projected the reply. A missing field is different from an explicit null.
    if parent_read
        && result["isError"] != true
        && result.pointer("/structuredContent/parent").is_none()
    {
        return Err(crate::task_summary::MISSING_PARENT_FIELD.into());
    }
    Ok(result.clone())
}

pub(super) fn append_memberships(
    home: &HomeLayout,
    source_id: Option<&str>,
    opencode_server: Option<&NativeHost>,
    result: &mut Value,
) {
    let Some(source_id) = source_id else {
        return;
    };
    let Ok(source) = cccc_core::local_sessions::read(home, source_id) else {
        return;
    };
    if !supports_device_runtime(source.runtime)
        || !source.host_alive()
        || (source.runtime == LocalSessionRuntime::Opencode
            && source.opencode_server.as_ref() != opencode_server)
    {
        return;
    }
    let client = match cccc_core::session_nodes::saved_client(home) {
        Ok(Some(client)) => client,
        Ok(None) => return,
        Err(error) => {
            cccc_runtime::diagnostic(format_args!("Device memberships unavailable: {error}"));
            return;
        }
    };
    let online = client.owner.alive() && client.connected;
    if let Some(memberships) = result
        .get_mut("self_memberships")
        .and_then(Value::as_array_mut)
    {
        memberships.extend(
            client
                .memberships
                .iter()
                .filter(|membership| {
                    membership.source_id == source_id
                        && membership.source_revision == source.revision
                })
                .map(|membership| {
                    let mut value = serde_json::to_value(membership).unwrap_or_default();
                    value["remote"] = json!(true);
                    value["connected"] = json!(online);
                    value
                }),
        );
    }
}

pub(super) fn authorize(
    home: &HomeLayout,
    binding: &cccc_contracts::local_session::LocalSessionBinding,
    name: &str,
    args: &Map<String, Value>,
) -> std::result::Result<(), ToolCallError> {
    if !cccc_core::session_nodes::is_remote_source(&binding.source_id) {
        return Ok(());
    }
    cccc_core::local_sessions::validate_binding(home, binding)
        .map_err(|_| "Remote membership is no longer valid")?;
    remote_request_allowed(name, args)
}

/// What a session on another computer may ask of this instance: collaboration
/// in the one Group it was admitted to, as text. Deliberately narrower than
/// CORE_TOOL_NAMES (which also exposes files, Connect and capability dispatch),
/// and never a replacement for the daemon's own Actor/Group/message checks.
fn remote_request_allowed(
    name: &str,
    args: &Map<String, Value>,
) -> std::result::Result<(), ToolCallError> {
    // No workspace file tools: the backlog tool reads and writes files in the
    // Group's workspace on this computer.
    const COLLABORATION: &[&str] = &[
        "cccc_bootstrap",
        "cccc_help",
        "cccc_message_send",
        "cccc_message_reply",
        "cccc_message_deliver",
        "cccc_reply_request_cancel",
        "cccc_message_history",
        "cccc_inbox_read",
        "cccc_context_get",
        "cccc_context_sync",
        "cccc_coordination",
        "cccc_agent_state",
        "cccc_task",
        "cccc_actor_notes",
        "cccc_session",
    ];
    // Arguments that would send outside the bound Group or carry files from
    // this computer. The binding fixes the source Group, not the destination.
    const OUT_OF_SCOPE: &[&str] = &[
        "dst_group_id",
        "dst_instance_id",
        "reviewed_body",
        "question_files",
        "attachments",
        "path",
        "paths",
        "refs",
    ];
    if !COLLABORATION.contains(&name) {
        return Err("A session on another computer gets CCCC collaboration tools only. Use the original native application's tools for files, commands and approvals on that computer".into());
    }
    if let Some(key) = OUT_OF_SCOPE.iter().find(|key| {
        args.get(**key).is_some_and(|value| match value {
            Value::Null => false,
            Value::String(text) => !text.trim().is_empty(),
            Value::Array(items) => !items.is_empty(),
            Value::Object(fields) => !fields.is_empty(),
            _ => true,
        })
    }) {
        return Err(format!(
            "A session on another computer sends text within the Group it was added to; `{key}` is not accepted"
        )
        .into());
    }
    Ok(())
}

pub(super) async fn session(
    home: &HomeLayout,
    client: &DaemonClient,
    binding: &cccc_contracts::local_session::LocalSessionBinding,
    mut args: Map<String, Value>,
) -> std::result::Result<Value, ToolCallError> {
    authorize(home, binding, "cccc_session", &args)?;
    let action = args
        .remove("action")
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "list".into());
    let op = match action.as_str() { "send" => "local_session_send", "leave" => "local_session_leave", _ => return Err("Remote cccc_session supports send and leave in an explicitly selected Group; discovery and admission are administrator actions".into()) };
    args.remove("source_ids");
    args.insert("group_id".into(), json!(binding.group_id));
    args.insert("by".into(), json!(binding.actor_id));
    args.insert("source_id".into(), json!(binding.source_id));
    args.insert("_cccc_native_binding".into(), json!(binding));
    if op == "local_session_send" {
        let default = crate::argument_normalization::default_new_message_mode(&args, true);
        let mode = crate::argument_normalization::message_mode(&mut args, default)?;
        args.insert("message_mode".into(), json!(mode));
        args.insert("require_peer_insight".into(), json!(true));
    }
    let receipt = Value::Object(router::daemon(client, op, args).await?);
    Ok(router::tool_result(session_receipt(op, receipt)))
}

/// A direct session message gets the same reminder as `cccc_message_send`.
pub(super) fn session_receipt(op: &str, mut receipt: Value) -> Value {
    if op == "local_session_send"
        && let Some(payload) = receipt.as_object_mut()
    {
        crate::response_projection::add_style(payload);
    }
    receipt
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::local_sessions::NativeSession;

    #[test]
    fn remote_parent_read_preserves_errors_and_requires_a_field_on_success() {
        let old = json!({"result":{"structuredContent":{"task":{"id":"T001"}}}});
        assert_eq!(
            checked_result(&old, false).expect("ordinary read"),
            old["result"]
        );
        assert!(checked_result(&old, true).is_err());
        for result in [
            json!({"isError":true,"content":[{"type":"text","text":"access denied"}]}),
            json!({"structuredContent":{"task":{"id":"T001"},"parent":null}}),
            json!({"structuredContent":{"task":{"id":"T002"},"parent":{"id":"T001"}}}),
        ] {
            assert_eq!(
                checked_result(&json!({"result":result}), true).expect("Hub reply"),
                result
            );
        }
    }

    fn fixture_source(home: &HomeLayout) -> NativeSession {
        NativeSession {
            source_id: "codex:thread".into(),
            runtime: LocalSessionRuntime::Codex,
            native_session_id: "thread".into(),
            host: NativeHost::capture(std::process::id()).expect("fixture host"),
            cwd: home.root().to_string_lossy().into_owned(),
            title: "Local fixture".into(),
            origin: None,
            revision: "fixture".into(),
            context_epoch: 0,
            codex_home: None,
            codex_can_receive: false,
            codex_program: None,
            claude_config_dir: None,
            pi_agent_dir: None,
            opencode_config_dir: None,
            opencode_server: None,
            retired: None,
        }
    }

    #[tokio::test]
    async fn unreadable_connector_preserves_only_routes_known_to_be_local() {
        let temp = tempfile::tempdir().expect("isolated home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let path = home.root().join("state/session_nodes/client.json");
        std::fs::create_dir_all(path.parent().expect("connector directory")).expect("directory");
        std::fs::write(&path, "{").expect("unreadable connector");

        let mut source = fixture_source(&home);
        let group = json!({"group_id":"g_fixture"});
        let arguments = group.as_object().expect("Group arguments");
        for runtime in [LocalSessionRuntime::Pi, LocalSessionRuntime::Opencode] {
            source.runtime = runtime;
            assert!(
                route(&home, &source, None, "cccc_message_history", arguments)
                    .await
                    .expect("implicit Group routing remains local")
                    .is_none()
            );
            let error = route(
                &home,
                &source,
                Some("remote-hub"),
                "cccc_message_history",
                arguments,
            )
            .await
            .expect_err("explicit remote routing requires a readable connector");
            assert_eq!(
                error.error_value()["code"],
                "session_node_connector_state_unreadable"
            );
        }
        for runtime in [LocalSessionRuntime::Codex, LocalSessionRuntime::Claude] {
            source.runtime = runtime;
            assert!(
                route(&home, &source, None, "cccc_session", &Map::new())
                    .await
                    .expect("local action without a Group")
                    .is_none()
            );
            for hub in [None, Some("remote-hub")] {
                let error = route(&home, &source, hub, "cccc_message_history", arguments)
                    .await
                    .expect_err("cannot determine the target machine");
                let error = error.error_value();
                assert_eq!(error["code"], "session_node_connector_state_unreadable");
                assert!(
                    error["message"]
                        .as_str()
                        .expect("message")
                        .contains("state/session_nodes/client.json")
                );
            }
        }
        source.runtime = LocalSessionRuntime::Codex;
        let source = cccc_core::local_sessions::write(&home, source).expect("local registration");
        let mut listing = json!({"self_memberships":[{"group_id":"g_local"}]});
        let before = listing.clone();
        append_memberships(&home, Some(&source.source_id), None, &mut listing);
        assert_eq!(
            listing, before,
            "unreadable connector retains local memberships"
        );
    }

    #[test]
    fn remote_sessions_send_text_only_within_their_group() {
        let args = |value: Value| value.as_object().expect("arguments").clone();
        let text = args(json!({"group_id":"g_bound","text":"hello","to":["foreman"]}));
        remote_request_allowed("cccc_message_send", &text).expect("text in the bound Group");
        remote_request_allowed("cccc_message_reply", &text).expect("reply in the bound Group");
        // Empty values are what a model sends for unused fields.
        let empty = args(json!({
            "text":"hello","dst_group_id":"","dst_instance_id":null,
            "attachments":[],"refs":[],"path":"  "
        }));
        remote_request_allowed("cccc_message_send", &empty).expect("empty fields");

        for (key, value) in [
            ("dst_group_id", json!("g_other")),
            ("dst_instance_id", json!("i_peer")),
            (
                "reviewed_body",
                json!({"path":"notes.md","sha256":"digest"}),
            ),
            ("attachments", json!([{"path":"state/blobs/a.txt"}])),
            ("question_files", json!(["screen.png"])),
            ("path", json!(".env")),
            ("paths", json!(["src/main.rs"])),
            ("refs", json!([{"kind":"file","path":"README.md"}])),
        ] {
            let mut request = text.clone();
            request.insert(key.into(), value);
            for tool in ["cccc_message_send", "cccc_message_reply", "cccc_session"] {
                let error = remote_request_allowed(tool, &request)
                    .expect_err("outside the bound Group or a local file");
                assert!(
                    error.error_value()["message"]
                        .as_str()
                        .expect("message")
                        .contains(key),
                    "{tool} {key}"
                );
            }
        }
        for tool in ["cccc_backlog", "cccc_file_send", "cccc_todo"] {
            remote_request_allowed(tool, &text).expect_err("not a remote collaboration tool");
        }
    }

    fn opencode_membership() -> (tempfile::TempDir, HomeLayout, NativeSession) {
        use cccc_contracts::session_node::{SessionNodeEndpoint, SessionNodeMembership};
        use cccc_core::session_nodes::{self, ClientDescriptor};

        let temp = tempfile::tempdir().expect("isolated home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let mut source = fixture_source(&home);
        source.runtime = LocalSessionRuntime::Opencode;
        source.native_session_id = "ses_fixture".into();
        source.source_id = source.runtime.source_id(&source.native_session_id);
        source.opencode_server = Some(source.host.clone());
        let source = cccc_core::local_sessions::write(&home, source).expect("native registration");
        let client = ClientDescriptor {
            endpoint: SessionNodeEndpoint {
                endpoint_id: "hub".into(),
                addresses: vec![],
                relay_url: None,
            },
            node_id: "node".into(),
            grant_id: "grant".into(),
            secret: "fixture-secret".into(),
            owner: source.host.clone(),
            address: "127.0.0.1:1".parse().expect("loopback"),
            connected: true,
            memberships: vec![SessionNodeMembership {
                hub_id: "hub".into(),
                source_id: source.source_id.clone(),
                source_revision: source.revision.clone(),
                group_id: "g_device".into(),
                group_title: "Device Group".into(),
                actor_id: "member".into(),
                actor_generation: "generation".into(),
                role: "peer".into(),
                scope_key: String::new(),
                enabled: true,
            }],
        };
        session_nodes::set_client(&home, &client).expect("connector state");
        (temp, home, source)
    }

    #[tokio::test]
    async fn task_writes_validate_native_input_before_forwarding_to_the_hub() {
        use cccc_client::session_node;
        use cccc_core::session_nodes;
        let (_temp, home, _) = opencode_membership();
        let source =
            cccc_core::local_sessions::write(&home, fixture_source(&home)).expect("source");
        let mut connector = session_nodes::saved_client(&home)
            .expect("read")
            .expect("client");
        connector.memberships[0].source_id = source.source_id;
        connector.memberships[0].source_revision = source.revision;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("local hub");
        connector.address = listener.local_addr().expect("port");
        session_nodes::set_client(&home, &connector).expect("connector");
        // Only the final, valid call may reach the connector.
        let forwarded = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("connection");
            let call: session_node::ToolRequest =
                session_node::read(&mut stream).await.expect("request");
            session_node::write(&mut stream, &json!({"result":{"isError":false}}))
                .await
                .expect("reply");
            call.request["params"]["arguments"].clone()
        });
        let client = DaemonClient::new(home.clone());
        let mut context = crate::native_session::Context::new("codex", None).expect("context");
        let mut request = json!({"id":1,"method":"tools/call","params":{
            "name":"cccc_task","_meta":{"threadId":"thread"},"arguments":{
                "group_id":"g_device","hub_id":"hub","action":"create","title":"valid","task_type":"free"
            }
        }});
        for key in [
            "user_instruction",
            "by",
            "_cccc_native_binding",
            "_cccc_native_source_binding",
            "_cccc_web_binding",
        ] {
            let mut invalid = request.clone();
            invalid["params"]["arguments"][key] = json!(null);
            let reply = context.handle(&home, &client, &invalid).await;
            let error = &reply["result"]["structuredContent"]["error"];
            assert_eq!(error["code"], "invalid_args", "{reply}");
            assert!(error["message"].as_str().expect("message").contains(key));
        }
        let reply = context.handle(&home, &client, &request).await;
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        request["params"]["arguments"]
            .as_object_mut()
            .expect("arguments")
            .remove("hub_id");
        assert_eq!(
            forwarded.await.expect("hub"),
            request["params"]["arguments"]
        );
    }

    #[tokio::test]
    async fn a_move_with_edits_is_rejected_before_contacting_the_hub() {
        let (_temp, home, source) = opencode_membership();
        let args = json!({"group_id":"g_device","action":"move","task_id":"T001",
            "status":"done","outcome":"B failed"});
        let error = route(
            &home,
            &source,
            Some("hub"),
            "cccc_task",
            args.as_object().expect("args"),
        )
        .await
        .expect_err("local validation");
        assert_eq!(error.code, "invalid_args");
        assert!(error.message.starts_with("move changes status only."));
    }

    #[test]
    fn opencode_remote_memberships_require_its_registered_backend() {
        let (_temp, home, source) = opencode_membership();
        let mut listing = json!({"self_memberships":[{"group_id":"g_local"}]});
        let local = listing.clone();
        let other_backend = NativeHost {
            started: "another-start".into(),
            ..source.host.clone()
        };
        for backend in [None, Some(&other_backend)] {
            append_memberships(&home, Some(&source.source_id), backend, &mut listing);
            assert_eq!(listing, local);
        }
        append_memberships(
            &home,
            Some(&source.source_id),
            source.opencode_server.as_ref(),
            &mut listing,
        );
        assert_eq!(listing["self_memberships"][0]["group_id"], "g_local");
        assert_eq!(listing["self_memberships"][1]["group_id"], "g_device");
        assert_eq!(listing["self_memberships"][1]["hub_id"], "hub");
    }
}
