//! The Claude Agent View session a managed member resumes, and what its
//! launch must rebuild before anything is delivered.

use super::decision::{self, Applies, Conflict, Parts};
use super::{
    command_fingerprint, model_from_command, paths, resume_enabled, string, valid_session_id,
    workspace_path,
};
use cccc_contracts::{ActorRuntime, RuntimeMode, utc_now};
use cccc_core::HomeLayout;
use cccc_core::codex_voice_settings::LaunchParts;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

const RUNTIME: ActorRuntime = ActorRuntime::Claude;
const MANAGED_RECORD_VERSION: u64 = 2;
const MANAGED_TRANSPORT: &str = "claude_agent_view";
/// A stopped job is rebuilt with the new model, and the rebuilt job's saved
/// options are checked for it before anything is delivered.
const APPLIES: Applies = Applies {
    model: true,
    effort: false,
};
/// Member variables compared as the account. The configuration directory,
/// which holds credentials and transcripts, is compared as resolved.
const STORAGE_ENVIRONMENT: [&str; 6] = [
    "CLAUDE_CONFIG_DIR",
    "HOME",
    "USERPROFILE",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
];
/// Member variables that choose the provider or its endpoint.
const ADDRESS_ENVIRONMENT: [&str; 5] = [
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_VERTEX_BASE_URL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
];
/// Switches CCCC removes from the member's command and sets itself.
const NORMALISED_FLAGS: [&str; 2] = [
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
];
/// Models an unfinished attempt may have rebuilt the job with, until the
/// next conversation is recorded.
const ATTEMPTED_MODELS: &str = "attempted_models";
/// Consecutive failed resumes of one saved conversation after which automatic
/// recovery pauses even for failures that are individually retryable. A
/// successful resume resets the count; an explicit Start/Restart gets one more
/// attempt per pause.
const AUTOMATIC_RESUME_FAILURE_LIMIT: u64 = 10;

#[cfg(test)]
#[path = "claude_failure_tests.rs"]
mod failure_tests;

/// A managed Claude launch, in the terms its record compares.
pub struct ClaudeLaunch<'a> {
    pub cwd: &'a Path,
    /// The configured command: the program and the member's own arguments.
    /// Neither the program path nor what CCCC adds is compared.
    pub command: &'a [String],
    /// The environment the launch gives Claude Code: the member's own
    /// configuration, the launch `PATH` and CCCC's variables.
    pub environment: &'a BTreeMap<String, String>,
    /// The configuration directory the launch uses.
    pub config_dir: &'a Path,
}

impl ClaudeLaunch<'_> {
    fn parts(&self) -> io::Result<Parts> {
        let member = |keys: &[&str]| {
            keys.iter()
                .map(|key| (key.to_string(), self.environment.get(*key).cloned()))
                .collect::<Vec<_>>()
        };
        let mut others = self.environment.clone();
        others.retain(|key, _| {
            key != "PATH"
                && !key.starts_with("CCCC_")
                && !STORAGE_ENVIRONMENT.contains(&key.as_str())
                && !ADDRESS_ENVIRONMENT.contains(&key.as_str())
        });
        // File-backed arguments compare by content, as the saved identity does.
        let (settings, _) = cccc_core::codex_voice_settings::ResolvedAgentRuntime {
            runtime: RUNTIME,
            runtime_mode: RuntimeMode::default(),
            command: settings_arguments(self.command),
            environment: others,
        }
        .launch_identity_at(self.cwd)?;
        Ok(Parts {
            model: model_from_command(self.command),
            effort: String::new(),
            workspace: workspace_path(self.cwd),
            storage: decision::digest(&(
                workspace_path(self.config_dir),
                member(&STORAGE_ENVIRONMENT),
            )),
            address: decision::digest(&member(&ADDRESS_ENVIRONMENT)),
            settings,
        })
    }

    fn identity(&self, command: &[String]) -> io::Result<(String, Option<LaunchParts>)> {
        launch_identity(command, self.environment, self.cwd)
    }
}

/// The member's own arguments without its model and the switches CCCC sets
/// itself, after a fixed program name: moving or updating Claude Code keeps
/// the conversation.
fn settings_arguments(command: &[String]) -> Vec<String> {
    let mut arguments = vec![RUNTIME.wire_name().to_owned()];
    let mut rest = command.iter().skip(1);
    while let Some(argument) = rest.next() {
        let (flag, inline) = argument
            .split_once('=')
            .map_or((argument.as_str(), false), |(flag, _)| (flag, true));
        if NORMALISED_FLAGS.contains(&flag) {
            continue;
        }
        if flag == "--model" {
            if !inline {
                rest.next();
            }
            continue;
        }
        arguments.push(argument.clone());
    }
    arguments
}

/// A stopped job whose saved options a resume may replace before it
/// relaunches the conversation with the current ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rebuild {
    /// The models the job may have been saved with: the conversation's, and
    /// any an unfinished attempt rebuilt it with.
    pub models: Vec<String>,
    /// The CCCC executable moved, so the job's CCCC tool may name the old one.
    pub cccc_moved: bool,
}

pub struct ResumeAttempt {
    pub session_id: String,
    pub attempt_id: String,
    /// A PATH-only launch change may resume a stopped session, but must not
    /// adopt a live worker that still has its old launch environment.
    pub cold_only: bool,
    /// Set when a stopped job may need rebuilding: the model changes, CCCC
    /// moved, or an earlier attempt may have rebuilt it already.
    pub rebuild: Option<Rebuild>,
}

#[derive(Debug)]
pub struct ResumeBlocked(pub String);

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

pub fn is_resume_blocked(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<ResumeBlocked>())
}

fn is_record(document: &Map<String, Value>) -> bool {
    document.get("v").and_then(Value::as_u64) == Some(MANAGED_RECORD_VERSION)
        && string(document, "kind") == "runtime_session"
        && string(document, "transport") == MANAGED_TRANSPORT
        && string(document, "runtime") == RUNTIME.wire_name()
        && string(document, "provider_thread_id").is_empty()
        && valid_session_id(&string(document, "provider_session_id"))
}

/// A saved conversation a launch may resume: usable, or waiting for an
/// explicit retry.
fn resumable(document: &Map<String, Value>) -> bool {
    let status = string(document, "status");
    is_record(document)
        && (status == "resume_failed"
            || (status == "usable"
                && document.get("resume_eligible").and_then(Value::as_bool) == Some(true)))
}

/// How a launch resumes the saved conversation.
struct Resume {
    model_changes: bool,
    cold_only: bool,
    cccc_moved: bool,
}

/// Which of the launch `PATH` and the CCCC executable differ from the split
/// a record saved, or `None` without a split this build reads or when
/// anything else in the fingerprint also differs (`whole`).
fn moved(
    document: &Map<String, Value>,
    current: &LaunchParts,
    whole: bool,
) -> Option<(bool, bool)> {
    let saved = document.get("launch_parts")?;
    let understood = saved["v"] == LaunchParts::VERSION
        && ["path", "cccc_cli", "rest"]
            .iter()
            .all(|part| saved[*part].is_string());
    if !understood || (whole && saved["rest"] != current.rest.as_str()) {
        return None;
    }
    Some((
        saved["path"] != current.path.as_str(),
        saved["cccc_cli"] != current.cccc_cli.as_str(),
    ))
}

/// What resuming the saved conversation needs, or the conflict that refuses
/// it before anything is sent (as [`Conflict::into_io`]).
fn decide(document: &Map<String, Value>, launch: &ClaudeLaunch) -> io::Result<Resume> {
    let current = launch.parts()?;
    if let Some(saved) = Parts::from_receipt(document) {
        let change = decision::compare(&saved, &current, APPLIES).map_err(Conflict::into_io)?;
        // The launch PATH and the CCCC executable are not parts. Their saved
        // digests tell how a resume treats the job they launched.
        let (_, parts) = launch.identity(launch.command)?;
        let (cold_only, cccc_moved) = parts
            .and_then(|parts| moved(document, &parts, false))
            .unwrap_or_default();
        return Ok(Resume {
            model_changes: change.is_some(),
            cold_only,
            cccc_moved,
        });
    }
    // Damaged parts never fall back to the wider legacy comparison.
    if document.contains_key(Parts::KEY) {
        return Err(Conflict::Settings.into_io());
    }
    // Saved before the parts were kept: its fingerprints cover the whole
    // command and environment. With the saved model put back, they must
    // match, except for the launch PATH and the CCCC executable.
    if string(document, "workspace_path") != current.workspace {
        return Err(Conflict::Workspace.into_io());
    }
    let saved_model = string(document, "model");
    let restored = legacy_command(document, launch.command).map_err(Conflict::into_io)?;
    let (identity, parts) = launch.identity(&restored)?;
    let (cold_only, cccc_moved) = if string(document, "identity_fingerprint") == identity {
        (false, false)
    } else {
        // Only a split that explains the whole difference qualifies.
        parts
            .and_then(|parts| moved(document, &parts, true))
            .filter(|&(path, cccc)| path || cccc)
            .ok_or_else(|| Conflict::Settings.into_io())?
    };
    let change = decision::compare_legacy(&saved_model, &current.model, true, APPLIES)
        .map_err(Conflict::into_io)?;
    Ok(Resume {
        model_changes: change.is_some(),
        cold_only,
        cccc_moved,
    })
}

/// An older record's command with the saved model put back, when it matches
/// the command the record saved. The launch and its precheck both use it.
fn legacy_command(
    document: &Map<String, Value>,
    command: &[String],
) -> Result<Vec<String>, Conflict> {
    let saved_model = string(document, "model");
    let restored = if saved_model == model_from_command(command) {
        command.to_vec()
    } else {
        decision::restore_model(RUNTIME, command, &saved_model).ok_or(Conflict::Settings)?
    };
    if string(document, "command_fingerprint") != command_fingerprint(&restored) {
        return Err(Conflict::Settings);
    }
    Ok(restored)
}

/// What a precheck can tell before the launch: the whole decision for a
/// record with parts; for an older record, its workspace and its command.
/// An older record's identity also covers environment only the launch adds.
pub(super) fn precheck(
    home: &HomeLayout,
    config: &crate::ops::codex_voice_analyst::ActorLaunchConfig,
) -> Option<Conflict> {
    let document = paths::read(home, &config.group_id, &config.actor_id, RUNTIME).ok()??;
    if !resumable(&document) {
        return None;
    }
    if !document.contains_key(Parts::KEY) {
        if string(&document, "workspace_path") != workspace_path(&config.workdir) {
            return Some(Conflict::Workspace);
        }
        return legacy_command(&document, &config.command).err();
    }
    let host = crate::session_owner::launch_environment(&config.group_id, &config.actor_id);
    let config_dir =
        crate::ops::codex_voice_analyst::claude_config_dir(&config.environment, host.as_ref())
            .ok()?;
    let launch = ClaudeLaunch {
        cwd: &config.workdir,
        command: &config.command,
        environment: &config.environment,
        config_dir: &config_dir,
    };
    decide(&document, &launch)
        .err()
        .and_then(|error| decision::refused(&error))
}

pub fn prepare_managed(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    launch: &ClaudeLaunch<'_>,
) -> io::Result<Option<super::ResumePlan<ResumeAttempt>>> {
    if !resume_enabled() {
        return Ok(None);
    }
    let Some(original) = paths::read(home, group_id, actor_id, RUNTIME)? else {
        return Ok(None);
    };
    if !resumable(&original) {
        return Ok(None);
    }
    let resume = decide(&original, launch)?;
    if string(&original, "status") == "resume_failed" {
        return Err(io::Error::other(ResumeBlocked(string(
            &original,
            "last_resume_error",
        ))));
    }
    let mut document = original.clone();
    let mut attempted: Vec<String> = document
        .get(ATTEMPTED_MODELS)
        .and_then(|models| serde_json::from_value(models.clone()).ok())
        .unwrap_or_default();
    let target = model_from_command(launch.command);
    let rebuild = (resume.model_changes || resume.cccc_moved || !attempted.is_empty()).then(|| {
        let mut models = vec![string(&document, "model")];
        models.extend(attempted.iter().cloned());
        Rebuild {
            models,
            cccc_moved: resume.cccc_moved,
        }
    });
    if resume.model_changes && !attempted.contains(&target) {
        attempted.push(target);
        document.insert(ATTEMPTED_MODELS.into(), json!(attempted));
    }
    let session_id = string(&document, "provider_session_id");
    let attempt_id = uuid::Uuid::new_v4().simple().to_string();
    document.insert("last_resume_attempt_at".into(), json!(utc_now()));
    document.insert("last_resume_attempt_id".into(), json!(attempt_id));
    document.insert("updated_at".into(), json!(utc_now()));
    Ok(Some(super::ResumePlan {
        runtime: RUNTIME,
        original,
        updated: document,
        attempt: ResumeAttempt {
            session_id,
            attempt_id,
            cold_only: resume.cold_only,
            rebuild,
        },
    }))
}

/// Preserve the original conversation and fence late failures from newer attempts/successes.
///
/// Returns the recorded diagnostic when this failure was retryable on its own
/// but reached `AUTOMATIC_RESUME_FAILURE_LIMIT` and so paused automatic
/// recovery. The conversation stays resume-eligible: only the retry loop stops.
pub fn record_resume_failure(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    attempt: &ResumeAttempt,
    diagnostic: &str,
    blocked: bool,
) -> io::Result<Option<String>> {
    let Some(mut document) = paths::read(home, group_id, actor_id, RUNTIME)? else {
        return Ok(None);
    };
    if string(&document, "provider_session_id") != attempt.session_id
        || string(&document, "last_resume_attempt_id") != attempt.attempt_id
    {
        return Ok(None);
    }
    let failures = document
        .get("failure_count")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .saturating_add(1);
    let limited = !blocked && failures >= AUTOMATIC_RESUME_FAILURE_LIMIT;
    let diagnostic = if limited {
        format!("{diagnostic} CCCC stopped after {failures} consecutive failed resumes.")
    } else {
        diagnostic.to_owned()
    };
    document.insert("last_resume_error".into(), json!(diagnostic));
    document.insert("failure_count".into(), json!(failures));
    if blocked || limited {
        document.insert("status".into(), json!("resume_failed"));
    }
    if blocked {
        document.insert("resume_eligible".into(), json!(false));
    }
    // A terminal attempt must not record the same failure twice.
    document.insert("last_resume_attempt_id".into(), json!(""));
    document.insert("updated_at".into(), json!(utc_now()));
    paths::write(home, group_id, actor_id, RUNTIME, &document)?;
    Ok(limited.then_some(diagnostic))
}

/// Called only by an authorized explicit Actor lifecycle action, never auto-wake or polling.
pub fn retry_failed_resume(home: &HomeLayout, group_id: &str, actor_id: &str) -> io::Result<bool> {
    let Some(mut document) = paths::read(home, group_id, actor_id, RUNTIME)? else {
        return Ok(false);
    };
    if string(&document, "transport") != MANAGED_TRANSPORT
        || string(&document, "runtime") != RUNTIME.wire_name()
        || string(&document, "status") != "resume_failed"
    {
        return Ok(false);
    }
    document.insert("status".into(), json!("usable"));
    document.insert("resume_eligible".into(), json!(true));
    document.insert("updated_at".into(), json!(utc_now()));
    paths::write(home, group_id, actor_id, RUNTIME, &document)?;
    Ok(true)
}

pub fn record_managed(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    launch: &ClaudeLaunch<'_>,
    session_id: &str,
    resumed: bool,
) -> io::Result<()> {
    if !resume_enabled() {
        return Ok(());
    }
    if !valid_session_id(session_id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Claude Agent View session id",
        ));
    }
    let now = utc_now();
    let (cwd, base_command) = (launch.cwd, launch.command);
    let (identity_fingerprint, launch_parts) = launch.identity(base_command)?;
    // The fields before `parts` keep the format 0.4.76 reads.
    let mut document = Map::from_iter([
        ("v".into(), json!(MANAGED_RECORD_VERSION)),
        ("kind".into(), json!("runtime_session")),
        ("transport".into(), json!(MANAGED_TRANSPORT)),
        ("group_id".into(), json!(group_id)),
        ("actor_id".into(), json!(actor_id)),
        ("runtime".into(), json!(RUNTIME.wire_name())),
        ("workspace_path".into(), json!(workspace_path(cwd))),
        (
            "command_fingerprint".into(),
            json!(command_fingerprint(base_command)),
        ),
        ("model".into(), json!(model_from_command(base_command))),
        ("identity_fingerprint".into(), json!(identity_fingerprint)),
        // Beside the fingerprint, never part of what a resume is matched by.
        ("launch_parts".into(), json!(launch_parts)),
        ("provider_session_id".into(), json!(session_id)),
        ("provider_thread_id".into(), json!("")),
        ("resume_command_hint".into(), json!("")),
        (
            "captured_from".into(),
            json!(if resumed {
                "claude_agent_view_resume"
            } else {
                "claude_agent_view_start"
            }),
        ),
        ("status".into(), json!("usable")),
        ("resume_eligible".into(), json!(true)),
        ("last_seen_at".into(), json!(now)),
        ("last_resume_attempt_at".into(), json!("")),
        ("last_resume_attempt_id".into(), json!("")),
        ("last_resume_error".into(), json!("")),
        ("failure_count".into(), json!(0)),
        ("updated_at".into(), json!(utc_now())),
    ]);
    launch.parts()?.insert_into(&mut document);
    paths::write_recorded(home, group_id, actor_id, RUNTIME, document)
}

pub(super) fn launch_identity(
    command: &[String],
    environment: &BTreeMap<String, String>,
    cwd: &Path,
) -> io::Result<(String, Option<LaunchParts>)> {
    cccc_core::codex_voice_settings::ResolvedAgentRuntime {
        runtime: RUNTIME,
        runtime_mode: RuntimeMode::default(),
        command: command.to_vec(),
        environment: environment.clone(),
    }
    .launch_identity_at(cwd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::GroupStore;

    const SESSION: &str = "52b41c61-e23c-4b7c-8b60-809c347451b5";

    struct Member {
        _temp: tempfile::TempDir,
        home: HomeLayout,
        group: String,
        workspace: std::path::PathBuf,
        config: std::path::PathBuf,
    }

    impl Member {
        fn new() -> Self {
            let temp = tempfile::tempdir().expect("tempdir");
            let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
            home.initialize().expect("initialize");
            let group = GroupStore::new(home.clone())
                .expect("store")
                .create("Claude receipt", "")
                .expect("group")
                .group_id;
            let workspace = temp.path().join("workspace");
            std::fs::create_dir(&workspace).expect("workspace");
            let config = temp.path().join("claude");
            Self {
                _temp: temp,
                home,
                group,
                workspace,
                config,
            }
        }

        fn launch<'a>(
            &'a self,
            command: &'a [String],
            environment: &'a BTreeMap<String, String>,
        ) -> ClaudeLaunch<'a> {
            ClaudeLaunch {
                cwd: &self.workspace,
                command,
                environment,
                config_dir: &self.config,
            }
        }

        fn record(&self, command: &[String], environment: &BTreeMap<String, String>) {
            record_managed(
                &self.home,
                &self.group,
                "claude-1",
                &self.launch(command, environment),
                SESSION,
                false,
            )
            .expect("record Claude session");
        }

        fn prepare(
            &self,
            command: &[String],
            environment: &BTreeMap<String, String>,
        ) -> io::Result<Option<ResumeAttempt>> {
            prepare_managed(
                &self.home,
                &self.group,
                "claude-1",
                &self.launch(command, environment),
            )?
            .map(|plan| plan.begin(&self.home, &self.group, "claude-1"))
            .transpose()
        }

        fn refusal(
            &self,
            command: &[String],
            environment: &BTreeMap<String, String>,
        ) -> Option<Conflict> {
            decision::refused(&self.prepare(command, environment).err()?)
        }

        fn receipt(&self) -> Map<String, Value> {
            super::super::read(&self.home, &self.group, "claude-1").expect("receipt")
        }
    }

    fn command(arguments: &[&str]) -> Vec<String> {
        std::iter::once("claude")
            .chain(arguments.iter().copied())
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn a_receipt_saved_before_fingerprints_were_split_still_resumes() {
        let member = Member::new();
        // Encoded outside this code, from the format in use before the split.
        const SAVED: &str = "a2a3b3725b5684ed419c7d060dd8e9202f70da928537f06e210991b79b3fca40";
        const SAVED_COMMAND: &str =
            "1a670870531a6a414b1a98742b0f4348ba8f93fd8040cfe3d2c8d079eca525ed";
        // Written as it was then, not through `record_managed`.
        let saved = json!({"v":2,"kind":"runtime_session","transport":"claude_agent_view","group_id":member.group,"actor_id":"claude-1","runtime":"claude","workspace_path":workspace_path(&member.workspace),"command_fingerprint":SAVED_COMMAND,"model":"sonnet","identity_fingerprint":SAVED,"provider_session_id":SESSION,"provider_thread_id":"","resume_command_hint":"","captured_from":"claude_agent_view_start","status":"usable","resume_eligible":true,"last_seen_at":"2026-01-01T00:00:00Z","last_resume_attempt_at":"","last_resume_attempt_id":"","last_resume_error":"","failure_count":0,"updated_at":"2026-01-01T00:00:00Z"});
        super::super::write(
            &member.home,
            &member.group,
            "claude-1",
            saved.as_object().expect("receipt"),
        )
        .expect("saved receipt");
        let command = command(&["--model", "sonnet"]);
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
        let resumes = || {
            member
                .prepare(&command, &environment)
                .expect("prepare")
                .map(|attempt| (attempt.session_id, attempt.rebuild))
        };
        assert_eq!(resumes(), Some((SESSION.to_owned(), None)));

        // The parts go beside the fingerprint, which keeps its value and its version.
        member.record(&command, &environment);
        let stored = member.receipt();
        assert_eq!(stored["v"], 2);
        assert_eq!(stored["identity_fingerprint"], SAVED);
        assert_eq!(stored["launch_parts"]["v"], 1);
        for part in ["path", "cccc_cli", "rest"] {
            assert!(stored["launch_parts"][part].is_string(), "{part}");
        }
        assert_eq!(stored["parts"]["model"], "sonnet");
        assert_eq!(resumes(), Some((SESSION.to_owned(), None)));
    }

    #[test]
    fn a_version_probe_cannot_overwrite_a_later_resume_attempt() {
        let member = Member::new();
        let command = command(&["--model", "sonnet"]);
        let env = BTreeMap::new();
        member.record(&command, &env);
        let plan = prepare_managed(
            &member.home,
            &member.group,
            "claude-1",
            &member.launch(&command, &env),
        )
        .expect("prepare")
        .expect("saved conversation");
        let later = member
            .prepare(&command, &env)
            .expect("begin")
            .expect("resume");
        assert!(plan.begin(&member.home, &member.group, "claude-1").is_err());
        assert_eq!(member.receipt()["last_resume_attempt_id"], later.attempt_id);
    }

    #[test]
    fn a_changed_account_or_store_refuses_and_keeps_the_conversation() {
        let member = Member::new();
        let command = command(&["--model", "sonnet"]);
        let environment = BTreeMap::from([("CLAUDE_CONFIG_DIR".into(), "/claude-a".into())]);
        member.record(&command, &environment);
        assert!(member.receipt().get("runner").is_none());
        assert_eq!(
            member
                .prepare(&command, &environment)
                .expect("same launch")
                .map(|attempt| attempt.session_id)
                .as_deref(),
            Some(SESSION)
        );
        let mut changed = environment.clone();
        changed.insert("CLAUDE_CONFIG_DIR".into(), "/claude-b".into());
        assert_eq!(member.refusal(&command, &changed), Some(Conflict::Storage));
        let mut signed_in = environment.clone();
        signed_in.insert("ANTHROPIC_API_KEY".into(), "replacement-key".into());
        assert_eq!(
            member.refusal(&command, &signed_in),
            Some(Conflict::Storage)
        );
        // The configuration directory compares as resolved, wherever it came from.
        let elsewhere = Member {
            config: member.config.join("elsewhere"),
            ..member
        };
        assert_eq!(
            elsewhere.refusal(&command, &environment),
            Some(Conflict::Storage)
        );
        assert_eq!(elsewhere.receipt()["provider_session_id"], SESSION);
    }

    #[test]
    fn a_changed_file_backed_launch_input_refuses() {
        let member = Member::new();
        std::fs::write(member.workspace.join("prompt.txt"), "first prompt").expect("prompt");
        let command = command(&["--system-prompt-file", "prompt.txt"]);
        let environment = BTreeMap::new();
        member.record(&command, &environment);
        assert!(
            member
                .prepare(&command, &environment)
                .expect("same input")
                .is_some()
        );
        std::fs::write(member.workspace.join("prompt.txt"), "changed prompt")
            .expect("change prompt");
        assert_eq!(
            member.refusal(&command, &environment),
            Some(Conflict::Settings)
        );
    }

    #[test]
    fn a_model_change_rebuilds_the_saved_job_and_remembers_the_attempt() {
        let member = Member::new();
        let environment = BTreeMap::new();
        member.record(&command(&["--model", "sonnet"]), &environment);
        let opus = command(&["--model=opus"]);
        let attempt = member
            .prepare(&opus, &environment)
            .expect("model change")
            .expect("same conversation");
        assert_eq!(attempt.session_id, SESSION);
        assert_eq!(
            attempt.rebuild,
            Some(Rebuild {
                models: vec!["sonnet".into()],
                cccc_moved: false,
            })
        );
        // Until a conversation is recorded, the job may carry an attempted model.
        let haiku = command(&["--model", "haiku"]);
        let attempt = member
            .prepare(&haiku, &environment)
            .expect("another change")
            .expect("same conversation");
        assert_eq!(attempt.rebuild.expect("rebuild").models, ["sonnet", "opus"]);
        let back = member
            .prepare(&command(&["--model", "sonnet"]), &environment)
            .expect("original model")
            .expect("same conversation");
        assert_eq!(
            back.rebuild.expect("rebuild").models,
            ["sonnet", "opus", "haiku"]
        );
        member.record(&haiku, &environment);
        assert!(member.receipt().get(ATTEMPTED_MODELS).is_none());
        // Removing the model would keep the job's; that needs a decision.
        assert_eq!(
            member.refusal(&command(&[]), &environment),
            Some(Conflict::Settings)
        );
    }

    #[test]
    fn what_cccc_owns_resumes_and_everything_else_refuses_with_its_reason() {
        let member = Member::new();
        let base = command(&["--model", "sonnet", "--effort", "high"]);
        let environment = BTreeMap::from([
            ("PATH".into(), "/before/bin".into()),
            ("CCCC_CLI".into(), "/before/cccc".into()),
        ]);
        member.record(&base, &environment);
        // CCCC's own switches and a moved program are not the member's settings.
        let mut normalised = base.clone();
        normalised[0] = "/opt/claude/bin/claude".into();
        normalised.push("--dangerously-skip-permissions".into());
        let same = member
            .prepare(&normalised, &environment)
            .expect("same settings")
            .expect("resume");
        assert!(!same.cold_only);
        assert_eq!(same.rebuild, None);
        let mut path = environment.clone();
        path.insert("PATH".into(), "/after/bin".into());
        let attempt = member.prepare(&base, &path).expect("PATH").expect("resume");
        assert!(attempt.cold_only);
        assert_eq!(attempt.rebuild, None);
        let mut moved = environment.clone();
        moved.insert("CCCC_CLI".into(), "/after/cccc".into());
        let attempt = member
            .prepare(&base, &moved)
            .expect("moved")
            .expect("resume");
        assert!(!attempt.cold_only);
        assert_eq!(
            attempt.rebuild,
            Some(Rebuild {
                models: vec!["sonnet".into()],
                cccc_moved: true,
            })
        );
        let mut address = environment.clone();
        address.insert("ANTHROPIC_BASE_URL".into(), "https://proxy.invalid".into());
        assert_eq!(member.refusal(&base, &address), Some(Conflict::Address));
        let mut setting = environment.clone();
        setting.insert("PROVIDER_SETTING".into(), "other".into());
        assert_eq!(member.refusal(&base, &setting), Some(Conflict::Settings));
        let effort = command(&["--model", "sonnet", "--effort", "low"]);
        assert_eq!(
            member.refusal(&effort, &environment),
            Some(Conflict::Settings)
        );
        let elsewhere = Member {
            workspace: member.workspace.join("elsewhere"),
            ..member
        };
        std::fs::create_dir(&elsewhere.workspace).expect("other workspace");
        assert_eq!(
            elsewhere.refusal(&base, &environment),
            Some(Conflict::Workspace)
        );
        // Damaged parts never fall back to the legacy comparison.
        let mut damaged = elsewhere.receipt();
        damaged.insert(Parts::KEY.into(), json!({"model":"sonnet"}));
        super::super::write(&elsewhere.home, &elsewhere.group, "claude-1", &damaged)
            .expect("damaged receipt");
        let original = Member {
            workspace: elsewhere
                .workspace
                .parent()
                .expect("workspace")
                .to_path_buf(),
            ..elsewhere
        };
        assert_eq!(
            original.refusal(&base, &environment),
            Some(Conflict::Settings)
        );
    }

    #[test]
    fn a_receipt_without_parts_resumes_only_what_its_fingerprints_explain() {
        let member = Member::new();
        let base = command(&["--model", "sonnet"]);
        let environment = BTreeMap::from([
            ("PATH".into(), "/before/bin".into()),
            ("CCCC_CLI".into(), "/before/cccc".into()),
        ]);
        member.record(&base, &environment);
        let mut legacy = member.receipt();
        legacy.remove(Parts::KEY);
        let save = |receipt: &Map<String, Value>| {
            super::super::write(&member.home, &member.group, "claude-1", receipt)
                .expect("legacy receipt")
        };
        save(&legacy);
        let opus = command(&["--model", "opus"]);
        let attempt = member
            .prepare(&opus, &environment)
            .expect("model")
            .expect("resume");
        assert_eq!(attempt.rebuild.expect("rebuild").models, ["sonnet"]);
        save(&legacy);
        let mut path = environment.clone();
        path.insert("PATH".into(), "/after/bin".into());
        assert!(
            member
                .prepare(&base, &path)
                .expect("PATH")
                .expect("resume")
                .cold_only
        );
        let mut moved = environment.clone();
        moved.insert("CCCC_CLI".into(), "/after/cccc".into());
        assert!(
            member
                .prepare(&base, &moved)
                .expect("moved")
                .expect("resume")
                .rebuild
                .expect("rebuild")
                .cccc_moved
        );
        let mut setting = environment.clone();
        setting.insert("PROVIDER_SETTING".into(), "other".into());
        assert_eq!(member.refusal(&base, &setting), Some(Conflict::Settings));
        // A split that is missing, foreign or does not explain the change.
        let current = launch_identity(&base, &path, &member.workspace)
            .expect("identity")
            .1;
        for (name, parts) in [
            ("missing", None),
            (
                "unknown version",
                Some(json!({"v":99,"path":"old","cccc_cli":"a","rest":"b"})),
            ),
            ("incomplete", Some(json!({"v":1,"path":"old"}))),
            ("explains nothing", Some(json!(current))),
        ] {
            let mut receipt = legacy.clone();
            match parts {
                Some(parts) => receipt.insert("launch_parts".into(), parts),
                None => receipt.remove("launch_parts"),
            };
            save(&receipt);
            assert_eq!(
                member.refusal(&base, &path),
                Some(Conflict::Settings),
                "{name}"
            );
        }
        // A precheck compares the workspace and command of such a receipt.
        // Its identity also covers environment that only the launch adds.
        save(&legacy);
        let config = crate::ops::codex_voice_analyst::ActorLaunchConfig {
            member_environment: BTreeMap::new(),
            workdir: member.workspace.clone(),
            group_id: member.group.clone(),
            actor_id: "claude-1".into(),
            runtime: RUNTIME,
            runtime_mode: RuntimeMode::default(),
            command: base.clone(),
            environment: setting,
        };
        assert_eq!(precheck(&member.home, &config), None);
        let model = crate::ops::codex_voice_analyst::ActorLaunchConfig {
            command: opus.clone(),
            ..config.clone()
        };
        assert_eq!(precheck(&member.home, &model), None);
        let changed = crate::ops::codex_voice_analyst::ActorLaunchConfig {
            command: command(&["--model", "sonnet", "--effort", "high"]),
            ..config.clone()
        };
        assert_eq!(precheck(&member.home, &changed), Some(Conflict::Settings));
        let config = crate::ops::codex_voice_analyst::ActorLaunchConfig {
            workdir: member.workspace.join("elsewhere"),
            ..config
        };
        assert_eq!(precheck(&member.home, &config), Some(Conflict::Workspace));
    }
}
