use cccc_contracts::utc_now;
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub(crate) mod adapter;
pub(crate) mod antigravity;
pub(crate) use adapter::{check_adapter, check_grok_terminal};
mod claude;
mod codex;
pub use codex::{CodexAppThread, CodexLaunch, prepare_codex_app_thread, record_codex_app_thread};
pub(crate) use codex::{
    confirm as confirm_codex_resume, reasoning_effort as codex_reasoning_effort,
};
pub(crate) mod decision;
mod grok;
#[cfg(test)]
mod grok_tests;
pub(crate) mod native_acp;
pub(crate) mod omp;
mod opencode;
pub(crate) mod paths;
pub(crate) use opencode::valid_opencode_session_id;
pub(crate) use paths::retire_all;
pub(crate) mod pi;
mod refusal;
pub(crate) use refusal::clear as clear_refusal;
mod replaced;
pub(crate) mod resume_failure;
pub use claude::{
    ClaudeLaunch, ResumeBlocked as ClaudeResumeBlocked,
    is_resume_blocked as is_claude_resume_blocked,
    prepare_managed as prepare_claude_managed_session,
    record_managed as record_claude_managed_session,
    record_resume_failure as record_claude_resume_failure,
    retry_failed_resume as retry_failed_claude_resume,
};
pub use grok::{
    GrokLaunch, GrokWorkspaceKey, grok_provider_cwd, record_managed as record_grok_managed_session,
    terminal_selects_session as grok_terminal_selects_session,
};
pub use opencode::{
    prepare_managed as prepare_opencode_managed_session,
    record_managed as record_opencode_managed_session,
};

const NO_RESUME_VALUES: [&str; 4] = ["0", "false", "no", "off"];
const MANAGED_RECORD_VERSION: u64 = 2;
const CODEX_MANAGED_TRANSPORT: &str = "codex_app_server";

/// Validate a saved conversation before running the CLI, but do not record
/// an attempt until its version check has passed.
pub(crate) struct ResumePlan<T> {
    runtime: cccc_contracts::ActorRuntime,
    original: Map<String, Value>,
    updated: Map<String, Value>,
    attempt: T,
}

impl<T> ResumePlan<T> {
    pub(crate) fn begin(self, home: &HomeLayout, group: &str, actor: &str) -> std::io::Result<T> {
        let slot = paths::slot(home, group, actor, self.runtime, None)?;
        // A delayed probe must never put a superseded receipt back.
        if slot.document.as_ref() != Some(&self.original) {
            return Err(decision::Conflict::Settings.into_io());
        }
        slot.save(home, group, actor, self.updated, false)?;
        Ok(self.attempt)
    }
}

pub fn remove(home: &HomeLayout, group_id: &str, actor_id: &str) -> std::io::Result<()> {
    paths::selected(home, group_id, actor_id, None)?.remove(home, group_id, actor_id)
}

pub fn snapshot(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> std::io::Result<Option<Map<String, Value>>> {
    Ok(paths::selected(home, group_id, actor_id, None)?.document)
}

pub fn restore_snapshot(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    snapshot: Option<&Map<String, Value>>,
) -> std::io::Result<()> {
    if let Some(document) = snapshot {
        paths::selected(home, group_id, actor_id, None)?.save(
            home,
            group_id,
            actor_id,
            document.clone(),
            false,
        )
    } else {
        remove(home, group_id, actor_id)
    }
}

/// Called once a managed launch is attached. A notice that cannot be written
/// is only logged: the start already succeeded, and the receipt keeps the fact.
pub(crate) fn announce_replaced(home: &HomeLayout, group_id: &str, actor_id: &str) {
    let Ok(path) = selected_path(home, group_id, actor_id) else {
        return;
    };
    let Some(noted) = replaced::take_unannounced(&path) else {
        return;
    };
    let appended = GroupStore::new(home.clone())
        .and_then(|store| store.ledger_path(group_id))
        .and_then(|ledger| {
            cccc_core::ledger::append(&ledger, &replaced::notice(group_id, actor_id, &noted))
        });
    if let Err(error) = appended {
        tracing::warn!(%error, %group_id, %actor_id, "failed to record that a saved conversation was not resumed");
    }
}

/// When the member's saved-conversation note was last written; `Null` when it has none.
pub(crate) fn replaced_at(home: &HomeLayout, group_id: &str, actor_id: &str) -> Value {
    actor_fields(home, group_id, actor_id)
        .remove("runtime_session_replaced_at")
        .unwrap_or(Value::Null)
}

/// What a start that began a new conversation instead of the saved one tells the person who
/// started it: the note written since `before`, with its reasons and the user-facing sentence.
pub(crate) fn replaced_since(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    before: &Value,
) -> Option<Value> {
    let mut fields = actor_fields(home, group_id, actor_id);
    let at = fields.remove("runtime_session_replaced_at")?;
    if !at.is_string() || &at == before {
        return None;
    }
    let reasons = fields
        .remove("runtime_session_replaced_reasons")
        .filter(Value::is_array)
        .unwrap_or_else(|| serde_json::json!([]));
    let message = replaced::message(actor_id, &reasons);
    Some(serde_json::json!({"at": at, "reasons": reasons, "message": message}))
}

pub fn actor_fields(home: &HomeLayout, group_id: &str, actor_id: &str) -> Map<String, Value> {
    receipt_fields(paths::selected(home, group_id, actor_id, None))
}

/// Also says why the member's last start was refused, while that still applies.
pub(super) fn listed_actor_fields(
    home: &HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &cccc_contracts::Actor,
) -> Map<String, Value> {
    let slot = paths::selected(home, &group.group_id, &actor.id, Some(actor));
    let refused = refusal::reason(
        home,
        group,
        actor,
        slot.as_ref().ok().and_then(|slot| slot.document.as_ref()),
    );
    let mut fields = receipt_fields(slot);
    fields.insert(refusal::FIELD.into(), refused);
    fields
}

fn receipt_fields(slot: std::io::Result<paths::Slot>) -> Map<String, Value> {
    let acp = slot.as_ref().ok().and_then(|s| s.acp);
    let receipt = slot
        .ok()
        .and_then(|s| s.document)
        .map(Value::Object)
        .unwrap_or_default();
    let mut fields = if let Some(runtime) = acp.filter(|_| receipt["status"] != "resume_failed") {
        let usable = if runtime == cccc_contracts::ActorRuntime::Antigravity {
            receipt.is_object()
        } else {
            receipt["attempted"] == true
        };
        Map::from_iter([
            (
                "runtime_session_status".into(),
                if usable { json!("usable") } else { Value::Null },
            ),
            ("runtime_session_resume_eligible".into(), json!(usable)),
            ("runtime_session_last_resume_error".into(), Value::Null),
        ])
    } else {
        let empty = Map::new();
        let document = receipt.as_object().unwrap_or(&empty);
        Map::from_iter([
            (
                "runtime_session_status".into(),
                nullable_string(document, "status"),
            ),
            (
                "runtime_session_resume_eligible".into(),
                document
                    .get("resume_eligible")
                    .cloned()
                    .filter(Value::is_boolean)
                    .unwrap_or(Value::Null),
            ),
            (
                "runtime_session_last_resume_error".into(),
                nullable_string(document, "last_resume_error"),
            ),
        ])
    };
    fields.extend(replaced::actor_fields(&receipt));
    fields
}

fn selected_path(home: &HomeLayout, group: &str, actor: &str) -> std::io::Result<PathBuf> {
    Ok(paths::selected(home, group, actor, None)?.path)
}

#[cfg(test)]
fn read(home: &HomeLayout, group_id: &str, actor_id: &str) -> std::io::Result<Map<String, Value>> {
    let value: Value = cccc_core::fs::read_json(&path(home, group_id, actor_id)?)?;
    value
        .as_object()
        .cloned()
        .ok_or_else(|| std::io::Error::other("runtime session document is not an object"))
}

#[cfg(test)]
fn write(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    document: &Map<String, Value>,
) -> std::io::Result<()> {
    cccc_core::fs::write_json(&path(home, group_id, actor_id)?, document)
}

fn path(home: &HomeLayout, group_id: &str, actor_id: &str) -> std::io::Result<PathBuf> {
    let safe_actor_id = actor_id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        || (!actor_id.is_empty()
            && !actor_id.contains(['/', '\\'])
            && actor_id != "."
            && actor_id != "..");
    if !safe_actor_id {
        return Err(std::io::Error::other("invalid actor id"));
    }
    Ok(GroupStore::new(home.clone())?
        .state_dir(group_id)?
        .join("runtime_sessions")
        .join(format!("{actor_id}.json")))
}

fn command_fingerprint(command: &[String]) -> String {
    let raw = serde_json::to_vec(&json!({"argv":command})).unwrap_or_default();
    format!("{:x}", Sha256::digest(raw))
}

fn app_thread_command_fingerprint(command: &[String]) -> String {
    let stable = stable_app_thread_command(command);
    let raw = serde_json::to_vec(&json!({"argv":stable})).unwrap_or_default();
    format!("{:x}", Sha256::digest(raw))
}

fn codex_identity_fingerprint(
    command: &[String],
    environment: &std::collections::BTreeMap<String, String>,
) -> String {
    cccc_core::codex_voice_settings::ResolvedAgentRuntime {
        runtime: cccc_contracts::ActorRuntime::Codex,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: command.to_vec(),
        environment: environment.clone(),
    }
    .identity_fingerprint()
}

fn stable_app_thread_command(command: &[String]) -> Vec<String> {
    if command.len() < 2
        || Path::new(&command[0])
            .file_name()
            .and_then(|value| value.to_str())
            != Some("codex")
        || command[1] != "app-server"
    {
        return command.to_vec();
    }
    let mut stable = Vec::with_capacity(command.len());
    let mut skip_next = false;
    for item in command {
        if skip_next {
            skip_next = false;
        } else if item == "--listen" {
            stable.push(item.clone());
            skip_next = true;
        } else if item.starts_with("--listen=") {
            stable.push("--listen".into());
        } else {
            stable.push(item.clone());
        }
    }
    stable
}

fn model_from_command(command: &[String]) -> String {
    for (index, item) in command.iter().enumerate() {
        if matches!(item.as_str(), "-m" | "--model") {
            return command.get(index + 1).cloned().unwrap_or_default();
        }
        if let Some(model) = item.strip_prefix("--model=") {
            return model.trim().to_owned();
        }
    }
    String::new()
}

fn valid_session_id(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok()
}

fn workspace_path(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

tokio::task_local! {
    /// The resume setting of the managed launch being prepared. A session owner
    /// starts with a cleared environment, so it takes the value the controller
    /// sent with this member's Start; elsewhere the process environment decides.
    pub(crate) static LAUNCH_RESUME: bool;
}

pub(crate) fn resume_enabled() -> bool {
    LAUNCH_RESUME
        .try_with(|enabled| *enabled)
        .unwrap_or_else(|_| resume_setting(std::env::var("CCCC_RUNTIME_RESUME").ok().as_deref()))
}

fn resume_setting(value: Option<&str>) -> bool {
    value
        .is_none_or(|value| !NO_RESUME_VALUES.contains(&value.trim().to_ascii_lowercase().as_str()))
}

/// A retained owner starts with a clean environment. The controller's setting
/// sent with this member's Start, not the provider profile, decides. Claude's
/// host snapshot is filtered, so the setting also travels on its own.
pub(crate) fn actor_resume_enabled(group: &str, actor: &str) -> bool {
    if let Some(enabled) = crate::session_owner::launch_resume(group, actor) {
        return enabled;
    }
    match crate::session_owner::launch_environment(group, actor) {
        Some(host) => resume_setting(host.get("CCCC_RUNTIME_RESUME").map(String::as_str)),
        None => resume_enabled(),
    }
}

/// Whether starting `actor` now would be refused for a changed setting, found
/// before anything is stopped, written or started. `None` when nothing is
/// known to refuse it: the launch then decides and reports its own errors.
/// `stored_private` is false for a switch that clears the private values
/// stored for the member before it launches.
pub(crate) fn precheck(
    home: &HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &cccc_contracts::Actor,
    stored_private: bool,
) -> Option<decision::Conflict> {
    use cccc_contracts::ActorRuntime;
    if !resume_enabled() {
        return None;
    }
    // The member as its launch prepares it: secrets, a Hermes profile.
    let (launch, cwd) =
        super::actor_runtime::inspect_launch_actor(home, group, actor, stored_private).ok()?;
    let (group_id, actor_id) = (group.group_id.as_str(), launch.id.as_str());
    let result = if super::local_headless::supports(&launch) {
        let (config, inherit_process_path) =
            super::local_headless::precheck_config(home, group, &launch, &cwd);
        match config.runtime {
            ActorRuntime::Codex => {
                let arguments =
                    super::codex_voice_analyst::codex_member_arguments(&config.command).ok()?;
                let document =
                    paths::read(home, group_id, actor_id, ActorRuntime::Codex).ok()??;
                // Resolve the program only for a whole-command receipt or
                // when an old address digest needs the command as evidence.
                if document.contains_key(decision::Parts::KEY) {
                    let preview =
                        CodexLaunch::new(&config.workdir, &[], &arguments, &config.environment)
                            .with_member_environment(&config.member_environment);
                    let conflict = codex::precheck(&document, &preview);
                    if conflict != Some(decision::Conflict::Address) {
                        return conflict;
                    }
                }
                let server = super::local_headless::legacy_codex_server(
                    &launch,
                    &config,
                    inherit_process_path,
                )
                .unwrap_or_default();
                let launch =
                    CodexLaunch::new(&config.workdir, &server, &arguments, &config.environment)
                        .with_member_environment(&config.member_environment);
                return codex::precheck(&document, &launch);
            }
            ActorRuntime::Claude => return claude::precheck(home, &config),
            _ => check_adapter(home, &config),
        }
    } else if launch.runtime == ActorRuntime::Omp {
        omp::check(home, group_id, &launch, &cwd).map(drop)
    } else if launch.runtime == ActorRuntime::Grok {
        check_grok_terminal(
            home,
            group_id,
            actor_id,
            &cwd,
            &super::local_headless::terminal_command(&launch),
            &launch.env,
        )
    } else {
        return None;
    };
    result.err().and_then(|error| decision::refused(&error))
}

/// `precheck` of the stored member, noting the outcome for the member listing.
pub(crate) fn precheck_and_note(
    home: &HomeLayout,
    group: &cccc_core::GroupDoc,
    actor: &cccc_contracts::Actor,
) -> Option<decision::Conflict> {
    let Some(conflict) = precheck(home, group, actor, true) else {
        refusal::clear(&group.group_id, &actor.id);
        return None;
    };
    refusal::note(home, group, &actor.id, conflict);
    Some(conflict)
}

/// Note a launch the saved conversation refused after its precheck passed.
pub(crate) fn note_refused_launch(
    home: &HomeLayout,
    group: &cccc_core::GroupDoc,
    actor_id: &str,
    error: &std::io::Error,
) {
    if let Some(conflict) = decision::refused(error) {
        refusal::note(home, group, actor_id, conflict);
    }
}

fn string(document: &Map<String, Value>, key: &str) -> String {
    document
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn nullable_string(document: &Map<String, Value>, key: &str) -> Value {
    let value = string(document, key);
    if value.is_empty() {
        Value::Null
    } else {
        Value::String(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_launch_reads_its_own_resume_setting() {
        // Two launches interleave on one thread; each sees only its own value.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime");
        let (first_ready, first_wait) = tokio::sync::oneshot::channel::<()>();
        let (second_ready, second_wait) = tokio::sync::oneshot::channel::<()>();
        let seen = runtime.block_on(async {
            let off = LAUNCH_RESUME.scope(false, async {
                let before = resume_enabled();
                first_ready.send(()).expect("first ready");
                second_wait.await.expect("second ready");
                (before, resume_enabled())
            });
            let on = LAUNCH_RESUME.scope(true, async {
                first_wait.await.expect("first ready");
                let value = resume_enabled();
                second_ready.send(()).expect("second ready");
                value
            });
            tokio::join!(off, on)
        });
        assert_eq!(seen, ((false, false), true));
    }

    #[test]
    fn both_hermes_modes_reset_only_their_acp_receipt() {
        use cccc_contracts::{Actor, ActorRuntime, RuntimeMode};
        let (_temp, home, group_id, _) = fixture();
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.load(&group_id).expect("group");
        let mut actor = Actor::new("worker");
        actor.runtime = ActorRuntime::Hermes;
        cccc_core::actors::add(&mut group, actor).expect("add Hermes");
        let shared = path(&home, &group_id, "worker").expect("shared path");
        let hermes = native_acp::receipt_path(&home, &group_id, "worker", ActorRuntime::Hermes)
            .expect("Hermes receipt");
        let other = json!({"provider_session_id":"other"});
        let saved = json!({"provider_session_id":"previous","attempted":true});
        cccc_core::fs::write_json(&shared, &other).expect("seed other runtime");
        cccc_core::fs::write_json(&hermes, &saved).expect("seed Hermes");
        for mode in [RuntimeMode::Default, RuntimeMode::Acp] {
            let actor = group
                .actors
                .iter_mut()
                .find(|a| a.id == "worker")
                .expect("worker");
            actor.runtime_mode = mode;
            actor.runner = actor.runtime.runner_for(mode);
            store.save(&group).expect("save mode");
            let fields = actor_fields(&home, &group_id, "worker");
            assert_eq!(fields["runtime_session_resume_eligible"], true);
            let before = snapshot(&home, &group_id, "worker").expect("snapshot");
            assert_eq!(before.as_ref(), saved.as_object());
            remove(&home, &group_id, "worker").expect("new session");
            assert!(!hermes.exists());
            assert_eq!(
                read(&home, &group_id, "worker").expect("other runtime")["provider_session_id"],
                "other"
            );
            restore_snapshot(&home, &group_id, "worker", before.as_ref())
                .expect("roll back failed launch");
            assert_eq!(
                cccc_core::fs::read_json::<Value>(&hermes).expect("restored"),
                saved
            );
        }
    }

    #[test]
    fn receipt_selection_uses_current_linked_profile_and_preserves_other_surface() {
        for runtime in [
            cccc_contracts::ActorRuntime::Antigravity,
            cccc_contracts::ActorRuntime::Auggie,
            cccc_contracts::ActorRuntime::Kimi,
            cccc_contracts::ActorRuntime::Copilot,
            cccc_contracts::ActorRuntime::Devin,
        ] {
            let (_temp, home, group_id, _cwd) = fixture();
            let store = GroupStore::new(home.clone()).expect("store");
            let profiles = cccc_core::profiles::ProfileStore::new(home.clone()).expect("profiles");
            profiles
                .upsert(
                    json!({"id":"linked","runtime":"codex"})
                        .as_object()
                        .expect("profile")
                        .clone(),
                    None,
                )
                .expect("profile");
            let mut group = store.load(&group_id).expect("group");
            let mut actor = cccc_contracts::Actor::new("linked-worker");
            actor.profile_id = "linked".into();
            cccc_core::actors::add(&mut group, actor).expect("actor");
            store.save(&group).expect("save");
            let member = group
                .actors
                .iter()
                .find(|a| a.id == "linked-worker")
                .expect("linked worker");
            let eligible = || {
                listed_actor_fields(&home, &group, member)["runtime_session_resume_eligible"]
                    .as_bool()
                    .expect("resume eligibility")
            };
            let generic = json!({"runtime":"codex","provider_session_id":"native-old","resume_eligible":false});
            cccc_core::fs::write_json(
                &path(&home, &group_id, "linked-worker").expect("generic path"),
                &generic,
            )
            .expect("generic receipt");
            assert!(!eligible());
            profiles
                .upsert(
                    json!({"id":"linked","runtime":runtime,"runtime_mode":"acp"})
                        .as_object()
                        .expect("profile")
                        .clone(),
                    None,
                )
                .expect("changed profile");
            let acp = json!({"provider_session_id":"acp-old","attempted":true});
            let acp_path = selected_path(&home, &group_id, "linked-worker").expect("ACP path");
            cccc_core::fs::write_json(&acp_path, &acp).expect("ACP receipt");
            assert!(eligible());
            assert_eq!(
                snapshot(&home, &group_id, "linked-worker")
                    .expect("snapshot")
                    .expect("receipt")["provider_session_id"],
                "acp-old"
            );
            remove(&home, &group_id, "linked-worker").expect("new session remove");
            assert!(!acp_path.exists());
            assert!(!eligible());
            assert_eq!(
                read(&home, &group_id, "linked-worker").expect("native receipt")["provider_session_id"],
                "native-old"
            );
            restore_snapshot(&home, &group_id, "linked-worker", acp.as_object())
                .expect("restore failed launch");
            assert_eq!(
                snapshot(&home, &group_id, "linked-worker")
                    .expect("snapshot")
                    .expect("receipt")["provider_session_id"],
                "acp-old"
            );
        }
    }

    fn fixture() -> (tempfile::TempDir, HomeLayout, String, PathBuf) {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("runtime session", "")
            .expect("group");
        let cwd = temp.path().join("repo");
        std::fs::create_dir(&cwd).expect("cwd");
        (temp, home, group.group_id, cwd)
    }

    fn app_thread_command() -> Vec<String> {
        vec![
            "codex".into(),
            "app-server".into(),
            "--listen".into(),
            "stdio://".into(),
        ]
    }

    #[test]
    fn app_thread_fingerprint_normalizes_only_the_listen_target() {
        let stdio = app_thread_command();
        let websocket = vec![
            "codex".into(),
            "app-server".into(),
            "--listen=ws://127.0.0.1:12345".into(),
        ];
        assert_eq!(
            app_thread_command_fingerprint(&stdio),
            app_thread_command_fingerprint(&websocket)
        );
    }
}
