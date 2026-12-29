use super::{decision::Change, paths, string};
use crate::ops::codex_voice_analyst::UnkeptLimit;
use cccc_contracts::{ActorRuntime, utc_now};
use cccc_core::HomeLayout;
use serde_json::{Map, Value, json};
use std::io;
use std::path::{Path, PathBuf};

pub struct ResumeAttempt {
    pub session_id: String,
    pub attempt_id: String,
    pub(crate) change: Option<Change>,
    runtime: Option<ActorRuntime>,
    file: Option<(PathBuf, Map<String, Value>)>,
}

#[derive(Debug)]
pub struct ResumeBlocked(pub(crate) String);

impl std::fmt::Display for ResumeBlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} Automatic resume is paused; retry with Start/Restart or choose New Session.",
            self.0
        )
    }
}

impl std::error::Error for ResumeBlocked {}

pub fn is_blocked(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<ResumeBlocked>())
}

/// Called after the provider-specific launch identity has been validated.
pub fn begin(
    document: &mut Map<String, Value>,
    session_id: String,
) -> io::Result<Option<ResumeAttempt>> {
    if string(document, "status") == "resume_failed" {
        return Err(io::Error::other(ResumeBlocked(string(
            document,
            "last_resume_error",
        ))));
    }
    if string(document, "status") != "usable"
        || document.get("resume_eligible").and_then(Value::as_bool) != Some(true)
    {
        return Ok(None);
    }
    let attempt_id = uuid::Uuid::new_v4().simple().to_string();
    document.insert("last_resume_attempt_at".into(), json!(utc_now()));
    document.insert("last_resume_attempt_id".into(), json!(attempt_id));
    document.insert("updated_at".into(), json!(utc_now()));
    Ok(Some(ResumeAttempt {
        session_id,
        attempt_id,
        change: None,
        runtime: document
            .get("runtime")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        file: None,
    }))
}

/// Pi and ACP store prompt admission in the file alongside the provider ID.
/// Bind a failure to this particular load, never to a later conversation.
pub(crate) fn begin_file(
    file: &Path,
    id: &str,
    change: Option<&Change>,
) -> io::Result<ResumeAttempt> {
    let original =
        paths::read_file(file)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    if string(&original, "provider_session_id") != id {
        return Err(super::decision::Conflict::Settings.into_io());
    }
    let mut doc = original.clone();
    doc.entry("status").or_insert(json!("usable"));
    doc.entry("resume_eligible").or_insert(json!(true));
    let mut attempt = begin(&mut doc, id.to_owned())?
        .ok_or_else(|| super::decision::Conflict::Settings.into_io())?;
    attempt.file = Some((file.to_owned(), original));
    attempt.change = change.cloned();
    cccc_core::fs::write_json(file, &doc)?;
    Ok(attempt)
}

/// A request to sign in or finish setup says nothing about the saved
/// conversation. Undo only our own reservation, never a later retry.
pub(crate) fn cancel_file_attempt(attempt: Option<&ResumeAttempt>) -> io::Result<()> {
    if let Some(attempt) = attempt
        && let Some((path, original)) = &attempt.file
        && let Some(current) = paths::read_file(path)?
        && string(&current, "last_resume_attempt_id") == attempt.attempt_id
        && string(&current, "provider_session_id") == attempt.session_id
    {
        cccc_core::fs::write_json(path, original)?;
    }
    Ok(())
}

fn supported(document: &Map<String, Value>) -> bool {
    matches!(
        (
            string(document, "runtime").as_str(),
            string(document, "transport").as_str()
        ),
        ("codex", "codex_app_server")
            | ("grok", "grok_acp_leader")
            | ("opencode", "opencode_http_v2")
            | ("kilo", "kilo_acp_attach")
    )
}

/// Record only a safe host diagnostic; provider errors can contain private launch values.
pub fn failed(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    attempt: &ResumeAttempt,
) -> io::Result<io::Error> {
    let mut document = if let Some((file, _)) = &attempt.file {
        paths::read_file(file)?
    } else {
        paths::read(
            home,
            group,
            actor,
            attempt
                .runtime
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?,
        )?
    }
    .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let id = if string(&document, "runtime") == "codex" {
        string(&document, "provider_thread_id")
    } else {
        string(&document, "provider_session_id")
    };
    let diagnostic = if attempt.change.is_some() {
        super::decision::UNCONFIRMED
    } else {
        "The saved Runtime conversation could not be resumed. Its identity and history have been retained."
    };
    if (attempt.file.is_some() || supported(&document))
        && id == attempt.session_id
        && string(&document, "last_resume_attempt_id") == attempt.attempt_id
    {
        let failures = document
            .get("failure_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        document.insert("status".into(), json!("resume_failed"));
        document.insert("resume_eligible".into(), json!(false));
        document.insert("last_resume_error".into(), json!(diagnostic));
        document.insert("failure_count".into(), json!(failures.saturating_add(1)));
        document.insert("last_resume_attempt_id".into(), json!(""));
        document.insert("updated_at".into(), json!(utc_now()));
        if let Some((file, _)) = &attempt.file {
            cccc_core::fs::write_json(file, &document)?;
        } else if let Some(runtime) = attempt.runtime {
            paths::write(home, group, actor, runtime, &document)?;
        }
    }
    Ok(io::Error::other(ResumeBlocked(diagnostic.into())))
}

/// The ACP layer already redacts its RPC diagnostics. Keep that detail
/// available to the initiating user without putting it in the receipt.
pub(crate) fn acp_load_error<T>(
    home: &HomeLayout,
    actor: Option<(&str, &str)>,
    attempt: Option<&ResumeAttempt>,
    error: io::Error,
) -> io::Result<T> {
    let immediate = attempt
        .filter(|a| a.change.is_none())
        .map(|_| error.to_string());
    finish_launch(home, actor, attempt, Err(error)).map_err(|e| match immediate {
        Some(detail) if is_blocked(&e) => io::Error::other(ResumeBlocked(detail)),
        _ => e,
    })
}

pub fn finish_launch<T>(
    home: &HomeLayout,
    actor: Option<(&str, &str)>,
    attempt: Option<&ResumeAttempt>,
    result: io::Result<T>,
) -> io::Result<T> {
    match (result, actor, attempt) {
        // A provider discovered while inspecting a local session can still
        // conflict before any model is selected. Correcting it must suffice.
        // Nor does a limit CCCC could not keep say anything about the saved
        // conversation.
        (Err(error), _, _)
            if super::decision::refused(&error).is_some()
                || UnkeptLimit::from_io(&error).is_some() =>
        {
            Err(error)
        }
        (Err(error), Some((group, actor)), Some(attempt)) => {
            let diagnostic = failed(home, group, actor, attempt).unwrap_or_else(|_| {
                io::Error::other("Saved conversation startup failed and its recovery state could not be recorded. The saved identity has not been replaced.")
            });
            // A failed teardown still owns a process. Preserve that type and
            // ownership while replacing private provider startup details.
            if crate::ops::codex_voice_analyst::PendingManagedStartup::from_error(&error).is_some()
            {
                Err(
                    crate::ops::codex_voice_analyst::PendingManagedStartup::with_startup_diagnostic(
                        error, diagnostic,
                    ),
                )
            } else {
                Err(diagnostic)
            }
        }
        (result, _, _) => result,
    }
}

fn saved_pause(
    home: &HomeLayout,
    group: &str,
    actor: &cccc_contracts::Actor,
) -> Option<ResumeBlocked> {
    if !super::resume_enabled() {
        return None;
    }
    let doc = paths::selected(home, group, &actor.id, Some(actor))
        .ok()?
        .document?;
    (string(&doc, "status") == "resume_failed")
        .then(|| ResumeBlocked(string(&doc, "last_resume_error")))
}

/// A new send can encounter a paused resume, but an automatic catch-up
/// must not acquire the same unsubmitted page repeatedly.
pub(crate) fn paused(home: &HomeLayout, group: &str, actor: &cccc_contracts::Actor) -> bool {
    saved_pause(home, group, actor).is_some()
}

/// A native Grok terminal may open the saved ACP session explicitly. An
/// automatic start must not turn a mode change into a retry on the user's behalf.
pub(crate) fn terminal_pause(
    home: &HomeLayout,
    group: &str,
    actor: &cccc_contracts::Actor,
) -> Option<ResumeBlocked> {
    if actor.runtime != ActorRuntime::Grok
        || actor.runtime_mode == cccc_contracts::RuntimeMode::Acp
        || !actor.external_session_id.is_empty()
        || super::grok_terminal_selects_session(&actor.command)
    {
        return None;
    }
    saved_pause(home, group, actor)
}

/// Explicit lifecycle actions may retry the retained conversation; polling and auto-wake may not.
pub fn retry(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    runtime: ActorRuntime,
) -> io::Result<bool> {
    if runtime == ActorRuntime::Grok && !super::resume_enabled() {
        return Ok(false);
    }
    let acp = runtime.supports_acp_mode() && runtime != ActorRuntime::Grok;
    let mut document = if acp {
        let slot = paths::selected(home, group, actor, None)?;
        if slot.acp != Some(runtime) {
            return Ok(false);
        }
        slot.document
    } else if matches!(
        runtime,
        ActorRuntime::Codex
            | ActorRuntime::Grok
            | ActorRuntime::Opencode
            | ActorRuntime::Kilo
            | ActorRuntime::Pi
    ) {
        paths::read(home, group, actor, runtime)?
    } else {
        return Ok(false);
    };
    let Some(mut document) = document.take() else {
        return Ok(false);
    };
    if (!acp && runtime != ActorRuntime::Pi && !supported(&document))
        || string(&document, "status") != "resume_failed"
    {
        return Ok(false);
    }
    document.insert("status".into(), json!("usable"));
    document.insert("resume_eligible".into(), json!(true));
    document.insert("updated_at".into(), json!(utc_now()));
    if acp {
        let file = if runtime == ActorRuntime::Antigravity {
            super::antigravity::receipt_path(home, group, actor)?
        } else {
            super::native_acp::receipt_path(home, group, actor, runtime)?
        };
        cccc_core::fs::write_json(&file, &document)?;
    } else {
        paths::write(home, group, actor, runtime, &document)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::runtime_session as receipt;
    use cccc_contracts::ActorRuntime;
    use receipt::{grok, opencode, read};
    use std::{collections::BTreeMap, path::Path};

    fn record(runtime: ActorRuntime, home: &HomeLayout, cwd: &Path, id: &str) {
        let command = cccc_runtime::default_command(runtime);
        match runtime {
            ActorRuntime::Codex => receipt::record_codex_app_thread(
                home,
                "g_resume",
                "peer",
                &receipt::CodexLaunch::new(cwd, &command, &command[1..], &BTreeMap::new()),
                receipt::CodexAppThread { id, resumed: true },
            ),
            ActorRuntime::Grok => grok::record_managed(
                home,
                "g_resume",
                "peer",
                cwd,
                cwd,
                &command,
                &BTreeMap::new(),
                id,
                true,
            ),
            _ => opencode::record_managed(
                runtime,
                home,
                "g_resume",
                "peer",
                cwd,
                &command,
                &BTreeMap::new(),
                id,
                true,
            ),
        }
        .expect("record conversation");
    }

    fn prepare(
        runtime: ActorRuntime,
        home: &HomeLayout,
        cwd: &Path,
    ) -> io::Result<Option<ResumeAttempt>> {
        let command = cccc_runtime::default_command(runtime);
        match runtime {
            ActorRuntime::Codex => receipt::prepare_codex_app_thread(
                home,
                "g_resume",
                "peer",
                &receipt::CodexLaunch::new(cwd, &command, &command[1..], &BTreeMap::new()),
            ),
            ActorRuntime::Grok => {
                grok::prepare_managed(home, "g_resume", "peer", cwd, &command, &BTreeMap::new())
                    .map(|resume| resume.map(|resume| resume.attempt))
            }
            _ => opencode::prepare_managed(
                runtime,
                home,
                "g_resume",
                "peer",
                cwd,
                &command,
                &BTreeMap::new(),
            )?
            .map(|plan| plan.begin(home, "g_resume", "peer"))
            .transpose(),
        }
    }

    #[test]
    fn acp_and_pi_pause_only_the_failed_attempt_until_an_explicit_retry() {
        for rt in [
            ActorRuntime::Pi,
            ActorRuntime::Kimi,
            ActorRuntime::Hermes,
            ActorRuntime::Antigravity,
        ] {
            let temp = tempfile::tempdir().expect("root");
            let home = HomeLayout::from_path(temp.path().join("home")).expect("layout");
            let store = cccc_core::GroupStore::new(home.clone()).expect("store");
            let mut group = store.create("pause", "").expect("group");
            let mut actor = cccc_contracts::Actor::new("peer");
            actor.runtime = rt;
            if rt != ActorRuntime::Pi {
                actor.runtime_mode = cccc_contracts::RuntimeMode::Acp;
            }
            cccc_core::actors::add(&mut group, actor).expect("add");
            store.save(&group).expect("save");
            let g = &group.group_id;
            let id = uuid::Uuid::new_v4().to_string();
            let file = paths::selected(&home, g, "peer", None)
                .expect("selected")
                .path;
            cccc_core::fs::write_json(
                &file,
                &json!({"runtime":rt,"attempted":true,"provider_session_id":id}),
            )
            .expect("save receipt");
            let change = Change {
                original_model: "old".into(),
                target_model: "wanted".into(),
                original_effort: String::new(),
                target_effort: String::new(),
            };
            let first = begin_file(&file, &id, Some(&change)).expect("claim");
            let failure = finish_launch::<()>(
                &home,
                Some((g, "peer")),
                Some(&first),
                Err(io::Error::other("private-marker")),
            )
            .expect_err("refused");
            assert!(is_blocked(&failure));
            let fields = receipt::actor_fields(&home, g, "peer");
            assert_eq!(fields["runtime_session_status"], "resume_failed");
            assert_eq!(
                fields["runtime_session_last_resume_error"],
                receipt::decision::UNCONFIRMED
            );
            let bytes = std::fs::read(&file).expect("paused bytes");
            let blocked = begin_file(&file, &id, None)
                .err()
                .expect("not an explicit retry");
            assert!(is_blocked(&blocked));
            assert_eq!(std::fs::read(&file).expect("kept"), bytes);
            assert!(retry(&home, g, "peer", rt).expect("manual retry"));
            let next = begin_file(&file, &id, None).expect("retry");
            assert_ne!(first.attempt_id, next.attempt_id);
            cancel_file_attempt(Some(&first)).expect("late authentication refusal");
            failed(&home, g, "peer", &first).expect("late failure");
            let doc = paths::read_file(&file).expect("read").expect("doc");
            assert_eq!(doc["last_resume_attempt_id"], next.attempt_id);
            assert_eq!(doc["provider_session_id"], id);
            assert_eq!(doc["status"], "usable");
        }
    }

    #[test]
    fn failed_saved_conversations_pause_auto_wake_and_retry_the_original_identity() {
        for runtime in [
            ActorRuntime::Codex,
            ActorRuntime::Grok,
            ActorRuntime::Opencode,
            ActorRuntime::Kilo,
        ] {
            let temp = tempfile::tempdir().expect("isolated home");
            let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
            home.initialize().expect("initialize");
            let id = if runtime == ActorRuntime::Grok {
                "01111111-2222-3333-4444-555555555555"
            } else {
                "ses_saved"
            };
            record(runtime, &home, temp.path(), id);
            let attempt = prepare(runtime, &home, temp.path())
                .expect("lookup")
                .expect("attempt");
            let result: io::Result<()> = finish_launch(
                &home,
                Some(("g_resume", "peer")),
                Some(&attempt),
                Err(io::Error::other("synthetic-private-value")),
            );
            let error = result.expect_err("failed resume");
            assert!(is_blocked(&error));
            assert!(!error.to_string().contains("synthetic-private-value"));
            let stored = read(&home, "g_resume", "peer").expect("receipt");
            assert_eq!(stored["status"], "resume_failed");
            assert_eq!(stored["resume_eligible"], false);
            assert_eq!(stored["failure_count"], 1);
            assert!(
                !serde_json::to_string(&stored)
                    .expect("JSON")
                    .contains("synthetic-private-value")
            );
            let blocked = prepare(runtime, &home, temp.path())
                .err()
                .expect("automatic resume paused");
            assert!(is_blocked(&blocked));
            assert!(retry(&home, "g_resume", "peer", runtime).expect("explicit retry"));
            let retried = prepare(runtime, &home, temp.path())
                .expect("retry lookup")
                .expect("same conversation");
            assert_eq!(retried.session_id, id);
            assert_ne!(retried.attempt_id, attempt.attempt_id);
            record(runtime, &home, temp.path(), id);
            let succeeded = read(&home, "g_resume", "peer").expect("successful receipt");
            assert_eq!(succeeded["last_resume_error"], "");
            assert_eq!(succeeded["failure_count"], 0);
        }
    }

    #[test]
    fn explicit_retry_preserves_failed_receipts_for_a_different_selected_runtime() {
        for stored_runtime in [
            ActorRuntime::Codex,
            ActorRuntime::Grok,
            ActorRuntime::Opencode,
            ActorRuntime::Kilo,
        ] {
            let temp = tempfile::tempdir().expect("isolated receipt home");
            let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
            let store = cccc_core::GroupStore::new(home.clone()).expect("store");
            let mut group = store.create("changed Runtime", "").expect("group");
            let mut actor = cccc_contracts::Actor::new("peer");
            actor.runtime = if stored_runtime == ActorRuntime::Grok {
                ActorRuntime::Codex
            } else {
                ActorRuntime::Grok
            };
            group.actors.push(actor);
            store.save(&group).expect("save selected Runtime");
            let path = receipt::path(&home, &group.group_id, "peer").expect("receipt path");
            let transport = match stored_runtime {
                ActorRuntime::Codex => "codex_app_server",
                ActorRuntime::Grok => "grok_acp_leader",
                ActorRuntime::Opencode => "opencode_http_v2",
                ActorRuntime::Kilo => "kilo_acp_attach",
                _ => unreachable!("native test runtimes"),
            };
            cccc_core::fs::write_json(
                &path,
                &json!({"runtime":stored_runtime,"transport":transport,
                    "status":"resume_failed","resume_eligible":false}),
            )
            .expect("retained failed receipt");
            let bytes = std::fs::read(&path).expect("original receipt bytes");
            assert!(
                !retry(&home, &group.group_id, "peer", group.actors[0].runtime)
                    .expect("explicit selected Runtime retry"),
                "a selected Runtime must not reopen another Runtime's failed conversation"
            );
            assert_eq!(std::fs::read(&path).expect("retained receipt"), bytes);
        }
    }

    #[test]
    fn an_unreadable_shared_file_blocks_pi_but_not_independent_acp_retry() {
        for runtime in [ActorRuntime::Pi, ActorRuntime::Kiro] {
            let temp = tempfile::tempdir().expect("isolated receipt home");
            let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
            let store = cccc_core::GroupStore::new(home.clone()).expect("store");
            let mut group = store
                .create("independent controlled receipt", "")
                .expect("group");
            let mut actor = cccc_contracts::Actor::new("peer");
            actor.runtime = runtime;
            if runtime == ActorRuntime::Kiro {
                actor.runtime_mode = cccc_contracts::RuntimeMode::Acp;
            }
            group.actors.push(actor);
            store.save(&group).expect("save selected Runtime");
            let path = receipt::path(&home, &group.group_id, "peer").expect("native receipt path");
            std::fs::create_dir_all(path.parent().expect("receipt directory"))
                .expect("create receipt directory");
            let bytes = b"retained unrelated malformed native receipt";
            std::fs::write(&path, bytes).expect("retained native history metadata");
            let retry = retry(&home, &group.group_id, "peer", runtime);
            if runtime == ActorRuntime::Pi {
                assert!(retry.is_err());
            } else {
                assert!(!retry.expect("unrelated shared receipt"));
            }
            assert_eq!(std::fs::read(&path).expect("retained receipt"), bytes);
        }
    }

    #[test]
    fn late_failure_cannot_pause_a_new_attempt_or_success_for_the_same_conversation() {
        let temp = tempfile::tempdir().expect("isolated home");
        let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
        home.initialize().expect("initialize");
        let runtime = ActorRuntime::Opencode;
        record(runtime, &home, temp.path(), "ses_saved");
        let old = prepare(runtime, &home, temp.path())
            .expect("lookup")
            .expect("old");
        let current = prepare(runtime, &home, temp.path())
            .expect("lookup")
            .expect("current");
        failed(&home, "g_resume", "peer", &old).expect("late failure");
        let stored = read(&home, "g_resume", "peer").expect("receipt");
        assert_eq!(stored["status"], "usable");
        assert_eq!(stored["last_resume_attempt_id"], current.attempt_id);
        record(runtime, &home, temp.path(), "ses_saved");
        failed(&home, "g_resume", "peer", &current).expect("late failure after success");
        assert_eq!(
            read(&home, "g_resume", "peer").expect("receipt")["status"],
            "usable"
        );
    }
}
