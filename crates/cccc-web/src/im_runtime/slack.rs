use super::commands::with_bot_mention;
use super::slack_outbound::SlackOutbound;
use super::{
    InboundDecision, InboundMetadata, dispatch_inbound_with, inbound_decision_for_thread,
    is_outbound_or_stream, resolve_config_credential, spawn_outbound_matching,
};
use cccc_client::DaemonClient;
use cccc_core::HomeLayout;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::error::Error as StdError;
use std::fmt;
use std::fmt::Write as _;
use std::future::Future;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

const PLATFORM: &str = "slack";
const API: &str = "https://slack.com/api";
const STARTUP_RETRY_DELAYS: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const SILENCE_TIMEOUT: Duration = Duration::from_secs(30);

struct SlackSocketContext {
    home: HomeLayout,
    daemon: DaemonClient,
    group_id: String,
    http: reqwest::Client,
    app_token: String,
    bot_token: String,
    bot_user_id: String,
}

#[derive(Debug)]
enum SlackCallError {
    Transport(String),
    Api(String),
}

impl SlackCallError {
    fn is_transient(&self) -> bool {
        matches!(self, Self::Transport(_))
    }
}

impl fmt::Display for SlackCallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(error) | Self::Api(error) => formatter.write_str(error),
        }
    }
}

fn error_chain(error: &(dyn StdError + 'static)) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(error) = source {
        let _ = write!(message, ": {error}");
        source = error.source();
    }
    message
}

pub(super) async fn start(
    home: HomeLayout,
    daemon: DaemonClient,
    group_id: &str,
    config: &Map<String, Value>,
    ledger_events: crate::ledger_event_hub::LedgerEventHub,
) -> Result<Vec<JoinHandle<()>>, String> {
    let bot_token = resolve_config_credential(config, "bot_token", "bot_token_env")?;
    let app_token = resolve_config_credential(config, "app_token", "app_token_env")?;
    let (http, auth) = authenticate_http_client(&bot_token)
        .await
        .map_err(|error| format!("Slack credential verification failed: {error}"))?;
    let bot_user_id = auth
        .get("user_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "Slack credential verification response has no user_id".to_owned())?;
    let initial_endpoint =
        retry_transient(&STARTUP_RETRY_DELAYS, || open_socket_url(&http, &app_token))
            .await
            .map_err(|error| format!("Slack app token verification failed: {error}"))?;

    let socket_context = SlackSocketContext {
        home: home.clone(),
        daemon,
        group_id: group_id.to_owned(),
        http: http.clone(),
        app_token,
        bot_token: bot_token.clone(),
        bot_user_id,
    };
    let connection = tokio::spawn(async move {
        socket_loop(socket_context, initial_endpoint).await;
    });
    let outbound_sender =
        SlackOutbound::new(home.clone(), group_id, http.clone(), bot_token.clone());
    let outbound = spawn_outbound_matching(
        home,
        group_id.to_owned(),
        PLATFORM,
        ledger_events,
        outbound_sender,
        is_outbound_or_stream,
        |sender, targets, event| async move {
            sender.send(&targets, &event).await;
        },
    );
    Ok(vec![connection, outbound])
}

async fn authenticate_http_client(
    bot_token: &str,
) -> Result<(reqwest::Client, Value), SlackCallError> {
    let http = reqwest::Client::new();
    let auth = retry_transient(&STARTUP_RETRY_DELAYS, || {
        slack_call(&http, bot_token, "auth.test", json!({}))
    })
    .await?;
    Ok((http, auth))
}

async fn socket_loop(context: SlackSocketContext, initial_endpoint: String) {
    let SlackSocketContext {
        home,
        daemon,
        group_id,
        http,
        app_token,
        bot_token,
        bot_user_id,
    } = context;
    let mut initial_endpoint = Some(initial_endpoint);
    let mut seen = VecDeque::new();
    loop {
        let connected = tokio::time::timeout(CONNECT_TIMEOUT, async {
            let endpoint = match initial_endpoint.take() {
                Some(endpoint) => endpoint,
                None => open_socket_url(&http, &app_token)
                    .await
                    .map_err(|error| error.to_string())?,
            };
            tokio_tungstenite::connect_async(endpoint)
                .await
                .map(|(socket, _)| socket)
                .map_err(|error| error.to_string())
        })
        .await
        .unwrap_or_else(|_| Err("timed out".into()));
        let mut socket = match connected {
            Ok(socket) => socket,
            Err(error) => {
                tracing::warn!(%error, "failed to connect Slack Socket Mode");
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        while let Some(frame) = next_frame(&mut socket).await {
            let Message::Text(raw) = frame else { continue };
            let Ok(envelope) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            if let Some(envelope_id) = envelope.get("envelope_id").and_then(Value::as_str) {
                let _ = socket
                    .send(Message::Text(
                        json!({"envelope_id":envelope_id}).to_string().into(),
                    ))
                    .await;
            }
            let event = &envelope["payload"]["event"];
            if event.get("bot_id").is_some() {
                continue;
            }
            let chat_id = event.get("channel").and_then(Value::as_str).unwrap_or("");
            let sender = event.get("user").and_then(Value::as_str).unwrap_or("user");
            let thread_id = event
                .get("thread_ts")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            let raw_text = event
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let has_files = super::slack_inbound::has_files(event);
            let mentioned = raw_text.contains(&format!("<@{bot_user_id}>"));
            let text = unescape_text(strip_leading_bot_mentions(raw_text, &bot_user_id));
            let text = text.as_str();
            if !accepts_slack_message(is_private_channel(event, chat_id), mentioned, text) {
                continue;
            }
            if chat_id.is_empty() || (text.is_empty() && !has_files) {
                continue;
            }
            // A mention in a channel arrives as `message` and again as `app_mention`. `ts`
            // identifies the message in both.
            if let Some(ts) = event.get("ts").and_then(Value::as_str) {
                let message = format!("{chat_id}:{ts}");
                if seen.contains(&message) {
                    continue;
                }
                seen.push_back(message);
                if seen.len() > 1_000 {
                    seen.pop_front();
                }
            }
            let decision_text = if text.is_empty() {
                "[attachment]"
            } else {
                text
            };
            let decision = inbound_decision_for_thread(
                &home,
                &group_id,
                PLATFORM,
                chat_id,
                thread_id,
                decision_text,
            )
            .await;
            let is_command_reply = matches!(decision, InboundDecision::Reply(_));
            let mut incoming = decision
                .receive(
                    text,
                    super::slack_inbound::materialize_files(
                        &home, &group_id, &http, &bot_token, event, text,
                    ),
                )
                .await;
            if let Some(attachments) = incoming.forward
                && let Err(error) = dispatch_inbound_with(
                    &daemon,
                    &group_id,
                    PLATFORM,
                    chat_id,
                    sender,
                    text,
                    InboundMetadata {
                        message_id: super::slack_inbound::message_id(event),
                        thread_id: thread_id.to_owned(),
                        attachments,
                        quote: String::new(),
                    },
                )
                .await
            {
                tracing::warn!(%error, "failed to dispatch Slack IM message");
                incoming.reply = error.notice(text);
            }
            if let Some(body) = incoming.reply {
                let reply = command_reply(chat_id, thread_id, &body, &bot_user_id);
                let post = slack_call(&http, &bot_token, "chat.postMessage", reply);
                if is_command_reply {
                    if let Err(error) = post.await {
                        tracing::warn!(%error, "failed to send Slack command reply");
                    }
                } else {
                    super::inbound_attachments::notify("slack", post).await;
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// The next frame, or `None` once the connection is closed or dead. After a laptop sleeps or
/// changes networks, the other end can be gone without a close, and silence is the only sign.
/// Slack's own client also gives up after 30 seconds without a ping.
async fn next_frame<S, E>(socket: &mut S) -> Option<Message>
where
    S: futures_util::Stream<Item = Result<Message, E>> + Unpin,
{
    tokio::time::timeout(SILENCE_TIMEOUT, socket.next())
        .await
        .ok()??
        .ok()
}

fn command_reply(chat_id: &str, thread_id: &str, text: &str, bot_user_id: &str) -> Value {
    let text = super::slack_text::escape(text);
    let text = with_bot_mention(&text, &format!("<@{bot_user_id}>"));
    let mut reply = json!({"channel":chat_id,"text":text});
    if !thread_id.is_empty() {
        reply["thread_ts"] = json!(thread_id);
    }
    reply
}

fn is_private_channel(event: &Value, chat_id: &str) -> bool {
    matches!(
        event.get("channel_type").and_then(Value::as_str),
        Some("im" | "mpim")
    ) || chat_id.starts_with('D')
}

fn strip_leading_bot_mentions<'a>(raw: &'a str, bot_user_id: &str) -> &'a str {
    let mention = format!("<@{bot_user_id}>");
    let mut text = raw.trim();
    while let Some(remainder) = text.strip_prefix(&mention) {
        text = remainder.trim_start();
    }
    text
}

/// Slack sends `&`, `<` and `>` typed by the user as `&amp;`, `&lt;` and `&gt;`, and no other
/// entities. `&amp;` goes last so that text typed as `&lt;` stays as typed.
fn unescape_text(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn accepts_slack_message(is_private: bool, mentioned: bool, text: &str) -> bool {
    is_private || mentioned || super::commands::is_recognized_command(text)
}

async fn retry_transient<T, Operation, OperationFuture>(
    delays: &[Duration],
    mut operation: Operation,
) -> Result<T, SlackCallError>
where
    Operation: FnMut() -> OperationFuture,
    OperationFuture: Future<Output = Result<T, SlackCallError>>,
{
    for (attempt, delay) in delays.iter().enumerate() {
        match operation().await {
            Ok(value) => return Ok(value),
            Err(error) if error.is_transient() => {
                tracing::warn!(
                    %error,
                    attempt = attempt + 1,
                    retry_in_ms = delay.as_millis(),
                    "transient Slack startup request failed; retrying"
                );
                tokio::time::sleep(*delay).await;
            }
            Err(error) => return Err(error),
        }
    }
    operation().await
}

async fn open_socket_url(
    http: &reqwest::Client,
    app_token: &str,
) -> Result<String, SlackCallError> {
    slack_call(http, app_token, "apps.connections.open", json!({}))
        .await?
        .get("url")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| SlackCallError::Api("Slack Socket Mode response has no url".into()))
}

async fn slack_call(
    http: &reqwest::Client,
    token: &str,
    method: &str,
    body: Value,
) -> Result<Value, SlackCallError> {
    let response = http
        .post(format!("{API}/{method}"))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|error| SlackCallError::Transport(error_chain(&error)))?;
    let status = response.status();
    let value: Value = response
        .json()
        .await
        .map_err(|error| SlackCallError::Transport(error_chain(&error)))?;
    if status.is_success() && value.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(value)
    } else {
        Err(SlackCallError::Api(
            value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Slack API request failed")
                .to_owned(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn transport_error() -> SlackCallError {
        SlackCallError::Transport("connection reset".into())
    }

    #[tokio::test(start_paused = true)]
    async fn pings_keep_a_connection_and_silence_ends_it() {
        let pings = futures_util::stream::iter(0..3).then(|_| async {
            tokio::time::sleep(Duration::from_secs(20)).await;
            Ok::<_, std::io::Error>(Message::Ping(Vec::new().into()))
        });
        let mut socket = Box::pin(pings.chain(futures_util::stream::pending()));
        for _ in 0..3 {
            assert!(next_frame(&mut socket).await.is_some());
        }
        let silent = tokio::time::Instant::now();
        assert!(next_frame(&mut socket).await.is_none());
        assert_eq!(silent.elapsed(), SILENCE_TIMEOUT);
    }

    #[tokio::test]
    async fn retries_transient_startup_failures_until_success() {
        let attempts = AtomicUsize::new(0);
        let result = retry_transient(&[Duration::ZERO, Duration::ZERO], || async {
            if attempts.fetch_add(1, Ordering::SeqCst) < 2 {
                Err(transport_error())
            } else {
                Ok("connected")
            }
        })
        .await;

        assert_eq!(result.expect("eventual success"), "connected");
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn does_not_retry_slack_api_errors() {
        let attempts = AtomicUsize::new(0);
        let result = retry_transient(&[Duration::ZERO], || async {
            attempts.fetch_add(1, Ordering::SeqCst);
            Err::<(), _>(SlackCallError::Api("invalid_auth".into()))
        })
        .await;

        assert!(matches!(result, Err(SlackCallError::Api(_))));
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn returns_last_error_after_transient_retries_are_exhausted() {
        let attempts = AtomicUsize::new(0);
        let result = retry_transient(&[Duration::ZERO, Duration::ZERO], || async {
            attempts.fetch_add(1, Ordering::SeqCst);
            Err::<(), _>(transport_error())
        })
        .await;

        assert!(matches!(result, Err(SlackCallError::Transport(_))));
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn strips_repeated_leading_bot_mentions_before_command_parsing() {
        assert_eq!(
            strip_leading_bot_mentions("  <@U123> <@U123> /subscribe  ", "U123"),
            "/subscribe"
        );
    }

    #[test]
    fn keeps_non_leading_mentions_in_message_text() {
        assert_eq!(
            strip_leading_bot_mentions("hello <@U123>", "U123"),
            "hello <@U123>"
        );
    }

    /// Sends the events through the socket and returns the first requests that reach the daemon.
    async fn forwarded(
        chat_id: &str,
        events: Vec<Value>,
        count: usize,
    ) -> Vec<cccc_contracts::DaemonRequest> {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let store = cccc_core::GroupStore::new(home.clone()).expect("store");
        let group = store.create("slack", "").expect("group");
        cccc_core::im_state::update(&store, &group.group_id, |state| {
            state["authorized"] = json!([{"platform":"slack","chat_id":chat_id}]);
            state["subscribers"] = state["authorized"].clone();
            Ok(())
        })
        .expect("authorize");
        let daemon = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("daemon listener");
        let address = cccc_contracts::DaemonAddress {
            v: 1,
            transport: cccc_contracts::Transport::Tcp,
            path: String::new(),
            host: "127.0.0.1".into(),
            port: daemon.local_addr().expect("address").port(),
            pid: std::process::id(),
            version: "test".into(),
            source_id: String::new(),
            ts: "test".into(),
        };
        std::fs::write(
            home.daemon_dir().join("ccccd.addr.json"),
            serde_json::to_vec(&address).expect("address JSON"),
        )
        .expect("address file");
        let slack = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("Slack listener");
        let endpoint = format!("ws://{}", slack.local_addr().expect("address"));
        let context = SlackSocketContext {
            home: home.clone(),
            daemon: DaemonClient::new(home),
            group_id: group.group_id,
            http: reqwest::Client::new(),
            app_token: "app".into(),
            bot_token: "bot".into(),
            bot_user_id: "UBOT".into(),
        };
        let connection = tokio::spawn(socket_loop(context, endpoint));

        let requests = tokio::time::timeout(Duration::from_secs(10), async {
            let (stream, _) = slack.accept().await.expect("Slack connection");
            let mut socket = tokio_tungstenite::accept_async(stream)
                .await
                .expect("handshake");
            for event in events {
                let envelope = json!({"envelope_id":"E1","payload":{"event":event}});
                socket
                    .send(Message::Text(envelope.to_string().into()))
                    .await
                    .expect("envelope");
            }
            let mut requests = Vec::new();
            while requests.len() < count {
                let (stream, _) = daemon.accept().await.expect("daemon connection");
                let mut line = String::new();
                BufReader::new(stream)
                    .read_line(&mut line)
                    .await
                    .expect("request");
                requests.push(serde_json::from_str(&line).expect("request JSON"));
            }
            requests
        })
        .await
        .expect("messages forwarded");
        connection.abort();
        requests
    }

    #[tokio::test]
    async fn external_file_retry_targets_the_original_thread_and_bot() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let http = reqwest::Client::new();
        let event = json!({"files":[{"mode":"external"}]});
        let incoming = InboundDecision::Forward
            .receive(
                "/send @reader review",
                super::super::slack_inbound::materialize_files(
                    &home,
                    "g_test",
                    &http,
                    "test",
                    &event,
                    "/send @reader review",
                ),
            )
            .await;
        let mut text = String::from("review");
        incoming.forward.expect("request").append_markers(&mut text);
        assert_eq!(
            text,
            "review\n[attachment not received: hosted outside Slack]"
        );
        let reply = command_reply("C1", "1.1", &incoming.reply.expect("notice"), "UBOT");
        assert_eq!(
            reply,
            json!({"channel":"C1","thread_ts":"1.1","text":"CCCC can't download files hosted outside Slack. To send the file itself, upload it to Slack. When you resend, use <@UBOT> /send with the same name and a short note."})
        );
    }

    #[tokio::test]
    async fn forwards_ampersands_and_angle_brackets_as_typed() {
        let event = json!({
            "type":"message","channel":"D123","channel_type":"im","user":"U1","ts":"1.1",
            "text":"<@UBOT> if a &lt; b &amp;&amp; c &gt; d, print &amp;lt;"
        });
        let requests = forwarded("D123", vec![event], 1).await;
        assert_eq!(requests[0].op, "send");
        assert_eq!(requests[0].args["text"], "if a < b && c > d, print &lt;");
    }

    #[tokio::test]
    async fn a_mention_delivered_as_two_events_is_handled_once() {
        // https://docs.slack.dev/reference/events/message.channels
        // https://docs.slack.dev/reference/events/app_mention
        let message = |ts: &str, text: &str| {
            json!({
                "type":"message","channel":"C123ABC456","user":"U123ABC456","text":text,"ts":ts,
                "event_ts":ts,"channel_type":"channel","client_msg_id":format!("id-{ts}")
            })
        };
        let mention = |text: &str| {
            json!({
                "type":"app_mention","user":"U123ABC456","text":text,"ts":"1515449522.000016",
                "channel":"C123ABC456","event_ts":"1515449522000016"
            })
        };
        let events = vec![
            // Nothing to forward yet, so this one must not use up the message.
            mention("<@UBOT>"),
            message("1515449522.000016", "<@UBOT> one"),
            mention("<@UBOT> one"),
            message("1515449522.000017", "<@UBOT> two"),
        ];
        let requests = forwarded("C123ABC456", events, 2).await;
        let texts: Vec<_> = requests.iter().map(|sent| &sent.args["text"]).collect();
        assert_eq!(texts, ["one", "two"]);
    }

    #[tokio::test]
    async fn command_replies_repeat_what_was_typed() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = cccc_core::GroupStore::new(home.clone()).expect("store");
        let group = store.create("slack", "").expect("group").group_id;
        let typed = "/tool&lt;https://example.org|label&gt;&amp;lt;";
        let InboundDecision::Reply(body) = inbound_decision_for_thread(
            &home,
            &group,
            PLATFORM,
            "C1",
            "1.1",
            &unescape_text(typed),
        )
        .await
        else {
            panic!("expected a reply");
        };
        let reply = command_reply("C1", "1.1", &body, "UBOT");
        let text = reply["text"].as_str().expect("text");
        assert_eq!(
            text.lines().next(),
            Some(format!("Unknown command: {typed}").as_str())
        );
        assert!(text.contains("<@UBOT> /send &lt;message&gt;"));
        assert_eq!(reply["thread_ts"], "1.1");
    }

    #[test]
    fn detects_private_slack_conversations() {
        assert!(is_private_channel(&json!({"channel_type":"im"}), "C123"));
        assert!(is_private_channel(&json!({}), "D123"));
        assert!(!is_private_channel(
            &json!({"channel_type":"channel"}),
            "C123"
        ));
    }

    #[test]
    fn channel_commands_do_not_require_a_bot_mention() {
        assert!(accepts_slack_message(false, false, "/subscribe"));
        assert!(!accepts_slack_message(false, false, "/weather"));
        assert!(!accepts_slack_message(false, false, "ordinary text"));
        assert!(accepts_slack_message(false, true, "ordinary text"));
        assert!(accepts_slack_message(true, false, "ordinary text"));
    }
}
