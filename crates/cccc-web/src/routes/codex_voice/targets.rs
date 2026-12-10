use axum::Json;
use cccc_contracts::codex_voice::relay::{
    VoiceRelayGroup, VoiceTarget, VoiceTargetRoster, VoiceTargetView,
};
use serde_json::json;

use crate::AppState;
use crate::api::{call, object};

#[derive(Debug)]
pub(super) struct ResolveProblem {
    pub(super) reason: &'static str,
}

impl ResolveProblem {
    fn new(reason: &'static str) -> Self {
        Self { reason }
    }
}

pub(super) fn valid_identity(identity: &VoiceTarget) -> bool {
    match identity {
        VoiceTarget::Chet {} => true,
        VoiceTarget::Member { group_id, actor_id } => {
            !group_id.is_empty()
                && group_id.len() <= 128
                && group_id.trim() == group_id
                && matches!(cccc_core::actors::validate_actor_id(actor_id), Ok(id) if id == *actor_id)
        }
    }
}

pub(super) async fn by_id(
    state: &AppState,
    identity: &VoiceTarget,
) -> Result<crate::codex_voice::SelectedVoiceTarget, ResolveProblem> {
    if !valid_identity(identity) {
        return Err(ResolveProblem::new("target_unavailable"));
    }
    if matches!(identity, VoiceTarget::Chet {}) {
        return bind(state, VoiceTargetView::chet()).await;
    }
    let view = roster(state)
        .await?
        .into_iter()
        .find(|candidate| &candidate.identity == identity)
        .ok_or_else(|| ResolveProblem::new("target_unavailable"))?;
    bind(state, view).await
}

async fn bind(
    state: &AppState,
    view: VoiceTargetView,
) -> Result<crate::codex_voice::SelectedVoiceTarget, ResolveProblem> {
    use crate::codex_voice::{SelectedVoiceTarget, VoiceMemberBinding};
    let binding = match &view.identity {
        VoiceTarget::Chet {} => None,
        VoiceTarget::Member { group_id, actor_id } => {
            let group = group(state, group_id).await?;
            let member = group
                .members
                .iter()
                .find(|member| &member.id == actor_id && member.name == view.name)
                .filter(|_| view.group_title.as_deref() == Some(&group.group_title))
                .ok_or_else(|| ResolveProblem::new("target_unavailable"))?;
            Some(VoiceMemberBinding {
                group_generation: group.group_generation,
                scope_key: group.scope_key,
                member_generation: member.generation.clone(),
            })
        }
    };
    Ok(SelectedVoiceTarget {
        view,
        member: binding,
    })
}

async fn group(state: &AppState, group_id: &str) -> Result<VoiceRelayGroup, ResolveProblem> {
    let Json(mut snapshot) = call(
        state,
        "voice_relay_group",
        object(json!({"group_id":group_id})),
    )
    .await
    .map_err(|_| ResolveProblem::new("target_unavailable"))?;
    let result = snapshot
        .pointer_mut("/result/relay")
        .map(serde_json::Value::take);
    let group = serde_json::from_value::<VoiceRelayGroup>(result.unwrap_or_default())
        .map_err(|_| ResolveProblem::new("target_unavailable"))?;
    if group.group_id != group_id {
        return Err(ResolveProblem::new("target_unavailable"));
    }
    Ok(group)
}

async fn roster(state: &AppState) -> Result<Vec<VoiceTargetView>, ResolveProblem> {
    let Json(mut snapshot) = call(state, "voice_relay_targets", Default::default())
        .await
        .map_err(|_| ResolveProblem::new("target_unavailable"))?;
    let roster = serde_json::from_value::<VoiceTargetRoster>(snapshot["result"].take())
        .map_err(|_| ResolveProblem::new("target_unavailable"))?;
    let mut targets = vec![VoiceTargetView::chet()];
    for group in roster.groups {
        targets.extend(group.members.into_iter().map(|member| VoiceTargetView {
            identity: VoiceTarget::Member {
                group_id: group.group_id.clone(),
                actor_id: member.actor_id,
            },
            name: member.name,
            group_title: Some(group.group_title.clone()),
            runtime: Some(member.runtime),
        }));
    }
    Ok(targets)
}
