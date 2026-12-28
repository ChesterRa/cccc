use cccc_client::DaemonClient;
use cccc_core::context::{RECOVERY_NOTES_CHARS, RECOVERY_OUTCOME_CHARS, preview_text as trim_text};
use cccc_core::{GroupDoc, HomeLayout, group_scope};
use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

use crate::ToolCallError;
use crate::router::daemon;

const RECOVERY_TOKEN_BUDGET: usize = 1_100;
const CONSTRAINT_ALLOWANCE: usize = 2 * 1024;
const STALE_AFTER_SECONDS: i64 = 20 * 60;
const MAX_LISTED_SKILLS: usize = 8;
const MAX_RECOMMENDED_ENTRIES: usize = 24;
const MAX_RECOMMENDED_BYTES: usize = 3072;
const MAX_USE_WHEN_CHARS: usize = 96;
const MAX_REQUIREMENTS_CHARS: usize = 90;
const RECOMMENDED_NOTE: &str = "Entries are optional; listing does not enable them. Search an exact ID with cccc_capability_search to check requirements and limitations before use. Use cccc_capability_use(capability_id=...) to enable an MCP or read a skill. Meet setup requirements first. Keep your own tools when they fit. Roles apply only to the stated use case.";
const RECOMMENDED_SEARCH: &str = "cccc_capability_search(query=...) by name or a short word";

pub(crate) async fn build(
    home: &HomeLayout,
    client: &DaemonClient,
    args: Map<String, Value>,
) -> Result<Value, ToolCallError> {
    crate::local_tools::revalidate(home, &args)?;
    let group_id = string_value(args.get("group_id"))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "group_id is required".to_owned())?;
    // actor_id can be a model-selected target on other tools. Bootstrap always
    // reports and reads the authenticated caller, just like local execution.
    let actor_id = string_value(args.get("by"))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "user".into());
    let binding = args.get("_cccc_web_binding");
    let native_binding = args.get("_cccc_native_binding");
    let inbox_limit = args
        .get("inbox_limit")
        .and_then(Value::as_u64)
        .unwrap_or(50)
        .clamp(1, 200) as usize;
    let group_result = daemon(
        client,
        "group_show",
        request_args(&group_id, &actor_id, binding, native_binding),
    )
    .await?;
    let group: GroupDoc = serde_json::from_value(
        group_result
            .get("group")
            .cloned()
            .ok_or("group_show returned no group")?,
    )
    .map_err(|error| format!("group_show returned an invalid group: {error}"))?;

    let actors_result = daemon(
        client,
        "actor_list",
        request_args(&group_id, &actor_id, binding, native_binding),
    )
    .await?;
    let actors = actors_result
        .get("actors")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();

    // Rank the complete list, without a second copy of the tasks in the board.
    let mut context_args = request_args(&group_id, &actor_id, binding, native_binding);
    context_args.insert("detail".into(), json!("summary"));
    // Recovery ranks open tasks only; a daemon that predates the hint ignores it.
    context_args.insert("read_for".into(), json!("bootstrap"));
    let context = daemon(client, "context_get", context_args).await?;

    let mut inbox_args = request_args(&group_id, &actor_id, binding, native_binding);
    inbox_args.insert(
        "limit".into(),
        json!(inbox_limit.saturating_add(1).min(200)),
    );
    let inbox = daemon(client, "inbox_peek", inbox_args).await?;

    let recovery_pack = build_recovery_pack(&context, &actor_id, Utc::now());
    let context_hygiene = recovery_pack
        .get("context_hygiene")
        .cloned()
        .unwrap_or_else(|| missing_hygiene(&actor_id));

    let mut payload = assemble_payload(
        build_session(
            &group,
            actors,
            &actor_id,
            group_result
                .get("effective_scope")
                .cloned()
                .unwrap_or_else(|| json!({})),
        ),
        build_recovery(&recovery_pack),
        build_inbox_preview(&inbox, inbox_limit),
        context_hygiene,
    );
    if native_binding.is_some() {
        name_group_in_examples(&mut payload, &group_id);
    }
    if let Ok(store) = cccc_core::GroupStore::new(home.clone())
        && let Ok(group) = store.load(&group_id)
        && let Ok(Some(mut pending)) =
            cccc_core::inbox::tool_mail_pending_summary(home, &group, &actor_id)
    {
        let source = native_binding.and_then(|binding| binding["source_id"].as_str());
        name_group_in_mail_read(&mut pending, &group_id, source);
        payload["mail_pending"] = pending;
    }
    // Bootstrap must survive a failed read; the agent only misses the capability lists.
    let capabilities = daemon(
        client,
        "capability_state",
        request_args(&group_id, &actor_id, binding, native_binding),
    )
    .await
    .unwrap_or_default();
    let skills = available_skills(&capabilities);
    // A skill the agent already sees in available_skills is not listed twice.
    let listed = skills
        .as_ref()
        .and_then(|skills| skills["skills"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|skill| skill["capability_id"].as_str().map(str::to_owned))
        .collect::<HashSet<_>>();
    if let Some(skills) = skills {
        payload["available_skills"] = skills;
    }
    if let Some(recommended) = recommended(&capabilities, &listed) {
        payload["recommended"] = recommended;
    }
    crate::local_tools::revalidate(home, &args)?;
    Ok(payload)
}

/// The skills this agent may use, assigned ones first. An assigned skill counts before
/// the agent restarts, since using it enables it. The agent is told only that they
/// exist: their rules can be long, and most tasks need none of them.
fn available_skills(capabilities: &Map<String, Value>) -> Option<Value> {
    let mut seen = std::collections::BTreeSet::new();
    let skills = ["autoload_skills", "active_capsule_skills"]
        .iter()
        .filter_map(|key| capabilities.get(*key).and_then(Value::as_array))
        .flatten()
        .filter(|skill| seen.insert(skill["capability_id"].to_string()))
        .collect::<Vec<_>>();
    if skills.is_empty() {
        return None;
    }
    let listed = skills
        .iter()
        .take(MAX_LISTED_SKILLS)
        .map(|skill| {
            let description = skill["description_short"].as_str().unwrap_or_default();
            json!({
                "capability_id": skill["capability_id"],
                "name": skill["name"],
                "description": description.chars().take(160).collect::<String>(),
            })
        })
        .collect::<Vec<_>>();
    let mut result = json!({
        "skills": listed,
        "note": "For the tasks they fit. cccc_capability_use(capability_id=...) returns a skill's rules in capsule_text.",
    });
    if skills.len() > MAX_LISTED_SKILLS {
        result["omitted"] = json!({
            "count": skills.len() - MAX_LISTED_SKILLS,
            "list": "cccc_capability_use(tool_name=\"cccc_capability_state\")",
        });
    }
    Some(result)
}

/// Every release recommendation this agent might use, one line each: its role, exact ID and
/// first use case, and what it still needs. Blocked and unsupported entries are left out, and so
/// are skills already in available_skills. needs_setup and unknown entries stay, marked with their
/// requirements: an option the agent cannot use yet is still one it should know about. Pending
/// entries come first, then primaries, then alternatives in manifest order. Both bounds (entries,
/// and the compact JSON size of the whole section) keep the packet small however long the catalog
/// grows; the omitted count says how many eligible entries were left out.
fn recommended(capabilities: &Map<String, Value>, listed: &HashSet<String>) -> Option<Value> {
    let entries = capabilities.get("recommended")?.as_array()?;
    let mut seen = HashSet::new();
    let items = cccc_core::capability_recommendations::for_member(entries)
        .into_iter()
        .filter(|entry| {
            entry["capability_id"]
                .as_str()
                .is_some_and(|id| !listed.contains(id) && seen.insert(id.to_owned()))
        })
        .filter_map(index_item)
        .collect::<Vec<_>>();
    if items.is_empty() {
        return None;
    }
    let eligible = items.len();
    let mut lines = items
        .into_iter()
        .take(MAX_RECOMMENDED_ENTRIES)
        .collect::<Vec<_>>();
    // Whole lines leave from the end until the section fits, so an ID is never cut. The note and
    // the omitted object alone stay far below the bound.
    let mut section = index_section(&lines, eligible);
    while section.to_string().len() > MAX_RECOMMENDED_BYTES && lines.pop().is_some() {
        section = index_section(&lines, eligible);
    }
    Some(section)
}

fn index_section(lines: &[String], eligible: usize) -> Value {
    let mut section = json!({"lines": lines, "note": RECOMMENDED_NOTE});
    if eligible > lines.len() {
        section["omitted"] = json!({
            "count": eligible - lines.len(),
            "search": RECOMMENDED_SEARCH,
        });
    }
    section
}

/// Format a member recommendation without copying its full rules.
fn index_item(entry: &Value) -> Option<String> {
    let for_you = &entry["for_you"];
    let id = entry["capability_id"].as_str()?;
    // A role applies to the use case on its line, never to the catalog as a whole.
    let primary = entry["recommendation"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item["role"] == "primary"));
    let role = if primary { "primary" } else { "alternative" };
    let mut text = match entry["use_when"].get(0).and_then(Value::as_str) {
        Some(when) if !when.trim().is_empty() => {
            format!("[{role}] {id} ({})", trim_text(when, MAX_USE_WHEN_CHARS))
        }
        _ => format!("[{role}] {id}"),
    };
    let requirements = |label: &str| match entry["requirements_summary"].as_str() {
        Some(requires) if !requires.trim().is_empty() => {
            format!("{label}: {}", trim_text(requires, MAX_REQUIREMENTS_CHARS))
        }
        _ => label.to_owned(),
    };
    let pending = for_you["activation_pending"] == true;
    let mut marks = Vec::new();
    if for_you["enabled"] == true {
        marks.push("enabled".to_owned());
    }
    match for_you["availability"].as_str() {
        // Discovery with the agent's own credential has yet to be tried, which
        // says nothing about whether it will succeed.
        Some("compatible") if pending => marks.push("discovery pending".to_owned()),
        Some("compatible") => {}
        // CCCC cannot see the agent's own tools, so it cannot say what is missing.
        Some("unknown") => marks.push(requirements("check requirements")),
        Some("needs_setup") => marks.push(requirements("setup required")),
        _ => return None,
    }
    if !marks.is_empty() {
        text.push_str(&format!(" [{}]", marks.join("; ")));
    }
    Some(text)
}

fn assemble_payload(
    session: Value,
    recovery: Value,
    inbox_preview: Value,
    context_hygiene: Value,
) -> Value {
    json!({
        "session": session,
        "recovery": recovery,
        "inbox_preview": inbox_preview,
        "context_hygiene": context_hygiene,
        "next_calls": {
            "help": "cccc_help()  # when a CCCC route or state boundary is unclear",
            "context_get": "cccc_context_get(detail=\"overview\")  # brief, agent states",
            "tasks": "cccc_task()  # recovery is a preview. Page open tasks as needed and read task_id before acting on a handoff.",
            "connect": "cccc_connect()  # discover accessible remote Groups/Actors; use both instance_id and target_group_id for an external_groups entry",
            "inbox_read": "cccc_inbox_read()",
        }
    })
}

/// A native session has no Group of its own to fall back on, so the calls
/// bootstrap suggests to it name the Group.
fn name_group_in_examples(payload: &mut Value, group_id: &str) {
    if let Some(calls) = payload["next_calls"].as_object_mut() {
        calls
            .values_mut()
            .for_each(|example| name_group_in_call(example, group_id));
    }
    for key in [
        "update_command",
        "execution_update_command",
        "mind_context_update_command",
    ] {
        if let Some(example) = payload["context_hygiene"].get_mut(key) {
            name_group_in_call(example, group_id);
        }
    }
}

/// A native session on this host names its Group in every call, so its suggested Mail read
/// does too. A session on another computer selects this Hub with hub_id, so its hint stays.
pub(crate) fn name_group_in_mail_read(
    pending: &mut Value,
    group_id: &str,
    native_source: Option<&str>,
) {
    if native_source.is_some_and(|source| !cccc_core::session_nodes::is_remote_source(source))
        && let Some(action) = pending.get_mut("action")
    {
        name_group_in_call(action, group_id);
    }
}

fn name_group_in_call(example: &mut Value, group_id: &str) {
    if let Some((tool, arguments)) = example.as_str().and_then(|call| call.split_once('(')) {
        let separator = if arguments.starts_with(')') { "" } else { ", " };
        *example = json!(format!(
            "{tool}(group_id=\"{group_id}\"{separator}{arguments}"
        ));
    }
}

fn request_args(
    group_id: &str,
    actor_id: &str,
    binding: Option<&Value>,
    native_binding: Option<&Value>,
) -> Map<String, Value> {
    let mut args = Map::from_iter([
        ("group_id".into(), Value::String(group_id.to_owned())),
        ("actor_id".into(), Value::String(actor_id.to_owned())),
        ("by".into(), Value::String(actor_id.to_owned())),
    ]);
    if let Some(binding) = binding {
        args.insert("_cccc_web_binding".into(), binding.clone());
    }
    if let Some(binding) = native_binding {
        args.insert("_cccc_native_binding".into(), binding.clone());
    }
    args
}

fn build_session(
    group: &GroupDoc,
    actors: &[Value],
    actor_id: &str,
    effective_scope: Value,
) -> Value {
    let actor = actors
        .iter()
        .filter_map(Value::as_object)
        .find(|actor| actor.get("id").and_then(Value::as_str) == Some(actor_id));
    let active_scope = group_scope::effective_scope(group, None).map_or_else(
        || json!({}),
        |scope| {
            json!({
                "scope_key": scope.scope_key,
                "path": cccc_runtime::compatible_path(std::path::Path::new(&scope.url)),
            })
        },
    );
    let members = actors
        .iter()
        .map(|member| {
            let mut summary = json!({
                "actor_id": member["id"],
                "runtime": member["runtime"],
                "role": member["role"],
                "enabled": member["enabled"],
            });
            if let Some(source_id) = member
                .get("external_session_id")
                .and_then(Value::as_str)
                .filter(|source_id| !source_id.is_empty())
            {
                summary["source_id"] = json!(source_id);
            }
            summary
        })
        .collect::<Vec<_>>();

    json!({
        "group_id": group.group_id,
        "group_title": if group.title.trim().is_empty() { &group.group_id } else { group.title.trim() },
        "actor_id": actor_id,
        "role": actor.and_then(|item| string_value(item.get("role"))).unwrap_or_default(),
        "runner": actor.and_then(|item| string_value(item.get("runner"))).unwrap_or_default(),
        "members": members,
        "active_scope": active_scope,
        "effective_scope": effective_scope,
    })
}

fn build_recovery_pack(context: &Map<String, Value>, actor_id: &str, now: DateTime<Utc>) -> Value {
    let actor_state = context
        .get("agent_states")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .find(|state| state.get("id").and_then(Value::as_str) == Some(actor_id));
    let raw_hot = actor_state
        .and_then(|state| state.get("hot"))
        .and_then(Value::as_object);
    let raw_warm = actor_state
        .and_then(|state| state.get("warm"))
        .and_then(Value::as_object);
    let hot = slim_hot(raw_hot);
    let warm = slim_warm(raw_warm);
    let coordination = context.get("coordination").and_then(Value::as_object);
    let brief = coordination
        .and_then(|value| value.get("brief"))
        .and_then(Value::as_object);
    let tasks = coordination
        .and_then(|value| value.get("tasks"))
        .and_then(Value::as_array)
        .map(Vec::as_slice);
    let current = raw_hot
        .and_then(|state| state.get("active_task_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let (assigned_active, attention, current_open) =
        task_slice(tasks.unwrap_or_default(), actor_id, current);
    let task_not_open = current.is_some()
        && tasks.is_some()
        && context.get("truncated") != Some(&Value::Bool(true))
        && !current_open;
    let updated_at = actor_state
        .and_then(|state| state.get("updated_at"))
        .cloned()
        .unwrap_or(Value::Null);
    let hygiene = evaluate_hygiene(actor_id, raw_hot, raw_warm, actor_state, task_not_open, now);

    let pack = json!({
        "agent_state": {
            "id": actor_state.and_then(|state| state.get("id")).cloned().unwrap_or_else(|| Value::String(actor_id.to_owned())),
            "hot": hot,
            "warm": warm,
            "mind_context_mini": mind_context_mini(raw_warm),
            "updated_at": updated_at,
        },
        "coordination_brief": clean_object(Map::from_iter([
            ("objective".into(), trimmed_value(brief.and_then(|value| value.get("objective")), 180)),
            ("current_focus".into(), trimmed_value(brief.and_then(|value| value.get("current_focus")), 180)),
            (
                "constraints".into(),
                Value::Array(Vec::new()),
            ),
            ("project_brief".into(), trimmed_value(brief.and_then(|value| value.get("project_brief")), 260)),
            ("project_brief_stale".into(), Value::Bool(brief.and_then(|value| value.get("project_brief_stale")).and_then(Value::as_bool).unwrap_or(false))),
            // When the brief itself was last edited, so a reader can see an old brief. Not the
            // context document's time, which other writes advance; absent stays absent.
            ("updated_at".into(), brief.and_then(|value| value.get("updated_at")).and_then(Value::as_str).map_or(Value::Null, |value| Value::String(value.to_owned()))),
        ])),
        "tasks": {
            "assigned_active": assigned_active,
            "attention": attention,
        },
        "context_hygiene": hygiene,
    });
    fit_constraints(
        pack,
        brief.and_then(|value| value.get("constraints")),
        coordination.and_then(|value| value.get("constraint_meta")),
    )
}

/// Budget the work and Actor state first. Give constraints their own space
/// plus whatever those previews left unused. Measure serialized bytes,
/// including escapes, dates, the explanation and any omission notice.
fn fit_constraints(
    mut pack: Value,
    constraints: Option<&Value>,
    metadata: Option<&Value>,
) -> Value {
    shrink_recovery_pack(&mut pack);
    let budget =
        CONSTRAINT_ALLOWANCE + (RECOVERY_TOKEN_BUDGET * 4).saturating_sub(pack.to_string().len());
    let dates = metadata.and_then(Value::as_array);
    let rules = constraints
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, value)| {
            let text = value.as_str()?.trim();
            let date = dates.and_then(|m| m.get(i)).and_then(|m| {
                m["source_at"]
                    .as_str()
                    .or_else(|| m["recorded_at"].as_str())
            });
            (!text.is_empty()).then_some((text, date))
        })
        .collect::<Vec<_>>();
    if rules.is_empty() {
        pack["coordination_brief"]["constraints"] = json!([]);
        return pack;
    }
    let block = |count: usize| {
        let (mut texts, dates): (Vec<_>, Vec<_>) = rules[..count].iter().copied().unzip();
        let left = rules.len() - count;
        let notice;
        if left != 0 {
            notice = format!(
                "({left} constraints omitted; read the full list via cccc_context_get before acting)"
            );
            texts.push(&notice);
        }
        let mut fields = json!({
            "constraints":texts,
            "constraint_guidance":crate::context_projection::CONSTRAINT_GUIDANCE,
        });
        if dates.iter().any(Option::is_some) {
            fields["constraint_dates"] = json!(dates);
        }
        fields
    };
    // Bound the input to each serialization, even with a very large first rule.
    let mut remaining = budget;
    let mut hi = rules
        .iter()
        .take_while(|(text, _)| {
            if let Some(spare) = remaining.checked_sub(text.len()) {
                remaining = spare;
                true
            } else {
                false
            }
        })
        .count();
    // Dropping the omission notice can make the complete list smaller.
    // All incomplete prefixes grow monotonically.
    let mut lo = 0;
    if hi == rules.len() && block(hi).to_string().len() <= budget {
        lo = hi;
    } else {
        hi = hi.min(rules.len() - 1);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if block(mid).to_string().len() <= budget {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
    }
    if let (Some(brief), Value::Object(fields)) =
        (pack["coordination_brief"].as_object_mut(), block(lo))
    {
        brief.extend(fields);
    }
    pack
}

fn slim_hot(source: Option<&Map<String, Value>>) -> Value {
    let source = source.cloned().unwrap_or_default();
    Value::Object(clean_object(Map::from_iter([
        (
            "active_task_id".into(),
            trimmed_value(source.get("active_task_id"), 64),
        ),
        ("focus".into(), trimmed_value(source.get("focus"), 180)),
        (
            "next_action".into(),
            trimmed_value(source.get("next_action"), 180),
        ),
        (
            "blockers".into(),
            Value::Array(trimmed_list(source.get("blockers"), 3, 140)),
        ),
    ])))
}

fn slim_warm(source: Option<&Map<String, Value>>) -> Value {
    let source = source.cloned().unwrap_or_default();
    Value::Object(clean_object(Map::from_iter([
        (
            "what_changed".into(),
            trimmed_value(source.get("what_changed"), 180),
        ),
        (
            "open_loops".into(),
            Value::Array(trimmed_list(source.get("open_loops"), 3, 140)),
        ),
        (
            "commitments".into(),
            Value::Array(trimmed_list(source.get("commitments"), 3, 140)),
        ),
        (
            "environment_summary".into(),
            trimmed_value(source.get("environment_summary"), 160),
        ),
        (
            "user_model".into(),
            trimmed_value(source.get("user_model"), 160),
        ),
        (
            "persona_notes".into(),
            trimmed_value(source.get("persona_notes"), 160),
        ),
    ])))
}

fn mind_context_mini(source: Option<&Map<String, Value>>) -> Value {
    let source = source.cloned().unwrap_or_default();
    Value::Object(clean_object(Map::from_iter([
        (
            "environment_summary".into(),
            trimmed_value(source.get("environment_summary"), 84),
        ),
        (
            "user_model".into(),
            trimmed_value(source.get("user_model"), 84),
        ),
        (
            "persona_notes".into(),
            trimmed_value(source.get("persona_notes"), 84),
        ),
    ])))
}

fn task_slice(
    tasks: &[Value],
    actor_id: &str,
    current: Option<&str>,
) -> (Vec<Value>, Vec<Value>, bool) {
    let mut current_open = false;
    let mut assigned = Vec::new();
    let mut actor_attention = Vec::new();
    let mut waiting_user = Vec::new();
    let mut globally_blocked = Vec::new();
    for task in tasks.iter().filter_map(Value::as_object) {
        let status = lower_string(task.get("status"));
        if matches!(status.as_str(), "done" | "archived") {
            continue;
        }
        // A saved task may belong to another member or fall outside both previews.
        current_open |=
            current.is_some_and(|id| task.get("id").and_then(Value::as_str) == Some(id));
        let assignee = string_value(task.get("assignee")).unwrap_or_default();
        let handoff_to = string_value(task.get("handoff_to")).unwrap_or_default();
        let waiting_on = lower_string(task.get("waiting_on"));
        if assignee == actor_id && status == "active" {
            assigned.push(task);
        } else if assignee == actor_id || handoff_to == actor_id || waiting_on == "actor" {
            actor_attention.push(task);
        } else if waiting_on == "user" {
            waiting_user.push(task);
        } else if cccc_core::context::task_is_blocked(task) {
            globally_blocked.push(task);
        }
    }

    // A handoff waiting for an Actor may need this recipient's attention.
    // It remains blocked on the board and still depends on any unfinished prerequisites.
    let waiting = |task: &Map<String, Value>, direct: bool| match task
        .get("waiting_on")
        .and_then(Value::as_str)
    {
        Some("user") => true,
        Some("actor") if direct => cccc_core::context::task_has_open_dependencies(task),
        _ => cccc_core::context::task_is_blocked(task),
    };
    // The recovery budget can leave just the first row of either list.
    // A personal pointer can order owned work, but cannot grant ownership.
    assigned.sort_by_cached_key(|task| {
        let in_progress = checklist(task).any(|step| step_status(step) == "in_progress");
        (
            waiting(task, false),
            task.get("id").and_then(Value::as_str) != current,
            !in_progress,
        )
    });
    actor_attention.sort_by_key(|task| {
        let direct = task.get("handoff_to").and_then(Value::as_str) == Some(actor_id);
        (
            !direct,
            waiting(task, direct),
            task.get("assignee").and_then(Value::as_str) != Some(actor_id),
        )
    });

    let mut seen = HashSet::new();
    let primary = take_unique(&assigned, 3, &mut seen);
    let mut attention = take_unique(&actor_attention, 2, &mut seen);
    attention.extend(take_unique(
        &waiting_user,
        3usize.saturating_sub(attention.len()),
        &mut seen,
    ));
    attention.extend(take_unique(
        &globally_blocked,
        3usize.saturating_sub(attention.len()),
        &mut seen,
    ));
    (primary, attention, current_open)
}

fn take_unique(
    items: &[&Map<String, Value>],
    limit: usize,
    seen: &mut HashSet<String>,
) -> Vec<Value> {
    if limit == 0 {
        return Vec::new();
    }
    let mut output = Vec::new();
    for item in items {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
        if id.is_empty() || !seen.insert(id.to_owned()) {
            continue;
        }
        output.push(slim_task(item));
        if output.len() >= limit {
            break;
        }
    }
    output
}

fn checklist(task: &Map<String, Value>) -> impl Iterator<Item = &Map<String, Value>> {
    task.get("checklist")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
}

fn step_status(step: &Map<String, Value>) -> &str {
    step.get("status")
        .and_then(Value::as_str)
        .unwrap_or("pending")
}

fn slim_task(task: &Map<String, Value>) -> Value {
    let mut steps: Vec<_> = checklist(task).collect();
    if steps.iter().any(|step| step_status(step) != "done") {
        steps.retain(|step| step_status(step) != "done");
        steps.sort_by_key(|step| step_status(step) != "in_progress");
    }
    let checklist = steps
        .into_iter()
        .take(3)
        .map(|item| {
            Value::Object(clean_object(Map::from_iter([
                ("id".into(), trimmed_value(item.get("id"), 64)),
                ("text".into(), trimmed_value(item.get("text"), 120)),
                ("status".into(), Value::String(step_status(item).to_owned())),
            ])))
        })
        .collect::<Vec<_>>();
    let blocked_by = trimmed_list(task.get("blocked_by"), 4, 64);
    let mut result = clean_object(Map::from_iter([
        ("id".into(), trimmed_value(task.get("id"), 64)),
        (
            "rev".into(),
            task.get("rev").cloned().unwrap_or(Value::Null),
        ),
        ("title".into(), trimmed_value(task.get("title"), 120)),
        (
            "outcome".into(),
            trimmed_value(task.get("outcome"), RECOVERY_OUTCOME_CHARS),
        ),
        ("parent_id".into(), trimmed_value(task.get("parent_id"), 64)),
        ("status".into(), trimmed_value(task.get("status"), 32)),
        ("assignee".into(), trimmed_value(task.get("assignee"), 64)),
        ("priority".into(), trimmed_value(task.get("priority"), 32)),
        (
            "waiting_on".into(),
            Value::String(string_value(task.get("waiting_on")).unwrap_or_else(|| "none".into())),
        ),
        (
            "handoff_to".into(),
            trimmed_value(task.get("handoff_to"), 64),
        ),
        ("task_type".into(), trimmed_value(task.get("task_type"), 48)),
        (
            "notes".into(),
            trimmed_value(task.get("notes"), RECOVERY_NOTES_CHARS),
        ),
        ("checklist".into(), Value::Array(checklist)),
        (
            "updated_at".into(),
            task.get("updated_at").cloned().unwrap_or(Value::Null),
        ),
        ("blocked_by".into(), Value::Array(blocked_by)),
    ]));
    if task.contains_key("open_blocked_by") {
        result.insert(
            "open_blocked_by".into(),
            Value::Array(trimmed_list(task.get("open_blocked_by"), 4, 64)),
        );
    }
    Value::Object(result)
}

fn build_recovery(pack: &Value) -> Value {
    let agent_state = pack.get("agent_state").and_then(Value::as_object);
    let recovery = Map::from_iter([
        (
            "coordination_brief".into(),
            pack.get("coordination_brief")
                .cloned()
                .unwrap_or_else(|| json!({})),
        ),
        (
            "self_state".into(),
            json!({
                "hot": agent_state.and_then(|state| state.get("hot")).cloned().unwrap_or_else(|| json!({})),
                "recovery": agent_state.and_then(|state| state.get("warm")).cloned().unwrap_or_else(|| json!({})),
                "mind_context_mini": agent_state.and_then(|state| state.get("mind_context_mini")).cloned().unwrap_or_else(|| json!({})),
                "updated_at": agent_state.and_then(|state| state.get("updated_at")).cloned().unwrap_or(Value::Null),
            }),
        ),
        (
            "task_slice".into(),
            pack.get("tasks")
                .cloned()
                .unwrap_or_else(|| json!({"assigned_active": [], "attention": []})),
        ),
    ]);
    Value::Object(recovery)
}

fn build_inbox_preview(inbox: &Map<String, Value>, limit: usize) -> Value {
    let messages = inbox
        .get("messages")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let preview = messages
        .iter()
        .take(limit)
        .filter_map(Value::as_object)
        .map(|item| {
            let data = item.get("data").and_then(Value::as_object);
            let text = data
                .and_then(|value| value.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let mut entry = clean_object(Map::from_iter([
                ("id".into(), trimmed_value(item.get("id"), 80)),
                ("ts".into(), trimmed_value(item.get("ts"), 48)),
                ("by".into(), trimmed_value(item.get("by"), 64)),
                ("kind".into(), Value::String("chat.message".into())),
                ("message_mode".into(), Value::String("mail".into())),
                ("text_preview".into(), Value::String(trim_text(text, 220))),
            ]));
            if let Some(insight) = data
                .and_then(|value| value.get("insight"))
                .and_then(Value::as_str)
                .map(|value| trim_text(value, 220))
                .filter(|value| !value.is_empty())
            {
                entry.insert("insight_preview".into(), Value::String(insight));
            }
            Value::Object(entry)
        })
        .collect::<Vec<_>>();
    json!({"messages": preview, "truncated": messages.len() > limit})
}

fn evaluate_hygiene(
    actor_id: &str,
    hot: Option<&Map<String, Value>>,
    warm: Option<&Map<String, Value>>,
    actor_state: Option<&Map<String, Value>>,
    task_not_open: bool,
    now: DateTime<Utc>,
) -> Value {
    let present = actor_state.is_some();
    // Whole-record writes include memos. Only a recorded section write
    // establishes its age, including on the first read after an upgrade.
    let times = actor_state.and_then(|state| state.get("recovery_times"));
    let written = |key: &str| {
        let timestamp = times?.get(key)?.as_str()?;
        Some((timestamp, age_seconds(timestamp, now)?))
    };
    let execution_age = written("execution").map(|(_, age)| age);
    let execution_is_stale = execution_age.map(|age| age > STALE_AFTER_SECONDS);
    let mind = written("mind_context");
    let mind_age = mind.map(|(_, age)| age);
    let mut execution_fields = Vec::new();
    for field in ["active_task_id", "focus", "next_action"] {
        if non_blank(hot.and_then(|value| value.get(field))) {
            execution_fields.push(field);
        }
    }
    if non_blank(warm.and_then(|value| value.get("what_changed"))) {
        execution_fields.push("what_changed");
    }
    if non_empty_array(hot.and_then(|value| value.get("blockers"))) {
        execution_fields.push("blockers");
    }
    let mind_fields = ["environment_summary", "user_model", "persona_notes"];
    let mind_present = mind_fields
        .into_iter()
        .filter(|field| non_blank(warm.and_then(|value| value.get(*field))))
        .collect::<Vec<_>>();
    let execution_status = if !present || execution_fields.is_empty() {
        "missing"
    } else if execution_is_stale == Some(true) {
        "stale"
    } else if task_not_open {
        "task_not_open"
    } else if execution_age.is_none() {
        "unknown"
    } else {
        "ready"
    };
    let mind_status = if !present || mind_present.is_empty() {
        "missing"
    } else if mind_present.len() < mind_fields.len() {
        "partial"
    } else if mind_age.is_some_and(|age| age > STALE_AFTER_SECONDS) {
        "stale"
    } else if mind_age.is_none() {
        "unknown"
    } else {
        "ready"
    };
    let recommendation = if !present {
        "update_agent_state_now"
    } else if execution_status == "missing" {
        "fill_execution_state"
    } else if execution_status == "stale" {
        "refresh_execution_state"
    } else if execution_status == "task_not_open" {
        "check_saved_plan"
    } else if matches!(mind_status, "missing" | "partial") {
        "fill_mind_context"
    } else if execution_status == "unknown" || mind_status == "unknown" {
        "freshness_unknown"
    } else if mind_status == "stale" {
        "execution_ready"
    } else {
        "state_healthy"
    };
    let missing_execution_fields = [
        "active_task_id",
        "focus",
        "next_action",
        "what_changed",
        "blockers",
    ]
    .into_iter()
    .filter(|field| !execution_fields.contains(field))
    .collect::<Vec<_>>();
    let missing_mind_fields = mind_fields
        .into_iter()
        .filter(|field| !mind_present.contains(field))
        .collect::<Vec<_>>();
    json!({
        "actor_id": actor_id,
        "present": present,
        "age_seconds": execution_age,
        "stale": execution_is_stale,
        "min_fields_ready": !execution_fields.is_empty(),
        "execution_health": {
            "status": execution_status,
            "present_fields": execution_fields,
            "missing_fields": missing_execution_fields,
        },
        "mind_context_health": {
            "status": mind_status,
            "present_fields": mind_present,
            "missing_fields": missing_mind_fields,
            "touched_at": mind.map(|(timestamp, _)| timestamp),
            "touch_age_seconds": mind_age,
        },
        "update_command": "cccc_agent_state(action=\"update\", focus=\"...\", next_action=\"...\", what_changed=\"...\", environment_summary=\"...\", user_model=\"...\", persona_notes=\"...\")",
        "execution_update_command": "cccc_agent_state(action=\"update\", focus=\"...\", next_action=\"...\", what_changed=\"...\")",
        "mind_context_update_command": "cccc_agent_state(action=\"update\", environment_summary=\"...\", user_model=\"...\", persona_notes=\"...\")",
        "recommendation": recommendation,
    })
}

fn missing_hygiene(actor_id: &str) -> Value {
    evaluate_hygiene(actor_id, None, None, None, false, Utc::now())
}

fn age_seconds(value: &str, now: DateTime<Utc>) -> Option<i64> {
    let parsed = DateTime::parse_from_rfc3339(value)
        .ok()?
        .with_timezone(&Utc);
    Some(now.signed_duration_since(parsed).num_seconds().max(0))
}

fn shrink_recovery_pack(pack: &mut Value) {
    while estimate_tokens(pack) > RECOVERY_TOKEN_BUDGET
        && array_len(pack.pointer("/tasks/attention")) > 1
        && pop_last(pack.pointer_mut("/tasks/attention"))
    {}
    while estimate_tokens(pack) > RECOVERY_TOKEN_BUDGET
        && array_len(pack.pointer("/tasks/assigned_active")) > 1
        && pop_last(pack.pointer_mut("/tasks/assigned_active"))
    {}
    if estimate_tokens(pack) > RECOVERY_TOKEN_BUDGET {
        for bucket in ["assigned_active", "attention"] {
            if let Some(items) = pack
                .pointer_mut(&format!("/tasks/{bucket}"))
                .and_then(Value::as_array_mut)
            {
                for task in items.iter_mut().filter_map(Value::as_object_mut) {
                    task.remove("notes");
                    if let Some(checklist) = task.get_mut("checklist").and_then(Value::as_array_mut)
                    {
                        checklist.truncate(1);
                    }
                }
            }
        }
    }
    if estimate_tokens(pack) > RECOVERY_TOKEN_BUDGET {
        pack.pointer_mut("/coordination_brief")
            .and_then(Value::as_object_mut)
            .map(|brief| brief.remove("project_brief"));
    }
    for field in [
        "environment_summary",
        "user_model",
        "persona_notes",
        "what_changed",
        "commitments",
        "open_loops",
    ] {
        if estimate_tokens(pack) <= RECOVERY_TOKEN_BUDGET {
            break;
        }
        pack.pointer_mut("/agent_state/warm")
            .and_then(Value::as_object_mut)
            .map(|warm| warm.remove(field));
    }
}

fn estimate_tokens(value: &Value) -> usize {
    serde_json::to_vec(value).map_or(1, |bytes| (bytes.len() / 4).max(1))
}

fn pop_last(value: Option<&mut Value>) -> bool {
    value
        .and_then(Value::as_array_mut)
        .is_some_and(|items| items.pop().is_some())
}

fn array_len(value: Option<&Value>) -> usize {
    value.and_then(Value::as_array).map_or(0, Vec::len)
}

fn clean_object(mut object: Map<String, Value>) -> Map<String, Value> {
    object.retain(|_, value| !is_empty(value));
    object
}

fn is_empty(value: &Value) -> bool {
    matches!(value, Value::Null)
        || value.as_str().is_some_and(str::is_empty)
        || value.as_array().is_some_and(Vec::is_empty)
        || value.as_object().is_some_and(Map::is_empty)
}

fn string_value(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::Null => None,
        Value::String(value) => Some(value.trim().to_owned()),
        value => Some(value.to_string().trim().to_owned()),
    }
}

fn lower_string(value: Option<&Value>) -> String {
    string_value(value).unwrap_or_default().to_ascii_lowercase()
}

fn trimmed_value(value: Option<&Value>, max_chars: usize) -> Value {
    Value::String(trim_text(
        &string_value(value).unwrap_or_default(),
        max_chars,
    ))
}

fn trimmed_list(value: Option<&Value>, max_items: usize, max_chars: usize) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let text = trim_text(&string_value(Some(item)).unwrap_or_default(), max_chars);
            (!text.is_empty()).then_some(Value::String(text))
        })
        .take(max_items)
        .collect()
}

fn non_blank(value: Option<&Value>) -> bool {
    string_value(value).is_some_and(|value| !value.is_empty())
}

fn non_empty_array(value: Option<&Value>) -> bool {
    value.and_then(Value::as_array).is_some_and(|items| {
        items.iter().any(|item| match item {
            Value::String(value) => !value.trim().is_empty(),
            Value::Object(value) => !value.is_empty(),
            _ => false,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn session_lists_recipients_without_runtime_configuration() {
        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let group = cccc_core::GroupStore::new(home)
            .expect("groups")
            .create("Recipients", "")
            .expect("group");
        let members = [
            json!({"id":"lead","runtime":"codex","role":"foreman","enabled":true,
                "external_session_id":"codex:thread-a","env":{"FIXTURE":"private"},
                "command":["private-launcher"],"pid":123}),
            json!({"id":"peer","runtime":"claude","role":"peer","enabled":false,
                "external_session_id":"","env":{"FIXTURE":"private"}}),
        ];
        let session = build_session(&group, &members, "lead", json!({}));
        assert_eq!(session["actor_id"], "lead");
        assert_eq!(
            session["members"],
            json!([
                {"actor_id":"lead","runtime":"codex","role":"foreman","enabled":true,
                    "source_id":"codex:thread-a"},
                {"actor_id":"peer","runtime":"claude","role":"peer","enabled":false},
            ])
        );
    }

    #[cfg(windows)]
    #[test]
    fn session_shows_the_drive_path_of_a_verbatim_group_scope() {
        let temp = tempfile::tempdir().expect("fixture directory");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let mut group = cccc_core::GroupStore::new(home)
            .expect("groups")
            .create("Verbatim scope", "")
            .expect("group");
        group.scopes.push(cccc_core::Scope {
            scope_key: "scope_demo".into(),
            url: r"\\?\C:\work\demo".into(),
            label: "demo".into(),
            git_remote: String::new(),
        });
        group.active_scope_key = "scope_demo".into();
        let session = build_session(&group, &[], "lead", json!({}));
        assert_eq!(session["active_scope"]["path"], r"C:\work\demo");
    }

    fn fixture_context() -> Map<String, Value> {
        json!({
            "coordination": {
                "brief": {
                    "objective": "verify one lean bootstrap packet",
                    "current_focus": "bootstrap semantic conformance"
                },
                "tasks": [{
                    "id": "T1",
                    "title": "Verify bootstrap semantics",
                    "outcome": "The native engine exposes one useful packet.",
                    "status": "active",
                    "assignee": "peer1"
                }]
            },
            "agent_states": [{
                "id": "peer1",
                "hot": {
                    "focus": "bootstrap semantic conformance",
                    "next_action": "compare packets"
                },
                "warm": {
                    "what_changed": "seeded fixture",
                    "environment_summary": "isolated home",
                    "user_model": "evidence first",
                    "persona_notes": "concise"
                },
                "updated_at": "2026-08-09T05:00:00Z",
                "recovery_times": {
                    "execution": "2026-08-09T05:00:00Z",
                    "mind_context": "2026-08-09T05:00:00Z"
                }
            }]
        })
        .as_object()
        .cloned()
        .expect("fixture context")
    }

    #[test]
    fn brief_edit_time_comes_from_the_brief_and_is_never_invented() {
        let now = Utc
            .with_ymd_and_hms(2026, 8, 9, 5, 1, 0)
            .single()
            .expect("timestamp");
        let pack = build_recovery_pack(&fixture_context(), "peer1", now);
        assert!(pack["coordination_brief"].get("updated_at").is_none());

        let mut context = fixture_context();
        context.insert("updated_at".into(), json!("2026-08-09T04:59:00Z"));
        context
            .get_mut("coordination")
            .and_then(|value| value.pointer_mut("/brief"))
            .and_then(Value::as_object_mut)
            .expect("brief")
            .insert("updated_at".into(), json!("2026-08-07T10:43:13Z"));
        let pack = build_recovery_pack(&context, "peer1", now);
        assert_eq!(
            pack["coordination_brief"]["updated_at"],
            "2026-08-07T10:43:13Z"
        );
        assert_eq!(pack["agent_state"]["updated_at"], "2026-08-09T05:00:00Z");
    }

    #[test]
    fn recovery_restores_owned_work_without_raw_context() {
        let now = Utc
            .with_ymd_and_hms(2026, 8, 9, 5, 1, 0)
            .single()
            .expect("timestamp");
        let pack = build_recovery_pack(&fixture_context(), "peer1", now);
        let recovery = build_recovery(&pack);

        assert_eq!(
            recovery["self_state"]["hot"]["focus"],
            "bootstrap semantic conformance"
        );
        assert_eq!(
            recovery["task_slice"]["assigned_active"][0]["title"],
            "Verify bootstrap semantics"
        );
        assert!(recovery.get("takeover_nudge").is_none());
        assert_eq!(
            pack["context_hygiene"]["execution_health"]["status"],
            "ready"
        );
        assert_eq!(
            pack["context_hygiene"]["mind_context_health"]["status"],
            "ready"
        );
        assert!(estimate_tokens(&pack) <= RECOVERY_TOKEN_BUDGET);
    }

    #[test]
    fn brief_constraints_are_returned_in_full() {
        let long_rule = "r".repeat(400);
        let mut context = fixture_context();
        context
            .get_mut("coordination")
            .and_then(|value| value.pointer_mut("/brief"))
            .and_then(Value::as_object_mut)
            .expect("brief")
            .insert(
                "constraints".into(),
                json!([long_rule, "short rule", "a", "b", "c", "d", "e", "f"]),
            );
        let pack = build_recovery_pack(&context, "peer1", Utc::now());
        let constraints = pack["coordination_brief"]["constraints"]
            .as_array()
            .expect("constraints array");
        assert_eq!(constraints[0].as_str().expect("first"), "r".repeat(400));
        assert_eq!(constraints.len(), 8);
        assert_eq!(constraints[7], "f");
        assert!(estimate_tokens(&pack) <= RECOVERY_TOKEN_BUDGET);
    }

    #[test]
    fn extra_rules_must_not_displace_a_task_or_a_note() {
        let pack = json!({"coordination_brief": {}, "tasks":{"attention":[
            {"id":"T1"}, {"id":"T2","notes":"x".repeat(2_000)}
        ]}});
        let rules = json!(["a", "b", "c", "d", "e", "f", "y".repeat(5_000), "h"]);
        let result = fit_constraints(pack.clone(), Some(&rules), None);
        assert_eq!(result["tasks"], pack["tasks"]);
        let shown = &result["coordination_brief"]["constraints"];
        assert_eq!(
            shown[6],
            "(2 constraints omitted; read the full list via cccc_context_get before acting)"
        );
        assert!(estimate_tokens(&result) <= RECOVERY_TOKEN_BUDGET);
        assert!(rules.to_string().len() > RECOVERY_TOKEN_BUDGET * 4);
    }

    #[test]
    fn a_busy_actor_keeps_tasks_and_gets_more_than_six_rules() {
        let rules = json!([
            "Only the user pushes",
            "Relay messages sent only to the foreman",
            "Do not restart the user's services",
            "GitHub actions are the user's",
            "A parked task stays parked",
            "Review together",
            "Do not interrupt the session",
            "Keep this eighth one",
        ]);
        // Many small attention rows sit just under the budget, as for a busy agent. Trimming
        // only for the omission notice would free too little for any rule.
        let row = json!({"id": "T1"});
        let mut pack = json!({"coordination_brief": {}, "tasks": {"attention": []}});
        while estimate_tokens(&pack) + estimate_tokens(&row) < RECOVERY_TOKEN_BUDGET {
            pack["tasks"]["attention"]
                .as_array_mut()
                .expect("valid test fixture")
                .push(row.clone());
        }

        let before = pack["tasks"].clone();
        let meta = json!([{},{"source_at":"2026-12-28T09:10:00Z","recorded_at":"2026-12-28T10:00:00Z"},
                          {"recorded_at":"2026-12-28T11:00:00Z"}]);
        let pack = fit_constraints(pack, Some(&rules), Some(&meta));
        assert_eq!(pack["tasks"], before);
        let brief = &pack["coordination_brief"];
        assert_eq!(brief["constraints"], rules);
        assert_eq!(
            brief["constraint_dates"],
            json!([
                null,
                "2026-12-28T09:10:00Z",
                "2026-12-28T11:00:00Z",
                null,
                null,
                null,
                null,
                null
            ])
        );
        assert_eq!(
            brief["constraint_guidance"],
            crate::context_projection::CONSTRAINT_GUIDANCE
        );
        assert!(brief.to_string().len() <= CONSTRAINT_ALLOWANCE);
    }

    #[test]
    fn a_light_pack_can_still_carry_one_rule_longer_than_the_allowance() {
        let rules = json!(["x".repeat(2180)]);
        let pack = fit_constraints(json!({"coordination_brief":{}}), Some(&rules), None);
        assert_eq!(pack["coordination_brief"]["constraints"], rules);
        assert!(pack["coordination_brief"].get("constraint_dates").is_none());
    }

    #[test]
    fn long_constraints_respect_budget_without_cutting_individual_rules() {
        for rule in ["r".repeat(1_200), "条件を守る。".repeat(400)] {
            let mut context = fixture_context();
            context.get_mut("coordination").expect("valid test fixture")["brief"]["constraints"] =
                json!(vec![rule.clone(); 8]);
            context.get_mut("coordination").expect("valid test fixture")["brief"]["updated_at"] =
                json!("2026-08-07T10:43:13Z");
            let pack = build_recovery_pack(&context, "peer1", Utc::now());
            assert!(estimate_tokens(&pack) <= RECOVERY_TOKEN_BUDGET + CONSTRAINT_ALLOWANCE / 4);
            assert_eq!(
                pack["coordination_brief"]["updated_at"],
                "2026-08-07T10:43:13Z"
            );
            let constraints = pack["coordination_brief"]["constraints"]
                .as_array()
                .expect("valid test fixture");
            assert!(
                constraints
                    .last()
                    .expect("valid test fixture")
                    .as_str()
                    .expect("valid test fixture")
                    .contains("cccc_context_get")
            );
            for item in &constraints[..constraints.len() - 1] {
                assert_eq!(item.as_str(), Some(rule.as_str()));
            }
            assert!(
                !pack["tasks"]["assigned_active"]
                    .as_array()
                    .expect("valid test fixture")
                    .is_empty()
            );
        }
    }

    #[test]
    fn inbox_preview_is_bounded_and_mail_only() {
        let inbox = json!({"messages": [
            {"id":"e1","ts":"now","by":"user","kind":"chat.message","data":{"text":"read later","message_mode":"mail"}},
            {"id":"e2","ts":"now","by":"peer","kind":"chat.message","data":{"text":"another mail","message_mode":"mail"}}
        ]})
        .as_object()
        .cloned()
        .expect("inbox");

        let preview = build_inbox_preview(&inbox, 1);
        assert_eq!(preview["messages"].as_array().map(Vec::len), Some(1));
        assert_eq!(preview["messages"][0]["text_preview"], "read later");
        assert_eq!(preview["messages"][0]["message_mode"], "mail");
        assert!(preview["messages"][0].get("reply_requested").is_none());
        assert_eq!(preview["truncated"], true);
    }

    #[test]
    fn public_payload_has_only_the_five_cold_start_sections() {
        let payload = assemble_payload(
            json!({}),
            json!({}),
            json!({"messages": [], "truncated": false}),
            json!({}),
        );
        let mut keys = payload
            .as_object()
            .expect("payload")
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "context_hygiene",
                "inbox_preview",
                "next_calls",
                "recovery",
                "session",
            ]
        );
        assert!(payload.get("group").is_none());
        assert!(payload.get("context").is_none());
    }

    #[test]
    fn available_skills_lists_assigned_ones_first_without_their_rules() {
        let skill = |id: &str| {
            json!({
                "capability_id": id,
                "name": id,
                "description_short": "d".repeat(200),
                "capsule_text": "rules",
                "capsule_preview": "rules",
            })
        };
        let state = json!({
            "autoload_skills": [skill("skill:assigned")],
            "active_capsule_skills": [skill("skill:group"), skill("skill:assigned")],
        });

        let result = available_skills(state.as_object().expect("state")).expect("skills");
        let skills = result["skills"].as_array().expect("list");

        assert_eq!(
            skills
                .iter()
                .map(|skill| skill["capability_id"].as_str().expect("id"))
                .collect::<Vec<_>>(),
            ["skill:assigned", "skill:group"]
        );
        assert_eq!(skills[0]["description"].as_str().expect("text").len(), 160);
        assert!(skills[0].get("capsule_text").is_none());
        assert!(skills[0].get("capsule_preview").is_none());
        assert!(result.get("omitted").is_none());
    }

    #[test]
    fn available_skills_says_how_many_it_left_out() {
        let many = (0..20)
            .map(|index| json!({"capability_id":format!("skill:{index}"),"name":"n"}))
            .collect::<Vec<_>>();
        let state = json!({"active_capsule_skills":many});

        let result = available_skills(state.as_object().expect("state")).expect("skills");

        assert_eq!(
            result["skills"].as_array().expect("list").len(),
            MAX_LISTED_SKILLS
        );
        assert_eq!(result["omitted"]["count"], 12);
        assert!(available_skills(&Map::new()).is_none());
    }

    #[test]
    fn recommended_lists_every_entry_the_agent_might_use() {
        let entry = |id: &str, kind: &str, roles: &[(&str, &str)], for_you: Value| {
            json!({
                "capability_id": id, "kind": kind,
                "recommendation": roles.iter().map(|(domain, role)|
                    json!({"domain_id": domain, "role": role, "reason": "r"})).collect::<Vec<_>>(),
                "use_when": [format!("when {id}")],
                "requirements_summary": format!("needs for {id}"),
                "capsule_text": "CCCC_FIXTURE_FULL_SKILL_BODY",
                "for_you": for_you,
            })
        };
        let compatible = json!({"availability":"compatible","enabled":false,"blocked":false});
        let state = json!({
            "recommended": [
                entry("mcp:alt", "mcp_toolpack", &[("research", "alternative")], compatible.clone()),
                entry("skill:listed", "skill", &[("research", "primary")], compatible.clone()),
                entry("skill:unknown", "skill", &[("writing", "alternative")],
                    json!({"availability":"unknown","enabled":true,"blocked":false})),
                entry("mcp:setup", "mcp_toolpack", &[("documents", "alternative")],
                    json!({"availability":"needs_setup","enabled":false,"blocked":false})),
                entry("mcp:blocked", "mcp_toolpack", &[("research", "primary")],
                    json!({"availability":"compatible","enabled":false,"blocked":true})),
                entry("mcp:unsupported", "mcp_toolpack", &[("data", "primary")],
                    json!({"availability":"unsupported","enabled":false,"blocked":false})),
                // Primary in one domain and alternative in another: one line, marked primary.
                entry("mcp:primary", "mcp_toolpack", &[("data", "alternative"), ("research", "primary")],
                    compatible.clone()),
                entry("mcp:alt", "mcp_toolpack", &[("research", "alternative")], compatible),
            ],
        });
        let listed = HashSet::from(["skill:listed".to_owned()]);

        let result = recommended(state.as_object().expect("state"), &listed).expect("recommended");

        assert_eq!(
            result["lines"],
            json!([
                "[primary] mcp:primary (when mcp:primary)",
                "[alternative] mcp:alt (when mcp:alt)",
                "[alternative] skill:unknown (when skill:unknown) [enabled; check requirements: needs for skill:unknown]",
                "[alternative] mcp:setup (when mcp:setup) [setup required: needs for mcp:setup]",
            ])
        );
        assert_eq!(result["note"], RECOMMENDED_NOTE);
        assert!(result.get("omitted").is_none());
        assert!(result.get("routes").is_none());
        let text = result.to_string();
        assert!(!text.contains("CCCC_FIXTURE_FULL_SKILL_BODY"));
        assert!(!text.contains("skill:listed"));
    }

    #[test]
    fn recommended_is_absent_when_no_entry_is_eligible() {
        let state = json!({
            "recommended": [
                {"capability_id":"mcp:blocked","recommendation":[{"domain_id":"research","role":"primary"}],
                    "for_you":{"availability":"compatible","blocked":true}},
                {"capability_id":"mcp:unsupported","recommendation":[{"domain_id":"research","role":"alternative"}],
                    "for_you":{"availability":"unsupported","blocked":false}},
                {"capability_id":"mcp:unreported","recommendation":[{"domain_id":"research","role":"alternative"}],
                    "for_you":{"blocked":false}},
            ],
        });

        assert!(recommended(state.as_object().expect("state"), &HashSet::new()).is_none());
        assert!(recommended(&Map::new(), &HashSet::new()).is_none());
    }

    #[test]
    fn recommended_keeps_pending_first_and_counts_what_the_bounds_leave_out() {
        let total = MAX_RECOMMENDED_ENTRIES + 8;
        let entries = (0..total)
            .map(|index| {
                let pending = index == total - 1;
                json!({
                    "capability_id": format!("mcp:e{index:02}"), "kind": "mcp_toolpack",
                    "recommendation": [{"domain_id": "d", "role": if index == 3 { "primary" } else { "alternative" }}],
                    "for_you": {"availability":"compatible","enabled": pending, "blocked": false,
                        "activation_pending": pending},
                })
            })
            .collect::<Vec<_>>();
        let state = json!({"recommended": entries});

        let result =
            recommended(state.as_object().expect("state"), &HashSet::new()).expect("recommended");

        let lines = result["lines"].as_array().expect("lines");
        assert_eq!(lines.len(), MAX_RECOMMENDED_ENTRIES);
        let last = total - 1;
        assert_eq!(
            lines[0],
            format!("[alternative] mcp:e{last:02} [enabled; discovery pending]").as_str()
        );
        assert_eq!(lines[1], "[primary] mcp:e03");
        assert_eq!(lines[2], "[alternative] mcp:e00");
        assert_eq!(result["omitted"]["count"], 8);
        assert_eq!(result["omitted"]["search"], RECOMMENDED_SEARCH);
    }

    #[test]
    fn recommended_stays_within_its_byte_bound_without_cutting_an_id() {
        let long_id = |index: usize| format!("mcp:recommended:{index:02}-{}", "x".repeat(80));
        let entries = (0..MAX_RECOMMENDED_ENTRIES)
            .map(|index| {
                json!({
                    "capability_id": long_id(index), "kind": "mcp_toolpack",
                    "recommendation": [{"domain_id": "d", "role": "alternative"}],
                    // Multi-byte text past both character limits: the bound counts UTF-8 bytes.
                    "use_when": ["界".repeat(110)],
                    "requirements_summary": "設".repeat(104),
                    "for_you": {"availability":"needs_setup","enabled": false, "blocked": false},
                })
            })
            .collect::<Vec<_>>();
        let state = json!({"recommended": entries});

        let result =
            recommended(state.as_object().expect("state"), &HashSet::new()).expect("recommended");

        let size = result.to_string().len();
        assert!(size <= MAX_RECOMMENDED_BYTES, "{size} bytes");
        let lines = result["lines"].as_array().expect("lines");
        assert!(!lines.is_empty() && lines.len() < MAX_RECOMMENDED_ENTRIES);
        assert_eq!(
            result["omitted"]["count"],
            MAX_RECOMMENDED_ENTRIES - lines.len()
        );
        for (index, line) in lines.iter().enumerate() {
            let line = line.as_str().expect("line");
            assert!(line.contains(&long_id(index)), "{line}");
            assert!(
                line.contains(&format!(" ({}...)", "界".repeat(93))),
                "{line}"
            );
            assert!(
                line.contains(&format!("[setup required: {}...]", "設".repeat(87))),
                "{line}"
            );
        }

        // An ID longer than the whole bound leaves no line rather than a cut one.
        let state = json!({"recommended": [{
            "capability_id": format!("mcp:{}", "x".repeat(MAX_RECOMMENDED_BYTES)),
            "recommendation": [{"domain_id": "d", "role": "primary"}],
            "for_you": {"availability":"compatible","enabled": false, "blocked": false},
        }]});

        let result =
            recommended(state.as_object().expect("state"), &HashSet::new()).expect("recommended");

        assert!(result.to_string().len() <= MAX_RECOMMENDED_BYTES);
        assert_eq!(result["lines"], json!([]));
        assert_eq!(result["omitted"]["count"], 1);
    }

    #[test]
    fn a_native_session_gets_examples_that_name_its_group() {
        let hygiene = missing_hygiene("peer");
        for key in [
            "update_command",
            "execution_update_command",
            "mind_context_update_command",
        ] {
            let example = hygiene[key].as_str().expect("example");
            assert!(
                example.starts_with("cccc_agent_state(action=\"update\", "),
                "{example}"
            );
            // These self-update examples use the caller identity and need no actor_id argument.
            assert!(!example.contains("actor_id"), "{example}");
        }
        let managed = assemble_payload(json!({}), json!({}), json!({}), hygiene);
        assert_eq!(managed["next_calls"]["inbox_read"], "cccc_inbox_read()");
        let mut native = managed.clone();
        name_group_in_examples(&mut native, "g_fixture");
        assert_eq!(
            native["next_calls"]["inbox_read"],
            "cccc_inbox_read(group_id=\"g_fixture\")"
        );
        assert_eq!(
            native["next_calls"]["context_get"],
            "cccc_context_get(group_id=\"g_fixture\", detail=\"overview\")  # brief, agent states"
        );
        assert_eq!(
            native["context_hygiene"]["execution_update_command"],
            "cccc_agent_state(group_id=\"g_fixture\", action=\"update\", focus=\"...\", next_action=\"...\", what_changed=\"...\")"
        );
        for (key, example) in native["next_calls"].as_object().expect("next calls") {
            let example = example.as_str().expect("example");
            assert!(
                example.contains("(group_id=\"g_fixture\""),
                "{key}: {example}"
            );
        }
        assert_eq!(native["session"], managed["session"]);
    }

    #[test]
    fn next_calls_point_at_the_compact_context_and_task_reads() {
        let payload = assemble_payload(json!({}), json!({}), json!({}), json!({}));
        let calls = &payload["next_calls"];
        assert!(
            calls["context_get"]
                .as_str()
                .expect("context_get")
                .starts_with("cccc_context_get(detail=\"overview\")")
        );
        assert!(
            calls["tasks"]
                .as_str()
                .expect("tasks")
                .starts_with("cccc_task()")
        );
    }

    #[test]
    fn bootstrap_task_preview_keeps_the_recorded_task_revision() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
        let groups = cccc_core::GroupStore::new(home.clone()).expect("groups");
        let group = groups.create("task preview", "").expect("group");
        let directory = groups
            .group_dir(&group.group_id)
            .expect("group dir")
            .join("context/tasks");
        let tasks: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../cccc-core/tests/fixtures/task-revision/tasks.json"
        ))
        .expect("recording");
        for task in tasks {
            cccc_core::fs::write_yaml(
                &directory.join(format!("{}.yaml", task["id"].as_str().expect("id"))),
                &task,
            )
            .expect("recorded task");
        }
        let loaded = cccc_core::context::ContextStore::new(home)
            .expect("contexts")
            .load(&group.group_id)
            .expect("read");
        assert_eq!(slim_task(&loaded.tasks[0])["rev"], 0);
    }

    #[test]
    fn recovery_keeps_the_callers_current_work_and_direct_handoff_when_space_is_tight() {
        let mut context = fixture_context();
        context["agent_states"] = json!([
            {"id":"WRITER","hot":{"active_task_id":"T1","focus":"other"}},
            {"id":"writer","hot":{"active_task_id":"T6","focus":"own"}}
        ]);
        context["coordination"]["tasks"] = json!([
            {"id":"T1","status":"active","assignee":"writer","waiting_on":"user"},
            {"id":"T2","status":"active","assignee":"writer","waiting_on":"external"},
            {"id":"T3","status":"active","assignee":"writer","open_blocked_by":["T1"]},
            {"id":"T4","status":"active","assignee":"writer"},
            {"id":"T5","status":"active","assignee":"writer","checklist":[{"text":"second","status":"in_progress"}]},
            {"id":"T6","status":"active","assignee":"writer","rev":7,"blocked_by":["T0"],"open_blocked_by":[],
             "checklist":[
                {"text":"inspect","status":"done"},{"text":"build","status":"done"},{"text":"test","status":"done"},
                {"text":"publish"},{"text":"review","status":"in_progress"},{"text":"sign off","status":"pending"}
             ]},
            {"id":"T7","status":"active","waiting_on":"actor"},
            {"id":"T8","status":"active","waiting_on":"actor"},
            {"id":"T9","status":"planned","assignee":"writer","waiting_on":"actor"},
            {"id":"T10","status":"active","assignee":"lead","handoff_to":"writer","waiting_on":"actor"}
        ]);
        let pack = build_recovery_pack(&context, "writer", Utc::now());
        assert_eq!(pack["agent_state"]["hot"]["focus"], "own");
        let tasks = &pack["tasks"];
        let active = &tasks["assigned_active"];
        assert_eq!(active[0]["id"], "T6");
        assert_eq!(active[0]["rev"], 7);
        assert_eq!(active[0]["open_blocked_by"], json!([]));
        assert_eq!(
            active[0]["checklist"],
            json!([
                {"text":"review","status":"in_progress"},
                {"text":"publish","status":"pending"},
                {"text":"sign off","status":"pending"}
            ])
        );
        assert_eq!(active[1]["id"], "T5");
        assert_eq!(active[2]["id"], "T4");
        assert_eq!(tasks["attention"][0]["id"], "T10");
        assert_eq!(tasks["attention"][1]["id"], "T9");

        // Long rules must not displace a step in the preview.
        context["coordination"]["brief"]["constraints"] =
            json!(vec!["保留接手人的原始说明。".repeat(14); 6]);
        for task in context["coordination"]["tasks"]
            .as_array_mut()
            .expect("tasks")
        {
            task["notes"] = json!("按记录核对。".repeat(40));
        }
        let tight = build_recovery_pack(&context, "writer", Utc::now());
        assert!(estimate_tokens(&tight) <= RECOVERY_TOKEN_BUDGET + CONSTRAINT_ALLOWANCE / 4);
        context["coordination"]["brief"]["constraints"] = json!([]);
        let without = build_recovery_pack(&context, "writer", Utc::now());
        assert_eq!(tight["tasks"], without["tasks"]);
        let first = &tight["tasks"]["assigned_active"][0];
        assert_eq!(first["id"], "T6");
        assert_eq!(
            first["checklist"][0],
            json!({"text":"review","status":"in_progress"})
        );
        assert_eq!(tight["tasks"]["attention"][0]["id"], "T10");

        let missing = build_recovery_pack(&context, "Writer", Utc::now());
        assert_eq!(missing["agent_state"]["id"], "Writer");
        assert!(missing["agent_state"]["hot"].get("focus").is_none());
        assert_eq!(missing["context_hygiene"]["present"], false);
    }

    #[test]
    fn execution_and_mind_context_age_independently_across_the_twenty_minute_boundary() {
        let now = Utc
            .with_ymd_and_hms(2026, 8, 9, 5, 20, 0)
            .single()
            .expect("time");
        let mut context = fixture_context();
        let recent = "2026-08-09T05:00:00Z";
        let old = "2026-08-09T04:59:59Z";
        context["agent_states"][0]["updated_at"] = json!("2026-08-09T05:20:00Z");
        for (work, background, recommendation) in [
            (recent, recent, "state_healthy"),
            (recent, old, "execution_ready"),
            (old, recent, "refresh_execution_state"),
            (old, old, "refresh_execution_state"),
        ] {
            context["agent_states"][0]["recovery_times"] =
                json!({"execution":work,"mind_context":background});
            let pack = build_recovery_pack(&context, "peer1", now);
            let health = &pack["context_hygiene"];
            let mind = &health["mind_context_health"];
            assert_eq!(health["recommendation"], recommendation);
            assert_eq!(health["age_seconds"], if work == old { 1201 } else { 1200 });
            assert_eq!(health["stale"], work == old);
            assert_eq!(
                health["execution_health"]["status"],
                if work == old { "stale" } else { "ready" }
            );
            assert_eq!(mind["touched_at"], background);
            assert_eq!(
                mind["touch_age_seconds"],
                if background == old { 1201 } else { 1200 }
            );
            assert_eq!(
                mind["status"],
                if background == old { "stale" } else { "ready" }
            );
            assert!(mind.get("hot_only_updates_since_touch").is_none());
            assert!(pack["agent_state"].get("recovery_times").is_none());
        }
        context["agent_states"][0]["recovery_times"] =
            json!({"execution":recent,"mind_context":old});
        context["agent_states"][0]["warm"] = json!({"environment_summary":"only one field"});
        let pack = build_recovery_pack(&context, "peer1", now);
        let health = &pack["context_hygiene"];
        assert_eq!(health["mind_context_health"]["touch_age_seconds"], 1201);
        assert_eq!(health["mind_context_health"]["status"], "partial");
        assert_eq!(health["recommendation"], "fill_mind_context");
    }

    #[test]
    fn unknown_times_do_not_invent_recency_or_hide_a_closed_task() {
        let now = Utc
            .with_ymd_and_hms(2026, 8, 9, 5, 1, 0)
            .single()
            .expect("time");
        let mut context = fixture_context();
        context["agent_states"][0]
            .as_object_mut()
            .expect("state")
            .remove("recovery_times");
        let health = |ctx: &Map<String, Value>| {
            build_recovery_pack(ctx, "peer1", now)["context_hygiene"].clone()
        };
        let unknown = health(&context);
        assert_eq!(unknown["execution_health"]["status"], "unknown");
        assert_eq!(unknown["mind_context_health"]["status"], "unknown");
        assert_eq!(unknown["recommendation"], "freshness_unknown");
        for path in [
            "/age_seconds",
            "/stale",
            "/mind_context_health/touched_at",
            "/mind_context_health/touch_age_seconds",
        ] {
            assert_eq!(unknown.pointer(path), Some(&Value::Null));
        }
        context["agent_states"][0]["recovery_times"] =
            json!({"mind_context":"2026-08-09T05:00:00Z"});
        let mixed = health(&context);
        assert_eq!(mixed["execution_health"]["status"], "unknown");
        assert_eq!(mixed["mind_context_health"]["status"], "ready");
        assert_eq!(mixed["recommendation"], "freshness_unknown");
        context["agent_states"][0]["hot"]["active_task_id"] = json!("T2");
        assert_eq!(health(&context)["recommendation"], "check_saved_plan");
        context.insert("truncated".into(), json!(true));
        assert_eq!(health(&context)["recommendation"], "freshness_unknown");
        context["agent_states"][0]["recovery_times"] =
            json!({"execution":"2026-08-09T05:00:00Z","mind_context":"invalid"});
        let mixed = health(&context);
        assert_eq!(mixed["execution_health"]["status"], "ready");
        assert_eq!(mixed["mind_context_health"]["status"], "unknown");
        assert!(mixed["mind_context_health"]["touched_at"].is_null());
        assert_eq!(mixed["recommendation"], "freshness_unknown");
    }

    #[test]
    fn a_recent_plan_needs_review_only_if_the_full_snapshot_rules_out_its_task() {
        let now = Utc
            .with_ymd_and_hms(2026, 8, 9, 5, 1, 0)
            .single()
            .expect("time");
        let mut context = fixture_context();
        context["agent_states"][0]["hot"]["active_task_id"] = json!("T1");
        for (tasks, not_open) in [
            (json!([]), true),
            (json!([{"id":"T1","status":"done"}]), true),
            (json!([{"id":"T1","status":"archived"}]), true),
            (json!([{"id":"T2","status":"active"}]), true),
            (
                json!([{"id":"T1","status":"planned","assignee":"other"}]),
                false,
            ),
            (
                json!([{"id":"T1","status":"active","waiting_on":"user"}]),
                false,
            ),
        ] {
            context["coordination"]["tasks"] = tasks;
            let pack = build_recovery_pack(&context, "peer1", now);
            let health = &pack["context_hygiene"];
            assert_eq!(
                health["execution_health"]["status"],
                if not_open { "task_not_open" } else { "ready" }
            );
            assert_eq!(
                health["recommendation"],
                if not_open {
                    "check_saved_plan"
                } else {
                    "state_healthy"
                }
            );
            assert_eq!(health["min_fields_ready"], true);
            assert_eq!(health["stale"], false);
            assert_eq!(pack["agent_state"]["hot"]["next_action"], "compare packets");
        }
    }

    #[test]
    fn a_task_check_requires_evidence_and_preserves_the_existing_stale_warning() {
        let now = Utc
            .with_ymd_and_hms(2026, 8, 9, 5, 1, 0)
            .single()
            .expect("time");
        let mut context = fixture_context();
        let status = |ctx: &Map<String, Value>| {
            let pack = build_recovery_pack(ctx, "peer1", now);
            pack["context_hygiene"]["execution_health"]["status"].clone()
        };
        context["coordination"]["tasks"] = json!([]);
        assert_eq!(status(&context), "ready");
        context["agent_states"][0]["hot"]["active_task_id"] = json!("T1");
        context.insert("truncated".into(), json!(true));
        assert_eq!(status(&context), "ready");
        context.remove("truncated");
        context["coordination"] = json!({});
        assert_eq!(status(&context), "ready");
        context["coordination"]["tasks"] = json!([]);
        context["agent_states"][0]["recovery_times"]["execution"] = json!("2026-08-09T04:00:00Z");
        let pack = build_recovery_pack(&context, "peer1", now);
        let health = &pack["context_hygiene"];
        assert_eq!(health["execution_health"]["status"], "stale");
        assert_eq!(health["recommendation"], "refresh_execution_state");
        assert_eq!(health["stale"], true);
    }

    #[test]
    fn a_stale_pointer_cannot_promote_waiting_or_unowned_work() {
        let tasks = [
            json!({"id":"T1","status":"active","assignee":"peer","waiting_on":"user"}),
            json!({"id":"T2","status":"active","assignee":"peer","blocked_by":["T1"]}),
            json!({"id":"T3","status":"active","assignee":"peer","checklist":[{"text":"finished","status":"done"}]}),
            json!({"id":"T4","status":"done","assignee":"peer"}),
            json!({"id":"T5","status":"active","assignee":"other"}),
        ];
        for current in ["T1", "T2", "T4", "T5", "missing"] {
            let (active, _, _) = task_slice(&tasks, "peer", Some(current));
            assert_eq!(active.len(), 3);
            assert_eq!(active[0]["id"], "T3");
            assert_eq!(active[0]["checklist"][0]["text"], "finished");
        }
    }

    #[test]
    fn a_handoff_can_need_its_recipient_even_while_the_owner_waits() {
        let tasks = [
            json!({"id":"T1","status":"planned","handoff_to":"reader","waiting_on":"external"}),
            json!({"id":"T2","status":"planned","handoff_to":"reader","waiting_on":"user"}),
            json!({"id":"T3","status":"active","handoff_to":"reader","waiting_on":"actor","blocked_by":["T1"]}),
            json!({"id":"T4","status":"active","handoff_to":"reader","waiting_on":"actor","open_blocked_by":["T2"]}),
            json!({"id":"T5","status":"planned","assignee":"owner","handoff_to":"reader",
                "waiting_on":"actor","blocked_by":["T0"],"open_blocked_by":[]}),
            json!({"id":"T6","status":"active","handoff_to":"reader"}),
        ];
        let (_, attention, _) = task_slice(&tasks, "reader", None);
        assert_eq!(attention.len(), 2);
        assert_eq!(attention[0]["id"], "T5");
        assert_eq!(attention[0]["assignee"], "owner");
        assert_eq!(attention[0]["waiting_on"], "actor");
        assert!(cccc_core::context::task_is_blocked(
            tasks[4].as_object().expect("handed-off task")
        ));
        assert_eq!(attention[1]["id"], "T6");
    }

    #[test]
    fn planned_assignments_without_waits_follow_direct_handoffs() {
        let tasks = [
            json!({"id":"T1","status":"planned","assignee":"reader","waiting_on":"actor","handoff_to":"other"}),
            json!({"id":"T2","status":"planned","assignee":"reader","waiting_on":"user"}),
            json!({"id":"T3","status":"planned","assignee":"reader"}),
            json!({"id":"T4","status":"planned","handoff_to":"reader","waiting_on":"external"}),
        ];
        let (_, attention, _) = task_slice(&tasks, "reader", None);
        assert_eq!(attention[0]["id"], "T4");
        assert_eq!(attention[1]["id"], "T3");
    }

    #[test]
    fn completed_dependencies_do_not_enter_the_blocked_recovery_slice() {
        let done = json!({"id":"T2","status":"planned","blocked_by":["T1"],"open_blocked_by":[]});
        let missing =
            json!({"id":"T3","status":"planned","blocked_by":["T99"],"open_blocked_by":["T99"]});
        let (_, attention, _) = task_slice(&[done.clone(), missing], "peer", None);
        assert_eq!(attention.len(), 1);
        assert_eq!(attention[0]["id"], "T3");
        assert_eq!(
            slim_task(done.as_object().expect("task"))["open_blocked_by"],
            json!([])
        );
    }
}
