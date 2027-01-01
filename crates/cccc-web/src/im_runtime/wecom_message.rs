use super::inbound_attachments::{DownloadError, ReceivedFiles};
use super::wecom_media;
use cccc_core::{HomeLayout, blobs};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;

pub(super) struct ParsedInbound {
    pub chat_id: String,
    pub sender: String,
    pub message_id: String,
    pub text: String,
    pub attachments: Vec<RemoteAttachment>,
    pub placeholder: bool,
    pub quote: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RemoteAttachment {
    pub kind: String,
    pub url: String,
    pub aes_key: String,
    pub filename: String,
    pub mime_type: String,
    pub media_id: String,
}

#[derive(Default)]
pub(super) struct MessageDeduper {
    state: Mutex<DedupState>,
}

#[derive(Default)]
struct DedupState {
    ids: HashSet<String>,
    order: VecDeque<String>,
}

impl MessageDeduper {
    pub(super) fn accept(&self, chat_id: &str, message_id: &str) -> bool {
        let message_id = message_id.trim();
        if message_id.is_empty() {
            return true;
        }
        let key = format!("{chat_id}:{message_id}");
        let mut state = self.state.lock().expect("WeCom dedup registry poisoned");
        if !state.ids.insert(key.clone()) {
            return false;
        }
        state.order.push_back(key);
        while state.order.len() > 4096 {
            if let Some(expired) = state.order.pop_front() {
                state.ids.remove(&expired);
            }
        }
        true
    }
}

pub(super) fn parse_inbound(frame: &Value) -> Option<ParsedInbound> {
    let body = frame.get("body")?;
    let chat_id = text_at(body, &["/chatid", "/from/userid"]);
    if chat_id.is_empty() {
        return None;
    }
    let sender = text_at(body, &["/from/userid", "/sender/userid", "/sender/user_id"]);
    let message_id = text_at(body, &["/msgid", "/msg_id"]);
    let msg_type = text_at(body, &["/msgtype", "/msg_type"]);
    let mut attachments = Vec::new();
    let mut placeholder = false;
    let text = match msg_type.as_str() {
        "text" | "" => text_at(body, &["/text/content", "/content/text"]),
        "mixed" => parse_mixed(body, &mut attachments, &mut placeholder),
        "image" | "file" | "voice" | "video" => {
            placeholder = true;
            attachments.push(media_attachment(body, &msg_type));
            if msg_type == "file" {
                let filename = attachments[0].filename.trim();
                if filename.is_empty() {
                    "[file]".into()
                } else {
                    format!("[file: {filename}]")
                }
            } else if msg_type == "voice" {
                let content = text_at(body, &["/voice/content"]);
                if content.trim().is_empty() {
                    "[voice]".to_owned()
                } else {
                    placeholder = false;
                    if attachments[0].url.is_empty() && attachments[0].media_id.is_empty() {
                        attachments.clear();
                    }
                    content
                }
            } else {
                format!("[{msg_type}]")
            }
        }
        other => format!("[{other}]"),
    };
    let text = accepted_text(frame, text.trim())?;
    (!text.trim().is_empty() || !attachments.is_empty()).then_some(ParsedInbound {
        chat_id,
        sender: if sender.is_empty() {
            "user".into()
        } else {
            sender
        },
        message_id,
        text: if text.is_empty() {
            "[attachment]".into()
        } else {
            text.to_owned()
        },
        attachments,
        placeholder,
        quote: quoted_text(&body["quote"]),
    })
}

fn accepted_text<'a>(frame: &Value, text: &'a str) -> Option<&'a str> {
    let body = &frame["body"];
    let chat_type = text_at(body, &["/chat_type", "/chattype"]).to_ascii_lowercase();
    let is_group = matches!(chat_type.as_str(), "group" | "group_chat" | "2");
    if !is_group || super::commands::is_recognized_command(text) {
        return Some(text);
    }

    // WeCom delivers group mentions as ordinary message callbacks without an @ flag.
    // https://developer.work.weixin.qq.com/document/path/101463
    let group_message = frame["cmd"] == super::wecom_client::MESSAGE_CALLBACK
        && body["chattype"] == "group"
        && body["chatid"]
            .as_str()
            .is_some_and(|id| !id.trim().is_empty())
        && matches!(body["msgtype"].as_str(), Some("text" | "mixed"))
        && body.get("compat_info").is_none();
    let mentioned = ["is_at_bot", "is_mention_bot", "is_at_bot_in_group"]
        .into_iter()
        .filter_map(|key| body.get(key))
        .map(truthy)
        .reduce(|a, b| a || b);
    if !mentioned.unwrap_or(group_message) {
        return None;
    }

    // The callback gives no bot display name. With multiple mentions the first
    // could address a person, e.g. "@Lee /pause @RobotA".
    if group_message
        && body["msgtype"] == "text"
        && let Some(rest) = text.strip_prefix('@')
        && !rest.contains('@')
        && let Some((name, command)) = rest.split_once(char::is_whitespace)
        && !name.is_empty()
        && super::commands::is_recognized_command(command)
    {
        return Some(command.trim_start());
    }
    Some(text)
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_i64().is_some_and(|value| value != 0),
        Value::String(value) => matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true"),
        _ => false,
    }
}

pub(super) async fn materialize_attachments(
    home: &HomeLayout,
    group_id: &str,
    attachments: &[RemoteAttachment],
) -> ReceivedFiles {
    let mut result = ReceivedFiles::default();
    for attachment in attachments {
        result.record(materialize_one(home, group_id, attachment).await);
    }
    result
}

async fn materialize_one(
    home: &HomeLayout,
    group_id: &str,
    attachment: &RemoteAttachment,
) -> Result<Value, DownloadError> {
    if attachment.url.is_empty() {
        return Err(DownloadError::Failed(
            "WeCom attachment without a download URL",
        ));
    }
    let downloaded = wecom_media::download_file(
        &attachment.url,
        (!attachment.aes_key.is_empty()).then_some(attachment.aes_key.as_str()),
    )
    .await?;
    let blob =
        blobs::store(home, group_id, &downloaded.bytes).map_err(|error| error.to_string())?;
    let title = if attachment.filename.trim().is_empty() {
        downloaded.filename
    } else {
        attachment.filename.clone()
    };
    let head = &downloaded.bytes[..downloaded
        .bytes
        .len()
        .min(cccc_core::attachment_mime::SNIFF_BYTES)];
    let mime_type =
        cccc_core::attachment_mime::attachment_mime_type(&title, head, Some(&attachment.mime_type));
    Ok(json!({
        "kind":attachment.kind,
        "path":blob.path,
        "title":title,
        "mime_type":mime_type,
        "bytes":blob.bytes,
        "sha256":blob.sha256,
        "source_media_id":attachment.media_id
    }))
}

fn parse_mixed(
    body: &Value,
    attachments: &mut Vec<RemoteAttachment>,
    placeholder: &mut bool,
) -> String {
    let mut text = Vec::new();
    let Some(items) = body.pointer("/mixed/msg_item").and_then(Value::as_array) else {
        return "[mixed]".into();
    };
    for item in items {
        let item_type = item
            .get("msgtype")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if item_type == "text" {
            if let Some(content) = item.pointer("/text/content").and_then(Value::as_str)
                && !content.trim().is_empty()
            {
                text.push(content.trim().to_owned());
            }
        } else if matches!(item_type, "image" | "file" | "voice" | "video") {
            attachments.push(media_attachment(item, item_type));
        }
    }
    if text.is_empty() {
        *placeholder = !attachments.is_empty();
        attachments
            .first()
            .map_or_else(|| "[mixed]".into(), |item| format!("[{}]", item.kind))
    } else {
        text.join("\n")
    }
}

/// The words of the quoted message. It has the same shape as a received one:
/// https://developer.work.weixin.qq.com/document/path/100719
fn quoted_text(quote: &Value) -> String {
    match quote["msgtype"].as_str() {
        Some("mixed") => quote
            .pointer("/mixed/msg_item")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|item| item["msgtype"] == "text")
            .filter_map(|item| item.pointer("/text/content").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        Some("text") => text_at(quote, &["/text/content"]),
        Some("voice") => text_at(quote, &["/voice/content"]),
        _ => String::new(),
    }
}

fn media_attachment(value: &Value, kind: &str) -> RemoteAttachment {
    let prefix = format!("/{kind}");
    let at = |field: &str| {
        value
            .pointer(&format!("{prefix}/{field}"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let filename = ["filename", "file_name", "fileName", "name"]
        .into_iter()
        .map(at)
        .find(|value| !value.is_empty())
        .or_else(|| {
            ["fileName", "filename", "file_name"]
                .into_iter()
                .map(|field| {
                    value
                        .get(field)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_owned()
                })
                .find(|value| !value.is_empty())
        })
        .unwrap_or_default();
    RemoteAttachment {
        kind: kind.to_owned(),
        url: ["url", "download_url", "downloadUrl"]
            .into_iter()
            .map(at)
            .find(|value| !value.is_empty())
            .unwrap_or_default(),
        aes_key: ["aeskey", "aes_key", "decryption_key"]
            .into_iter()
            .map(at)
            .find(|value| !value.is_empty())
            .unwrap_or_default(),
        filename,
        mime_type: ["content_type", "contentType", "mime_type"]
            .into_iter()
            .map(at)
            .find(|value| !value.is_empty())
            .unwrap_or_default(),
        media_id: ["media_id", "mediaId"]
            .into_iter()
            .map(at)
            .find(|value| !value.is_empty())
            .unwrap_or_default(),
    }
}

fn text_at(value: &Value, paths: &[&str]) -> String {
    paths
        .iter()
        .filter_map(|path| value.pointer(path).and_then(Value::as_str))
        .map(str::trim)
        .find(|value| !value.is_empty())
        .unwrap_or_default()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_text_and_mixed_image_callbacks() {
        let text = parse_inbound(&json!({
            "body":{"chatid":"chat","msgid":"msg-1","msgtype":"text","from":{"userid":"user"},"text":{"content":"hello"}}
        }))
        .expect("text");
        assert_eq!(text.text, "hello");
        assert_eq!(text.message_id, "msg-1");

        let mixed = parse_inbound(&json!({
            "body":{"chatid":"chat","msgid":"msg-2","msgtype":"mixed","from":{"userid":"user"},
                "mixed":{"msg_item":[
                    {"msgtype":"text","text":{"content":"look"}},
                    {"msgtype":"image","image":{"url":"https://example.test/a.enc","aeskey":"key","filename":"a.png"}}
                ]}}
        }))
        .expect("mixed");
        assert_eq!(mixed.text, "look");
        assert_eq!(mixed.attachments.len(), 1);
        assert_eq!(mixed.attachments[0].filename, "a.png");
    }

    #[test]
    fn group_message_callback_accepts_the_documented_mention_without_a_flag() {
        // https://developer.work.weixin.qq.com/document/path/101463
        let mut frame = json!({
            "cmd":"aibot_msg_callback","headers":{"req_id":"REQUEST_ID"},
            "body":{
                "msgid":"MSGID","aibotid":"AIBOTID","chatid":"CHATID","chattype":"group",
                "from":{"userid":"USERID"},"msgtype":"text","text":{"content":"@RobotA hello robot"}
            }
        });
        let message = parse_inbound(&frame).expect("group mention");
        assert_eq!(message.chat_id, "CHATID");
        assert_eq!(message.sender, "USERID");
        assert_eq!(message.text, "@RobotA hello robot");
        assert_eq!(message.quote, "");
        // https://developer.work.weixin.qq.com/document/path/100719
        // The official example fills every type at once; `msgtype` says which one was quoted.
        frame["body"]["quote"] = json!({
            "text":{"content":"unused"},
            "mixed":{"msg_item":[
                {"msgtype":"text","text":{"content":"first line"}},
                {"msgtype":"image","image":{"url":"https://example.invalid/image"},"text":{"content":"unused"}},
                {"msgtype":"text","text":{"content":"second line"}}
            ]},
            "voice":{"content":"spoken words"}
        });
        for (kind, expected) in [
            ("mixed", "first line\nsecond line"),
            ("voice", "spoken words"),
            ("image", ""),
        ] {
            frame["body"]["quote"]["msgtype"] = json!(kind);
            assert_eq!(parse_inbound(&frame).expect("quote").quote, expected);
        }
        frame["body"]["quote"] = json!({"msgtype":"text","text":{"content":"这是今日的测试情况"}});
        assert_eq!(
            parse_inbound(&frame).expect("quote").quote,
            "这是今日的测试情况"
        );
        for (input, expected) in [
            ("@RobotA /subscribe", "/subscribe"),
            ("@机器人  /status", "/status"),
            ("@RobotA /send hello", "/send hello"),
            ("@RobotA /send @all hello", "@RobotA /send @all hello"),
            ("@Lee /pause @RobotA", "@Lee /pause @RobotA"),
            ("@Robot A /pause", "@Robot A /pause"),
            ("@RobotA /weather", "@RobotA /weather"),
        ] {
            frame["body"]["text"]["content"] = json!(input);
            assert_eq!(parse_inbound(&frame).expect("group text").text, expected);
        }
        frame["body"]["text"]["content"] = json!("@RobotA /subscribe");
        for path in ["is_at_bot", "is_mention_bot", "is_at_bot_in_group"] {
            let mut negative = frame.clone();
            negative["body"][path] = json!(false);
            assert!(parse_inbound(&negative).is_none());
        }
        let mut event = frame.clone();
        event["cmd"] = json!("aibot_event_callback");
        assert!(parse_inbound(&event).is_none());
        frame["body"]["compat_info"] = json!({"source":"channel"});
        assert!(parse_inbound(&frame).is_none());
    }

    #[test]
    fn group_mixed_callback_keeps_the_text_and_attachment_together() {
        let frame = json!({"cmd":"aibot_msg_callback","body":{
            "chatid":"group","chattype":"group","from":{"userid":"user"},
            "msgtype":"mixed","mixed":{"msg_item":[
                {"msgtype":"text","text":{"content":"@机器人 这是今日的测试情况"}},
                {"msgtype":"image","image":{"url":"https://example.test/image"}}
            ]}
        }});
        let message = parse_inbound(&frame).expect("mixed group mention");
        assert_eq!(message.text, "@机器人 这是今日的测试情况");
        assert_eq!(message.attachments.len(), 1);
    }

    #[test]
    fn explicit_group_callbacks_require_a_command_or_bot_mention() {
        let frame = |text: &str, mentioned: bool| {
            json!({"body":{
                "chatid":"group-chat","chat_type":"group","is_at_bot":mentioned,
                "msgid":"msg","msgtype":"text","from":{"userid":"user"},
                "text":{"content":text}
            }})
        };

        assert!(parse_inbound(&frame("ambient message", false)).is_none());
        assert!(parse_inbound(&frame("/status", false)).is_some());
        assert!(parse_inbound(&frame("/weather", false)).is_none());
        assert!(parse_inbound(&frame("addressed message", true)).is_some());
    }

    #[test]
    fn deduplicates_bounded_message_ids() {
        let deduper = MessageDeduper::default();
        assert!(deduper.accept("chat", "msg"));
        assert!(!deduper.accept("chat", "msg"));
        assert!(deduper.accept("other", "msg"));
        assert!(deduper.accept("chat", ""));
    }

    #[tokio::test]
    async fn missing_media_does_not_forward_a_placeholder_or_hide_a_transcript() {
        use super::super::InboundDecision;
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        for (body, send, notice) in [
            (
                json!({"msgtype":"file","file":{"media_id":"missing","filename":"private"}}),
                false,
                true,
            ),
            (
                json!({"msgtype":"voice","voice":{"content":"transcript"}}),
                true,
                false,
            ),
            (
                json!({"msgtype":"mixed","mixed":{"msg_item":[{"msgtype":"text","text":{"content":"[image]"}},{"msgtype":"image","image":{}}]}}),
                true,
                true,
            ),
        ] {
            let mut frame = json!({"body":body});
            frame["body"]["chatid"] = json!("direct");
            let m = parse_inbound(&frame).expect("callback");
            let incoming = InboundDecision::Forward
                .receive(
                    if m.placeholder { "" } else { &m.text },
                    materialize_attachments(&home, "g_test", &m.attachments),
                )
                .await;
            assert_eq!(incoming.forward.is_some(), send);
            assert_eq!(incoming.reply.is_some(), notice);
        }
    }
}
