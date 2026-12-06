use super::actor_delivery::event_targets_actor;
use super::operation::{
    Operation,
    Policy::{Read, Write},
};
use cccc_contracts::{Actor, DaemonRequest, Event, RunnerKind, utc_now};
use cccc_core::integration_state;
use cccc_core::{GroupDoc, GroupStore, HomeLayout, inbox, ledger};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::dispatch::{OpError, OpResult, first_non_blank_arg, object, required_arg, string_arg};

const KEY: &str = "runtime_states";
const DELIVERY_PREFERENCES_KEY: &str = "web_model_delivery_preferences";
const MAX_TURN_EVENTS: usize = 20;

type TurnNoticeKey = (PathBuf, String, String);
type TurnNotice = (String, super::instruction_files::Pending);

fn turn_notices() -> &'static Mutex<HashMap<TurnNoticeKey, TurnNotice>> {
    static NOTICES: OnceLock<Mutex<HashMap<TurnNoticeKey, TurnNotice>>> = OnceLock::new();
    NOTICES.get_or_init(Mutex::default)
}

fn turn_notice_key(home: &HomeLayout, group_id: &str, actor_id: &str) -> TurnNoticeKey {
    (home.root().to_path_buf(), group_id.into(), actor_id.into())
}

fn web_instruction_session(root: &Path) -> String {
    format!("web:{}", root.display())
}

/// Start monitoring when a structured actor starts; repeated starts of the
/// same actor and workspace retain the existing observation.
pub(super) fn record_web_instruction_baseline(home: &HomeLayout, group: &GroupDoc, actor: &Actor) {
    let Some(scope) = super::actor_runtime::effective_scope(group, Some(actor)) else {
        return;
    };
    let Some(snapshot) = super::instruction_files::Snapshot::read(&scope.path) else {
        return;
    };
    super::instruction_files::record(
        home,
        &group.group_id,
        actor,
        &web_instruction_session(&scope.path),
        snapshot,
    );
}

fn take_turn_notice(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    turn_id: &str,
) -> Option<super::instruction_files::Pending> {
    let mut notices = turn_notices().lock().ok()?;
    let key = turn_notice_key(home, group_id, actor_id);
    if notices.get(&key).is_some_and(|(turn, _)| turn == turn_id) {
        notices.remove(&key).map(|(_, notice)| notice)
    } else {
        None
    }
}

/// Dots and Grok finish their private claim and create an execution token
/// after `wait_next_turn`. The notice is committed only if that outer claim
/// succeeds and can return the payload to the model.
pub(super) fn confirm_pulled_instruction_notice(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    turn_id: &str,
) {
    if let Some(notice) = take_turn_notice(home, group_id, actor_id, turn_id) {
        notice.delivered();
    }
}

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "headless_status" => Operation::new(Read, headless_status),
        "headless_control_state" => Operation::new(Read, control_state),
        "headless_control" => Operation::new(Write, control),
        "headless_set_status" => Operation::new(Write, headless_set_status),
        "web_model_delivery_preferences_get" => Operation::new(Read, delivery_preferences_get),
        "web_model_delivery_preferences_update" => {
            Operation::new(Write, delivery_preferences_update)
        }
        "runtime_wait_next_turn" => Operation::new(Write, wait_next_turn),
        "web_model_runtime_recover_turn" => Operation::new(Read, recover_turn),
        "web_model_browser_delivery_record" => Operation::new(Write, record_browser_delivery),
        "runtime_complete_turn" => Operation::new(Write, complete_turn),
        _ => return None,
    })
}

fn control_state(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (group, actor_id) = group_actor(home, request)?;
    actor(&group, &actor_id)?;
    object(json!({"state":super::local_headless::structured_state(&group.group_id,&actor_id)}))
}

fn control(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    if string_arg(request, "by").as_deref() != Some("user") {
        return Err(OpError::new(
            "permission_denied",
            "Runtime permission and cancel controls require the user",
        ));
    }
    let (group, actor_id) = group_actor(home, request)?;
    actor(&group, &actor_id)?;
    let generation = required_arg(request, "generation")?;
    match required_arg(request, "action")?.as_str() {
        "permission" => {
            let request_id = required_arg(request, "request_id")?;
            let allow = request
                .args
                .get("allow")
                .and_then(Value::as_bool)
                .ok_or_else(|| OpError::new("invalid_args", "allow must be a boolean"))?;
            super::local_headless::respond_permission(
                &group.group_id,
                &actor_id,
                &generation,
                &request_id,
                allow,
            )
            .map_err(OpError::io)?;
            object(json!({"responded":true}))
        }
        "interaction" => {
            let request_id = required_arg(request, "request_id")?;
            let reply = request
                .args
                .get("response")
                .cloned()
                .ok_or_else(|| OpError::new("invalid_args", "response is required"))?;
            super::local_headless::respond_interaction(
                &group.group_id,
                &actor_id,
                &generation,
                &request_id,
                reply,
            )
            .map_err(OpError::io)?;
            object(json!({"responded":true}))
        }
        "cancel" => object(
            json!({"cancelled":super::local_headless::cancel_turn(&group.group_id,&actor_id,&generation).map_err(OpError::io)?}),
        ),
        _ => Err(OpError::new(
            "invalid_action",
            "Expected permission, interaction or cancel",
        )),
    }
}

fn delivery_preference(group: &GroupDoc, actor_id: &str) -> Value {
    let stored = group
        .extra
        .get(DELIVERY_PREFERENCES_KEY)
        .and_then(|preferences| preferences.get(actor_id));
    let mode = stored
        .and_then(|preference| preference.get("mode"))
        .and_then(Value::as_str)
        .filter(|mode| matches!(*mode, "standard" | "image_compat"))
        .unwrap_or("standard");
    json!({
        "mode":mode,
        "updated_at":stored.and_then(|value| value["updated_at"].as_str()).unwrap_or(""),
        "updated_by":stored.and_then(|value| value["updated_by"].as_str()).unwrap_or("")
    })
}

fn require_web_model_actor<'a>(
    group: &'a GroupDoc,
    actor_id: &str,
) -> Result<&'a cccc_contracts::Actor, OpError> {
    let actor = actor(group, actor_id)?;
    if !actor.runtime.is_web_model() {
        return Err(OpError::new(
            "invalid_actor_runtime",
            "web-model delivery operations require runtime=web_model",
        ));
    }
    Ok(actor)
}

fn delivery_preferences_get(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (group, actor_id) = group_actor(home, request)?;
    if !require_web_model_actor(&group, &actor_id)?
        .runtime
        .is_browser_web_model()
    {
        return Err(OpError::new(
            "invalid_actor_runtime",
            "Delivery preferences apply to ChatGPT browser Actors only",
        ));
    }
    object(json!({
        "group_id":group.group_id,
        "actor_id":actor_id,
        "preference":delivery_preference(&group, &actor_id)
    }))
}

fn delivery_preferences_update(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (group, actor_id) = group_actor(home, request)?;
    if !require_web_model_actor(&group, &actor_id)?
        .runtime
        .is_browser_web_model()
    {
        return Err(OpError::new(
            "invalid_actor_runtime",
            "Delivery preferences apply to ChatGPT browser Actors only",
        ));
    }
    let by = string_arg(request, "by").unwrap_or_default();
    if by != "user" {
        return Err(OpError::new(
            "permission_denied",
            "web-model delivery preferences are user-controlled",
        ));
    }
    let mode = required_arg(request, "mode")?.to_ascii_lowercase();
    if !matches!(mode.as_str(), "standard" | "image_compat") {
        return Err(OpError::new(
            "invalid_web_model_delivery_mode",
            "mode must be standard or image_compat",
        ));
    }
    if mode == "image_compat"
        && actor(&group, &actor_id)?.runtime != cccc_contracts::ActorRuntime::WebModel
    {
        return Err(OpError::new(
            "invalid_web_model_delivery_mode",
            "Image compatibility is only available for ChatGPT",
        ));
    }
    let preference = json!({"mode":mode,"updated_at":utc_now(),"updated_by":by});
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    integration_state::group_update(&store, &group.group_id, DELIVERY_PREFERENCES_KEY, |value| {
        if !value.is_object() {
            *value = json!({});
        }
        value
            .as_object_mut()
            .expect("preference map initialized")
            .insert(actor_id.clone(), preference.clone());
        Ok(())
    })
    .map_err(OpError::io)?;
    object(json!({
        "group_id":group.group_id,
        "actor_id":actor_id,
        "preference":preference
    }))
}

fn headless_status(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (group, actor_id) = group_actor(home, request)?;
    let actor = actor(&group, &actor_id)?;
    if super::local_headless::supports(actor) {
        let state = super::local_headless::status(&group.group_id, &actor_id)
            .map(|state| serde_json::to_value(state).unwrap_or(Value::Null))
            .unwrap_or_else(|| default_state(&group, &actor_id));
        return object(json!({"state":state}));
    }
    if actor.runner != RunnerKind::Headless && !actor.runtime.is_web_model() {
        return Err(OpError::new(
            "invalid_actor_runner",
            "headless operations require runner=headless or runtime=web_model",
        ));
    }
    let mut state = actor_state(home, &group.group_id, &actor_id)?;
    if state.is_null() {
        state = default_state(&group, &actor_id);
    }
    object(json!({"state":state}))
}

fn headless_set_status(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (group, actor_id) = group_actor(home, request)?;
    let actor = actor(&group, &actor_id)?;
    if actor.runtime == cccc_contracts::ActorRuntime::ChatgptDots {
        return Err(OpError::new(
            "provider_managed_headless",
            "Dots task status is owned by the daemon",
        ));
    }
    if super::local_headless::supports(actor) {
        return Err(OpError::new(
            "provider_managed_headless",
            "local managed-runtime headless status is owned by the daemon supervisor",
        ));
    }
    if actor.runner != RunnerKind::Headless && !actor.runtime.is_web_model() {
        return Err(OpError::new(
            "invalid_actor_runner",
            "headless operations require runner=headless or runtime=web_model",
        ));
    }
    let status = required_arg(request, "status")?;
    if !matches!(status.as_str(), "idle" | "working" | "waiting" | "stopped") {
        return Err(OpError::new(
            "invalid_status",
            format!("invalid status: {status}"),
        ));
    }
    let task_id = request.args.get("task_id").cloned().unwrap_or(Value::Null);
    let state = update_actor_state(home, &group.group_id, &actor_id, |state| {
        ensure_state(state, &group, &actor_id);
        state["status"] = json!(status);
        state["task_id"] = task_id;
        state["updated_at"] = json!(utc_now());
        Ok(state.clone())
    })?;
    object(json!({"state":state}))
}

pub(super) fn wait_next_turn(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (group, actor_id) = group_actor(home, request)?;
    let by = string_arg(request, "by").unwrap_or_else(|| actor_id.clone());
    if by != actor_id {
        return Err(OpError::new(
            "permission_denied",
            "wait_next_turn must be called by the runtime actor",
        ));
    }
    let actor = actor(&group, &actor_id)?;
    if let Some(retired) =
        super::actor_runtime::retirement(home, &group.group_id, actor).map_err(OpError::io)?
    {
        return Err(retired.into());
    }
    if actor.runtime == cccc_contracts::ActorRuntime::ChatgptDots && request.op != "dots_work_claim"
    {
        return Err(OpError::new(
            "dots_event_required",
            "Dots work requires its explicitly paired session through the connector",
        ));
    }
    if actor.runtime == cccc_contracts::ActorRuntime::GrokWebModel
        && request.op != "grok_work_claim"
    {
        return Err(OpError::new(
            "grok_event_required",
            "Grok work requires the current Webhook claim",
        ));
    }

    if super::local_headless::supports(actor) {
        return Err(OpError::new(
            "provider_managed_headless",
            "local managed-runtime headless actors receive turns from the daemon supervisor",
        ));
    }
    if !super::actor_runtime::is_structured(actor) {
        return Err(OpError::new(
            "invalid_actor_runner",
            "cccc_runtime_wait_next_turn requires runner=headless or runtime=web_model",
        ));
    }
    if !actor.enabled
        || !group.running
        || matches!(
            group.state,
            cccc_contracts::GroupState::Paused | cccc_contracts::GroupState::Stopped
        )
        || !pull_admitted(&group, actor)
    {
        return object(
            json!({"status":"stopped","turn":null,"instructions":"This CCCC structured actor is stopped."}),
        );
    }
    let transport = match string_arg(request, "transport") {
        None => "web_model_pull".to_owned(),
        Some(value) => match value.trim() {
            "" | "web_model_pull" => "web_model_pull".to_owned(),
            "web_model_browser" => "web_model_browser".to_owned(),
            _ => {
                return Err(OpError::new(
                    "invalid_transport",
                    "transport must be web_model_pull or web_model_browser",
                ));
            }
        },
    };
    let active_state = actor_state(home, &group.group_id, &actor_id)?;
    let active_turn = active_state["active_turn_id"].as_str().unwrap_or_default();
    // A browser that left this batch staged takes the same batch back: new work
    // would not match the draft already in its composer.
    let resumed = if transport == "web_model_browser"
        && !active_turn.is_empty()
        && string_arg(request, "resume_turn_id").as_deref() == Some(active_turn)
    {
        staged_batch(home, &group, &actor_id, &active_state)?
    } else {
        None
    };
    // Status heartbeats do not relinquish a turn. Only its completion clears
    // this identity; the browser may still be submitting its claimed payload.
    if resumed.is_none() && !active_turn.is_empty() {
        let mut result = json!({
            "status":"turn_in_progress",
            "turn":null,
            "active_turn_id":active_state["active_turn_id"],
            "event_ids":active_state["active_event_ids"],
            "instructions":"Finish the active turn with cccc_runtime_complete_turn before requesting more work."
        });
        if transport == "web_model_browser"
            && browser_turn_needs_review(home, &group, &actor_id, &active_state)?
        {
            result["browser_recovery_required"] = json!(true);
        }
        return object(result);
    }
    let limit = request
        .args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(20)
        .clamp(1, 20) as usize;
    if request.args.contains_key("kind_filter") {
        return Err(OpError::new(
            "unsupported_field",
            "runtime delivery does not support Inbox kind filters",
        ));
    }
    let candidates = if resumed.is_some() {
        Vec::new()
    } else {
        crate::ops::runtime_delivery::pending_sources(home, &group, actor, limit)?
    };
    let mut messages = resumed.unwrap_or_default();
    for event in candidates {
        let claimed = crate::ops::runtime_delivery::latest_state(
            home,
            &group.group_id,
            &actor_id,
            &event.id,
        )?
        .filter(|(state, _)| state == "claimed");
        if claimed
            .as_ref()
            .is_some_and(|(_, claimed_transport)| *claimed_transport != transport)
        {
            continue;
        }
        // A pulled turn re-checks Mail notices like a pushed delivery does.
        if crate::ops::runtime_delivery::is_stale_mail_notice(home, &group, &actor_id, &event) {
            let outcome = if claimed.is_some() {
                crate::ops::runtime_delivery::DeliveryOutcome::Ambiguous(
                    "Mail notice became obsolete while its runtime handoff was claimed; external submission is unconfirmed",
                )
            } else {
                crate::ops::runtime_delivery::DeliveryOutcome::Withdrawn(
                    crate::ops::runtime_delivery::STALE_MAIL_NOTICE,
                )
            };
            crate::ops::runtime_delivery::append_state(
                home,
                &group.group_id,
                &actor_id,
                &actor.created_at,
                &event.id,
                &transport,
                outcome,
            )?;
            continue;
        }
        if claimed.is_some() {
            messages.push(event);
            continue;
        }
        match crate::ops::runtime_delivery::claim_pending(
            home, &group, actor, &event, &transport, false,
        )? {
            crate::ops::runtime_delivery::ClaimResult::Claimed => messages.push(event),
            crate::ops::runtime_delivery::ClaimResult::Terminal(_) => {}
        }
    }
    if messages.is_empty() {
        // An idle browser asks again every few seconds; rewriting the same
        // waiting state would rewrite group.yaml each time. The state read
        // above is still current: this request holds the Group's write permit
        // and claiming changes only delivery records.
        let unchanged = transport == "web_model_browser" && idle_state_recorded(&active_state);
        if !unchanged {
            set_runtime_status(home, &group, &actor_id, "waiting", "", "", &[])?;
        }
        return object(json!({"status":"idle","turn":null,"suggested_retry_after_ms":5000}));
    }
    let event_ids: Vec<_> = messages.iter().map(|event| event.id.clone()).collect();
    let latest = messages.last().expect("messages is not empty");
    let turn_id = turn_id(&group.group_id, &actor_id, &event_ids);
    let mut coalesced_text = coalesced_text(home, &group, &messages, &actor_id);
    let instruction_notice =
        super::actor_runtime::effective_scope(&group, Some(actor)).and_then(|scope| {
            super::instruction_files::check(
                home,
                &group.group_id,
                actor,
                &web_instruction_session(&scope.path),
                &scope.path,
            )
        });
    if let Some(notice) = &instruction_notice {
        coalesced_text.push_str("\n\n");
        coalesced_text.push_str(&notice.delivery_line());
    }
    let web_model_mode = delivery_preference(&group, &actor_id)["mode"].clone();
    let turn = json!({
        "turn_id":turn_id,
        "group_id":group.group_id,
        "actor_id":actor_id,
        "created_at":utc_now(),
        "event_ids":event_ids,
        "latest_event_id":latest.id,
        "latest_ts":latest.ts,
        "messages":messages,
        "coalesced_text":coalesced_text,
        "system_prompt":super::actor_runtime::session_prompt(home, &group, actor),
        "delivery":{"mode":"runtime_delivery","transport":transport,"max_events":limit,"web_model_mode":web_model_mode},
        "instructions":"Process this coalesced CCCC turn and call cccc_runtime_complete_turn when finished."
    });
    set_runtime_status(
        home,
        &group,
        &actor_id,
        "working",
        turn["turn_id"].as_str().unwrap_or(""),
        turn["latest_event_id"].as_str().unwrap_or(""),
        &event_ids,
    )?;
    if transport == "web_model_pull" {
        for event_id in &event_ids {
            crate::ops::runtime_delivery::append_state(
                home,
                &group.group_id,
                &actor_id,
                &actor.created_at,
                event_id,
                &transport,
                crate::ops::runtime_delivery::DeliveryOutcome::Accepted(Some(
                    cccc_contracts::event::DeliveryEvidence::ChannelAccepted,
                )),
            )?;
        }
    }
    if let Some(notice) = instruction_notice {
        if transport == "web_model_pull" && request.op == "runtime_wait_next_turn" {
            notice.delivered();
        } else if let Ok(mut notices) = turn_notices().lock() {
            notices.insert(
                turn_notice_key(home, &group.group_id, &actor_id),
                (turn_id, notice),
            );
        }
    }
    object(json!({"status":"work_available","turn":turn}))
}

fn recover_turn(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (group, actor_id) = group_actor(home, request)?;
    let actor = require_web_model_actor(&group, &actor_id)?;
    if actor.runtime == cccc_contracts::ActorRuntime::GrokWebModel {
        return Err(OpError::new(
            "grok_event_required",
            "Grok unfinished work requires explicit user resolution; it is not replayed",
        ));
    }
    if actor.runtime == cccc_contracts::ActorRuntime::ChatgptDots {
        return Err(OpError::new(
            "dots_explicit_resolution_required",
            "Dots unfinished work requires explicit user resolution; it is not replayed",
        ));
    }
    let raw_event_ids = request
        .args
        .get("event_ids")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            OpError::new(
                "invalid_event_ids",
                "event_ids must be a non-empty list of strings",
            )
        })?;
    if raw_event_ids.is_empty() || raw_event_ids.iter().any(|value| !value.is_string()) {
        return Err(OpError::new(
            "invalid_event_ids",
            "event_ids must be a non-empty list of strings",
        ));
    }
    let event_ids = raw_event_ids
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let requested = event_ids.iter().cloned().collect::<HashSet<_>>();
    if requested.len() != event_ids.len() || requested.contains("") {
        return Err(OpError::new(
            "invalid_event_ids",
            "event_ids must be non-empty and unique",
        ));
    }
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let ledger_path = store.ledger_path(&group.group_id).map_err(OpError::io)?;
    let messages = ledger::inspect(&ledger_path, |events, _| {
        events
            .iter()
            .filter(|event| requested.contains(&event.id))
            .cloned()
            .collect::<Vec<_>>()
    })
    .map_err(OpError::io)?;
    if messages.len() != requested.len() {
        let missing = event_ids
            .iter()
            .find(|event_id| !messages.iter().any(|event| &event.id == *event_id))
            .cloned()
            .unwrap_or_default();
        return Err(OpError::new(
            "event_not_found",
            format!("event not found: {missing}"),
        ));
    }
    for event in &messages {
        if !matches!(event.kind.as_str(), "chat.message" | "system.notify") {
            return Err(OpError::new(
                "invalid_event_kind",
                "turn event kind must be chat.message or system.notify",
            ));
        }
        if !event_targets_actor(&group, event, &actor_id) {
            return Err(OpError::new(
                "event_not_for_actor",
                format!("event is not addressed to actor: {actor_id}"),
            ));
        }
        let delivery = crate::ops::runtime_delivery::latest_state(
            home,
            &group.group_id,
            &actor_id,
            &event.id,
        )?;
        if !delivery.is_some_and(|(state, _)| matches!(state.as_str(), "accepted" | "ambiguous")) {
            return Err(OpError::new(
                "turn_not_delivered",
                format!("event was not handed to this runtime: {}", event.id),
            ));
        }
    }
    let latest = messages.last().expect("validated recovery messages");
    let ordered_ids = messages
        .iter()
        .map(|event| event.id.clone())
        .collect::<Vec<_>>();
    let recovered_turn_id = turn_id(&group.group_id, &actor_id, &ordered_ids);
    let coalesced = coalesced_text(home, &group, &messages, &actor_id);
    let web_model_mode = delivery_preference(&group, &actor_id)["mode"].clone();
    let turn = json!({
        "turn_id":recovered_turn_id,
        "group_id":group.group_id,
        "actor_id":actor_id,
        "created_at":utc_now(),
        "event_ids":ordered_ids,
        "latest_event_id":latest.id,
        "latest_ts":latest.ts,
        "messages":messages,
        "coalesced_text":coalesced,
        "system_prompt":super::actor_runtime::session_prompt(home, &group, actor),
        "delivery":{"mode":"recovery_no_delivery_mutation","web_model_mode":web_model_mode}
    });
    object(json!({"status":"recovered","turn":turn}))
}

fn complete_turn(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (group, actor_id) = group_actor(home, request)?;
    let actor = actor(&group, &actor_id)?;
    if super::local_headless::supports(actor) {
        return Err(OpError::new(
            "provider_managed_headless",
            "local managed-runtime headless turns are completed by the daemon supervisor",
        ));
    }
    if !super::actor_runtime::is_structured(actor) {
        return Err(OpError::new(
            "invalid_actor_runner",
            "cccc_runtime_complete_turn requires runner=headless or runtime=web_model",
        ));
    }
    let by = string_arg(request, "by").unwrap_or_else(|| actor_id.clone());
    if by != actor_id {
        return Err(OpError::new(
            "permission_denied",
            "complete_turn must be called by the runtime actor",
        ));
    }
    if !actor.enabled
        || !group.running
        || matches!(
            group.state,
            cccc_contracts::GroupState::Paused | cccc_contracts::GroupState::Stopped
        )
    {
        return Err(OpError::new(
            "actor_stopped",
            "structured actor is stopped; completion was not committed",
        ));
    }
    let status = string_arg(request, "status").unwrap_or_else(|| "done".into());
    if !matches!(status.as_str(), "done" | "partial" | "failed" | "cancelled") {
        return Err(OpError::new("invalid_status", "invalid completion status"));
    }
    if request.args.contains_key("latest_event_id") {
        return Err(OpError::new(
            "unsupported_field",
            "complete_turn requires the exact active event_ids",
        ));
    }
    let active_state = actor_state(home, &group.group_id, &actor_id)?;
    let active_turn_id = active_state["active_turn_id"].as_str().unwrap_or_default();
    let turn_id = string_arg(request, "turn_id")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| active_turn_id.to_owned());
    let raw_event_ids = request.args.get("event_ids").and_then(Value::as_array);
    if raw_event_ids.is_some_and(|items| items.iter().any(|item| !item.is_string())) {
        return Err(OpError::new(
            "invalid_event_ids",
            "event_ids must contain only strings",
        ));
    }
    let event_ids: Vec<String> = raw_event_ids
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if event_ids.is_empty() {
        return Err(OpError::new("missing_event_ids", "event_ids is required"));
    }
    if event_ids.len() > MAX_TURN_EVENTS {
        return Err(OpError::new(
            "invalid_event_ids",
            format!("event_ids cannot contain more than {MAX_TURN_EVENTS} entries"),
        ));
    }
    // Native credentials authorize one turn, including completion retries. Check
    // this before reading or appending a receipt. The existing receipt/active-turn
    // checks below enforce that turn's exact event IDs and their order.
    if request
        .args
        .get("_cccc_web_binding")
        .is_some_and(|binding| match binding["transport"].as_str() {
            Some("grok_webhook") => binding["grok_turn_id"].as_str() != Some(turn_id.as_str()),
            Some("mcp_events") => binding["dots_turn_id"].as_str() != Some(turn_id.as_str()),
            _ => false,
        })
    {
        return Err(OpError::new(
            "permission_denied",
            "The completion must belong to the credential's original turn",
        ));
    }
    let delivery_id = string_arg(request, "delivery_id")
        .filter(|value| !value.is_empty())
        .or_else(|| (request.op == "runtime_complete_turn").then(|| format!("runtime:{turn_id}")))
        .ok_or_else(|| OpError::new("missing_delivery_id", "delivery_id is required"))?;
    let completion = super::runtime_completion::Completion {
        turn_id: turn_id.clone(),
        event_ids: event_ids.clone(),
        status,
        delivery_id,
    };
    if let Some(receipt) =
        super::runtime_completion::find(home, &group.group_id, &actor_id, &completion)?
    {
        return finish_completion(home, &group, &actor_id, &completion, receipt, request);
    }
    if active_turn_id.is_empty() || turn_id != active_turn_id {
        return Err(OpError::new(
            "stale_turn",
            "turn_id does not match the actor's active structured turn",
        ));
    }
    let active_event_ids = active_state["active_event_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if event_ids != active_event_ids {
        return Err(OpError::new(
            "completion_conflict",
            "event_ids do not match the actor's active structured turn",
        ));
    }
    for event_id in &event_ids {
        let delivery =
            crate::ops::runtime_delivery::latest_state(home, &group.group_id, &actor_id, event_id)?;
        if !delivery.is_some_and(|(state, _)| matches!(state.as_str(), "accepted" | "ambiguous")) {
            return Err(OpError::new(
                "turn_not_delivered",
                format!("event was not handed to this runtime: {event_id}"),
            ));
        }
    }
    let receipt = super::runtime_completion::append(home, &group.group_id, &actor_id, &completion)?;
    finish_completion(home, &group, &actor_id, &completion, receipt, request)
}

pub(super) fn finish_completion(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    completion: &super::runtime_completion::Completion,
    receipt: Event,
    request: &DaemonRequest,
) -> OpResult {
    if group
        .actors
        .iter()
        .any(|a| a.id == actor_id && a.runtime == cccc_contracts::ActorRuntime::ChatgptDots)
    {
        super::dots_events::record_completed(
            home,
            group,
            actor_id,
            completion,
            request.op == "dots_work_control"
                && string_arg(request, "by").as_deref() == Some("user"),
        )?;
    }
    super::grok_webhook::completed(home, group, actor_id, completion)?;
    let runtime = actor_state(home, &group.group_id, actor_id)?;
    let owns_active_projection =
        runtime["active_turn_id"].as_str() == Some(completion.turn_id.as_str());
    if owns_active_projection {
        set_runtime_status(home, group, actor_id, "waiting", "", "", &[])?;
    }
    object(json!({
        "status":completion.status,
        "turn_id":completion.turn_id,
        "delivery_id":completion.delivery_id,
        "completion_event":receipt,
        "processed_event_ids":completion.event_ids,
        "followup_delivery_scheduled":false,
        "summary":string_arg(request,"summary").unwrap_or_default()
    }))
}

fn record_browser_delivery(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let (group, actor_id) = group_actor(home, request)?;
    let actor = require_web_model_actor(&group, &actor_id)?;
    if actor.runtime == cccc_contracts::ActorRuntime::GrokWebModel {
        return Err(OpError::new(
            "grok_event_required",
            "Grok has no browser delivery",
        ));
    }
    if actor.runtime == cccc_contracts::ActorRuntime::ChatgptDots {
        return Err(OpError::new(
            "dots_requires_events",
            "Dots has no browser delivery",
        ));
    }
    let by = string_arg(request, "by").unwrap_or_else(|| actor_id.clone());
    if by != actor_id {
        return Err(OpError::new(
            "permission_denied",
            "browser delivery records must be written by the runtime actor",
        ));
    }
    if request.args.contains_key("cursor_committed") {
        return Err(OpError::new(
            "unsupported_field",
            "browser delivery observations do not mutate the Mail cursor",
        ));
    }
    let turn_id = required_arg(request, "turn_id")?;
    let delivery_id = required_arg(request, "delivery_id")?;
    let event_ids = normalized_required_event_ids(request)?;
    let ledger_path = GroupStore::new(home.clone())
        .map_err(OpError::io)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    ledger::inspect(&ledger_path, |events, _| {
        for event_id in &event_ids {
            let Some(event) = events.iter().find(|event| event.id == *event_id) else {
                return Err(OpError::new(
                    "event_not_found",
                    format!("event not found: {event_id}"),
                ));
            };
            if !matches!(event.kind.as_str(), "chat.message" | "system.notify")
                || !event_targets_actor(&group, event, &actor_id)
            {
                return Err(OpError::new(
                    "event_not_for_actor",
                    format!("event is not addressed to actor: {actor_id}"),
                ));
            }
        }
        Ok::<_, OpError>(())
    })
    .map_err(OpError::io)??;
    let browser_delivery = parse_browser_delivery(request)?
        .ok_or_else(|| OpError::new("missing_browser_delivery", "browser_delivery is required"))?;
    let event = super::runtime_completion::append_browser_delivery(
        home,
        &group.group_id,
        &actor_id,
        &turn_id,
        &event_ids,
        &delivery_id,
        &browser_delivery,
    )?;
    let reason = browser_delivery["detail"].as_str().unwrap_or_default();
    let runtime_outcome = match browser_delivery["state"].as_str().unwrap_or_default() {
        "submitted" | "bound" => Some((
            "accepted",
            crate::ops::runtime_delivery::DeliveryOutcome::Accepted(Some(
                cccc_contracts::event::DeliveryEvidence::ChannelAccepted,
            )),
        )),
        "ambiguous" => Some((
            "ambiguous",
            crate::ops::runtime_delivery::DeliveryOutcome::Ambiguous(reason),
        )),
        "failed" => Some((
            "failed",
            crate::ops::runtime_delivery::DeliveryOutcome::Failed(reason),
        )),
        "submitting" | "pending" | "" => None,
        _ => None,
    };
    if let Some((runtime_state, outcome)) = runtime_outcome {
        for source_event_id in &event_ids {
            let latest = crate::ops::runtime_delivery::latest_state(
                home,
                &group.group_id,
                &actor_id,
                source_event_id,
            )?;
            // Work settled as uncertain stays out of the queue, whatever a late
            // report of the same attempt says.
            if latest.as_ref().is_some_and(|(state, _)| {
                state == runtime_state || (state == "ambiguous" && runtime_state == "failed")
            }) {
                continue;
            }
            crate::ops::runtime_delivery::append_state(
                home,
                &group.group_id,
                &actor_id,
                &actor.created_at,
                source_event_id,
                "web_model_browser",
                outcome,
            )?;
        }
        if let Some(notice) = take_turn_notice(home, &group.group_id, &actor_id, &turn_id)
            && runtime_state == "accepted"
        {
            notice.delivered();
        }
        // A failed batch is over: holding its turn would stop everything behind it.
        if runtime_state == "failed"
            && actor_state(home, &group.group_id, &actor_id)?["active_turn_id"] == turn_id.as_str()
        {
            set_runtime_status(home, &group, &actor_id, "waiting", "", "", &[])?;
        }
    }
    object(json!({"event":event}))
}

fn normalized_required_event_ids(request: &DaemonRequest) -> Result<Vec<String>, OpError> {
    let raw = request.args.get("event_ids").and_then(Value::as_array);
    if raw.is_some_and(|items| items.iter().any(|item| !item.is_string())) {
        return Err(OpError::new(
            "invalid_event_ids",
            "event_ids must contain only strings",
        ));
    }
    let event_ids = raw
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if event_ids.is_empty() {
        return Err(OpError::new("missing_event_ids", "event_ids is required"));
    }
    if event_ids.len() > MAX_TURN_EVENTS {
        return Err(OpError::new(
            "invalid_event_ids",
            format!("event_ids cannot contain more than {MAX_TURN_EVENTS} entries"),
        ));
    }
    Ok(event_ids)
}

fn parse_browser_delivery(request: &DaemonRequest) -> Result<Option<Value>, OpError> {
    let Some(raw) = request.args.get("browser_delivery") else {
        return Ok(None);
    };
    let Some(raw) = raw.as_object() else {
        return Err(OpError::new(
            "invalid_browser_delivery",
            "browser_delivery must be an object",
        ));
    };
    let state = raw
        .get("state")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !matches!(
        state,
        "submitting" | "submitted" | "bound" | "pending" | "ambiguous" | "failed"
    ) {
        return Err(OpError::new(
            "invalid_browser_delivery_state",
            "browser delivery state must be submitting, submitted, bound, pending, ambiguous, or failed",
        ));
    }
    let detail = raw
        .get("detail")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(4096)
        .collect::<String>();
    let mut normalized = json!({"state":state,"detail":detail});
    for field in [
        "provider",
        "target_url",
        "bound_conversation_url",
        "pending_conversation_url",
        "auto_bind_new_chat",
        "resolved_pending_new_chat",
    ] {
        if let Some(value) = raw.get(field) {
            normalized[field] = value.clone();
        }
    }
    Ok(Some(normalized))
}

fn group_actor(home: &HomeLayout, request: &DaemonRequest) -> Result<(GroupDoc, String), OpError> {
    let group_id = required_arg(request, "group_id")?;
    let actor_id = first_non_blank_arg(request, &["actor_id", "by"])
        .ok_or_else(|| OpError::new("invalid_args", "actor_id is required"))?;
    let group = GroupStore::new(home.clone())
        .map_err(OpError::io)?
        .load(&group_id)
        .map_err(OpError::not_found)?;
    Ok((group, actor_id))
}

fn actor<'a>(group: &'a GroupDoc, actor_id: &str) -> Result<&'a cccc_contracts::Actor, OpError> {
    group
        .actors
        .iter()
        .find(|actor| actor.id == actor_id)
        .ok_or_else(|| OpError::new("actor_not_found", format!("actor not found: {actor_id}")))
}

pub(super) fn actor_state(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> Result<Value, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    Ok(integration_state::group_get(&store, group_id, KEY)
        .map_err(OpError::io)?
        .get(actor_id)
        .cloned()
        .unwrap_or(Value::Null))
}

/// Elapsed time since the matching private execution was claimed. Canonical
/// ownership remains authoritative; a missing or mismatched projection does
/// not establish when the current turn began.
pub(super) fn active_turn_elapsed_seconds(
    runtime: &Value,
    execution: &Value,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<u64> {
    let turn_id = runtime["active_turn_id"]
        .as_str()
        .filter(|id| !id.is_empty())?;
    if execution["turn_id"].as_str() != Some(turn_id)
        || !matches!(execution["state"].as_str(), Some("active" | "interrupted"))
    {
        return None;
    }
    let claimed = chrono::DateTime::parse_from_rfc3339(execution["claimed_at"].as_str()?).ok()?;
    now.signed_duration_since(claimed)
        .to_std()
        .ok()
        .map(|duration| duration.as_secs())
}

fn update_actor_state<T>(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    change: impl FnOnce(&mut Value) -> io::Result<T>,
) -> Result<T, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    integration_state::group_update(&store, group_id, KEY, |value| {
        if !value.is_object() {
            *value = json!({});
        }
        let states = value.as_object_mut().expect("runtime state initialized");
        change(states.entry(actor_id).or_insert(Value::Null))
    })
    .map_err(OpError::io)
}

fn ensure_state(state: &mut Value, group: &GroupDoc, actor_id: &str) {
    if state.is_null() {
        *state = default_state(group, actor_id);
    }
}

fn default_state(group: &GroupDoc, actor_id: &str) -> Value {
    let enabled = actor(group, actor_id).is_ok_and(|actor| actor.enabled);
    json!({
        "group_id":group.group_id,
        "actor_id":actor_id,
        "status":if enabled {"idle"} else {"stopped"},
        "task_id":null,
        "last_message_id":"",
        "active_turn_id":"",
        "latest_event_id":"",
        "active_event_ids":[],
        "updated_at":utc_now()
    })
}

fn set_runtime_status(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    status: &str,
    active_turn_id: &str,
    latest_event_id: &str,
    event_ids: &[String],
) -> Result<(), OpError> {
    update_actor_state(home, &group.group_id, actor_id, |state| {
        ensure_state(state, group, actor_id);
        state["status"] = json!(status);
        state["active_turn_id"] = json!(active_turn_id);
        state["latest_event_id"] = json!(latest_event_id);
        state["active_event_ids"] = json!(event_ids);
        state["updated_at"] = json!(utc_now());
        Ok(())
    })
}

/// Record a native headless turn without taking the runner's turn lock. The
/// turn end is written only when a terminal event settles the turn, so a later
/// start or idle write cannot move it.
pub(super) fn record_headless_turn(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    status: &str,
    turn_id: &str,
    event_id: &str,
    error: Option<&Value>,
) -> Result<(), OpError> {
    let now = utc_now();
    let ended = status == "idle" && !event_id.is_empty();
    update_actor_state(home, &group.group_id, actor_id, |state| {
        ensure_state(state, group, actor_id);
        let working = status == "working";
        state["status"] = json!(status);
        state["active_turn_id"] = json!(if working { turn_id } else { "" });
        state["latest_event_id"] = json!(event_id);
        state["active_event_ids"] = if working {
            json!([event_id])
        } else {
            json!([])
        };
        state["task_id"] = Value::Null;
        state["updated_at"] = json!(now);
        state["last_turn_error"] = error.cloned().unwrap_or(Value::Null);
        if ended {
            state["last_turn_end"] = json!(now);
        }
        Ok(())
    })
}

/// A daemon restart ends any turn the previous daemon owned. DeepSeek writes
/// its state before the terminal event, so a restart can leave `working`
/// persisted with no owner left to finish it.
pub(super) fn reset_deepseek_turn_on_restart(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
) -> Result<(), OpError> {
    let state = actor_state(home, &group.group_id, actor_id)?;
    if state["status"] != "working" {
        return Ok(());
    }
    let now = utc_now();
    update_actor_state(home, &group.group_id, actor_id, |state| {
        ensure_state(state, group, actor_id);
        state["status"] = json!("idle");
        state["active_turn_id"] = json!("");
        state["latest_event_id"] = json!("");
        state["active_event_ids"] = json!([]);
        state["task_id"] = Value::Null;
        state["updated_at"] = json!(now);
        state["last_turn_end"] = json!(now);
        state["last_turn_error"] = json!({
            "code": "daemon_restart",
            "message": "DeepSeek turn ended when the daemon restarted"
        });
        Ok(())
    })
}

/// Whether the stored state already holds what an idle poll would write.
fn idle_state_recorded(state: &Value) -> bool {
    state["status"] == "waiting"
        && state["active_turn_id"] == ""
        && state["latest_event_id"] == ""
        && state["active_event_ids"]
            .as_array()
            .is_some_and(Vec::is_empty)
        && state["updated_at"]
            .as_str()
            .is_some_and(|at| !at.is_empty())
}

/// The batch a browser left staged, as it was claimed: the limit of this request
/// and later Mail state must not change it. Anything that no longer matches
/// leaves the turn as it is.
fn staged_batch(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    state: &Value,
) -> Result<Option<Vec<Event>>, OpError> {
    let event_ids = state["active_event_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    for event_id in &event_ids {
        let claim =
            crate::ops::runtime_delivery::latest_state(home, &group.group_id, actor_id, event_id)?;
        if !claim.is_some_and(|(state, transport)| {
            state == "claimed" && transport == "web_model_browser"
        }) {
            return Ok(None);
        }
    }
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let ledger_path = store.ledger_path(&group.group_id).map_err(OpError::io)?;
    let batch = ledger::inspect(&ledger_path, |events, _| {
        event_ids
            .iter()
            .map(|id| events.iter().find(|event| event.id == *id).cloned())
            .collect::<Option<Vec<_>>>()
    })
    .map_err(OpError::io)?;
    Ok(batch.filter(|events| !events.is_empty()))
}

/// A restart can settle browser claims without releasing their active turn.
/// Report only batches with exclusively terminal browser evidence: a pull
/// owner or a browser still holding its claim must finish its own turn.
fn browser_turn_needs_review(
    home: &HomeLayout,
    group: &GroupDoc,
    actor_id: &str,
    state: &Value,
) -> Result<bool, OpError> {
    let Some(event_ids) = state["active_event_ids"]
        .as_array()
        .filter(|ids| !ids.is_empty())
    else {
        return Ok(false);
    };
    let actor_ids = [actor_id.to_owned()];
    for event_id in event_ids {
        let Some(event_id) = event_id.as_str().filter(|id| !id.is_empty()) else {
            return Ok(false);
        };
        let state = inbox::delivery_states(home, group, &actor_ids, event_id)
            .map_err(OpError::io)?
            .remove(actor_id);
        if !state.is_some_and(|(state, transport)| {
            transport == "web_model_browser" && matches!(state.as_str(), "ambiguous" | "failed")
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Pull takes work only from an Actor nothing else serves. A push owner running
/// from before a saved change keeps the work, and a pending switch holds it.
pub(super) fn pull_admitted(group: &GroupDoc, actor: &Actor) -> bool {
    cccc_core::runtime_switches::pending_for(group, actor).is_none()
        && super::actor_runtime::delivery_owner(&group.group_id, &actor.id)
            .is_ok_and(|owner| owner.is_none())
}

/// Before a switch commits, close the turn its old owner held. Work that never
/// left CCCC goes back to the queue. Work that may be with the old owner stays
/// out of it, for the new owner to review: a browser writes its fence before it
/// submits, and a pull turn was handed over when claimed. The ledger goes first.
pub(super) fn settle_active_turn(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
) -> Result<(), OpError> {
    let state = actor_state(home, &group.group_id, &actor.id)?;
    let active_turn = state["active_turn_id"].as_str().unwrap_or_default();
    if active_turn.is_empty() {
        return Ok(());
    }
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let targets =
        integration_state::group_get(&store, &group.group_id, "web_model_browser_targets")
            .map_err(OpError::io)?;
    let fenced = targets[&actor.id]["last_delivery_turn_id"].as_str() == Some(active_turn);
    let event_ids = state["active_event_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    for event_id in event_ids {
        let Some((delivery, transport)) =
            crate::ops::runtime_delivery::latest_state(home, &group.group_id, &actor.id, event_id)?
        else {
            continue;
        };
        let outcome = match delivery.as_str() {
            "claimed" if !fenced => crate::ops::runtime_delivery::DeliveryOutcome::Unsubmitted(
                "the member's runtime was switched before this was submitted",
            ),
            "claimed" | "accepted" => crate::ops::runtime_delivery::DeliveryOutcome::Ambiguous(
                "the member's runtime was switched while this was with its previous owner",
            ),
            _ => continue,
        };
        crate::ops::runtime_delivery::append_state(
            home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            event_id,
            &transport,
            outcome,
        )?;
    }
    set_runtime_status(home, group, &actor.id, "waiting", "", "", &[])
}

fn turn_id(group_id: &str, actor_id: &str, event_ids: &[String]) -> String {
    let digest = Sha256::digest(
        serde_json::to_vec(&json!({"group_id":group_id,"actor_id":actor_id,"event_ids":event_ids}))
            .unwrap_or_default(),
    );
    format!("webturn:{actor_id}:{digest:x}")[..actor_id.len() + 29].to_owned()
}

fn coalesced_text(
    home: &HomeLayout,
    group: &GroupDoc,
    messages: &[Event],
    actor_id: &str,
) -> String {
    super::actor_delivery_render::render_batch_with_mail_context(home, group, actor_id, messages)
        .unwrap_or_default()
}

#[cfg(test)]
mod active_turn_elapsed_tests {
    use super::*;

    #[test]
    fn elapsed_requires_matching_active_execution_and_a_valid_past_claim_time() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-29T06:00:00Z")
            .expect("fixture time")
            .to_utc();
        let runtime = json!({"active_turn_id":"turn-a", "updated_at":"2026-10-29T05:59:59Z"});
        let execution =
            json!({"turn_id":"turn-a", "state":"active", "claimed_at":"2026-10-29T03:00:00Z"});
        assert_eq!(
            active_turn_elapsed_seconds(&runtime, &execution, now),
            Some(10_800)
        );
        let mut interrupted = execution.clone();
        interrupted["state"] = json!("interrupted");
        assert_eq!(
            active_turn_elapsed_seconds(&runtime, &interrupted, now),
            Some(10_800)
        );
        for invalid in [
            json!({"turn_id":"turn-b", "state":"active", "claimed_at":"2026-10-29T03:00:00Z"}),
            json!({"turn_id":"turn-a", "state":"completed", "claimed_at":"2026-10-29T03:00:00Z"}),
            json!({"turn_id":"turn-a", "state":"active"}),
            json!({"turn_id":"turn-a", "state":"active", "claimed_at":"invalid"}),
            json!({"turn_id":"turn-a", "state":"active", "claimed_at":"2026-10-29T06:00:00.001Z"}),
        ] {
            assert_eq!(active_turn_elapsed_seconds(&runtime, &invalid, now), None);
        }
        assert_eq!(
            active_turn_elapsed_seconds(&json!({"active_turn_id":""}), &execution, now),
            None
        );
    }
}

#[cfg(test)]
mod web_instruction_session_tests {
    use super::*;

    /// A Web session is one per workspace, so a line accepted in one workspace
    /// does not advance the record in another; native sessions do (see
    /// instruction_files). Dropping the workspace from the Web session fails this.
    #[test]
    fn a_web_session_in_another_workspace_is_told_separately() {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let mut roots = Vec::new();
        for name in ["repo/a", "repo/b"] {
            let dir = temp.path().join(name);
            std::fs::create_dir_all(&dir).expect("workspace");
            roots.push(dir.canonicalize().expect("canonical workspace"));
        }
        let shared = temp.path().join("repo/AGENTS.md");
        std::fs::write(&shared, "1").expect("write");
        let mut actor = Actor::new("w1");
        actor.generation = "gen-1".into();
        let at = |root: &Path| {
            crate::ops::instruction_files::check(
                &home,
                "g1",
                &actor,
                &web_instruction_session(root),
                root,
            )
        };
        assert!(at(&roots[0]).is_none(), "first sight of a");
        assert!(at(&roots[1]).is_none(), "first sight of b");
        std::fs::write(&shared, "2").expect("write");
        at(&roots[1]).expect("b reports the change").delivered();
        assert!(at(&roots[0]).is_some(), "a still reports it");
    }
}
