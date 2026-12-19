use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{HeaderValue, Response, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use cccc_core::GroupStore;
use cccc_core::presentation;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

use crate::AppState;
use crate::api::{ApiError, ApiResult, body_object, call, object};

const MAX_PRESENTATION_UPLOAD_BYTES: usize = 20 * 1024 * 1024;
const MULTIPART_OVERHEAD_BYTES: usize = 1024 * 1024;
// Match the embedded preview iframe sandbox without `allow-same-origin` so direct
// top-level navigation to an HTML asset stays in a unique opaque origin.
const HTML_PREVIEW_CSP: &str =
    "sandbox allow-scripts allow-forms allow-modals allow-popups allow-downloads";
const SANDBOX_ASSET_CSP: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline'";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/groups/{group_id}/presentation",
            get(get_presentation),
        )
        .route(
            "/api/v1/groups/{group_id}/presentation/publish",
            post(publish),
        )
        .route(
            "/api/v1/groups/{group_id}/presentation/publish_workspace",
            post(publish_workspace),
        )
        .route("/api/v1/groups/{group_id}/presentation/clear", post(clear))
        .route(
            "/api/v1/groups/{group_id}/presentation/workspace/list",
            get(workspace_list),
        )
        .route(
            "/api/v1/groups/{group_id}/presentation/slots/{slot_id}/asset",
            get(asset),
        )
        .merge(upload_routes())
}

fn upload_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/groups/{group_id}/presentation/publish_upload",
            post(publish_upload),
        )
        .route(
            "/api/v1/groups/{group_id}/presentation/ref_snapshot",
            post(reference_snapshot),
        )
        .layer(DefaultBodyLimit::max(
            MAX_PRESENTATION_UPLOAD_BYTES + MULTIPART_OVERHEAD_BYTES,
        ))
}

async fn get_presentation(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
) -> ApiResult {
    call(
        &state,
        "presentation_get",
        object(json!({"group_id":group_id})),
    )
    .await
}

async fn publish(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult {
    let mut args = body_object(body)?;
    args.insert("group_id".into(), Value::String(group_id.clone()));
    if args
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(|url| !url.trim().is_empty())
        && !args.contains_key("card_type")
    {
        let card_type = args
            .get("url")
            .and_then(Value::as_str)
            .map(card_type_for_url)
            .unwrap_or("web_preview");
        args.insert("card_type".into(), Value::String(card_type.into()));
    }
    publish_and_cleanup(&state, &group_id, args).await
}

async fn publish_workspace(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult {
    let mut args = body_object(body)?;
    args.insert("group_id".into(), Value::String(group_id.clone()));
    publish_and_cleanup(&state, &group_id, args).await
}

async fn clear(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult {
    let mut args = body_object(body)?;
    args.insert("group_id".into(), Value::String(group_id.clone()));
    let mut response = call(&state, "presentation_clear", args).await?;
    let cleared_slots: Vec<String> = response
        .0
        .pointer("/result/cleared_slots")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    for slot in cleared_slots {
        close_browser_surface(&state, &group_id, &slot, &mut response).await;
    }
    Ok(response)
}

async fn publish_upload(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    multipart: Multipart,
) -> ApiResult {
    ensure_group_exists(&state, &group_id)?;
    let upload = parse_upload(multipart).await?;
    let file_name = upload
        .file_name
        .ok_or_else(|| ApiError::bad("file is required"))?;
    let data = upload
        .data
        .ok_or_else(|| ApiError::bad("file is required"))?;
    let mime = upload.mime.unwrap_or_else(|| {
        mime_guess::from_path(&file_name)
            .first_or_octet_stream()
            .to_string()
    });
    let card_type = card_type_for(&file_name, &mime);
    let mut args = upload.fields;
    let slot = normalize_slot(args.get("slot").and_then(Value::as_str).unwrap_or("auto"))?;
    let by = args
        .get("by")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("user")
        .to_owned();
    args.insert("group_id".into(), Value::String(group_id.clone()));
    args.insert("slot".into(), Value::String(slot));
    args.insert("by".into(), Value::String(by));
    if args
        .get("title")
        .and_then(Value::as_str)
        .is_none_or(|title| title.trim().is_empty())
    {
        args.insert("title".into(), Value::String(file_name.clone()));
    }
    args.insert("card_type".into(), Value::String(card_type.into()));
    args.insert("source_label".into(), Value::String(file_name.clone()));
    if card_type == "markdown" {
        let content =
            String::from_utf8(data).map_err(|_| ApiError::bad("markdown upload must be UTF-8"))?;
        args.insert("source_ref".into(), Value::String(file_name));
        args.insert("content".into(), Value::String(content));
    } else {
        let blob = cccc_core::blobs::store(&state.home, &group_id, &data)
            .map_err(|error| ApiError::bad(error.to_string()))?;
        args.insert("blob_rel_path".into(), Value::String(blob.path.clone()));
        args.insert("source_ref".into(), Value::String(blob.path));
    }
    publish_and_cleanup(&state, &group_id, args).await
}

async fn publish_and_cleanup(
    state: &AppState,
    group_id: &str,
    args: Map<String, Value>,
) -> ApiResult {
    let mut response = call(state, "presentation_publish", args).await?;
    if let Some(slot) = replaced_slot(&response) {
        close_browser_surface(state, group_id, &slot, &mut response).await;
    }
    Ok(response)
}

fn replaced_slot(response: &Json<Value>) -> Option<String> {
    response
        .0
        .pointer("/result/replaced")
        .and_then(Value::as_bool)
        .filter(|replaced| *replaced)
        .and_then(|_| response.0.pointer("/result/slot_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|slot| !slot.is_empty())
        .map(str::to_owned)
}

async fn close_browser_surface(
    state: &AppState,
    group_id: &str,
    slot: &str,
    response: &mut Json<Value>,
) {
    if let Err(error) = state
        .browser_surfaces
        .close(&format!("{group_id}::{slot}"))
        .await
    {
        response.0["result"]["browser_cleanup_warning"] = Value::String(error.to_string());
    }
}

async fn workspace_list(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> ApiResult {
    tokio::task::spawn_blocking(move || {
        let store = GroupStore::new(state.home.clone())
            .map_err(|error| ApiError::bad(error.to_string()))?;
        let group = store
            .load(&group_id)
            .map_err(|error| ApiError::not_found(error.to_string()))?;
        let (root, path, parent, items) = presentation::list_workspace(
            &group,
            query.get("path").map(String::as_str).unwrap_or(""),
        )
        .map_err(|error| ApiError::bad(error.to_string()))?;
        Ok(Json(json!({"ok":true,"result":{
            "root_path":root,
            "path":path,
            "parent":parent,
            "items":items
        }})))
    })
    .await
    .map_err(|error| ApiError::unavailable("workspace_unavailable", error.to_string()))?
}

async fn asset(
    State(state): State<AppState>,
    Path((group_id, slot_id)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Response<axum::body::Body>, ApiError> {
    let store =
        GroupStore::new(state.home.clone()).map_err(|error| ApiError::bad(error.to_string()))?;
    let (path, mime, file_name) = presentation::asset_path(&store, &group_id, &slot_id)
        .map_err(|error| ApiError::not_found(error.to_string()))?;
    let download = query
        .get("download")
        .is_some_and(|value| value == "1" || value == "true");
    let disposition = if download { "attachment" } else { "inline" };
    let mut response = super::file_response::stream(
        &path,
        &mime,
        Some("no-store"),
        Some(&super::file_response::content_disposition(
            disposition,
            &file_name,
        )),
    )
    .await
    .map_err(|error| ApiError::not_found(error.to_string()))?;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(asset_csp(&mime, download)),
    );
    Ok(response)
}

fn asset_csp(mime: &str, download: bool) -> &'static str {
    if download {
        return SANDBOX_ASSET_CSP;
    }
    let essence = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match essence.as_str() {
        "application/pdf" => super::file_response::PDF_PREVIEW_CSP,
        "text/html" | "application/xhtml+xml" => HTML_PREVIEW_CSP,
        _ => SANDBOX_ASSET_CSP,
    }
}

async fn reference_snapshot(
    State(state): State<AppState>,
    Path(group_id): Path<String>,
    multipart: Multipart,
) -> ApiResult {
    ensure_group_exists(&state, &group_id)?;
    let upload = parse_upload(multipart).await?;
    normalize_slot(
        upload
            .fields
            .get("slot")
            .and_then(Value::as_str)
            .unwrap_or("auto"),
    )?;
    let data = upload
        .data
        .ok_or_else(|| ApiError::bad("file is required"))?;
    let blob = cccc_core::blobs::store(&state.home, &group_id, &data)
        .map_err(|error| ApiError::bad(error.to_string()))?;
    let field = |name: &str| {
        upload
            .fields
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let number = |name: &str| field(name).parse::<u64>().unwrap_or_default();
    Ok(Json(json!({"ok":true,"result":{
        "group_id":group_id,
        "snapshot":{
            "path":blob.path,
            "mime_type":upload.mime.unwrap_or_else(||"application/octet-stream".into()),
            "bytes":blob.bytes,
            "sha256":blob.sha256,
            "width":number("width"),
            "height":number("height"),
            "captured_at":field("captured_at"),
            "source":match field("source") {
                source if source.trim().is_empty() => "browser_surface".to_owned(),
                source => source,
            }
        }
    }})))
}

struct Upload {
    fields: Map<String, Value>,
    file_name: Option<String>,
    mime: Option<String>,
    data: Option<Vec<u8>>,
}

fn file_too_large() -> ApiError {
    ApiError::payload_too_large("file_too_large", "file too large")
}

async fn parse_upload(mut multipart: Multipart) -> Result<Upload, ApiError> {
    let mut upload = Upload {
        fields: Map::new(),
        file_name: None,
        mime: None,
        data: None,
    };
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|error| ApiError::from_multipart(error, file_too_large))?
    {
        let name = field.name().unwrap_or("").to_owned();
        if name == "file" {
            upload.file_name = Some(field.file_name().unwrap_or("upload.bin").to_owned());
            upload.mime = field.content_type().map(str::to_owned);
            upload.data = Some(
                field
                    .bytes()
                    .await
                    .map_err(|error| ApiError::from_multipart(error, file_too_large))?
                    .to_vec(),
            );
            if upload
                .data
                .as_ref()
                .is_some_and(|data| data.len() > MAX_PRESENTATION_UPLOAD_BYTES)
            {
                return Err(file_too_large());
            }
        } else {
            upload.fields.insert(
                name,
                Value::String(
                    field
                        .text()
                        .await
                        .map_err(|error| ApiError::from_multipart(error, file_too_large))?,
                ),
            );
        }
    }
    Ok(upload)
}

fn ensure_group_exists(state: &AppState, group_id: &str) -> Result<(), ApiError> {
    let store =
        GroupStore::new(state.home.clone()).map_err(|error| ApiError::bad(error.to_string()))?;
    store.load(group_id).map(|_| ()).map_err(|_| {
        ApiError::not_found_code("group_not_found", format!("group not found: {group_id}"))
    })
}

fn normalize_slot(value: &str) -> Result<String, ApiError> {
    let normalized = value.trim().to_ascii_lowercase().replace('_', "-");
    let normalized = if normalized.is_empty() {
        "auto".to_owned()
    } else {
        normalized
    };
    if matches!(
        normalized.as_str(),
        "auto" | "slot-1" | "slot-2" | "slot-3" | "slot-4"
    ) {
        Ok(normalized)
    } else {
        Err(ApiError::bad_code(
            "invalid_slot",
            "slot must be auto or one of: slot-1, slot-2, slot-3, slot-4",
            json!({}),
        ))
    }
}

fn card_type_for(file_name: &str, mime: &str) -> &'static str {
    let extension = std::path::Path::new(file_name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = mime.trim().to_ascii_lowercase();
    if matches!(extension.as_str(), "md" | "markdown")
        || matches!(mime.as_str(), "text/markdown" | "text/x-markdown")
    {
        "markdown"
    } else if matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif"
    ) || mime.starts_with("image/")
    {
        "image"
    } else if extension == "pdf" || mime == "application/pdf" {
        "pdf"
    } else if matches!(extension.as_str(), "html" | "htm") || mime == "text/html" {
        "web_preview"
    } else {
        "file"
    }
}

fn card_type_for_url(value: &str) -> &'static str {
    let extension = url::Url::parse(value.trim())
        .ok()
        .and_then(|url| {
            std::path::Path::new(url.path())
                .extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
        })
        .unwrap_or_default();
    if matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif"
    ) {
        "image"
    } else if extension == "pdf" {
        "pdf"
    } else {
        "web_preview"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use cccc_core::HomeLayout;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[test]
    fn only_replaced_publications_invalidate_browser_sessions() {
        let replaced = Json(json!({"ok":true,"result":{"replaced":true,"slot_id":"slot-2"}}));
        let first_publish = Json(json!({"ok":true,"result":{"replaced":false,"slot_id":"slot-2"}}));

        assert_eq!(replaced_slot(&replaced).as_deref(), Some("slot-2"));
        assert_eq!(replaced_slot(&first_publish), None);
    }

    #[test]
    fn upload_card_type_uses_file_extension_and_supported_markdown_mimes() {
        assert_eq!(
            card_type_for("diagram.PNG", "application/octet-stream"),
            "image"
        );
        assert_eq!(card_type_for("notes.txt", "text/x-markdown"), "markdown");
    }

    #[tokio::test]
    async fn multipart_body_limit_maps_to_file_too_large_for_upload_handlers() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("presentation limit", "")
            .expect("group");
        let app = Router::new()
            .route(
                "/api/v1/groups/{group_id}/presentation/publish_upload",
                post(publish_upload),
            )
            .route(
                "/api/v1/groups/{group_id}/presentation/ref_snapshot",
                post(reference_snapshot),
            )
            .layer(DefaultBodyLimit::max(64))
            .with_state(crate::test_state(home));

        let payload = format!(
            "--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"big.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n{}\r\n--b--\r\n",
            "x".repeat(256)
        );
        for endpoint in ["publish_upload", "ref_snapshot"] {
            let response = app
                .clone()
                .oneshot(
                    Request::post(format!(
                        "/api/v1/groups/{}/presentation/{endpoint}",
                        group.group_id
                    ))
                    .header(header::CONTENT_TYPE, "multipart/form-data; boundary=b")
                    .body(Body::from(payload.clone()))
                    .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
            let body = response
                .into_body()
                .collect()
                .await
                .expect("body")
                .to_bytes();
            let json: Value = serde_json::from_slice(&body).expect("json");
            assert_eq!(
                json["error"]["code"], "file_too_large",
                "{endpoint}: {json}"
            );
        }
    }

    #[test]
    fn asset_csp_isolates_html_svg_pdf_and_downloads() {
        assert_eq!(asset_csp("text/html", false), HTML_PREVIEW_CSP);
        assert_eq!(
            asset_csp("TEXT/HTML; charset=utf-8", false),
            HTML_PREVIEW_CSP
        );
        assert_eq!(asset_csp("application/xhtml+xml", false), HTML_PREVIEW_CSP);
        assert!(!HTML_PREVIEW_CSP.contains("allow-same-origin"));
        assert_eq!(
            asset_csp("application/pdf", false),
            super::super::file_response::PDF_PREVIEW_CSP
        );
        assert_eq!(
            asset_csp("application/pdf; charset=binary", false),
            super::super::file_response::PDF_PREVIEW_CSP
        );
        assert_eq!(asset_csp("image/svg+xml", false), SANDBOX_ASSET_CSP);
        assert_eq!(asset_csp("image/png", false), SANDBOX_ASSET_CSP);
        assert_eq!(asset_csp("text/html", true), SANDBOX_ASSET_CSP);
        assert_eq!(asset_csp("application/pdf", true), SANDBOX_ASSET_CSP);
    }

    #[tokio::test]
    async fn asset_handler_sets_nosniff_and_sandboxed_csp_headers() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("rust-home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store
            .create("presentation asset headers", "")
            .expect("group");
        presentation::publish(
            &store,
            &group.group_id,
            presentation::Publish {
                slot: "slot-1".into(),
                card_type: "web_preview".into(),
                title: "demo.html".into(),
                content: "<h1>hello</h1>".into(),
                by: "user".into(),
                ..Default::default()
            },
        )
        .expect("publish html");
        let svg = cccc_core::blobs::store(
            &home,
            &group.group_id,
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        )
        .expect("store svg");
        presentation::publish(
            &store,
            &group.group_id,
            presentation::Publish {
                slot: "slot-2".into(),
                card_type: "image".into(),
                title: "diagram.svg".into(),
                blob_rel_path: svg.path,
                by: "user".into(),
                ..Default::default()
            },
        )
        .expect("publish svg");
        let pdf =
            cccc_core::blobs::store(&home, &group.group_id, b"%PDF-1.7\n").expect("store pdf");
        presentation::publish(
            &store,
            &group.group_id,
            presentation::Publish {
                slot: "slot-3".into(),
                card_type: "pdf".into(),
                title: "report.pdf".into(),
                blob_rel_path: pdf.path,
                by: "user".into(),
                ..Default::default()
            },
        )
        .expect("publish pdf");

        let app = Router::new()
            .route(
                "/api/v1/groups/{group_id}/presentation/slots/{slot_id}/asset",
                get(asset),
            )
            .with_state(crate::test_state(home));

        let cases = [
            (
                format!(
                    "/api/v1/groups/{}/presentation/slots/slot-1/asset",
                    group.group_id
                ),
                HTML_PREVIEW_CSP,
                "inline;",
            ),
            (
                format!(
                    "/api/v1/groups/{}/presentation/slots/slot-1/asset?download=1",
                    group.group_id
                ),
                SANDBOX_ASSET_CSP,
                "attachment;",
            ),
            (
                format!(
                    "/api/v1/groups/{}/presentation/slots/slot-2/asset",
                    group.group_id
                ),
                SANDBOX_ASSET_CSP,
                "inline;",
            ),
            (
                format!(
                    "/api/v1/groups/{}/presentation/slots/slot-3/asset",
                    group.group_id
                ),
                super::super::file_response::PDF_PREVIEW_CSP,
                "inline;",
            ),
        ];

        for (uri, expected_csp, expected_disposition_prefix) in cases {
            let response = app
                .clone()
                .oneshot(
                    Request::get(uri.as_str())
                        .body(Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(response.status(), StatusCode::OK, "{uri}");
            assert_eq!(
                response.headers().get(header::X_CONTENT_TYPE_OPTIONS),
                Some(&HeaderValue::from_static("nosniff")),
                "{uri}"
            );
            assert_eq!(
                response.headers().get(header::CONTENT_SECURITY_POLICY),
                Some(&HeaderValue::from_static(expected_csp)),
                "{uri}"
            );
            let disposition = response
                .headers()
                .get(header::CONTENT_DISPOSITION)
                .and_then(|value| value.to_str().ok())
                .unwrap_or("");
            assert!(
                disposition.starts_with(expected_disposition_prefix),
                "{uri}: {disposition}"
            );
        }
    }
}
