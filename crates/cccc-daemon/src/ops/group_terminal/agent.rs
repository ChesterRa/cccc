use std::time::Duration;

use cccc_contracts::{
    Actor, DaemonRequest,
    group_terminal::{
        CHET_INSTANCE_ARG, GroupTerminalInvitee, GroupTerminalRejection, MEMBER_GENERATION_ARG,
        MEMBER_INSTANCE_ARG,
    },
    local_session::LocalSessionBinding,
};
use cccc_core::{
    GroupDoc, GroupStore, HomeLayout, actors::generation_identity, voice_notifications,
};
use cccc_runtime::{
    RuntimeError,
    group_terminal::{GroupTerminalAgent, GroupTerminalControl, GroupTerminalInput},
};
use serde_json::{Value, json};

use crate::dispatch::{OpError, OpResult, object, required_arg, string_arg};

use super::{chet::active_chet, group, runtime_error, storage};

pub(super) fn invite(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = group(home, request)?;
    let generation = required_arg(request, "generation")?;
    let target: GroupTerminalInvitee =
        serde_json::from_value(request.args.get("invitee").cloned().unwrap_or_default())
            .map_err(|_| invalid("Specify a member or Chet to invite."))?;
    let agent = match target {
        GroupTerminalInvitee::Member { actor_id } => member(home, &group, &actor_id)
            .map(|member| member.agent)
            .ok_or_else(|| OpError::new("actor_not_found", "The invited member is unavailable."))?,
        GroupTerminalInvitee::Chet => active_chet(home)?,
    };
    let status = storage::control(
        home,
        &group.group_id,
        &generation,
        GroupTerminalControl::Invite(agent.clone()),
    )
    .map_err(runtime_error)?;
    if agent.invitee == GroupTerminalInvitee::Chet
        && active_chet(home).ok().as_ref() != Some(&agent)
    {
        storage::revoke_invitation(home, &group.group_id, &agent);
        return Err(OpError::new(
            "group_terminal_chet_unavailable",
            "Start Chet before inviting it to the terminal.",
        ));
    }
    object(status)
}

/// The shell outlives a Group stop. Invalidate queued writes before stopping
/// the invited process. Neither Chet nor an external session stops here.
pub(crate) fn revoke_managed_invitation(home: &HomeLayout, group: &GroupDoc) {
    if let Some(agent) = storage::current_agent(home, &group.group_id)
        && let GroupTerminalInvitee::Member { actor_id } = &agent.invitee
        && group
            .actors
            .iter()
            .any(|actor| &actor.id == actor_id && actor.external_session_id.is_empty())
    {
        storage::revoke_invitation(home, &group.group_id, &agent);
    }
}

pub(crate) fn refresh_invitation(home: &HomeLayout, group: &GroupDoc) {
    let Some(agent) = storage::current_agent(home, &group.group_id) else {
        return;
    };
    let current = match &agent.invitee {
        GroupTerminalInvitee::Member { actor_id } => {
            member(home, group, actor_id).is_some_and(|member| member.agent == agent)
        }
        GroupTerminalInvitee::Chet => active_chet(home).ok().as_ref() == Some(&agent),
    };
    if !current {
        storage::revoke_invitation(home, &group.group_id, &agent);
    }
}

pub(super) fn execute(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let agent = identity(home, request, &group_id)?;
    let action = required_arg(request, "action")?;
    let agent_error = |error| match error {
        RuntimeError::GroupTerminalNotInvited
        | RuntimeError::NotRunning(..)
        | RuntimeError::NotFound(..) => OpError::new(
            "not_invited",
            rejection_text(home, GroupTerminalRejection::NotInvited, &agent),
        ),
        error => runtime_error(error),
    };
    let read = |cursor, wait, limit| {
        let screen = storage::read_as_agent(home, &group_id, &agent, cursor, wait, limit, new_id())
            .map_err(agent_error)?;
        #[cfg(all(test, target_os = "linux"))]
        read_tests::after_sample(home);
        // The terminal checks the invitation while sampling. A read can
        // outlive its caller's membership, native binding or Chet lease.
        let current = if request.args.contains_key("_cccc_native_binding") {
            super::super::operation::validate_bindings(home, request).is_ok()
        } else {
            identity(home, request, &group_id).is_ok_and(|caller| caller == agent)
        };
        if !current {
            return Err(OpError::new("not_invited", NOT_INVITED));
        }
        Ok(screen)
    };
    let result = match action.as_str() {
        "read" => {
            let cursor = integer(request, "cursor")?;
            let wait = integer(request, "yield_time_ms")?.unwrap_or(0).min(30_000);
            let limit = integer(request, "max_output_bytes")?
                .unwrap_or(20_000)
                .clamp(1, 200_000) as usize;
            return object(read(cursor, Duration::from_millis(wait), limit)?);
        }
        "run" | "keys" => {
            let id = write_id(request)?;
            let version = string_arg(request, "version").unwrap_or_default();
            let input = if action == "run" {
                let command = request
                    .args
                    .get("command")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        invalid(
                            "run takes one line without control characters; send keys with keys.",
                        )
                    })?;
                GroupTerminalInput::Run(command.into())
            } else {
                let keys: Vec<String> =
                    serde_json::from_value(request.args.get("keys").cloned().unwrap_or_default())
                        .map_err(|_| invalid("keys takes an array of key names or text."))?;
                GroupTerminalInput::Keys(keys)
            };
            storage::write(home, &group_id, &agent, input, version, id).map(|receipt| {
                let refresh = matches!(
                    receipt.reason,
                    Some(GroupTerminalRejection::NoVersion | GroupTerminalRejection::InputChanged)
                );
                let mut value = receipt_value(home, receipt, &agent);
                if refresh && let Ok(screen) = read(None, Duration::ZERO, 20_000) {
                    value["read"] = screen;
                }
                value
            })
        }
        "receipt" => {
            let id = write_id(request)?;
            storage::receipt(home, &group_id, &agent, &id).map(|receipt| match receipt {
                Some(receipt) => receipt_value(home, receipt, &agent),
                None => json!({"request_id": id, "result": "uncertain", "receipt_found": false}),
            })
        }
        "lock" => {
            let reason = required_arg(request, "reason")?;
            let minutes = integer(request, "minutes")?.unwrap_or(5);
            if reason.chars().count() > 200 || !(1..=10).contains(&minutes) {
                return Err(invalid(
                    "Give a reason up to 200 characters and 1–10 minutes.",
                ));
            }
            storage::request_lock(home, &group_id, &agent, new_id(), reason, minutes as u8)
                .map(|lock| json!({"lock": lock}))
        }
        "release" => storage::release_lock(home, &group_id, &agent).map(|()| json!({"lock": null})),
        _ => return Err(invalid("Unknown Group terminal action.")),
    };
    object(result.map_err(agent_error)?)
}

fn receipt_value(
    home: &HomeLayout,
    receipt: cccc_contracts::group_terminal::GroupTerminalReceipt,
    agent: &GroupTerminalAgent,
) -> Value {
    let message = receipt
        .reason
        .map(|reason| rejection_text(home, reason, agent));
    let mut result = json!(receipt);
    if let Some(message) = message {
        result["message"] = json!(message);
    }
    result
}

fn identity(
    home: &HomeLayout,
    request: &DaemonRequest,
    group_id: &str,
) -> Result<GroupTerminalAgent, OpError> {
    if ["_cccc_web_binding", "_cccc_native_source_binding"]
        .iter()
        .any(|key| request.args.contains_key(*key))
    {
        return Err(OpError::new(
            "permission_denied",
            "This terminal requires a local participant.",
        ));
    }
    let by = required_arg(request, "by")?;
    if by == "user" {
        if request.args.contains_key("_cccc_native_binding") {
            return Err(OpError::new(
                "permission_denied",
                "This terminal requires a local participant.",
            ));
        }
        let origin = required_arg(request, voice_notifications::ORIGIN_ARG)?;
        let instance = required_arg(request, CHET_INSTANCE_ARG)?;
        let agent = active_chet(home)?;
        if agent.instance != instance
            || voice_notifications::require_active_origin(home, &origin).is_err()
        {
            return Err(OpError::new(
                "not_invited",
                "This Chet instance is no longer active.",
            ));
        }
        return Ok(agent);
    }
    let group = GroupStore::new(home.clone())
        .map_err(OpError::io)?
        .load(group_id)
        .map_err(|_| OpError::new("not_invited", NOT_INVITED))?;
    let actor = group
        .actors
        .iter()
        .find(|actor| actor.id == by)
        .ok_or_else(|| OpError::new("not_invited", NOT_INVITED))?;
    let member = live_member(home, &group.group_id, actor)
        .ok_or_else(|| OpError::new("not_invited", NOT_INVITED))?;
    if !actor.external_session_id.is_empty() {
        let binding = request
            .args
            .get("_cccc_native_binding")
            .cloned()
            .and_then(|value| serde_json::from_value::<LocalSessionBinding>(value).ok());
        if binding.is_none_or(|binding| {
            binding.source_id != actor.external_session_id
                || binding.session_revision != member.launch
                || binding.actor_generation != generation_identity(actor)
        }) {
            return Err(OpError::new("not_invited", NOT_INVITED));
        }
    } else if request.args.contains_key("_cccc_native_binding")
        || !matches_host_stamp(request, MEMBER_GENERATION_ARG, &generation_identity(actor))
        || !matches_host_stamp(request, MEMBER_INSTANCE_ARG, &member.launch)
    {
        return Err(OpError::new("not_invited", NOT_INVITED));
    }
    Ok(member.agent)
}

// Some runtime MCP launchers forward only the host's Group and Actor fields.
// The daemon still checks the live member and invitation for those callers.
fn matches_host_stamp(request: &DaemonRequest, field: &str, current: &str) -> bool {
    request
        .args
        .get(field)
        .is_none_or(|stamp| stamp.as_str() == Some(current))
}

struct LiveMember {
    agent: GroupTerminalAgent,
    launch: String,
}

fn member(home: &HomeLayout, group: &GroupDoc, actor_id: &str) -> Option<LiveMember> {
    let actor = group.actors.iter().find(|actor| actor.id == actor_id)?;
    live_member(home, &group.group_id, actor)
}

fn live_member(home: &HomeLayout, group_id: &str, actor: &Actor) -> Option<LiveMember> {
    let launch = super::super::actor_runtime::local_receiver_launch(home, group_id, actor)?;
    Some(LiveMember {
        agent: GroupTerminalAgent {
            invitee: GroupTerminalInvitee::Member {
                actor_id: actor.id.clone(),
            },
            instance: format!("{group_id}:{}:{launch}", generation_identity(actor)),
            authority: None,
        },
        launch,
    })
}

const NOT_INVITED: &str = "You are not invited to this Group's terminal. Use your own tools; if the user wants your help there, they can invite you from the terminal pane.";

fn rejection_text(
    home: &HomeLayout,
    reason: GroupTerminalRejection,
    agent: &GroupTerminalAgent,
) -> String {
    use GroupTerminalRejection::*;
    let message = match reason {
        NotInvited => {
            let invited = storage::invited_groups(home, agent);
            return if invited.is_empty() {
                NOT_INVITED.into()
            } else {
                format!(
                    "{NOT_INVITED} Groups that invited you: {}.",
                    invited.join(", ")
                )
            };
        }
        Paused => {
            "The user has paused agent input. You can still read; wait until the user resumes."
        }
        Locked => "This terminal is held for an exclusive step. Wait, or ask in chat.",
        NoVersion => {
            "Pass the version your latest read returned. A read gives no version while input is recent; read again shortly."
        }
        InputChanged => "Input arrived after your read. Read the screen again before deciding.",
        InputPending => {
            "Input may still be on the line or waiting to be read. Ask the user to finish or clear it in the terminal, then read again."
        }
        UserPasting => {
            "A paste did not finish in the terminal. Ask the user to finish or cancel it there and confirm in the terminal pane, then read again."
        }
        SecretInput => {
            "A local program is reading hidden input, such as a password. Ask the user to type or cancel it in the terminal; never ask for a password in chat."
        }
        InvalidInput => "run takes one line without control characters; send keys with keys.",
        RequestIdReused => {
            "This request_id was already used with different arguments. Use a new unique request_id."
        }
    };
    message.into()
}

fn integer(request: &DaemonRequest, field: &str) -> Result<Option<u64>, OpError> {
    request
        .args
        .get(field)
        .map(|value| {
            value
                .as_u64()
                .ok_or_else(|| invalid(&format!("{field} must be a nonnegative integer.")))
        })
        .transpose()
}

fn write_id(request: &DaemonRequest) -> Result<String, OpError> {
    let id = required_arg(request, "request_id")?;
    if id.len() > 128 || id.chars().any(char::is_control) {
        return Err(invalid(
            "Use a request_id of up to 128 bytes without control characters.",
        ));
    }
    Ok(id)
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn invalid(message: &str) -> OpError {
    OpError::new("invalid_args", message)
}

#[cfg(all(test, target_os = "linux"))]
#[path = "agent_read_tests.rs"]
mod read_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_terminal_checks_launch_stamps_when_the_host_supplies_them() {
        let mut request = DaemonRequest {
            v: 1,
            op: "group_terminal_agent".into(),
            args: Default::default(),
        };
        assert!(matches_host_stamp(
            &request,
            MEMBER_INSTANCE_ARG,
            "current-launch"
        ));
        request
            .args
            .insert(MEMBER_INSTANCE_ARG.into(), json!("current-launch"));
        assert!(matches_host_stamp(
            &request,
            MEMBER_INSTANCE_ARG,
            "current-launch"
        ));
        request
            .args
            .insert(MEMBER_INSTANCE_ARG.into(), json!("previous-launch"));
        assert!(!matches_host_stamp(
            &request,
            MEMBER_INSTANCE_ARG,
            "current-launch"
        ));
    }
}
