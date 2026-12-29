use super::operation::{
    Operation,
    Policy::{GlobalWrite, Read, Write},
};
use cccc_contracts::{DaemonRequest, Event};
use cccc_core::ledger;
use cccc_core::permissions;
use cccc_core::settings;
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Map, Value, json};

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};

const SECTION_SETTING_KEYS: &[(&str, &str, &str)] = &[
    ("default_send_to", "messaging", "default_send_to"),
    (
        "mail_notice_after_seconds",
        "delivery",
        "mail_notice_after_seconds",
    ),
    (
        "mail_notice_idle_after_seconds",
        "delivery",
        "mail_notice_idle_after_seconds",
    ),
    (
        "mail_notice_repeat_seconds",
        "delivery",
        "mail_notice_repeat_seconds",
    ),
    (
        "reply_notice_after_seconds",
        "delivery",
        "reply_notice_after_seconds",
    ),
    (
        "terminal_transcript_visibility",
        "terminal_transcript",
        "visibility",
    ),
];

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "group_settings_update" => Operation::new(Write, group_settings),
        "observability_get" => {
            Operation::new(Read, |home, _request| global_get(home, "observability"))
        }
        "observability_update" => Operation::new(Write, |home, request| {
            global_update(home, request, "observability")
        }),
        "branding_get" => Operation::new(Read, |home, _request| global_get(home, "branding")),
        "branding_update" => Operation::new(Write, |home, request| {
            global_update(home, request, "branding")
        }),
        "unattended_get" => Operation::new(Read, unattended_get),
        "unattended_update" => Operation::new(GlobalWrite, unattended_update),
        _ => return None,
    })
}

fn group_settings(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = load_group(home, request)?;
    authorize(&group, request)?;
    let mut patch = patch(request)?;
    patch.remove("by");
    let settings_value = store(home)?
        .mutate(&group.group_id, |doc| {
            let mut flat = match doc.extra.remove("settings") {
                Some(Value::Object(settings)) => settings,
                Some(_) => return Err(std::io::Error::other("invalid group settings")),
                None => Map::new(),
            };

            promote_legacy_group_settings(doc, &mut flat);

            let mut flat_patch = Map::new();
            for (key, value) in &patch {
                if let Some((section, canonical)) = section_target(key) {
                    set_section_value(doc, section, canonical, value.clone());
                } else {
                    flat_patch.insert(key.clone(), value.clone());
                }
            }
            settings::merge(&mut flat, &flat_patch);
            if !flat.is_empty() {
                doc.extra
                    .insert("settings".into(), Value::Object(flat.clone()));
            }

            Ok(Value::Object(effective_group_settings(doc, flat)))
        })
        .map_err(OpError::io)?;
    let event = append(
        home,
        &group.group_id,
        "group.settings_update",
        request,
        json!({"patch": patch}),
    )?;
    object(json!({
        "group_id": group.group_id,
        "settings": settings_value,
        "event": event,
    }))
}

fn section_target(key: &str) -> Option<(&'static str, &'static str)> {
    SECTION_SETTING_KEYS
        .iter()
        .find(|(legacy, _, _)| *legacy == key)
        .map(|(_, section, canonical)| (*section, *canonical))
}

fn section_mut<'a>(doc: &'a mut GroupDoc, section: &str) -> &'a mut Map<String, Value> {
    let value = doc
        .extra
        .entry(section)
        .or_insert_with(|| Value::Object(Map::new()));
    if !value.is_object() {
        *value = Value::Object(Map::new());
    }
    value
        .as_object_mut()
        .expect("group settings section is an object")
}

fn set_section_value(doc: &mut GroupDoc, section: &str, key: &str, value: Value) {
    let target = section_mut(doc, section);
    if value.is_null() {
        target.remove(key);
    } else {
        target.insert(key.into(), value);
    }
}

fn promote_legacy_group_settings(doc: &mut GroupDoc, flat: &mut Map<String, Value>) {
    for (legacy_key, section, canonical_key) in SECTION_SETTING_KEYS {
        if let Some(legacy) = flat.remove(*legacy_key) {
            section_mut(doc, section)
                .entry(*canonical_key)
                .or_insert(legacy);
        }
    }
}

/// The settings a person sees on the Group's pages, for a Group that takes its place.
pub(super) fn copy_group_settings(from: &GroupDoc, to: &mut GroupDoc) {
    let saved = from.extra.get("settings").and_then(Value::as_object);
    let mut values = effective_group_settings(from, saved.cloned().unwrap_or_default());
    promote_legacy_group_settings(to, &mut values);
    if let Some(visibility) = super::terminal::saved_transcript_visibility(from) {
        set_section_value(to, "terminal_transcript", "visibility", visibility.clone());
    }
}

fn effective_group_settings(doc: &GroupDoc, mut flat: Map<String, Value>) -> Map<String, Value> {
    for (legacy_key, section, canonical_key) in SECTION_SETTING_KEYS {
        if let Some(value) = doc
            .extra
            .get(*section)
            .and_then(Value::as_object)
            .and_then(|values| values.get(*canonical_key))
        {
            flat.insert((*legacy_key).into(), value.clone());
        }
    }
    flat
}

fn global_get(home: &HomeLayout, key: &str) -> OpResult {
    let global = settings::load(home).map_err(OpError::io)?;
    let value = if key == "branding" {
        json!(global.branding)
    } else {
        json!(global.observability)
    };
    object(json!({key: value}))
}

fn global_update(home: &HomeLayout, request: &DaemonRequest, key: &str) -> OpResult {
    let by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    if !by.is_empty() && by != "user" {
        return Err(OpError::new(
            "permission_denied",
            "only user can update global settings",
        ));
    }
    let patch = patch(request)?;
    let result = settings::update(home, |global| {
        let target = if key == "branding" {
            &mut global.branding
        } else {
            &mut global.observability
        };
        settings::merge(target, &patch);
        if key == "branding" {
            cccc_core::branding::touch(target);
        }
        Ok(target.clone())
    })
    .map_err(OpError::io)?;
    object(json!({key: result}))
}

fn unattended_get(home: &HomeLayout, _request: &DaemonRequest) -> OpResult {
    let unattended = cccc_core::unattended::load(home).map_err(OpError::io)?;
    object(json!({"unattended": unattended}))
}

/// Only the user turns unattended mode on or off; an Actor, or a call bound to
/// an Actor's session, is refused. Turning it on records the moment from which
/// Chet receives copies; turning it off clears it, and Chet receives no more.
fn unattended_update(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    if request.args.get("by").and_then(Value::as_str) != Some("user")
        || request.args.contains_key("_cccc_native_binding")
        || request.args.contains_key("_cccc_native_source_binding")
        || request.args.contains_key("_cccc_web_binding")
    {
        return Err(OpError::new(
            "permission_denied",
            "only the user turns unattended mode on or off",
        ));
    }
    let enabled = request
        .args
        .get("enabled")
        .and_then(Value::as_bool)
        .ok_or_else(|| OpError::invalid("enabled must be true or false"))?;
    let unattended = settings::update(home, |global| {
        let current = &mut global.unattended;
        if !enabled {
            *current = Default::default();
        } else if !current.enabled || current.since.is_none() {
            current.enabled = true;
            current.since = Some(cccc_contracts::utc_now());
        }
        Ok(current.clone())
    })
    .map_err(OpError::io)?;
    object(json!({"unattended": unattended}))
}

fn patch(request: &DaemonRequest) -> Result<Map<String, Value>, OpError> {
    request
        .args
        .get("patch")
        .and_then(Value::as_object)
        .cloned()
        .or_else(|| {
            request
                .args
                .get("settings")
                .and_then(Value::as_object)
                .cloned()
        })
        .ok_or_else(|| OpError::new("invalid_args", "patch must be an object"))
}

fn load_group(home: &HomeLayout, request: &DaemonRequest) -> Result<GroupDoc, OpError> {
    store(home)?
        .load(&required_arg(request, "group_id")?)
        .map_err(OpError::not_found)
}
fn authorize(group: &GroupDoc, request: &DaemonRequest) -> Result<(), OpError> {
    permissions::require_group(
        group,
        &string_arg(request, "by").unwrap_or_else(|| "user".into()),
    )
    .map_err(OpError::invalid)
}
fn append(
    home: &HomeLayout,
    group_id: &str,
    kind: &str,
    request: &DaemonRequest,
    data: Value,
) -> Result<Event, OpError> {
    let mut event = Event::new(kind, group_id);
    event.by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    event.data = data.as_object().cloned().unwrap_or_default();
    ledger::append(
        &store(home)?.ledger_path(group_id).map_err(OpError::io)?,
        &event,
    )
    .map_err(OpError::io)?;
    Ok(event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::GroupStore;

    fn unattended(home: &HomeLayout, args: Value) -> OpResult {
        unattended_update(
            home,
            &DaemonRequest {
                v: 1,
                op: "unattended_update".into(),
                args: args.as_object().cloned().expect("request object"),
            },
        )
    }

    #[test]
    fn only_the_user_turns_unattended_mode_on_and_each_period_has_its_own_start() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        for args in [
            json!({"enabled":true}),
            json!({"by":"worker","enabled":true}),
            json!({"by":"user","enabled":true,"_cccc_native_binding":{}}),
            json!({"by":"user","enabled":true,"_cccc_web_binding":{}}),
        ] {
            let error = unattended(&home, args).expect_err("refused");
            assert_eq!(error.code, "permission_denied");
        }
        assert_eq!(
            unattended(&home, json!({"by":"user","enabled":"yes"}))
                .expect_err("not a boolean")
                .code,
            "invalid_args"
        );
        assert!(!cccc_core::unattended::load(&home).expect("load").enabled);

        let on = unattended(
            &home,
            json!({"by":"user","enabled":true,"since":"1970-01-01T00:00:00Z"}),
        )
        .expect("on");
        let since = on["unattended"]["since"]
            .as_str()
            .expect("since")
            .to_owned();
        assert_ne!(since, "1970-01-01T00:00:00Z", "the host sets the start");
        // Turning it on again keeps the current period.
        let again = unattended(&home, json!({"by":"user","enabled":true})).expect("again");
        assert_eq!(again["unattended"]["since"], json!(since));
        let off = unattended(&home, json!({"by":"user","enabled":false})).expect("off");
        assert_eq!(off["unattended"], json!({"enabled":false}));
        let stored = cccc_core::unattended::load(&home).expect("load");
        assert!(stored.is_default());
    }

    #[test]
    fn idle_mail_delay_is_stored_where_the_unread_tick_reads_it() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("settings", "").expect("group");
        let request = DaemonRequest {
            v: 1,
            op: "group_settings_update".into(),
            args: json!({
                "group_id":group.group_id,
                "by":"user",
                "patch":{"mail_notice_after_seconds":3600,"mail_notice_idle_after_seconds":30}
            })
            .as_object()
            .cloned()
            .expect("request object"),
        };

        let response = group_settings(&home, &request).expect("settings update");
        let stored = store.load(&group.group_id).expect("stored group");
        // The unread tick reads both delays from the `delivery` section.
        assert_eq!(
            stored.extra["delivery"],
            json!({"mail_notice_after_seconds":3600,"mail_notice_idle_after_seconds":30})
        );
        assert!(
            stored
                .extra
                .get("settings")
                .and_then(Value::as_object)
                .is_none_or(|flat| !flat.contains_key("mail_notice_idle_after_seconds"))
        );
        assert_eq!(
            response["settings"]["mail_notice_idle_after_seconds"],
            json!(30)
        );
    }

    #[test]
    fn group_settings_promote_legacy_sections_and_leave_retired_timing_keys_unread() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("settings", "").expect("group");
        store
            .mutate(&group.group_id, |group| {
                group
                    .automation
                    .insert("actor_idle_timeout_seconds".into(), json!(123));
                group.extra.insert(
                    "settings".into(),
                    json!({
                        "help_nudge_interval_seconds":777,
                        "default_send_to":"broadcast",
                        "native_extension":{"keep":true}
                    }),
                );
                group
                    .extra
                    .insert("messaging".into(), json!({"default_send_to":"foreman"}));
                Ok(())
            })
            .expect("seed legacy settings");
        let request = DaemonRequest {
            v: 1,
            op: "group_settings_update".into(),
            args: json!({
                "group_id":group.group_id,
                "by":"user",
                "patch":{"terminal_transcript_visibility":"all"}
            })
            .as_object()
            .cloned()
            .expect("request object"),
        };

        let response = group_settings(&home, &request).expect("settings update");
        let stored = store.load(&group.group_id).expect("stored group");
        let flat = stored.extra["settings"]
            .as_object()
            .expect("flat settings object");

        assert_eq!(stored.automation["actor_idle_timeout_seconds"], json!(123));
        assert!(
            !stored
                .automation
                .contains_key("help_nudge_interval_seconds")
        );
        assert_eq!(
            Value::Object(flat.clone()),
            json!({"help_nudge_interval_seconds":777,"native_extension":{"keep":true}})
        );
        assert_eq!(
            stored.extra["messaging"]["default_send_to"],
            json!("foreman")
        );
        assert_eq!(
            stored.extra["terminal_transcript"]["visibility"],
            json!("all")
        );
        assert!(
            response["settings"]
                .get("actor_idle_timeout_seconds")
                .is_none()
        );
        assert_eq!(
            response["settings"]["help_nudge_interval_seconds"],
            json!(777)
        );
        assert_eq!(response["settings"]["default_send_to"], json!("foreman"));
        assert_eq!(response["group_id"], json!(group.group_id));
        assert_eq!(response["event"]["kind"], json!("group.settings_update"));
    }
}
