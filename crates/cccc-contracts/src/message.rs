use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Current explicitly negotiated Group Bridge message contract.

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MessageMode {
    Send,
    RequestReply,
    Mail,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Reference {
    #[serde(default = "url_kind")]
    pub kind: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub sha: String,
    #[serde(default)]
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Attachment {
    #[serde(default = "file_kind")]
    pub kind: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct ChatMessageData {
    pub text: String,
    #[serde(default = "plain_format")]
    pub format: String,
    #[serde(default)]
    pub insight: Option<String>,
    /// New writes always set this. `None` exists only for historical ledger
    /// rows and carries no delivery or reply obligation.
    #[serde(default)]
    pub message_mode: Option<MessageMode>,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub quote_text: Option<String>,
    #[serde(default)]
    pub dst_group_id: Option<String>,
    #[serde(default)]
    pub dst_to: Option<Vec<String>>,
    #[serde(default)]
    pub dst_message_mode: Option<MessageMode>,
    /// Destination parent for a local cross-group reply's source audit record.
    #[serde(default)]
    pub dst_reply_to: Option<String>,
    #[serde(default)]
    pub refs: Vec<Map<String, Value>>,
    #[serde(default)]
    pub attachments: Vec<Map<String, Value>>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub suggested_user_message: Option<String>,
    /// On the first message of a follow-up sequence: the later parts, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub follow_ups: Vec<crate::follow_ups::FollowUpPart>,
    /// On the first message of a sequence sent as `request_reply`: the mode of
    /// the final part. Only the final part carries the reply obligation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up_final_mode: Option<MessageMode>,
    /// On a released later part: the id of the first message of its sequence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up_of: Option<String>,
    /// On a released later part: its place in the sequence, starting at 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChatStreamData {
    pub stream_id: String,
    pub op: String,
    #[serde(default = "snapshot_mode")]
    pub mode: String,
    #[serde(default)]
    pub text: String,
    #[serde(default = "plain_format")]
    pub format: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub sender_title: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
}

fn url_kind() -> String {
    "url".into()
}
fn file_kind() -> String {
    "file".into()
}
fn plain_format() -> String {
    "plain".into()
}
fn snapshot_mode() -> String {
    "snapshot".into()
}

#[cfg(test)]
mod tests {
    use super::{ChatMessageData, ChatStreamData, MessageMode};

    #[test]
    fn chat_message_contract_carries_peer_insight() {
        let message: ChatMessageData = serde_json::from_value(serde_json::json!({
            "text":"work",
            "insight":"reconsider the dependency boundary",
            "message_mode":"mail"
        }))
        .expect("message contract");
        assert_eq!(
            message.insight.as_deref(),
            Some("reconsider the dependency boundary")
        );
        assert_eq!(message.message_mode, Some(MessageMode::Mail));
    }

    #[test]
    fn cross_group_reply_contract_preserves_both_parent_references() {
        let message: ChatMessageData = serde_json::from_value(serde_json::json!({
            "text":"answer", "message_mode":"send", "reply_to":"local-parent",
            "dst_group_id":"other-group", "dst_to":["sender"],
            "dst_message_mode":"mail", "dst_reply_to":"remote-parent"
        }))
        .expect("cross-group reply contract");
        let data = serde_json::to_value(message).expect("serialized reply");
        assert_eq!(data["reply_to"], "local-parent");
        assert_eq!(data["dst_reply_to"], "remote-parent");
    }

    #[test]
    fn chat_stream_contract_carries_sender_title_snapshot() {
        let stream: ChatStreamData = serde_json::from_value(serde_json::json!({
            "stream_id":"stream-1",
            "op":"update",
            "text":"partial",
            "sender_title":"Review Bot"
        }))
        .expect("stream contract");

        assert_eq!(stream.sender_title.as_deref(), Some("Review Bot"));
    }
}
