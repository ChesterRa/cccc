//! An empty official ACP session may not exist after restart. Persist the first
//! attempted prompt before writing to the provider, even if admission is lost.
use super::*;
use cccc_contracts::ActorRuntime;
use cccc_core::codex_voice_settings::LaunchParts;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) struct PromptReceipt {
    path: PathBuf,
    legacy_paths: Vec<PathBuf>,
    id_field: &'static str,
    attempted_field: &'static str,
    id: String,
    attempted: AtomicBool,
}

impl PromptReceipt {
    pub(crate) fn actor(path: PathBuf, id: String, resumed: bool) -> Self {
        Self {
            path,
            legacy_paths: Vec::new(),
            id_field: "provider_session_id",
            attempted_field: "attempted",
            id,
            attempted: AtomicBool::new(resumed),
        }
    }
    pub(crate) fn voice(home: &HomeLayout, id: String, resumed: bool) -> Self {
        Self {
            path: home.voice_analyst_state_path(),
            legacy_paths: home.legacy_voice_analyst_state_paths(),
            id_field: "thread_id",
            attempted_field: "materialized",
            id,
            attempted: AtomicBool::new(resumed),
        }
    }
    pub(crate) fn resumable(&self) -> bool {
        self.attempted.load(Ordering::Acquire)
    }
    pub(crate) fn mark_attempted(&self) -> std::io::Result<()> {
        if self.resumable() {
            return Ok(());
        }
        let mut value = match cccc_core::fs::read_json::<Value>(&self.path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut found = None;
                for legacy in &self.legacy_paths {
                    match cccc_core::fs::read_json::<Value>(legacy) {
                        Ok(value) => {
                            found = Some(value);
                            break;
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(err) => return Err(err),
                    }
                }
                found.ok_or(error)?
            }
            Err(error) => return Err(error),
        };
        if value[self.id_field].as_str() != Some(self.id.as_str()) {
            return Err(std::io::Error::other(
                "ACP prompt receipt belongs to a different session",
            ));
        }
        value[self.attempted_field] = json!(true);
        value["updated_at"] = json!(utc_now());
        cccc_core::fs::write_json(&self.path, &value)?;
        self.attempted.store(true, Ordering::Release);
        Ok(())
    }
}

pub(crate) fn receipt_path(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    runtime: ActorRuntime,
) -> std::io::Result<PathBuf> {
    let base = path(home, group, actor)?;
    Ok(base
        .parent()
        .expect("runtime session directory")
        .join(format!(
            "{}-acp",
            super::super::codex_voice_analyst::native_acp_name(runtime)
        ))
        .join(base.file_name().expect("receipt name")))
}

/// The identity a receipt is matched by, and the parts of its fingerprint.
pub(crate) fn launch(
    cwd: &Path,
    command: &[String],
    env: &BTreeMap<String, String>,
) -> (Value, LaunchParts) {
    // Hash launch settings, including provider storage/auth selectors, without
    // separately hashing a model name. The complete command is included.
    let encoded = serde_json::to_vec(&(command, env)).expect("ACP identity serializes");
    (
        json!({"workspace_path":workspace_path(cwd),"launch_fingerprint":format!("{:x}",Sha256::digest(encoded))}),
        LaunchParts::split(env, |env| (command, env)),
    )
}

/// The launcher and precheck compare settings only for a session that
/// received (or might have received) a prompt. Empty ACP sessions expire.
pub(crate) fn read_attempted(path: &Path) -> std::io::Result<Option<(Map<String, Value>, String)>> {
    let Some(doc) = paths::read_file(path)? else {
        return Ok(None);
    };
    if doc.get("v").and_then(Value::as_u64) != Some(1) {
        return Err(super::decision::Conflict::Settings.into_io());
    }
    let attempted = doc
        .get("attempted")
        .and_then(Value::as_bool)
        .ok_or_else(|| std::io::Error::other("Invalid ACP attempt receipt; use New Session"))?;
    let id = doc
        .get("provider_session_id")
        .and_then(Value::as_str)
        .filter(|id| super::super::codex_voice_analyst::valid_native_acp_id(id))
        .ok_or_else(|| std::io::Error::other("Invalid ACP session receipt; use New Session"))?
        .to_owned();
    Ok(attempted.then_some((doc, id)))
}

/// Keep the old launch fingerprint and its split intact for older readers.
pub(crate) fn record(
    path: &Path,
    identity: &Value,
    parts: &LaunchParts,
    id: &str,
    resumed: bool,
    selection: Option<(cccc_contracts::RuntimeMode, &super::decision::Parts)>,
) -> std::io::Result<()> {
    let mut receipt = json!({"v":1,"identity":identity,"launch_parts":parts,"provider_session_id":id,"attempted":resumed,"updated_at":utc_now()});
    if let Some((mode, current)) = selection {
        receipt["model"] = json!(current.model);
        receipt["parts"] = json!(current);
        receipt["runtime_mode"] = json!(mode);
    }
    replaced::write_recorded(path, receipt)
}

pub(crate) fn retire_all(home: &HomeLayout, group: &str, actor: &str) -> std::io::Result<()> {
    for runtime in [
        ActorRuntime::Copilot,
        ActorRuntime::Devin,
        ActorRuntime::Cursor,
        ActorRuntime::Kimi,
        ActorRuntime::Auggie,
        ActorRuntime::Kiro,
        ActorRuntime::Hermes,
        ActorRuntime::Droid,
        ActorRuntime::Qoder,
        ActorRuntime::Vibe,
    ] {
        match std::fs::remove_file(receipt_path(home, group, actor, runtime)?) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn apply_receipt(
        path: &Path,
        cwd: &Path,
        command: &[String],
        env: &BTreeMap<String, String>,
    ) -> std::io::Result<Option<String>> {
        let Some((doc, id)) = read_attempted(path)? else {
            return Ok(None);
        };
        let current = adapter::parts(
            ActorRuntime::Kimi,
            cwd,
            command,
            &adapter::effective(ActorRuntime::Kimi, env, env),
        );
        adapter::controlled(ActorRuntime::Kimi, cwd, command, env, &current, &doc, false)?;
        Ok(Some(id))
    }

    #[test]
    fn a_receipt_saved_before_fingerprints_were_split_still_resumes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("receipt.json");
        // Encoded outside this code, from the format in use before the split.
        const SAVED: &str = "fb75935a406fec78ab5eeb9f2aced8b387ecf5b9e2f0668e59093bc9628600eb";
        let identity =
            json!({"workspace_path":workspace_path(temp.path()),"launch_fingerprint":SAVED});
        // Written as it was then, not through `record`.
        cccc_core::fs::write_json(
            &path,
            &json!({"v":1,"identity":identity,"provider_session_id":"acp-saved","attempted":true,"updated_at":"2026-01-01T00:00:00Z"}),
        )
        .expect("saved receipt");
        let environment = [
            ("CCCC_CLI", "/probe/cccc"),
            ("HOME", "/probe/home"),
            ("PATH", "/probe/bin:/usr/bin"),
            ("PI_CODING_AGENT_DIR", "/probe/pi"),
            ("PROBE_SETTING", "same"),
            ("USERPROFILE", "/probe/profile"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
        let (current, parts) = launch(
            temp.path(),
            &["agent".to_owned(), "--acp".to_owned()],
            &environment,
        );
        let resumes = || {
            apply_receipt(
                &path,
                temp.path(),
                &["agent".into(), "--acp".into()],
                &environment,
            )
            .expect("prepare")
        };
        assert_eq!(resumes().as_deref(), Some("acp-saved"));

        // The parts go beside the identity, which keeps its fields and its version.
        record(&path, &current, &parts, "acp-saved", true, None).expect("record");
        let stored: Value = cccc_core::fs::read_json(&path).expect("stored receipt");
        assert_eq!(stored["v"], 1);
        assert_eq!(stored["identity"], identity);
        assert_eq!(stored["launch_parts"], json!(parts));
        assert_eq!(stored["launch_parts"]["v"], 1);
        assert_eq!(resumes().as_deref(), Some("acp-saved"));
    }

    #[test]
    fn a_launch_whose_path_alone_changed_loads_the_saved_session() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("receipt.json");
        let command = ["agent".to_owned(), "--acp".to_owned()];
        let environment = |changes: &[(&str, &str)]| {
            let mut environment: BTreeMap<String, String> = [
                ("CCCC_CLI", "/probe/cccc"),
                ("HOME", "/probe/home"),
                ("PATH", "/probe/bin:/usr/bin"),
                ("PROBE_SETTING", "same"),
            ]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
            for (key, value) in changes {
                environment.insert((*key).to_owned(), (*value).to_owned());
            }
            environment
        };
        let (saved, parts) = launch(temp.path(), &command, &environment(&[]));
        let env = environment(&[]);
        let current = adapter::parts(
            ActorRuntime::Kimi,
            temp.path(),
            &command,
            &adapter::effective(ActorRuntime::Kimi, &env, &env),
        );
        record(
            &path,
            &saved,
            &parts,
            "acp-saved",
            true,
            Some((cccc_contracts::RuntimeMode::Acp, &current)),
        )
        .expect("record");
        let resumes = |cwd: &Path, changes: &[(&str, &str)]| {
            apply_receipt(&path, cwd, &command, &environment(changes))
        };
        let new_path = [("PATH", "/other/bin:/usr/bin")];
        for edits in [&[][..], &new_path[..], &[("CCCC_CLI", "/moved/cccc")]] {
            assert_eq!(
                resumes(temp.path(), edits).expect("compatible").as_deref(),
                Some("acp-saved")
            );
        }
        let error = resumes(temp.path(), &[new_path[0], ("PROBE_SETTING", "changed")])
            .expect_err("changed");
        assert_eq!(
            decision::refused(&error),
            Some(decision::Conflict::Settings)
        );
        let elsewhere = tempfile::tempdir().expect("other directory");
        assert_eq!(
            decision::refused(&resumes(elsewhere.path(), &new_path).expect_err("workspace")),
            Some(decision::Conflict::Workspace)
        );
    }

    #[test]
    fn voice_receipt_reads_legacy_writes_durable_and_preserves_old_file() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("home");
        let runtime = temp.path().join("runtime");
        let home = HomeLayout::from_path(&root)
            .expect("home")
            .with_runtime_dir(&runtime)
            .expect("runtime dir");
        let legacy = home.daemon_dir().join("codex_voice_analyst.json");
        let durable = home.voice_analyst_state_path();
        assert!(!durable.starts_with(&runtime));
        cccc_core::fs::write_json(
            &legacy,
            &json!({"thread_id": "voice-1", "materialized": false}),
        )
        .expect("write legacy");

        let receipt = PromptReceipt::voice(&home, "voice-1".into(), false);
        receipt.mark_attempted().expect("mark attempted");

        let updated: Value = cccc_core::fs::read_json(&durable).expect("read durable");
        assert_eq!(updated["thread_id"], "voice-1");
        assert_eq!(updated["materialized"], true);

        let old: Value = cccc_core::fs::read_json(&legacy).expect("legacy must remain");
        assert_eq!(old["materialized"], false);
    }
}
