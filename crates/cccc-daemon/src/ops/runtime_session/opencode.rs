#[cfg(test)]
use super::read;
use super::{
    adapter, command_fingerprint,
    decision::{self, Change, Conflict, Parts},
    model_from_command, paths, resume_enabled, string, workspace_path,
};
use cccc_contracts::{ActorRuntime, utc_now};
use cccc_core::HomeLayout;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

const MANAGED_RECORD_VERSION: u64 = 2;
fn runtime_name(runtime: ActorRuntime) -> &'static str {
    if runtime == ActorRuntime::Kilo {
        "kilo"
    } else {
        "opencode"
    }
}

fn transport(runtime: ActorRuntime) -> &'static str {
    if runtime == ActorRuntime::Kilo {
        "kilo_acp_attach"
    } else {
        "opencode_http_v2"
    }
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_managed(
    runtime: ActorRuntime,
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    cwd: &Path,
    base_command: &[String],
    environment: &BTreeMap<String, String>,
) -> std::io::Result<Option<super::ResumePlan<super::resume_failure::ResumeAttempt>>> {
    if !resume_enabled() {
        return Ok(None);
    }
    let Some(mut document) = paths::read(home, group_id, actor_id, runtime)? else {
        return Ok(None);
    };
    if runtime == ActorRuntime::Opencode
        && string(&document, "runtime") == "opencode"
        && string(&document, "transport") == "opencode_acp_attach"
        && string(&document, "workspace_path") == workspace_path(cwd)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "The saved OpenCode session belongs to V1. Choose New session in CCCC to start V2; the V1 receipt and provider history are retained for explicit migration with OpenCode's tools",
        ));
    }
    let change = compare(
        runtime,
        &document,
        (group_id, actor_id),
        cwd,
        base_command,
        environment,
    )?;
    let session_id = string(&document, "provider_session_id");
    let original = document.clone();
    let Some(mut attempt) = super::resume_failure::begin(&mut document, session_id)? else {
        return Ok(None);
    };
    attempt.change = change;
    Ok(Some(super::ResumePlan {
        runtime,
        original,
        updated: document,
        attempt,
    }))
}

pub(super) fn check(
    runtime: ActorRuntime,
    home: &HomeLayout,
    group: &str,
    actor: &str,
    cwd: &Path,
    cmd: &[String],
    env: &BTreeMap<String, String>,
) -> std::io::Result<()> {
    if let Some(doc) = paths::read(home, group, actor, runtime)? {
        compare(runtime, &doc, (group, actor), cwd, cmd, env)?;
    }
    Ok(())
}

fn compare(
    runtime: ActorRuntime,
    doc: &Map<String, Value>,
    member: (&str, &str),
    cwd: &Path,
    cmd: &[String],
    env: &BTreeMap<String, String>,
) -> std::io::Result<Option<Change>> {
    if string(doc, "workspace_path") != workspace_path(cwd) {
        return Err(Conflict::Workspace.into_io());
    }
    if doc.get("v").and_then(Value::as_u64) != Some(MANAGED_RECORD_VERSION)
        || string(doc, "kind") != "runtime_session"
        || string(doc, "transport") != transport(runtime)
        || !string(doc, "provider_thread_id").is_empty()
        || !valid_opencode_session_id(&string(doc, "provider_session_id"))
    {
        return Err(Conflict::Settings.into_io());
    }
    if string(doc, "identity_fingerprint") != identity_fingerprint(runtime, cmd, env) {
        return Err(Conflict::Storage.into_io());
    }
    let parts = adapter::parts(runtime, cwd, cmd, env);
    if runtime == ActorRuntime::Opencode
        && !parts.model.is_empty()
        && !parts
            .model
            .split_once('/')
            .is_some_and(|(p, m)| !p.is_empty() && !m.is_empty())
    {
        return Err(Conflict::Settings.into_io());
    }
    let fingerprint = string(doc, "command_fingerprint");
    let result = adapter::compare(runtime, cmd, doc, &parts, false, |prior| {
        fingerprint == command_fingerprint(prior)
    });
    // Keep the original digests, including for receipts written before the
    // switch was honored. Only a change to this host policy may be ignored.
    if runtime == ActorRuntime::Opencode
        && result
            .as_ref()
            .is_err_and(|e| decision::refused(e) == Some(Conflict::Settings))
        && string(doc, "runtime") == "opencode"
        && string(doc, "group_id") == member.0
        && string(doc, "actor_id") == member.1
        && matches!(
            (
                string(doc, "status").as_str(),
                doc.get("resume_eligible").and_then(Value::as_bool)
            ),
            ("usable", Some(true)) | ("resume_failed", Some(false))
        )
        && let Some(saved) = Parts::from_receipt(doc)
        && saved.settings != parts.settings
        && super::super::codex_voice_analyst::matches_opencode_auto_switch(cmd, |prior| {
            fingerprint == command_fingerprint(prior)
                && saved == adapter::parts(runtime, cwd, prior, env)
        })
    {
        return Ok(None);
    }
    result
}

#[allow(clippy::too_many_arguments)]
pub fn record_managed(
    runtime: ActorRuntime,
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    cwd: &Path,
    base_command: &[String],
    environment: &BTreeMap<String, String>,
    session_id: &str,
    resumed: bool,
) -> std::io::Result<()> {
    if !resume_enabled() {
        return Ok(());
    }
    if !valid_opencode_session_id(session_id) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid OpenCode/Kilo managed session id",
        ));
    }
    let now = utc_now();
    let mut document = Map::from_iter([
        ("v".into(), json!(MANAGED_RECORD_VERSION)),
        ("kind".into(), json!("runtime_session")),
        ("transport".into(), json!(transport(runtime))),
        ("group_id".into(), json!(group_id)),
        ("actor_id".into(), json!(actor_id)),
        ("runtime".into(), json!(runtime_name(runtime))),
        ("workspace_path".into(), json!(workspace_path(cwd))),
        (
            "command_fingerprint".into(),
            json!(command_fingerprint(base_command)),
        ),
        ("model".into(), json!(model_from_command(base_command))),
        (
            "identity_fingerprint".into(),
            json!(identity_fingerprint(runtime, base_command, environment)),
        ),
        ("provider_session_id".into(), json!(session_id)),
        ("provider_thread_id".into(), json!("")),
        ("resume_command_hint".into(), json!("")),
        (
            "captured_from".into(),
            json!(format!(
                "{}_managed_session_{}",
                runtime_name(runtime),
                if resumed { "load" } else { "new" }
            )),
        ),
        ("status".into(), json!("usable")),
        ("resume_eligible".into(), json!(true)),
        ("last_seen_at".into(), json!(now)),
        ("last_resume_attempt_at".into(), json!("")),
        ("last_resume_error".into(), json!("")),
        ("failure_count".into(), json!(0)),
        ("updated_at".into(), json!(utc_now())),
    ]);
    adapter::parts(runtime, cwd, base_command, environment).insert_into(&mut document);
    paths::write_recorded(home, group_id, actor_id, runtime, document)
}

pub(super) fn identity_fingerprint(
    runtime: ActorRuntime,
    command: &[String],
    environment: &BTreeMap<String, String>,
) -> String {
    cccc_core::codex_voice_settings::ResolvedAgentRuntime {
        runtime,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: command.to_vec(),
        environment: environment.clone(),
    }
    .identity_fingerprint()
}

pub(crate) fn valid_opencode_session_id(value: &str) -> bool {
    value.len() <= 128
        && value.starts_with("ses")
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::GroupStore;

    const SESSION_ID: &str = "ses_f9cf78ed2ffeQvcX7bSyTWKpW6";

    #[test]
    fn managed_receipt_round_trips_an_opencode_session_id() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("OpenCode receipt", "").expect("group");
        let workspace = temp.path().join("workspace");
        std::fs::create_dir(&workspace).expect("workspace");
        let command = vec!["opencode".into(), "--model".into(), "test/model".into()];
        let environment = BTreeMap::from([("XDG_DATA_HOME".into(), "/tmp/opencode-home".into())]);

        record_managed(
            ActorRuntime::Opencode,
            &home,
            &group.group_id,
            "opencode-1",
            &workspace,
            &command,
            &environment,
            SESSION_ID,
            false,
        )
        .expect("record OpenCode session");
        let stored = read(&home, &group.group_id, "opencode-1").expect("receipt");
        assert!(stored.get("runner").is_none());
        assert_eq!(
            prepare_managed(
                ActorRuntime::Opencode,
                &home,
                &group.group_id,
                "opencode-1",
                &workspace,
                &command,
                &environment,
            )
            .expect("prepare OpenCode resume")
            .map(|plan| plan
                .begin(&home, &group.group_id, "opencode-1")
                .expect("begin"))
            .as_ref()
            .map(|attempt| attempt.session_id.as_str()),
            Some(SESSION_ID)
        );
    }

    #[test]
    fn only_the_opencode_auto_switch_can_change_without_changing_the_receipt() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("Policy", "")
            .expect("group");
        let actor = "opencode-1";
        let member = (group.group_id.as_str(), actor);
        let cwd = temp.path();
        let env = BTreeMap::new();
        let args = |words: &[&str]| words.iter().map(|v| v.to_string()).collect::<Vec<_>>();
        let off = args(&["opencode", "--agent", "build", "--model", "test/model"]);
        let on = args(&[
            "opencode",
            "--agent",
            "build",
            "--auto",
            "--model",
            "test/model",
        ]);
        for (prior, next) in [(&on, &off), (&off, &on)] {
            let rt = ActorRuntime::Opencode;
            record_managed(
                rt, &home, member.0, actor, cwd, prior, &env, SESSION_ID, false,
            )
            .expect("save");
            let stored = read(&home, member.0, actor).expect("receipt");
            assert_eq!(
                string(&stored, "command_fingerprint"),
                command_fingerprint(prior)
            );
            for command in [prior, next] {
                check(rt, &home, member.0, actor, cwd, command, &env).expect("preflight");
                let attempt = prepare_managed(rt, &home, member.0, actor, cwd, command, &env)
                    .expect("launch")
                    .expect("resume")
                    .begin(&home, member.0, actor)
                    .expect("begin");
                assert_eq!(attempt.session_id, SESSION_ID);
                assert!(attempt.change.is_none());
            }
            for (from, to) in [("build", "other"), ("test/model", "test/changed")] {
                let mut changed = next.clone();
                *changed
                    .iter_mut()
                    .find(|v| v.as_str() == from)
                    .expect("option") = to.into();
                assert!(compare(rt, &stored, member, cwd, &changed, &env).is_err());
            }
            let changed = BTreeMap::from([("OTHER".to_owned(), "changed".to_owned())]);
            assert!(compare(rt, &stored, member, cwd, next, &changed).is_err());
            for key in [
                "actor_id",
                "group_id",
                "status",
                "resume_eligible",
                "command_fingerprint",
                Parts::KEY,
            ] {
                let mut damaged = stored.clone();
                damaged.remove(key);
                assert!(
                    compare(rt, &damaged, member, cwd, next, &env).is_err(),
                    "{key}"
                );
            }
        }
    }

    #[test]
    fn kilo_receipt_is_scoped_to_its_runtime_and_database() {
        let temp = tempfile::tempdir().expect("isolated home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home layout");
        home.initialize().expect("initialize home");
        let group = GroupStore::new(home.clone())
            .expect("group store")
            .create("Kilo receipt", "")
            .expect("create group");
        let command = vec!["kilo".into()];
        let environment = BTreeMap::from([("KILO_DB".into(), "/tmp/kilo-a.db".into())]);
        record_managed(
            ActorRuntime::Kilo,
            &home,
            &group.group_id,
            "kilo-1",
            temp.path(),
            &command,
            &environment,
            SESSION_ID,
            false,
        )
        .expect("record Kilo receipt");
        let resume = |runtime, environment| {
            prepare_managed(
                runtime,
                &home,
                &group.group_id,
                "kilo-1",
                temp.path(),
                &command,
                environment,
            )
            .and_then(|plan| {
                plan.map(|p| p.begin(&home, &group.group_id, "kilo-1"))
                    .transpose()
            })
        };
        assert_eq!(
            resume(ActorRuntime::Kilo, &environment)
                .expect("prepare Kilo receipt")
                .as_ref()
                .map(|attempt| attempt.session_id.as_str()),
            Some(SESSION_ID)
        );
        assert!(
            resume(ActorRuntime::Opencode, &environment)
                .expect("OpenCode")
                .is_none()
        );
        let changed = BTreeMap::from([("KILO_DB".into(), "/tmp/kilo-b.db".into())]);
        assert!(resume(ActorRuntime::Kilo, &changed).is_err());
    }

    #[test]
    fn rejects_unsafe_or_unrelated_session_ids() {
        assert!(valid_opencode_session_id(SESSION_ID));
        for value in ["", "not-a-session", "ses/../../other", "ses_\nother"] {
            assert!(!valid_opencode_session_id(value), "accepted {value:?}");
        }
        assert!(!valid_opencode_session_id(&format!(
            "ses_{}",
            "a".repeat(129)
        )));
    }
}
