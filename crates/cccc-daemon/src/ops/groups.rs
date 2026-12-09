use super::operation::{
    Operation,
    Policy::{GlobalWrite, Read, Write},
};
use cccc_contracts::{ActorRole, DaemonRequest, Event, GroupState};
use cccc_core::active;
use cccc_core::actors;
use cccc_core::group_prompts::{
    BUILTIN_HELP_MARKDOWN, DEFAULT_PREAMBLE_BODY, HELP_FILENAME, PREAMBLE_FILENAME,
    compose_effective_help_markdown, delete_help, delete_preamble, parse_help_markdown, read_help,
    read_preamble, select_help_markdown, update_actor_help_note, write_help, write_preamble,
};
use cccc_core::ledger;
use cccc_core::permissions;
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Value, json};

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};
use crate::ops::{actor_delivery, actor_runtime, group_runtime};

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "group_create" => Operation::new(GlobalWrite, create),
        "group_list" | "groups" => Operation::new(Read, |home, _request| list(home)),
        "group_show" => Operation::new(Read, show),
        "group_preamble_get" => Operation::new(Read, preamble_get),
        "group_preamble_set" => Operation::new(Write, preamble_set),
        "group_preamble_reset" => Operation::new(Write, preamble_reset),
        "group_help_get" => Operation::new(Read, help_get),
        "actor_notes_get" => Operation::new(Read, actor_notes_get),
        "actor_notes_set" => Operation::new(Write, |home, request| {
            actor_notes_write(home, request, false)
        }),
        "actor_notes_clear" => Operation::new(Write, |home, request| {
            actor_notes_write(home, request, true)
        }),
        "group_resolve" => Operation::new(Read, resolve),
        "group_activity" => Operation::new(Read, super::group_activity::activity),
        "group_update" => Operation::new(GlobalWrite, update),
        "group_delete" => Operation::new(GlobalWrite, delete),
        "group_reset" => Operation::new(Write, super::group_reset::reset),
        "group_set_state" => Operation::new(Write, set_state),
        "group_set_foreman" => Operation::new(Write, set_foreman),
        "group_start" => Operation::new(Write, |home, request| running(home, request, true)),
        "group_stop" => Operation::new(Write, |home, request| running(home, request, false)),
        _ => return None,
    })
}

fn resolve(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let raw = required_arg(request, "token")?;
    let token = raw.trim().trim_start_matches('#').to_ascii_lowercase();
    let store = store(home)?;
    let matches = store
        .list()
        .map_err(OpError::io)?
        .into_iter()
        .filter_map(|meta| store.load(&meta.group_id).ok())
        .filter_map(|group| {
            let matched_by = if group.group_id.to_ascii_lowercase() == token {
                "group_id"
            } else if group.title.trim().to_ascii_lowercase() == token {
                "title"
            } else if group.topic.trim().to_ascii_lowercase() == token {
                "topic"
            } else {
                return None;
            };
            Some(json!({
                "group_id":group.group_id,"title":group.title,"topic":group.topic,
                "running":group.running,"state":group.state,"matched_by":matched_by,"token":raw
            }))
        })
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [item] => object(item.clone()),
        [] => Err(OpError::new(
            "not_found",
            format!("no local group matches token: {raw}; use cccc_connect for other instances"),
        )),
        _ => {
            let mut error =
                OpError::new("ambiguous", format!("multiple groups match token: {raw}"));
            error.details.insert("candidates".into(), json!(matches));
            Err(error)
        }
    }
}

fn create(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let title = string_arg(request, "title").unwrap_or_else(|| "working-group".into());
    let topic = string_arg(request, "topic").unwrap_or_default();
    let group_store = store(home)?;
    let previous_active = active::get(home).map_err(OpError::io)?;
    let group = group_store.create(&title, &topic).map_err(OpError::io)?;
    if let Err(error) = append_group_event(
        home,
        &group,
        "group.create",
        request,
        json!({"title": group.title, "topic": group.topic}),
    ) {
        return Err(super::group_create_rollback::run(
            home,
            &group_store,
            &group.group_id,
            None,
            error,
        ));
    }
    if let Err(error) = active::set(home, &group.group_id).map_err(OpError::io) {
        return Err(super::group_create_rollback::run(
            home,
            &group_store,
            &group.group_id,
            Some(previous_active),
            error,
        ));
    }
    object(json!({"group_id": group.group_id, "group": group_runtime::group(home, group)}))
}

fn list(home: &HomeLayout) -> OpResult {
    crate::session_owner::read_scope(|| list_snapshot(home))
}

fn list_snapshot(home: &HomeLayout) -> OpResult {
    let store = store(home)?;
    let groups = store
        .list()
        .map_err(OpError::io)?
        .into_iter()
        .filter_map(|meta| {
            store
                .load(&meta.group_id)
                .ok()
                .map(|group| group_runtime::summary(home, meta, &group))
        })
        .collect::<Vec<_>>();
    object(json!({"groups": groups}))
}

fn show(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    crate::session_owner::read_scope(|| show_snapshot(home, request))
}

fn show_snapshot(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let scope = actor_runtime::caller_scope(&group, &by)?;
    object(json!({
        "group": group_runtime::group(home, group),
        // A caller-scoped read projection, outside GroupDoc/Actor persistence.
        "effective_scope": scope
            .map(actor_runtime::displayed_scope)
            .map_or_else(|| json!({}), |scope| json!(scope)),
    }))
}

fn preamble_get(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = preamble_group_id(request)?;
    let group = load_preamble_group(home, &group_id)?;
    preamble_result(home, &group.group_id, None)
}

fn preamble_set(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = preamble_group_id(request)?;
    let content = string_arg(request, "content").filter(|value| !value.trim().is_empty());
    let Some(content) = content else {
        return Err(OpError::new(
            "invalid_content",
            "group preamble content must be a non-empty string; use group_preamble_reset to restore the builtin",
        ));
    };
    let group = load_preamble_group(home, &group_id)?;
    authorize(&group, request)
        .map_err(|error| OpError::new("group_preamble_set_failed", error.message))?;
    let store =
        store(home).map_err(|error| OpError::new("group_preamble_set_failed", error.message))?;
    let current = read_preamble(&store, &group.group_id)
        .map_err(|error| OpError::new("group_preamble_set_failed", error.to_string()))?;
    let changed = !current.found || current.content.as_deref() != Some(content.as_str());
    if changed {
        write_preamble(&store, &group.group_id, &content)
            .map_err(|error| OpError::new("group_preamble_set_failed", error.to_string()))?;
    }
    preamble_result(home, &group.group_id, Some(changed))
}

fn preamble_reset(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = preamble_group_id(request)?;
    if !string_arg(request, "confirm")
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("preamble")
    {
        return Err(OpError::new(
            "confirm_required",
            "confirm must equal preamble",
        ));
    }
    let group = load_preamble_group(home, &group_id)?;
    authorize(&group, request)
        .map_err(|error| OpError::new("group_preamble_reset_failed", error.message))?;
    let store =
        store(home).map_err(|error| OpError::new("group_preamble_reset_failed", error.message))?;
    let changed = read_preamble(&store, &group.group_id)
        .map_err(|error| OpError::new("group_preamble_reset_failed", error.to_string()))?
        .found;
    delete_preamble(&store, &group.group_id)
        .map_err(|error| OpError::new("group_preamble_reset_failed", error.to_string()))?;
    preamble_result(home, &group.group_id, Some(changed))
}

fn preamble_group_id(request: &DaemonRequest) -> Result<String, OpError> {
    string_arg(request, "group_id")
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().to_owned())
        .ok_or_else(|| OpError::new("missing_group_id", "missing group_id"))
}

fn load_preamble_group(home: &HomeLayout, group_id: &str) -> Result<GroupDoc, OpError> {
    store(home)?
        .load(group_id)
        .map_err(|_| OpError::new("group_not_found", format!("group not found: {group_id}")))
}

fn preamble_result(home: &HomeLayout, group_id: &str, changed: Option<bool>) -> OpResult {
    let prompt = read_preamble(&store(home)?, group_id).map_err(OpError::io)?;
    let override_content = prompt.content.unwrap_or_default();
    let overridden = prompt.found && !override_content.trim().is_empty();
    let mut result = json!({
        "group_id": group_id,
        "source": if overridden { "home" } else { "builtin" },
        "filename": PREAMBLE_FILENAME,
        "overridden": overridden,
        "content": if overridden {
            override_content
        } else {
            DEFAULT_PREAMBLE_BODY.trim().to_owned()
        },
    });
    if let Some(changed) = changed {
        result["changed"] = json!(changed);
    }
    object(result)
}

struct HelpSource {
    content: String,
    effective_content: String,
    source: &'static str,
    path: String,
    source_path: String,
    overridden: bool,
}

fn help_source(home: &HomeLayout, group_id: &str) -> Result<HelpSource, OpError> {
    let prompt = read_help(&store(home)?, group_id).map_err(OpError::io)?;
    let path = prompt.path.to_string_lossy().into_owned();
    let override_content = prompt.content.unwrap_or_default();
    let overridden = prompt.found && !override_content.trim().is_empty();
    let content = if overridden {
        override_content
    } else {
        BUILTIN_HELP_MARKDOWN.to_owned()
    };
    let effective_content = if overridden {
        compose_effective_help_markdown(BUILTIN_HELP_MARKDOWN, &content)
    } else {
        content.clone()
    };
    Ok(HelpSource {
        content,
        effective_content,
        source: if overridden { "home" } else { "builtin" },
        source_path: if overridden {
            path.clone()
        } else {
            "resources/cccc-help.md".into()
        },
        path,
        overridden,
    })
}

fn help_group_id(request: &DaemonRequest) -> Result<String, OpError> {
    string_arg(request, "group_id")
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim().to_owned())
        .ok_or_else(|| OpError::new("missing_group_id", "missing group_id"))
}

fn load_help_group(home: &HomeLayout, group_id: &str) -> Result<GroupDoc, OpError> {
    store(home)?
        .load(group_id)
        .map_err(|_| OpError::new("group_not_found", format!("group not found: {group_id}")))
}

fn canonical_actor_id(group: &GroupDoc, value: &str, extras: &[String]) -> String {
    let value = value.trim();
    group
        .actors
        .iter()
        .map(|actor| actor.id.as_str())
        .chain(extras.iter().map(String::as_str))
        .find(|candidate| candidate.eq_ignore_ascii_case(value))
        .unwrap_or(value)
        .to_owned()
}

fn caller_role(group: &GroupDoc, by: &str) -> Result<Option<ActorRole>, OpError> {
    if matches!(by, "user" | "system") {
        return Ok(None);
    }
    actors::effective_role(group, by).map(Some).ok_or_else(|| {
        OpError::new(
            "permission_denied",
            format!("group help requires a known actor: {by}"),
        )
    })
}

fn help_get(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = help_group_id(request)?;
    let group = load_help_group(home, &group_id)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let role = caller_role(&group, &by)?;
    let requested_actor_id = string_arg(request, "actor_id").unwrap_or_default();
    let actor_id = if requested_actor_id.trim().is_empty() && role.is_some() {
        by.clone()
    } else {
        requested_actor_id
    };
    let actor = if actor_id.trim().is_empty() {
        None
    } else {
        Some(
            group
                .actors
                .iter()
                .find(|actor| actor.id.eq_ignore_ascii_case(actor_id.trim()))
                .ok_or_else(|| {
                    OpError::new("actor_not_found", format!("actor not found: {actor_id}"))
                })?,
        )
    };
    if role == Some(ActorRole::Peer)
        && actor.is_some_and(|actor| !actor.id.eq_ignore_ascii_case(&by))
    {
        return Err(OpError::new(
            "permission_denied",
            "actors can only read their own effective help",
        ));
    }
    let canonical_actor_id = actor.map(|actor| actor.id.as_str()).unwrap_or_default();
    let voice_secretary = actor.is_some_and(|actor| {
        actor.internal_kind.as_deref().map(str::trim) == Some("voice_secretary")
    });
    let selected_role = if voice_secretary {
        Some("voice_secretary")
    } else {
        actor
            .and_then(|actor| actors::effective_role(&group, &actor.id))
            .map(|role| match role {
                ActorRole::Foreman => "foreman",
                ActorRole::Peer => "peer",
            })
    };
    let help = help_source(home, &group_id)?;
    object(json!({
        "group_id": group_id,
        "actor_id": if canonical_actor_id.is_empty() { Value::Null } else { json!(canonical_actor_id) },
        "source": help.source,
        "source_path": help.source_path,
        "filename": HELP_FILENAME,
        "overridden": help.overridden,
        "markdown": select_help_markdown(
            &help.effective_content,
            selected_role,
            (!canonical_actor_id.is_empty()).then_some(canonical_actor_id),
            voice_secretary,
        ),
    }))
}

fn authorize_actor_notes(
    group: &GroupDoc,
    by: &str,
    target_actor_id: &str,
    mutate: bool,
) -> Result<(), OpError> {
    let role = caller_role(group, by)?;
    if mutate && role == Some(ActorRole::Peer) {
        return Err(OpError::new(
            "permission_denied",
            "modifying actor notes requires foreman or user access",
        ));
    }
    if !mutate && role == Some(ActorRole::Peer) {
        if target_actor_id.trim().is_empty() {
            return Err(OpError::new(
                "permission_denied",
                "listing all actor notes requires foreman or user access",
            ));
        }
        if !target_actor_id.eq_ignore_ascii_case(by) {
            return Err(OpError::new(
                "permission_denied",
                "actors can only read their own actor notes",
            ));
        }
    }
    Ok(())
}

fn actor_notes_get(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = help_group_id(request)?;
    let group = load_help_group(home, &group_id)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let requested = string_arg(request, "target_actor_id").unwrap_or_default();
    let help = help_source(home, &group_id)?;
    let parsed = parse_help_markdown(&help.content);
    let actor_ids = group
        .actors
        .iter()
        .map(|actor| actor.id.clone())
        .collect::<Vec<_>>();
    let extras = parsed
        .actor_notes
        .keys()
        .filter(|actor_id| !actor_ids.contains(actor_id))
        .cloned()
        .collect::<Vec<_>>();
    let target = canonical_actor_id(&group, &requested, &extras);
    authorize_actor_notes(&group, &by, &target, false)?;
    if !requested.trim().is_empty() {
        return object(json!({
            "target_actor_id": target,
            "content": parsed.actor_notes.get(&target).cloned().unwrap_or_default(),
            "source": help.source,
            "path": help.path,
        }));
    }
    let mut ordered = actor_ids;
    for actor_id in extras {
        if !ordered.contains(&actor_id) {
            ordered.push(actor_id);
        }
    }
    object(json!({
        "actor_notes": ordered.into_iter().map(|actor_id| json!({
            "content": parsed.actor_notes.get(&actor_id).cloned().unwrap_or_default(),
            "actor_id": actor_id,
        })).collect::<Vec<_>>(),
        "source": help.source,
        "path": help.path,
    }))
}

fn actor_notes_write(home: &HomeLayout, request: &DaemonRequest, clear: bool) -> OpResult {
    let group_id = help_group_id(request)?;
    let requested = required_arg(request, "target_actor_id")?;
    let content = if clear {
        String::new()
    } else {
        request
            .args
            .get("content")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| OpError::new("invalid_args", "content must be a string"))?
    };
    let group = load_help_group(home, &group_id)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    authorize_actor_notes(&group, &by, &requested, true)?;
    let target = canonical_actor_id(&group, &requested, &[]);
    if !group.actors.iter().any(|actor| actor.id == target) {
        return Err(OpError::new(
            "actor_not_found",
            format!("actor not found: {requested}"),
        ));
    }
    let help = help_source(home, &group_id)?;
    let actor_order = group
        .actors
        .iter()
        .map(|actor| actor.id.clone())
        .collect::<Vec<_>>();
    let next = update_actor_help_note(&help.content, &target, &content, &actor_order);
    let changed = next != help.content;
    if changed {
        let group_store = store(home)?;
        if next.trim().is_empty()
            || next == BUILTIN_HELP_MARKDOWN
            || parse_help_markdown(&next) == parse_help_markdown(BUILTIN_HELP_MARKDOWN)
        {
            delete_help(&group_store, &group_id).map_err(OpError::io)?;
        } else {
            write_help(&group_store, &group_id, &next).map_err(OpError::io)?;
        }
    }
    let refreshed = help_source(home, &group_id)?;
    let parsed = parse_help_markdown(&refreshed.content);
    object(json!({
        "target_actor_id": target,
        "content": parsed.actor_notes.get(&target).cloned().unwrap_or_default(),
        "source": refreshed.source,
        "path": refreshed.path,
        "changed": changed,
    }))
}

fn update(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let current = load(home, request)?;
    authorize(&current, request)?;
    let patch = group_update_patch(request)?;
    let title = patch
        .get("title")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|value| !value.trim().is_empty());
    let topic = patch
        .get("topic")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let group = store(home)?
        .update(&current.group_id, title.as_deref(), topic.as_deref())
        .map_err(OpError::not_found)?;
    let event = append_group_event(
        home,
        &group,
        "group.update",
        request,
        json!({"patch": patch}),
    )?;
    let group_id = group.group_id.clone();
    object(
        json!({"group_id": group_id, "group": group_runtime::group(home, group), "event": event}),
    )
}

fn group_update_patch(request: &DaemonRequest) -> Result<serde_json::Map<String, Value>, OpError> {
    let patch = match request.args.get("patch") {
        Some(Value::Object(patch)) => patch.clone(),
        Some(_) => {
            return Err(OpError::new("invalid_patch", "patch must be an object"));
        }
        None => {
            let mut patch = serde_json::Map::new();
            for key in ["title", "topic"] {
                if let Some(value) = request.args.get(key)
                    && !value.is_null()
                {
                    patch.insert(key.into(), value.clone());
                }
            }
            patch
        }
    };
    let mut unknown = patch
        .keys()
        .filter(|key| !matches!(key.as_str(), "title" | "topic"))
        .cloned()
        .collect::<Vec<_>>();
    if !unknown.is_empty() {
        unknown.sort();
        let mut error = OpError::new("invalid_patch", "invalid patch keys");
        error.details.insert("unknown_keys".into(), json!(unknown));
        return Err(error);
    }
    if patch.is_empty() {
        return Err(OpError::new("invalid_patch", "empty patch"));
    }
    if let Some((key, _)) = patch.iter().find(|(_, value)| !value.is_string()) {
        return Err(OpError::new(
            "invalid_patch",
            format!("{key} must be a string"),
        ));
    }
    Ok(patch)
}

fn delete(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    authorize(&group, request)?;
    let browser_work = actor_runtime::hold_group_browser_work(home, &group)?;
    super::voice_secretary::cancel_group(home, &group.group_id).map_err(OpError::io)?;
    actor_delivery::shutdown_group(&group.group_id);
    super::group_terminal::retire(home, &group.group_id)?;
    actor_runtime::stop_group(home, &group)?;
    // Complete the authorized stop before fallible settings/directory cleanup.
    // Escaped children must not survive a later filesystem error.
    let reaped = actor_runtime::reap_group(home, &group.group_id);
    for actor in &group.actors {
        super::codex_voice_analyst::remove_claude_actor_settings(home, &group.group_id, &actor.id)
            .map_err(OpError::io)?;
    }
    let deleted = store(home)?.delete(&group.group_id).map_err(OpError::io)?;
    if deleted {
        super::local_headless::clear_group_confirmation_pauses(&group.group_id)
            .map_err(OpError::io)?;
        super::actor_secrets::remove_group(home, &group.group_id)?;
        super::voice_secretary::purge_deleted_group(home, &group.group_id).map_err(OpError::io)?;
        drop(browser_work);
        cccc_core::web_model_connectors::remove_browser_work_locks(home, &group.group_id);
    }
    if active::get(home).map_err(OpError::io)?.as_deref() == Some(&group.group_id) {
        active::clear(home).map_err(OpError::io)?;
    }
    object(json!({
        "group_id": group.group_id,
        "deleted": deleted,
        "reaped_processes": reaped,
    }))
}

fn set_state(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load(home, request)?;
    authorize(&group, request)?;
    let raw = required_arg(request, "state")?;
    let state: GroupState = serde_json::from_value(Value::String(raw)).map_err(OpError::invalid)?;
    if state == GroupState::Stopped {
        return Err(OpError::invalid(
            "use group_stop to stop a Group and its runtimes",
        ));
    }
    let resumes_automation = matches!(group.state, GroupState::Paused)
        && matches!(state, GroupState::Active | GroupState::Idle)
        || matches!(group.state, GroupState::Idle) && matches!(state, GroupState::Active);
    if resumes_automation {
        cccc_core::automation::reset_rule_timers_on_resume(home, &group.group_id)
            .map_err(OpError::io)?;
    }
    if state == GroupState::Paused {
        super::dots_events::invalidate_group(home, &group)?;
        super::grok_webhook::invalidate_group(home, &group)?;
        if group.actors.iter().any(|a| a.runtime.is_web_model()) {
            cccc_core::web_model_connectors::interrupt_automatic_pairings(
                home,
                &group.group_id,
                None,
            )
            .map_err(OpError::io)?;
        }
        actor_delivery::pause_group(&group.group_id);
        super::local_headless::stop_group(&group.group_id).map_err(OpError::io)?;
        super::deepseek_runtime::stop_group(&group.group_id);
    }
    let updated = store(home)?
        .mutate(&group.group_id, |doc| {
            doc.state = state;
            Ok(doc.clone())
        })
        .map_err(OpError::io)?;
    append_group_event(
        home,
        &updated,
        "group.set_state",
        request,
        json!({"new_state": updated.state}),
    )?;
    if matches!(updated.state, GroupState::Active | GroupState::Idle) {
        actor_delivery::dispatch_group_unread(home, &updated);
    }
    object(json!({"group": group_runtime::group(home, updated)}))
}

fn set_foreman(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    if request.args.get("by").and_then(Value::as_str) != Some("user") {
        return Err(OpError::new(
            "permission_denied",
            "Only the user can set the Group Foreman",
        ));
    }
    let group = load(home, request)?;
    let actor_id = required_arg(request, "actor_id")?;
    let target = group
        .actors
        .iter()
        .position(|actor| actor.internal_kind.is_none() && actor.id == actor_id)
        .ok_or_else(|| {
            OpError::new(
                "invalid_foreman_target",
                "The Foreman must be a visible Group member",
            )
        })?;
    let stopped = group.state == GroupState::Stopped
        && crate::session_owner::read_scope(|| {
            crate::session_owner::require_available(home, Some(&group.group_id), None).is_ok()
                && group.actors.iter().all(|actor| {
                    let status = super::actor_runtime_status::resolve(home, &group, actor);
                    status.available && !status.running
                })
        });
    if !stopped {
        return Err(OpError::new(
            "group_not_stopped",
            "Stop the Group and wait for its members to stop before setting the Foreman",
        ));
    }
    let first = group
        .actors
        .iter()
        .position(|actor| actor.internal_kind.is_none())
        .expect("the target is visible");
    let previous_foreman_id = &group.actors[first].id;
    let changed = first != target;
    // A member on a retired runtime cannot start, so the Group would run without its Foreman.
    // Keeping the current Foreman stays allowed, so such a Group can still be given another.
    if changed
        && let Some(retired) =
            super::actor_runtime::retirement(home, &group.group_id, &group.actors[target])
                .map_err(OpError::io)?
    {
        return Err(retired.into());
    }
    if changed {
        let store = store(home)?;
        let path = store.ledger_path(&group.group_id).map_err(OpError::io)?;
        let mut event = Event::new("group.foreman_change", &group.group_id);
        event.by = "user".into();
        event.data = json!({"from":previous_foreman_id,"to":actor_id})
            .as_object()
            .expect("Foreman event data")
            .clone();
        store
            .mutate_with_rollback(
                &group.group_id,
                |document| {
                    if document.state != GroupState::Stopped || document.actors != group.actors {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::WouldBlock,
                            "Group changed while checking its runtime status",
                        ));
                    }
                    let actor = document.actors.remove(target);
                    document.actors.insert(first, actor);
                    Ok(())
                },
                |()| ledger::append(&path, &event),
            )
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::WouldBlock {
                    OpError::new("group_not_stopped", error.to_string())
                } else {
                    OpError::io(error)
                }
            })?;
    }
    object(json!({
        "group_id":group.group_id,
        "previous_foreman_id":previous_foreman_id,
        "foreman_id":actor_id,
        "changed":changed,
    }))
}

fn running(home: &HomeLayout, request: &DaemonRequest, value: bool) -> OpResult {
    let group = load(home, request)?;
    authorize(&group, request)?;
    if value && !group.running {
        cccc_core::automation::reset_rule_timers_on_resume(home, &group.group_id)
            .map_err(OpError::io)?;
    }
    // Each member's saved-conversation note before the start, to tell whom this start replaced.
    let replaced_before: Vec<(String, Value)> = if value {
        group
            .actors
            .iter()
            .filter(|actor| actor.enabled)
            .map(|actor| {
                let at = super::runtime_session::replaced_at(home, &group.group_id, &actor.id);
                (actor.id.clone(), at)
            })
            .collect()
    } else {
        Vec::new()
    };
    let (runtimes, skipped_retired) = if value {
        // Scheduler requests also use by=user, so their source marker must retain
        // confirmation pauses. User controls may retry an Active or Stopped Group.
        actor_runtime::start_group(
            home,
            &group,
            actor_runtime::user_confirmation_retry(request),
        )?
    } else {
        if group.actors.iter().any(|a| a.runtime.is_web_model()) {
            cccc_core::web_model_connectors::interrupt_automatic_pairings(
                home,
                &group.group_id,
                None,
            )
            .map_err(OpError::io)?;
        }
        actor_delivery::shutdown_group(&group.group_id);
        (actor_runtime::stop_group(home, &group)?, Vec::new())
    };
    let updated = store(home)?
        .mutate(&group.group_id, |doc| {
            doc.running = value;
            if value {
                doc.state = GroupState::Active;
            } else {
                doc.state = GroupState::Stopped;
            }
            Ok(doc.clone())
        })
        .map_err(OpError::io)?;
    let kind = if value { "group.start" } else { "group.stop" };
    append_group_event(home, &updated, kind, request, json!({}))?;
    if value {
        actor_delivery::dispatch_group_unread(home, &updated);
    }
    let mut result = json!({"group": group_runtime::group(home, updated), "running": value, "runtimes": runtimes});
    if !skipped_retired.is_empty() {
        result["skipped_retired_actor_ids"] = json!(skipped_retired);
    }
    let replaced: Vec<Value> = replaced_before
        .iter()
        .filter_map(|(actor_id, before)| {
            let mut replaced =
                super::runtime_session::replaced_since(home, &group.group_id, actor_id, before)?;
            replaced["actor_id"] = json!(actor_id);
            Some(replaced)
        })
        .collect();
    if !replaced.is_empty() {
        result["runtime_sessions_replaced"] = Value::Array(replaced);
    }
    object(result)
}

fn load(home: &HomeLayout, request: &DaemonRequest) -> Result<GroupDoc, OpError> {
    store(home)?
        .load(&required_arg(request, "group_id")?)
        .map_err(OpError::not_found)
}

fn authorize(group: &GroupDoc, request: &DaemonRequest) -> Result<(), OpError> {
    permissions::require_group(
        group,
        &string_arg(request, "by").unwrap_or_else(|| "user".into()),
    )
    .map_err(OpError::invalid)
}

pub(super) fn append_group_event(
    home: &HomeLayout,
    group: &GroupDoc,
    kind: &str,
    request: &DaemonRequest,
    data: Value,
) -> Result<Event, OpError> {
    let mut event = Event::new(kind, &group.group_id);
    event.by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    event.data = data.as_object().cloned().unwrap_or_default();
    ledger::append(
        &store(home)?
            .ledger_path(&group.group_id)
            .map_err(OpError::io)?,
        &event,
    )
    .map_err(OpError::io)?;
    Ok(event)
}
