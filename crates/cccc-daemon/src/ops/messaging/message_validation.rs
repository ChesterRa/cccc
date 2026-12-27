use cccc_contracts::Event;
use cccc_core::{GroupDoc, HomeLayout, actors, ledger};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

use crate::dispatch::{OpError, store};

pub(super) fn normalize(
    home: &HomeLayout,
    group: &GroupDoc,
    local_caller: Option<&str>,
    data: &mut Map<String, Value>,
) -> Result<(), OpError> {
    // Captured port authority is checked before dispatch, never message content.
    data.remove("_cccc_web_binding");
    data.remove("_cccc_native_binding");
    normalize_destination(data)?;
    check_reply_participants(home, group, None, data)?;
    normalize_scoped_path(group, local_caller, data)?;
    normalize_attachments(home, group, data)?;
    super::install_command::prepare(data);
    Ok(())
}

// Only an absent member ID could be reinterpreted as a title. The user,
// selectors and qualified identities have their own routing rules.
fn missing_ids<'a>(
    group: &'a GroupDoc,
    tokens: Option<&'a Value>,
) -> impl Iterator<Item = &'a str> {
    tokens
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.eq_ignore_ascii_case("@chet"))
        .map(|token| token.trim_start_matches('@'))
        .filter(move |id| !actors::visible(group).any(|actor| actor.id == *id))
        .filter(|id| actors::validate_actor_id(id).is_ok())
}

fn missing_recipient(id: &str) -> OpError {
    OpError::new(
        "invalid_recipient",
        format!(
            "Recipient {id} is no longer a member of this Group. Choose a current member by ID or ask the user to relay the message."
        ),
    )
}

// A stored destination audience has already been resolved. If delivery
// was interrupted, retry those IDs only, even for an unthreaded message.
/// Before completing the missing copy of an accepted local relay. The source
/// record decides the mode; a retry's own arguments do not.
pub(super) fn check_pending_relay(
    home: &HomeLayout,
    source_group_id: &str,
    group: &GroupDoc,
    source: &Event,
) -> Result<(), OpError> {
    if let Some(id) = missing_ids(group, source.data.get("dst_to")).next() {
        return Err(missing_recipient(id));
    }
    let mode = source
        .data
        .get("dst_message_mode")
        .or_else(|| source.data.get("message_mode"))
        .and_then(Value::as_str);
    if mode == Some("request_reply") {
        // A request cancelled at its source is not revived as a pending copy.
        use crate::ops::message_idempotency::{
            cancellation_unconfirmed, find_cancellation_validated,
        };
        let path = cccc_core::GroupStore::new(home.clone())
            .and_then(|groups| groups.ledger_path(source_group_id))
            .map_err(cancellation_unconfirmed)?;
        if find_cancellation_validated(&path, &source.id)
            .map_err(cancellation_unconfirmed)?
            .is_some()
        {
            return Err(crate::ops::reply_requests::closed_error("cancelled"));
        }
    }
    Ok(())
}

// Across Groups, a recipient the parent named as its author or audience who
// was removed and added again since is another registration: the reply is not
// theirs. Checked on the final member IDs, after selectors, `@id` forms and
// titles are resolved; selectors and other chosen IDs keep their meaning.
pub(super) fn check_reply_registrations(
    home: &HomeLayout,
    group: &GroupDoc,
    reply_to: Option<&Value>,
    to: Option<&Value>,
) -> Result<(), OpError> {
    let Some(reply_to) = reply_to
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return Ok(());
    };
    let members = to
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|id| actors::visible(group).any(|actor| actor.id == *id))
        .collect::<Vec<_>>();
    if members.is_empty() {
        return Ok(());
    }
    let path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    let replaced = ledger::inspect_status(&path, |events, positions, generations| {
        let parent = positions
            .get(reply_to)
            .and_then(|position| events.get(*position))?;
        let named = |id: &str| {
            parent.by == id
                || parent
                    .data
                    .get("to")
                    .and_then(Value::as_array)
                    .is_some_and(|audience| {
                        audience.iter().any(|member| member.as_str() == Some(id))
                    })
        };
        members
            .iter()
            .copied()
            .find(|id| {
                named(id)
                    && cccc_core::inbox::actor_generation_contains(
                        generations,
                        positions,
                        id,
                        parent,
                    ) == Some(false)
            })
            .map(str::to_owned)
    })
    .map_err(OpError::io)?;
    match replaced {
        Some(id) => Err(OpError::new(
            "invalid_recipient",
            format!(
                "The original message refers to an earlier registration of {id}. Verify the current recipient. To contact them, send a new message without reply_to."
            ),
        )),
        None => Ok(()),
    }
}

// Apply the same rule to replies and sends with reply_to, before either
// upload or delivery. Ordinary sends and exact IDs need no parent lookup.
fn check_reply_participants(
    home: &HomeLayout,
    group: &GroupDoc,
    source_group_id: Option<&str>,
    data: &Map<String, Value>,
) -> Result<(), OpError> {
    let Some(reply_to) = data
        .get("reply_to")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return Ok(());
    };
    let mut missing = missing_ids(group, data.get("to")).peekable();
    if missing.peek().is_none() {
        return Ok(());
    }
    let groups = store(home)?;
    let lookup = |group_id: &str| {
        let path = groups.ledger_path(group_id).map_err(OpError::io)?;
        ledger::find_event(&path, reply_to).map_err(OpError::io)
    };
    // A reply to an incoming copy has its parent in the destination Group.
    // Replying to our own outgoing copy instead repeats its saved dst_to.
    let (author, audience) = if let Some(parent) = lookup(&group.group_id)? {
        (Some(parent.by), parent.data.get("to").cloned())
    } else if let Some(source) = source_group_id
        && let Some(parent) = lookup(source)?
        && parent.data.get("dst_group_id").and_then(Value::as_str) == Some(group.group_id.as_str())
    {
        (None, parent.data.get("dst_to").cloned())
    } else {
        return Ok(());
    };
    let audience = audience
        .as_ref()
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if let Some(id) = missing.find(|id| {
        author.as_deref() == Some(*id) || audience.iter().any(|member| member.as_str() == Some(*id))
    }) {
        return Err(missing_recipient(id));
    }
    Ok(())
}

pub(super) fn normalize_destination(data: &mut Map<String, Value>) -> Result<(), OpError> {
    match data.get("dst_group_id") {
        None => {}
        Some(Value::Null) => {
            // An omitted optional destination is a local message, including
            // when a caller supplies null or an empty string. Do not persist
            // a relay marker or suppress Chet's host-authored provenance.
            data.remove("dst_group_id");
        }
        Some(Value::String(value)) if value.trim().is_empty() => {
            data.remove("dst_group_id");
        }
        Some(Value::String(_)) => {}
        Some(_) => {
            return Err(OpError::new(
                "invalid_args",
                "dst_group_id must be a string",
            ));
        }
    }
    Ok(())
}

pub(super) fn normalize_cross_group(
    home: &HomeLayout,
    source_group_id: &str,
    group: &GroupDoc,
    data: &mut Map<String, Value>,
) -> Result<(), OpError> {
    check_reply_participants(home, group, Some(source_group_id), data)?;
    normalize_scoped_path(group, None, data)
}

fn normalize_scoped_path(
    group: &GroupDoc,
    by: Option<&str>,
    data: &mut Map<String, Value>,
) -> Result<(), OpError> {
    // A scope comes only from a path checked here, never from the caller.
    data.remove("scope_key");
    let Some(raw) = data
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(());
    };
    let requested = absolute(Path::new(raw)).map_err(|_| {
        OpError::new(
            "scope_not_attached",
            "path does not belong to an attached group scope",
        )
    })?;
    // A live caller can still send from its own launch root after detach or an
    // explicit same-key rebind. Attribute that origin before consulting current
    // configuration. Destination-only validation has no caller and stays strict.
    if let Some(by) = by
        && let Some(scope) = crate::ops::actor_runtime::caller_scope(group, by)?
        && scope.source == "runtime_launch"
        && requested.starts_with(&scope.path)
    {
        data.insert("scope_key".into(), Value::String(scope.scope_key));
        return Ok(());
    }
    // A nested project owns its subtree even if its parent was attached first.
    let mut closest = None;
    let mut depth = 0;
    for scope in &group.scopes {
        let Ok(root) = absolute(Path::new(&scope.url)) else {
            continue;
        };
        if requested.starts_with(&root) {
            let components = root.components().count();
            if components > depth {
                closest = Some(scope);
                depth = components;
            }
            if root == requested {
                break;
            }
        }
    }
    let Some(scope) = closest else {
        return Err(OpError::new(
            "scope_not_attached",
            "path does not belong to an attached group scope",
        ));
    };
    data.insert("scope_key".into(), Value::String(scope.scope_key.clone()));
    Ok(())
}

pub(super) fn normalize_attachments(
    home: &HomeLayout,
    group: &GroupDoc,
    data: &Map<String, Value>,
) -> Result<(), OpError> {
    let Some(raw) = data.get("attachments") else {
        return Ok(());
    };
    let items = raw
        .as_array()
        .ok_or_else(|| OpError::new("invalid_attachments", "attachments must be an array"))?;
    for item in items {
        let object = item.as_object().ok_or_else(|| {
            OpError::new("invalid_attachments", "each attachment must be an object")
        })?;
        let path = object
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| OpError::new("invalid_attachments", "attachment path is required"))?;
        cccc_core::blobs::resolve(home, &group.group_id, path)
            .map_err(|error| OpError::new("invalid_attachments", error.to_string()))?;
    }
    Ok(())
}

fn absolute(path: &Path) -> std::io::Result<PathBuf> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    path.canonicalize()
}
