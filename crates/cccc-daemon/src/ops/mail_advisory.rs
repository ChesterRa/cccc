//! Writing Mail never starts an Actor or resumes a Group (CCCS 6.1), so a
//! sender can hand work to a recipient that will not see it for a while. After
//! a local Mail is written, its result may list the explicitly addressed
//! recipients that are disabled, reported as not running, or in a paused or
//! stopped Group, as the daemon reports them at that moment. These are states,
//! not proof that a recipient cannot read the Mail. Nothing is started,
//! delivered or changed.
//!
//! A Send from an agent enables no disabled Actor and resumes no Group, so its
//! result names those recipients too. Delivery does start an enabled Actor.
//! It also names a native Codex member on this computer whose recorded host
//! process has exited (CCCC cannot start that session, and the registration
//! alone can still read as able to receive), or whose last registration ended
//! with its session, so no delivery is attempted until the conversation
//! registers again. It names a member bound to a session on a paired device
//! when readable device state shows that pairing's grant was revoked,
//! replaced or removed; delivery to it takes its usual path.

use cccc_contracts::{Actor, ActorRuntime, Event, GroupState};
use cccc_core::{GroupDoc, HomeLayout, actors, inbox};
use serde_json::{Value, json};

pub(super) const NOTE: &str = "Recipient states as the daemon reported them when this Mail was written. Writing Mail does not start an Actor or resume a Group. Send, or cccc_message_deliver for this Mail, can request delivery to an enabled Actor in an active Group.";

const SEND_NOTE: &str = "Recipient states as the daemon reported them when this message was sent.";
const SEND_BLOCKED_NOTE: &str = " A message from an agent does not enable a disabled Actor or resume a paused or stopped Group, so nothing is being delivered to these recipients for now.";
const SEND_BLOCKED_MIXED_NOTE: &str = " For disabled, group_paused and group_stopped: a message from an agent does not enable a disabled Actor or resume a paused or stopped Group, so nothing is being delivered to those recipients for now.";
const SEND_HOST_EXITED_NOTE: &str = " For native_host_exited: the process that hosted that native Codex session has exited, so it cannot receive now. The message was recorded; check its delivery status for the outcome. If Codex's background server was restarted or updated, ask the session's owner to submit a message in the original session, or to resume that conversation in Codex.";
const SEND_DEVICE_ACCESS_ENDED_NOTE: &str = " For device_access_ended: the pairing for that member's bound session is no longer valid. The message was recorded; check its delivery status for the outcome. To resume delivery to the member, ask the user to pair the device again if needed and select the member's session on that device in Switch runtime.";
const SEND_SESSION_ENDED_NOTE: &str = " For native_session_ended: CCCC's last receive registration for that native Codex session on this computer has ended. The message was recorded; check its delivery status for the outcome. To have it receive again, ask the session's owner to resume the same conversation in Codex and submit a message in it.";

/// One entry per named recipient in one of those states. Mail to a
/// broadcast selector gets none, and an empty list says nothing about whether
/// the other recipients will read it.
pub(super) fn advisories(home: &HomeLayout, group: &GroupDoc, mail: &Event) -> Vec<Value> {
    report(group, mail, |actor, reasons| {
        // Only a process CCCC manages, DeepSeek's included, has a running state
        // worth reporting here. A native session belongs to its own app, and a Web
        // Model's enabled flag does not say whether a browser is connected.
        if reasons.is_empty()
            && actor.external_session_id.is_empty()
            && !actor.runtime.is_web_model()
            && {
                let status = super::actor_runtime_status::resolve(home, group, actor);
                status.available && !status.running
            }
        {
            reasons.push("not_running");
        }
    })
}

/// The same for a Send from an agent. An enabled Actor that is not running is
/// left out, because delivery starts it. A blocking reason above takes
/// precedence over `native_host_exited`, `native_session_ended` and
/// `device_access_ended`.
pub(super) fn send_advisories(home: &HomeLayout, group: &GroupDoc, message: &Event) -> Vec<Value> {
    use super::local_sessions::{CodexUnreachable, codex_unreachable};
    report(group, message, |actor, reasons| {
        if !reasons.is_empty() {
            return;
        }
        if cccc_core::session_nodes::is_remote_source(&actor.external_session_id) {
            // Only readable persisted grant state proves that pairing ended; a
            // disconnect or an unreadable state file says nothing.
            if cccc_core::session_nodes::device_access_ended(home, &actor.external_session_id)
                .unwrap_or(false)
            {
                reasons.push("device_access_ended");
            }
        } else if actor.runtime == ActorRuntime::Codex {
            match codex_unreachable(home, &actor.external_session_id) {
                Some(CodexUnreachable::HostExited) => reasons.push("native_host_exited"),
                Some(CodexUnreachable::SessionEnded) => reasons.push("native_session_ended"),
                None => {}
            }
        }
    })
}

/// The note for these advisories, naming only the kinds of reason present.
pub(super) fn send_note(advisories: &[Value]) -> String {
    let (mut exited, mut ended, mut device, mut blocked) = (false, false, false, false);
    for reason in advisories
        .iter()
        .filter_map(|entry| entry["reasons"].as_array())
        .flatten()
    {
        match reason.as_str() {
            Some("native_host_exited") => exited = true,
            Some("native_session_ended") => ended = true,
            Some("device_access_ended") => device = true,
            _ => blocked = true,
        }
    }
    let mut note = SEND_NOTE.to_owned();
    match (blocked, exited || ended || device) {
        (true, false) => note.push_str(SEND_BLOCKED_NOTE),
        (true, true) => note.push_str(SEND_BLOCKED_MIXED_NOTE),
        _ => {}
    }
    if exited {
        note.push_str(SEND_HOST_EXITED_NOTE);
    }
    if ended {
        note.push_str(SEND_SESSION_ENDED_NOTE);
    }
    if device {
        note.push_str(SEND_DEVICE_ACCESS_ENDED_NOTE);
    }
    note
}

fn report(
    group: &GroupDoc,
    event: &Event,
    mut extend: impl FnMut(&Actor, &mut Vec<&'static str>),
) -> Vec<Value> {
    let mut targets = event
        .data
        .get("to")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .peekable();
    if targets.peek().is_none()
        || targets.any(|target| matches!(target, "@all" | "@peers" | "@foreman"))
    {
        return Vec::new();
    }
    let group_reason = match group.state {
        GroupState::Paused => Some("group_paused"),
        GroupState::Stopped => Some("group_stopped"),
        _ => None,
    };
    actors::visible(group)
        .filter(|actor| actor.id != event.by && inbox::is_for_actor(group, event, &actor.id))
        .filter_map(|actor| {
            let mut reasons = Vec::new();
            if !actor.enabled {
                reasons.push("disabled");
            }
            reasons.extend(group_reason);
            extend(actor, &mut reasons);
            (!reasons.is_empty()).then(|| json!({"actor_id": actor.id, "reasons": reasons}))
        })
        .collect()
}
