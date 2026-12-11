use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, header::SEC_WEBSOCKET_PROTOCOL};
use tokio_tungstenite::tungstenite::protocol::{Message, WebSocketConfig};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const PROTOCOL: &str = "hermes-gateway-v1";
const TICKET_PREFIX: &str = "hermes-gateway-ticket.";
const ATTACH_TIMEOUT: Duration = Duration::from_secs(8);
const RPC_TIMEOUT: Duration = Duration::from_secs(15);
const FRAME_LIMIT: usize = 8 * 1024 * 1024;
const EVENTS_DURING_REQUEST: usize = 1024;
const GATEWAY_UPGRADE_HINT: &str = "Hermes Agent with Gateway support is required for shared sessions. If you are on a version older than 1.0.2, run `hermes update`. An ordinary member can also use ACP mode without a terminal.";

pub(in crate::ops::codex_voice_analyst) struct Launch {
    pub(in crate::ops::codex_voice_analyst) executable: String,
    pub(in crate::ops::codex_voice_analyst) profile: Option<String>,
    pub(in crate::ops::codex_voice_analyst) workspace: PathBuf,
    pub(in crate::ops::codex_voice_analyst) environment: BTreeMap<String, String>,
    pub(in crate::ops::codex_voice_analyst) editor: Value,
    pub(in crate::ops::codex_voice_analyst) allow_once: bool,
    pub(in crate::ops::codex_voice_analyst) private_values: Vec<String>,
}

#[derive(Deserialize)]
struct AttachReply {
    url: String,
    protocols: Vec<String>,
    endpoint: Authority,
}

#[derive(Deserialize, PartialEq, Eq)]
pub(super) struct Authority {
    pub(super) profile_id: String,
    pub(super) instance_id: String,
    pub(super) authority_epoch: u64,
}

pub(super) struct Connection {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    request_id: u64,
    events: VecDeque<Value>,
    session_id: String,
    pub(super) authority: Authority,
}

impl Connection {
    pub(super) async fn attach(
        launch: &Launch,
        session_id: &str,
        expected_profile: Option<&str>,
    ) -> io::Result<(Self, Value)> {
        let mut command = cccc_runtime::background_tokio_command(&launch.executable);
        if let Some(profile) = &launch.profile {
            command.args(["--profile", profile]);
        }
        // ACP has initialized this profile. Discovery obtains a fresh ticket
        // from the shared owner and leaves its lifecycle with Hermes.
        command
            .args(["gateway", "attach", "--json", "--timeout", "5"])
            .current_dir(&launch.workspace)
            .envs(&launch.environment)
            .kill_on_drop(true);
        let output = tokio::time::timeout(ATTACH_TIMEOUT, command.output())
            .await
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Hermes Gateway discovery timed out",
                )
            })??;
        if !output.status.success() {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                format!("Hermes Gateway discovery failed for this profile. {GATEWAY_UPGRADE_HINT}"),
            ));
        }
        let reply: AttachReply = serde_json::from_slice(&output.stdout)
            .map_err(|_| invalid("Hermes Gateway returned an invalid attachment"))?;
        if reply.endpoint.profile_id.is_empty()
            || expected_profile.is_some_and(|profile| profile != reply.endpoint.profile_id)
        {
            return Err(invalid(
                "Hermes Gateway attachment returned a different profile",
            ));
        }
        let url = local_gateway_url(&reply.url)?;
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| invalid("Hermes Gateway returned an invalid attachment URL"))?;
        request
            .headers_mut()
            .insert(SEC_WEBSOCKET_PROTOCOL, ticket_header(&reply.protocols)?);
        let config = WebSocketConfig::default()
            .max_frame_size(Some(FRAME_LIMIT))
            .max_message_size(Some(FRAME_LIMIT));
        let (socket, response) = tokio::time::timeout(
            ATTACH_TIMEOUT,
            tokio_tungstenite::connect_async_with_config(request, Some(config), false),
        )
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "Hermes Gateway attachment timed out",
            )
        })?
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "Hermes Gateway attachment failed",
            )
        })?;
        if response
            .headers()
            .get(SEC_WEBSOCKET_PROTOCOL)
            .and_then(|header| header.to_str().ok())
            != Some(PROTOCOL)
        {
            return Err(invalid("Hermes Gateway selected an unsupported protocol"));
        }
        let mut connection = Self {
            socket,
            request_id: 0,
            events: VecDeque::new(),
            session_id: session_id.to_owned(),
            authority: reply.endpoint,
        };
        let description = connection.call("runtime.describe", json!({})).await?;
        let connected_authority: Authority = serde_json::from_value(description.clone())
            .map_err(|_| invalid("Hermes Gateway returned an invalid authority"))?;
        if connected_authority != connection.authority {
            return Err(invalid(
                "Hermes Gateway did not confirm the advertised owner",
            ));
        }
        if !supports_controls(&description) {
            return Err(invalid(&format!(
                "Hermes Gateway is missing required controls. {GATEWAY_UPGRADE_HINT}"
            )));
        }
        let snapshot = connection
            .call(
                "session.resume",
                json!({
                    "session_id":session_id,
                    "omit_messages":true,
                    "editor":launch.editor,
                }),
            )
            .await?;
        verified_snapshot(
            &snapshot,
            session_id,
            &launch.workspace,
            &connection.authority,
        )?;
        Ok((connection, snapshot))
    }

    pub(super) async fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.request_id += 1;
        let id = self.request_id;
        tokio::time::timeout(RPC_TIMEOUT, async {
            self.socket
                .send(Message::Text(
                    json!({
                        "jsonrpc":"2.0", "id":id, "method":method, "params":params,
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .map_err(|_| disconnected())?;
            loop {
                let frame = self.read_frame().await?;
                if frame.get("id").and_then(Value::as_u64) == Some(id)
                    && frame.get("method").is_none()
                {
                    return response_result(method, frame);
                }
                if let Some(event) = self.session_event(frame) {
                    if self.events.len() >= EVENTS_DURING_REQUEST {
                        return Err(invalid(
                            "Hermes Gateway sent too many events during one request",
                        ));
                    }
                    self.events.push_back(event);
                }
            }
        })
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                format!("Hermes Gateway {method} timed out"),
            )
        })?
    }

    pub(super) async fn next_event(&mut self) -> io::Result<Value> {
        if let Some(event) = self.events.pop_front() {
            return Ok(event);
        }
        loop {
            let frame = self.read_frame().await?;
            if let Some(event) = self.session_event(frame) {
                return Ok(event);
            }
        }
    }

    fn session_event(&self, mut frame: Value) -> Option<Value> {
        let event = frame.get_mut("params")?;
        if event["session_id"] != self.session_id {
            return None;
        }
        (frame["method"] == "event").then(|| frame["params"].take())
    }

    async fn read_frame(&mut self) -> io::Result<Value> {
        loop {
            match self.socket.next().await {
                Some(Ok(Message::Text(text))) => {
                    return serde_json::from_str(&text)
                        .map_err(|_| invalid("Hermes Gateway returned an invalid JSON frame"));
                }
                Some(Ok(Message::Ping(_))) => {
                    self.socket.flush().await.map_err(|_| disconnected())?
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return Err(disconnected()),
                _ => {}
            }
        }
    }
}

fn local_gateway_url(value: &str) -> io::Result<url::Url> {
    let url =
        url::Url::parse(value).map_err(|_| invalid("Hermes Gateway returned an invalid URL"))?;
    let loopback = match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        _ => false,
    };
    if !loopback
        || url.scheme() != "ws"
        || url.path() != "/api/ws"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid(
            "Hermes Gateway did not advertise a local attachment",
        ));
    }
    Ok(url)
}

fn ticket_header(protocols: &[String]) -> io::Result<HeaderValue> {
    let [protocol, ticket] = protocols else {
        return Err(invalid("Hermes Gateway returned an invalid ticket"));
    };
    if protocol != PROTOCOL
        || !ticket.strip_prefix(TICKET_PREFIX).is_some_and(|ticket| {
            !ticket.is_empty()
                && ticket.len() <= 512
                && ticket
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
    {
        return Err(invalid("Hermes Gateway returned an invalid ticket"));
    }
    let mut header = HeaderValue::from_str(&format!("{PROTOCOL}, {ticket}"))
        .map_err(|_| invalid("Hermes Gateway returned an invalid ticket"))?;
    header.set_sensitive(true);
    Ok(header)
}

fn supports_controls(description: &Value) -> bool {
    description["capabilities"]
        .as_array()
        .is_some_and(|capabilities| {
            [
                "durable-admission-v1",
                "event-replay-v1",
                "acp-editor-policy-v1",
                "acp-session-mcp-v1",
            ]
            .into_iter()
            .all(|required| capabilities.iter().any(|value| value == required))
        })
}

fn verified_snapshot(
    snapshot: &Value,
    session: &str,
    workspace: &Path,
    authority: &Authority,
) -> io::Result<()> {
    if snapshot["session_id"] != session
        || snapshot["authority_epoch"].as_u64() != Some(authority.authority_epoch)
        || !snapshot["info"]["cwd"]
            .as_str()
            .is_some_and(|cwd| super::super::launch::names_workspace(cwd, workspace))
    {
        return Err(invalid(
            "Hermes Gateway did not resume the requested session and workspace",
        ));
    }
    Ok(())
}

fn response_result(method: &str, mut response: Value) -> io::Result<Value> {
    if let Some(error) = response.get("error") {
        let code = error["code"].as_i64();
        let kind = match error["message"].as_str() {
            Some("not_found" | "stale_generation") => io::ErrorKind::NotFound,
            Some("permission_denied") => io::ErrorKind::PermissionDenied,
            _ => io::ErrorKind::Other,
        };
        return Err(io::Error::new(
            kind,
            match code {
                Some(code) => format!("Hermes Gateway refused {method} (code {code})"),
                None => format!("Hermes Gateway refused {method}"),
            },
        ));
    }
    response
        .get_mut("result")
        .map(Value::take)
        .ok_or_else(|| invalid("Hermes Gateway reply has no result"))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn disconnected() -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "Hermes Gateway connection closed",
    )
}
