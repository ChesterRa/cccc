use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    routing::get,
};
use cccc_contracts::message_pins::MessagePinUpdate;
use serde::Deserialize;
use serde_json::json;

use crate::{
    AppState,
    api::{ApiResult, object},
    auth::Principal,
};

use super::browser_delivery_view;

#[derive(Default, Deserialize)]
struct PinsQuery {
    detail: Option<String>,
}

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/groups/{group_id}/pins", get(list).post(set))
}

async fn list(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<PinsQuery>,
) -> ApiResult {
    browser_delivery_view::call(
        &state,
        &principal,
        "message_pins_list",
        object(json!({"group_id":group_id,"by":"user","detail":query.detail})),
    )
    .await
}

async fn set(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<PinsQuery>,
    Json(input): Json<MessagePinUpdate>,
) -> ApiResult {
    browser_delivery_view::call(
        &state,
        &principal,
        "message_pins_set",
        object(json!({
            "group_id":group_id,
            "by":"user",
            "detail":query.detail,
            "event_id":input.event_id,
            "pinned":input.pinned,
        })),
    )
    .await
}
