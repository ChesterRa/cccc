//! `actor_avatar_update`: one member's avatar, set by the user or by that member itself.
use cccc_contracts::DaemonRequest;
use cccc_core::avatar::{self, AvatarError, MAX_AVATAR_BYTES};
use cccc_core::{GroupDoc, HomeLayout, actors, blobs};
use serde_json::{Map, Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};

fn avatar_error(error: AvatarError) -> OpError {
    OpError::new(error.code(), error.to_string())
}

pub(super) fn update(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let actor_id = required_arg(request, "actor_id")?;
    let group_store = store(home)?;
    let group = group_store.load(&group_id).map_err(OpError::not_found)?;
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = by.trim();
    let by_user = matches!(by, "" | "user" | "system");
    if !by_user {
        cccc_core::permissions::require_group_member(&group, by)
            .map_err(|error| OpError::new("permission_denied", error.to_string()))?;
        if by != actor_id {
            return Err(OpError::new(
                "permission_denied",
                "agents can only change their own avatar",
            ));
        }
    }
    let actor = actors::find(&group, &actor_id)
        .ok_or_else(|| OpError::new("actor_not_found", format!("actor not found: {actor_id}")))?;
    super::actor_switch::refuse_pending(home, &group_id, &actor_id)?;

    let mut patch = Map::new();
    match required_arg(request, "mode")?.as_str() {
        "default" => {
            patch.insert("avatar_asset_path".into(), Value::String(String::new()));
            patch.insert("avatar_badge".into(), Value::Null);
        }
        "badge" => {
            // An omitted part is filled in; a part given with the wrong type is an error, not
            // an omission.
            for key in ["initials", "color"] {
                if request
                    .args
                    .get(key)
                    .is_some_and(|value| !value.is_null() && !value.is_string())
                {
                    return Err(OpError::new(
                        "invalid_args",
                        format!("{key} must be a string"),
                    ));
                }
            }
            let badge = avatar::badge_for(
                string_arg(request, "initials").as_deref(),
                string_arg(request, "color").as_deref(),
                &actor.title,
                &actor.id,
            )
            .map_err(avatar_error)?;
            patch.insert(
                "avatar_badge".into(),
                serde_json::to_value(badge).map_err(OpError::invalid)?,
            );
        }
        "image" => {
            let raw = required_arg(request, "path")?;
            let source = if by_user {
                user_image_path(&raw)?
            } else {
                member_image_path(&group, actor, by, &raw)?
            };
            let bytes = read_bounded(&source)?;
            avatar::validate_image(&bytes).map_err(avatar_error)?;
            let blob = blobs::store(home, &group_id, &bytes).map_err(OpError::io)?;
            patch.insert("avatar_asset_path".into(), Value::String(blob.path));
        }
        other => {
            return Err(OpError::new(
                "invalid_args",
                format!("mode must be default, badge or image, not {other:?}"),
            ));
        }
    }

    let updated = group_store
        .mutate(&group_id, |doc| actors::update(doc, &actor_id, &patch))
        .map_err(OpError::invalid)?;
    let mut event = cccc_contracts::Event::new("actor.update", &group_id);
    event.by = if by.is_empty() {
        "user".into()
    } else {
        by.to_owned()
    };
    event.data = json!({"actor_id": actor_id, "patch": patch})
        .as_object()
        .cloned()
        .unwrap_or_default();
    let appended = group_store
        .ledger_path(&group_id)
        .and_then(|ledger| cccc_core::ledger::append(&ledger, &event))
        .map_err(OpError::io);
    if let Err(mut error) = appended {
        // The ledger is the record: without its event the change did not happen.
        let original = actor.clone();
        let restored = group_store.mutate(&group_id, |doc| {
            let slot = doc
                .actors
                .iter_mut()
                .find(|a| a.id == original.id)
                .ok_or_else(|| std::io::Error::other("actor not found during rollback"))?;
            *slot = original;
            Ok(())
        });
        if let Err(restore_error) = restored {
            error
                .message
                .push_str(&format!("; avatar rollback failed: {restore_error}"));
        }
        return Err(error);
    }
    object(json!({"actor": updated, "event": event}))
}

/// The user names a file on this computer; the CLI sends it as an absolute path.
fn user_image_path(raw: &str) -> Result<PathBuf, OpError> {
    let path = Path::new(raw.trim());
    if !path.is_absolute() {
        return Err(OpError::new("invalid_path", "image path must be absolute"));
    }
    canonical_file(path)
}

/// A member may use only a file inside its own workspace on this instance.
fn member_image_path(
    group: &GroupDoc,
    actor: &cccc_contracts::Actor,
    by: &str,
    raw: &str,
) -> Result<PathBuf, OpError> {
    let no_workspace = || {
        OpError::new(
            "missing_workspace",
            "Setting an image avatar needs a workspace on this computer; use mode=\"badge\" with initials and a color instead.",
        )
    };
    if actor.runtime.is_web_model()
        || cccc_core::session_nodes::is_remote_source(&actor.external_session_id)
    {
        return Err(no_workspace());
    }
    let root = super::actor_runtime::caller_scope(group, by)?
        .ok_or_else(no_workspace)?
        .path;
    let candidate = Path::new(raw.trim());
    let candidate = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    let source = canonical_file(&candidate)?;
    if !source.starts_with(&root) {
        return Err(OpError::new(
            "invalid_path",
            "image path must be inside your workspace",
        ));
    }
    Ok(source)
}

fn canonical_file(path: &Path) -> Result<PathBuf, OpError> {
    let source = std::fs::canonicalize(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            OpError::new("not_found", format!("file not found: {}", path.display()))
        } else {
            OpError::new("read_failed", error.to_string())
        }
    })?;
    if !source.is_file() {
        return Err(OpError::new(
            "not_found",
            format!("file not found: {}", source.display()),
        ));
    }
    Ok(source)
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, OpError> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_AVATAR_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| OpError::new("read_failed", error.to_string()))?;
    Ok(bytes)
}
