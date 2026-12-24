//! OMP opens a terminal by UUID, even if that session belongs to another
//! directory. Keep the reservation separate from the ACP conversation.
use super::{
    adapter,
    decision::{Conflict, Parts},
    paths, resume_enabled,
};
use cccc_contracts::{Actor, ActorRuntime::Omp};
use cccc_core::{HomeLayout, actors::generation_identity, fs};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

pub(super) fn receipt_path(home: &HomeLayout, group: &str, actor: &str) -> io::Result<PathBuf> {
    let base = super::path(home, group, actor)?;
    Ok(base
        .parent()
        .expect("session directory")
        .join("omp-terminal")
        .join(base.file_name().expect("receipt name")))
}

fn parts(actor: &Actor, cwd: &Path) -> Parts {
    let cmd = super::super::local_headless::terminal_command(actor);
    adapter::parts(
        Omp,
        cwd,
        &cmd,
        &adapter::effective(Omp, &actor.env, &actor.env),
    )
}

pub(super) fn check(
    home: &HomeLayout,
    group: &str,
    actor: &Actor,
    cwd: &Path,
) -> io::Result<Option<Uuid>> {
    if !resume_enabled() {
        return Ok(None);
    }
    let Some(saved) = paths::read_file(&receipt_path(home, group, &actor.id)?)? else {
        return Ok(None);
    };
    if saved.get("group_id").and_then(Value::as_str) != Some(group)
        || saved.get("actor_id").and_then(Value::as_str) != Some(&actor.id)
        || saved.get("actor_generation").and_then(Value::as_str)
            != Some(&generation_identity(actor))
    {
        return Err(Conflict::Settings.into_io());
    }
    let command = super::super::local_headless::terminal_command(actor);
    adapter::compare(Omp, &command, &saved, &parts(actor, cwd), true, |_| false)?;
    let id = saved
        .get("terminal_id")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| Conflict::Settings.into_io())?;
    Ok(Some(id))
}

pub(crate) fn terminal_id(
    home: &HomeLayout,
    group: &str,
    actor: &Actor,
    cwd: &Path,
    program: &str,
    env: &BTreeMap<String, String>,
) -> io::Result<String> {
    if let Some(id) = check(home, group, actor, cwd)? {
        // A second writer would silently fork the next conversation on disk.
        let mut command = cccc_runtime::background_command(program);
        command
            .args(["session", "lease", "--json", "--", &id.to_string()])
            .current_dir(cccc_runtime::compatible_path(cwd))
            .envs(env);
        let output = cccc_runtime::capture_command_blocking_with_start_evidence(
            &mut command,
            None,
            Duration::from_secs(10),
            8192,
        )
        .map_err(|error| {
            // This is the first invocation of the member's own program.
            if cccc_runtime::resolve_launch_executable(Omp, program, env, cwd).is_none() {
                crate::ops::not_started::first_process(error, false, |e| e)
            } else {
                error.into_io_error()
            }
        })?;
        let state = serde_json::from_slice::<Value>(&output.stdout).unwrap_or_default();
        check_lease(
            id,
            output.status.success() && !output.stdout_truncated,
            &state,
        )?;
        return Ok(id.to_string());
    }
    let id = Uuid::new_v4().to_string();
    if resume_enabled() {
        fs::write_json(
            &receipt_path(home, group, &actor.id)?,
            &json!({
                "group_id":group, "actor_id":actor.id, "actor_generation":generation_identity(actor),
                "runtime":"omp", "terminal_id":id, "parts": parts(actor, cwd)
            }),
        )?;
    }
    Ok(id)
}

fn check_lease(id: Uuid, success: bool, response: &Value) -> io::Result<()> {
    if success && response["unknown"] == json!([]) {
        if response["held"] == json!([]) {
            return Ok(());
        }
        if response["held"] == json!([id.to_string()]) {
            return Err(crate::ops::not_started::error(cccc_contracts::NotStarted::Process,
                io::ErrorKind::AlreadyExists, "This OMP conversation is open in another terminal. Close it and retry, or choose New session.".into()));
        }
    }
    Err(io::Error::other(
        "Could not check who owns this OMP conversation. Retry, or choose New session.",
    ))
}

#[cfg(test)]
mod tests {
    use super::super::decision;
    use super::*;
    use cccc_core::GroupStore;

    #[test]
    fn only_a_confirmed_lease_conflict_leaves_one_member_out() {
        let id = Uuid::new_v4();
        let held = json!({"held":[id.to_string()],"unknown":[]});
        let error = check_lease(id, true, &held).expect_err("held");
        assert_eq!(
            crate::ops::not_started::from_io(&error),
            Some(cccc_contracts::NotStarted::Process)
        );
        for (ok, reply) in [
            (false, held),
            (true, json!({"held":[],"unknown":[id.to_string()]})),
            (true, json!({"held":["other"],"unknown":[]})),
            (true, Value::Null),
        ] {
            let error = check_lease(id, ok, &reply).expect_err("unknown");
            assert!(crate::ops::not_started::from_io(&error).is_none());
        }
        check_lease(id, true, &json!({"held":[],"unknown":[]})).expect("free");
    }

    #[test]
    fn terminal_ids_do_not_cross_groups_modes_workspaces_or_new_session() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let home = HomeLayout::from_path(root.join("home")).expect("test home");
        let store = GroupStore::new(home.clone())?;
        let mut actor = Actor::new("worker");
        actor.runtime = Omp;
        let mut previous = None;
        for name in ["a", "b"] {
            let mut group = store.create(name, "")?;
            cccc_core::actors::add(&mut group, actor.clone())?;
            store.save(&group)?;
            let id = &group.group_id;
            let member = &group.actors[0];
            let selected = terminal_id(&home, id, member, root, "omp", &BTreeMap::new())?;
            assert_ne!(previous.as_ref(), Some(&selected));
            let resumed = check(&home, id, member, root)?.expect("saved ID");
            assert_eq!(resumed.to_string(), selected);
            let absent = root.join("missing").join("omp");
            let error = terminal_id(
                &home,
                id,
                member,
                root,
                absent.to_str().expect("path"),
                &BTreeMap::new(),
            )
            .expect_err("removed OMP executable");
            assert_eq!(
                crate::ops::not_started::from_io(&error),
                Some(cccc_contracts::NotStarted::Command)
            );
            previous = Some(selected);
            let mismatch =
                check(&home, id, member, &root.join("another")).expect_err("incompatible receipt");
            assert_eq!(decision::refused(&mismatch), Some(Conflict::Workspace));
            let mut changed = member.clone();
            changed
                .env
                .insert("OMP_PROFILE".into(), "changed-profile".into());
            assert_eq!(
                decision::refused(
                    &check(&home, id, &changed, root).expect_err("incompatible receipt")
                ),
                Some(Conflict::Storage)
            );
            let acp = super::super::native_acp::receipt_path(&home, id, "worker", Omp)?;
            fs::write_json(&acp, &json!({"provider_session_id":"other"}))?;
            super::super::remove(&home, id, "worker")?;
            assert!(check(&home, id, member, root)?.is_none());
            assert!(acp.exists());
            super::super::native_acp::retire_all(&home, id, "worker")?;
            assert!(!acp.exists());
        }
        Ok(())
    }
}
