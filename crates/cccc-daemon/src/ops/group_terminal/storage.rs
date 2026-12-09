//! Address the Group shell at its owner. The in-process shell is used on
//! platforms where Group terminal ownership has its existing local lifetime.

use cccc_contracts::group_terminal::{
    GroupTerminalCollaborationStatus, GroupTerminalLockStatus, GroupTerminalReceipt,
    GroupTerminalStatus,
};
use cccc_core::HomeLayout;
use cccc_runtime::{
    RuntimeError,
    group_terminal::{self, GroupTerminalAgent, GroupTerminalControl, GroupTerminalInput},
};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

#[cfg(unix)]
use crate::session_owner::{GroupTerminalAction, GroupTerminalRead, GroupTerminalRef};
#[cfg(unix)]
use cccc_contracts::group_terminal::GroupTerminalInvitee;

#[cfg(unix)]
pub(crate) fn owned(home: &HomeLayout) -> bool {
    crate::session_owner::group_terminal_preservation_supported()
        && crate::session_owner::enabled(home)
}

macro_rules! at_owner {
    ($home:expr, $kept:expr, $local:expr) => {{
        #[cfg(unix)]
        if owned($home) {
            return $kept;
        }
        let _ = $home;
        $local
    }};
}

fn closed(group: &str) -> GroupTerminalStatus {
    GroupTerminalStatus {
        group_id: group.into(),
        running: false,
        generation: None,
        collaboration: None,
    }
}

#[cfg(unix)]
fn read<T: serde::de::DeserializeOwned>(
    home: &HomeLayout,
    group: &str,
    generation: Option<&str>,
    query: GroupTerminalRead,
) -> Result<Option<T>, RuntimeError> {
    crate::session_owner::read_group_terminal(home, group, generation, query)
        .map_err(|error| crate::session_owner::runtime::group_terminal_error(group, error))?
        .map(deserialize)
        .transpose()
}

#[cfg(unix)]
fn perform<T: serde::de::DeserializeOwned>(
    home: &HomeLayout,
    group: &str,
    generation: Option<&str>,
    action: GroupTerminalAction,
) -> Result<Option<T>, RuntimeError> {
    crate::session_owner::perform_group_terminal(home, group, generation, action)
        .map_err(|error| crate::session_owner::runtime::group_terminal_error(group, error))?
        .map(deserialize)
        .transpose()
}

#[cfg(unix)]
fn deserialize<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, RuntimeError> {
    serde_json::from_value(value).map_err(|error| RuntimeError::Io(std::io::Error::other(error)))
}

pub(super) fn status(home: &HomeLayout, group: &str) -> Result<GroupTerminalStatus, RuntimeError> {
    at_owner!(
        home,
        read(home, group, None, GroupTerminalRead::Status)
            .map(|value| value.unwrap_or_else(|| closed(group))),
        group_terminal::status(group)
    )
}

pub(super) fn start(
    home: &HomeLayout,
    group: &str,
    generation: String,
    cwd: PathBuf,
    size: (u16, u16),
) -> Result<GroupTerminalStatus, RuntimeError> {
    at_owner!(
        home,
        {
            let launch = group_terminal::GroupTerminalLaunch::prepare(cwd, size)?;
            let target = GroupTerminalRef {
                group_id: group.into(),
                generation,
            };
            deserialize(
                crate::session_owner::start_group_terminal(home, target, launch).map_err(
                    |error| crate::session_owner::runtime::group_terminal_error(group, error),
                )?,
            )
        },
        group_terminal::start(group, generation, home.root().to_path_buf(), cwd, size)
    )
}

pub(super) fn stop(
    home: &HomeLayout,
    group: &str,
    generation: Option<&str>,
) -> Result<GroupTerminalStatus, RuntimeError> {
    at_owner!(
        home,
        {
            perform::<()>(home, group, generation, GroupTerminalAction::Stop)?;
            Ok(closed(group))
        },
        match generation {
            Some(generation) => group_terminal::stop(group, generation),
            None => {
                group_terminal::retire(group)?;
                Ok(closed(group))
            }
        }
    )
}

pub(super) fn control(
    home: &HomeLayout,
    group: &str,
    generation: &str,
    control: GroupTerminalControl,
) -> Result<GroupTerminalStatus, RuntimeError> {
    at_owner!(
        home,
        perform(
            home,
            group,
            Some(generation),
            GroupTerminalAction::Control { control }
        )?
        .ok_or_else(|| not_running(group)),
        group_terminal::control(group, generation, control)
    )
}

pub(super) fn attachment_status(
    home: &HomeLayout,
    group: &str,
    generation: &str,
    attachment_id: u64,
) -> Result<(bool, GroupTerminalCollaborationStatus), RuntimeError> {
    at_owner!(
        home,
        read(
            home,
            group,
            Some(generation),
            GroupTerminalRead::Attachment { attachment_id }
        )?
        .ok_or_else(|| not_running(group)),
        group_terminal::attachment_status(group, generation, attachment_id)
    )
}

pub(super) fn resize(
    home: &HomeLayout,
    group: &str,
    generation: &str,
    attachment_id: u64,
    cols: u16,
    rows: u16,
) -> Result<bool, RuntimeError> {
    at_owner!(
        home,
        perform(
            home,
            group,
            Some(generation),
            GroupTerminalAction::Resize {
                attachment_id,
                cols,
                rows
            }
        )?
        .ok_or_else(|| not_running(group)),
        group_terminal::resize(group, generation, attachment_id, cols, rows)
    )
}

#[cfg(unix)]
fn not_running(group: &str) -> RuntimeError {
    RuntimeError::NotRunning(group_terminal::SCOPE.into(), group.into())
}

pub(super) fn current_agent(home: &HomeLayout, group: &str) -> Option<GroupTerminalAgent> {
    at_owner!(
        home,
        read::<Option<GroupTerminalAgent>>(home, group, None, GroupTerminalRead::CurrentAgent)
            .ok()
            .flatten()
            .flatten(),
        group_terminal::current_agent(group)
    )
}

pub(super) fn revoke_invitation(home: &HomeLayout, group: &str, agent: &GroupTerminalAgent) {
    at_owner!(
        home,
        {
            let _ = perform::<()>(
                home,
                group,
                None,
                GroupTerminalAction::Revoke {
                    agent: agent.clone(),
                },
            );
        },
        group_terminal::revoke_invitation(group, agent)
    )
}

pub(crate) fn revoke_member(home: &HomeLayout, group: &str, actor: &str) {
    at_owner!(
        home,
        {
            if let Some(agent) = current_agent(home, group)
                && matches!(&agent.invitee, GroupTerminalInvitee::Member { actor_id } if actor_id == actor)
            {
                revoke_invitation(home, group, &agent);
            }
        },
        group_terminal::revoke_member(group, actor)
    )
}

pub(super) fn revoke_agent(home: HomeLayout, agent: GroupTerminalAgent) {
    #[cfg(unix)]
    if owned(&home) {
        // Closing a Chet lease happens in an async connection's Drop.
        tokio::task::spawn_blocking(move || {
            for group in crate::session_owner::group_terminal_groups(&home).unwrap_or_default() {
                revoke_invitation(&home, &group, &agent);
            }
        });
        return;
    }
    let _ = home;
    group_terminal::revoke_agent(&agent);
}

pub(super) fn invited_groups(home: &HomeLayout, agent: &GroupTerminalAgent) -> Vec<String> {
    at_owner!(
        home,
        crate::session_owner::group_terminal_groups(home)
            .unwrap_or_default()
            .into_iter()
            .filter(|group| current_agent(home, group).as_ref() == Some(agent))
            .collect(),
        group_terminal::invited_groups(agent)
    )
}

pub(super) fn read_as_agent(
    home: &HomeLayout,
    group: &str,
    agent: &GroupTerminalAgent,
    cursor: Option<u64>,
    wait: Duration,
    limit: usize,
    version: String,
) -> Result<Value, RuntimeError> {
    at_owner!(
        home,
        perform(
            home,
            group,
            None,
            GroupTerminalAction::Read {
                agent: agent.clone(),
                cursor,
                wait_ms: wait.as_millis() as u64,
                limit,
                version,
            }
        )?
        .ok_or(RuntimeError::GroupTerminalNotInvited),
        group_terminal::read(group, agent, cursor, wait, limit, version)
            .map(|result| json!(result))
    )
}

pub(super) fn write(
    home: &HomeLayout,
    group: &str,
    agent: &GroupTerminalAgent,
    input: GroupTerminalInput,
    version: String,
    request_id: String,
) -> Result<GroupTerminalReceipt, RuntimeError> {
    at_owner!(
        home,
        perform(
            home,
            group,
            None,
            GroupTerminalAction::Write {
                agent: agent.clone(),
                input,
                version,
                request_id
            }
        )?
        .ok_or(RuntimeError::GroupTerminalNotInvited),
        group_terminal::write(group, agent, input, version, request_id)
    )
}

pub(super) fn receipt(
    home: &HomeLayout,
    group: &str,
    agent: &GroupTerminalAgent,
    request_id: &str,
) -> Result<Option<GroupTerminalReceipt>, RuntimeError> {
    at_owner!(
        home,
        perform(
            home,
            group,
            None,
            GroupTerminalAction::Receipt {
                agent: agent.clone(),
                request_id: request_id.into()
            }
        )?
        .ok_or(RuntimeError::GroupTerminalNotInvited),
        group_terminal::receipt(group, agent, request_id)
    )
}

pub(super) fn request_lock(
    home: &HomeLayout,
    group: &str,
    agent: &GroupTerminalAgent,
    request_id: String,
    reason: String,
    minutes: u8,
) -> Result<Option<GroupTerminalLockStatus>, RuntimeError> {
    at_owner!(
        home,
        perform(
            home,
            group,
            None,
            GroupTerminalAction::Lock {
                agent: agent.clone(),
                request_id,
                reason,
                minutes
            }
        )?
        .ok_or(RuntimeError::GroupTerminalNotInvited),
        group_terminal::request_lock(group, agent, request_id, reason, minutes)
    )
}

pub(super) fn release_lock(
    home: &HomeLayout,
    group: &str,
    agent: &GroupTerminalAgent,
) -> Result<(), RuntimeError> {
    at_owner!(
        home,
        perform(
            home,
            group,
            None,
            GroupTerminalAction::Release {
                agent: agent.clone()
            }
        )?
        .ok_or(RuntimeError::GroupTerminalNotInvited),
        group_terminal::release_lock(group, agent)
    )
}
