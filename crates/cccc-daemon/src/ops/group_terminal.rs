use cccc_contracts::{DaemonRequest, group_terminal::GroupTerminalStatusResponse};
use cccc_core::{GroupDoc, GroupStore, HomeLayout, workspace};
use cccc_runtime::group_terminal::GroupTerminalControl;
use cccc_runtime::{RuntimeError, TerminalAttachMode, TerminalAttachment, group_terminal};
use serde_json::json;

use crate::dispatch::{OpError, OpResult, bool_arg, object, required_arg, string_arg};

use super::operation::{Operation, Policy};

mod agent;
mod chet;
mod storage;
pub(crate) use agent::{refresh_invitation, revoke_managed_invitation};
pub(crate) use chet::ChetLease;
#[cfg(unix)]
pub(crate) use storage::owned as uses_owner;
pub(crate) use storage::revoke_member;

pub(crate) const START_BUSY: &str = "runtime_start_busy";

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "group_terminal_status" => Operation::new(Policy::Read, status),
        "group_terminal_start" => Operation::new(Policy::Write, start),
        "group_terminal_stop" => Operation::new(Policy::Write, stop),
        "group_terminal_attachment_status" => {
            Operation::new(Policy::ResourceOwned, attachment_status)
        }
        "group_terminal_resize" => Operation::new(Policy::ResourceOwned, resize),
        "group_terminal_invite" => Operation::new(Policy::Write, agent::invite),
        "group_terminal_agent" => Operation::new(Policy::ResourceOwned, agent::execute),
        "group_terminal_end_collab"
        | "group_terminal_pause"
        | "group_terminal_lock_decide"
        | "group_terminal_unlock"
        | "group_terminal_paste_clear" => Operation::new(Policy::ResourceOwned, control),
        _ => return None,
    })
}

fn require_user(request: &DaemonRequest) -> Result<(), OpError> {
    if request.args.get("by").and_then(serde_json::Value::as_str) != Some("user")
        || [
            "_cccc_native_binding",
            "_cccc_native_source_binding",
            "_cccc_web_binding",
            cccc_core::voice_notifications::ORIGIN_ARG,
            cccc_contracts::group_terminal::CHET_INSTANCE_ARG,
        ]
        .iter()
        .any(|key| request.args.contains_key(*key))
    {
        return Err(OpError::new(
            "permission_denied",
            "The Group terminal requires the instance user's authority.",
        ));
    }
    Ok(())
}

fn group(home: &HomeLayout, request: &DaemonRequest) -> Result<GroupDoc, OpError> {
    require_user(request)?;
    let group_id = required_arg(request, "group_id")?;
    GroupStore::new(home.clone())
        .map_err(OpError::io)?
        .load(&group_id)
        .map_err(|_| OpError::new("group_not_found", format!("group not found: {group_id}")))
}

fn status(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = group(home, request)?;
    agent::refresh_invitation(home, &group);
    let terminal = storage::status(home, &group.group_id).map_err(runtime_error)?;
    object(json!(GroupTerminalStatusResponse {
        terminal,
        chet_available: chet::active_chet(home).is_ok(),
    }))
}

fn control(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = group(home, request)?;
    refresh_invitation(home, &group);
    let generation = required_arg(request, "generation")?;
    let action = match request.op.as_str() {
        "group_terminal_end_collab" => GroupTerminalControl::End,
        "group_terminal_pause" => GroupTerminalControl::Pause(required_bool(request, "paused")?),
        "group_terminal_lock_decide" => GroupTerminalControl::DecideLock {
            request_id: required_arg(request, "request_id")?,
            approve: required_bool(request, "approve")?,
        },
        "group_terminal_unlock" => GroupTerminalControl::Unlock,
        "group_terminal_paste_clear" => {
            GroupTerminalControl::ClearInterruptedPaste(required_arg(request, "paste_id")?)
        }
        _ => unreachable!("only Group terminal control operations use this handler"),
    };
    let status =
        storage::control(home, &group.group_id, &generation, action).map_err(runtime_error)?;
    object(json!(status))
}

fn required_bool(request: &DaemonRequest, key: &str) -> Result<bool, OpError> {
    request
        .args
        .get(key)
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| OpError::new("invalid_args", format!("{key} must be a boolean")))
}

fn start(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = group(home, request)?;
    let dimensions = super::terminal::checked_size(request)?.unwrap_or((120, 32));
    let current = storage::status(home, &group.group_id).map_err(runtime_error)?;
    if current.running {
        return object(json!(current));
    }
    let cwd = workspace::root(&group).map_err(|error| {
        OpError::new(
            "group_workspace_unavailable",
            format!("The Group workspace is unavailable: {error}"),
        )
    })?;

    // Do not wait for an Actor launch while holding the Group write permit:
    // the launch may still need to serve MCP calls in the same Group.
    let _permit = crate::runtime_start_gate::try_permit(home)
        .map_err(|message| OpError::new("runtime_shutting_down", message))?
        .ok_or_else(|| {
            OpError::new(
                START_BUSY,
                "Another runtime is starting. Try opening the terminal again shortly.",
            )
        })?;
    let generation = uuid::Uuid::new_v4().simple().to_string();
    let status = storage::start(home, &group.group_id, generation, cwd, dimensions)
        .map_err(runtime_error)?;
    object(json!(status))
}

fn stop(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = group(home, request)?;
    let generation = required_arg(request, "generation")?;
    let status = storage::stop(home, &group.group_id, Some(&generation)).map_err(runtime_error)?;
    object(json!(status))
}

pub(super) fn retire(home: &HomeLayout, group_id: &str) -> Result<(), OpError> {
    storage::stop(home, group_id, None)
        .map(drop)
        .map_err(runtime_error)
}

pub(crate) fn attach_target(
    home: &HomeLayout,
    request: &DaemonRequest,
) -> Result<(String, String), OpError> {
    let group = group(home, request)?;
    let generation = required_arg(request, "generation")?;
    Ok((group.group_id, generation))
}

pub(crate) fn attach_local(
    group_id: &str,
    generation: &str,
    request: &DaemonRequest,
) -> Result<TerminalAttachment, OpError> {
    let mode = if string_arg(request, "mode").as_deref() == Some("viewer") {
        TerminalAttachMode::Viewer
    } else {
        TerminalAttachMode::Control
    };
    let takeover = mode == TerminalAttachMode::Control && bool_arg(request, "takeover", false);
    let since = request
        .args
        .get("since")
        .and_then(serde_json::Value::as_u64);
    let snapshot = string_arg(request, "bootstrap").as_deref() == Some("snapshot_v1");
    let dimensions = super::terminal::checked_size(request)?;
    group_terminal::attach(
        group_id, generation, mode, takeover, since, snapshot, dimensions,
    )
    .map_err(runtime_error)
}

fn attachment_id(request: &DaemonRequest) -> Result<u64, OpError> {
    request
        .args
        .get("attachment_id")
        .and_then(serde_json::Value::as_u64)
        .filter(|id| *id > 0)
        .ok_or_else(|| OpError::new("invalid_args", "a positive attachment_id is required"))
}

fn attachment_status(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = group(home, request)?;
    agent::refresh_invitation(home, &group);
    let generation = required_arg(request, "generation")?;
    let id = attachment_id(request)?;
    let (writable, collaboration) =
        storage::attachment_status(home, &group.group_id, &generation, id)
            .map_err(runtime_error)?;
    object(json!({ "terminal_writable": writable, "collaboration": collaboration }))
}

fn resize(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = group(home, request)?;
    let generation = required_arg(request, "generation")?;
    let id = attachment_id(request)?;
    let (cols, rows) = super::terminal::checked_size(request)?
        .ok_or_else(|| OpError::new("invalid_args", "terminal cols and rows are required"))?;
    let resized = storage::resize(home, &group.group_id, &generation, id, cols, rows)
        .map_err(runtime_error)?;
    if !resized {
        return Err(OpError::new(
            "viewer_only",
            "This terminal attachment is read-only.",
        ));
    }
    object(json!({ "cols": cols, "rows": rows }))
}

pub(crate) fn runtime_error(error: RuntimeError) -> OpError {
    match error {
        RuntimeError::NotFound(..) | RuntimeError::NotRunning(..) => {
            OpError::new("group_terminal_closed", "The Group terminal is closed.")
        }
        RuntimeError::GroupTerminalChanged => {
            OpError::new("group_terminal_changed", "The Group terminal was reopened.")
        }
        RuntimeError::GroupTerminalControlChanged => OpError::new(
            "group_terminal_control_changed",
            "The Group terminal control state changed.",
        ),
        other => OpError::new("runtime_error", other.to_string()),
    }
}
