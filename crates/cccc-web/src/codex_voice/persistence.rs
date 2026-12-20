use super::*;
use anyhow::{Context, Result, bail};
use cccc_contracts::ActorRuntime;
use cccc_core::codex_voice_settings::ResolvedAgentRuntime;
use cccc_daemon::experimental_codex_voice::{GrokWorkspaceKey, grok_provider_cwd};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_CLIENT_SESSION_ID_BYTES: usize = 128;
const ANALYST_STATE_FILE: &str = "codex_voice_analyst.json";
const ANALYST_WORKSPACE_VERSION: u32 = 1;

/// Keep the failed attempt private. In particular, never put the provider ID
/// or either fingerprint in a status response or an error message.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct ControlledResume {
    target: ResumeTarget,
    workdir: PathBuf,
    launch: [u8; 32],
    identity: String,
    managed: bool,
}

impl std::fmt::Display for ControlledResume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Chet could not resume the saved session. A new session requires confirmation.")
    }
}

impl std::fmt::Debug for ControlledResume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

fn launch_rejection(error: anyhow::Error) -> anyhow::Error {
    use cccc_daemon::session_owner::chet::LaunchRejection;
    match error.downcast_ref::<LaunchRejection>() {
        Some(LaunchRejection::SettingsChanged) => {
            chet_lifecycle::ChetAdmissionGate::RestartRequired.into()
        }
        Some(LaunchRejection::SettingsUnavailable) => {
            chet_lifecycle::ChetAdmissionGate::SettingsUnavailable.into()
        }
        _ => error,
    }
}

impl ControlledResume {
    pub(super) async fn still_current(&self, home: &HomeLayout) -> bool {
        !self.managed
            || CodexVoiceAnalyst::launch_identity(home, self.launch)
                .await
                .is_ok_and(|id| id == self.identity)
    }

    pub(super) fn current_runtime(&self, home: &HomeLayout) -> Option<ResolvedAgentRuntime> {
        use cccc_core::codex_voice_settings as settings;
        let saved = settings::load(home).ok()?;
        let environment = settings::private_environment(home).ok()?;
        let runtime = settings::resolve_existing(home, &saved, &environment).ok()?;
        if runtime.fingerprint() != self.launch
            || (!self.managed
                && runtime.identity_fingerprint_at(&self.workdir).ok()? != self.identity)
            || !self.workdir.is_dir()
        {
            return None;
        }
        // Status must never initialize a Group store to look for a legacy
        // receipt. Start also checks the authoritative lookup below.
        let path = home.read_voice_analyst_state_path();
        if path.try_exists().ok()? {
            let saved = cccc_core::fs::read_json(&path).ok()?;
            if matching_thread(saved, &self.workdir, &self.identity).0? != self.target {
                return None;
            }
        }
        Some(runtime)
    }

    pub(super) fn fresh_start(&self, home: &HomeLayout) -> Option<AnalystStart> {
        let runtime = self.current_runtime(home)?;
        let workdir = cccc_core::codex_voice_settings::workdir(home).ok()?;
        if workdir != self.workdir
            || resumable_thread(home, &workdir, &self.identity).ok()?.0? != self.target
        {
            return None;
        }
        Some(AnalystStart::Fresh { workdir, runtime })
    }
}

pub(super) fn analyst_runtime(home: &HomeLayout) -> Result<ResolvedAgentRuntime> {
    let settings = cccc_core::codex_voice_settings::load(home)
        .context("load Voice Analyst launch settings")?;
    let custom_environment = cccc_core::codex_voice_settings::private_environment(home)
        .context("load Voice Analyst private environment")?;
    cccc_core::codex_voice_settings::resolve(home, &settings, &custom_environment)
        .context("resolve Voice Analyst runtime configuration")
}

#[cfg(test)]
pub(super) async fn launch_analyst(home: &HomeLayout) -> Result<AnalystRuntime> {
    launch_for(home, false).await
}

pub(super) async fn launch_for(home: &HomeLayout, managed: bool) -> Result<AnalystRuntime> {
    let workdir = cccc_core::codex_voice_settings::workdir(home)
        .context("prepare neutral Voice Analyst working directory")?;
    let runtime = analyst_runtime(home)?;
    let identity_fingerprint = if managed {
        CodexVoiceAnalyst::launch_identity(home, runtime.fingerprint())
            .await
            .map_err(launch_rejection)?
    } else {
        runtime
            .identity_fingerprint_at(&workdir)
            .context("fingerprint Voice Analyst launch inputs")?
    };
    let (resume, warning) = resumable_thread(home, &workdir, &identity_fingerprint)?;
    if let Some(resume) = resume {
        if runtime.runtime == ActorRuntime::Grok {
            // An invalid receipt must fail before the provider-resume
            // fallback can start a replacement session.
            grok_provider_cwd(&workdir, resume.grok_workspace_key())?;
        }
        match launch_exact(
            managed,
            home,
            workdir.clone(),
            runtime.clone(),
            Some(resume.clone()),
            "ready",
            String::new(),
        )
        .await
        {
            Ok(analyst) => return Ok(analyst),
            Err(error)
                if error.is::<cccc_daemon::session_owner::chet::OwnerUnavailable>()
                    || error.is::<chet_lifecycle::ChetAdmissionGate>() =>
            {
                return Err(error);
            }
            Err(error)
                if runtime.runtime.is_headless_acp(runtime.runtime_mode)
                    || runtime.runtime == ActorRuntime::Pi =>
            {
                return Err(error.context(ControlledResume {
                    target: resume,
                    workdir,
                    launch: runtime.fingerprint(),
                    identity: identity_fingerprint,
                    managed,
                }));
            }
            Err(error) => {
                tracing::warn!(%error, "Voice Analyst resume failed; starting fresh");
                return launch_exact(
                    managed,
                    home,
                    workdir,
                    runtime,
                    None,
                    "waiting",
                    "analyst_resume_replaced".into(),
                )
                .await;
            }
        }
    }
    launch_exact(managed, home, workdir, runtime, None, "waiting", warning).await
}

#[cfg(test)]
pub(super) async fn launch_fresh_analyst(
    home: &HomeLayout,
    warning: String,
) -> Result<AnalystRuntime> {
    launch_fresh_for(home, warning, false).await
}
pub(super) async fn launch_fresh_for(
    home: &HomeLayout,
    warning: String,
    managed: bool,
) -> Result<AnalystRuntime> {
    let runtime = analyst_runtime(home)?;
    launch_exact(
        managed,
        home,
        cccc_core::codex_voice_settings::workdir(home)?,
        runtime,
        None,
        "waiting",
        warning,
    )
    .await
}

pub(super) async fn launch_exact(
    managed: bool,
    home: &HomeLayout,
    workdir: PathBuf,
    runtime: ResolvedAgentRuntime,
    resume: Option<ResumeTarget>,
    phase: &str,
    warning: String,
) -> Result<AnalystRuntime> {
    let mut config = LaunchConfig::new(&workdir);
    config.runtime = runtime.runtime;
    config.runtime_mode = runtime.runtime_mode;
    config.command = runtime.command.clone();
    config.environment = runtime.environment.clone();
    let provider_workspace_path = if runtime.runtime == ActorRuntime::Grok {
        let key = resume
            .as_ref()
            .map_or(GrokWorkspaceKey::New, ResumeTarget::grok_workspace_key);
        let cwd = grok_provider_cwd(&workdir, key)?;
        (cwd.as_os_str() != workdir.as_os_str())
            .then(|| Value::String(cwd.to_string_lossy().into_owned()))
    } else {
        None
    };
    let resume_identity = resume.as_ref().and_then(|target| target.identity.clone());
    if let Some(resume) = resume {
        config.resume_thread_id = Some(resume.thread_id);
        config.grok_resume_workspace_path = resume.provider_workspace_path;
    }
    // Retiring the old owner can take time. Do not start a provider with
    // credentials that were replaced in the shared Profile during that wait.
    let settings = cccc_core::codex_voice_settings::load(home)?;
    let linked = settings.uses_profile();
    if linked
        && cccc_core::codex_voice_settings::resolve_existing(home, &settings, &Default::default())?
            != runtime
    {
        return Err(chet_lifecycle::ChetAdmissionGate::RestartRequired.into());
    }
    let analyst = if managed {
        CodexVoiceAnalyst::launch_managed(home, config, resume_identity).await
    } else {
        CodexVoiceAnalyst::launch(home, config).await
    }
    .map_err(|error| {
        use cccc_daemon::session_owner::chet::OwnerUnavailable;
        let error = launch_rejection(error);
        if error.is::<chet_lifecycle::ChetAdmissionGate>() {
            return error;
        }
        if runtime.runtime != ActorRuntime::Hermes || error.is::<OwnerUnavailable>() {
            return error;
        }
        use cccc_daemon::experimental_codex_voice::{HermesLaunchFailure, hermes_setup_required};
        let cause = error.downcast_ref::<std::io::Error>().and_then(|io| {
            if hermes_setup_required(io) {
                Some(HermesLaunchFailure::Setup)
            } else {
                io.get_ref()?.downcast_ref::<HermesLaunchFailure>().copied()
            }
        });
        anyhow::Error::new(cause.unwrap_or(HermesLaunchFailure::Start))
    })?;
    Ok(AnalystRuntime::new(
        linked.then(|| home.clone()),
        workdir,
        analyst,
        runtime,
        provider_workspace_path,
        phase,
        warning,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResumeTarget {
    pub(super) thread_id: String,
    pub(super) identity: Option<String>,
    pub(super) provider_workspace_path: Option<Value>,
}

impl ResumeTarget {
    fn grok_workspace_key(&self) -> GrokWorkspaceKey<'_> {
        GrokWorkspaceKey::Resume(self.provider_workspace_path.as_ref())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct PersistedAnalyst {
    #[serde(default)]
    pub(super) workspace_version: u32,
    #[serde(default)]
    pub(super) group_id: String,
    pub(super) root: String,
    pub(super) thread_id: String,
    #[serde(
        default,
        deserialize_with = "read_present_path",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) provider_workspace_path: Option<Value>,
    #[serde(default)]
    pub(super) identity_fingerprint: String,
    pub(super) materialized: bool,
    pub(super) updated_at: String,
}

// A missing field means the legacy canonical spelling. Explicit null and
// other invalid values must reach the same check as managed-session receipts.
fn read_present_path<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

fn analyst_state_path(home: &HomeLayout) -> PathBuf {
    home.voice_analyst_state_path()
}

fn load_persisted_analyst(home: &HomeLayout) -> Result<Option<PersistedAnalyst>> {
    let path = analyst_state_path(home);
    match cccc_core::fs::read_json::<PersistedAnalyst>(&path) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            for legacy in home.legacy_voice_analyst_state_paths() {
                match cccc_core::fs::read_json::<PersistedAnalyst>(&legacy) {
                    Ok(value) => return Ok(Some(value)),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => {
                        return Err(error).with_context(|| {
                            format!(
                                "read legacy Voice Analyst resume state at {}",
                                legacy.display()
                            )
                        });
                    }
                }
            }
            Ok(latest_legacy_persisted_analyst(home))
        }
        Err(error) => Err(error)
            .with_context(|| format!("read Voice Analyst resume state at {}", path.display())),
    }
}

fn latest_legacy_persisted_analyst(home: &HomeLayout) -> Option<PersistedAnalyst> {
    let store = cccc_core::GroupStore::new(home.clone()).ok()?;
    store
        .list()
        .ok()?
        .into_iter()
        .filter_map(|group| {
            let path = store
                .state_dir(&group.group_id)
                .ok()?
                .join(ANALYST_STATE_FILE);
            cccc_core::fs::read_json::<PersistedAnalyst>(&path).ok()
        })
        .filter(|persisted| persisted.materialized && !persisted.thread_id.trim().is_empty())
        .max_by(|left, right| left.updated_at.cmp(&right.updated_at))
}

pub(super) fn resumable_thread(
    home: &HomeLayout,
    workdir: &Path,
    identity_fingerprint: &str,
) -> Result<(Option<ResumeTarget>, String)> {
    let Some(persisted) = load_persisted_analyst(home)? else {
        return Ok((None, String::new()));
    };
    Ok(matching_thread(persisted, workdir, identity_fingerprint))
}

fn matching_thread(
    persisted: PersistedAnalyst,
    workdir: &Path,
    identity_fingerprint: &str,
) -> (Option<ResumeTarget>, String) {
    if !persisted.materialized || persisted.thread_id.trim().is_empty() {
        return (None, String::new());
    }
    if persisted.workspace_version != ANALYST_WORKSPACE_VERSION {
        return (None, "analyst_workspace_migrated".into());
    }
    let Ok(persisted_root) = PathBuf::from(&persisted.root).canonicalize() else {
        return (None, "analyst_resume_replaced".into());
    };
    if persisted_root != workdir {
        return (None, "analyst_resume_replaced".into());
    }
    if persisted.identity_fingerprint != identity_fingerprint {
        return (None, "analyst_configuration_started_new_session".into());
    }
    (
        Some(ResumeTarget {
            thread_id: persisted.thread_id,
            identity: Some(persisted.identity_fingerprint),
            provider_workspace_path: persisted.provider_workspace_path,
        }),
        String::new(),
    )
}

pub(super) fn persist_analyst(
    home: &HomeLayout,
    analyst: &AnalystRuntime,
    materialized: bool,
) -> Result<()> {
    let path = analyst_state_path(home);
    cccc_core::fs::write_json(
        &path,
        &PersistedAnalyst {
            workspace_version: ANALYST_WORKSPACE_VERSION,
            group_id: String::new(),
            root: analyst.workdir.to_string_lossy().into_owned(),
            thread_id: analyst.analyst.thread_id().to_owned(),
            provider_workspace_path: analyst.provider_workspace_path.clone(),
            identity_fingerprint: match analyst.analyst.held_launch() {
                Some(held) => held.identity.clone(),
                None => analyst
                    .launch_runtime()
                    .identity_fingerprint_at(&analyst.workdir)
                    .context("fingerprint Voice Analyst launch inputs")?,
            },
            materialized: materialized && analyst.analyst.resumable(),
            updated_at: cccc_contracts::utc_now(),
        },
    )
    .with_context(|| format!("persist Voice Analyst binding at {}", path.display()))
}

pub(super) fn validate_client_session_id(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > MAX_CLIENT_SESSION_ID_BYTES {
        bail!("Codex Voice client session id is empty or oversized");
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        bail!("Codex Voice client session id contains unsupported characters");
    }
    Ok(value.to_owned())
}

#[cfg(test)]
pub(super) const TEST_ANALYST_STATE_FILE: &str = ANALYST_STATE_FILE;

#[cfg(test)]
pub(super) const TEST_ANALYST_WORKSPACE_VERSION: u32 = ANALYST_WORKSPACE_VERSION;
