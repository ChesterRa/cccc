//! A Claude transcript can survive its background job. A bare resume of such
//! a transcript uses the user's defaults, even when the ID and model match.
use super::{
    MAX_STATE_BYTES, command::PreparedClaude, resume_failure::Rejection, transcript_path,
    valid_short_id,
};
use serde_json::Value;
use std::{fs, io, path::Path};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Restore {
    Empty,
    Existing,
    Rebuild,
}

fn unverified() -> io::Error {
    Rejection::UnverifiedBinding.error()
}

fn values<'a>(args: &'a [String], flag: &'a str) -> impl Iterator<Item = &'a str> {
    args.iter().enumerate().filter_map(move |(i, arg)| {
        if arg == flag {
            args.get(i + 1).map(String::as_str)
        } else {
            arg.strip_prefix(flag)?.strip_prefix('=')
        }
    })
}

// Only the CCCC-owned inline server is relevant here. User MCP servers and
// the per-launch member instance ID need not be the same after a restart.
fn server(args: &[String]) -> Option<Value> {
    let mut servers = values(args, "--mcp-config").filter_map(|arg| {
        let mut document: Value = serde_json::from_str(arg).ok()?;
        Some(document.pointer_mut("/mcpServers/cccc")?.take())
    });
    let server = servers.next()?;
    servers.next().is_none().then_some(server)
}

fn respawn_flags(state: &Value) -> io::Result<Vec<String>> {
    serde_json::from_value(state["respawnFlags"].clone()).map_err(|_| unverified())
}

/// The one model the launch sets, if any.
fn requested_model(prepared: &PreparedClaude) -> io::Result<Option<&str>> {
    let mut models = values(&prepared.arguments, "--model");
    let model = models.next();
    if model.is_some_and(str::is_empty) || models.next().is_some() {
        return Err(unverified());
    }
    Ok(model)
}

pub(super) fn verify(prepared: &PreparedClaude, state: &Value) -> io::Result<()> {
    let saved = respawn_flags(state)?;
    if let Some(model) = requested_model(prepared)?
        && !values(&saved, "--model").eq([model])
    {
        return Err(unverified());
    }
    let current = server(&prepared.arguments).ok_or_else(unverified)?;
    verify_binding(&saved, &prepared.settings_path, &current, false)
}

/// `moved` accepts a CCCC tool that names another CCCC executable, bound to
/// the same home, Group and member.
fn verify_binding(
    saved: &[String],
    settings: &Path,
    current: &Value,
    moved: bool,
) -> io::Result<()> {
    let settings = settings.to_str().ok_or_else(unverified)?;
    if !values(saved, "--settings").eq([settings]) {
        return Err(unverified());
    }
    let original = server(saved).ok_or_else(unverified)?;
    if original["args"] != current["args"]
        || (!moved && original["command"] != current["command"])
        || ["CCCC_HOME", "CCCC_GROUP_ID", "CCCC_ACTOR_ID"]
            .iter()
            .any(|key| {
                !current["env"][*key].is_string() || original["env"][*key] != current["env"][*key]
            })
    {
        return Err(unverified());
    }
    Ok(())
}

fn without_worktree(state: &Value) -> bool {
    state.as_object().is_some_and(|o| {
        !o.keys()
            .any(|k| k.to_ascii_lowercase().contains("worktree"))
    }) && state["respawnFlags"].as_array().is_some_and(|flags| {
        flags.iter().all(|arg| {
            arg.as_str()
                .is_some_and(|s| !s.starts_with("--worktree") && !s.starts_with("-w"))
        })
    })
}

fn safe_to_remove(state: &Value, id: &str) -> io::Result<String> {
    let short = state["daemonShort"]
        .as_str()
        .filter(|s| valid_short_id(s))
        .ok_or_else(unverified)?;

    if state["sessionId"] != id
        || state["state"] != "stopped"
        || !state["pid"].is_null()
        || !without_worktree(state)
        || !(state["children"].is_null() || state["children"].as_array().is_some_and(Vec::is_empty))
    {
        return Err(unverified());
    }
    Ok(short.to_owned())
}

fn require_history(config: &Path, id: &str) -> io::Result<()> {
    let file =
        transcript_path::find(config, id)?.ok_or_else(|| Rejection::MissingHistory.error())?;
    let info = fs::symlink_metadata(file)?;
    if !info.is_file() || info.len() == 0 {
        return Err(Rejection::MissingHistory.error());
    }
    Ok(())
}

/// What a resume may replace in a stopped job's saved launch options.
pub(in crate::ops) struct Rebuild<'a> {
    /// The models the job may have been saved with: the conversation's, and
    /// any an unfinished attempt rebuilt it with.
    pub models: &'a [String],
    /// The CCCC executable moved since the conversation was saved.
    pub cccc_moved: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Rebuilt {
    /// Resume the session: its job verifies, or none is left to verify.
    Resume,
    /// The job holds an empty session, which has no transcript to relaunch.
    Empty,
}

fn requires_rebuild(
    prepared: &PreparedClaude,
    state: &Value,
    rebuild: &Rebuild<'_>,
) -> io::Result<bool> {
    // A retry may find a fully rebuilt job from the preceding attempt.
    if verify(prepared, state).is_ok() {
        return Ok(false);
    }
    // Only the model and the CCCC executable may differ. A preceding launch
    // can have rebuilt the job but failed before writing its receipt, so a
    // model it applied is accepted with the same settings and MCP binding.
    let saved = respawn_flags(state)?;
    requested_model(prepared)?;
    let mut models = values(&saved, "--model");
    let model = models.next().unwrap_or_default();
    if models.next().is_some() || !rebuild.models.iter().any(|known| known == model) {
        return Err(unverified());
    }
    let current = server(&prepared.arguments).ok_or_else(unverified)?;
    verify_binding(
        &saved,
        &prepared.settings_path,
        &current,
        rebuild.cccc_moved,
    )?;
    Ok(true)
}

/// Remove a stopped job whose saved options this resume replaces, so the
/// launch relaunches its session with the current ones. Only a job that
/// differs in the model or the CCCC executable qualifies.
pub(super) async fn rebuild(
    prepared: &PreparedClaude,
    cwd: &Path,
    id: &str,
    rebuild: &Rebuild<'_>,
) -> io::Result<Rebuilt> {
    let config = &prepared.config_dir;
    let Some(state) = saved_state(config, id)? else {
        require_history(config, id)?;
        return Ok(Rebuilt::Resume);
    };
    if !requires_rebuild(prepared, &state, rebuild)? {
        return Ok(Rebuilt::Resume);
    }
    if known_empty(config, id, &state)? {
        return Ok(Rebuilt::Empty);
    }
    require_history(config, id)?;
    let short = safe_to_remove(&state, id)?;
    if state["cwd"]
        .as_str()
        .and_then(|p| fs::canonicalize(p).ok())
        .as_deref()
        != Some(cwd)
    {
        return Err(unverified());
    }
    if super::find_live_job(config, id).await?.is_some()
        || saved_state(config, id)?.as_ref() != Some(&state)
    {
        return Err(unverified());
    }
    let mut command = super::command::process_command(
        &prepared.executable,
        &["rm".to_owned(), short],
        &prepared.launch_environment,
    )?;
    command
        .current_dir(cwd)
        .env_clear()
        .envs(&prepared.launch_environment)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let status = tokio::time::timeout(super::LAUNCH_TIMEOUT, command.status())
        .await
        .map_err(|_| unverified())??;
    if !status.success() || saved_state(config, id)?.is_some() {
        return Err(unverified());
    }
    require_history(config, id)?;
    Ok(Rebuilt::Resume)
}

/// Inspect the saved options before the launcher can replace them. A failure
/// to establish absence must not turn into permission to rebuild the job.
fn saved_state(config: &Path, id: &str) -> io::Result<Option<Value>> {
    let jobs = match fs::read_dir(config.join("jobs")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut matched = None;
    let mut uncertain = false;
    for entry in jobs {
        let entry = entry?;
        let short = entry.file_name();
        let Some(short) = short.to_str().filter(|name| valid_short_id(name)) else {
            continue;
        };
        let path = entry.path().join("state.json");
        if !entry.file_type()?.is_dir() {
            uncertain = true;
            continue;
        }
        let state = match read_state(&path) {
            Ok(state) if state["sessionId"].is_string() => state,
            // An unrelated job can be between mkdir and its first write.
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            _ => {
                uncertain = true;
                continue;
            }
        };
        if state["sessionId"] == id {
            if matched.is_some() || state["daemonShort"] != short {
                return Err(unverified());
            }
            matched = Some(state);
        }
    }
    if matched.is_none() && uncertain {
        return Err(unverified());
    }
    Ok(matched)
}

pub(super) fn read_state(path: &Path) -> io::Result<Value> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.len() > MAX_STATE_BYTES {
        return Err(unverified());
    }
    serde_json::from_slice(&fs::read(path)?).map_err(|_| unverified())
}

fn update_stamp(job: &PreparedClaude, state: &Value) -> io::Result<()> {
    use cccc_contracts::group_terminal::{CHET_INSTANCE_ENV, MEMBER_INSTANCE_ENV};
    let old = server(&respawn_flags(state)?).ok_or_else(unverified)?;
    let new = server(&job.arguments).ok_or_else(unverified)?;
    let slot = cccc_core::home::CLAUDE_RESUME_ENV;
    for key in [CHET_INSTANCE_ENV, MEMBER_INSTANCE_ENV] {
        if let (Some(a), Some(b)) = (old["env"][key].as_str(), new["env"][key].as_str()) {
            let path = &job.settings_path;
            let mut settings: Value = cccc_core::fs::read_json(path)?;
            let Some(Value::Object(env)) = settings.get_mut("env") else {
                return Err(unverified());
            };
            env.insert(slot.into(), format!("{key}:{a}:{b}").into());
            return cccc_core::fs::write_secret_json(path, &settings);
        }
    }
    Ok(())
}

pub(super) fn setup(job: &PreparedClaude, cwd: &Path, id: &str, cold: bool) -> io::Result<Restore> {
    let config = &job.config_dir;
    if let Some(state) = saved_state(config, id)? {
        let saved_cwd = state["cwd"].as_str().ok_or_else(unverified)?;
        if fs::canonicalize(saved_cwd).map_err(|_| unverified())?
            != cwd.canonicalize().map_err(|_| unverified())?
        {
            return Err(unverified());
        }
        verify(job, &state)?;
        if cold && update_stamp(job, &state).is_err() {
            cccc_runtime::diagnostic(format_args!("Could not refresh Claude's terminal stamp"));
        }
        return Ok(if known_empty(config, id, &state)? {
            Restore::Empty
        } else {
            Restore::Existing
        });
    }
    require_history(config, id)?;
    Ok(Restore::Rebuild)
}

pub(super) fn known_empty(config: &Path, id: &str, state: &Value) -> io::Result<bool> {
    // A zero counter is normal before the first turn. A transcript can
    // precede linkScanPath, for example while a provider request retries.
    Ok(state["sessionId"] == id
        && state["intent"].as_str() == Some("")
        && state["linkScanOffset"].as_u64() == Some(0)
        && state["linkScanPath"].is_null()
        && state.get("output") == Some(&Value::Null)
        && (state["tokens"].is_null() || state["tokens"].as_f64() == Some(0.0))
        && transcript_path::find(config, id)?.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tools(group: &str, actor: &str, generation: &str) -> String {
        json!({"mcpServers":{"cccc":{"command":"cccc","args":["mcp"],"env":{
            "CCCC_HOME":"test-home", "CCCC_GROUP_ID":group, "CCCC_ACTOR_ID":actor,
            "CCCC_ACTOR_INSTANCE":generation
        }}}})
        .to_string()
    }

    #[test]
    fn an_empty_job_directory_does_not_hide_a_missing_job_but_corrupt_state_does() {
        let temp = tempfile::tempdir().expect("test store");
        let path = temp.path().join("jobs/abcdabcd");
        fs::create_dir_all(&path).expect("job being created");
        assert!(
            saved_state(temp.path(), "target")
                .expect("no state yet")
                .is_none()
        );
        fs::write(path.join("state.json"), b"{").expect("corrupt record");
        assert!(saved_state(temp.path(), "target").is_err());
    }

    #[test]
    fn only_a_verified_cold_resume_refreshes_the_terminal_stamp() {
        use cccc_contracts::group_terminal::{CHET_INSTANCE_ENV, MEMBER_INSTANCE_ENV};
        use cccc_core::home::CLAUDE_RESUME_ENV;
        let temp = tempfile::tempdir().expect("config");
        let cwd = temp.path();
        let folder = cwd.join("jobs/abcdabcd");
        fs::create_dir_all(&folder).expect("job");
        let settings = cwd.join("private.json");
        let id = "test";
        for (key, group, actor) in [
            (CHET_INSTANCE_ENV, "", "user"),
            (MEMBER_INSTANCE_ENV, "group", "member"),
        ] {
            let entry =
                |stamp: &str| tools(group, actor, stamp).replace("CCCC_ACTOR_INSTANCE", key);
            let next = "2123456789abcdef0123456789abcdef";
            let prepared = PreparedClaude {
                executable: "claude".into(),
                arguments: vec!["--mcp-config".into(), entry(next)],
                launch_environment: Default::default(),
                config_dir: cwd.into(),
                settings_path: settings.clone(),
                private_values: Vec::new(),
            };
            let mut job = json!({
                "state":"stopped","sessionId":id,"daemonShort":"abcdabcd","cwd":cwd,
                "respawnFlags":["--settings",settings,"--mcp-config",entry("initial")]
            });
            let original = json!({"env":{"OTHER":"preserved"},"model":"sonnet"});
            cccc_core::fs::write_secret_json(&settings, &original).expect("settings");
            let stored = || cccc_core::fs::read_json::<Value>(&settings).expect("saved");
            let check = |state: &Value, cold| {
                cccc_core::fs::write_secret_json(&folder.join("state.json"), state).expect("state");
                setup(&prepared, cwd, id, cold)
            };
            job["respawnFlags"][1] = json!("another-settings-file");
            assert!(check(&job, true).is_err());
            job["respawnFlags"][1] = json!(settings);
            assert!(matches!(check(&job, false), Ok(Restore::Existing)));
            assert_eq!(stored(), original);
            job["pid"] = json!(47);
            job["state"] = json!("working");
            fs::remove_file(&settings).expect("simulate unavailable settings");
            assert!(matches!(check(&job, true), Ok(Restore::Existing)));
            cccc_core::fs::write_secret_json(&settings, &json!({"model":"sonnet"}))
                .expect("no env");
            assert!(matches!(check(&job, true), Ok(Restore::Existing)));
            assert_eq!(stored(), json!({"model":"sonnet"}));
            cccc_core::fs::write_secret_json(&settings, &original).expect("restored settings");
            assert!(matches!(check(&job, true), Ok(Restore::Existing)));
            let mut expected = original;
            expected["env"][CLAUDE_RESUME_ENV] = json!(format!("{key}:initial:{next}"));
            assert_eq!(stored(), expected);
        }
    }

    #[test]
    fn removal_requires_positive_stopped_evidence_and_no_worktree() {
        let state = json!({"state":"stopped","sessionId":"session","daemonShort":"fedcba98","children":[],"respawnFlags":["--model","old"]});
        assert!(safe_to_remove(&state, "session").is_ok());
        let mut stopped = state.clone();
        stopped["children"] = Value::Null;
        assert!(safe_to_remove(&stopped, "session").is_ok());
        assert!(safe_to_remove(&state, "other").is_err());
        for (key, value) in [
            ("state", json!("idle")),
            ("state", Value::Null),
            ("pid", json!(9)),
            ("daemonShort", json!("../bad")),
            ("worktreeBranch", json!("work")),
            ("worktreePath", json!("/work")),
            ("children", json!(["job"])),
            ("children", json!("unknown")),
            ("respawnFlags", json!(["--worktree=work"])),
        ] {
            let mut changed = state.clone();
            changed[key] = value;
            assert!(safe_to_remove(&changed, "session").is_err(), "{key}");
        }
    }

    #[test]
    fn a_rebuild_replaces_only_a_known_model_and_a_moved_cccc_with_the_same_binding() {
        let mut prepared = PreparedClaude {
            executable: "claude".into(),
            arguments: vec![
                "--model=c".into(),
                "--mcp-config".into(),
                tools("g", "a", "next"),
            ],
            launch_environment: Default::default(),
            config_dir: "test".into(),
            settings_path: "private".into(),
            private_values: Vec::new(),
        };
        let mut state = json!({"respawnFlags":[
            "--settings","private","--mcp-config",tools("g","a","old"),"--model","b"
        ]});
        fn rebuild(models: &[String]) -> Rebuild<'_> {
            Rebuild {
                models,
                cccc_moved: false,
            }
        }
        let saved = ["a".to_owned()];
        let attempted = ["a".to_owned(), "b".to_owned()];
        // A job with a model this conversation never had is not ours to replace.
        assert!(requires_rebuild(&prepared, &state, &rebuild(&saved)).is_err());
        for target in ["c", "a", "b"] {
            prepared.arguments[0] = format!("--model={target}");
            assert_eq!(
                requires_rebuild(&prepared, &state, &rebuild(&attempted))
                    .expect("a model an earlier attempt applied"),
                target != "b"
            );
        }
        // Another member's tool never qualifies.
        let mut other = state.clone();
        other["respawnFlags"][3] = json!(tools("g", "other", "old"));
        assert!(requires_rebuild(&prepared, &other, &rebuild(&attempted)).is_err());

        // A tool naming another CCCC executable qualifies only after CCCC moved.
        prepared.arguments[0] = "--model=b".into();
        let moved =
            tools("g", "a", "old").replace(r#""command":"cccc""#, r#""command":"/old/cccc""#);
        state["respawnFlags"][3] = json!(moved);
        assert!(requires_rebuild(&prepared, &state, &rebuild(&attempted)).is_err());
        let cccc_moved = Rebuild {
            models: &attempted,
            cccc_moved: true,
        };
        assert!(requires_rebuild(&prepared, &state, &cccc_moved).expect("moved CCCC"));
    }

    #[test]
    fn matching_name_alone_does_not_bind_settings_tools_or_model() {
        let prepared = PreparedClaude {
            executable: "claude".into(),
            arguments: vec![
                "--model=sonnet".into(),
                "--settings".into(),
                "private".into(),
                "--mcp-config".into(),
                tools("g", "a", "new"),
            ],
            launch_environment: Default::default(),
            config_dir: "test".into(),
            settings_path: "private".into(),
            private_values: Vec::new(),
        };
        let mut state = json!({"name":"cccc-actor-test","respawnFlags":[
            "--settings","private","--mcp-config",tools("g","a","old"),"--model","sonnet"
        ]});
        verify(&prepared, &state).expect("same binding, previous instance");
        for (index, other) in [
            (1, "other".to_owned()),
            (3, tools("g", "other", "old")),
            (3, tools("other", "a", "old")),
            (5, "opus".to_owned()),
        ] {
            let mut different = state.clone();
            different["respawnFlags"][index] = json!(other);
            assert!(verify(&prepared, &different).is_err());
        }
        state["respawnFlags"] = json!(["--name", "cccc-actor-test"]);
        assert!(verify(&prepared, &state).is_err());
    }
}
