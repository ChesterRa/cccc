use super::inbound_attachments::ReceivedFiles;
use cccc_client::DaemonClient;
use cccc_contracts::DaemonRequest;
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
#[cfg(test)]
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AuthorizedChat {
    pub chat_id: String,
    pub thread_id: String,
    pub verbose: bool,
    /// Per-subscriber relay policy: which outbound events reach this chat.
    /// `to_user_only` < `mentions` < `all`.
    pub relay: RelayMode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RelayMode {
    /// Only messages explicitly addressed to the user (`to` contains
    /// user/@user/@all). The quietest subscription.
    ToUserOnly,
    /// User-addressed and broadcast (missing `to`) traffic — the default,
    /// matching the historical non-verbose behavior.
    #[default]
    Mentions,
    /// Every outbound event, including agent-to-agent traffic — equivalent
    /// to the legacy `verbose: true` flag.
    All,
}

impl RelayMode {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "mentions" => Some(Self::Mentions),
            "to_user_only" | "user_only" | "to-user-only" => Some(Self::ToUserOnly),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ToUserOnly => "to_user_only",
            Self::Mentions => "mentions",
            Self::All => "all",
        }
    }
}

pub(super) fn relay_mode(item: &Value) -> RelayMode {
    item.get("relay")
        .and_then(Value::as_str)
        .and_then(RelayMode::parse)
        .unwrap_or(if item["verbose"].as_bool() == Some(true) {
            RelayMode::All
        } else {
            RelayMode::Mentions
        })
}

pub(super) fn set_relay(item: &mut Value, mode: RelayMode) {
    item["relay"] = json!(mode.name());
    item["verbose"] = json!(mode == RelayMode::All);
}

pub(crate) fn set_chat_verbose(item: &mut Value, verbose: bool) {
    let current = relay_mode(item);
    let next = if verbose {
        RelayMode::All
    } else if current == RelayMode::All {
        RelayMode::Mentions
    } else {
        current
    };
    set_relay(item, next);
}

impl AuthorizedChat {
    pub(super) fn key(&self) -> String {
        target_key(&self.chat_id, &self.thread_id)
    }
}

pub(super) fn target_key(chat_id: &str, thread_id: &str) -> String {
    let thread_id = thread_id.trim();
    if thread_id.is_empty() || thread_id == "0" {
        chat_id.to_owned()
    } else {
        format!("{chat_id}:{thread_id}")
    }
}

pub(super) fn normalized_thread_id(value: Option<&Value>) -> String {
    let value = match value {
        Some(Value::String(value)) => value.trim().to_owned(),
        Some(Value::Number(value)) => value.to_string(),
        _ => String::new(),
    };
    if value == "0" { String::new() } else { value }
}

pub(super) fn thread_id_value(thread_id: &str) -> Value {
    let thread_id = thread_id.trim();
    if thread_id.is_empty() || thread_id == "0" {
        json!(0)
    } else {
        json!(thread_id)
    }
}

pub(super) fn authorized_chats(
    home: &HomeLayout,
    group_id: &str,
    platform: &str,
) -> Vec<AuthorizedChat> {
    GroupStore::new(home.clone())
        .map(|store| authorized_chats_from_store(&store, group_id, platform))
        .unwrap_or_default()
}

pub(super) fn authorized_chats_from_store(
    store: &GroupStore,
    group_id: &str,
    platform: &str,
) -> Vec<AuthorizedChat> {
    let Ok(value) = cccc_core::im_state::load(store, group_id) else {
        return Vec::new();
    };
    let mut authorized = HashMap::new();
    collect_active_chats(value.get("authorized"), platform, &mut authorized);
    let mut subscribers = HashMap::new();
    collect_active_chats(value.get("subscribers"), platform, &mut subscribers);
    subscribers.retain(|key, entry| {
        let Some(authorized_entry) = authorized.get(key) else {
            return false;
        };
        // The subscriber's own settings win; the authorized entry fills gaps.
        entry.verbose |= authorized_entry.verbose;
        entry.relay = entry.relay.or(authorized_entry.relay);
        true
    });
    into_authorized_chats(subscribers)
}

#[derive(Clone, Copy, Default)]
struct ChatEntry {
    verbose: bool,
    relay: Option<RelayMode>,
}

fn collect_active_chats(
    value: Option<&Value>,
    platform: &str,
    chats: &mut HashMap<(String, String), ChatEntry>,
) {
    let items: Vec<&Value> = match value {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(Value::Object(items)) => items.values().collect(),
        _ => Vec::new(),
    };
    for item in items {
        if !item["subscribed"].as_bool().unwrap_or(true)
            || item["paused"].as_bool().unwrap_or(false)
            || !platform_matches(item, platform)
        {
            continue;
        }
        if let Some(chat_id) = item
            .get("chat_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|chat_id| !chat_id.is_empty())
        {
            let verbose = item["verbose"].as_bool().unwrap_or(false);
            let relay = item
                .get("relay")
                .and_then(Value::as_str)
                .and_then(RelayMode::parse);
            chats
                .entry((
                    chat_id.to_owned(),
                    normalized_thread_id(item.get("thread_id")),
                ))
                .and_modify(|current| {
                    current.verbose |= verbose;
                    current.relay = current.relay.or(relay);
                })
                .or_insert(ChatEntry { verbose, relay });
        }
    }
}

fn platform_matches(item: &Value, platform: &str) -> bool {
    item.get("platform")
        .and_then(Value::as_str)
        .map(str::trim)
        .is_none_or(|value| value.is_empty() || value.eq_ignore_ascii_case(platform))
}

fn into_authorized_chats(chats: HashMap<(String, String), ChatEntry>) -> Vec<AuthorizedChat> {
    chats
        .into_iter()
        .map(|((chat_id, thread_id), entry)| {
            // An explicit `relay` wins; the legacy `verbose` flag maps to `all`.
            let relay = entry.relay.unwrap_or(if entry.verbose {
                RelayMode::All
            } else {
                RelayMode::Mentions
            });
            AuthorizedChat {
                chat_id,
                thread_id,
                verbose: relay == RelayMode::All,
                relay,
            }
        })
        .collect()
}

#[cfg(test)]
pub(super) fn collect_chat_ids(value: Option<&Value>, chat_ids: &mut HashSet<String>) {
    let items: Vec<&Value> = match value {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(Value::Object(items)) => items.values().collect(),
        _ => Vec::new(),
    };
    for item in items {
        if let Some(chat_id) = item.get("chat_id").and_then(Value::as_str) {
            chat_ids.insert(chat_id.to_owned());
        }
    }
}

pub(super) fn resolve_config_credential(
    config: &Map<String, Value>,
    value_key: &str,
    env_key: &str,
) -> Result<String, String> {
    let value = string(config, value_key);
    if !value.is_empty() {
        return Ok(value);
    }
    let env_name = string(config, env_key);
    if env_name.is_empty() {
        return Err(format!(
            "IM credential is missing: {value_key} or {env_key}"
        ));
    }
    std::env::var(&env_name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("IM credential environment variable is not set: {env_name}"))
}

pub(super) fn string(config: &Map<String, Value>, key: &str) -> String {
    config
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

pub(super) struct Incoming {
    pub forward: Option<ReceivedFiles>,
    pub reply: Option<String>,
}

impl super::InboundDecision {
    /// Only download after the bridge has accepted this message for delivery.
    pub(super) async fn receive(
        self,
        text: &str,
        download: impl Future<Output = ReceivedFiles>,
    ) -> Incoming {
        if let Self::Reply(body) = self {
            return Incoming {
                forward: None,
                reply: Some(body),
            };
        }
        let received = download.await;
        let payload = send_payload(text);
        let reply = received.notice(payload.is_some_and(|(_, target)| target.is_some()));
        let forward = (payload.is_some() || !received.files.is_empty()).then_some(received);
        Incoming { forward, reply }
    }
}

/// Enough to recognize the earlier message. The Web and agents show a preview of it.
const MAX_QUOTE_CHARS: usize = 100;

#[derive(Default)]
pub(super) struct InboundMetadata {
    pub message_id: String,
    pub thread_id: String,
    pub attachments: ReceivedFiles,
    /// The earlier message this one replies to, where the platform sends its text along.
    pub quote: String,
}

pub(super) const RECIPIENT_NOTICE: &str = "CCCC rejected this request. Check that the /send recipient exists and its name is unique, then correct it and try again.";
const NO_MATCH_NOTICE: &str = "CCCC did not send this message: this group has no agent for it. Add an agent in CCCC or check the /send recipient, then send it again.";
const CHET_NOTICE: &str = "Chet is not available through IM; use the Chet panel";

pub(super) struct DispatchError {
    pub code: Option<String>,
    pub message: String,
}

impl std::fmt::Display for DispatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Daemon replies can quote the user's input. Keep local transport diagnostics.
        f.write_str(self.code.as_deref().unwrap_or(&self.message))
    }
}

impl DispatchError {
    fn unconfirmed(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
        }
    }

    /// Only advise correcting a request rejected before it was recorded.
    /// Neither transport failures nor arbitrary daemon text establish that.
    pub fn notice(&self, text: &str) -> Option<String> {
        let notice = match self.code.as_deref()? {
            "invalid_recipient" => {
                let (_, Some(target)) = send_payload(text)? else {
                    return None;
                };
                if target
                    .trim_start_matches('@')
                    .eq_ignore_ascii_case(cccc_core::actors::CHET_SERVICE_PRINCIPAL)
                {
                    return None;
                }
                RECIPIENT_NOTICE
            }
            "no_enabled_recipients" => NO_MATCH_NOTICE,
            "chet_im_unsupported" => CHET_NOTICE,
            _ => return None,
        };
        Some(notice.to_owned())
    }
}

pub(super) async fn dispatch_inbound_with(
    client: &DaemonClient,
    group_id: &str,
    platform: &str,
    chat_id: &str,
    sender: &str,
    text: &str,
    metadata: InboundMetadata,
) -> Result<String, DispatchError> {
    let args = inbound_args(group_id, platform, chat_id, sender, text, metadata)
        .ok_or_else(|| DispatchError::unconfirmed("IM command has no message payload"))?;
    let response = client
        .call(&DaemonRequest {
            v: 1,
            op: "send".into(),
            args,
        })
        .await
        .map_err(|error| DispatchError::unconfirmed(error.to_string()))?;
    if response.ok {
        Ok(response
            .result
            .get("event")
            .and_then(Value::as_object)
            .and_then(|event| event.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned())
    } else {
        Err(response.error.map_or_else(
            || DispatchError::unconfirmed("daemon rejected IM message"),
            |error| DispatchError {
                code: Some(error.code),
                message: error.message,
            },
        ))
    }
}

fn inbound_args(
    group_id: &str,
    platform: &str,
    chat_id: &str,
    sender: &str,
    text: &str,
    metadata: InboundMetadata,
) -> Option<Map<String, Value>> {
    let (body, target) = send_payload(text)
        .or_else(|| (!metadata.attachments.files.is_empty()).then_some(("[attachment]", None)))?;
    let mut text = body.to_owned();
    metadata.attachments.append_markers(&mut text);
    let to = [target.unwrap_or("@foreman")];
    let mut args = Map::new();
    args.insert("group_id".into(), json!(group_id));
    args.insert("by".into(), json!("user"));
    args.insert("text".into(), json!(text));
    args.insert("to".into(), json!(to));
    args.insert("message_mode".into(), json!("send"));
    args.insert("transport".into(), json!("im"));
    args.insert("im_platform".into(), json!(platform));
    args.insert("im_chat_id".into(), json!(chat_id));
    let thread_id = metadata.thread_id.trim();
    if !thread_id.is_empty() && thread_id != "0" {
        args.insert("im_thread_id".into(), json!(thread_id));
    }
    args.insert("source_platform".into(), json!(platform));
    args.insert("source_user_id".into(), json!(sender));
    let message_id = metadata.message_id.trim();
    if !message_id.is_empty() {
        args.insert("source_message_id".into(), json!(message_id));
        args.insert(
            "client_id".into(),
            json!(format!(
                "im:{platform}:{}:{message_id}",
                target_key(chat_id, thread_id)
            )),
        );
    }
    if !metadata.attachments.files.is_empty() {
        args.insert(
            "attachments".into(),
            Value::Array(metadata.attachments.files),
        );
    }
    let quote: String = metadata
        .quote
        .trim()
        .chars()
        .take(MAX_QUOTE_CHARS)
        .collect();
    if !quote.is_empty() {
        args.insert("quote_text".into(), json!(quote));
    }
    Some(args)
}

pub(super) fn explicit_recipient(text: &str) -> bool {
    send_payload(text).is_some_and(|(_, target)| target.is_some())
}

pub(super) fn send_payload(text: &str) -> Option<(&str, Option<&str>)> {
    let text = text.trim();
    let command = text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .split('@')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if command != "/send" {
        return (!text.is_empty()).then_some((text, None));
    }
    let payload = text.split_once(char::is_whitespace)?.1.trim();
    if let Some((target, message)) = payload.split_once(char::is_whitespace)
        && target.starts_with('@')
        && !message.trim().is_empty()
    {
        return Some((message.trim(), Some(target)));
    }
    (!payload.is_empty()).then_some((payload, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_credentials_distinguish_values_from_environment_references() {
        let raw = json!({"bot_token":"literal-token"});
        assert_eq!(
            resolve_config_credential(
                raw.as_object().expect("configuration"),
                "bot_token",
                "bot_token_env",
            )
            .expect("literal credential"),
            "literal-token"
        );

        let reference = json!({"bot_token_env":"CCCC_IM_TEST_ENV_MUST_NOT_EXIST_6D6617"});
        let error = resolve_config_credential(
            reference.as_object().expect("configuration"),
            "bot_token",
            "bot_token_env",
        )
        .expect_err("missing environment variable");
        assert!(error.contains("CCCC_IM_TEST_ENV_MUST_NOT_EXIST_6D6617"));
    }

    #[test]
    fn canonical_empty_state_prevents_legacy_subscriber_resurrection() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let store = GroupStore::new(home).expect("store");
        let group = store.create("IM", "").expect("group");
        let state_dir = store.state_dir(&group.group_id).expect("state dir");
        std::fs::write(
            state_dir.join("im_subscribers.json"),
            r#"{"legacy":{"chat_id":"legacy","subscribed":true}}"#,
        )
        .expect("legacy");
        cccc_core::im_state::update(&store, &group.group_id, |state| {
            *state = json!({"authorized":[],"subscribers":[]});
            Ok(())
        })
        .expect("canonical");

        assert!(authorized_chats_from_store(&store, &group.group_id, "telegram").is_empty());
    }

    #[test]
    fn outbound_targets_match_platform_and_preserve_verbose() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let group = store.create("IM", "").expect("group");
        cccc_core::im_state::update(&store, &group.group_id, |state| {
            *state = json!({
                "authorized":[
                    {"chat_id":"telegram-chat","platform":"telegram","verbose":false},
                    {"chat_id":"discord-chat","platform":"discord","verbose":true},
                    {"chat_id":"paused","platform":"telegram","paused":true},
                    {"chat_id":"legacy","platform":""}
                ],
                "subscribers":[
                    {"chat_id":"telegram-chat","platform":"telegram","verbose":true},
                    {"chat_id":"telegram-chat","thread_id":42,"platform":"telegram","verbose":false},
                    {"chat_id":"disabled","platform":"telegram","subscribed":false}
                ]
            });
            Ok(())
        })
        .expect("state");

        let mut targets = authorized_chats_from_store(&store, &group.group_id, "telegram");
        targets.sort_by(|left, right| {
            (&left.chat_id, &left.thread_id).cmp(&(&right.chat_id, &right.thread_id))
        });
        assert_eq!(
            targets,
            vec![AuthorizedChat {
                chat_id: "telegram-chat".into(),
                thread_id: String::new(),
                verbose: true,
                relay: RelayMode::All,
            }]
        );
    }

    #[test]
    fn relay_mode_is_collected_and_the_subscriber_setting_wins() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let group = store.create("IM", "").expect("group");
        cccc_core::im_state::update(&store, &group.group_id, |state| {
            *state = json!({
                "authorized":[
                    {"chat_id":"sub-wins","platform":"telegram","relay":"all"},
                    {"chat_id":"falls-back","platform":"telegram","relay":"to_user_only"},
                    {"chat_id":"unparseable","platform":"telegram","relay":"bogus","verbose":true}
                ],
                "subscribers":[
                    {"chat_id":"sub-wins","platform":"telegram","subscribed":true,"relay":"to_user_only"},
                    {"chat_id":"falls-back","platform":"telegram","subscribed":true},
                    {"chat_id":"unparseable","platform":"telegram","subscribed":true,"verbose":true}
                ]
            });
            Ok(())
        })
        .expect("state");

        let mut targets = authorized_chats_from_store(&store, &group.group_id, "telegram");
        targets.sort_by(|left, right| left.chat_id.cmp(&right.chat_id));
        assert_eq!(
            targets
                .iter()
                .map(|target| (target.chat_id.as_str(), target.relay))
                .collect::<Vec<_>>(),
            // The subscriber's `relay` wins over the authorized entry's;
            // absent values fall back to authorized, then to verbose→all.
            vec![
                ("falls-back", RelayMode::ToUserOnly),
                ("sub-wins", RelayMode::ToUserOnly),
                ("unparseable", RelayMode::All),
            ]
        );
    }

    #[test]
    fn outbound_targets_require_both_authorization_and_subscription() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let group = store.create("IM trust boundary", "").expect("group");
        cccc_core::im_state::update(&store, &group.group_id, |state| {
            *state = json!({
                "authorized":[
                    {"chat_id":"both","platform":"telegram"},
                    {"chat_id":"authorization-only","platform":"telegram"}
                ],
                "subscribers":[
                    {"chat_id":"both","platform":"telegram","subscribed":true},
                    {"chat_id":"subscription-only","platform":"telegram","subscribed":true}
                ]
            });
            Ok(())
        })
        .expect("state");

        let targets = authorized_chats_from_store(&store, &group.group_id, "telegram");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].chat_id, "both");
    }

    #[test]
    fn im_inbound_is_a_user_message_with_source_metadata() {
        let args = inbound_args(
            "g_test",
            "dingtalk",
            "chat-1",
            "staff-1",
            "hello",
            InboundMetadata::default(),
        )
        .expect("args");
        assert_eq!(args["by"], "user");
        assert_eq!(args["to"], json!(["@foreman"]));
        assert_eq!(args["message_mode"], "send");
        assert_eq!(args["transport"], "im");
        assert_eq!(args["source_platform"], "dingtalk");
        assert_eq!(args["source_user_id"], "staff-1");
        assert_eq!(args["im_chat_id"], "chat-1");
    }

    #[test]
    fn a_dispatch_error_only_explains_confirmed_rejections() {
        let rejected = |code: &str| DispatchError {
            code: Some(code.to_owned()),
            message: "unknown or ambiguous recipient: private".to_owned(),
        };
        let directed = "/send @missing try again";
        let invalid = rejected("invalid_recipient");
        assert_eq!(invalid.to_string(), "invalid_recipient");
        assert_eq!(
            DispatchError::unconfirmed("lost response").to_string(),
            "lost response"
        );
        assert_eq!(invalid.notice(directed).as_deref(), Some(RECIPIENT_NOTICE));
        assert!(invalid.notice("/send @svc:chet hello").is_none());
        assert!(invalid.notice("plain").is_none());
        for target in ["hello", "/send @peers hello"] {
            assert_eq!(
                rejected("no_enabled_recipients").notice(target).as_deref(),
                Some(NO_MATCH_NOTICE)
            );
        }
        assert_eq!(
            rejected("chet_im_unsupported")
                .notice("/send @chet hello")
                .as_deref(),
            Some(CHET_NOTICE)
        );
        for code in ["io_error", "invalid_attachments", "idempotency_unavailable"] {
            assert!(rejected(code).notice(directed).is_none());
        }
        assert!(
            DispatchError::unconfirmed("lost response")
                .notice(directed)
                .is_none()
        );
    }

    #[test]
    fn send_command_extracts_target_and_message() {
        let args = inbound_args(
            "g_test",
            "telegram",
            "chat-1",
            "user-1",
            "/send @all hello peers",
            InboundMetadata::default(),
        )
        .expect("args");
        assert_eq!(args["text"], "hello peers");
        assert_eq!(args["to"], json!(["@all"]));
        assert!(
            inbound_args(
                "g_test",
                "telegram",
                "chat-1",
                "user-1",
                "/send",
                InboundMetadata::default(),
            )
            .is_none()
        );
    }

    #[test]
    fn inbound_metadata_adds_stable_idempotency_and_attachments() {
        let args = inbound_args(
            "g_test",
            "wecom",
            "chat-1",
            "staff-1",
            "[image]",
            InboundMetadata {
                message_id: "msg-1".into(),
                thread_id: "thread-1".into(),
                attachments: vec![json!({"kind":"image","path":"state/blobs/hash"})].into(),
                quote: " earlier\nmessage ".into(),
            },
        )
        .expect("args");
        assert_eq!(args["source_message_id"], "msg-1");
        assert_eq!(args["im_thread_id"], "thread-1");
        assert_eq!(args["client_id"], "im:wecom:chat-1:thread-1:msg-1");
        assert_eq!(args["attachments"][0]["kind"], "image");
        assert_eq!(args["quote_text"], "earlier\nmessage");
    }

    #[test]
    fn a_long_quote_is_cut_before_it_is_stored() {
        let stored = |characters: usize| {
            let metadata = InboundMetadata {
                quote: "引".repeat(characters),
                ..InboundMetadata::default()
            };
            let args = inbound_args("g_test", "wecom", "chat-1", "staff-1", "do this", metadata);
            args.expect("args")["quote_text"].clone()
        };
        assert_eq!(stored(100), "引".repeat(100));
        assert_eq!(stored(101), "引".repeat(100));
    }

    #[test]
    fn attachment_only_inbound_uses_a_visible_placeholder() {
        let args = inbound_args(
            "g_test",
            "slack",
            "chat-1",
            "staff-1",
            "",
            InboundMetadata {
                message_id: "msg-1".into(),
                thread_id: String::new(),
                attachments: vec![json!({"kind":"image","path":"state/blobs/hash"})].into(),
                quote: String::new(),
            },
        )
        .expect("args");
        assert_eq!(args["text"], "[attachment]");
        assert_eq!(args["to"], json!(["@foreman"]));
        assert!(!args.contains_key("quote_text"));
    }

    #[tokio::test]
    async fn a_failed_download_keeps_the_request_but_cannot_change_its_recipient() {
        use super::super::{InboundDecision, inbound_attachments::DownloadError};
        let mut files = ReceivedFiles::default();
        files.record(Err(DownloadError::TooLarge(10, "while downloading")));
        let text = "/send@bot @reader check this";
        let incoming = InboundDecision::Forward
            .receive(text, async { files })
            .await;
        assert_eq!(
            incoming.reply.as_deref(),
            Some(
                "CCCC could not receive the attachment. The limit is 10 MiB per file. When you resend, use /send with the same name and a short note."
            )
        );
        let args = inbound_args(
            "g_test",
            "telegram",
            "chat",
            "author",
            text,
            InboundMetadata {
                attachments: incoming.forward.expect("text remains"),
                ..Default::default()
            },
        )
        .expect("request");
        assert_eq!(args["to"], json!(["@reader"]));
        assert_eq!(
            args["text"],
            "check this\n[attachment not received: over 10 MiB]"
        );
        assert!(!args.contains_key("attachments"));
        assert_eq!(send_payload("/send @reader"), Some(("@reader", None)));
        assert_eq!(
            send_payload("/send @reader retry"),
            Some(("retry", Some("@reader")))
        );
    }

    #[tokio::test]
    async fn file_failures_do_not_create_messages_or_override_authorization() {
        use super::super::{InboundDecision, inbound_attachments::DownloadError};
        let blocked = InboundDecision::Reply("subscribe first".into())
            .receive("hello", async { panic!("should not download") })
            .await;
        assert!(blocked.forward.is_none());
        assert_eq!(blocked.reply.as_deref(), Some("subscribe first"));

        let incoming = InboundDecision::Forward
            .receive("", async {
                let mut files = ReceivedFiles::default();
                files.record(Err(DownloadError::Local("private file URL".into())));
                files
            })
            .await;
        assert!(incoming.forward.is_none());
        assert_eq!(
            incoming.reply.as_deref(),
            Some(
                "CCCC could not receive the attachment. Try sending it again, or check that the bot may read files."
            )
        );
    }

    #[tokio::test]
    async fn a_quote_stays_apart_from_the_text_and_never_wakes_agents_alone() {
        use super::super::{
            InboundDecision,
            wecom_message::{materialize_attachments, parse_inbound},
        };
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        // An image without a download URL is a file CCCC could not receive.
        let image = json!({"msgtype":"image","image":{}});
        let text = json!({"msgtype":"text","text":{"content":"fix this one"}});
        let mention = json!({"msgtype":"text","text":{"content":"@RobotA"}});
        for (chat, items, delivered) in [
            (
                "single",
                json!([text, image]),
                Some("fix this one\n[attachment not received]"),
            ),
            ("single", json!([image]), None),
            // WeCom leaves the leading mention in mixed text. It is not a generated placeholder.
            (
                "group",
                json!([mention, image]),
                Some("@RobotA\n[attachment not received]"),
            ),
        ] {
            let message = parse_inbound(&json!({"cmd":"aibot_msg_callback","body":{
                "msgid":"m1","chatid":"chat","chattype":chat,"from":{"userid":"user"},
                "msgtype":"mixed","mixed":{"msg_item":items},
                "quote":{"msgtype":"text","text":{"content":"the earlier message"}}
            }}))
            .expect("callback");
            let body = if message.placeholder {
                ""
            } else {
                &message.text
            };
            let incoming = InboundDecision::Forward
                .receive(
                    body,
                    materialize_attachments(&home, "g_test", &message.attachments),
                )
                .await;
            assert!(incoming.reply.is_some());
            let args = incoming.forward.map(|attachments| {
                inbound_args(
                    "g_test",
                    "wecom",
                    &message.chat_id,
                    &message.sender,
                    body,
                    InboundMetadata {
                        attachments,
                        quote: message.quote,
                        ..Default::default()
                    },
                )
                .expect("request")
            });
            assert_eq!(
                args.map(|args| (args["text"].clone(), args["quote_text"].clone())),
                delivered.map(|text| (json!(text), json!("the earlier message")))
            );
        }
    }

    #[test]
    fn partial_files_keep_original_positions_and_report_each_reason_once() {
        use super::super::inbound_attachments::DownloadError;
        let mut files = ReceivedFiles::default();
        files.record(Ok(json!({"title":"first"})));
        files.record(Err(DownloadError::Local("private name".into())));
        files.record(Err(DownloadError::External));
        files.record(Ok(json!({"title":"fourth"})));
        assert_eq!(
            files.notice(false).as_deref(),
            Some(
                "CCCC could not receive attachments 2 and 3 of 4. Try sending it again, or check that the bot may read files. CCCC can't download files hosted outside Slack. To send the file itself, upload it to Slack."
            )
        );
        let args = inbound_args(
            "g_test",
            "slack",
            "C1",
            "staff",
            "",
            InboundMetadata {
                attachments: files,
                ..Default::default()
            },
        )
        .expect("attachments");
        assert_eq!(
            args["text"],
            "[attachment]\n[attachment 2 of 4 not received]\n[attachment 3 of 4 not received: hosted outside Slack]"
        );
        assert_eq!(
            args["attachments"],
            json!([{"title":"first"},{"title":"fourth"}])
        );
        assert!(!args.contains_key("quote_text"));
    }
}
