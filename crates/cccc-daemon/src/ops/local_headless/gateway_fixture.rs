use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};

pub(crate) struct GatewayFixture {
    pub(crate) port: u16,
    task: JoinHandle<()>,
}

impl GatewayFixture {
    pub(crate) fn start(root: PathBuf) -> Self {
        let runtime = super::managed_runtime();
        let _entered = runtime.enter();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("fixture listener");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("fixture address").port();
        let listener = TcpListener::from_std(listener).expect("fixture Tokio listener");
        let task = runtime.spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let (socket, _) = accepted.expect("fixture socket");
                        clients.spawn(serve(socket, root.clone()));
                    }
                    _ = clients.join_next(), if !clients.is_empty() => {}
                }
            }
        });
        Self { port, task }
    }
}

impl Drop for GatewayFixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(socket: TcpStream, root: PathBuf) {
    let response = |_: &Request, mut response: Response| {
        response.headers_mut().insert(
            "sec-websocket-protocol",
            HeaderValue::from_static("hermes-gateway-v1"),
        );
        Ok(response)
    };
    let mut socket = tokio_tungstenite::accept_hdr_async(socket, response)
        .await
        .expect("fixture handshake");
    let approvals = root.join("v3_gateway_permissions").exists();
    let lose_response = root.join("v3_gateway_lose_response").exists();
    let mut sequence = 0;
    while let Some(Ok(Message::Text(text))) = socket.next().await {
        let request: Value = serde_json::from_str(&text).expect("fixture request");
        let params = &request["params"];
        let session = params["session_id"].as_str().unwrap_or_default();
        let method = request["method"].as_str().expect("fixture method");
        let result = match method {
            "runtime.describe" => json!({
                "profile_id":"fixture-profile", "instance_id":"fixture-owner", "authority_epoch":1,
                "capabilities":["durable-admission-v1","event-replay-v1","acp-editor-policy-v1","acp-session-mcp-v1"],
            }),
            "session.resume" => json!({
                "session_id":session, "authority_epoch":1, "replay_epoch":"fixture-replay", "last_sequence":0,
                "info":{"cwd":root}, "pending":if lose_response { pending(&root, session) } else { Vec::new() },
            }),
            "prompt.submit" => {
                use std::io::Write;
                let mut submitted = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(root.join("v3_gateway_requests.jsonl"))
                    .expect("submit requests");
                writeln!(submitted, "{params}").expect("submission record");
                std::fs::write(root.join("v3_gateway_prompt.json"), params.to_string())
                    .expect("prompt record");
                if lose_response {
                    return;
                }
                json!({"ref":{"session_id":session,"profile_id":"fixture-profile"},
                    "admission_id":"fixture-admission", "authority_epoch":1, "status":"queued"})
            }
            "prompt.receipt" => {
                assert_eq!(params["admission_id"], "fixture-admission");
                let mut receipt = json!({"ref":{"session_id":session,"profile_id":"fixture-profile"},
                    "admission_id":"fixture-admission", "authority_epoch":1, "status":"terminal",
                    "outcome":"completed", "execution_generation":2, "result":{"final_response":"ok"}});
                if root.join("v3_gateway_foreign_receipt").exists() {
                    receipt["admission_id"] = json!("manual-admission");
                }
                if root.join("v3_gateway_stale_receipt").exists() {
                    receipt["status"] = json!("queued");
                    receipt["authority_epoch"] = json!(0);
                    receipt["execution_generation"] = Value::Null;
                }
                receipt
            }
            "approval.respond" => {
                use std::io::Write;
                let mut answered = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(root.join("v3_gateway_approvals.jsonl"))
                    .expect("approval requests");
                writeln!(answered, "{params}").expect("approval record");
                json!({"status":"resolved", "prompt_id":params["prompt_id"]})
            }
            method => panic!("unexpected fixture method {method}"),
        };
        if socket
            .send(Message::Text(
                json!({"jsonrpc":"2.0","id":request["id"],"result":result})
                    .to_string()
                    .into(),
            ))
            .await
            .is_err()
        {
            break;
        }
        if method == "session.resume" && root.join("v3_gateway_native_turn").exists() {
            // A turn typed in the Hermes terminal, with no CCCC submission: it
            // runs until the test releases it.
            let release = root.join("v3_gateway_native_turn_release");
            if !release.exists() {
                for (kind, payload) in [
                    ("message.start", json!({})),
                    (
                        "message.complete",
                        json!({"outcome":"completed","text":"native"}),
                    ),
                ] {
                    if kind == "message.complete" {
                        let deadline =
                            std::time::Instant::now() + std::time::Duration::from_secs(10);
                        while !release.exists() && std::time::Instant::now() < deadline {
                            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                        }
                    }
                    sequence += 1;
                    if emit(
                        &mut socket,
                        session,
                        sequence,
                        1,
                        "manual-admission",
                        kind,
                        payload,
                    )
                    .await
                    .is_err()
                    {
                        return;
                    }
                }
            }
        }
        let mut frames = Vec::new();
        if method == "prompt.submit" {
            frames.extend([
                (1, "manual-admission", "message.start", json!({})),
                (
                    1,
                    "manual-admission",
                    "message.delta",
                    json!({"text":"TERMINAL_ONLY"}),
                ),
            ]);
            if approvals {
                frames.push((
                    1,
                    "manual-admission",
                    "approval.request",
                    approval("manual-approval", 1),
                ));
            }
            frames.push((2, "fixture-admission", "message.start", json!({})));
            if approvals {
                frames.push((
                    2,
                    "fixture-admission",
                    "approval.request",
                    approval("fixture-approval", 2),
                ));
            } else {
                frames.push((
                    2,
                    "fixture-admission",
                    "message.complete",
                    json!({"outcome":"completed","text":"ok"}),
                ));
            }
        }
        if method == "approval.respond" && params["prompt_id"] == "fixture-approval" {
            frames.push((
                2,
                "fixture-admission",
                "message.complete",
                json!({"outcome":"completed","text":"ok"}),
            ));
        }
        for (execution, admission, kind, payload) in frames {
            sequence += 1;
            if emit(
                &mut socket,
                session,
                sequence,
                execution,
                admission,
                kind,
                payload,
            )
            .await
            .is_err()
            {
                return;
            }
        }
    }
}

fn pending(root: &Path, session: &str) -> Vec<Value> {
    let Ok(prompt) = cccc_core::fs::read_json::<Value>(&root.join("v3_gateway_prompt.json")) else {
        return Vec::new();
    };
    vec![
        json!({"ref":{"session_id":session, "profile_id":"fixture-profile"},
        "input_id":prompt["submission_id"], "admission_id":"fixture-admission", "status":"queued"}),
    ]
}

fn approval(id: &str, execution: u64) -> Value {
    json!({"prompt_id":id,"execution_generation":execution,"choices":["once","deny"],"description":"Fixture action"})
}

async fn emit(
    socket: &mut WebSocketStream<TcpStream>,
    session: &str,
    sequence: u64,
    execution: u64,
    admission: &str,
    kind: &str,
    payload: Value,
) -> Result<(), tokio_tungstenite::tungstenite::Error> {
    let event = json!({"jsonrpc":"2.0","method":"event","params":{
        "session_id":session,"authority_epoch":1,"replay_epoch":"fixture-replay","seq":sequence,
        "admission_id":admission,"execution_generation":execution,"type":kind,"payload":payload,
    }});
    socket.send(Message::Text(event.to_string().into())).await
}
