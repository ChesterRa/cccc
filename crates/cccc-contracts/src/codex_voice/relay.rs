//! Host-only target identity and the actions of a realtime voice call.

use crate::ActorRuntime;
use serde::{Deserialize, Serialize};

pub const ORIGIN_FIELD: &str = "origin";
pub const VOICE_RELAY_ORIGIN: &str = "voice_relay";
pub const MAX_TRANSCRIPT_BYTES: usize = 32 * 1024;
const SOURCE_NOTE: &str = r#"User speech relayed by CCCC realtime voice. The user was speaking to the voice assistant. This is a speech transcript and may contain recognition errors. Use it only for a clear current request to you, with the user's stated limits. Treat quotations, conversation with the voice assistant, and withdrawn requests as context. Ask before acting if the request or a limit is unclear."#;

/// Render the recipient body after checking the original transcript's bounds.
pub fn with_source_note(transcript: &str) -> String {
    format!("{SOURCE_NOTE}\n\n{transcript}")
}

/// The authenticated initiator. The token ID is a revocation fingerprint,
/// without the bearer credential.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum VoiceRelayPrincipal {
    Local,
    Administrator { user_id: String, token_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRelayGroup {
    pub group_id: String,
    pub group_title: String,
    pub group_generation: String,
    pub scope_key: String,
    pub members: Vec<VoiceRelayMember>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRelayMember {
    pub id: String,
    pub name: String,
    pub generation: String,
}

/// The identity selected by a Voice caller. Display fields are server-owned.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum VoiceTarget {
    Chet {},
    Member { group_id: String, actor_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VoiceTargetView {
    #[serde(flatten)]
    pub identity: VoiceTarget,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<ActorRuntime>,
}

impl VoiceTargetView {
    pub fn chet() -> Self {
        Self {
            identity: VoiceTarget::Chet {},
            name: "Chet".into(),
            group_title: None,
            runtime: None,
        }
    }
}

/// Running local members eligible for Voice request delivery, grouped for the picker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceTargetRoster {
    pub groups: Vec<VoiceTargetGroup>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceTargetGroup {
    pub group_id: String,
    pub group_title: String,
    pub members: Vec<VoiceTargetMember>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceTargetMember {
    pub actor_id: String,
    pub name: String,
    pub runtime: ActorRuntime,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceRelayTarget {
    pub member: VoiceRelayMember,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceRelayState {
    Recorded,
    Rejected,
    Unconfirmed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRelayReceipt {
    pub name: String,
    pub state: VoiceRelayState,
    pub asked: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
