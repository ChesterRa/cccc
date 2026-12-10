use axum::Json;
use cccc_contracts::ActorRuntime;
use cccc_contracts::codex_voice::relay::{
    MAX_RECIPIENTS, VoiceRelayGroup, VoiceTarget, VoiceTargetLabel, VoiceTargetRoster,
    VoiceTargetView,
};
use serde_json::json;

use crate::AppState;
use crate::api::{call, object};

#[derive(Debug)]
pub(super) struct ResolveProblem {
    pub(super) reason: &'static str,
    pub(super) candidates: Vec<VoiceTargetView>,
}

impl ResolveProblem {
    fn new(reason: &'static str) -> Self {
        Self {
            reason,
            candidates: Vec::new(),
        }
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

pub(super) async fn bind(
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

pub(super) async fn resolve_one(
    state: &AppState,
    label: &VoiceTargetLabel,
    current: &VoiceTargetView,
) -> Result<VoiceTargetView, ResolveProblem> {
    resolve_label(&roster(state).await?, label, current)
}

pub(super) async fn resolve_recipients(
    state: &AppState,
    labels: &[VoiceTargetLabel],
    current: &VoiceTargetView,
) -> Result<Vec<Result<VoiceTargetView, ResolveProblem>>, ResolveProblem> {
    let roster = roster(state).await?;
    Ok(labels
        .iter()
        .map(|label| resolve_label(&roster, label, current))
        .collect())
}

pub(super) fn label_in_group(
    label: &VoiceTargetLabel,
    group: &VoiceRelayGroup,
    current: &VoiceTargetView,
) -> bool {
    let current_group = group_id(current) == Some(group.group_id.as_str());
    match label.group.as_deref().map(str::trim) {
        None => current_group,
        Some(label) if relative_group(label) => current_group,
        Some(label) => {
            label == group.group_id || label.to_lowercase() == group.group_title.to_lowercase()
        }
    }
}

pub(super) fn known_group_member(
    state: &AppState,
    group: &VoiceRelayGroup,
    label: &VoiceTargetLabel,
) -> bool {
    let name = label.name.trim().trim_start_matches('@').to_lowercase();
    cccc_core::GroupStore::new(state.home.clone())
        .and_then(|store| store.load(&group.group_id))
        .is_ok_and(|document| {
            cccc_core::connect_groups::generation(&document) == group.group_generation
                && cccc_core::actors::visible(&document).any(|member| {
                    member.id.to_lowercase() == name || member.title.trim().to_lowercase() == name
                })
        })
}

pub(super) async fn group(
    state: &AppState,
    group_id: &str,
) -> Result<VoiceRelayGroup, ResolveProblem> {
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

fn resolve_label(
    roster: &[VoiceTargetView],
    label: &VoiceTargetLabel,
    current: &VoiceTargetView,
) -> Result<VoiceTargetView, ResolveProblem> {
    let name = label.name.trim().trim_start_matches('@').to_lowercase();
    if name.is_empty() {
        return Err(ResolveProblem::new("target_unknown"));
    }
    let scope = match label.group.as_deref().map(str::trim) {
        None => GroupScope::All,
        Some("") => return Err(ResolveProblem::new("target_unknown")),
        Some(group) if relative_group(group) => {
            let Some(id) = group_id(current) else {
                return Err(ResolveProblem::new("target_unknown"));
            };
            GroupScope::Id(id.to_owned())
        }
        Some(group) => {
            // A concrete Group ID can distinguish Groups with the same title.
            let exact_id = roster
                .iter()
                .chain(std::iter::once(current))
                .filter_map(group_id)
                .find(|id| *id == group);
            match exact_id {
                Some(id) => GroupScope::Id(id.to_owned()),
                None => GroupScope::Named(group.to_lowercase()),
            }
        }
    };
    let exact = |target: &VoiceTargetView| {
        target.name.trim().to_lowercase() == name
            || matches!(&target.identity, VoiceTarget::Member { actor_id, .. } if actor_id.to_lowercase() == name)
    };
    let scoped = roster.iter().filter(|target| scope.contains(target));
    let mut candidates = scoped
        .clone()
        .filter(|target| exact(target))
        .collect::<Vec<_>>();
    let mut current_matches = scope.contains(current) && exact(current);
    if candidates.is_empty() && !current_matches {
        let alias = |target: &VoiceTargetView| {
            target
                .runtime
                .is_some_and(|runtime| matches_alias(runtime, &name))
        };
        candidates = scoped.filter(|target| alias(target)).collect();
        current_matches = scope.contains(current) && alias(current);
    }
    // A stopped or renamed current target may still be the name supplied to the model.
    // Keep that label from silently falling through to another agent.
    if current_matches
        && !candidates
            .iter()
            .any(|target| target.identity == current.identity)
    {
        return Err(ResolveProblem::new("target_unavailable"));
    }
    match candidates.as_slice() {
        [] => Err(ResolveProblem::new("target_unknown")),
        [target] => Ok((*target).clone()),
        _ => Err(ResolveProblem {
            reason: "target_ambiguous",
            candidates: candidates
                .into_iter()
                .take(MAX_RECIPIENTS)
                .cloned()
                .collect(),
        }),
    }
}

enum GroupScope {
    All,
    Id(String),
    Named(String),
}

impl GroupScope {
    fn contains(&self, target: &VoiceTargetView) -> bool {
        match self {
            Self::All => true,
            Self::Id(id) => group_id(target) == Some(id.as_str()),
            Self::Named(label) => {
                group_id(target).is_some_and(|id| id.eq_ignore_ascii_case(label))
                    || target
                        .group_title
                        .as_ref()
                        .is_some_and(|title| title.to_lowercase() == *label)
            }
        }
    }
}

fn relative_group(group: &str) -> bool {
    group.eq_ignore_ascii_case("this group")
        || matches!(
            group,
            "这个组" | "本组" | "這個組" | "本組" | "このグループ"
        )
}

fn group_id(target: &VoiceTargetView) -> Option<&str> {
    match &target.identity {
        VoiceTarget::Chet {} => None,
        VoiceTarget::Member { group_id, .. } => Some(group_id),
    }
}

fn matches_alias(runtime: ActorRuntime, label: &str) -> bool {
    !matches!(
        runtime,
        ActorRuntime::Custom | ActorRuntime::WebModel | ActorRuntime::GrokWebModel
    ) && (runtime.wire_name() == label
        || matches!(
            (runtime, label),
            (ActorRuntime::Claude, "claude code")
                | (ActorRuntime::Codex, "codex cli")
                | (ActorRuntime::Grok, "grok build")
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(
        group_id: &str,
        title: &str,
        actor_id: &str,
        name: &str,
        runtime: ActorRuntime,
    ) -> VoiceTargetView {
        VoiceTargetView {
            identity: VoiceTarget::Member {
                group_id: group_id.into(),
                actor_id: actor_id.into(),
            },
            name: name.into(),
            group_title: Some(title.into()),
            runtime: Some(runtime),
        }
    }

    fn label(name: &str, group: Option<&str>) -> VoiceTargetLabel {
        VoiceTargetLabel {
            name: name.into(),
            group: group.map(str::to_owned),
        }
    }

    #[test]
    fn a_current_member_with_a_shared_name_needs_group_disambiguation() {
        let current = member(
            "g_alpha",
            "Alpha",
            "review",
            "Reviewer",
            ActorRuntime::Claude,
        );
        let other = member("g_beta", "Beta", "rev", "Reviewer", ActorRuntime::Codex);
        let roster = [VoiceTargetView::chet(), current.clone(), other.clone()];
        let ambiguity =
            resolve_label(&roster, &label("REVIEWER", None), &current).expect_err("ambiguous");
        assert_eq!(ambiguity.reason, "target_ambiguous");
        assert_eq!(ambiguity.candidates, vec![current.clone(), other.clone()]);
        assert_eq!(
            resolve_label(&roster, &label("Reviewer", Some("β")), &current)
                .expect_err("unknown")
                .reason,
            "target_unknown"
        );
        assert_eq!(
            resolve_label(&roster, &label("Reviewer", Some("beta")), &current)
                .expect("member in Beta"),
            other
        );
        assert_eq!(
            resolve_label(&roster, &label("@REVIEW", Some("这个组")), &current)
                .expect("current Group ID"),
            current
        );
    }

    #[test]
    fn exact_member_names_take_precedence_over_runtime_aliases() {
        let chet = VoiceTargetView::chet();
        let reviewer = member(
            "g_alpha",
            "Review",
            "review",
            "Reviewer",
            ActorRuntime::Claude,
        );
        let named = member("g_beta", "Review", "other", "Claude", ActorRuntime::Codex);
        let roster = [chet.clone(), reviewer.clone(), named.clone()];
        assert_eq!(
            resolve_label(&roster, &label("Claude", None), &chet).expect("exact name"),
            named
        );
        assert_eq!(
            resolve_label(&roster, &label("Claude", Some("g_alpha")), &chet).expect("unique alias"),
            reviewer
        );
        assert_eq!(
            resolve_label(&roster, &label("Claude", Some("this group")), &chet)
                .expect_err("Chet has no Group")
                .reason,
            "target_unknown"
        );
    }

    #[test]
    fn stale_current_labels_do_not_redirect_to_another_member() {
        let current = member("g_alpha", "Alpha", "review", "Review", ActorRuntime::Claude);
        let other = member("g_beta", "Beta", "review", "Review", ActorRuntime::Codex);
        let roster = [VoiceTargetView::chet(), other.clone()];
        assert_eq!(
            resolve_label(&roster, &label("Review", None), &current)
                .expect_err("unavailable current")
                .reason,
            "target_unavailable"
        );
        assert_eq!(
            resolve_label(&roster, &label("Review", Some("Beta")), &current)
                .expect("explicit recipient"),
            other
        );
    }
}
