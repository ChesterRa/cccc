use axum::Json;
use cccc_contracts::codex_voice::relay::{
    MAX_ACTION_BYTES, MAX_RECIPIENTS, VoiceRelayGroup, VoiceRelayReceipt, VoiceRelayReply,
    VoiceRelayState, VoiceRelayTarget, VoiceTarget, VoiceTargetView,
};
use cccc_daemon::experimental_codex_voice::CodexVoiceCall;
use futures_util::{StreamExt, future::BoxFuture, stream::FuturesUnordered};
use serde_json::{Value, json};
use std::collections::HashSet;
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
    revision: u64,
    targets: Vec<VoiceRelayTarget>,
    previous: Vec<String>,
    superseded: HashSet<String>,
    receipts: Vec<VoiceRelayReceipt>,
    rejected: Vec<VoiceRelayReceipt>,
}

enum RelayFinished {
    Outcome {
        id: String,
        recipients: Vec<VoiceRelayReceipt>,
        reason: Option<&'static str>,
    },
    Replies {
        replies: Vec<VoiceRelayReply>,
        group_title: String,
        reason: Option<&'static str>,
    },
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
        targets: Vec<VoiceRelayTarget>,
        rejected: Vec<VoiceRelayReceipt>,
    ) -> Result<(), &'static str> {
        self.schedule(invocation, id, targets, Vec::new(), rejected)
    }

    pub(super) async fn correct(
        &mut self,
        state: &AppState,
        voice: &CodexVoiceCall,
        revision: u64,
        id: String,
        reference: &str,
        text: &str,
    ) -> Result<(), &'static str> {
        let text = checked_text(text)?;
        let (index, mut targets) = self.locate(reference)?;
        let original = &self.messages[index];
        targets.retain(|target| {
            if original.revision != revision {
                return original.event_id(&target.member.id).is_some();
            }
            original
                .targets
                .iter()
                .position(|old| old.member.id == target.member.id)
                .and_then(|index| original.receipts.get(index))
                .is_none_or(|receipt| receipt.state != VoiceRelayState::Rejected)
        });
        if targets.is_empty() {
            return Err("relay_reference_unknown");
        }
        if targets.windows(2).any(|pair| pair[0].text != pair[1].text) {
            return Err("relay_reference_ambiguous");
        }
        for target in &mut targets {
            target.text.clone_from(&text);
        }
        checked_targets(&targets)?;
        if self.waiting.len() >= MAX_PENDING {
            return Err("relay_busy");
        }
        let mut previous = original.previous.clone();
        previous.push(original.id.clone());
        let invocation = Invocation::new(state, voice, original.group.clone(), revision)?;
        // Establish the barrier before giving the provider a positive receipt.
        if original.revision == revision {
            invocation.supersede(&previous, &targets).await?;
        }
        self.messages[index]
            .superseded
            .extend(targets.iter().map(|target| target.member.id.clone()));
        self.schedule(invocation, id, targets, previous, Vec::new())
    }

    pub(super) fn read_replies(
        &mut self,
        state: &AppState,
        voice: &CodexVoiceCall,
        reference: &str,
    ) -> Result<(), &'static str> {
        if self.waiting.len() >= MAX_PENDING {
            return Err("relay_busy");
        }
        let (index, mut targets) = self.locate(reference)?;
        let original = &self.messages[index];
        targets.retain_mut(|target| {
            target.reply_to = original.event_id(&target.member.id).map(str::to_owned);
            target.reply_to.is_some()
        });
        if targets.is_empty() {
            return Err("relay_reference_pending");
        }
        let invocation = Invocation::new(state, voice, original.group.clone(), original.revision)?;
        self.waiting
            .push(Box::pin(async move { invocation.replies(targets).await }));
        Ok(())
    }

    fn schedule(
        &mut self,
        invocation: Invocation,
        id: String,
        targets: Vec<VoiceRelayTarget>,
        previous: Vec<String>,
        rejected: Vec<VoiceRelayReceipt>,
    ) -> Result<(), &'static str> {
        checked_targets(&targets)?;
        if self.waiting.len() >= MAX_PENDING {
            return Err("relay_busy");
        }
        self.messages.push(RelayMessage {
            id: id.clone(),
            group: invocation.group.clone(),
            revision: invocation.revision,
            targets: targets.clone(),
            previous: previous.clone(),
            superseded: HashSet::new(),
            receipts: Vec::new(),
            rejected,
        });
        self.waiting.push(Box::pin(async move {
            invocation.record(id, targets, previous).await
        }));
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
        let (original, target) = self.messages.iter().rev().find_map(|message| {
            if message.group.group_id != event.group_id
                || (!event.scope_key.is_empty() && message.group.scope_key != event.scope_key)
                || message.event_id(&event.by) != Some(reply_to)
            {
                return None;
            }
            let target = message
                .targets
                .iter()
                .find(|target| target.member.id == event.by)?;
            Some((message, target))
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
                actor.id == target.member.id
                    && cccc_core::actors::generation_identity(actor) == target.member.generation
            })?
            .runtime;
        Some(json!({
            "type":"reply_received", "reply_id":event.id,
            "source": VoiceTargetView {
                identity: VoiceTarget::Member { group_id: event.group_id.clone(), actor_id: event.by.clone() },
                name: target.member.name.clone(),
                group_title: Some(original.group.group_title.clone()),
                runtime: Some(runtime),
            },
            "topic": target.text.chars().take(160).collect::<String>(),
            "message":{"group_id":event.group_id,"event_id":event.id},
        }))
    }

    pub(super) fn awaiting_record(&self, event: &cccc_contracts::Event) -> bool {
        event.kind == "chat.message"
            && event.data.get("reply_to").and_then(Value::as_str).is_some()
            && self.messages.iter().any(|message| {
                message.receipts.is_empty()
                    && message.group.group_id == event.group_id
                    && message
                        .targets
                        .iter()
                        .any(|target| target.member.id == event.by)
            })
    }

    pub(super) fn has_reference(&self, reference: &str) -> bool {
        !matches!(self.locate(reference), Err("relay_reference_unknown"))
    }

    fn locate(&self, label: &str) -> Result<(usize, Vec<VoiceRelayTarget>), &'static str> {
        let label = label.trim().trim_start_matches('@').to_lowercase();
        if label.is_empty() {
            return Err("relay_reference_unknown");
        }
        let latest = matches!(
            label.as_str(),
            "last relay"
                | "latest relay"
                | "previous relay"
                | "刚才那条"
                | "刚才的传话"
                | "上一次传话"
                | "刚才那件事"
                | "last task"
                | "latest task"
                | "previous task"
                | "直前の依頼"
        );
        let mut matches = self
            .messages
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(index, message)| {
                let targets = message
                    .targets
                    .iter()
                    .filter(|target| {
                        !message.superseded.contains(&target.member.id)
                            && (latest
                                || message.id.to_lowercase() == label
                                || target.member.id.to_lowercase() == label
                                || target.member.name.to_lowercase() == label
                                || target.text.to_lowercase() == label)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                (!targets.is_empty()).then_some((index, targets))
            });
        let found = matches.next().ok_or("relay_reference_unknown")?;
        if !latest && matches.next().is_some() {
            return Err("relay_reference_ambiguous");
        }
        Ok(found)
    }

    pub(super) async fn next(&mut self) -> RelayOutput {
        loop {
            if self.waiting.is_empty() {
                return pending().await;
            }
            let finished = self.waiting.next().await.expect("pending Voice relay work");
            return match finished {
                RelayFinished::Outcome {
                    id,
                    mut recipients,
                    reason,
                } => {
                    let Some(message) = self.messages.iter_mut().find(|message| message.id == id)
                    else {
                        continue;
                    };
                    message.receipts.clone_from(&recipients);
                    recipients
                        .retain(|receipt| receipt.reason.as_deref() != Some("relay_superseded"));
                    recipients.append(&mut message.rejected);
                    if recipients.is_empty() && reason.is_none() {
                        continue;
                    }
                    group_outcome(&message.group, recipients, reason)
                }
                RelayFinished::Replies {
                    replies,
                    group_title,
                    reason,
                } => {
                    let replies = replies
                        .iter()
                        .map(|reply| {
                            json!({
                                "name":reply.from, "group":group_title, "text":reply.text,
                            })
                        })
                        .collect::<Vec<_>>();
                    RelayOutput {
                        browser: json!({"type":"relay_replies","reason":reason}),
                        provider: format!(
                            "CCCC requested replies\n{}",
                            json!({"replies":replies,"reason":reason})
                        ),
                    }
                }
            };
        }
    }
}

fn group_outcome(
    group: &VoiceRelayGroup,
    receipts: Vec<VoiceRelayReceipt>,
    reason: Option<&str>,
) -> RelayOutput {
    let spoken = receipts.iter().map(|receipt| json!({
        "name":receipt.name, "group":group.group_title,
        "state":receipt.state, "asked":receipt.asked, "reason":receipt.reason.as_deref().or(reason),
    })).collect::<Vec<_>>();
    let recipients = receipts
        .iter()
        .map(|receipt| {
            let mut value = json!(receipt);
            value["group_id"] = json!(group.group_id);
            value["group_title"] = json!(group.group_title);
            if receipt.reason.is_none()
                && let Some(reason) = reason
            {
                value["reason"] = json!(reason);
            }
            value
        })
        .collect::<Vec<_>>();
    RelayOutput {
        browser: json!({"type":"relay_outcome","recipients":recipients,"reason":reason}),
        provider: format!(
            "CCCC submission outcome\n{}",
            json!({"recipients":spoken,"reason":reason})
        ),
    }
}

impl RelayMessage {
    fn event_id(&self, actor_id: &str) -> Option<&str> {
        let index = self
            .targets
            .iter()
            .position(|target| target.member.id == actor_id)?;
        self.receipts
            .get(index)
            .filter(|receipt| receipt.state == VoiceRelayState::Recorded)?
            .event_id
            .as_deref()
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

    async fn supersede(
        &self,
        previous: &[String],
        targets: &[VoiceRelayTarget],
    ) -> Result<(), &'static str> {
        let home = self.state.home.clone();
        let revision = self.revision;
        let owner = format!("codex-voice:{}", self.generation);
        let lease = self.lease_id.clone();
        let members = targets
            .iter()
            .map(|target| target.member.id.clone())
            .collect::<Vec<_>>();
        let previous = previous.to_vec();
        if matches!(
            tokio::task::spawn_blocking(move || {
                cccc_core::voice_recording_lease::supersede_realtime_voice(
                    &home, &owner, &lease, revision, &previous, &members,
                )
            })
            .await,
            Ok(Ok(()))
        ) {
            Ok(())
        } else {
            Err("voice_relay_closed")
        }
    }

    async fn record(
        self,
        id: String,
        targets: Vec<VoiceRelayTarget>,
        previous: Vec<String>,
    ) -> RelayFinished {
        let mut args = self.args(&targets);
        args["proposal_id"] = json!(id);
        args["corrects"] = json!(previous);
        let mut result = self.request("voice_relay_record", args.clone()).await;
        // The original request might have appended before its reply was lost.
        // This is only a lookup by that exact proposal and target set.
        let lookup = result.as_ref().is_err_and(|error| {
            matches!(
                error.code(),
                "daemon_unavailable" | "dispatch_failed" | "io_error"
            )
        });
        if lookup {
            args["inspect_only"] = json!(true);
            result = self.request("voice_relay_record", args).await;
        }
        if !lookup && let Err(error) = &result {
            let reason = match error.code() {
                "previous_target_superseded" => Some("previous_target_superseded"),
                "permission_denied" | "voice_relay_closed" | "group_not_found" => {
                    Some("voice_relay_closed")
                }
                _ => None,
            };
            if let Some(reason) = reason {
                return receipt_without_event(id, &targets, VoiceRelayState::Rejected, reason);
            }
        }
        let receipts = result
            .ok()
            .and_then(|result| {
                serde_json::from_value::<Vec<VoiceRelayReceipt>>(result["recipients"].clone()).ok()
            })
            .filter(|receipts| receipts.len() == targets.len());
        match receipts {
            Some(recipients) => RelayFinished::Outcome {
                id,
                recipients,
                reason: None,
            },
            None => receipt_without_event(
                id,
                &targets,
                VoiceRelayState::Unconfirmed,
                "relay_result_unknown",
            ),
        }
    }

    async fn replies(self, targets: Vec<VoiceRelayTarget>) -> RelayFinished {
        let args = self.args(&targets);
        let result = self.request("voice_relay_replies", args).await;
        if let Ok(result) = result
            && let Ok(replies) = serde_json::from_value(result["replies"].clone())
        {
            RelayFinished::Replies {
                replies,
                group_title: self.group.group_title,
                reason: (result["partial"] == true).then_some("relay_reply_partially_unavailable"),
            }
        } else {
            RelayFinished::Replies {
                replies: Vec::new(),
                group_title: self.group.group_title,
                reason: Some("relay_reply_unavailable"),
            }
        }
    }

    fn args(&self, targets: &[VoiceRelayTarget]) -> Value {
        json!({
            "group_id":self.group.group_id, "group_generation":self.group.group_generation,
            "scope_key":self.group.scope_key, "target_revision":self.revision,
            "call_generation":self.generation,"lease_id":self.lease_id,"targets":targets,
        })
    }

    async fn request(&self, operation: &str, args: Value) -> Result<Value, ApiError> {
        let Json(response) = call(&self.state, operation, object(args)).await?;
        Ok(response["result"].clone())
    }
}

fn receipt_without_event(
    id: String,
    targets: &[VoiceRelayTarget],
    state: VoiceRelayState,
    reason: &'static str,
) -> RelayFinished {
    let recipients = targets
        .iter()
        .map(|target| VoiceRelayReceipt {
            name: target.member.name.clone(),
            state,
            asked: target.text.clone(),
            event_id: None,
            reason: None,
        })
        .collect();
    RelayFinished::Outcome {
        id,
        recipients,
        reason: Some(reason),
    }
}

pub(super) fn checked_text(text: &str) -> Result<String, &'static str> {
    let trimmed = text.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ACTION_BYTES
        || trimmed
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    {
        return Err("relay_invalid_action");
    }
    Ok(trimmed.to_owned())
}

fn checked_targets(targets: &[VoiceRelayTarget]) -> Result<(), &'static str> {
    if targets.is_empty()
        || targets.len() > MAX_RECIPIENTS
        || targets
            .iter()
            .map(|target| target.text.len())
            .sum::<usize>()
            > MAX_ACTION_BYTES
    {
        return Err("relay_invalid_action");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::codex_voice::relay::{VoiceRelayMember, VoiceRelayPrincipal};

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
    fn browser_relay_outcome_preserves_the_original_group_for_each_recipient() {
        let output = group_outcome(
            &group(),
            vec![VoiceRelayReceipt {
                name: "Review".into(),
                state: VoiceRelayState::Recorded,
                asked: "Check the result.".into(),
                event_id: Some("recorded-event".into()),
                reason: None,
            }],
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

    #[tokio::test]
    async fn correction_fences_the_older_write_before_the_tool_receipt_is_accepted() {
        let directory = tempfile::tempdir().expect("isolated fixture");
        let home = cccc_core::HomeLayout::from_path(directory.path()).expect("fixture home");
        let state = crate::test_state(home.clone());
        let voice = CodexVoiceCall::start_realtime(&home, None, &VoiceRelayPrincipal::Local)
            .await
            .expect("isolated microphone lease");
        let mut relay = RelayWork::new();
        let group = group();
        let target = VoiceRelayTarget {
            member: group.members[0].clone(),
            text: "At seven.".into(),
            reply_to: None,
        };
        let invocation = Invocation::new(&state, &voice, group, 1).expect("call scope");
        relay
            .record(invocation, "early".into(), vec![target], Vec::new())
            .expect("original");
        relay
            .correct(
                &state,
                &voice,
                1,
                "correction".into(),
                "review",
                "At eight.",
            )
            .await
            .expect("correction");
        let members = cccc_core::voice_recording_lease::with_realtime_voice_lease(
            &home,
            &format!("codex-voice:{}", voice.generation()),
            &voice.relay_lease_id().expect("relay authority"),
            |lease, _| lease["relay_superseded"]["early"].clone(),
        )
        .expect("live relay");
        assert_eq!(members, json!(["review"]));
    }
}
