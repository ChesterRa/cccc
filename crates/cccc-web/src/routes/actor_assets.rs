use axum::extract::{DefaultBodyLimit, Multipart, Path, State};
use axum::routing::get;
use axum::{Json, Router};
use cccc_core::avatar::{AvatarError, MAX_AVATAR_BYTES};
use serde_json::{Value, json};

use crate::AppState;
use crate::api::{ApiError, ApiResult, body_object, call, format_byte_limit, object};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/groups/{group_id}/actors/{actor_id}/env_private",
            get(secret_keys).post(secret_update),
        )
        .route(
            "/api/v1/groups/{group_id}/actors/{actor_id}/avatar",
            get(avatar_get)
                .post(avatar_upload)
                .put(avatar_badge)
                .delete(avatar_clear),
        )
        .layer(DefaultBodyLimit::max(MAX_AVATAR_BYTES + 64 * 1024))
}

async fn secret_keys(
    State(state): State<AppState>,
    Path((group_id, actor_id)): Path<(String, String)>,
) -> ApiResult {
    call(
        &state,
        "actor_env_private_keys",
        object(json!({"group_id":group_id,"actor_id":actor_id})),
    )
    .await
}

async fn secret_update(
    State(state): State<AppState>,
    Path((group_id, actor_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult {
    let mut args = body_object(body)?;
    args.insert("group_id".into(), Value::String(group_id));
    args.insert("actor_id".into(), Value::String(actor_id));
    call(&state, "actor_env_private_update", args).await
}

async fn avatar_get(
    State(state): State<AppState>,
    Path((group_id, actor_id)): Path<(String, String)>,
) -> Result<axum::response::Response, ApiError> {
    let response = call(&state, "actor_list", object(json!({"group_id":group_id})))
        .await?
        .0;
    let relative = response
        .get("actors")
        .and_then(Value::as_array)
        .and_then(|actors| {
            actors
                .iter()
                .find(|actor| actor.get("id").and_then(Value::as_str) == Some(&actor_id))
        })
        .and_then(|actor| actor.get("avatar_asset_path"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let path = cccc_core::blobs::resolve(&state.home, &group_id, relative)
        .map_err(|error| ApiError::not_found(error.to_string()))?;
    super::file_response::stream(&path, "application/octet-stream", None, None)
        .await
        .map_err(|error| ApiError::not_found(error.to_string()))
}

fn avatar_too_large() -> ApiError {
    ApiError::bad_code(
        "avatar_too_large",
        format!(
            "avatar file exceeds {}",
            format_byte_limit(MAX_AVATAR_BYTES)
        ),
        json!({"max_bytes": MAX_AVATAR_BYTES}),
    )
}

async fn avatar_upload(
    State(state): State<AppState>,
    Path((group_id, actor_id)): Path<(String, String)>,
    mut multipart: Multipart,
) -> ApiResult {
    let mut data = Vec::new();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|error| ApiError::from_multipart(error, avatar_too_large))?
    {
        if field.name() == Some("file") {
            data = field
                .bytes()
                .await
                .map_err(|error| ApiError::from_multipart(error, avatar_too_large))?
                .to_vec();
            if data.len() > MAX_AVATAR_BYTES {
                return Err(avatar_too_large());
            }
            break;
        }
    }
    if data.is_empty() {
        return Err(ApiError::bad("avatar file is required"));
    }
    // Checked before storing, so a refused file leaves no blob behind.
    match cccc_core::avatar::validate_image(&data) {
        Ok(_) => {}
        Err(AvatarError::TooLarge) => return Err(avatar_too_large()),
        Err(error) => {
            return Err(ApiError::bad_code(
                error.code(),
                error.to_string(),
                json!({"accepted": ["PNG", "JPEG", "GIF", "WebP", "BMP", "AVIF", "ICO"]}),
            ));
        }
    }
    let blob = cccc_core::blobs::store(&state.home, &group_id, &data)
        .map_err(|error| ApiError::bad(error.to_string()))?;
    call(&state,"actor_update",object(json!({"group_id":group_id,"actor_id":actor_id,"avatar_asset_path":blob.path,"by":"user"}))).await
}

/// Initials on a palette colour: `{initials?, color?}`; what is left out comes from the member.
async fn avatar_badge(
    State(state): State<AppState>,
    Path((group_id, actor_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult {
    let body = body_object(body)?;
    let mut args =
        object(json!({"group_id":group_id,"actor_id":actor_id,"mode":"badge","by":"user"}));
    for key in ["initials", "color"] {
        if let Some(value) = body.get(key) {
            args.insert(key.into(), value.clone());
        }
    }
    call(&state, "actor_avatar_update", args).await
}

async fn avatar_clear(
    State(state): State<AppState>,
    Path((group_id, actor_id)): Path<(String, String)>,
) -> ApiResult {
    call(
        &state,
        "actor_avatar_update",
        object(json!({"group_id":group_id,"actor_id":actor_id,"mode":"default","by":"user"})),
    )
    .await
}
