use super::{
    command_fingerprint, model_from_command, read, resume_enabled, string, valid_session_id,
    workspace_path, write, write_recorded,
};
use cccc_contracts::utc_now;
use cccc_core::HomeLayout;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::{io, time::Duration};

const MANAGED_RECORD_VERSION: u64 = 2;
const MANAGED_TRANSPORT: &str = "grok_acp_leader";
const PROVIDER_WORKSPACE_PATH: &str = "provider_workspace_path";

pub enum GrokWorkspaceKey<'a> {
    New,
    Resume(Option<&'a Value>),
}

/// Grok keys sessions by the literal ACP cwd. A receipt without a path
/// records the original canonical spelling, including Windows' prefix.
pub fn grok_provider_cwd<'a>(
    canonical: &'a Path,
    key: GrokWorkspaceKey<'_>,
) -> std::io::Result<&'a Path> {
    let compatible = cccc_runtime::compatible_path(canonical);
    match key {
        GrokWorkspaceKey::New => Ok(compatible),
        GrokWorkspaceKey::Resume(None) => Ok(canonical),
        GrokWorkspaceKey::Resume(Some(Value::String(saved)))
            if saved == compatible.to_string_lossy().as_ref() =>
        {
            Ok(compatible)
        }
        GrokWorkspaceKey::Resume(Some(_)) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "The saved Grok working directory does not match this workspace. The saved session was retained.",
        )),
    }
}

/// Both entry points use the same actor, working directory and effective Grok
/// home. A reservation is private until Grok confirms a persisted conversation.
pub struct GrokLaunch<'a, 'cwd> {
    pub home: &'a HomeLayout,
    pub group_id: &'a str,
    pub actor_id: &'a str,
    pub cwd: &'cwd Path,
    pub command: &'a [String],
    pub environment: &'a BTreeMap<String, String>,
    pub executable: &'a str,
}

impl<'cwd> GrokLaunch<'_, 'cwd> {
    pub fn terminal_arguments(&self) -> io::Result<Option<[String; 2]>> {
        if super::super::codex_voice_analyst::grok_accepts_session_id(self.command)
            && let Some(id) = self.resolve_terminal(true)?
        {
            return Ok(Some(["--session-id".into(), id]));
        }
        Ok(terminal_resume(
            self.home,
            self.group_id,
            self.actor_id,
            self.cwd,
            self.command,
            self.environment,
        )?
        .map(|id| ["--resume".into(), id]))
    }

    pub fn managed_resume(&self) -> io::Result<Option<ManagedResume<'cwd>>> {
        self.resolve_terminal(false)?;
        prepare_managed(
            self.home,
            self.group_id,
            self.actor_id,
            self.cwd,
            self.command,
            self.environment,
        )
    }

    /// A UUID assigned at launch isn't proof that Grok has saved anything.
    /// Never ask --resume to open an unused UUID: it opens the session picker.
    fn resolve_terminal(&self, native: bool) -> io::Result<Option<String>> {
        if !resume_enabled() {
            return Ok(None);
        }
        let provider_cwd = grok_provider_cwd(self.cwd, GrokWorkspaceKey::New)?;
        let mut binding = launch_identity(
            self.group_id,
            self.actor_id,
            self.cwd,
            provider_cwd,
            self.command,
            self.environment,
        );
        match read(self.home, self.group_id, self.actor_id) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
            Ok(mut saved) => {
                // Leave existing receipts, including another runtime's, alone.
                let Some(candidate) = saved.remove("pending_native_session_id") else {
                    return Ok(None);
                };
                if saved != binding {
                    return Ok(None);
                }
                let id = candidate
                    .as_str()
                    .filter(|s| valid_session_id(s))
                    .ok_or_else(unverified)?;
                if self.persisted(provider_cwd, id)? {
                    confirm(&mut binding, id, "grok_usage");
                    write(self.home, self.group_id, self.actor_id, &binding)?;
                    return Ok(None);
                }
            }
        }
        if !native {
            return Ok(None);
        }
        let id = uuid::Uuid::new_v4().to_string();
        binding.insert("pending_native_session_id".into(), json!(id));
        write(self.home, self.group_id, self.actor_id, &binding)?;
        Ok(Some(id))
    }

    fn persisted(&self, cwd: &Path, id: &str) -> io::Result<bool> {
        // Query a single turn, never the transcript or the latest conversation
        // in a workspace shared by several members. Keep diagnostics private.
        let output = cccc_runtime::capture_command_blocking(
            cccc_runtime::background_command(self.executable)
                .args(["usage", id, "1"])
                .current_dir(cwd)
                .envs(self.environment),
            None,
            Duration::from_secs(5),
            64 * 1024,
        )
        .map_err(|_| unverified())?;
        if output.stdout_truncated || output.stderr_truncated {
            return Err(unverified());
        }
        usage_result(id, output.status.code(), &output.stdout, &output.stderr)
    }
}

fn unverified() -> io::Error {
    io::Error::other(
        "Could not check the previous Grok conversation. Its ID was retained. Retry the start or choose New session.",
    )
}

pub(super) fn usage_result(
    id: &str,
    code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
) -> io::Result<bool> {
    if code == Some(0) {
        let usage: Value = serde_json::from_slice(stdout).map_err(|_| unverified())?;
        if usage["sessionId"] == id
            && usage["turns"].as_array().is_some_and(|turns| {
                matches!(turns.as_slice(), [first] if first["turnNumber"].as_u64() == Some(1))
            })
        {
            return Ok(true);
        }
    } else if code == Some(1) && stdout.is_empty() {
        let message = std::str::from_utf8(stderr)
            .map_err(|_| unverified())?
            .trim();
        if message == format!("Error: Session '{id}' not found.") {
            return Ok(false);
        }
        // Grok Build 2.0.15 can persist an empty session when the terminal
        // stops. Both --resume and ACP session/load can open that same ID.
        if message == format!("Error: No usage recorded for session '{id}'.") {
            return Ok(true);
        }
    }
    Err(unverified())
}

pub struct ManagedResume<'a> {
    pub attempt: super::resume_failure::ResumeAttempt,
    pub provider_cwd: &'a Path,
}

pub fn prepare_managed<'a>(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    cwd: &'a Path,
    base_command: &[String],
    environment: &BTreeMap<String, String>,
) -> std::io::Result<Option<ManagedResume<'a>>> {
    let Some((mut document, session_id)) =
        matching_receipt(home, group_id, actor_id, cwd, base_command, environment)
    else {
        return Ok(None);
    };
    let provider_cwd = grok_provider_cwd(
        cwd,
        GrokWorkspaceKey::Resume(document.get(PROVIDER_WORKSPACE_PATH)),
    )?;
    let attempt = super::resume_failure::begin(&mut document, session_id)?;
    write(home, group_id, actor_id, &document)?;
    Ok(attempt.map(|attempt| ManagedResume {
        attempt,
        provider_cwd,
    }))
}

/// A standalone TUI can open the same Grok session after its ACP owner stops.
/// Passing a resume argument does not change the saved ACP receipt.
pub fn terminal_resume(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    cwd: &Path,
    base_command: &[String],
    environment: &BTreeMap<String, String>,
) -> std::io::Result<Option<String>> {
    let Some((document, session_id)) =
        matching_receipt(home, group_id, actor_id, cwd, base_command, environment)
    else {
        return Ok(None);
    };
    if !matches!(
        string(&document, "status").as_str(),
        "usable" | "resume_failed"
    ) {
        return Ok(None);
    }
    let provider_cwd = grok_provider_cwd(
        cwd,
        GrokWorkspaceKey::Resume(document.get(PROVIDER_WORKSPACE_PATH)),
    )?;
    if provider_cwd.as_os_str() != cccc_runtime::compatible_path(cwd).as_os_str() {
        return Err(std::io::Error::other(
            "Grok's native terminal cannot resume this saved working-directory spelling. Choose ACP to continue the saved conversation, or choose New session.",
        ));
    }
    Ok(Some(session_id))
}

fn matching_receipt(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    cwd: &Path,
    base_command: &[String],
    environment: &BTreeMap<String, String>,
) -> Option<(Map<String, Value>, String)> {
    if !resume_enabled() {
        return None;
    }
    let document = read(home, group_id, actor_id).ok()?;
    if document.get("v").and_then(Value::as_u64) != Some(MANAGED_RECORD_VERSION)
        || string(&document, "kind") != "runtime_session"
        || string(&document, "transport") != MANAGED_TRANSPORT
        || string(&document, "runtime") != "grok"
        || string(&document, "group_id") != group_id
        || string(&document, "actor_id") != actor_id
        || string(&document, "workspace_path") != workspace_path(cwd)
        || string(&document, "command_fingerprint") != command_fingerprint(base_command)
        || string(&document, "model") != model_from_command(base_command)
        || string(&document, "identity_fingerprint")
            != identity_fingerprint(base_command, environment)
        || !string(&document, "provider_thread_id").is_empty()
    {
        return None;
    }
    let session_id = string(&document, "provider_session_id");
    valid_session_id(&session_id).then_some((document, session_id))
}

pub fn terminal_selects_session(command: &[String]) -> bool {
    command
        .iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .any(|argument| {
            let flag = argument
                .split_once('=')
                .map_or(argument.as_str(), |(flag, _)| flag);
            matches!(
                flag,
                "--resume" | "--continue" | "--session-id" | "--fork-session"
            ) || (!flag.starts_with("--")
                && ["-r", "-c", "-s"]
                    .iter()
                    .any(|short| flag.starts_with(short)))
        })
}

#[allow(clippy::too_many_arguments)]
pub fn record_managed(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    cwd: &Path,
    provider_cwd: &Path,
    base_command: &[String],
    environment: &BTreeMap<String, String>,
    session_id: &str,
    resumed: bool,
) -> std::io::Result<()> {
    if !resume_enabled() {
        return Ok(());
    }
    if !valid_session_id(session_id) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid Grok ACP session id",
        ));
    }
    let mut document = launch_identity(
        group_id,
        actor_id,
        cwd,
        provider_cwd,
        base_command,
        environment,
    );
    confirm(
        &mut document,
        session_id,
        if resumed {
            "grok_acp_session_load"
        } else {
            "grok_acp_session_new"
        },
    );
    write_recorded(home, group_id, actor_id, document)
}

fn launch_identity(
    group_id: &str,
    actor_id: &str,
    cwd: &Path,
    provider_cwd: &Path,
    base_command: &[String],
    environment: &BTreeMap<String, String>,
) -> Map<String, Value> {
    let mut document = Map::from_iter([
        ("v".into(), json!(MANAGED_RECORD_VERSION)),
        ("kind".into(), json!("runtime_session")),
        ("transport".into(), json!(MANAGED_TRANSPORT)),
        ("group_id".into(), json!(group_id)),
        ("actor_id".into(), json!(actor_id)),
        ("runtime".into(), json!("grok")),
        ("workspace_path".into(), json!(workspace_path(cwd))),
        (
            "command_fingerprint".into(),
            json!(command_fingerprint(base_command)),
        ),
        ("model".into(), json!(model_from_command(base_command))),
        (
            "identity_fingerprint".into(),
            json!(identity_fingerprint(base_command, environment)),
        ),
    ]);
    if provider_cwd.as_os_str() != cwd.as_os_str() {
        document.insert(
            PROVIDER_WORKSPACE_PATH.into(),
            json!(provider_cwd.to_string_lossy()),
        );
    }
    document
}

fn confirm(document: &mut Map<String, Value>, session_id: &str, source: &str) {
    let now = utc_now();
    document.extend([
        ("provider_session_id".into(), json!(session_id)),
        ("provider_thread_id".into(), json!("")),
        ("resume_command_hint".into(), json!("")),
        ("captured_from".into(), json!(source)),
        ("status".into(), json!("usable")),
        ("resume_eligible".into(), json!(true)),
        ("last_seen_at".into(), json!(now)),
        ("last_resume_attempt_at".into(), json!("")),
        ("last_resume_error".into(), json!("")),
        ("failure_count".into(), json!(0)),
        ("updated_at".into(), json!(utc_now())),
    ]);
}

fn identity_fingerprint(command: &[String], environment: &BTreeMap<String, String>) -> String {
    cccc_core::codex_voice_settings::ResolvedAgentRuntime {
        runtime: cccc_contracts::ActorRuntime::Grok,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: command.to_vec(),
        environment: environment.clone(),
    }
    .identity_fingerprint()
}
