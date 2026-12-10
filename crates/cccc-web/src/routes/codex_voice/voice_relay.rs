use axum::Json;
use cccc_contracts::codex_voice::relay::{
    MAX_TRANSCRIPT_BYTES, VoiceRelayGroup, VoiceRelayMember, VoiceRelayReceipt, VoiceRelayState,
    VoiceRelayTarget, VoiceTarget, VoiceTargetView,
};
use cccc_daemon::experimental_codex_voice::CodexVoiceCall;
use futures_util::{StreamExt, future::BoxFuture, stream::FuturesUnordered};
use serde_json::{Value, json};
use std::future::pending;

use crate::AppState;
use crate::api::{ApiError, call, object};

const MAX_PENDING: usize = 8;

pub(super) struct RelayWork {
    messages: Vec<RelayMessage>,
    waiting: FuturesUnordered<BoxFuture<'static, RelayFinished>>,
}

struct RelayMessage {
    id: String,
    group: VoiceRelayGroup,
    member: VoiceRelayMember,
    topic: String,
    admission: Admission,
}

enum Admission {
    Waiting,
    Recorded(String),
    Settled,
}

struct RelayFinished {
    id: String,
    receipt: VoiceRelayReceipt,
    reason: Option<&'static str>,
}

pub(super) struct RelayOutput {
    pub browser: Value,
    pub provider: String,
}

impl RelayWork {
    pub(super) fn new() -> Self {
        Self {
            messages: Vec::new(),
            waiting: FuturesUnordered::new(),
        }
    }

    pub(super) fn record(
        &mut self,
        invocation: Invocation,
        id: String,
        target: VoiceRelayTarget,
    ) -> Result<(), &'static str> {
        if self.waiting.len() >= MAX_PENDING {
            return Err("relay_busy");
        }
        self.messages.push(RelayMessage {
            id: id.clone(),
            group: invocation.group.clone(),
            member: target.member.clone(),
            topic: target.text.chars().take(160).collect(),
            admission: Admission::Waiting,
        });
        self.waiting
            .push(Box::pin(async move { invocation.record(id, target).await }));
        Ok(())
    }

    /// The source event must reply to one of this call's recorded messages.
    /// Keep the original recipient, scope and topic when the current target changes.
    pub(super) fn observed_reply(
        &self,
        home: &cccc_core::HomeLayout,
        event: &cccc_contracts::Event,
    ) -> Option<Value> {
        if event.kind != "chat.message"
            || event.data.contains_key("src_group_id")
            || event.data.contains_key("dst_group_id")
            || !event
                .data
                .get("to")?
                .as_array()?
                .iter()
                .any(|to| to == "user")
        {
            return None;
        }
        let reply_to = event.data.get("reply_to")?.as_str()?;
        let original = self.messages.iter().rev().find(|message| {
            message.group.group_id == event.group_id
                && (event.scope_key.is_empty() || message.group.scope_key == event.scope_key)
                && message.member.id == event.by
                && matches!(&message.admission, Admission::Recorded(id) if id == reply_to)
        })?;
        let group = cccc_core::GroupStore::new(home.clone())
            .ok()?
            .load(&event.group_id)
            .ok()?;
        if group.active_scope_key != original.group.scope_key
            || cccc_core::connect_groups::generation(&group) != original.group.group_generation
        {
            return None;
        }
        let runtime = cccc_core::actors::visible(&group)
            .find(|actor| {
                actor.id == original.member.id
                    && cccc_core::actors::generation_identity(actor) == original.member.generation
            })?
            .runtime;
        Some(json!({
            "type":"reply_received", "reply_id":event.id,
            "source": VoiceTargetView {
                identity: VoiceTarget::Member { group_id: event.group_id.clone(), actor_id: event.by.clone() },
                name: original.member.name.clone(),
                group_title: Some(original.group.group_title.clone()),
                runtime: Some(runtime),
            },
            "topic": original.topic,
            "message":{"group_id":event.group_id,"event_id":event.id},
        }))
    }

    pub(super) fn awaiting_record(&self, event: &cccc_contracts::Event) -> bool {
        event.kind == "chat.message"
            && event.data.get("reply_to").and_then(Value::as_str).is_some()
            && self.messages.iter().any(|message| {
                matches!(message.admission, Admission::Waiting)
                    && message.group.group_id == event.group_id
                    && message.member.id == event.by
            })
    }

    pub(super) async fn next(&mut self) -> RelayOutput {
        loop {
            if self.waiting.is_empty() {
                return pending().await;
            }
            let finished = self.waiting.next().await.expect("pending Voice relay work");
            let Some(message) = self
                .messages
                .iter_mut()
                .find(|message| message.id == finished.id)
            else {
                continue;
            };
            message.admission = match (&finished.receipt.state, &finished.receipt.event_id) {
                (VoiceRelayState::Recorded, Some(id)) => Admission::Recorded(id.clone()),
                _ => Admission::Settled,
            };
            return group_outcome(&message.group, finished.receipt, finished.reason);
        }
    }
}

fn group_outcome(
    group: &VoiceRelayGroup,
    receipt: VoiceRelayReceipt,
    reason: Option<&str>,
) -> RelayOutput {
    let spoken = json!({
        "name":receipt.name, "group":group.group_title,
        "state":receipt.state, "asked":receipt.asked, "reason":receipt.reason.as_deref().or(reason),
    });
    let mut recipient = json!(receipt);
    recipient["group_id"] = json!(group.group_id);
    recipient["group_title"] = json!(group.group_title);
    if receipt.reason.is_none()
        && let Some(reason) = reason
    {
        recipient["reason"] = json!(reason);
    }
    RelayOutput {
        browser: json!({"type":"relay_outcome","recipients":[recipient],"reason":reason}),
        provider: format!(
            "CCCC submission outcome\n{}",
            json!({"recipients":[spoken],"reason":reason})
        ),
    }
}

pub(super) struct Invocation {
    state: AppState,
    group: VoiceRelayGroup,
    revision: u64,
    generation: String,
    lease_id: String,
}

impl Invocation {
    pub(super) fn new(
        state: &AppState,
        voice: &CodexVoiceCall,
        group: VoiceRelayGroup,
        revision: u64,
    ) -> Result<Self, &'static str> {
        let lease_id = voice.relay_lease_id().map_err(|_| "voice_relay_closed")?;
        Ok(Self {
            state: state.clone(),
            group,
            revision,
            generation: voice.generation().into(),
            lease_id,
        })
    }

    async fn record(self, id: String, target: VoiceRelayTarget) -> RelayFinished {
        let mut args = json!({
            "group_id": self.group.group_id,
            "group_generation": self.group.group_generation,
            "scope_key": self.group.scope_key,
            "target_revision": self.revision,
            "call_generation": self.generation,
            "lease_id": self.lease_id,
            "proposal_id": id,
            "targets": [&target],
        });
        let mut result = self.request(args.clone()).await;
        // A lost RPC receipt may follow an append. Read only the exact original write.
        let lookup = result.as_ref().is_err_and(|error| {
            matches!(
                error.code(),
                "daemon_unavailable" | "dispatch_failed" | "io_error"
            )
        });
        if lookup {
            args["inspect_only"] = json!(true);
            result = self.request(args).await;
        }
        let rejection = if !lookup {
            result.as_ref().err().and_then(|error| match error.code() {
                "previous_target_superseded" => Some("previous_target_superseded"),
                "permission_denied" | "voice_relay_closed" | "group_not_found" => {
                    Some("voice_relay_closed")
                }
                _ => None,
            })
        } else {
            None
        };
        let receipt = result.ok().and_then(|mut result| {
            serde_json::from_value::<[VoiceRelayReceipt; 1]>(result["recipients"].take())
                .ok()
                .map(|[receipt]| receipt)
        });
        let (receipt, reason) = match receipt {
            Some(receipt) => (receipt, None),
            None => (
                VoiceRelayReceipt {
                    name: target.member.name,
                    state: if rejection.is_some() {
                        VoiceRelayState::Rejected
                    } else {
                        VoiceRelayState::Unconfirmed
                    },
                    asked: target.text,
                    event_id: None,
                    reason: None,
                },
                Some(rejection.unwrap_or("relay_result_unknown")),
            ),
        };
        RelayFinished {
            id,
            receipt,
            reason,
        }
    }

    async fn request(&self, args: Value) -> Result<Value, ApiError> {
        let Json(response) = call(&self.state, "voice_relay_record", object(args)).await?;
        Ok(response["result"].clone())
    }
}

pub(super) fn checked_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_TRANSCRIPT_BYTES
        || trimmed
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    {
        return None;
    }
    Some(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group() -> VoiceRelayGroup {
        VoiceRelayGroup {
            group_id: "g_relay".into(),
            group_title: "Original Group".into(),
            group_generation: "group-1".into(),
            scope_key: String::new(),
            members: vec![VoiceRelayMember {
                id: "review".into(),
                name: "Review".into(),
                generation: "review-1".into(),
            }],
        }
    }

    #[test]
    fn browser_relay_outcome_preserves_the_recipients_original_group() {
        let output = group_outcome(
            &group(),
            VoiceRelayReceipt {
                name: "Review".into(),
                state: VoiceRelayState::Recorded,
                asked: "Check the result.".into(),
                event_id: Some("recorded-event".into()),
                reason: None,
            },
            None,
        );
        assert_eq!(
            output.browser["recipients"][0],
            json!({
                "name":"Review","state":"recorded","asked":"Check the result.",
                "group_id":"g_relay","group_title":"Original Group","event_id":"recorded-event",
            })
        );
        assert!(!output.provider.contains("recorded-event"));
        assert!(!output.provider.contains("g_relay"));
    }
}
