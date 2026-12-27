//! Pi RPC recovery uses the existing Actor receipt and provider-owned JSONL.
use super::*;
use cccc_core::codex_voice_settings::LaunchParts;
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read};

pub(crate) struct Resume {
    pub(crate) id: String,
    pub(crate) file: Option<PathBuf>,
    pub(crate) attempted: bool,
}

/// Keep the normal write-before-send rule. Only an unused Actor session
/// whose proposed JSONL is absent both times can return to its empty state.
pub(crate) struct FirstPrompt(Value);

impl FirstPrompt {
    pub(crate) fn mark(receipt: &super::native_acp::PromptReceipt) -> io::Result<Option<Self>> {
        Ok(receipt.record_attempt()?.map(Self).filter(Self::empty))
    }

    fn empty(&self) -> bool {
        let Some(path) = self.0["session_file"].as_str().map(Path::new) else {
            return false;
        };
        path.parent().is_some_and(Path::is_dir)
            && path
                .symlink_metadata()
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    }

    pub(crate) fn refused(self, receipt: &super::native_acp::PromptReceipt) -> io::Result<bool> {
        if !self.empty() {
            return Ok(false);
        }
        receipt.undo_pi_attempt(self.0)
    }
}

/// The identity a receipt is matched by, and the parts of its fingerprint
/// taken from the same reading of the provider environment.
pub(crate) fn launch(
    cwd: &Path,
    command: &[String],
    env: &BTreeMap<String, String>,
) -> io::Result<(Value, Option<LaunchParts>)> {
    let (fingerprint, parts) = cccc_core::codex_voice_settings::ResolvedAgentRuntime {
        runtime: cccc_contracts::ActorRuntime::Pi,
        runtime_mode: cccc_contracts::RuntimeMode::Default,
        command: command.to_vec(),
        environment: env.clone(),
    }
    .launch_identity_at(cwd)?;
    Ok((
        json!({"workspace_path":workspace_path(cwd),"launch_fingerprint":fingerprint}),
        parts,
    ))
}

pub(crate) fn receipt_path(home: &HomeLayout, group: &str, actor: &str) -> io::Result<PathBuf> {
    path(home, group, actor)
}

pub(crate) fn session_directory(receipt: &Path, actor: &str) -> PathBuf {
    receipt
        .parent()
        .expect("receipt directory")
        .join("pi")
        .join(actor)
        .join("sessions")
}

/// Before its first prompt Pi can report a session ID and a proposed
/// filename without having written any history. Only discard that empty
/// placeholder. An existing file or an uncertain read still needs checking.
pub(crate) fn launch_slot(home: &HomeLayout, group: &str, actor: &str) -> io::Result<paths::Slot> {
    let mut slot = paths::slot(home, group, actor, cccc_contracts::ActorRuntime::Pi, None)?;
    if let Some(doc) = &slot.document
        && doc.get("attempted").and_then(Value::as_bool) == Some(false)
        && let Ok(sessions) =
            session_directory(&receipt_path(home, group, actor)?, actor).canonicalize()
        && let Ok(Some(empty)) = from_value(&Value::Object(doc.clone()), &sessions)
        && empty.file.is_none()
    {
        slot.document = None;
    }
    Ok(slot)
}

pub(crate) fn from_value(value: &Value, sessions: &Path) -> io::Result<Option<Resume>> {
    if value["v"] != MANAGED_RECORD_VERSION
        || value["runtime"] != "pi"
        || value["transport"] != "pi_rpc"
    {
        return Err(super::decision::Conflict::Settings.into_io());
    }
    let id = value["provider_session_id"]
        .as_str()
        .filter(|id| uuid::Uuid::parse_str(id).is_ok())
        .ok_or_else(|| {
            io::Error::other("Pi session receipt has an invalid identity; use New Session")
        })?;
    let attempted = value["attempted"]
        .as_bool()
        .ok_or_else(|| io::Error::other("Pi attempt receipt is invalid; use New Session"))?;
    let file = value["session_file"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("Pi session receipt is incomplete; use New Session"))?;
    validate_path(&file, sessions)?;
    let exists = file.try_exists()?;
    if exists {
        validate_file(&file, id)?;
    } else if attempted {
        return Err(io::Error::other(
            "The attempted Pi session is missing; use New Session",
        ));
    }
    Ok(Some(Resume {
        id: id.into(),
        file: exists.then_some(file),
        attempted,
    }))
}

pub(crate) fn locate(sessions: &Path, id: &str) -> io::Result<PathBuf> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Err(io::Error::other(
            "Pi resume identity is invalid; use New Session",
        ));
    }
    let suffix = format!("_{id}.jsonl");
    let mut found = None;
    for item in std::fs::read_dir(sessions)? {
        let path = item?.path();
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(&suffix))
        {
            if found.is_some() {
                return Err(io::Error::other(
                    "Pi resume identity is ambiguous; use New Session",
                ));
            }
            validate_file(&path, id)?;
            found = Some(path);
        }
    }
    found.ok_or_else(|| io::Error::other("The attempted Pi session is missing; use New Session"))
}

pub(crate) fn validate_path(file: &Path, sessions: &Path) -> io::Result<()> {
    if !file.is_absolute()
        || file.parent() != Some(sessions)
        || file.extension().is_none_or(|ext| ext != "jsonl")
    {
        return Err(io::Error::other(
            "Pi returned a session path outside its owned history",
        ));
    }
    Ok(())
}

fn validate_file(file: &Path, id: &str) -> io::Result<()> {
    let file = std::fs::File::open(file)?;
    let mut bytes = Vec::new();
    let mut reader = std::io::BufReader::new(file).take(64 * 1024);
    // Only the bounded provider header is needed; history is neither rewritten nor scanned.
    reader.read_until(b'\n', &mut bytes)?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| io::Error::other("Pi session header is invalid; use New Session"))?;
    if value["type"] != "session" || value["id"] != id {
        return Err(io::Error::other(
            "Pi session header changed identity; use New Session",
        ));
    }
    Ok(())
}

pub(crate) fn document(
    identity: &Value,
    parts: Option<&LaunchParts>,
    id: &str,
    file: &Path,
    attempted: bool,
    model: &str,
) -> Map<String, Value> {
    let Value::Object(document) = json!({"v":MANAGED_RECORD_VERSION,"model":model,"kind":"runtime_session","runtime":"pi","transport":"pi_rpc","identity":identity,"launch_parts":parts,"workspace_path":identity["workspace_path"],"provider_session_id":id,"provider_thread_id":id,"session_file":file,"attempted":attempted,"status":"usable","resume_eligible":true,"updated_at":utc_now()})
    else {
        unreachable!()
    };
    document
}

#[cfg(test)]
pub(crate) fn record(
    path: &Path,
    identity: &Value,
    parts: Option<&LaunchParts>,
    id: &str,
    file: &Path,
    attempted: bool,
    model: &str,
) -> io::Result<()> {
    replaced::write_recorded(
        path,
        Value::Object(document(identity, parts, id, file, attempted, model)),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::ActorRuntime::Pi;

    fn settings(cwd: &Path, command: &[String], env: &BTreeMap<String, String>) -> decision::Parts {
        adapter::parts(Pi, cwd, command, &adapter::effective(Pi, env, env))
    }
    fn check(
        path: &Path,
        cwd: &Path,
        command: &[String],
        env: &BTreeMap<String, String>,
        sessions: &Path,
    ) -> io::Result<Option<String>> {
        let Some(doc) = paths::read_file(path)? else {
            return Ok(None);
        };
        adapter::controlled(
            Pi,
            cwd,
            command,
            env,
            &settings(cwd, command, env),
            &doc,
            false,
        )?;
        Ok(from_value(&Value::Object(doc), sessions)?.map(|v| v.id))
    }

    #[test]
    fn pi_recovery_identity_fences_inherited_provider_homes() {
        const PROBE_ROOT: &str = "CCCC_TEST_PI_IDENTITY_ROOT";
        if let Some(root) = std::env::var_os(PROBE_ROOT).map(PathBuf::from) {
            let environment: BTreeMap<String, String> =
                cccc_core::fs::read_json(&root.join("environment.json"))
                    .expect("isolated Actor environment");
            let command = vec!["pi".into()];
            let (current, parts) = launch(&root.join("workspace"), &command, &environment)
                .expect("Pi launch identity");
            let voice = cccc_core::codex_voice_settings::ResolvedAgentRuntime {
                runtime: cccc_contracts::ActorRuntime::Pi,
                runtime_mode: cccc_contracts::RuntimeMode::Default,
                command: command.clone(),
                environment: environment.clone(),
            }
            .identity_fingerprint();
            let workspace = root.join("workspace");
            let selected = settings(&workspace, &command, &environment);
            let (resumed, conflict) = match check(
                &root.join("receipt.json"),
                &workspace,
                &command,
                &environment,
                &root.join("sessions"),
            ) {
                Ok(id) => (id, None),
                Err(error) => (
                    None,
                    Some(
                        decision::refused(&error)
                            .expect("recognised conflict")
                            .reason(),
                    ),
                ),
            };
            cccc_core::fs::write_json(
                &root.join("result.json"),
                &json!({"identity":current,"parts":parts,"voice_fingerprint":voice,"resumed_session_id":resumed,"current":selected,"conflict":conflict}),
            )
            .expect("isolated identity result");
            return;
        }

        let temp = tempfile::tempdir().expect("isolated provider roots");
        let executable = std::env::current_exe().expect("test executable");
        let probe = |root: &Path,
                     inherited: &BTreeMap<String, String>,
                     explicit: &BTreeMap<String, String>| {
            std::fs::create_dir_all(root.join("workspace")).expect("isolated workspace");
            std::fs::create_dir_all(root.join("sessions")).expect("isolated history");
            cccc_core::fs::write_json(&root.join("environment.json"), explicit)
                .expect("isolated launch environment");
            let output = std::process::Command::new(&executable)
                .args([
                    "--exact",
                    "ops::runtime_session::pi::tests::pi_recovery_identity_fences_inherited_provider_homes",
                    "--nocapture",
                ])
                .env(PROBE_ROOT, root)
                .env("CCCC_RUNTIME_RESUME", "1")
                .env_remove("PI_CODING_AGENT_DIR")
                .env_remove("HOME")
                .env_remove("USERPROFILE")
                .envs(inherited)
                .output()
                .expect("isolated inherited-environment probe");
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            cccc_core::fs::read_json::<Value>(&root.join("result.json"))
                .expect("read isolated identity result")
        };
        for selector in ["PI_CODING_AGENT_DIR", "HOME", "USERPROFILE"] {
            let mut inherited = BTreeMap::from([
                (
                    "HOME".into(),
                    temp.path().join("home-a").to_string_lossy().into_owned(),
                ),
                (
                    "USERPROFILE".into(),
                    temp.path().join("profile-a").to_string_lossy().into_owned(),
                ),
            ]);
            inherited.insert(
                selector.into(),
                temp.path()
                    .join("provider-a")
                    .to_string_lossy()
                    .into_owned(),
            );
            let mut changed = inherited.clone();
            changed.insert(
                selector.into(),
                temp.path()
                    .join("provider-b")
                    .to_string_lossy()
                    .into_owned(),
            );
            for explicit_override in [false, true] {
                let root = temp.path().join(format!("{selector}-{explicit_override}"));
                let explicit = if explicit_override {
                    BTreeMap::from([(selector.into(), inherited[selector].clone())])
                } else {
                    BTreeMap::new()
                };
                let before = probe(&root, &inherited, &explicit);
                let id = uuid::Uuid::new_v4().to_string();
                let file = root.join("sessions").join("session.jsonl");
                std::fs::write(&file, format!("{}\n", json!({"type":"session","id":id})))
                    .expect("provider-owned session header");
                let receipt = root.join("receipt.json");
                record(&receipt, &before["identity"], None, &id, &file, true, "")
                    .expect("persist valid Actor receipt");
                let mut doc: Value = cccc_core::fs::read_json(&receipt).expect("stored receipt");
                doc[decision::Parts::KEY] = before["current"].clone();
                cccc_core::fs::write_json(&receipt, &doc).expect("record settings");
                let receipt_bytes = std::fs::read(&receipt).expect("original receipt");
                let history_bytes = std::fs::read(&file).expect("original history");
                assert_eq!(
                    probe(&root, &inherited, &explicit)["resumed_session_id"],
                    json!(id),
                    "matching inherited identity must retain its session"
                );
                let after = probe(&root, &changed, &explicit);
                if explicit_override {
                    assert_eq!(
                        after["resumed_session_id"],
                        json!(id),
                        "explicit {selector} must override the inherited change"
                    );
                } else {
                    assert!(
                        after["resumed_session_id"].is_null(),
                        "a changed inherited {selector} must not resume another provider identity"
                    );
                    assert_eq!(after["conflict"], "resume_storage");
                    // No launch value holds the inherited selector: of the parts,
                    // only the rest can show that it changed.
                    assert!(before["parts"]["rest"].is_string());
                    assert_ne!(before["parts"]["rest"], after["parts"]["rest"]);
                    for part in ["path", "cccc_cli"] {
                        assert_eq!(before["parts"][part], after["parts"][part]);
                    }
                }
                assert_eq!(
                    before["identity"]["launch_fingerprint"],
                    before["voice_fingerprint"]
                );
                assert_eq!(
                    std::fs::read(&receipt).expect("preserved receipt"),
                    receipt_bytes
                );
                assert_eq!(
                    std::fs::read(&file).expect("preserved history"),
                    history_bytes
                );
            }
        }
    }

    #[test]
    fn a_receipt_saved_before_fingerprints_were_split_still_resumes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let sessions = temp.path().join("sessions");
        std::fs::create_dir(&sessions).expect("provider history");
        let id = uuid::Uuid::new_v4().to_string();
        let file = sessions.join("session.jsonl");
        std::fs::write(&file, format!("{}\n", json!({"type":"session","id":id})))
            .expect("provider-owned session header");
        let path = temp.path().join("receipt.json");
        // Encoded outside this code, from the format in use before the split.
        const SAVED: &str = "f255f339b404ec154e0f739af6014190388d4439a7c101e9a614f43f48c4c0dc";
        let identity =
            json!({"workspace_path":workspace_path(temp.path()),"launch_fingerprint":SAVED});
        // Written as it was then, not through `record`.
        cccc_core::fs::write_json(
            &path,
            &json!({"v":2,"kind":"runtime_session","runtime":"pi","transport":"pi_rpc","identity":identity,"workspace_path":identity["workspace_path"],"provider_session_id":id,"provider_thread_id":id,"session_file":file,"attempted":true,"status":"usable","resume_eligible":true,"updated_at":"2026-01-01T00:00:00Z"}),
        )
        .expect("saved receipt");
        // Every provider selector is set, so the process environment is not read.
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
        let (current, parts) =
            launch(temp.path(), &["pi".to_owned()], &environment).expect("Pi launch identity");
        let resumes = || {
            check(&path, temp.path(), &["pi".into()], &environment, &sessions).expect("admitted")
        };
        assert_eq!(resumes().as_ref(), Some(&id));

        // The parts go beside the identity, which keeps its fields and its version.
        assert!(parts.is_some());
        record(&path, &current, parts.as_ref(), &id, &file, true, "").expect("record");
        let stored: Value = cccc_core::fs::read_json(&path).expect("stored receipt");
        assert_eq!(stored["v"], 2);
        assert_eq!(stored["identity"], identity);
        assert_eq!(stored["launch_parts"], json!(parts));
        assert_eq!(stored["launch_parts"]["v"], 1);
        assert_eq!(resumes().as_ref(), Some(&id));
    }

    #[test]
    fn a_launch_whose_path_alone_changed_resumes_the_saved_session() {
        let temp = tempfile::tempdir().expect("tempdir");
        let sessions = temp.path().join("sessions");
        std::fs::create_dir(&sessions).expect("provider history");
        let id = uuid::Uuid::new_v4().to_string();
        let file = sessions.join("session.jsonl");
        std::fs::write(&file, format!("{}\n", json!({"type":"session","id":id})))
            .expect("provider-owned session header");
        let path = temp.path().join("receipt.json");
        let command = ["pi".to_owned()];
        // Every provider selector is set, so the process environment is not read.
        let environment = |changes: &[(&str, &str)]| {
            let mut environment: BTreeMap<String, String> = [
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
            for (key, value) in changes {
                environment.insert((*key).to_owned(), (*value).to_owned());
            }
            environment
        };
        let (saved, parts) =
            launch(temp.path(), &command, &environment(&[])).expect("Pi launch identity");
        record(&path, &saved, parts.as_ref(), &id, &file, true, "").expect("record");
        let mut stored: Value = cccc_core::fs::read_json(&path).expect("stored");
        stored[decision::Parts::KEY] = json!(settings(temp.path(), &command, &environment(&[])));
        cccc_core::fs::write_json(&path, &stored).expect("save settings");
        let resumes = |cwd: &Path, changes: &[(&str, &str)]| {
            check(&path, cwd, &command, &environment(changes), &sessions)
        };
        let new_path = [("PATH", "/other/bin:/usr/bin")];
        for edits in [&[][..], &new_path[..], &[("CCCC_CLI", "/moved/cccc")]] {
            assert_eq!(
                resumes(temp.path(), edits).expect("compatible").as_ref(),
                Some(&id)
            );
        }
        for (key, value, why) in [
            (
                "PI_CODING_AGENT_DIR",
                "/other/pi",
                decision::Conflict::Storage,
            ),
            ("PROBE_SETTING", "changed", decision::Conflict::Settings),
        ] {
            let error = resumes(temp.path(), &[(key, value), new_path[0]]).expect_err("changed");
            assert_eq!(decision::refused(&error), Some(why));
        }
        let elsewhere = tempfile::tempdir().expect("other directory");
        assert_eq!(
            decision::refused(&resumes(elsewhere.path(), &new_path).expect_err("workspace")),
            Some(decision::Conflict::Workspace)
        );
        assert_eq!(
            cccc_core::fs::read_json::<Value>(&path).expect("unchanged"),
            stored
        );
    }

    #[test]
    fn pi_refusal_never_clears_a_replaced_mark_or_an_existing_history() {
        use crate::ops::runtime_session::native_acp::PromptReceipt;
        let temp = tempfile::tempdir().expect("home");
        let path = temp.path().join("receipt.json");
        let file = temp.path().join("session.jsonl");
        let id = uuid::Uuid::new_v4().to_string();
        let save = || {
            record(&path, &json!({}), None, &id, &file, false, "").expect("fresh receipt");
            PromptReceipt::actor(path.clone(), id.clone(), false)
        };
        let receipt = save();
        let first = FirstPrompt::mark(&receipt)
            .expect("write attempt")
            .expect("fresh");
        let mut newer: Value = cccc_core::fs::read_json(&path).expect("attempt");
        newer["status"] = json!("resume_failed");
        cccc_core::fs::write_json(&path, &newer).expect("later change");
        assert!(!first.refused(&receipt).expect("changed"));
        assert_eq!(
            cccc_core::fs::read_json::<Value>(&path).expect("untouched"),
            newer
        );
        assert!(receipt.resumable());
        let receipt = save();
        std::fs::write(&file, b"history").expect("history");
        assert!(
            FirstPrompt::mark(&receipt)
                .expect("existing file")
                .is_none()
        );
        assert!(receipt.resumable());
        std::fs::remove_file(&file).expect("simulate a lost history");
        let stale = PromptReceipt::actor(path, id, false);
        assert!(FirstPrompt::mark(&stale).expect("prior attempt").is_none());
    }

    #[test]
    fn only_an_unused_pi_receipt_without_a_file_is_an_empty_placeholder() {
        let tmp = tempfile::tempdir().expect("tmp");
        let home = HomeLayout::from_path(tmp.path().join("home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("Pi", "")
            .expect("group");
        let gid = &group.group_id;
        let path = receipt_path(&home, gid, "lead").expect("receipt");
        let sessions = session_directory(&path, "lead");
        std::fs::create_dir_all(&sessions).expect("sessions");
        let file = sessions
            .canonicalize()
            .expect("owned directory")
            .join("session.jsonl");
        let id = uuid::Uuid::new_v4().to_string();
        let identity = json!({"workspace_path":"elsewhere"});
        let saved = || {
            launch_slot(&home, gid, "lead")
                .expect("slot")
                .document
                .is_some()
        };
        record(&path, &identity, None, &id, &file, false, "").expect("empty");
        assert!(!saved());
        assert!(path.is_file(), "precheck must not delete the receipt");
        std::fs::write(&file, format!("{}\n", json!({"type":"session","id":id}))).expect("header");
        assert!(saved(), "an existing file still needs comparison");
        std::fs::remove_file(&file).expect("remove fixture history");
        record(&path, &identity, None, &id, &file, true, "").expect("attempted");
        assert!(saved(), "missing history must not silently start over");
    }

    #[test]
    fn pi_recovery_never_replaces_attempted_missing_or_changed_history() {
        let tmp = tempfile::tempdir().expect("tmp");
        let sessions = tmp.path().join("sessions");
        std::fs::create_dir(&sessions).expect("create isolated Pi session history");
        let path = tmp.path().join("receipt.json");
        let file = sessions.join("session.jsonl");
        let id = uuid::Uuid::new_v4().to_string();
        let identity = json!({"workspace_path":"fixture"});
        record(&path, &identity, None, &id, &file, false, "")
            .expect("record never-attempted Pi receipt");
        let read_session = || from_value(&cccc_core::fs::read_json(&path)?, &sessions);
        let empty = read_session()
            .expect("prepare never-attempted Pi receipt")
            .expect("never-attempted Pi receipt retains its identity");
        assert_eq!(empty.id, id);
        assert!(!empty.attempted);
        assert!(empty.file.is_none());
        record(&path, &identity, None, &id, &file, true, "").expect("record attempted Pi receipt");
        assert!(read_session().is_err());
        std::fs::write(
            &file,
            format!(
                "{}\n",
                json!({"type":"session","id":uuid::Uuid::new_v4().to_string()})
            ),
        )
        .expect("write mismatched session header fixture");
        let original = std::fs::read(&file).expect("read original mismatched history");
        assert!(read_session().is_err());
        assert_eq!(
            std::fs::read(&file).expect("read unchanged rejected history"),
            original
        );
        std::fs::write(&file, format!("{}\n", json!({"type":"session","id":id})))
            .expect("write matching session header fixture");
        assert_eq!(
            read_session()
                .expect("prepare matching persisted Pi history")
                .expect("matching Pi receipt is resumable")
                .file,
            Some(file)
        );
    }
}
