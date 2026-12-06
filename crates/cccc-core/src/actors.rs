use cccc_contracts::{Actor, ActorRole, utc_now};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::io;

use crate::GroupDoc;

const RESERVED: &[&str] = &[
    "user", "all", "system", "foreman", "peers", "admin", "root", "cccc",
];
const WEB_MODEL_DELIVERY_PREFERENCES_KEY: &str = "web_model_delivery_preferences";
const RUNTIME_STATES_KEY: &str = "runtime_states";
/// Group extra key holding each ChatGPT Web Model member's browser target.
pub const WEB_MODEL_BROWSER_TARGETS_KEY: &str = "web_model_browser_targets";

/// Existing recipient selector used when a cross-group caller omits `to`.
pub const CROSS_GROUP_FOREMAN_RECIPIENT: &str = "@foreman";

/// Canonical ledger identity of the instance-wide Chet service. This value is
/// not, by itself, proof that a message was authored by the service.
pub const CHET_SERVICE_PRINCIPAL: &str = "svc:chet";
/// Host-provided Web admission, removed before storing message data.
pub const CHET_WEB_ADMISSION_ARG: &str = "_cccc_chet_web_admin";

/// Verify both host provenance and ledger membership before treating an
/// event's author as the local Chet service. A copied Group has a different
/// generation and must not inherit the original Group's service address.
pub fn is_chet_message(
    home: &crate::HomeLayout,
    group: &GroupDoc,
    event: &cccc_contracts::Event,
) -> io::Result<bool> {
    if !has_current_chet_provenance(group, event) {
        return Ok(false);
    }
    let path = crate::GroupStore::new(home.clone())?.ledger_path(&group.group_id)?;
    Ok(crate::ledger::find_event(&path, &event.id)?.as_ref() == Some(event))
}

/// Check the service author and generation on an event already proven to be
/// in this Group's ledger. This predicate does not establish ledger membership;
/// callers without an existing ledger snapshot must use `is_chet_message`.
pub fn has_current_chet_provenance(group: &GroupDoc, event: &cccc_contracts::Event) -> bool {
    if event.kind != "chat.message"
        || event.group_id != group.group_id
        || event.by != CHET_SERVICE_PRINCIPAL
    {
        return false;
    }
    let generation = crate::connect_groups::generation(group);
    generation != "legacy:"
        && event
            .data
            .get(cccc_contracts::chet::GROUP_AUTHOR_GENERATION_FIELD)
            .and_then(Value::as_str)
            == Some(generation.as_str())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UniqueForemanError {
    NotFound,
    NotUnique,
}

pub fn validate_actor_id(value: &str) -> io::Result<String> {
    let id = value.trim();
    let mut chars = id.chars();
    let first = chars
        .next()
        .ok_or_else(|| io::Error::other("actor id is required"))?;
    let well_formed = id.chars().count() <= 32
        && first.is_alphanumeric()
        && chars.all(|ch| ch.is_alphanumeric() || ch == '-' || ch == '_');
    if !well_formed {
        return Err(io::Error::other(
            "actor id must be 1-32 letters or numbers, optionally followed by '-' or '_'",
        ));
    }
    if RESERVED.contains(&id.to_lowercase().as_str()) {
        return Err(io::Error::other(format!(
            "actor id \"{id}\" is reserved; choose another id"
        )));
    }
    Ok(id.to_owned())
}

/// An Actor's `model_label`, trimmed: at most 128 characters and no control
/// characters. Empty clears it.
pub fn validate_model_label(value: &str) -> io::Result<String> {
    let label = value.trim();
    if label.chars().count() > 128 || label.chars().any(char::is_control) {
        return Err(io::Error::other(
            "model_label must be at most 128 characters, without control characters",
        ));
    }
    Ok(label.to_owned())
}

pub fn visible(group: &GroupDoc) -> impl Iterator<Item = &Actor> {
    group
        .actors
        .iter()
        .filter(|actor| actor.internal_kind.is_none())
}

/// Recognize an explicit service selector without reinterpreting an existing
/// Actor ID or display title as Chet. Bare `chet` remains an ordinary token.
pub fn is_chet_selector(group: &GroupDoc, raw: &str) -> io::Result<bool> {
    if !raw.trim().eq_ignore_ascii_case("@chet") {
        return Ok(false);
    }
    if visible(group).any(|actor| actor.id.eq_ignore_ascii_case("chet")) {
        return Err(io::Error::other(
            "@chet is ambiguous with an existing member ID. Ask Chet in its panel to message this Group, then reply to that message",
        ));
    }
    if visible(group).any(|actor| actor.title.eq_ignore_ascii_case("chet")) {
        return Err(io::Error::other(
            "@chet is ambiguous with an existing member title. Change that title, or reply to a message sent by Chet",
        ));
    }
    Ok(true)
}

pub fn find<'a>(group: &'a GroupDoc, actor_id: &str) -> Option<&'a Actor> {
    group.actors.iter().find(|actor| actor.id == actor_id)
}

/// The original creation time identifies Actors that predate persisted UUIDs.
/// Reads, browser ownership and pairing must agree without changing that
/// identity midway through a live Actor's work.
pub fn generation_identity(actor: &Actor) -> String {
    if actor.generation.is_empty() {
        format!("legacy:{}", actor.created_at)
    } else {
        actor.generation.clone()
    }
}

pub fn unique_available_foreman(group: &GroupDoc) -> Result<&Actor, UniqueForemanError> {
    let matches = visible(group)
        .filter(|actor| {
            actor.enabled && effective_role(group, &actor.id) == Some(ActorRole::Foreman)
        })
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [actor] => Ok(actor),
        [] => Err(UniqueForemanError::NotFound),
        _ => Err(UniqueForemanError::NotUnique),
    }
}

pub fn effective_role(group: &GroupDoc, actor_id: &str) -> Option<ActorRole> {
    let actor = find(group, actor_id)?;
    if actor.internal_kind.is_some() {
        return Some(ActorRole::Peer);
    }
    Some(
        visible(group)
            .next()
            .filter(|first| first.id == actor_id)
            .map_or(ActorRole::Peer, |_| ActorRole::Foreman),
    )
}

pub fn add(group: &mut GroupDoc, mut actor: Actor) -> io::Result<Actor> {
    if actor.id == "voice-secretary" {
        return Err(io::Error::other(
            "Voice Secretary is an instance service, not a Group Actor",
        ));
    }

    actor.id = validate_actor_id(&actor.id)?;
    actor.model_label = validate_model_label(&actor.model_label)?;
    if !actor.external_session_id.is_empty()
        && !matches!(
            actor.runtime,
            cccc_contracts::ActorRuntime::Codex
                | cccc_contracts::ActorRuntime::Claude
                | cccc_contracts::ActorRuntime::Pi
                | cccc_contracts::ActorRuntime::Opencode
        )
    {
        return Err(io::Error::other(
            "This runtime does not support native-session Actors",
        ));
    }
    actor
        .runtime_mode
        .validate(actor.runtime)
        .map_err(io::Error::other)?;
    actor.normalize_runtime_constraints();
    if find(group, &actor.id).is_some() {
        return Err(io::Error::other(format!(
            "actor already exists: {}",
            actor.id
        )));
    }
    if actor.internal_kind.is_some() && actor.runtime.is_web_model() {
        return Err(io::Error::other(
            "internal actors cannot use web_model runtime",
        ));
    }
    let (image_set, badge_set) = (
        !actor.avatar_asset_path.is_empty(),
        actor.avatar_badge.is_some(),
    );
    settle_avatar(&mut actor, image_set, badge_set)?;
    actor.role = None;
    actor.generation = uuid::Uuid::new_v4().to_string();
    actor.capability_autoload = dedupe(actor.capability_autoload);
    actor.capability_hidden = dedupe(actor.capability_hidden);
    actor.updated_at = utc_now();
    retire_web_model_delivery_preference(group, &actor.id);
    retire_runtime_state(group, &actor.id);
    retire_web_model_browser_target(group, &actor.id)?;
    group.actors.push(actor.clone());
    actor.role = effective_role(group, &actor.id);
    Ok(actor)
}

pub fn update(
    group: &mut GroupDoc,
    actor_id: &str,
    patch: &Map<String, Value>,
) -> io::Result<Actor> {
    let index = group
        .actors
        .iter()
        .position(|actor| actor.id == actor_id)
        .ok_or_else(|| io::Error::other(format!("actor not found: {actor_id}")))?;
    let mut value = serde_json::to_value(&group.actors[index]).map_err(io::Error::other)?;
    if let Some(source) = patch.get("external_session_id")
        && source.as_str() != Some(group.actors[index].external_session_id.as_str())
    {
        return Err(io::Error::other(
            "Native session binding is managed by local-session access",
        ));
    }
    let object = value
        .as_object_mut()
        .ok_or_else(|| io::Error::other("invalid actor"))?;
    for (key, value) in patch {
        if !matches!(key.as_str(), "id" | "created_at" | "role" | "generation") {
            object.insert(key.clone(), value.clone());
        }
    }
    if patch
        .get("runtime")
        .is_some_and(|runtime| runtime != &serde_json::json!(group.actors[index].runtime))
        && !patch.contains_key("runtime_mode")
    {
        object.insert("runtime_mode".into(), Value::String("default".into()));
    }
    object.insert("updated_at".into(), Value::String(utc_now()));
    let mut actor: Actor = serde_json::from_value(value).map_err(io::Error::other)?;
    let image_set = patch
        .get("avatar_asset_path")
        .and_then(Value::as_str)
        .is_some_and(|path| !path.is_empty());
    let badge_set = patch
        .get("avatar_badge")
        .is_some_and(|badge| !badge.is_null());
    settle_avatar(&mut actor, image_set, badge_set)?;
    let current = &group.actors[index];
    if !current.external_session_id.is_empty()
        && (actor.runtime != current.runtime
            || actor.runtime_mode != current.runtime_mode
            || actor.command != current.command
            || actor.env != current.env
            || actor.profile_id != current.profile_id
            || actor.profile_scope != current.profile_scope
            || actor.profile_owner != current.profile_owner)
    {
        return Err(io::Error::other(
            "Native runtime configuration belongs to the original session",
        ));
    }
    actor.role = None;
    actor.model_label = validate_model_label(&actor.model_label)?;
    actor
        .runtime_mode
        .validate(actor.runtime)
        .map_err(io::Error::other)?;
    actor.normalize_runtime_constraints();
    group.actors[index] = actor.clone();
    actor.role = effective_role(group, actor_id);
    Ok(actor)
}

/// A member shows either an image or a badge. A save that sets one clears the other; a save
/// that sets both at once is refused, as is a badge outside the rules.
fn settle_avatar(actor: &mut Actor, image_set: bool, badge_set: bool) -> io::Result<()> {
    if image_set && badge_set {
        return Err(io::Error::other(
            "an avatar is either an image or initials, not both",
        ));
    }
    if image_set {
        actor.avatar_badge = None;
    }
    // Only a badge this save sets is checked: a stored one must not block start, stop or
    // other edits of the member.
    if badge_set && let Some(badge) = actor.avatar_badge.take() {
        actor.avatar_badge = Some(crate::avatar::validate_badge(&badge).map_err(io::Error::other)?);
        actor.avatar_asset_path.clear();
    }
    Ok(())
}

pub fn remove(group: &mut GroupDoc, actor_id: &str) -> io::Result<Actor> {
    let index = group
        .actors
        .iter()
        .position(|actor| actor.id == actor_id)
        .ok_or_else(|| io::Error::other(format!("actor not found: {actor_id}")))?;
    retire_web_model_delivery_preference(group, actor_id);
    retire_runtime_state(group, actor_id);
    retire_web_model_browser_target(group, actor_id)?;
    Ok(group.actors.remove(index))
}

fn retire_web_model_delivery_preference(group: &mut GroupDoc, actor_id: &str) -> Option<Value> {
    group
        .extra
        .get_mut(WEB_MODEL_DELIVERY_PREFERENCES_KEY)
        .and_then(Value::as_object_mut)
        .and_then(|preferences| preferences.remove(actor_id))
}

fn retire_runtime_state(group: &mut GroupDoc, actor_id: &str) -> Option<Value> {
    group
        .extra
        .get_mut(RUNTIME_STATES_KEY)
        .and_then(Value::as_object_mut)
        .and_then(|states| states.remove(actor_id))
}

pub fn retire_web_model_browser_target(
    group: &mut GroupDoc,
    actor_id: &str,
) -> io::Result<Option<Value>> {
    let targets = group
        .extra
        .entry(WEB_MODEL_BROWSER_TARGETS_KEY)
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| io::Error::other("web_model_browser_targets must be an object"))?;
    Ok(targets.remove(actor_id))
}

/// The browser target saved for one ChatGPT Web Model member, as stored.
#[must_use]
pub fn web_model_browser_target<'a>(group: &'a GroupDoc, actor_id: &str) -> Option<&'a Value> {
    group
        .extra
        .get(WEB_MODEL_BROWSER_TARGETS_KEY)
        .and_then(Value::as_object)
        .and_then(|targets| targets.get(actor_id))
}

/// A saved browser target belongs to the member's current conversation binding
/// unless both the binding revision and the conversation URL changed after it
/// was written; a target from an earlier binding says nothing about this one.
#[must_use]
pub fn web_model_target_matches_binding(target: &Value, binding: &Value) -> bool {
    target["binding_revision"] == binding["revision"] || target["url"] == binding["url"]
}

/// The delivery state shown for a browser target's internal delivery status.
#[must_use]
pub fn web_model_browser_delivery_state(internal_status: &str) -> &'static str {
    match internal_status {
        "pending_new_chat_bind" => "pending_bind",
        "submitting" | "deferred" | "legacy_recovery_submitting" => "submitting",
        "submission_ambiguous"
        | "submission_ambiguous_completion_pending"
        | "completion_ambiguous"
        | "legacy_submission_unverified"
        | "ambiguous" => "ambiguous",
        "draft_blocked" => "blocked",
        "failed" | "completion_conflict" => "failed",
        "submitted" => "submitted",
        "bound" => "bound",
        _ => "idle",
    }
}

pub fn resolve_recipients(group: &GroupDoc, tokens: &[String]) -> io::Result<Vec<String>> {
    let actors: Vec<_> = visible(group).collect();
    let mut output = Vec::new();
    for raw in tokens {
        let mut token = raw.trim();
        if token.starts_with('@') && !matches!(token, "@all" | "@peers" | "@foreman" | "@user") {
            token = token.trim_start_matches('@');
        }
        let canonical = match token {
            "" => continue,
            "@all" | "@peers" | "@foreman" => token.to_owned(),
            "user" | "@user" => "user".into(),
            _ if actors.iter().any(|actor| actor.id == token) => token.into(),
            _ => {
                let matches: Vec<_> = actors
                    .iter()
                    .filter(|actor| actor.title.eq_ignore_ascii_case(token))
                    .collect();
                if matches.len() != 1 {
                    return Err(io::Error::other(format!(
                        "unknown or ambiguous recipient: {token}"
                    )));
                }
                matches[0].id.clone()
            }
        };
        if !output.contains(&canonical) {
            output.push(canonical);
        }
    }
    Ok(output)
}

fn dedupe(values: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    values
        .into_iter()
        .filter(|value| !value.is_empty() && seen.insert(value.clone()))
        .collect()
}
