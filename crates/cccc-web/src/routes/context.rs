use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde_json::{Value, json};
use std::collections::HashMap;

use crate::AppState;
use crate::api::{ApiResult, body_object, call, object};
use crate::auth::Principal;

use super::browser_delivery_view;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/groups/{group_id}/context",
            get(context_get).post(context_sync),
        )
        .route("/api/v1/groups/{group_id}/tasks", get(tasks))
        .route(
            "/api/v1/groups/{group_id}/tasks/{task_id}/user-step-done",
            post(user_step_done),
        )
        .route("/api/v1/groups/{group_id}/ledger/tail", get(ledger_tail))
        .route(
            "/api/v1/groups/{group_id}/ledger/search",
            get(ledger_search),
        )
        .route(
            "/api/v1/groups/{group_id}/ledger/window",
            get(ledger_window),
        )
        .route(
            "/api/v1/groups/{group_id}/ledger/statuses",
            post(ledger_statuses),
        )
        .route(
            "/api/v1/groups/{group_id}/events/{event_id}/read_status",
            get(read_status),
        )
}

async fn context_get(
    State(state): State<AppState>,
    Extension(principal): Extension<Principal>,
    Path(group_id): Path<String>,
    Query(query): Query<ContextQuery>,
) -> ApiResult {
    let detail = query.detail.as_deref().unwrap_or("summary");
    if !matches!(detail, "overview" | "summary" | "full") {
        return Err(crate::api::ApiError::bad_code(
            "invalid_detail",
            "detail must be 'overview', 'summary', or 'full'",
            json!({"detail":detail}),
        ));
    }
    let mut response = call(
        &state,
        "context_get",
        object(json!({
            "group_id":group_id,
            "detail":detail,
            "fresh":strict_bool(query.fresh.as_deref(), "fresh")?,
        })),
    )
    .await?;
    let coordination = &mut response.0["result"]["coordination"];
    if !state.web_mode.is_read_only()
        && principal.allows(&group_id)
        && coordination["constraint_meta"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["source_at"].is_string()))
        && let Some(revision) = coordination["constraints_rev"].as_u64()
    {
        // A Context IPC caller cannot request this join, even by claiming
        // to be the user. Check the current Web principal at the last read.
        let home = state.home.clone();
        if let Ok(Ok(sources)) = tokio::task::spawn_blocking(move || {
            constraint_sources(&home, &principal, &group_id, revision)
        })
        .await
            && !sources.is_empty()
        {
            coordination["constraint_sources"] = Value::Object(sources);
        }
    }
    Ok(response)
}

fn constraint_sources(
    home: &cccc_core::HomeLayout,
    principal: &Principal,
    group_id: &str,
    revision: u64,
) -> std::io::Result<serde_json::Map<String, Value>> {
    let current = cccc_core::context::ContextStore::new(home.clone())?.load_overview(group_id)?;
    if current.constraints.revision() != revision || current.constraints.sources().is_empty() {
        return Ok(Default::default());
    }
    let path = cccc_core::GroupStore::new(home.clone())?.ledger_path(group_id)?;
    let links = cccc_core::ledger::inspect(&path, |events, positions| {
        current
            .constraints
            .sources()
            .iter()
            .filter_map(|(id, source)| {
                let event = events.get(*positions.get(source)?)?;
                (event.group_id == group_id && cccc_core::context::is_direct_user_message(event))
                    .then(|| (id.clone(), json!(source)))
            })
            .collect()
    })?;
    if principal.current(home)?.is_some_and(|p| p.allows(group_id)) {
        Ok(links)
    } else {
        Ok(Default::default())
    }
}

#[cfg(test)]
#[test]
fn source_links_require_the_viewers_current_access_and_the_same_list() {
    let temp = tempfile::tempdir().expect("temporary home");
    let home = cccc_core::HomeLayout::from_path(temp.path()).expect("home");
    let groups = cccc_core::GroupStore::new(home.clone()).expect("groups");
    let group = groups.create("Source links", "").expect("group").group_id;
    let mut source = cccc_contracts::Event::new("chat.message", &group);
    source.by = "user".into();
    let path = groups.ledger_path(&group).expect("ledger");
    cccc_core::ledger::append(&path, &source).expect("source");
    let ctx = cccc_core::context::ContextStore::new(home.clone()).expect("context");
    let op = object(
        json!({"op":"coordination.constraint.keep","text":"A","event_id":source.id,
        "_source_at":source.ts,"constraints_rev":0}),
    );
    ctx.sync(&group, &[op], None, "user", false)
        .expect("fixture");
    let mut principal = Principal {
        user_id: "local".into(),
        allowed_groups: vec![],
        is_admin: true,
        raw_token: String::new(),
    };
    let links = constraint_sources(&home, &principal, &group, 1).expect("authorized");
    assert_eq!(links.values().collect::<Vec<_>>(), vec![&json!(source.id)]);
    assert!(
        constraint_sources(&home, &principal, &group, 0)
            .expect("stale")
            .is_empty()
    );
    principal.is_admin = false;
    assert!(
        constraint_sources(&home, &principal, &group, 1)
            .expect("other group")
            .is_empty()
    );
    principal.allowed_groups.push(group.clone());
    principal.raw_token = "expired".into();
    assert!(
        constraint_sources(&home, &principal, &group, 1)
            .expect("invalid token")
            .is_empty()
    );
}

#[derive(Default, serde::Deserialize)]
struct ContextQuery {
    detail: Option<String>,
    fresh: Option<String>,
}
async fn context_sync(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult {
    let mut args = body_object(body)?;
    args.insert("group_id".into(), Value::String(group_id));
    call(&state, "context_sync", args).await
}

async fn user_step_done(
    State(state): State<AppState>,
    Path((group_id, task_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult {
    let args = body_object(body)?;
    if args.len() != 1 || !args.contains_key("if_task_rev") {
        return Err(crate::api::ApiError::bad_code(
            "invalid_args",
            "expected only if_task_rev",
            json!({}),
        ));
    }
    call(
        &state,
        "user_task_step_done",
        object(json!({
            "by":"user","group_id":group_id,"task_id":task_id,"if_task_rev":args["if_task_rev"]
        })),
    )
    .await
}

async fn tasks(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult {
    let mut args = object(json!({"group_id":group_id}));
    for name in [
        "task_id",
        "task_ids",
        "status",
        "statuses",
        "query",
        "assignee",
        "attention",
        "offset",
        "limit",
        "include_index",
    ] {
        if let Some(value) = query.get(name) {
            args.insert(name.into(), Value::String(value.clone()));
        }
    }
    call(&state, "task_list", args).await
}
async fn ledger_tail(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult {
    let limit = first_non_blank_query(&query, &["limit", "n"])
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(200);
    browser_delivery_view::call(
        &state,
        &principal,
        "ledger_tail",
        object(json!({
            "group_id":group_id,
            "limit":limit,
            "kind":query.get("kind"),
            "with_read_status":query_bool(&query, "with_read_status")?,
            "with_obligation_status":query_bool(&query, "with_obligation_status")?,
        })),
    )
    .await
}
async fn ledger_search(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult {
    let by_any = query
        .get("by_any")
        .map(|value| {
            serde_json::from_str::<Vec<String>>(value).map_err(|_| {
                crate::api::ApiError::bad_code(
                    "invalid_args",
                    "by_any must be a JSON array of sender identities",
                    json!({"field":"by_any"}),
                )
            })
        })
        .transpose()?;
    browser_delivery_view::call(
        &state,
        &principal,
        "ledger_search",
        object(json!({
            "group_id":group_id,
            "q":first_non_blank_query(&query,&["q","query"]),
            "kind":query.get("kind"),
            "task_id":query.get("task_id"),
            "include_task_replies":query_bool(&query, "include_task_replies")?,
            "by":query.get("by"),
            "by_any":by_any,
            "has_attachments":query_bool(&query, "has_attachments")?,
            "to":query.get("to"),
            "since_ts":query.get("since_ts"),
            "until_ts":query.get("until_ts"),
            "before":query.get("before"),
            "after":query.get("after"),
            "limit":query.get("limit"),
            "with_read_status":query_bool(&query, "with_read_status")?,
            "with_obligation_status":query_bool(&query, "with_obligation_status")?,
        })),
    )
    .await
}

fn first_non_blank_query<'a>(
    query: &'a HashMap<String, String>,
    names: &[&str],
) -> Option<&'a str> {
    names.iter().find_map(|name| {
        query
            .get(*name)
            .map(String::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    })
}
async fn ledger_window(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult {
    browser_delivery_view::call(
        &state,
        &principal,
        "ledger_window",
        object(json!({
            "group_id":group_id,
            "center":query.get("center"),
            "kind":query.get("kind"),
            "before":query.get("before"),
            "after":query.get("after"),
            "with_read_status":query_bool(&query, "with_read_status")?,
            "with_obligation_status":query_bool(&query, "with_obligation_status")?,
        })),
    )
    .await
}

fn query_bool(query: &HashMap<String, String>, name: &str) -> Result<bool, crate::api::ApiError> {
    strict_bool(query.get(name).map(String::as_str), name)
}

fn strict_bool(value: Option<&str>, name: &str) -> Result<bool, crate::api::ApiError> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok(false),
        Some("1" | "true" | "yes" | "on") => Ok(true),
        Some("0" | "false" | "no" | "off") => Ok(false),
        Some(value) => Err(crate::api::ApiError::bad_code(
            "invalid_boolean",
            format!("{name} must be a boolean"),
            json!({"field":name,"value":value}),
        )),
    }
}
async fn ledger_statuses(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> ApiResult {
    browser_delivery_view::call(
        &state,
        &principal,
        "ledger_statuses",
        object(json!({"group_id":group_id,"event_ids":body.get("event_ids")})),
    )
    .await
}
async fn read_status(
    State(state): State<AppState>,
    Path((group_id, event_id)): Path<(String, String)>,
) -> ApiResult {
    call(
        &state,
        "message_read_status",
        object(json!({"group_id":group_id,"event_id":event_id})),
    )
    .await
}
