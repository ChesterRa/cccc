use cccc_contracts::utc_now;
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub(crate) mod antigravity;
mod claude;
mod grok;
#[cfg(test)]
mod grok_tests;
pub(crate) mod native_acp;
mod opencode;
pub(crate) use opencode::valid_opencode_session_id;
pub(crate) mod pi;
mod replaced;
pub(crate) mod resume_failure;
pub use claude::{
    ResumeBlocked as ClaudeResumeBlocked, is_resume_blocked as is_claude_resume_blocked,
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

pub fn prepare_codex_app_thread(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    cwd: &Path,
    command: &[String],
    environment: &std::collections::BTreeMap<String, String>,
) -> std::io::Result<Option<resume_failure::ResumeAttempt>> {
    if !resume_enabled() {
        return Ok(None);
    }
    let Ok(mut document) = read(home, group_id, actor_id) else {
        return Ok(None);
    };
    if document.get("v").and_then(Value::as_u64) != Some(MANAGED_RECORD_VERSION)
        || string(&document, "kind") != "runtime_session"
        || string(&document, "transport") != CODEX_MANAGED_TRANSPORT
        || string(&document, "runtime") != "codex"
        || string(&document, "workspace_path") != workspace_path(cwd)
        || !codex_command_matches(&document, command)
        || string(&document, "identity_fingerprint")
            != codex_identity_fingerprint(command, environment)
        || !string(&document, "provider_session_id").is_empty()
    {
        return Ok(None);
    }
    let thread_id = string(&document, "provider_thread_id");
    if thread_id.is_empty() {
        return Ok(None);
    }
    let attempt = resume_failure::begin(&mut document, thread_id)?;
    write(home, group_id, actor_id, &document)?;
    Ok(attempt)
}

pub struct CodexAppThread<'a> {
    pub id: &'a str,
    pub resumed: bool,
}

pub fn record_codex_app_thread(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    cwd: &Path,
    command: &[String],
    environment: &std::collections::BTreeMap<String, String>,
    thread: CodexAppThread<'_>,
) -> std::io::Result<()> {
    let thread_id = thread.id;
    if !resume_enabled() {
        return Ok(());
    }
    if thread_id.trim().is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty Codex app-server thread id",
        ));
    }
    let now = utc_now();
    let (resume_command, model) = codex_resume_command(command);
    let document = Map::from_iter([
        ("v".into(), json!(MANAGED_RECORD_VERSION)),
        ("kind".into(), json!("runtime_session")),
        ("transport".into(), json!(CODEX_MANAGED_TRANSPORT)),
        ("group_id".into(), json!(group_id)),
        ("actor_id".into(), json!(actor_id)),
        ("runtime".into(), json!("codex")),
        ("workspace_path".into(), json!(workspace_path(cwd))),
        (
            "command_fingerprint".into(),
            json!(app_thread_command_fingerprint(command)),
        ),
        (
            "resume_command_fingerprint".into(),
            json!(app_thread_command_fingerprint(&resume_command)),
        ),
        ("model".into(), json!(model)),
        (
            "identity_fingerprint".into(),
            json!(codex_identity_fingerprint(command, environment)),
        ),
        ("provider_session_id".into(), json!("")),
        ("provider_thread_id".into(), json!(thread_id.trim())),
        ("resume_command_hint".into(), json!("")),
        (
            "captured_from".into(),
            json!(if thread.resumed {
                "app_server_thread_resume"
            } else {
                "app_server_thread_start"
            }),
        ),
        ("status".into(), json!("usable")),
        ("resume_eligible".into(), json!(true)),
        ("last_seen_at".into(), json!(now)),
        ("last_resume_attempt_at".into(), json!("")),
        ("last_resume_error".into(), json!("")),
        ("failure_count".into(), json!(0)),
        ("updated_at".into(), json!(utc_now())),
    ]);
    write_recorded(home, group_id, actor_id, document)
}

pub fn remove(home: &HomeLayout, group_id: &str, actor_id: &str) -> std::io::Result<()> {
    let path = selected_path(home, group_id, actor_id)?;
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn snapshot(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> std::io::Result<Option<Map<String, Value>>> {
    let session_path = selected_path(home, group_id, actor_id)?;
    if !session_path.exists() {
        return Ok(None);
    }
    let value: Value = cccc_core::fs::read_json(&session_path)?;
    value
        .as_object()
        .cloned()
        .map(Some)
        .ok_or_else(|| std::io::Error::other("runtime session receipt is not an object"))
}

pub fn restore_snapshot(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    snapshot: Option<&Map<String, Value>>,
) -> std::io::Result<()> {
    if let Some(document) = snapshot {
        cccc_core::fs::write_json(&selected_path(home, group_id, actor_id)?, document)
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
    let acp = selected_acp(home, group_id, actor_id).ok().flatten();
    receipt_fields(home, group_id, actor_id, acp)
}

/// The listing already loaded the group. Resolve the profile and receipt for that row.
pub(super) fn listed_actor_fields(
    home: &HomeLayout,
    group_id: &str,
    actor: &cccc_contracts::Actor,
) -> Map<String, Value> {
    let acp = acp_for_actor(home, actor).ok().flatten();
    receipt_fields(home, group_id, &actor.id, acp)
}

fn receipt_fields(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    acp: Option<cccc_contracts::ActorRuntime>,
) -> Map<String, Value> {
    let path = surface_path(home, group_id, actor_id, acp);
    let receipt = path
        .as_ref()
        .ok()
        .and_then(|path| cccc_core::fs::read_json::<Value>(path).ok())
        .unwrap_or_default();
    let mut fields = if let Some(runtime) = acp {
        let usable = if runtime == cccc_contracts::ActorRuntime::Antigravity {
            path.is_ok_and(|path| path.is_file())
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

fn selected_acp(
    home: &HomeLayout,
    group: &str,
    actor: &str,
) -> std::io::Result<Option<cccc_contracts::ActorRuntime>> {
    let group = GroupStore::new(home.clone())?.load(group)?;
    let Some(actor) = group.actors.iter().find(|item| item.id == actor) else {
        return Ok(None);
    };
    acp_for_actor(home, actor)
}

fn acp_for_actor(
    home: &HomeLayout,
    actor: &cccc_contracts::Actor,
) -> std::io::Result<Option<cccc_contracts::ActorRuntime>> {
    let effective = super::actor_profile_runtime::resolve(home, actor)
        .map_err(|error| std::io::Error::other(error.message))?;
    // Hermes's default terminal and ACP both use its ACP receipt.
    // Grok stores both modes at the shared path.
    Ok((effective.runtime != cccc_contracts::ActorRuntime::Grok
        && super::actor_runtime::uses_acp_launch(&effective))
    .then_some(effective.runtime))
}

fn selected_path(home: &HomeLayout, group: &str, actor: &str) -> std::io::Result<PathBuf> {
    surface_path(home, group, actor, selected_acp(home, group, actor)?)
}

/// The receipt of the surface the Actor currently runs on: an ACP runtime
/// keeps its own file beside the shared one.
fn surface_path(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    acp: Option<cccc_contracts::ActorRuntime>,
) -> std::io::Result<PathBuf> {
    match acp {
        Some(cccc_contracts::ActorRuntime::Antigravity) => {
            antigravity::receipt_path(home, group, actor)
        }
        Some(runtime) => native_acp::receipt_path(home, group, actor, runtime),
        None => path(home, group, actor),
    }
}

fn read(home: &HomeLayout, group_id: &str, actor_id: &str) -> std::io::Result<Map<String, Value>> {
    let value: Value = cccc_core::fs::read_json(&path(home, group_id, actor_id)?)?;
    value
        .as_object()
        .cloned()
        .ok_or_else(|| std::io::Error::other("runtime session document is not an object"))
}

fn write(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    document: &Map<String, Value>,
) -> std::io::Result<()> {
    cccc_core::fs::write_json(&path(home, group_id, actor_id)?, document)
}

/// Persist the receipt of the conversation a launch now uses.
fn write_recorded(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    document: Map<String, Value>,
) -> std::io::Result<()> {
    replaced::write_recorded(&path(home, group_id, actor_id)?, Value::Object(document))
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
    command_fingerprint(&stable_app_thread_command(command))
}

fn codex_command_matches(document: &Map<String, Value>, command: &[String]) -> bool {
    // Older v2 receipts only prove an exact command match. A successful launch
    // writes both fingerprints, keeping the full one for older daemons.
    match document.get("resume_command_fingerprint") {
        Some(saved) => *saved == app_thread_command_fingerprint(&codex_resume_command(command).0),
        None => string(document, "command_fingerprint") == app_thread_command_fingerprint(command),
    }
}

/// Keep the executable and every launch setting a resumed thread would not
/// see. Only `-m`/`--model` reaches `thread/resume` as `params.model`; a
/// `-c model=` or `model_reasoning_effort=` override stays in the fingerprint
/// so a change that cannot reach the next request falls back to an exact
/// command match and a fresh thread.
fn codex_resume_command(command: &[String]) -> (Vec<String>, String) {
    let mut resume = Vec::with_capacity(command.len());
    let mut model = None;
    let mut configured_model = "";
    let mut args = command.iter();
    resume.extend(args.next().cloned());
    while let Some(arg) = args.next() {
        let value = match arg.as_str() {
            "-m" | "--model" | "-c" | "--config" | "-p" | "--profile" | "--enable"
            | "--disable" | "--local-provider" | "--listen" => args.next(),
            _ => None,
        };
        let option = value
            .map(|value| (arg.as_str(), value.as_str()))
            .or_else(|| arg.split_once('='));
        match option {
            Some(("-m" | "--model", name)) => {
                model = Some(name);
                continue;
            }
            Some(("-c" | "--config", config)) => {
                if let Some((key, setting)) = config.split_once('=')
                    && key.trim() == "model"
                {
                    configured_model = setting.trim().trim_matches(['"', '\'']);
                }
            }
            _ => {}
        }
        resume.push(arg.clone());
        resume.extend(value.cloned());
    }
    (resume, model.unwrap_or(configured_model).to_owned())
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

fn resume_enabled() -> bool {
    resume_setting(std::env::var("CCCC_RUNTIME_RESUME").ok().as_deref())
}

fn resume_setting(value: Option<&str>) -> bool {
    value
        .is_none_or(|value| !NO_RESUME_VALUES.contains(&value.trim().to_ascii_lowercase().as_str()))
}

/// A retained owner starts with a clean environment. The controller's launch
/// snapshot, not the provider profile, owns the global resume setting.
pub(super) fn actor_resume_enabled(group: &str, actor: &str) -> bool {
    match crate::session_owner::launch_environment(group, actor) {
        Some(host) => resume_setting(host.get("CCCC_RUNTIME_RESUME").map(String::as_str)),
        None => resume_enabled(),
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
                listed_actor_fields(&home, &group_id, member)["runtime_session_resume_eligible"]
                    .as_bool()
                    .expect("resume eligibility")
            };
            let generic = json!({"provider_session_id":"native-old","resume_eligible":false});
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
    fn records_managed_codex_app_thread_metadata() {
        let (_temp, home, group_id, cwd) = fixture();
        let command = app_thread_command();
        let environment =
            std::collections::BTreeMap::from([("CODEX_HOME".into(), "/tmp/codex-a".into())]);

        record_codex_app_thread(
            &home,
            &group_id,
            "peer1",
            &cwd,
            &command,
            &environment,
            CodexAppThread {
                id: "thread-1",
                resumed: false,
            },
        )
        .expect("record app thread");

        let stored = read(&home, &group_id, "peer1").expect("stored metadata");
        assert_eq!(stored["v"], MANAGED_RECORD_VERSION);
        assert_eq!(stored["transport"], CODEX_MANAGED_TRANSPORT);
        assert!(stored.get("runner").is_none());
        assert_eq!(stored["provider_session_id"], "");
        assert_eq!(stored["provider_thread_id"], "thread-1");
        assert_eq!(stored["captured_from"], "app_server_thread_start");
        assert_eq!(stored["status"], "usable");
        assert_eq!(stored["resume_eligible"], true);
        assert_eq!(
            stored["command_fingerprint"],
            "e21da22b1aea2a44604536594c24efbfc4eabe61a03b833c6cb64b09f13ecad4"
        );

        record_codex_app_thread(
            &home,
            &group_id,
            "peer2",
            &cwd,
            &command,
            &environment,
            CodexAppThread {
                id: "thread-2",
                resumed: true,
            },
        )
        .expect("record resumed app thread");
        let resumed = read(&home, &group_id, "peer2").expect("stored resumed metadata");
        assert_eq!(resumed["provider_thread_id"], "thread-2");
        assert_eq!(resumed["captured_from"], "app_server_thread_resume");
    }

    #[test]
    fn prepares_codex_app_thread_only_when_contract_and_identity_match() {
        let (_temp, home, group_id, cwd) = fixture();
        let command = app_thread_command();
        let environment =
            std::collections::BTreeMap::from([("CODEX_HOME".into(), "/tmp/codex-a".into())]);
        record_codex_app_thread(
            &home,
            &group_id,
            "peer1",
            &cwd,
            &command,
            &environment,
            CodexAppThread {
                id: "thread-1",
                resumed: false,
            },
        )
        .expect("record");

        let prepared =
            prepare_codex_app_thread(&home, &group_id, "peer1", &cwd, &command, &environment)
                .expect("prepare app thread");

        assert_eq!(
            prepared.as_ref().map(|attempt| attempt.session_id.as_str()),
            Some("thread-1")
        );
        let stored = read(&home, &group_id, "peer1").expect("stored metadata");
        assert!(
            stored["last_resume_attempt_at"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
        );

        let changed_environment =
            std::collections::BTreeMap::from([("CODEX_HOME".into(), "/tmp/codex-b".into())]);
        assert!(
            prepare_codex_app_thread(
                &home,
                &group_id,
                "peer1",
                &cwd,
                &command,
                &changed_environment,
            )
            .expect("changed identity")
            .is_none()
        );

        let mut legacy = read(&home, &group_id, "peer1").expect("receipt");
        legacy.insert("v".into(), json!(1));
        legacy.remove("transport");
        write(&home, &group_id, "peer1", &legacy).expect("legacy receipt");
        assert!(
            prepare_codex_app_thread(&home, &group_id, "peer1", &cwd, &command, &environment)
                .expect("legacy receipt")
                .is_none()
        );
    }

    fn codex_command(options: &[&str]) -> Vec<String> {
        let mut command = app_thread_command();
        command.splice(1..1, options.iter().map(|item| (*item).to_owned()));
        command
    }

    #[test]
    fn codex_resumes_only_across_changes_the_resume_request_carries() {
        let (_temp, home, group, cwd) = fixture();
        let env = Default::default();
        let record = |options: &[&str], id: &str, resumed| {
            record_codex_app_thread(
                &home,
                &group,
                "peer",
                &cwd,
                &codex_command(options),
                &env,
                CodexAppThread { id, resumed },
            )
            .expect("record");
        };
        let prepare = |options: &[&str]| {
            prepare_codex_app_thread(&home, &group, "peer", &cwd, &codex_command(options), &env)
                .expect("prepare")
                .map(|attempt| attempt.session_id)
        };
        record(
            &[
                "-m",
                "old",
                "-c",
                "model=\"old\"",
                "-c",
                "model_reasoning_effort=high",
            ],
            "saved",
            false,
        );
        // `-m`/`--model` reaches `thread/resume` as `params.model`, so a model
        // flag change resumes the saved thread with the new model.
        for options in [
            &[
                "-m",
                "new",
                "-c",
                "model=\"old\"",
                "-c",
                "model_reasoning_effort=high",
            ][..],
            &[
                "--model",
                "new",
                "-c",
                "model=\"old\"",
                "-c",
                "model_reasoning_effort=high",
            ],
            &[
                "--model=new",
                "-c",
                "model=\"old\"",
                "-c",
                "model_reasoning_effort=high",
            ],
            &[
                "-m",
                "old",
                "-c",
                "model=\"old\"",
                "-c",
                "model_reasoning_effort=high",
            ],
        ] {
            assert_eq!(prepare(options).as_deref(), Some("saved"), "{options:?}");
        }
        // `-c model=` and `model_reasoning_effort=` never reach the resumed
        // thread's next request, so changing them needs an exact command match.
        for options in [
            &[
                "-m",
                "old",
                "-c",
                "model=\"old\"",
                "-c",
                "model_reasoning_effort=low",
            ][..],
            &[
                "-m",
                "new",
                "-c",
                "model=\"old\"",
                "-c",
                "model_reasoning_effort=low",
            ],
            &[
                "--config",
                "model_reasoning_effort=low",
                "-c",
                "model=\"old\"",
            ],
            &[
                "-m",
                "old",
                "-c",
                "model=\"new\"",
                "-c",
                "model_reasoning_effort=high",
            ],
            &[
                "--config=model=\"new\"",
                "-c",
                "model_reasoning_effort=high",
            ],
            &["-c", "model_provider=other"],
            &["--config=model_reasoning_summary=auto"],
            &["--profile", "other"],
            &["--search"],
        ] {
            assert_eq!(prepare(options), None, "{options:?}");
        }
        record(&["-c", "model=\"new\""], "saved", true);
        let receipt = read(&home, &group, "peer").expect("receipt");
        assert_eq!(receipt["model"], "new");
        assert!(!receipt.contains_key("replaced"));
        assert_eq!(
            prepare(&["-c", "model=\"new\""]).as_deref(),
            Some("saved"),
            "an unchanged command still resumes"
        );
        assert_eq!(
            prepare(&["-c", "model=\"newer\""]),
            None,
            "a config-only model change starts a fresh thread"
        );

        record(&["--profile", "other"], "fresh", false);
        let receipt = read(&home, &group, "peer").expect("replacement");
        assert_eq!(receipt["replaced"]["reasons"], json!(["command"]));
    }

    #[test]
    fn codex_upgrades_a_v2_receipt_on_an_unchanged_launch() {
        let (_temp, home, group, cwd) = fixture();
        let env = Default::default();
        let mut command = codex_command(&["-m", "old", "-c", "model_reasoning_effort=high"]);
        // v2 before the resume fingerprint, with the original argv hash.
        let saved = json!({
            "v": 2, "kind": "runtime_session", "transport": "codex_app_server",
            "runtime": "codex", "workspace_path": workspace_path(&cwd),
            "command_fingerprint": "3498a31cdb300b284da409bd6a7c599f1faae1eb948e56129b49105d21be0eef",
            "model": "old", "identity_fingerprint": codex_identity_fingerprint(&command, &env),
            "provider_thread_id": "saved", "provider_session_id": "",
            "status": "usable", "resume_eligible": true,
        });
        write(&home, &group, "peer", saved.as_object().expect("receipt")).expect("write");
        let attempt = prepare_codex_app_thread(&home, &group, "peer", &cwd, &command, &env)
            .expect("prepare")
            .expect("resume");
        assert_eq!(attempt.session_id, "saved");
        record_codex_app_thread(
            &home,
            &group,
            "peer",
            &cwd,
            &command,
            &env,
            CodexAppThread {
                id: "saved",
                resumed: true,
            },
        )
        .expect("upgrade receipt");
        command[2] = "new".into();
        let attempt = prepare_codex_app_thread(&home, &group, "peer", &cwd, &command, &env)
            .expect("prepare")
            .expect("resume after upgrade");
        assert_eq!(attempt.session_id, "saved");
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
