//! WebSocket bridge for a daemon-owned terminal that only this instance's
//! administrator may use: the resident Secretary's and each Group's own.
use axum::extract::ws::{Message, WebSocket};
use cccc_contracts::DaemonRequest;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::terminal_ws_bootstrap::{SNAPSHOT_V1, read_snapshot, snapshot_bootstrap};
use super::terminal_ws_flow::{OutputFlow, output_ack_cursor};
use super::terminal_ws_protocol::{asks_state, daemon_call, frame, send_output_frame};
use crate::{AppState, auth::Principal};

const PAGE_BYTES: usize = 64 * 1024;

#[derive(Deserialize)]
pub(super) struct AttachQuery {
    generation: String,
    mode: Option<String>,
    #[serde(default)]
    takeover: bool,
    since: Option<u64>,
    bootstrap: Option<String>,
    output_flow: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
}

/// The daemon operations behind one administrator terminal.
pub(super) struct AdminTerminal {
    pub(super) attach_op: &'static str,
    pub(super) attachment_status_op: &'static str,
    pub(super) resize_op: &'static str,
    /// Arguments every call carries besides the generation, such as `by` and the Group.
    pub(super) target: Map<String, Value>,
    pub(super) denied: &'static str,
    /// Send each input frame with its length, so the daemon writes one key or
    /// one paste whole instead of whatever a stream read returns.
    pub(super) framed_input: bool,
}

impl AdminTerminal {
    fn args(&self, generation: &str, extra: Value) -> Value {
        let mut args = self.target.clone();
        args.insert("generation".into(), json!(generation));
        if let Value::Object(extra) = extra {
            args.extend(extra);
        }
        Value::Object(args)
    }

    /// Whether this attachment may write, and the Group terminal's
    /// collaboration state when the daemon reports one (the Secretary's has none).
    async fn attachment_state(
        &self,
        state: &AppState,
        generation: &str,
        attachment_id: u64,
    ) -> (bool, Option<Value>) {
        let response = daemon_call(
            state,
            self.attachment_status_op,
            self.args(generation, json!({"attachment_id":attachment_id})),
        )
        .await;
        match response {
            Some(response) if response.ok => (
                response.result["terminal_writable"] == true,
                response
                    .result
                    .get("collaboration")
                    .filter(|value| value.is_object())
                    .cloned(),
            ),
            _ => (false, None),
        }
    }

    async fn writable(&self, state: &AppState, generation: &str, attachment_id: u64) -> bool {
        self.attachment_state(state, generation, attachment_id)
            .await
            .0
    }
}

pub(super) async fn error(socket: &mut WebSocket, code: &str, message: &str) {
    let _ = socket
        .send(Message::Text(
            json!({"ok":false,"error":{"code":code,"message":message}})
                .to_string()
                .into(),
        ))
        .await;
    let _ = socket.send(Message::Close(None)).await;
}

/// The state frame: writability, plus the last collaboration state known, so a
/// failed check never makes the page forget who is invited.
async fn send_writable(
    socket: &mut WebSocket,
    writable: bool,
    collaboration: Option<&Value>,
) -> bool {
    let mut state = json!({"terminal_writable":writable});
    if let Some(collaboration) = collaboration {
        state["collaboration"] = collaboration.clone();
    }
    let state = state.to_string();
    socket
        .send(Message::Binary(frame(b'6', state.as_bytes()).into()))
        .await
        .is_ok()
}

pub(super) async fn serve(
    mut socket: WebSocket,
    state: AppState,
    query: AttachQuery,
    principal: Principal,
    terminal: AdminTerminal,
) {
    if state.web_mode.is_read_only() || !principal.current_admin(&state.home).unwrap_or(false) {
        error(&mut socket, "permission_denied", terminal.denied).await;
        return;
    }
    let mut args = terminal.args(
        &query.generation,
        json!({"mode":query.mode, "takeover":query.takeover}),
    );
    if let Some(since) = query.since {
        args["since"] = json!(since);
    }
    if query.bootstrap.as_deref() == Some(SNAPSHOT_V1) {
        args["bootstrap"] = json!(SNAPSHOT_V1);
    }
    if let Some(cols) = query.cols {
        args["cols"] = json!(cols);
    }
    if let Some(rows) = query.rows {
        args["rows"] = json!(rows);
    }
    let request = DaemonRequest {
        v: 1,
        op: terminal.attach_op.into(),
        args: args.as_object().expect("terminal args").clone(),
    };
    let (response, mut stream) = match state.client.upgrade(&request).await {
        Ok(value) => value,
        Err(_) => {
            error(
                &mut socket,
                "daemon_unavailable",
                "Terminal service is unavailable.",
            )
            .await;
            return;
        }
    };
    if !response.ok {
        if let Some(failure) = response.error {
            error(&mut socket, &failure.code, &failure.message).await;
        }
        return;
    }
    if !principal.current_admin(&state.home).unwrap_or(false) {
        return;
    }
    let mut result = json!(response.result);
    let Some(attachment_id) = result["attachment_id"].as_u64() else {
        return;
    };
    let mut writable = result["terminal_writable"].as_bool().unwrap_or(false);
    result["terminal_state_query"] = json!(true);
    // Sent on the first check that reports it, then whenever it changes.
    let mut collaboration: Option<Value> = None;
    let mut flow = OutputFlow::new(query.output_flow.as_deref());
    if let Some(protocol) = flow.protocol() {
        result["output_flow_control"] =
            json!({"protocol":protocol,"window_bytes":flow.window_bytes()});
    }
    let snapshot = match snapshot_bootstrap(&result) {
        Ok(value) => value,
        Err(reason) => {
            error(&mut socket, "invalid_terminal_snapshot", reason).await;
            return;
        }
    };
    if socket
        .send(Message::Binary(
            frame(b'3', result.to_string().as_bytes()).into(),
        ))
        .await
        .is_err()
    {
        return;
    }
    let mut cursor = result["replay_cursor"].as_u64().unwrap_or(0);
    if let Some(snapshot) = snapshot {
        let data = match read_snapshot(&mut stream, snapshot).await {
            Ok(data) => data,
            Err(_) => {
                error(
                    &mut socket,
                    "daemon_unavailable",
                    "Terminal snapshot was interrupted.",
                )
                .await;
                return;
            }
        };
        cursor = snapshot.cursor;
        if !send_output_frame(&mut socket, b'7', &data, cursor, &mut flow).await {
            return;
        }
    }
    let mut shutdown = state.shutdown.subscribe();
    let mut authorization = tokio::time::interval(std::time::Duration::from_secs(1));
    authorization.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut output = vec![0; PAGE_BYTES];
    loop {
        tokio::select! {
            biased;
            _ = shutdown.recv() => break,
            _ = authorization.tick() => {
                if !principal.current_admin(&state.home).unwrap_or(false) { break; }
                let (next, reported) = terminal.attachment_state(&state, &query.generation, attachment_id).await;
                let changed = reported.is_some() && reported != collaboration;
                if changed { collaboration = reported; }
                if next != writable || changed {
                    writable = next;
                    if !send_writable(&mut socket, writable, collaboration.as_ref()).await { break; }
                }
            }
            message = socket.recv() => {
                let Some(Ok(message)) = message else { break; };
                if !principal.current_admin(&state.home).unwrap_or(false) { break; }
                if let Some(cursor) = output_ack_cursor(&message) { flow.acknowledge(cursor); continue; }
                if asks_state(&message) {
                    if !send_writable(&mut socket, writable, collaboration.as_ref()).await { break; }
                    continue;
                }
                match terminal_input(&message) {
                    TerminalMessage::Input(payload) if writable => {
                        let written = if terminal.framed_input {
                            let Some(framed) = length_prefixed(payload) else { continue; };
                            stream.write_all(&framed).await
                        } else {
                            stream.write_all(payload).await
                        };
                        if written.is_err() || stream.flush().await.is_err() { break; }
                    }
                    TerminalMessage::Input(_) => {
                        let reply = json!({"type":"terminal.input_ack","ok":false,"error":{"code":"viewer_only","message":"Terminal control moved to another connection. Reconnect to control it."}});
                        if socket.send(Message::Binary(frame(b'4', reply.to_string().as_bytes()).into())).await.is_err() { break; }
                    }
                    TerminalMessage::Resize(cols, rows) if writable => {
                        let resize = terminal.args(&query.generation, json!({"attachment_id":attachment_id,"cols":cols,"rows":rows}));
                        if daemon_call(&state, terminal.resize_op, resize).await.is_some_and(|result| result.ok) { continue; }
                        // Control may have moved since the last check: keep the
                        // output as a viewer instead of closing this connection.
                        writable = terminal.writable(&state, &query.generation, attachment_id).await;
                        if writable || !send_writable(&mut socket, false, collaboration.as_ref()).await { break; }
                    }
                    TerminalMessage::Close => break,
                    _ => {},
                }
            }
            result = stream.read(&mut output), if flow.can_send(PAGE_BYTES) => {
                let Ok(bytes) = result else { error(&mut socket, "daemon_unavailable", "Terminal output was interrupted.").await; break; };
                if bytes == 0 { break; }
                cursor = cursor.saturating_add(bytes as u64);
                if !send_output_frame(&mut socket, b'1', &output[..bytes], cursor, &mut flow).await { break; }
            }
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}

/// A 4-byte big-endian length, then the input itself. Nothing to send for an
/// empty input, as for an unframed one.
fn length_prefixed(payload: &[u8]) -> Option<Vec<u8>> {
    let length = u32::try_from(payload.len())
        .ok()
        .filter(|length| *length > 0)?;
    let mut framed = Vec::with_capacity(4 + payload.len());
    framed.extend_from_slice(&length.to_be_bytes());
    framed.extend_from_slice(payload);
    Some(framed)
}

#[derive(Debug, PartialEq)]
enum TerminalMessage<'a> {
    Resize(u16, u16),
    Input(&'a [u8]),
    Close,
    Ignore,
}
fn terminal_input(message: &Message) -> TerminalMessage<'_> {
    let Message::Binary(data) = message else {
        return if matches!(message, Message::Close(_)) {
            TerminalMessage::Close
        } else {
            TerminalMessage::Ignore
        };
    };
    match data.split_first() {
        Some((b'0', payload)) => TerminalMessage::Input(payload),
        Some((b'2', payload)) => {
            let value: Value = serde_json::from_slice(payload).unwrap_or_default();
            match (value["cols"].as_u64(), value["rows"].as_u64()) {
                (Some(cols @ 10..=4096), Some(rows @ 2..=4096)) => {
                    TerminalMessage::Resize(cols as u16, rows as u16)
                }
                _ => TerminalMessage::Ignore,
            }
        }
        _ => TerminalMessage::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_preserves_native_input_and_bounds_resize() {
        assert_eq!(
            terminal_input(&Message::Binary(frame(b'0', b"new task\r").into())),
            TerminalMessage::Input(b"new task\r")
        );
        assert_eq!(
            terminal_input(&Message::Binary(
                frame(b'2', br#"{"cols":80,"rows":20}"#).into()
            )),
            TerminalMessage::Resize(80, 20)
        );
        for payload in [
            br#"{"cols":5000,"rows":20}"#.as_slice(),
            br#"{"cols":80,"rows":0}"#,
            br#"{"cols":80.5,"rows":20}"#,
            b"invalid",
        ] {
            assert_eq!(
                terminal_input(&Message::Binary(frame(b'2', payload).into())),
                TerminalMessage::Ignore
            );
        }
    }

    #[test]
    fn every_call_carries_the_target_and_generation() {
        let terminal = AdminTerminal {
            attach_op: "attach",
            attachment_status_op: "status",
            resize_op: "resize",
            target: crate::api::object(json!({"by":"user","group_id":"g_one"})),
            denied: "denied",
            framed_input: false,
        };
        assert_eq!(
            terminal.args("gen", json!({"attachment_id":7})),
            json!({"by":"user","group_id":"g_one","generation":"gen","attachment_id":7})
        );
    }

    #[test]
    fn framed_input_carries_its_length_and_skips_empty_input() {
        assert_eq!(
            length_prefixed("中\r".as_bytes()),
            Some(vec![0, 0, 0, 4, 0xe4, 0xb8, 0xad, b'\r'])
        );
        let paste = vec![b'x'; 20_012];
        let framed = length_prefixed(&paste).expect("framed paste");
        assert_eq!(framed[..4], 20_012_u32.to_be_bytes());
        assert_eq!(framed[4..], paste[..]);
        assert_eq!(length_prefixed(b""), None);
    }
}
