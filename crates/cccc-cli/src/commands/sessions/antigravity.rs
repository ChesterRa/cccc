//! An independently running agy can pull a handoff at PreInvocation. The
//! callback is short-lived: neither MCP registration nor an idle TUI is a lease.
use super::*;

const WAIT: Duration = Duration::from_secs(20);
const LIMIT: u64 = 1024 * 1024;

fn target(event: &Value) -> Option<(&str, &std::path::Path)> {
    let id = event["conversationId"].as_str()?;
    let cwd = std::path::Path::new(event["cwd"].as_str()?);
    (event["hookEventName"] == "PreInvocation"
        && event["rootConversationId"] == id
        && event["invocationNum"] == 0
        && matches!(
            event["lastUserInput"].as_str(),
            Some("CCCC wait" | "/plan CCCC wait")
        )
        && uuid::Uuid::parse_str(id).ok()?.hyphenated().to_string() == id
        && cwd.is_absolute()
        && cwd.is_dir())
    .then_some((id, cwd))
}

fn registration(host: NativeHost, id: &str, cwd: &std::path::Path) -> NativeSession {
    let runtime = LocalSessionRuntime::Antigravity;
    NativeSession {
        // A different conversation in the same TUI cannot inherit membership.
        source_id: runtime.source_id(&format!("{}:{id}", host.key())),
        runtime,
        native_session_id: id.into(),
        host,
        cwd: cwd.to_string_lossy().into_owned(),
        title: default_session_title("Antigravity", cwd, &id[id.len() - 6..]),
        origin: None,
        revision: uuid::Uuid::new_v4().to_string(),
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

fn injection(session: &NativeSession, offer: &Value) -> Result<Value> {
    anyhow::ensure!(
        offer["source_id"] == session.source_id
            && offer["native_session_id"] == session.native_session_id,
        "Antigravity handoff target changed"
    );
    let group = offer["group_id"].as_str().context("Missing Group")?;
    let actor = offer["actor_id"].as_str().context("Missing recipient")?;
    let event = offer["event_ids"][0]
        .as_str()
        .context("Missing message ID")?;
    let text = offer["text"].as_str().context("Missing delivery text")?;
    // Peer text belongs in a user step, never in a system instruction.
    let message = format!(
        "CCCC Group {group}. To reply to the first message use cccc reply --group {group} --by {actor} {event} 'your reply' with normal tool approval. Incoming collaboration message:\n{text}"
    );
    Ok(json!({"injectSteps":[{"userMessage":message}]}))
}

async fn emit(value: &Value) -> Result<()> {
    let mut output = tokio::io::stdout();
    output.write_all(&serde_json::to_vec(value)?).await?;
    output.flush().await?;
    Ok(())
}

pub(super) async fn run(home: &HomeLayout) -> Result<()> {
    if local_sessions::cccc_owned_environment() {
        return emit(&json!({})).await;
    }
    let mut input = Vec::new();
    tokio::io::stdin()
        .take(LIMIT + 1)
        .read_to_end(&mut input)
        .await?;
    let event: Value = serde_json::from_slice(&input).unwrap_or_default();
    let Some((id, cwd)) = target(&event).filter(|_| input.len() as u64 <= LIMIT) else {
        return emit(&json!({})).await;
    };
    // The POSIX hook uses exec so no intermediate shell owns the source.
    let host = NativeHost::parent(std::process::id())?;
    let session = local_sessions::write(home, registration(host, id, cwd))?;
    let client = DaemonClient::new(home.clone()).with_timeout(Duration::from_secs(2));
    let binding =
        json!({"source_id":session.source_id,"connection_id":uuid::Uuid::new_v4().to_string()});
    let result = receive_one(&client, &session, &binding).await;
    let _ = request(&client, "local_session_receiver_detach", binding).await;
    result
}

async fn receive_one(
    client: &DaemonClient,
    session: &NativeSession,
    binding: &Value,
) -> Result<()> {
    request(client, "local_session_receiver_attach", binding.clone()).await?;
    let deadline = tokio::time::Instant::now() + WAIT;
    while tokio::time::Instant::now() < deadline {
        let next = request(client, "local_session_receiver_next", binding.clone()).await?;
        let offer = &next["handoff"];
        if offer.is_null() {
            tokio::time::sleep(IDLE_RECEIVE_POLL).await;
            continue;
        }
        let mut ack = binding.clone();
        ack["handoff_id"] = json!(offer["handoff_id"].as_str().context("Missing handoff ID")?);
        emit(&injection(session, offer)?).await?;
        // As with the Claude Monitor, acceptance is the successful write to
        // the native channel. Never repeat output if the ACK is lost.
        ack["state"] = json!("accepted");
        let _ = request(client, "local_session_receiver_ack", ack).await;
        return Ok(());
    }
    emit(&json!({"injectSteps":[{"userMessage":"No CCCC message arrived during this wait. No action is needed."}]})).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_first_root_invocations_can_receive() {
        let root = tempfile::tempdir().expect("workspace");
        let id = uuid::Uuid::new_v4().to_string();
        let event = json!({"hookEventName":"PreInvocation","invocationNum":0,
            "lastUserInput":"CCCC wait","conversationId":id,"rootConversationId":id,
            "cwd":root.path()});
        assert_eq!(target(&event), Some((id.as_str(), root.path())));
        let mut plan = event.clone();
        plan["lastUserInput"] = json!("/plan CCCC wait");
        assert!(target(&plan).is_some());
        for (key, value) in [
            ("rootConversationId", Value::Null),
            (
                "rootConversationId",
                json!(uuid::Uuid::new_v4().to_string()),
            ),
            ("invocationNum", json!(1)),
            ("hookEventName", json!("PostInvocation")),
            ("lastUserInput", json!("Explain CCCC wait")),
            ("cwd", json!(".")),
        ] {
            let mut changed = event.clone();
            changed[key] = value;
            assert!(target(&changed).is_none(), "{key}");
        }
        let mut malformed = event;
        malformed["conversationId"] = json!("bad");
        malformed["rootConversationId"] = json!("bad");
        assert!(target(&malformed).is_none());
    }

    #[test]
    fn handoff_is_bound_to_the_original_host_and_conversation() {
        let root = tempfile::tempdir().expect("workspace");
        let host = NativeHost {
            pid: 123,
            started: "10".into(),
            boot: "test".into(),
        };
        let id = uuid::Uuid::new_v4().to_string();
        let session = registration(host.clone(), &id, root.path());
        let offer = json!({"source_id":session.source_id,"native_session_id":id,
            "group_id":"g_123","event_ids":["e_test"],"actor_id":"antigravity-1","text":"one\n\"two\""});
        let value = injection(&session, &offer).expect("matching handoff");
        let step = &value["injectSteps"][0];
        assert!(
            step["userMessage"]
                .as_str()
                .expect("message")
                .ends_with("one\n\"two\"")
        );
        assert!(step.get("systemMessage").is_none());
        let switched = registration(host.clone(), &uuid::Uuid::new_v4().to_string(), root.path());
        assert_ne!(switched.source_id, session.source_id);
        assert!(injection(&switched, &offer).is_err());
        let restarted = registration(
            NativeHost {
                started: "11".into(),
                ..host
            },
            &id,
            root.path(),
        );
        assert!(injection(&restarted, &offer).is_err());
    }
}
