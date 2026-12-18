use cccc_contracts::{Actor, Event, GroupState};
use cccc_core::{GroupStore, HomeLayout, ledger};

use crate::dispatch::OpError;
use crate::dispatch_concurrency::DispatchLocks;
use crate::ops::{actor_delivery, actor_runtime};

pub fn spawn(home: HomeLayout, locks: DispatchLocks) {
    let result = std::thread::Builder::new()
        .name("cccc-runtime-restore".into())
        .spawn(move || {
            if let Err(error) = restore_running_serialized(&home, &locks) {
                tracing::warn!(message = %error.message, "failed to restore running runtimes");
            }
        });
    if let Err(error) = result {
        tracing::warn!(%error, "failed to spawn runtime restore worker");
    }
}

#[cfg(test)]
pub fn restore_running(home: &HomeLayout) -> Result<(), OpError> {
    settle_stranded(home)?;
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    for meta in store.list().map_err(OpError::io)? {
        restore_group(home, &store, &meta.group_id)?;
    }
    Ok(())
}

pub(crate) fn settle_stranded(home: &HomeLayout) -> Result<(), OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    for meta in store.list().map_err(OpError::io)? {
        let Ok(group) = store.load(&meta.group_id) else {
            continue;
        };
        for actor in group
            .actors
            .iter()
            .filter(|actor| !actor.external_session_id.is_empty())
        {
            super::local_sessions::record_notice_baselines(home, &group, actor);
        }
        // Web-hosted conversations can outlive the daemon. Establish the new
        // in-memory baseline before IPC becomes available, just as for native
        // sessions; changes while the daemon was down are not observable.
        if group.running && group.state != GroupState::Stopped {
            for actor in group
                .actors
                .iter()
                .filter(|actor| actor.enabled && actor.runtime.is_web_model())
            {
                super::runtime_state::record_web_instruction_baseline(home, &group, actor);
            }
        }
        let settled = crate::ops::runtime_delivery::settle_stranded_claims(home, &group)?;
        // After stranded claims are settled, so a handoff notice lists them.
        super::actor_switch::complete_stranded(home, &group);
        if settled > 0 {
            tracing::warn!(
                group_id = %meta.group_id,
                settled,
                "settled stranded runtime delivery claims before daemon IPC startup"
            );
        }
    }
    Ok(())
}

fn restore_running_serialized(home: &HomeLayout, locks: &DispatchLocks) -> Result<(), OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    for meta in store.list().map_err(OpError::io)? {
        locks.with_group_write_blocking(&meta.group_id, || {
            restore_group(home, &store, &meta.group_id)
        })?;
    }
    Ok(())
}

fn restore_group(home: &HomeLayout, store: &GroupStore, group_id: &str) -> Result<(), OpError> {
    let Ok(mut group) = store.load(group_id) else {
        return Ok(());
    };
    if cccc_core::group_scope::normalize_actor_scope_keys(&mut group) > 0 {
        group = store
            .mutate(group_id, |current| {
                cccc_core::group_scope::normalize_actor_scope_keys(current);
                Ok(current.clone())
            })
            .map_err(OpError::io)?;
    }
    if !group.running || group.state == cccc_contracts::GroupState::Stopped {
        return Ok(());
    }
    for stored_actor in group.actors.iter().filter(|actor| actor.enabled) {
        let actor = match super::actor_profile_runtime::resolve(home, stored_actor) {
            Ok(actor) => actor,
            Err(error) => {
                tracing::warn!(group_id = %group.group_id, actor_id = %stored_actor.id,
                    message = %error.message, "failed to resolve actor runtime for restoration");
                continue;
            }
        };
        if !should_restore_actor(group.state, &actor)
            || actor_runtime::retirement(home, &group.group_id, &actor)
                .is_ok_and(|state| state.is_some())
        {
            continue;
        }
        if deepseek_restore_blocked(home, &group, &actor) {
            tracing::info!(
                group_id = %group.group_id,
                actor_id = %actor.id,
                "skipped automatic DeepSeek restore until an explicit actor start"
            );
            continue;
        }
        let was_running = actor_runtime::actor_is_running(&group, &actor);
        if !was_running
            && super::runtime_session::resume_failure::terminal_pause(home, &group.group_id, &actor)
                .is_some()
        {
            continue;
        }
        match actor_runtime::apply_resolved(home, &group, &actor, "actor.restore") {
            Ok(_) => {
                if !was_running && actor_runtime::actor_is_running(&group, &actor) {
                    record_respawn_event(store, &group, &actor.id);
                }
                actor_delivery::dispatch_unread(home, &group, &actor.id);
            }
            // Held for the user's own start, as a Group start holds it.
            Err(error)
                if matches!(
                    error.code.as_str(),
                    actor_runtime::RUNTIME_CONFIRMATION_PAUSED
                        | actor_runtime::CLAUDE_RESUME_FAILED
                        | actor_runtime::RUNTIME_RESUME_FAILED
                        | super::runtime_session::decision::Conflict::CODE
                ) || actor_runtime::command_pause_reason(&error).is_some() => {}
            Err(error) => {
                tracing::warn!(
                    group_id = %group.group_id,
                    actor_id = %actor.id,
                    message = %error.message,
                    "failed to restore actor runtime"
                );
                actor_delivery::record_member_catchup(&group, &actor);
            }
        }
    }
    Ok(())
}

fn should_restore_actor(state: GroupState, actor: &Actor) -> bool {
    actor.enabled
        && !(state == GroupState::Paused && actor.runner == cccc_contracts::RunnerKind::Headless)
}

/// Record a newly running daemon-owned Actor after startup restoration.
fn record_respawn_event(store: &GroupStore, group: &cccc_core::GroupDoc, actor_id: &str) {
    let mut event = Event::new("actor.start", &group.group_id);
    event.by = "system".into();
    event.data = serde_json::json!({
        "actor_id": actor_id,
        "reason": "daemon_respawn",
    })
    .as_object()
    .cloned()
    .unwrap_or_default();
    if let Err(error) = store
        .ledger_path(&group.group_id)
        .and_then(|path| ledger::append(&path, &event))
    {
        tracing::warn!(
            group_id = %group.group_id,
            actor_id = %actor_id,
            message = %error,
            "failed to record daemon respawn actor.start event"
        );
    }
}

fn deepseek_restore_blocked(home: &HomeLayout, group: &cccc_core::GroupDoc, actor: &Actor) -> bool {
    actor.runtime == cccc_contracts::ActorRuntime::Deepseek
        && crate::ops::deepseek_runtime::manual_restart_required(home, group, actor)
}

#[cfg(test)]
mod tests {
    use super::{deepseek_restore_blocked, restore_group, should_restore_actor};
    use crate::ops::actor_runtime;
    use cccc_contracts::{Actor, ActorRuntime, GroupState, RunnerKind};
    use cccc_core::{GroupDoc, GroupStore, HomeLayout, Scope, ledger};

    #[test]
    fn paused_groups_restore_terminal_runtimes_but_not_non_terminal_runtimes() {
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::Deepseek;
        actor.normalize_runtime_constraints();
        assert!(!should_restore_actor(GroupState::Paused, &actor));
        assert!(should_restore_actor(GroupState::Active, &actor));

        actor.runtime = ActorRuntime::Claude;
        actor.normalize_runtime_constraints();
        assert!(should_restore_actor(GroupState::Paused, &actor));
    }

    #[test]
    fn durable_deepseek_gate_blocks_automatic_restore_until_a_new_generation() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("deepseek restore", "").expect("group");
        let mut actor = Actor::new("deepseek");
        actor.runtime = ActorRuntime::Deepseek;
        group.actors.push(actor.clone());
        store.save(&group).expect("save");

        cccc_core::deepseek_restart_gate::record_running_generation(
            &home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            "launch-1",
        )
        .expect("record generation");
        cccc_core::deepseek_restart_gate::require_manual_restart(
            &home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            "launch-1",
            "credential_unavailable",
        )
        .expect("close gate");
        assert!(deepseek_restore_blocked(&home, &group, &actor));

        cccc_core::deepseek_restart_gate::record_running_generation(
            &home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            "launch-2",
        )
        .expect("record explicit restart generation");
        assert!(!deepseek_restore_blocked(&home, &group, &actor));
    }

    fn restore_fixture(
        runtime: ActorRuntime,
    ) -> (tempfile::TempDir, HomeLayout, GroupStore, GroupDoc) {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let workspace = temp.path().join("workspace");
        let provider_home = temp.path().join("provider-home");
        std::fs::create_dir(&workspace).expect("workspace");
        std::fs::create_dir(&provider_home).expect("provider home");
        let mut group = store.create("restore test", "").expect("group");
        group.scopes.push(Scope {
            scope_key: "s_restore".into(),
            url: workspace.to_string_lossy().into_owned(),
            label: "restore".into(),
            git_remote: String::new(),
        });
        group.active_scope_key = "s_restore".into();
        let mut actor = Actor::new("peer1");
        actor.runtime = runtime;
        actor.runner = if runtime == ActorRuntime::Custom {
            RunnerKind::Pty
        } else {
            RunnerKind::Headless
        };
        actor.default_scope_key = "s_restore".into();
        actor.enabled = true;
        if runtime == ActorRuntime::Custom {
            actor.command = vec![
                "sh".into(),
                "-c".into(),
                "while read line; do :; done".into(),
            ];
        }
        for key in ["HOME", "USERPROFILE"] {
            actor
                .env
                .insert(key.into(), provider_home.to_string_lossy().into_owned());
        }
        group.actors.push(actor);
        group.running = true;
        group.state = GroupState::Active;
        store.save(&group).expect("save");
        (temp, home, store, group)
    }

    fn respawn_events(store: &GroupStore, group: &GroupDoc) -> Vec<cccc_contracts::Event> {
        ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger path"))
            .expect("read ledger")
            .into_iter()
            .filter(|event| event.kind == "actor.start" && event.data["reason"] == "daemon_respawn")
            .collect()
    }

    fn listed_restart_hint(
        home: &HomeLayout,
        group: &GroupDoc,
        include: Option<bool>,
    ) -> Option<serde_json::Value> {
        let mut request = cccc_contracts::DaemonRequest {
            v: 1,
            op: "actor_list".into(),
            args: Default::default(),
        };
        if let Some(include) = include {
            request
                .args
                .insert("include_manual_start".into(), include.into());
        }
        let rows = crate::ops::actor_listing::list(home, group, &request).expect("list members");
        rows[0].get("runtime_manual_start_required").cloned()
    }

    #[test]
    fn listed_deepseek_hint_follows_the_restore_gate_only_on_request() {
        use cccc_core::deepseek_restart_gate as gate;

        let (_temp, home, store, group) = restore_fixture(ActorRuntime::Deepseek);
        let id = &group.group_id;
        let actor = &group.actors[0];
        let resolved = crate::ops::actor_profile_runtime::resolve(&home, actor).expect("resolve");
        let directory = store
            .state_dir(id)
            .expect("state")
            .join("deepseek")
            .join(&actor.id);
        let path = directory.join("runtime-state.json");
        let check = |blocked: bool| {
            assert_eq!(
                listed_restart_hint(&home, &group, Some(true)),
                blocked.then_some(true.into())
            );
            assert_eq!(deepseek_restore_blocked(&home, &group, &resolved), blocked);
        };
        assert_eq!(listed_restart_hint(&home, &group, Some(true)), None);
        assert!(!directory.exists());
        gate::record_running_generation(&home, id, &actor.id, &actor.created_at, "first")
            .expect("start");
        check(false);
        gate::require_manual_restart(
            &home,
            id,
            &actor.id,
            &actor.created_at,
            "first",
            "credential_rejected",
        )
        .expect("gate");
        assert_eq!(listed_restart_hint(&home, &group, None), None);
        assert_eq!(listed_restart_hint(&home, &group, Some(false)), None);
        check(true);
        std::fs::write(&path, b"{").expect("invalid gate");
        check(true);
        gate::record_running_generation(&home, id, &actor.id, &actor.created_at, "next")
            .expect("restart");
        check(false);
        std::fs::remove_file(&path).expect("remove gate");
        std::fs::create_dir(&path).expect("unreadable as file");
        assert_eq!(listed_restart_hint(&home, &group, Some(true)), None);
    }

    #[test]
    fn a_gate_is_shown_only_for_the_current_eligible_deepseek_member() {
        use cccc_core::{deepseek_restart_gate as gate, profiles::ProfileStore, runtime_switches};
        use serde_json::json;

        let (_temp, home, _store, mut group) = restore_fixture(ActorRuntime::Deepseek);
        let actor = &group.actors[0];
        let id = &group.group_id;
        gate::record_running_generation(&home, id, &actor.id, &actor.created_at, "launch")
            .expect("start");
        gate::require_manual_restart(
            &home,
            id,
            &actor.id,
            &actor.created_at,
            "launch",
            "context_window_exceeded",
        )
        .expect("gate");
        let profiles = ProfileStore::new(home.clone()).expect("profiles");
        for runtime in ["deepseek", "codex"] {
            let profile = json!({"id":runtime, "name":runtime, "runtime":runtime});
            profiles
                .upsert(profile.as_object().expect("object").clone(), None)
                .expect("profile");
        }
        group.actors[0].profile_id = "deepseek".into();
        let hint = |doc: &GroupDoc| listed_restart_hint(&home, doc, Some(true));
        assert_eq!(hint(&group), Some(json!(true)));
        let mut other = group.clone();
        other.actors[0].runtime = ActorRuntime::Codex;
        assert_eq!(hint(&other), None);
        let from = runtime_switches::Endpoint::of(&other.actors[0]);
        for profile in ["codex", "missing"] {
            other = group.clone();
            other.actors[0].profile_id = profile.into();
            assert_eq!(hint(&other), None);
        }
        other = group.clone();
        other.actors[0].enabled = false;
        assert_eq!(hint(&other), None);
        other = group.clone();
        other.actors[0].external_session_id = "native".into();
        assert_eq!(hint(&other), None);
        other = group.clone();
        other.actors[0].created_at = "2025-01-01T00:00:00Z".into();
        assert_eq!(hint(&other), None);
        let actor = &group.actors[0];
        let pending = runtime_switches::SwitchRecord {
            op_id: "switch".into(),
            actor_id: actor.id.clone(),
            actor_generation: cccc_core::actors::generation_identity(actor),
            from,
            to: runtime_switches::Endpoint::of(actor),
            at: actor.created_at.clone(),
            pending: true,
            clear_private_env: false,
        };
        runtime_switches::set_records(&mut group, &[pending]);
        assert_eq!(hint(&group), None);
    }

    #[test]
    fn startup_records_running_web_session_before_first_delivery() {
        let (temp, home, _store, group) = restore_fixture(ActorRuntime::WebModel);
        let workspace = temp.path().join("workspace");
        let instructions = workspace.join("AGENTS.md");
        std::fs::write(&instructions, "before daemon start").expect("instructions");
        super::settle_stranded(&home).expect("startup sweep");
        std::fs::write(instructions, "after daemon start").expect("changed instructions");
        let root = workspace.canonicalize().expect("root");
        let notice = crate::ops::instruction_files::check(
            &home,
            &group.group_id,
            &group.actors[0],
            &format!("web:{}", root.display()),
            &root,
        );
        assert!(notice.is_some_and(|notice| notice.delivery_line().contains("AGENTS.md changed")));
    }

    #[test]
    fn structured_restore_without_a_local_owner_does_not_record_a_respawn() {
        for runtime in [ActorRuntime::WebModel, ActorRuntime::ChatgptDots] {
            let (_temp, home, store, group) = restore_fixture(runtime);
            assert!(!actor_runtime::actor_is_running(&group, &group.actors[0]));
            restore_group(&home, &store, &group.group_id).expect("restore group");
            assert!(!actor_runtime::actor_is_running(&group, &group.actors[0]));
            assert!(respawn_events(&store, &group).is_empty());
        }
    }

    #[cfg(unix)]
    struct OwnedRuntime(String);

    #[cfg(unix)]
    impl Drop for OwnedRuntime {
        fn drop(&mut self) {
            super::actor_delivery::shutdown_group(&self.0);
            let _ = cccc_runtime::stop(&self.0, "peer1");
        }
    }

    #[cfg(unix)]
    #[test]
    fn restored_owner_records_one_respawn_and_healthy_restore_is_idempotent() {
        let (_temp, home, store, group) = restore_fixture(ActorRuntime::Custom);
        let _cleanup = OwnedRuntime(group.group_id.clone());
        restore_group(&home, &store, &group.group_id).expect("first restore");
        let first = actor_runtime::status(&group.group_id, "peer1").expect("owned runtime");
        assert!(first.running && first.pid.is_some());
        let events = respawn_events(&store, &group);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data["actor_id"], "peer1");
        assert_eq!(events[0].by, "system");

        restore_group(&home, &store, &group.group_id).expect("idempotent restore");
        let next = actor_runtime::status(&group.group_id, "peer1").expect("same owned runtime");
        assert!(next.running);
        assert_eq!(next.pid, first.pid);
        assert_eq!(next.started_at, first.started_at);
        assert_eq!(respawn_events(&store, &group).len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn failed_restore_does_not_record_a_respawn() {
        let (_temp, home, store, mut group) = restore_fixture(ActorRuntime::Custom);
        let _cleanup = OwnedRuntime(group.group_id.clone());
        group.active_scope_key.clear();
        group.actors[0].default_scope_key.clear();
        group.scopes.clear();
        store.save(&group).expect("save missing scope");
        restore_group(&home, &store, &group.group_id).expect("failed actor restore is nonfatal");
        assert!(!actor_runtime::actor_is_running(&group, &group.actors[0]));
        assert!(respawn_events(&store, &group).is_empty());
        assert!(
            super::actor_delivery::pending_group_ids().contains(&group.group_id),
            "non-pause restore failure must schedule delivery catch-up"
        );
    }

    #[test]
    fn a_saved_workspace_conflict_does_not_queue_another_automatic_start() {
        let (temp, home, store, mut group) = restore_fixture(ActorRuntime::Opencode);
        group.actors[0].command = vec!["/nonexistent/opencode".into()];
        let actor = &group.actors[0];
        store.save(&group).expect("save");
        crate::ops::runtime_session::record_opencode_managed_session(
            actor.runtime,
            &home,
            &group.group_id,
            &actor.id,
            &temp.path().join("previous"),
            &actor.command,
            &actor.env,
            "ses_saved",
            false,
        )
        .expect("record previous workspace");
        restore_group(&home, &store, &group.group_id).expect("nonfatal");
        assert!(!actor_runtime::actor_is_running(&group, actor));
        assert!(!super::actor_delivery::pending_group_ids().contains(&group.group_id));
    }

    #[test]
    fn a_refused_kilo_command_does_not_schedule_automatic_catchup() {
        let (_temp, home, store, mut group) = restore_fixture(ActorRuntime::Kilo);
        group.actors[0].command = vec!["/nonexistent/kilo".into(), "--model=fixture/model".into()];
        store.save(&group).expect("save rejected command");
        restore_group(&home, &store, &group.group_id).expect("command rejection is nonfatal");
        assert!(!actor_runtime::actor_is_running(&group, &group.actors[0]));
        assert!(!super::actor_delivery::pending_group_ids().contains(&group.group_id));
    }

    #[cfg(unix)]
    #[test]
    fn confirmation_paused_restore_does_not_schedule_member_catchup() {
        let (_temp, home, store, mut group) = restore_fixture(ActorRuntime::Claude);
        let _cleanup = OwnedRuntime(group.group_id.clone());
        group.actors[0].runner = RunnerKind::Pty;
        store.save(&group).expect("save claude actor");
        crate::ops::local_headless::pause_confirmation(&group.group_id, "peer1")
            .expect("pause confirmation");
        struct PauseGuard(String);
        impl Drop for PauseGuard {
            fn drop(&mut self) {
                let _ = crate::ops::local_headless::retry_confirmation(&self.0, "peer1");
            }
        }
        let _pause = PauseGuard(group.group_id.clone());

        restore_group(&home, &store, &group.group_id).expect("paused restore is nonfatal");
        assert!(
            !super::actor_delivery::pending_group_ids().contains(&group.group_id),
            "confirmation-paused restore must not schedule automatic catch-up"
        );
    }
}

#[cfg(all(test, unix))]
mod profile_restore_tests {
    use super::*;
    use cccc_contracts::{ActorRuntime, RunnerKind, RuntimeMode};
    use cccc_core::profiles::ProfileStore;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn paused_group_does_not_restore_profile_switched_to_acp() {
        let temp = tempfile::tempdir().expect("own fixture");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("Home");
        let store = GroupStore::new(home.clone()).expect("store");
        let workspace = temp.path().join("work");
        std::fs::create_dir(&workspace).expect("workspace");
        let group = store.create("profile pause audit", "").expect("Group");
        let scope = cccc_core::scope::detect(&workspace).expect("scope");
        let mut group =
            cccc_core::group_scope::attach(&store, &group.group_id, scope).expect("attach");
        let program = temp.path().join("kimi");
        std::fs::write(
            &program,
            include_str!("codex_voice_analyst/native_acp/candidate_fixture.py"),
        )
        .expect("fake CLI");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))
            .expect("executable");
        let profiles = ProfileStore::new(home.clone()).expect("profiles");
        let mut profile = json!({"name":"pause fixture","runtime":"kimi","runtime_mode":"default","command":[program.to_string_lossy()],"env":{"HOME":temp.path().join("provider").to_string_lossy(),"USERPROFILE":temp.path().join("provider").to_string_lossy(),"KIMI_CODE_HOME":temp.path().join("provider/kimi").to_string_lossy(),"ACP_FIXTURE_CLI":"/bin/true"}});
        let created = profiles
            .upsert(profile.as_object().expect("profile").clone(), None)
            .expect("native Profile");
        let mut actor = Actor::new("audit-paused");
        actor.runtime = ActorRuntime::Kimi;
        actor.enabled = true;
        actor.default_scope_key = group.active_scope_key.clone();
        actor = crate::ops::actor_profile_runtime::link(
            &home,
            &actor,
            created["id"].as_str().expect("id"),
        )
        .expect("link native profile");
        group.actors.push(actor);
        group.running = true;
        group.state = GroupState::Paused;
        store.save(&group).expect("save paused Group");
        // Editing a Profile applies at next startup, preserving the stored Actor snapshot.
        profile["id"] = created["id"].clone();
        profile["runtime_mode"] = json!("acp");
        profiles
            .upsert(profile.as_object().expect("profile").clone(), Some(1))
            .expect("switch to ACP");
        let saved = store.load(&group.group_id).expect("saved");
        assert_eq!(saved.actors[0].runner, RunnerKind::Pty);
        assert_eq!(saved.actors[0].runtime_mode, RuntimeMode::Default);
        assert_eq!(
            crate::ops::actor_profile_runtime::resolve(&home, &saved.actors[0])
                .expect("effective")
                .runner,
            RunnerKind::Headless
        );
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = crate::ops::local_headless::stop(&self.0, "audit-paused");
            }
        }
        let _cleanup = Cleanup(group.group_id.clone());
        restore_group(&home, &store, &group.group_id).expect("restore");
        let running = crate::ops::local_headless::running(&group.group_id, "audit-paused");
        assert!(
            !running,
            "a paused Group unexpectedly started its effective headless Profile"
        );
    }
}
