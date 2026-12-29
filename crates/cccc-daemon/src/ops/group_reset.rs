use cccc_contracts::{DaemonRequest, GroupState};
use cccc_core::capabilities::CapabilityStore;
use cccc_core::context::ContextStore;
use cccc_core::{
    GroupDoc, GroupStore, HomeLayout, Registry, active, blobs, group_prompts, permissions,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{OpError, OpResult, object, required_arg, string_arg};

pub(super) fn reset(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    if required_arg(request, "confirm")? != group_id {
        return Err(OpError::new(
            "confirm_required",
            format!("confirm must equal group_id: {group_id}"),
        ));
    }
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let old = store.load(&group_id).map_err(OpError::not_found)?;
    permissions::require_group(
        &old,
        &string_arg(request, "by").unwrap_or_else(|| "user".into()),
    )
    .map_err(OpError::invalid)?;
    // An unfinished switch still writes into this Group's ledger, and its
    // Retry starts the member: it is completed before a reset.
    for actor in &old.actors {
        super::actor_switch::refuse_pending(home, &group_id, &actor.id)?;
    }
    let browser_work = super::actor_runtime::hold_group_browser_work(home, &old)?;
    let was_active = active::get(home).map_err(OpError::io)?.as_deref() == Some(&group_id);
    let created = store.create(&old.title, &old.topic).map_err(OpError::io)?;
    let replacement = prepare_replacement(&store, &old, &created)
        .and_then(|replacement| {
            super::actor_secrets::copy_group(home, &old.group_id, &replacement.group_id)?;
            super::groups::append_group_event(
                home,
                &replacement,
                "group.create",
                request,
                json!({
                    "title":replacement.title,
                    "topic":replacement.topic,
                    "reset_from":old.group_id
                }),
            )?;
            Ok(replacement)
        })
        .map_err(|error| rollback_new(&store, &old, &created.group_id, error))?;

    if let Err(error) = super::voice_secretary::cancel_group(home, &old.group_id) {
        return Err(rollback_new(
            &store,
            &old,
            &replacement.group_id,
            OpError::io(error),
        ));
    }
    super::actor_delivery::shutdown_group(&old.group_id);
    let stop_old = super::group_terminal::retire(home, &old.group_id)
        .and_then(|()| super::actor_runtime::stop_group(home, &old));
    if let Err(error) = stop_old {
        return Err(rollback_new(&store, &old, &replacement.group_id, error));
    }
    // Stopping the old Group includes its escaped children, even when later
    // active-group or directory cleanup fails.
    let old_reaped_processes = super::actor_runtime::reap_group(home, &old.group_id);
    if was_active && let Err(error) = active::set(home, &replacement.group_id).map_err(OpError::io)
    {
        return Err(rollback_new(&store, &old, &replacement.group_id, error));
    }
    let old_delete_error = settle_old_delete(&store, &old, store.delete(&old.group_id));
    if old_delete_error.is_none() {
        super::local_headless::clear_group_confirmation_pauses(&old.group_id)
            .map_err(OpError::io)?;
        super::actor_secrets::remove_group(home, &old.group_id)?;
        super::voice_secretary::purge_deleted_group(home, &old.group_id).map_err(OpError::io)?;
        drop(browser_work);
        cccc_core::web_model_connectors::remove_browser_work_locks(home, &old.group_id);
    }
    object(json!({
        "old_group_id":old.group_id,
        "new_group_id":replacement.group_id,
        "group_id":replacement.group_id,
        "deleted_old":old_delete_error.is_none(),
        "old_delete_error":old_delete_error,
        "old_reaped_processes":old_reaped_processes,
        "active_group_id":was_active.then_some(&replacement.group_id),
        "group":super::group_runtime::group(home, replacement),
    }))
}

/// Preserve a deletion error, which may occur before or after unregistration.
fn settle_old_delete(
    _store: &GroupStore,
    _old: &GroupDoc,
    deleted: std::io::Result<bool>,
) -> Option<String> {
    deleted.err().map(|error| error.to_string())
}

fn prepare_replacement(
    store: &GroupStore,
    old: &GroupDoc,
    created: &GroupDoc,
) -> Result<GroupDoc, OpError> {
    let new_group_id = created.group_id.clone();
    let replacement = store
        .mutate(&new_group_id, |document| {
            *document = created.clone();
            document.title.clone_from(&old.title);
            document.topic.clone_from(&old.topic);
            document.running = false;
            document.state = GroupState::Active;
            document.active_scope_key.clone_from(&old.active_scope_key);
            document.scopes.clone_from(&old.scopes);
            document.actors.clone_from(&old.actors);
            document.automation = reset_automation(old);
            super::settings::copy_group_settings(old, document);
            // Which file is each project's backlog. The files are in the projects.
            if let Some(files) = old.extra.get("backlogs") {
                document.extra.insert("backlogs".into(), files.clone());
            }
            if let Some(conversation) = old
                .extra
                .get("local_session_conversation")
                .and_then(Value::as_object)
            {
                let configuration = ["direct", "source_ids"]
                    .into_iter()
                    .filter_map(|key| {
                        conversation
                            .get(key)
                            .map(|value| (key.into(), value.clone()))
                    })
                    .collect::<Map<String, Value>>();
                if !configuration.is_empty() {
                    document.extra.insert(
                        "local_session_conversation".into(),
                        Value::Object(configuration),
                    );
                }
            }
            // Native sources members left still must not reclaim them.
            cccc_core::runtime_switches::set_records(
                document,
                &cccc_core::runtime_switches::for_copy(old),
            );
            for actor in &mut document.actors {
                actor.avatar_asset_path =
                    copy_image(store.home(), old, created, &actor.avatar_asset_path)?;
            }
            Ok(document.clone())
        })
        .map_err(OpError::io)?;
    group_prompts::copy_actor_notes(store, &old.group_id, &replacement)
        .and_then(|()| ContextStore::new(store.home().clone()))
        .and_then(|contexts| contexts.copy_constraints(&old.group_id, &new_group_id))
        .and_then(|()| {
            CapabilityStore::new(store.home().clone())
                .copy_group_choices(&old.group_id, &new_group_id)
        })
        .map_err(OpError::io)?;
    Registry::mutate(store.home(), |registry| {
        if let Some(meta) = registry.groups.get_mut(&new_group_id) {
            meta.default_scope_key
                .clone_from(&replacement.active_scope_key);
        }
        for owner in registry.defaults.values_mut() {
            if owner == &old.group_id {
                owner.clone_from(&new_group_id);
            }
        }
        Ok(())
    })
    .map_err(OpError::io)?;
    Ok(replacement)
}

/// An agent's own picture is stored with its Group. Without that file the agent has none.
fn copy_image(
    home: &HomeLayout,
    from: &GroupDoc,
    to: &GroupDoc,
    path: &str,
) -> std::io::Result<String> {
    let Ok(file) = blobs::resolve(home, &from.group_id, path) else {
        return Ok(String::new());
    };
    Ok(blobs::store(home, &to.group_id, &std::fs::read(file)?)?.path)
}

fn reset_automation(group: &GroupDoc) -> Map<String, Value> {
    let mut automation = Map::new();
    for key in ["version", "rules", "snippets", "snippet_overrides"] {
        if let Some(value) = group.automation.get(key) {
            automation.insert(key.into(), value.clone());
        }
    }
    automation
}

fn rollback_new(store: &GroupStore, old: &GroupDoc, group_id: &str, original: OpError) -> OpError {
    let mut failures = Vec::new();
    if let Err(error) = super::actor_secrets::remove_group(store.home(), group_id) {
        failures.push(format!("private_env: {}", error.message));
    }
    // Restore only transferred defaults, before deleting the replacement
    // unregisters them. Attached scopes may be unowned or owned by other Groups.
    if let Err(error) = Registry::mutate(store.home(), |registry| {
        for owner in registry.defaults.values_mut() {
            if owner == group_id {
                owner.clone_from(&old.group_id);
            }
        }
        Ok(())
    }) {
        failures.push(format!("scope_registry: {error}"));
    }
    if let Err(error) = store.delete(group_id) {
        failures.push(format!("group: {error}"));
    }
    if failures.is_empty() {
        original
    } else {
        OpError::new(
            "rollback_failed",
            format!(
                "{}; failed to roll back replacement {group_id}: {}",
                original.message,
                failures.join("; ")
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::{group_scope, scope};

    #[test]
    fn replacement_keeps_only_declared_configuration_and_normalizes_automation() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let old = store
            .create("reset source", "keep topic")
            .expect("old group");
        let old = store
            .mutate(&old.group_id, |group| {
                group.automation = json!({
                    "version":7,
                    "rules":[{"id":"keep-rule"}],
                    "nudge_after_seconds":123,
                    "runtime_last_tick":"drop"
                })
                .as_object()
                .cloned()
                .expect("automation object");
                group.extra.insert(
                    "settings".into(),
                    json!({
                        "nudge_after_seconds":999,
                        "help_nudge_interval_seconds":777,
                        "default_send_to":"broadcast",
                        "terminal_transcript":{"visibility":"off"}
                    }),
                );
                group.extra.insert(
                    "backlogs".into(),
                    json!({"s_project":{"path":"docs/BACKLOG.md"}}),
                );
                group.extra.insert(
                    "local_session_conversation".into(),
                    json!({
                        "direct":false,
                        "source_ids":["claude:fixture"],
                        "runtime_receiver":{"drop":true}
                    }),
                );
                for key in [
                    "runtime_states",
                    "assistants",
                    "im",
                    "im_bridge",
                    "group_bridge",
                ] {
                    group.extra.insert(key.into(), json!({"drop":true}));
                }
                Ok(group.clone())
            })
            .expect("seed source");
        let created = store.create("replacement", "").expect("replacement");

        let replacement = prepare_replacement(&store, &old, &created).expect("prepare");

        assert_eq!(replacement.title, "reset source");
        assert_eq!(replacement.topic, "keep topic");
        assert_eq!(replacement.automation["version"], json!(7));
        assert_eq!(replacement.automation["rules"], json!([{"id":"keep-rule"}]));
        assert!(!replacement.automation.contains_key("nudge_after_seconds"));
        assert!(
            !replacement
                .automation
                .contains_key("help_nudge_interval_seconds")
        );
        assert!(!replacement.automation.contains_key("runtime_last_tick"));
        assert_eq!(
            Value::Object(replacement.extra),
            json!({
                "backlogs":{"s_project":{"path":"docs/BACKLOG.md"}},
                "local_session_conversation":{
                    "direct":false,
                    "source_ids":["claude:fixture"]
                },
                "messaging":{"default_send_to":"broadcast"},
                "terminal_transcript":{"visibility":"off"}
            })
        );
    }

    #[test]
    fn rollback_removes_replacement_group_secrets_and_scope_routing() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let old = store.create("reset source", "").expect("old group");
        let project = temp.path().join("project");
        std::fs::create_dir(&project).expect("project");
        let detected = scope::detect(&project).expect("scope");
        let old = group_scope::attach(&store, &old.group_id, detected.clone()).expect("attach");
        let created = store.create("replacement", "").expect("replacement");
        let replacement = prepare_replacement(&store, &old, &created).expect("prepare");
        let secret_dir = home
            .root()
            .join("state/secrets/actors")
            .join(&replacement.group_id);
        std::fs::create_dir_all(&secret_dir).expect("replacement secrets");
        std::fs::write(secret_dir.join("partial.json"), b"{}\n").expect("partial secret");

        let error = rollback_new(
            &store,
            &old,
            &replacement.group_id,
            OpError::new("injected", "copy failed"),
        );

        assert_eq!(error.code, "injected");
        assert!(store.load(&old.group_id).is_ok());
        assert!(store.load(&replacement.group_id).is_err());
        assert!(!secret_dir.exists());
        let registry = Registry::load(&home).expect("registry");
        assert!(!registry.groups.contains_key(&replacement.group_id));
        assert_eq!(
            registry.defaults.get(&detected.scope_key),
            Some(&old.group_id)
        );
    }
}

#[cfg(test)]
mod settle_old_delete_tests {
    use super::*;
    use cccc_contracts::Actor;

    fn home_with_web_model_group() -> (tempfile::TempDir, GroupStore, GroupDoc) {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let created = store.create("old", "").expect("group");
        let old = store
            .mutate(&created.group_id, |document| {
                let mut actor = Actor::new("web");
                actor.runtime = cccc_contracts::ActorRuntime::WebModel;
                document.actors.push(actor);
                document.actors.push(Actor::new("peer"));
                Ok(document.clone())
            })
            .expect("actors");
        (temp, store, old)
    }

    #[test]
    fn a_successful_delete_reports_nothing() {
        let (_temp, store, old) = home_with_web_model_group();
        assert_eq!(settle_old_delete(&store, &old, Ok(true)), None);
    }

    #[test]
    fn an_undeleted_old_group_preserves_its_web_model_actor() {
        let (_temp, store, old) = home_with_web_model_group();
        let message = settle_old_delete(&store, &old, Err(std::io::Error::other("injected")))
            .expect("delete failure is reported");
        assert!(message.contains("injected"), "{message}");
        assert_eq!(message, "injected");
        let ids = store
            .load(&old.group_id)
            .expect("old group survives")
            .actors
            .iter()
            .map(|actor| actor.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(ids, vec!["web".to_owned(), "peer".to_owned()]);
    }

    #[test]
    fn an_undeleted_group_preserves_a_pending_profile_owner() {
        let (_temp, store, old) = home_with_web_model_group();
        let profiles =
            cccc_core::profiles::ProfileStore::new(store.home().clone()).expect("profiles");
        profiles
            .upsert(
                json!({"id":"pending","runtime":"web_model"})
                    .as_object()
                    .expect("profile object")
                    .clone(),
                None,
            )
            .expect("profile");
        let old = store
            .mutate(&old.group_id, |document| {
                document.actors[0].runtime = cccc_contracts::ActorRuntime::Codex;
                document.actors[0].profile_id = "pending".into();
                Ok(document.clone())
            })
            .expect("pending actor");
        let message = settle_old_delete(&store, &old, Err(std::io::Error::other("injected")))
            .expect("reported");
        assert_eq!(message, "injected");
        assert_eq!(store.load(&old.group_id).expect("old").actors.len(), 2);
        assert_eq!(store.load(&old.group_id).expect("old").actors[0].id, "web");
    }

    #[test]
    fn a_vanished_old_group_is_not_resurrected() {
        let (_temp, store, old) = home_with_web_model_group();
        let directory = store.group_dir(&old.group_id).expect("group dir");
        std::fs::remove_dir_all(&directory).expect("remove old group");
        let message = settle_old_delete(&store, &old, Err(std::io::Error::other("injected")))
            .expect("delete failure is reported");
        assert_eq!(message, "injected");
        assert!(
            !directory.exists(),
            "mutate must not recreate the group directory"
        );
    }
}
