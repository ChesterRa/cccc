use super::*;
use sha2::{Digest, Sha256};

pub(super) fn ingest(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let lane = lane(request)?;
    if lane != "work" {
        return Err(OpError::new(
            "invalid_args",
            "group_space_ingest is supported only for the work lane",
        ));
    }
    let provider = provider(request);
    require_notebooklm(&provider)?;
    require_write_permission(home, &group_id, request)?;
    let kind = string_arg(request, "kind").unwrap_or_else(|| "context_sync".into());
    let payload = match request.args.get("payload") {
        None => Map::new(),
        Some(Value::Object(payload)) => payload.clone(),
        Some(_) => return Err(OpError::new("invalid_args", "payload must be an object")),
    };
    let input = ingest_input(&kind, &payload)?;
    let existing = load(home, &group_id)?;
    let remote_space_id = binding_id(&existing, &lane)?;
    let payload_bytes = serde_json::to_vec(&payload).map_err(OpError::invalid)?;
    let payload_digest = format!("sha256:{:x}", Sha256::digest(&payload_bytes));
    // A local file is read from one attached scope, chosen once for its key, its job record and
    // the read itself.
    let scope = if matches!(input, IngestInput::File { .. }) {
        let group = GroupStore::new(home.clone())
            .and_then(|store| store.load(&group_id))
            .map_err(OpError::io)?;
        ingest_scope(&group).cloned()
    } else {
        None
    };
    let requested = string_arg(request, "idempotency_key");
    let derived = normalized_idempotency_key(
        requested.as_deref(),
        &provider,
        &lane,
        &remote_space_id,
        &kind,
        &payload_digest,
    );
    let explicit = requested
        .as_deref()
        .is_some_and(|key| !key.trim().is_empty());
    let digest = scope.as_ref().map(|scope| scope_digest(&scope.url));
    let derived_file_key = !explicit && matches!(input, IngestInput::File { .. });
    // A derived local-file key names the directory too. Without an attached scope nothing can be
    // read, so only an earlier upload whose outcome is still open is looked up.
    let stored = match (&digest, derived_file_key) {
        (Some(digest), true) => Some(file_idempotency_key(&provider, &lane, &derived, digest)),
        (None, true) => None,
        _ => Some(derived.clone()),
    };
    let key = JobKey {
        stored: stored.as_deref(),
        legacy: derived_file_key.then_some(derived.as_str()),
        scope_digest: digest.as_deref(),
    };
    if let Some(job) = reusable_ingest_job(
        array(&existing, "jobs"),
        &provider,
        &lane,
        &remote_space_id,
        &key,
    ) {
        let completed = job_is_completed(job);
        return object(
            json!({"group_id":group_id,"job_id":job["job_id"],"accepted":!completed,"completed":completed,"deduped":true,"job":job,"queue_summary":summary(&existing),"provider_mode":"active","degraded":false}),
        );
    }
    let input = resolve_ingest_input(scope.as_ref(), input)?;
    let (job, deduped) = begin_ingest_job(
        home,
        &group_id,
        &provider,
        &lane,
        &remote_space_id,
        &kind,
        &payload,
        &payload_digest,
        payload_bytes.len(),
        &key,
    )?;
    if deduped {
        let existing = load(home, &group_id)?;
        let completed = job_is_completed(&job);
        return object(
            json!({"group_id":group_id,"job_id":job["job_id"],"accepted":!completed,"completed":completed,"deduped":true,"job":job,"queue_summary":summary(&existing),"provider_mode":"active","degraded":false}),
        );
    }

    let job_id = job["job_id"].as_str().unwrap_or_default().to_owned();
    let remote_source = match ingest_remote_source(home, &remote_space_id, &input) {
        Ok(source) => source,
        Err(error) => return Err(settle_ingest_failure(home, &group_id, &job_id, error)?),
    };
    let source_type = input.source_type();
    let ingest_result = json!({"provider":"notebooklm","remote_space_id":remote_space_id,"accepted":true,"kind":kind,"source_mode":source_type,"source_type":source_type,"source_id":remote_source.id,"title":remote_source.title});
    let job = settle_ingest_success(home, &group_id, &job_id, &ingest_result)?;
    object(
        json!({"group_id":group_id,"job_id":job["job_id"],"accepted":false,"completed":true,"deduped":false,"job":job,"queue_summary":summary(&load(home,&group_id)?),"source_id":remote_source.id,"ingest_result":ingest_result,"provider_mode":"active","degraded":false}),
    )
}

#[allow(clippy::too_many_arguments)]
fn begin_ingest_job(
    home: &HomeLayout,
    group_id: &str,
    provider: &str,
    lane: &str,
    remote_space_id: &str,
    kind: &str,
    payload: &Map<String, Value>,
    payload_digest: &str,
    payload_bytes: usize,
    key: &JobKey<'_>,
) -> Result<(Value, bool), OpError> {
    let stored = key.stored.ok_or_else(|| {
        OpError::new(
            "scope_required",
            "an attached project scope is required for local-file ingestion",
        )
    })?;
    update(home, group_id, |value| {
        let root = root(value);
        if let Some(item) = reusable_ingest_job(
            array_mut(root, "jobs"),
            provider,
            lane,
            remote_space_id,
            key,
        ) {
            return Ok((item.clone(), true));
        }
        let now = utc_now();
        let mut job = json!({
            "job_id":format!("spj_{}",short_id()),
            "group_id":group_id,
            "provider":provider,
            "lane":lane,
            "remote_space_id":remote_space_id,
            "kind":kind,
            "payload":payload,
            "payload_ref":"",
            "result":{},
            "payload_digest":payload_digest,
            "payload_bytes":payload_bytes,
            "idempotency_key":stored,
            "state":"running",
            "attempt":1,
            "max_attempts":3,
            "next_run_at":null,
            "created_at":now,
            "updated_at":now,
            "last_error":{"code":"","message":""}
        });
        if let Some(digest) = key.scope_digest {
            job["scope_digest"] = json!(digest);
        }
        array_mut(root, "jobs").push(job.clone());
        Ok((job, false))
    })
}

/// How an ingest request finds a job to reuse and stores a new one.
struct JobKey<'a> {
    /// The key a new job is stored and found under; absent for a local file without an attached
    /// scope, which cannot be read.
    stored: Option<&'a str>,
    /// For a local file with a derived key: the key earlier releases derived without the
    /// directory.
    legacy: Option<&'a str>,
    /// For a local file: the digest of the attached directory it is read from.
    scope_digest: Option<&'a str>,
}

/// The job a request reuses: the one stored under its key or, for a derived local-file key, a job
/// saved before directories were recorded whose outcome is still open, because that upload may
/// already be in the notebook. Any other job from then is not reused: it does not say which
/// directory it read, and a pending one was left for an automatic retry that no longer runs.
fn reusable_ingest_job<'a>(
    jobs: &'a [Value],
    provider: &str,
    lane: &str,
    remote_space_id: &str,
    key: &JobKey<'_>,
) -> Option<&'a Value> {
    let target = |job: &Value| {
        job["provider"] == provider
            && job["lane"] == lane
            && job["remote_space_id"] == remote_space_id
    };
    key.stored
        .and_then(|stored| {
            jobs.iter().find(|job| {
                target(job)
                    && job["idempotency_key"] == stored
                    && matches!(
                        job_state(job),
                        "pending" | "running" | "retrying" | "succeeded"
                    )
            })
        })
        .or_else(|| {
            let legacy = key.legacy?;
            jobs.iter().find(|job| {
                target(job)
                    && job["idempotency_key"] == legacy
                    && job["scope_digest"].as_str().is_none_or(str::is_empty)
                    && matches!(job_state(job), "running" | "retrying")
            })
        })
}

fn job_state(job: &Value) -> &str {
    job["state"].as_str().unwrap_or_default()
}

/// A derived key for a local file also names the directory it is read from, so the same path in
/// another attached scope is a separate ingest and each key a caller sees names one job. It has a
/// fixed length, so resending it as an explicit key is never truncated.
fn file_idempotency_key(provider: &str, lane: &str, derived: &str, scope_digest: &str) -> String {
    let digest = Sha256::digest(format!("{derived}\n{scope_digest}").as_bytes());
    format!("{provider}:{lane}:file:{digest:x}")
}

/// Identifies an attached directory in a job without exposing its path to Group readers.
fn scope_digest(scope_url: &str) -> String {
    format!("sha256:{:x}", Sha256::digest(scope_url.as_bytes()))
}

/// The attached project scope a local-file ingest reads from: the active scope, else the first
/// attached one.
pub(super) fn ingest_scope(group: &cccc_core::GroupDoc) -> Option<&cccc_core::Scope> {
    cccc_core::group_scope::resolve_attached_scope(group, &group.active_scope_key)
        .or_else(|| group.scopes.first())
}

fn normalized_idempotency_key(
    requested: Option<&str>,
    provider: &str,
    lane: &str,
    remote_space_id: &str,
    kind: &str,
    payload_digest: &str,
) -> String {
    let requested = requested.unwrap_or_default().trim();
    if !requested.is_empty() {
        return requested.chars().take(256).collect();
    }
    format!("{provider}:{lane}:{remote_space_id}:{kind}:{payload_digest}")
}

fn job_is_completed(job: &Value) -> bool {
    matches!(
        job["state"].as_str().unwrap_or_default(),
        "succeeded" | "failed" | "canceled" | "cancelled"
    )
}

fn settle_ingest_success(
    home: &HomeLayout,
    group_id: &str,
    job_id: &str,
    ingest_result: &Value,
) -> Result<Value, OpError> {
    update(home, group_id, |value| {
        let item = array_mut(root(value), "jobs")
            .iter_mut()
            .find(|item| item["job_id"] == job_id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "job not found"))?;
        item["state"] = json!("succeeded");
        item["result"] = ingest_result.clone();
        item["next_run_at"] = Value::Null;
        item["updated_at"] = json!(utc_now());
        item["last_error"] = json!({"code":"","message":""});
        Ok(item.clone())
    })
}

fn settle_ingest_failure(
    home: &HomeLayout,
    group_id: &str,
    job_id: &str,
    mut error: OpError,
) -> Result<OpError, OpError> {
    let job = update(home, group_id, |value| {
        let item = array_mut(root(value), "jobs")
            .iter_mut()
            .find(|item| item["job_id"] == job_id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "job not found"))?;
        item["state"] = json!(if error.code == "space_provider_outcome_unresolved" {
            let notebook_id = item["remote_space_id"].as_str().unwrap_or_default();
            let lane = item["lane"].as_str().unwrap_or("work");
            error.message = format!(
                "{}. Check NotebookLM notebook {notebook_id:?} for Group {group_id}, {lane} lane, job {job_id}. After verifying the remote result, cancel the job to end local tracking.",
                error.message.trim_end_matches('.')
            );
            "running"
        } else {
            "failed"
        });
        item["result"] = json!({});
        item["next_run_at"] = Value::Null;
        item["updated_at"] = json!(utc_now());
        item["last_error"] = json!({"code":error.code,"message":error.message});
        Ok(item.clone())
    })?;
    error.details.insert("job_id".into(), json!(job_id));
    error.details.insert("job".into(), job);
    Ok(error)
}

pub(super) fn query(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let query = required_arg(request, "query")?;
    let lane = lane(request)?;
    let provider = provider(request);
    require_notebooklm(&provider)?;
    let source_ids = query_source_ids(request)?;
    let remote_space_id = binding_id(&load(home, &group_id)?, &lane)?;
    let result = notebooklm::query(home, &remote_space_id, &query, source_ids.as_deref())?;
    let reference_count = result.references.len();
    let referenced_source_ids = result
        .references
        .iter()
        .map(|reference| reference.source_id.clone())
        .collect::<Vec<_>>();
    let matches_requested = source_ids.as_ref().map(|requested| {
        referenced_source_ids
            .iter()
            .all(|id| requested.contains(id))
    });
    object(
        json!({"group_id":group_id,"provider":provider,"lane":lane,"provider_mode":"active","degraded":false,"answer":result.answer,"references":result.references,"reference_count":reference_count,"binding_status":"bound","requested_source_ids":source_ids,"referenced_source_ids":referenced_source_ids,"references_match_requested":matches_requested,"error":null}),
    )
}
pub(super) fn sources(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let lane = lane(request)?;
    let provider = provider(request);
    let action = string_arg(request, "action").unwrap_or_else(|| "list".into());
    require_notebooklm(&provider)?;
    let value = load(home, &group_id)?;
    let remote_space_id = binding_id(&value, &lane)?;
    if action == "list" {
        let sources = notebooklm::sources(home, &remote_space_id)?;
        return object(
            json!({"group_id":group_id,"provider":provider,"lane":lane,"provider_mode":"active","binding":value["bindings"][&lane],"action":"list","sources":sources,"list_result":{"count":sources.len()}}),
        );
    }
    require_write_permission(home, &group_id, request)?;
    let id = required_arg(request, "source_id")?;
    let change_result = match action.as_str() {
        "delete" => {
            notebooklm::delete_source(home, &remote_space_id, &id)?;
            json!({"deleted":true,"source_id":id})
        }
        "rename" => {
            let title = required_arg(request, "new_title")?;
            notebooklm::rename_source(home, &remote_space_id, &id, &title)?;
            json!({"renamed":true,"source_id":id,"title":title})
        }
        "refresh" => {
            notebooklm::refresh_source(home, &remote_space_id, &id)?;
            json!({"refreshed":true,"source_id":id})
        }
        _ => {
            return Err(OpError::new(
                "invalid_args",
                "action must be list, refresh, rename, or delete",
            ));
        }
    };
    let result_key = format!("{action}_result");
    let mut result = json!({"group_id":group_id,"provider":provider,"lane":lane,"provider_mode":"active","binding":value["bindings"][&lane],"action":action,"source_id":id});
    result[&result_key] = change_result;
    object(result)
}
pub(super) fn artifact(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    super::artifacts::handle(home, request)
}
pub(super) fn jobs(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let action = string_arg(request, "action").unwrap_or_else(|| "list".into());
    let provider = provider(request);
    require_notebooklm(&provider)?;
    if action == "list" {
        let value = load(home, &group_id)?;
        let lane_filter = string_arg(request, "lane").unwrap_or_default();
        let state_filter = string_arg(request, "state").unwrap_or_default();
        let remote_filter = string_arg(request, "remote_space_id").unwrap_or_default();
        let limit = request
            .args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 500) as usize;
        let mut jobs = array(&value, "jobs")
            .iter()
            .filter(|item| item["provider"].as_str() == Some(&provider))
            .filter(|item| lane_filter.is_empty() || item["lane"].as_str() == Some(&lane_filter))
            .filter(|item| state_filter.is_empty() || item["state"].as_str() == Some(&state_filter))
            .filter(|item| {
                remote_filter.is_empty() || item["remote_space_id"].as_str() == Some(&remote_filter)
            })
            .cloned()
            .collect::<Vec<_>>();
        jobs.sort_by(|left, right| {
            right["updated_at"]
                .as_str()
                .cmp(&left["updated_at"].as_str())
        });
        jobs.truncate(limit);
        return object(
            json!({"group_id":group_id,"provider":provider,"jobs":jobs,"queue_summary":summary(&value)}),
        );
    }
    require_write_permission(home, &group_id, request)?;
    let id = required_arg(request, "job_id")?;
    if !matches!(action.as_str(), "retry" | "cancel") {
        return Err(OpError::new(
            "invalid_args",
            "action must be list, retry, or cancel",
        ));
    }
    if action == "retry" {
        return retry_job(home, &group_id, &provider, &id);
    }
    let job = update(home, &group_id, |value| {
        let item = array_mut(root(value), "jobs")
            .iter_mut()
            .find(|item| item["job_id"] == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "job not found"))?;
        let current = item["state"].as_str().unwrap_or("");
        if action == "cancel" && !matches!(current, "pending" | "running" | "retrying") {
            return Err(io::Error::other(format!(
                "cannot cancel job in state={current}"
            )));
        }
        item["state"] = json!("canceled");
        item["updated_at"] = json!(utc_now());
        Ok(item.clone())
    })?;
    object(json!({"group_id":group_id,"job":job,"queue_summary":summary(&load(home,&group_id)?)}))
}

fn retry_job(home: &HomeLayout, group_id: &str, provider_name: &str, id: &str) -> OpResult {
    let value = load(home, group_id)?;
    let job = array(&value, "jobs")
        .iter()
        .find(|item| item["job_id"] == id)
        .cloned()
        .ok_or_else(|| OpError::new("not_found", "job not found"))?;
    let current = job["state"].as_str().unwrap_or("");
    if !matches!(current, "pending" | "failed" | "canceled" | "cancelled") {
        return Err(OpError::new(
            "invalid_state",
            format!("cannot retry job in state={current}"),
        ));
    }
    let stored_provider = job["provider"]
        .as_str()
        .filter(|value| !value.is_empty())
        .unwrap_or(provider_name);
    if stored_provider != provider_name {
        return Err(OpError::new(
            "provider_mismatch",
            format!("job provider is {stored_provider}, not requested provider {provider_name}"),
        ));
    }
    let payload = job
        .get("payload")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let kind = job["kind"].as_str().unwrap_or("context_sync");
    let lane_name = job["lane"].as_str().unwrap_or("work");
    require_notebooklm(stored_provider)?;
    if lane_name != "work" {
        return Err(OpError::new(
            "capability_unavailable",
            "legacy memory-sync jobs are read-only after automatic synchronization retirement",
        ));
    }
    let current_remote_space_id = binding_id(&value, lane_name)?;
    let remote_space_id = match job["remote_space_id"]
        .as_str()
        .filter(|value| !value.is_empty())
    {
        Some(remote_space_id) => remote_space_id.to_owned(),
        None => current_remote_space_id.clone(),
    };
    if remote_space_id != current_remote_space_id {
        let mut error = OpError::new(
            "binding_changed",
            "job target no longer matches the current work binding; submit a new ingest for the current binding",
        );
        error
            .details
            .insert("job_remote_space_id".into(), json!(remote_space_id));
        error.details.insert(
            "current_remote_space_id".into(),
            json!(current_remote_space_id),
        );
        return Err(error);
    }
    let input = job_ingest_input(home, group_id, &job, kind, &payload)?;
    update(home, group_id, |value| {
        let item = array_mut(root(value), "jobs")
            .iter_mut()
            .find(|item| item["job_id"] == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "job not found"))?;
        item["state"] = json!("running");
        item["remote_space_id"] = json!(remote_space_id);
        item["attempt"] = json!(item["attempt"].as_u64().unwrap_or(0) + 1);
        item["result"] = json!({});
        item["next_run_at"] = Value::Null;
        item["updated_at"] = json!(utc_now());
        item["last_error"] = json!({"code":"","message":""});
        Ok(item.clone())
    })?;
    let remote_source = match ingest_remote_source(home, &remote_space_id, &input) {
        Ok(source) => source,
        Err(error) => return Err(settle_ingest_failure(home, group_id, id, error)?),
    };
    let source_type = input.source_type();
    let ingest_result = json!({
        "provider":stored_provider,"remote_space_id":remote_space_id,"accepted":true,
        "kind":kind,"source_mode":source_type,"source_type":source_type,
        "source_id":remote_source.id,"title":remote_source.title
    });
    let job = settle_ingest_success(home, group_id, id, &ingest_result)?;
    object(json!({
        "group_id":group_id,"provider":stored_provider,"job":job,
        "source_id":remote_source.id,
        "ingest_result":ingest_result,
        "queue_summary":summary(&load(home,group_id)?)
    }))
}

#[derive(Debug)]
enum IngestInput {
    Text {
        title: String,
        content: String,
        source_type: String,
    },
    Url {
        url: String,
        title: Option<String>,
        source_type: String,
    },
    Drive {
        title: String,
        file_id: String,
        mime_type: String,
        source_type: String,
    },
    File {
        path: std::path::PathBuf,
        title: String,
        source_type: String,
    },
}

impl IngestInput {
    fn source_type(&self) -> &str {
        match self {
            Self::Text { source_type, .. }
            | Self::Url { source_type, .. }
            | Self::Drive { source_type, .. }
            | Self::File { source_type, .. } => source_type,
        }
    }
}

fn ingest_input(kind: &str, payload: &Map<String, Value>) -> Result<IngestInput, OpError> {
    let title = ["title", "path"]
        .into_iter()
        .filter_map(|name| payload.get(name).and_then(Value::as_str))
        .map(str::trim)
        .find(|value| !value.is_empty())
        .unwrap_or(kind)
        .to_owned();

    if kind == "context_sync" {
        let content = text_content(payload)
            .unwrap_or_else(|| serde_json::to_string_pretty(payload).unwrap_or_default());
        return Ok(IngestInput::Text {
            title,
            content,
            source_type: "pasted_text".into(),
        });
    }
    if kind != "resource_ingest" {
        return Err(OpError::new(
            "invalid_args",
            "kind must be context_sync or resource_ingest",
        ));
    }

    let requested = payload
        .get("source_type")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(normalize_source_type)
        .unwrap_or_else(|| infer_source_type(payload));
    match requested {
        "pasted_text" => {
            let content = text_content(payload).ok_or_else(|| {
                OpError::new(
                    "invalid_args",
                    "content is required for resource_ingest source_type=pasted_text",
                )
            })?;
            Ok(IngestInput::Text {
                title,
                content,
                source_type: "pasted_text".into(),
            })
        }
        "web_page" | "youtube" => {
            let url = payload
                .get("url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    OpError::new(
                        "invalid_args",
                        format!("url is required for resource_ingest source_type={requested}"),
                    )
                })?
                .to_owned();
            let classified = cccc_notebooklm::classify_url_source(&url).map_err(|error| {
                OpError::new(
                    "invalid_args",
                    format!("invalid NotebookLM source URL: {error}"),
                )
            })?;
            if requested == "youtube" && classified != cccc_notebooklm::UrlSourceKind::YouTube {
                return Err(OpError::new(
                    "invalid_args",
                    "source_type=youtube requires a recognizable YouTube video URL",
                ));
            }
            Ok(IngestInput::Url {
                url,
                title: payload
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                source_type: match classified {
                    cccc_notebooklm::UrlSourceKind::WebPage => "web_page",
                    cccc_notebooklm::UrlSourceKind::YouTube => "youtube",
                }
                .into(),
            })
        }
        "google_docs" | "google_slides" | "google_spreadsheet" => {
            let file_id = payload
                .get("file_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    OpError::new(
                        "invalid_args",
                        format!("file_id is required for resource_ingest source_type={requested}"),
                    )
                })?
                .to_owned();
            let expected_mime_type = drive_mime_type(requested);
            if let Some(mime_type) = payload
                .get("mime_type")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                && mime_type != expected_mime_type
            {
                return Err(OpError::new(
                    "invalid_args",
                    format!("source_type={requested} requires mime_type={expected_mime_type}"),
                ));
            }
            Ok(IngestInput::Drive {
                title,
                file_id,
                mime_type: expected_mime_type.into(),
                source_type: requested.into(),
            })
        }
        "file" => {
            let path = ["file_path", "path"]
                .into_iter()
                .filter_map(|name| payload.get(name).and_then(Value::as_str))
                .map(str::trim)
                .find(|value| !value.is_empty())
                .ok_or_else(|| {
                    OpError::new(
                        "invalid_args",
                        "file_path is required for resource_ingest source_type=file",
                    )
                })?;
            let file_title = payload
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .or_else(|| Path::new(path).file_name().and_then(|value| value.to_str()))
                .unwrap_or(kind)
                .to_owned();
            Ok(IngestInput::File {
                path: path.into(),
                title: file_title,
                source_type: "file".into(),
            })
        }
        other => Err(OpError::new(
            "invalid_args",
            format!("unsupported resource_ingest source_type: {other}"),
        )),
    }
}

fn ingest_remote_source(
    home: &HomeLayout,
    notebook_id: &str,
    input: &IngestInput,
) -> Result<cccc_notebooklm::Source, OpError> {
    match input {
        IngestInput::Text { title, content, .. } => {
            notebooklm::add_text(home, notebook_id, title, content)
        }
        IngestInput::Url { url, title, .. } => {
            notebooklm::add_url(home, notebook_id, url, title.as_deref())
        }
        IngestInput::Drive {
            title,
            file_id,
            mime_type,
            ..
        } => notebooklm::add_drive(home, notebook_id, file_id, title, mime_type),
        IngestInput::File { path, title, .. } => {
            notebooklm::add_file(home, notebook_id, path, Some(title))
        }
    }
}

fn resolve_ingest_input(
    scope: Option<&cccc_core::Scope>,
    input: IngestInput,
) -> Result<IngestInput, OpError> {
    let IngestInput::File {
        path,
        title,
        source_type,
    } = input
    else {
        return Ok(input);
    };
    let scope = scope.ok_or_else(|| {
        OpError::new(
            "scope_required",
            "an attached project scope is required for local-file ingestion",
        )
    })?;
    let path = resolve_local_file(Path::new(&scope.url), &path)?;
    Ok(IngestInput::File {
        path,
        title,
        source_type,
    })
}

/// What a retry sends. A local file is read again only from the scope recorded with its job.
fn job_ingest_input(
    home: &HomeLayout,
    group_id: &str,
    job: &Value,
    kind: &str,
    payload: &Map<String, Value>,
) -> Result<IngestInput, OpError> {
    let input = ingest_input(kind, payload)?;
    if !matches!(input, IngestInput::File { .. }) {
        return Ok(input);
    }
    let recorded = job["scope_digest"].as_str().unwrap_or_default();
    let group = GroupStore::new(home.clone())
        .and_then(|store| store.load(group_id))
        .map_err(OpError::io)?;
    let scope = group
        .scopes
        .iter()
        .find(|scope| !recorded.is_empty() && scope_digest(&scope.url) == recorded);
    let Some(scope) = scope else {
        let mut error = OpError::new(
            "scope_changed",
            "cannot confirm the project directory this job's local file was read from; start a new ingest from the current directory, with a new idempotency key if you pass one",
        );
        error.details.insert("job_id".into(), job["job_id"].clone());
        return Err(error);
    };
    resolve_ingest_input(Some(scope), input)
}

fn resolve_local_file(scope_root: &Path, requested: &Path) -> Result<std::path::PathBuf, OpError> {
    let scope_root = scope_root.canonicalize().map_err(|error| {
        OpError::new(
            "invalid_project_root",
            format!("attached project scope is unavailable: {error}"),
        )
    })?;
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        scope_root.join(requested)
    };
    let candidate = candidate.canonicalize().map_err(|error| {
        OpError::new(
            "invalid_args",
            format!("local source file is unavailable: {error}"),
        )
    })?;
    if !candidate.starts_with(&scope_root) {
        return Err(OpError::new(
            "invalid_args",
            "local source file must be inside the attached project scope",
        ));
    }
    let metadata = candidate.metadata().map_err(OpError::io)?;
    if !metadata.is_file() {
        return Err(OpError::new(
            "invalid_args",
            "local source path must name a regular file",
        ));
    }
    let extension = candidate
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| format!(".{}", value.to_ascii_lowercase()))
        .unwrap_or_default();
    if !LOCAL_FILE_EXTENSIONS.contains(&extension.as_str()) {
        return Err(OpError::new(
            "space_source_unsupported_format",
            format!(
                "unsupported local source format: {}",
                if extension.is_empty() {
                    "(no extension)"
                } else {
                    &extension
                }
            ),
        ));
    }
    if metadata.len() > MAX_LOCAL_FILE_SIZE_BYTES {
        return Err(OpError::new(
            "space_source_file_too_large",
            "local source exceeds the 200 MiB NotebookLM limit",
        ));
    }
    Ok(candidate)
}

fn drive_mime_type(source_type: &str) -> &'static str {
    match source_type {
        "google_slides" => "application/vnd.google-apps.presentation",
        "google_spreadsheet" => "application/vnd.google-apps.spreadsheet",
        _ => "application/vnd.google-apps.document",
    }
}

fn text_content(payload: &Map<String, Value>) -> Option<String> {
    ["content", "text"]
        .into_iter()
        .filter_map(|name| payload.get(name).and_then(Value::as_str))
        .find(|value| !value.trim().is_empty())
        .map(str::to_owned)
}

fn normalize_source_type(value: &str) -> &str {
    match value {
        "text" => "pasted_text",
        "url" => "web_page",
        "local_file" | "path" => "file",
        "google_doc" | "drive_doc" => "google_docs",
        "google_slide" | "drive_slide" => "google_slides",
        "google_sheet" | "google_sheets" | "drive_sheet" => "google_spreadsheet",
        other => other,
    }
}

fn infer_source_type(payload: &Map<String, Value>) -> &str {
    if payload
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.trim().is_empty())
    {
        return if payload
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(|url| {
                cccc_notebooklm::classify_url_source(url)
                    .is_ok_and(|kind| kind == cccc_notebooklm::UrlSourceKind::YouTube)
            }) {
            "youtube"
        } else {
            "web_page"
        };
    }
    if ["file_path", "path"].into_iter().any(|name| {
        payload
            .get(name)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.trim().is_empty())
    }) {
        return "file";
    }
    if payload
        .get("file_id")
        .and_then(Value::as_str)
        .is_some_and(|value| !value.trim().is_empty())
    {
        return "google_docs";
    }
    "pasted_text"
}

pub(super) fn sync(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    super::sync::handle(home, request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_notebooklm::Source;

    #[test]
    fn native_resource_ingest_accepts_current_non_file_sources() {
        let text = json!({"source_type":"text","content":"hello"});
        let input = ingest_input("resource_ingest", text.as_object().expect("text payload"))
            .expect("pasted text");
        assert_eq!(input.source_type(), "pasted_text");
        assert!(matches!(input, IngestInput::Text { content, .. } if content == "hello"));

        let url = json!({"source_type":"web_page","url":"https://example.test"});
        let input = ingest_input("resource_ingest", url.as_object().expect("url payload"))
            .expect("URL input");
        assert!(
            matches!(input, IngestInput::Url { ref source_type, .. } if source_type == "web_page")
        );

        let youtube = json!({"url":"https://www.youtube.com/watch?v=abc123"});
        let input = ingest_input(
            "resource_ingest",
            youtube.as_object().expect("YouTube payload"),
        )
        .expect("YouTube input");
        assert!(
            matches!(input, IngestInput::Url { ref source_type, .. } if source_type == "youtube")
        );

        let explicit_youtube = json!({"source_type":"youtube","url":"https://example.test"});
        let error = ingest_input(
            "resource_ingest",
            explicit_youtube
                .as_object()
                .expect("invalid YouTube payload"),
        )
        .expect_err("explicit YouTube input must not downgrade to a Web page");
        assert_eq!(error.code, "invalid_args");

        let invalid_url = json!({"source_type":"web_page","url":"file:///tmp/secret"});
        let error = ingest_input(
            "resource_ingest",
            invalid_url.as_object().expect("invalid URL payload"),
        )
        .expect_err("unsafe URL must fail before provider mutation");
        assert_eq!(error.code, "invalid_args");

        let drive = json!({"source_type":"google_sheet","file_id":"drive-1","title":"Sheet"});
        let input = ingest_input("resource_ingest", drive.as_object().expect("Drive payload"))
            .expect("Drive input");
        assert!(matches!(
            input,
            IngestInput::Drive { ref source_type, ref mime_type, .. }
                if source_type == "google_spreadsheet"
                    && mime_type == "application/vnd.google-apps.spreadsheet"
        ));

        let file = json!({"source_type":"file","file_path":"notes.md"});
        let input = ingest_input("resource_ingest", file.as_object().expect("file payload"))
            .expect("file input");
        assert!(matches!(
            input,
            IngestInput::File { ref path, ref title, ref source_type }
                if path == Path::new("notes.md") && title == "notes.md" && source_type == "file"
        ));
    }

    #[test]
    fn local_file_resolution_is_confined_to_the_attached_scope() {
        let scope = tempfile::tempdir().expect("scope");
        let outside = tempfile::tempdir().expect("outside");
        std::fs::write(scope.path().join("notes.md"), "inside").expect("inside file");
        std::fs::write(scope.path().join("book.epub"), "inside").expect("EPUB file");
        std::fs::write(outside.path().join("secret.md"), "outside").expect("outside file");

        let resolved = resolve_local_file(scope.path(), Path::new("notes.md"))
            .expect("relative attached-scope file");
        assert_eq!(
            resolved,
            scope
                .path()
                .join("notes.md")
                .canonicalize()
                .expect("canonical Markdown fixture")
        );
        assert_eq!(
            resolve_local_file(scope.path(), Path::new("book.epub")).expect("EPUB source"),
            scope
                .path()
                .join("book.epub")
                .canonicalize()
                .expect("canonical EPUB fixture")
        );

        let error = resolve_local_file(scope.path(), &outside.path().join("secret.md"))
            .expect_err("absolute file outside scope must be rejected");
        assert_eq!(error.code, "invalid_args");
    }

    #[cfg(unix)]
    #[test]
    fn local_file_resolution_rejects_symlink_escape() {
        use std::os::unix::fs::symlink;

        let scope = tempfile::tempdir().expect("scope");
        let outside = tempfile::tempdir().expect("outside");
        let secret = outside.path().join("secret.md");
        std::fs::write(&secret, "outside").expect("outside file");
        symlink(&secret, scope.path().join("link.md")).expect("symlink");

        let error = resolve_local_file(scope.path(), Path::new("link.md"))
            .expect_err("symlink escape must be rejected");
        assert_eq!(error.code, "invalid_args");
    }

    #[test]
    fn context_sync_preserves_structured_payload_fallback() {
        let payload = json!({"decision":"ship"});
        let input = ingest_input(
            "context_sync",
            payload.as_object().expect("context payload"),
        )
        .expect("context sync");
        assert!(matches!(
            input,
            IngestInput::Text { content, .. }
                if content.contains("\"decision\": \"ship\"")
        ));
    }

    #[test]
    fn native_ingest_jobs_are_durable_before_and_after_provider_settlement() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("group store")
            .create("durable ingest", "")
            .expect("group");
        let payload = json!({"content":"durable"});
        let payload = payload.as_object().expect("payload");
        let digest = "sha256:fixture";
        let key = normalized_idempotency_key(
            None,
            "notebooklm",
            "work",
            "notebook-fixture",
            "context_sync",
            digest,
        );
        let key = JobKey {
            stored: Some(&key),
            legacy: None,
            scope_digest: None,
        };
        let (running, deduped) = begin_ingest_job(
            &home,
            &group.group_id,
            "notebooklm",
            "work",
            "notebook-fixture",
            "context_sync",
            payload,
            digest,
            18,
            &key,
        )
        .expect("begin ingest job");
        assert!(!deduped);
        assert_eq!(running["state"], "running");
        assert_eq!(running["attempt"], 1);

        let unresolved = settle_ingest_failure(
            &home,
            &group.group_id,
            running["job_id"].as_str().expect("job id"),
            OpError::new(
                "space_provider_outcome_unresolved",
                "provider may have created the source",
            ),
        )
        .expect("record unresolved job");
        assert!(unresolved.message.contains("notebook-fixture"));
        assert!(unresolved.message.contains("work lane"));
        assert!(
            unresolved
                .message
                .contains(running["job_id"].as_str().expect("job id"))
        );
        let unresolved_job = &unresolved.details["job"];
        assert_eq!(unresolved_job["state"], "running");
        assert_eq!(
            unresolved_job["last_error"]["code"],
            "space_provider_outcome_unresolved"
        );

        let (same_job, unresolved_deduped) = begin_ingest_job(
            &home,
            &group.group_id,
            "notebooklm",
            "work",
            "notebook-fixture",
            "context_sync",
            payload,
            digest,
            18,
            &key,
        )
        .expect("dedupe unresolved ingest");
        assert!(unresolved_deduped);
        assert_eq!(same_job["job_id"], running["job_id"]);

        let blocked = retry_job(
            &home,
            &group.group_id,
            "notebooklm",
            running["job_id"].as_str().expect("job id"),
        )
        .expect_err("unresolved work must not be retried directly");
        assert_eq!(blocked.code, "invalid_state");

        let failed = settle_ingest_failure(
            &home,
            &group.group_id,
            running["job_id"].as_str().expect("job id"),
            OpError::new("space_provider_timeout", "provider timed out"),
        )
        .expect("settle failed job");
        let failed = &failed.details["job"];
        assert_eq!(failed["state"], "failed");
        assert_eq!(failed["last_error"]["code"], "space_provider_timeout");

        let (retry, retry_deduped) = begin_ingest_job(
            &home,
            &group.group_id,
            "notebooklm",
            "work",
            "notebook-fixture",
            "context_sync",
            payload,
            digest,
            18,
            &key,
        )
        .expect("begin replacement after terminal failure");
        assert!(!retry_deduped);
        assert_ne!(retry["job_id"], running["job_id"]);

        let source = Source {
            id: "source-fixture".into(),
            title: Some("Fixture source".into()),
            kind: "text".into(),
            status: "ready".into(),
            url: None,
            drive_document_id: None,
        };
        let result = json!({"source_id":source.id});
        let succeeded = settle_ingest_success(
            &home,
            &group.group_id,
            retry["job_id"].as_str().expect("retry job id"),
            &result,
        )
        .expect("settle successful job");
        assert_eq!(succeeded["state"], "succeeded");
        assert_eq!(succeeded["result"]["source_id"], "source-fixture");
    }

    #[test]
    fn ingest_reuses_the_pending_job_after_its_local_file_is_removed() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("group store");
        let mut group = store.create("ingest recovery", "").expect("group");
        group.scopes.push(cccc_core::Scope {
            scope_key: "s_fixture".into(),
            url: temp.path().to_string_lossy().into_owned(),
            label: "fixture".into(),
            git_remote: String::new(),
        });
        group.active_scope_key = "s_fixture".into();
        store.save(&group).expect("save scope");
        update(&home, &group.group_id, |value| {
            value["bindings"]["work"]["remote_space_id"] = json!("notebook-original");
            value["bindings"]["work"]["status"] = json!("bound");
            Ok(())
        })
        .expect("bind fixture");
        let file = temp.path().join("notes.md");
        std::fs::write(&file, "fixture").expect("source file");
        let payload = json!({"source_type":"file","file_path":"notes.md"});
        let (job, _) = begin_ingest_job(
            &home,
            &group.group_id,
            "notebooklm",
            "work",
            "notebook-original",
            "resource_ingest",
            payload.as_object().expect("file payload"),
            "sha256:fixture",
            1,
            &JobKey {
                stored: Some("fixture-request"),
                legacy: None,
                scope_digest: Some(&scope_digest(&temp.path().to_string_lossy())),
            },
        )
        .expect("create job");
        let job_id = job["job_id"].as_str().expect("job id");
        settle_ingest_failure(
            &home,
            &group.group_id,
            job_id,
            OpError::new(
                "space_provider_outcome_unresolved",
                "possible source ID source-fixture needs verification",
            ),
        )
        .expect("record uncertain result");
        std::fs::remove_file(file).expect("remove source file");

        let mut request = DaemonRequest {
            v: 1,
            op: "group_space_ingest".into(),
            args: json!({
                "group_id": group.group_id,
                "lane": "work",
                "kind": "resource_ingest",
                "payload": payload,
                "idempotency_key": "fixture-request"
            })
            .as_object()
            .expect("request args")
            .clone(),
        };
        let response = ingest(&home, &request).expect("dedupe original request");
        assert_eq!(response["job_id"], job_id);
        assert_eq!(response["deduped"], true);
        assert_eq!(response["job"]["attempt"], 1);
        assert_eq!(response["job"]["state"], "running");

        request.args.insert("lane".into(), json!("memory"));
        let error = ingest(&home, &request).expect_err("memory lane rejects ingest");
        assert_eq!(error.code, "invalid_args");
    }

    #[test]
    fn retry_rejects_a_job_for_a_previous_work_binding() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("group store")
            .create("rebound work notebook", "")
            .expect("group");
        update(&home, &group.group_id, |value| {
            value["bindings"]["work"]["remote_space_id"] = json!("notebook-current");
            value["bindings"]["work"]["status"] = json!("bound");
            array_mut(root(value), "jobs").push(json!({
                "job_id":"spj_previous_binding",
                "group_id":group.group_id,
                "provider":"notebooklm",
                "lane":"work",
                "remote_space_id":"notebook-previous",
                "kind":"context_sync",
                "payload":{"content":"must not reach the previous notebook"},
                "state":"failed",
                "attempt":1,
                "last_error":{"code":"space_provider_timeout","message":"timeout"}
            }));
            Ok(())
        })
        .expect("stale job fixture");

        let error = retry_job(&home, &group.group_id, "notebooklm", "spj_previous_binding")
            .expect_err("retry must not write to a previous notebook binding");
        assert_eq!(error.code, "binding_changed");
        assert_eq!(error.details["job_remote_space_id"], "notebook-previous");
        assert_eq!(error.details["current_remote_space_id"], "notebook-current");

        let stored = load(&home, &group.group_id).expect("stored jobs");
        let job = array(&stored, "jobs")
            .iter()
            .find(|job| job["job_id"] == "spj_previous_binding")
            .expect("stale job remains inspectable");
        assert_eq!(job["state"], "failed");
        assert_eq!(job["attempt"], 1);
    }

    #[test]
    fn retired_memory_sync_jobs_cannot_be_retried() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("group store")
            .create("legacy memory sync", "")
            .expect("group");
        update(&home, &group.group_id, |value| {
            array_mut(root(value), "jobs").push(json!({
                "job_id":"spj_legacy_memory",
                "provider":"notebooklm",
                "lane":"memory",
                "remote_space_id":"nb-memory",
                "kind":"context_sync",
                "payload":{"content":"legacy"},
                "state":"failed"
            }));
            Ok(())
        })
        .expect("legacy memory job");

        let error = retry_job(&home, &group.group_id, "notebooklm", "spj_legacy_memory")
            .expect_err("retired automatic sync must stay read-only");
        assert_eq!(error.code, "capability_unavailable");
    }

    struct TwoScopes {
        _temp: tempfile::TempDir,
        home: HomeLayout,
        group_id: String,
        a: std::path::PathBuf,
        b: std::path::PathBuf,
    }

    impl TwoScopes {
        fn digest_a(&self) -> String {
            scope_digest(&self.a.to_string_lossy())
        }

        fn digest_b(&self) -> String {
            scope_digest(&self.b.to_string_lossy())
        }
    }

    /// A Group bound to one work notebook, with scopes A (active) and B that both hold notes.md.
    fn two_scopes() -> TwoScopes {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("group store");
        let mut group = store.create("two scopes", "").expect("group");
        let mut roots = Vec::new();
        for key in ["s_a", "s_b"] {
            let root = temp.path().join(key);
            std::fs::create_dir_all(&root).expect("scope root");
            std::fs::write(root.join("notes.md"), key).expect("source file");
            let root = root.canonicalize().expect("canonical scope root");
            group.scopes.push(cccc_core::Scope {
                scope_key: key.into(),
                url: root.to_string_lossy().into_owned(),
                label: key.into(),
                git_remote: String::new(),
            });
            roots.push(root);
        }
        group.active_scope_key = "s_a".into();
        store.save(&group).expect("save scopes");
        update(&home, &group.group_id, |value| {
            value["bindings"]["work"]["remote_space_id"] = json!("notebook-shared");
            value["bindings"]["work"]["status"] = json!("bound");
            Ok(())
        })
        .expect("bind work notebook");
        let b = roots.pop().expect("scope b");
        let a = roots.pop().expect("scope a");
        TwoScopes {
            _temp: temp,
            home,
            group_id: group.group_id,
            a,
            b,
        }
    }

    fn change_scopes(
        home: &HomeLayout,
        group_id: &str,
        change: impl FnOnce(&mut cccc_core::GroupDoc),
    ) {
        let store = GroupStore::new(home.clone()).expect("group store");
        let mut group = store.load(group_id).expect("group");
        change(&mut group);
        store.save(&group).expect("save scopes");
    }

    fn activate(fixture: &TwoScopes, scope_key: &str) {
        change_scopes(&fixture.home, &fixture.group_id, |group| {
            group.active_scope_key = scope_key.into();
        });
    }

    fn notes_payload() -> Value {
        json!({"source_type":"file","file_path":"notes.md"})
    }

    fn notes_request(group_id: &str, idempotency_key: Option<&str>) -> DaemonRequest {
        let mut args = json!({
            "group_id": group_id,
            "lane": "work",
            "kind": "resource_ingest",
            "payload": notes_payload()
        });
        if let Some(key) = idempotency_key {
            args["idempotency_key"] = json!(key);
        }
        DaemonRequest {
            v: 1,
            op: "group_space_ingest".into(),
            args: args.as_object().expect("request args").clone(),
        }
    }

    /// The key earlier releases derived for notes.md when the caller gave none.
    fn legacy_notes_key() -> String {
        let payload = notes_payload();
        let bytes =
            serde_json::to_vec(payload.as_object().expect("payload")).expect("payload bytes");
        let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
        normalized_idempotency_key(
            None,
            "notebooklm",
            "work",
            "notebook-shared",
            "resource_ingest",
            &digest,
        )
    }

    /// The key ingest now derives for notes.md read from the scope with this digest.
    fn notes_key(scope_digest: &str) -> String {
        file_idempotency_key("notebooklm", "work", &legacy_notes_key(), scope_digest)
    }

    /// Store a notes.md job as an earlier attempt, release or scope left it.
    fn push_notes_job(
        fixture: &TwoScopes,
        job_id: &str,
        key: &str,
        state: &str,
        scope_digest: Option<&str>,
    ) {
        update(&fixture.home, &fixture.group_id, |value| {
            let mut job = json!({
                "job_id": job_id,
                "group_id": fixture.group_id,
                "provider": "notebooklm",
                "lane": "work",
                "remote_space_id": "notebook-shared",
                "kind": "resource_ingest",
                "payload": notes_payload(),
                "idempotency_key": key,
                "state": state,
                "attempt": 1,
                "result": {},
                "last_error": {"code": "", "message": ""}
            });
            if let Some(digest) = scope_digest {
                job["scope_digest"] = json!(digest);
            }
            array_mut(root(value), "jobs").push(job);
            Ok(())
        })
        .expect("job fixture");
    }

    /// Without a readable notes.md, a broken reuse check fails locally instead of uploading.
    fn remove_sources(fixture: &TwoScopes) {
        for root in [&fixture.a, &fixture.b] {
            std::fs::remove_file(root.join("notes.md")).expect("remove source");
        }
    }

    fn drop_job(fixture: &TwoScopes, job_id: &str) {
        update(&fixture.home, &fixture.group_id, |value| {
            array_mut(root(value), "jobs").retain(|job| job["job_id"] != job_id);
            Ok(())
        })
        .expect("drop job");
    }

    fn stored_job(fixture: &TwoScopes, job_id: &str) -> Value {
        let stored = load(&fixture.home, &fixture.group_id).expect("stored jobs");
        array(&stored, "jobs")
            .iter()
            .find(|job| job["job_id"] == job_id)
            .cloned()
            .expect("stored job")
    }

    #[test]
    fn a_derived_key_reuses_a_file_job_only_in_the_scope_it_was_read_from() {
        let fixture = two_scopes();
        let key_a = notes_key(&fixture.digest_a());
        push_notes_job(
            &fixture,
            "spj_scope_a",
            &key_a,
            "succeeded",
            Some(&fixture.digest_a()),
        );
        // Without its own file, scope B fails to resolve instead of reporting A's upload.
        activate(&fixture, "s_b");
        std::fs::remove_file(fixture.b.join("notes.md")).expect("remove B source");
        let error = ingest(&fixture.home, &notes_request(&fixture.group_id, None))
            .expect_err("scope B is a new ingest");
        assert_eq!(error.code, "invalid_args");
        assert!(
            error.message.contains("local source file is unavailable"),
            "{}",
            error.message
        );

        // Back in A the job is reused before the file is read.
        std::fs::remove_file(fixture.a.join("notes.md")).expect("remove A source");
        activate(&fixture, "s_a");
        let response = ingest(&fixture.home, &notes_request(&fixture.group_id, None))
            .expect("scope A reuses its job");
        assert_eq!(response["job_id"], "spj_scope_a");
        assert_eq!(response["deduped"], true);
        assert_eq!(response["job"]["idempotency_key"], key_a.as_str());
    }

    #[test]
    fn each_returned_file_key_resends_to_its_own_job() {
        let fixture = two_scopes();
        let key_a = notes_key(&fixture.digest_a());
        let key_b = notes_key(&fixture.digest_b());
        assert_ne!(key_a, key_b);
        assert!(key_b.len() <= 256, "{}", key_b.len());
        push_notes_job(
            &fixture,
            "spj_a",
            &key_a,
            "succeeded",
            Some(&fixture.digest_a()),
        );
        push_notes_job(
            &fixture,
            "spj_b",
            &key_b,
            "succeeded",
            Some(&fixture.digest_b()),
        );
        remove_sources(&fixture);
        // A caller resends the key it got for B while A is active.
        let response = ingest(
            &fixture.home,
            &notes_request(&fixture.group_id, Some(&key_b)),
        )
        .expect("explicit resend");
        assert_eq!(response["job_id"], "spj_b");
        assert_eq!(response["deduped"], true);
    }

    #[test]
    fn a_running_file_job_is_reused_by_its_derived_key_after_the_file_is_removed() {
        let fixture = two_scopes();
        push_notes_job(
            &fixture,
            "spj_uncertain",
            &notes_key(&fixture.digest_a()),
            "running",
            Some(&fixture.digest_a()),
        );
        std::fs::remove_file(fixture.a.join("notes.md")).expect("remove A source");
        let response = ingest(&fixture.home, &notes_request(&fixture.group_id, None))
            .expect("uncertain job is returned");
        assert_eq!(response["job_id"], "spj_uncertain");
        assert_eq!(response["deduped"], true);
        assert_eq!(response["job"]["state"], "running");
    }

    #[test]
    fn a_file_job_from_before_scope_recording_is_reused_only_while_its_outcome_is_open() {
        let fixture = two_scopes();
        activate(&fixture, "s_b");
        std::fs::remove_file(fixture.b.join("notes.md")).expect("remove B source");
        for state in ["succeeded", "pending"] {
            let job_id = format!("spj_legacy_{state}");
            push_notes_job(&fixture, &job_id, &legacy_notes_key(), state, None);
            let error = ingest(&fixture.home, &notes_request(&fixture.group_id, None))
                .expect_err("a legacy job without an open outcome is not reused");
            assert_eq!(error.code, "invalid_args", "{state}");
            drop_job(&fixture, &job_id);
        }

        push_notes_job(
            &fixture,
            "spj_legacy_running",
            &legacy_notes_key(),
            "running",
            None,
        );
        let response = ingest(&fixture.home, &notes_request(&fixture.group_id, None))
            .expect("an uncertain legacy job may already be in the notebook");
        assert_eq!(response["job_id"], "spj_legacy_running");
        assert_eq!(response["deduped"], true);
    }

    #[test]
    fn without_an_attached_scope_a_derived_file_key_finds_only_an_open_legacy_upload() {
        let fixture = two_scopes();
        change_scopes(&fixture.home, &fixture.group_id, |group| {
            group.scopes.clear();
            group.active_scope_key.clear();
        });
        push_notes_job(
            &fixture,
            "spj_legacy_done",
            &legacy_notes_key(),
            "succeeded",
            None,
        );
        let error = ingest(&fixture.home, &notes_request(&fixture.group_id, None))
            .expect_err("nothing can be read without a scope");
        assert_eq!(error.code, "scope_required");

        push_notes_job(
            &fixture,
            "spj_legacy_open",
            &legacy_notes_key(),
            "running",
            None,
        );
        let response = ingest(&fixture.home, &notes_request(&fixture.group_id, None))
            .expect("open legacy upload");
        assert_eq!(response["job_id"], "spj_legacy_open");

        push_notes_job(
            &fixture,
            "spj_explicit",
            "client-key",
            "succeeded",
            Some(&fixture.digest_a()),
        );
        let response = ingest(
            &fixture.home,
            &notes_request(&fixture.group_id, Some("client-key")),
        )
        .expect("explicit key without a scope");
        assert_eq!(response["job_id"], "spj_explicit");
    }

    #[test]
    fn an_explicit_key_reuses_its_file_job_in_any_scope() {
        let fixture = two_scopes();
        push_notes_job(
            &fixture,
            "spj_explicit",
            "client-key",
            "succeeded",
            Some(&fixture.digest_a()),
        );
        activate(&fixture, "s_b");
        remove_sources(&fixture);
        let response = ingest(
            &fixture.home,
            &notes_request(&fixture.group_id, Some("client-key")),
        )
        .expect("explicit key reuse");
        assert_eq!(response["job_id"], "spj_explicit");
        assert_eq!(response["deduped"], true);
    }

    #[test]
    fn a_new_file_job_keeps_its_scope_digest_through_a_save() {
        let fixture = two_scopes();
        let digest = fixture.digest_a();
        let key = notes_key(&digest);
        let legacy = legacy_notes_key();
        let payload = notes_payload();
        let (job, deduped) = begin_ingest_job(
            &fixture.home,
            &fixture.group_id,
            "notebooklm",
            "work",
            "notebook-shared",
            "resource_ingest",
            payload.as_object().expect("payload"),
            "sha256:fixture",
            1,
            &JobKey {
                stored: Some(&key),
                legacy: Some(&legacy),
                scope_digest: Some(&digest),
            },
        )
        .expect("create job");
        assert!(!deduped);
        let stored = stored_job(&fixture, job["job_id"].as_str().expect("job id"));
        assert_eq!(stored["scope_digest"], digest.as_str());
        assert_eq!(stored["idempotency_key"], key.as_str());
        assert!(
            !stored.to_string().contains(&*fixture.a.to_string_lossy()),
            "the job must not expose the directory path"
        );
    }

    #[test]
    fn a_retry_reads_a_file_from_the_scope_recorded_with_its_job() {
        let fixture = two_scopes();
        activate(&fixture, "s_b");
        let payload = notes_payload();
        let payload = payload.as_object().expect("payload");
        let job = json!({"job_id": "spj_a", "scope_digest": fixture.digest_a()});
        let input = job_ingest_input(
            &fixture.home,
            &fixture.group_id,
            &job,
            "resource_ingest",
            payload,
        )
        .expect("recorded scope");
        let IngestInput::File { path, .. } = input else {
            panic!("expected a local file");
        };
        assert_eq!(path, fixture.a.join("notes.md"));

        let legacy = json!({"job_id": "spj_legacy"});
        let error = job_ingest_input(
            &fixture.home,
            &fixture.group_id,
            &legacy,
            "resource_ingest",
            payload,
        )
        .expect_err("a legacy file job has no recorded scope");
        assert_eq!(error.code, "scope_changed");
        assert_eq!(error.details["job_id"], "spj_legacy");

        let text = json!({"content": "notes"});
        let input = job_ingest_input(
            &fixture.home,
            &fixture.group_id,
            &legacy,
            "context_sync",
            text.as_object().expect("text payload"),
        )
        .expect("non-file jobs need no scope");
        assert!(matches!(input, IngestInput::Text { .. }));
    }

    #[test]
    fn retry_refuses_a_file_job_whose_scope_is_no_longer_attached() {
        let fixture = two_scopes();
        push_notes_job(
            &fixture,
            "spj_detached",
            "fixture-detached",
            "failed",
            Some(&fixture.digest_a()),
        );
        change_scopes(&fixture.home, &fixture.group_id, |group| {
            group.scopes.retain(|scope| scope.scope_key != "s_a");
            group.active_scope_key = "s_b".into();
        });
        // Even a resolver that ignored the recorded scope could not reach the provider.
        std::fs::remove_file(fixture.b.join("notes.md")).expect("remove B source");
        let error = retry_job(
            &fixture.home,
            &fixture.group_id,
            "notebooklm",
            "spj_detached",
        )
        .expect_err("retry must not read another scope");
        assert_eq!(error.code, "scope_changed");
        assert_eq!(error.details["job_id"], "spj_detached");
        assert!(!error.message.contains(&*fixture.a.to_string_lossy()));
        let job = stored_job(&fixture, "spj_detached");
        assert_eq!(job["state"], "failed");
        assert_eq!(job["attempt"], 1);
    }

    #[test]
    fn retry_refuses_a_file_job_when_another_directory_took_over_its_scope_key() {
        let fixture = two_scopes();
        push_notes_job(
            &fixture,
            "spj_replaced",
            "fixture-replaced",
            "failed",
            Some(&fixture.digest_a()),
        );
        // Attaching another clone of the same remote keeps the key and replaces the directory.
        let clone = fixture._temp.path().join("clone");
        std::fs::create_dir_all(&clone).expect("clone root");
        let clone = clone.canonicalize().expect("canonical clone root");
        remove_sources(&fixture);
        change_scopes(&fixture.home, &fixture.group_id, |group| {
            let scope = group
                .scopes
                .iter_mut()
                .find(|scope| scope.scope_key == "s_a")
                .expect("scope a");
            scope.url = clone.to_string_lossy().into_owned();
        });
        let error = retry_job(
            &fixture.home,
            &fixture.group_id,
            "notebooklm",
            "spj_replaced",
        )
        .expect_err("the recorded directory is gone");
        assert_eq!(error.code, "scope_changed");
        let job = stored_job(&fixture, "spj_replaced");
        assert_eq!(job["state"], "failed");
        assert_eq!(job["attempt"], 1);
    }

    #[test]
    fn ingest_and_capabilities_choose_the_same_scope() {
        let fixture = two_scopes();
        let b_path = fixture.b.to_string_lossy().into_owned();
        // An empty or stale reference falls back to the first scope; a path names its scope.
        for (active, expected) in [
            ("", &fixture.a),
            ("s_gone", &fixture.a),
            (b_path.as_str(), &fixture.b),
        ] {
            activate(&fixture, active);
            let group = GroupStore::new(fixture.home.clone())
                .and_then(|store| store.load(&fixture.group_id))
                .expect("group");
            let scope = ingest_scope(&group).expect("chosen scope");
            assert_eq!(scope.url, expected.to_string_lossy(), "active {active:?}");
            let request = DaemonRequest {
                v: 1,
                op: "group_space_capabilities".into(),
                args: json!({"group_id": fixture.group_id})
                    .as_object()
                    .expect("args")
                    .clone(),
            };
            let response =
                super::super::capabilities(&fixture.home, &request).expect("capabilities");
            assert_eq!(
                response["space_root"],
                json!(expected.join("space").to_string_lossy()),
                "active {active:?}"
            );
        }
    }
}
