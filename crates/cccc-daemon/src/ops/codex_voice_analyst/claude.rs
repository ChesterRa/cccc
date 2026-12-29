use super::{AnalystEvent, MANAGED_AGENT_DISCONNECTED_METHOD, SessionPurpose};
use cccc_core::local_sessions::NativeHost;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

mod command;
mod confirmation;
mod control;
mod resume_binding;
pub(super) use resume_binding::Rebuild;
mod resume_failure;
mod transcript;
mod transcript_ack;
#[cfg(all(test, unix))]
mod transcript_autonomous_client_tests;
mod transcript_buffer;
mod transcript_continuity;
#[cfg(all(test, unix))]
mod transcript_move_client_tests;
mod transcript_path;
mod workspace_trust;

pub(crate) use command::capture_host_environment;
pub(super) use command::{defer_host_key, prepare, prepare_with_host};
pub(in crate::ops) use command::{validate_arguments, validate_model_flag};
pub(crate) use confirmation::ConfirmationLaunch;
pub(super) use confirmation::launch as confirmation_launch;
pub(super) use resume_failure::diagnostic as resume_diagnostic;
pub(super) use workspace_trust::untrusted_workspace;

#[cfg(test)]
pub(super) fn workspace_refusal(detail: &str, workspace: &Path) -> Option<io::Error> {
    workspace_trust::WorkspaceUntrusted::from_refusal(
        detail,
        workspace,
        ConfirmationLaunch {
            executable: "claude".into(),
            config_dir: workspace.to_owned(),
            environment: BTreeMap::new(),
            arguments: Vec::new(),
        },
    )
}

pub(super) fn remove_actor_settings(
    home: &cccc_core::HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> io::Result<()> {
    command::remove_settings_owner(home, &format!("actor:{group_id}:{actor_id}"))
}

const EVENT_CAPACITY: usize = 2048;
const COMMAND_CAPACITY: usize = 16;
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(15);
const JOB_READY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a live or freshly woken session may report transient activity
/// before CCCC stops waiting to attach to it.
const LIVE_SETTLE_TIMEOUT: Duration = Duration::from_secs(3);
const TRANSCRIPT_READY_TIMEOUT: Duration = Duration::from_secs(10);
const PROMPT_ACTIVITY_TIMEOUT: Duration = Duration::from_secs(30);
const PROMPT_SETTLED_CORRELATION_TIMEOUT: Duration = Duration::from_secs(10);
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
const EXIT_QUESTION_INTERVAL: Duration = Duration::from_secs(1);
const LIVENESS_FAILURE_TIMEOUT: Duration = Duration::from_secs(10);
const PARTIAL_TAIL_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_LAUNCH_OUTPUT_BYTES: usize = 64 * 1024;
const MAX_STATE_BYTES: u64 = 512 * 1024;
const MAX_TRANSCRIPT_READ_BYTES: u64 = 256 * 1024;
const MAX_TRANSCRIPT_LINE_BYTES: usize = 2 * 1024 * 1024;

pub(super) struct LaunchedClaude {
    pub(super) protocol: ClaudeClient,
    pub(super) session_id: String,
    pub(super) resumed: bool,
    pub(super) tui_command: Vec<String>,
    pub(super) environment: BTreeMap<String, String>,
    pub(super) cleanup_paths: Vec<PathBuf>,
}

#[derive(Debug)]
pub(super) struct LaunchFailure {
    pub(super) error: io::Error,
    /// False when a PATH-only candidate found a live job and selected a new
    /// conversation instead. Its startup error is not a failed resume.
    pub(super) resume_selected: bool,
    /// Proof from this launch or an authoritative rollback, never its error kind.
    pub(super) job_absence_confirmed: bool,
}

#[derive(Debug, Clone)]
struct Job {
    short: String,
    session_id: String,
    cwd: PathBuf,
    cli_version: command::Version,
}

mod secretary_owner;

pub(super) fn secretary_owner_path(cwd: &Path) -> io::Result<PathBuf> {
    secretary_owner::path(cwd)
}

pub(super) async fn cleanup_secretary_owner(
    home: &cccc_core::HomeLayout,
    cwd: &Path,
) -> io::Result<()> {
    secretary_owner::cleanup(home, cwd).await
}

pub(super) fn remove_secretary_settings(
    home: &cccc_core::HomeLayout,
    owner: &str,
) -> io::Result<()> {
    command::remove_settings_owner(home, owner)
}

pub(super) fn settings_path(home: &cccc_core::HomeLayout, owner: &str) -> PathBuf {
    command::settings_path(home, owner)
}

pub(super) fn instructions_path(settings: &Path) -> PathBuf {
    command::instructions_path(settings)
}

/// The configuration directory, holding credentials and transcripts, that a
/// managed launch with `environment` uses. `host` is the environment its
/// launcher inherits; without one, this process's.
pub(in crate::ops) fn config_dir(
    environment: &BTreeMap<String, String>,
    host: Option<&BTreeMap<String, String>>,
) -> io::Result<PathBuf> {
    let captured;
    let host = match host {
        Some(host) => host,
        None => {
            captured = capture_host_environment(cccc_runtime::unicode_environment());
            &captured
        }
    };
    command::config_path(&command::launcher_environment(environment, host))
}

pub(super) async fn launch(
    prepared: command::PreparedClaude,
    cwd: &Path,
    generation: &str,
    purpose: SessionPurpose,
    requested_session_id: Option<&str>,
    cold_only: bool,
    rebuild: Option<&Rebuild<'_>>,
) -> Result<LaunchedClaude, LaunchFailure> {
    let mut resume_selected = requested_session_id.is_some();
    let mut job_absence_confirmed = true;
    launch_inner(
        prepared,
        cwd,
        generation,
        purpose,
        requested_session_id,
        cold_only,
        rebuild,
        &mut resume_selected,
        &mut job_absence_confirmed,
    )
    .await
    .map_err(|error| LaunchFailure {
        error,
        resume_selected,
        job_absence_confirmed,
    })
}

#[allow(clippy::too_many_arguments)]
async fn launch_inner(
    prepared: command::PreparedClaude,
    cwd: &Path,
    generation: &str,
    purpose: SessionPurpose,
    mut requested_session_id: Option<&str>,
    cold_only: bool,
    rebuild: Option<&Rebuild<'_>>,
    resume_selected: &mut bool,
    job_absence_confirmed: &mut bool,
) -> io::Result<LaunchedClaude> {
    let live_job = if let Some(session_id) = requested_session_id {
        validate_session_id(session_id)?;
        find_live_job(&prepared.config_dir, session_id).await?
    } else {
        None
    };
    if cold_only && live_job.is_some() {
        // The existing worker may have work of its own and still uses the old
        // PATH. Neither adopt nor stop it, and keep its conversation.
        return Err(resume_failure::Rejection::UnverifiedBinding.error());
    }
    // A live job is never rebuilt: it is adopted only if it verifies below.
    if let Some(rebuild) = rebuild
        && live_job.is_none()
        && let Some(session_id) = requested_session_id
        && resume_binding::rebuild(&prepared, cwd, session_id, rebuild).await?
            == resume_binding::Rebuilt::Empty
    {
        // Nothing was said in it: start over with the current options.
        requested_session_id = None;
        *resume_selected = false;
    }
    // Snapshot the previous job before any respawn can replace its metadata.
    let restore = requested_session_id
        .map(|id| resume_binding::setup(&prepared, cwd, id, live_job.is_none()))
        .transpose()?;
    let skip_existing_transcript = matches!(
        restore,
        Some(resume_binding::Restore::Existing | resume_binding::Restore::Rebuild)
    );

    if requested_session_id.is_some()
        && let Some((endpoint, job)) = live_job
    {
        // No process was started by this attempt. Do not stop a job that
        // belongs to someone else or leave a launch lease on rejection.
        validate_worker_version(&job)?;
        let state = await_settled(&prepared.config_dir, &job, cwd).await?;
        resume_binding::verify(&prepared, &state)?;
        return connect_launched(
            prepared,
            endpoint,
            job,
            generation,
            true,
            skip_existing_transcript,
            false,
            job_absence_confirmed,
        )
        .await;
    }

    let name = format!(
        "cccc-{}-{}",
        match purpose {
            SessionPurpose::VoiceAnalyst => "voice-analyst",
            SessionPurpose::Actor => "actor",
            SessionPurpose::VoiceSecretary => "voice-secretary",
        },
        &generation[..generation.len().min(8)]
    );
    let rollback_name = (purpose == SessionPurpose::Actor
        && crate::session_owner::is_owner()
        && requested_session_id.is_none())
    .then(|| name.clone());
    let rollback_config = prepared.config_dir.clone();
    let mut arguments = Vec::new();
    if let Some(session_id) = requested_session_id {
        // Repeating the options of an existing job makes Agent View fork.
        // Without a job, omitting them instead restores the user's defaults.
        arguments.extend(["--bg".into(), "--resume".into(), session_id.into()]);
        if restore == Some(resume_binding::Restore::Rebuild) {
            arguments.extend(prepared.arguments.iter().cloned());
            arguments.extend(["--name".into(), name]);
        }
    } else {
        arguments.extend(prepared.arguments.iter().cloned());
        arguments.extend(["--name".into(), name, "--bg".into()]);
    }
    let mut command = command::process_command(
        &prepared.executable,
        &arguments,
        &prepared.launch_environment,
    )?;
    if purpose == SessionPurpose::VoiceSecretary {
        secretary_owner::record(cwd, &prepared)?;
    }
    command
        .current_dir(cwd)
        .env_clear()
        .envs(&prepared.launch_environment)
        .kill_on_drop(true);
    *job_absence_confirmed = false;
    let result = async {
        let output = tokio::time::timeout(LAUNCH_TIMEOUT, command.output())
            .await
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Claude Agent View launch timed out",
                )
            })??;
        let output_bytes = output.stdout.len().saturating_add(output.stderr.len());
        if output_bytes > MAX_LAUNCH_OUTPUT_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude Agent View launch output exceeded its limit",
            ));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            let detail = nonempty_detail(&stderr, &stdout);
            if let Some(error) = workspace_trust::WorkspaceUntrusted::from_refusal(
                detail,
                cwd,
                ConfirmationLaunch::from_prepared(&prepared),
            ) {
                *job_absence_confirmed = true;
                return Err(error);
            }
            if let Some(error) = confirmation::refusal(detail, cwd, &prepared) {
                *job_absence_confirmed = true;
                return Err(error);
            }
            return Err(io::Error::other(format!(
                "Claude Agent View launch failed: {detail}"
            )));
        }
        let short = parse_short_id(&stdout)
            .or_else(|| parse_short_id(&stderr))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Claude Agent View launch did not identify its managed session",
                )
            })?;
        let (endpoint, job) = match wait_for_job(&prepared.config_dir, &short).await {
            Ok(value) => value,
            Err(error) => {
                let rollback = rollback_started_job(&prepared.config_dir, &short).await;
                *job_absence_confirmed = rollback.is_ok();
                return Err(with_optional_cleanup_error(error, rollback.err()));
            }
        };
        if let Err(error) = validate_worker_version(&job) {
            let rollback = kill_and_confirm(&endpoint, &job.short).await;
            *job_absence_confirmed = rollback.is_ok();
            return Err(with_optional_cleanup_error(error, rollback.err()));
        }
        if let Some(expected) = requested_session_id
            && job.session_id != expected
        {
            let error = resume_failure::Rejection::CopiedSession.error();
            let rollback = kill_and_confirm(&endpoint, &job.short).await;
            *job_absence_confirmed = rollback.is_ok();
            return Err(with_optional_cleanup_error(error, rollback.err()));
        }
        let ready = await_settled(&prepared.config_dir, &job, cwd)
            .await
            .and_then(|state| {
                if requested_session_id.is_some() {
                    resume_binding::verify(&prepared, &state)?;
                }
                Ok(())
            });
        if let Err(error) = ready {
            let rollback = kill_and_confirm(&endpoint, &job.short).await;
            *job_absence_confirmed = rollback.is_ok();
            return Err(with_optional_cleanup_error(error, rollback.err()));
        }
        let resumed = requested_session_id.is_some();
        connect_launched(
            prepared,
            endpoint,
            job,
            generation,
            resumed,
            skip_existing_transcript,
            true,
            job_absence_confirmed,
        )
        .await
    }
    .await;
    if result.is_err()
        && !*job_absence_confirmed
        && let Some(name) = rollback_name
        && rollback_named_job(&rollback_config, &name).await.is_ok()
    {
        *job_absence_confirmed = true;
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn connect_launched(
    prepared: command::PreparedClaude,
    endpoint: control::Endpoint,
    job: Job,
    generation: &str,
    resumed: bool,
    skip_existing_transcript: bool,
    rollback_on_failure: bool,
    job_absence_confirmed: &mut bool,
) -> io::Result<LaunchedClaude> {
    let state_path = prepared
        .config_dir
        .join("jobs")
        .join(&job.short)
        .join("state.json");
    let exit = JobExit {
        executable: prepared.executable.clone(),
        environment: prepared.launch_environment.clone(),
        cwd: job.cwd.clone(),
        session_id: job.session_id.clone(),
        host: Arc::default(),
    };
    let protocol = match ClaudeClient::new(
        endpoint,
        exit,
        job.short.clone(),
        job.session_id.clone(),
        state_path,
        prepared.config_dir.clone(),
        generation.to_owned(),
        skip_existing_transcript,
        prepared.private_values,
    )
    .await
    {
        Ok(protocol) => protocol,
        Err(error) if rollback_on_failure => {
            let endpoint = control::Endpoint::resolve(&prepared.config_dir);
            let rollback = match endpoint {
                Ok(endpoint) => kill_and_confirm(&endpoint, &job.short).await,
                Err(error) => Err(error),
            };
            *job_absence_confirmed = rollback.is_ok();
            return Err(with_optional_cleanup_error(error, rollback.err()));
        }
        Err(error) => return Err(error),
    };
    Ok(LaunchedClaude {
        protocol,
        session_id: job.session_id,
        resumed,
        tui_command: vec![prepared.executable, "attach".into(), job.short],
        environment: prepared.launch_environment,
        // Agent View persists the original --settings path in its respawn
        // metadata. The owner-scoped file must therefore outlive individual
        // processes so a stopped Actor or Analyst can resume the same session.
        cleanup_paths: Vec::new(),
    })
}

async fn find_live_job(
    config_dir: &Path,
    session_id: &str,
) -> io::Result<Option<(control::Endpoint, Job)>> {
    let endpoint = match control::Endpoint::resolve(config_dir) {
        Ok(endpoint) => endpoint,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let jobs = match control::list(&endpoint).await {
        Ok(jobs) => jobs,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::ConnectionAborted
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let jobs = jobs
        .iter()
        .filter(|value| value.get("sessionId").and_then(Value::as_str) == Some(session_id))
        .map(parse_job_required)
        .collect::<io::Result<Vec<_>>>()?;
    match jobs.as_slice() {
        [] => Ok(None),
        [job] => {
            endpoint.validate_credentials()?;
            Ok(Some((endpoint, job.clone())))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Claude Agent View reported duplicate live records for one session",
        )),
    }
}

async fn wait_for_job(config_dir: &Path, short: &str) -> io::Result<(control::Endpoint, Job)> {
    let deadline = tokio::time::Instant::now() + JOB_READY_TIMEOUT;
    let mut last_retryable_error;
    loop {
        match control::Endpoint::resolve(config_dir) {
            Ok(endpoint) => match control::list(&endpoint).await {
                Ok(jobs) => {
                    if let Some(job) = jobs
                        .iter()
                        .find(|value| value.get("short").and_then(Value::as_str) == Some(short))
                    {
                        let job = parse_job_required(job)?;
                        match endpoint.validate_credentials() {
                            Ok(()) => return Ok((endpoint, job)),
                            Err(error) if retryable_control_error(&error) => {
                                last_retryable_error = Some(error);
                            }
                            Err(error) => return Err(error),
                        }
                    } else {
                        last_retryable_error = None;
                    }
                }
                Err(error) if retryable_control_error(&error) => {
                    last_retryable_error = Some(error);
                }
                Err(error) => return Err(error),
            },
            Err(error) if retryable_control_error(&error) => {
                last_retryable_error = Some(error);
            }
            Err(error) => return Err(error),
        }
        if tokio::time::Instant::now() >= deadline {
            let suffix = last_retryable_error
                .map(|error| format!(": {error}"))
                .unwrap_or_default();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("Claude Agent View session did not become controllable{suffix}"),
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Only a new launch carrying this exact name may use this observation. Resume
/// and adoption can retain another name and must keep their unknown evidence.
async fn rollback_named_job(config_dir: &Path, name: &str) -> io::Result<()> {
    let endpoint = control::Endpoint::resolve(config_dir)?;
    let jobs = control::list(&endpoint).await?;
    let mut matching = None;
    for job in jobs {
        let actual_name = job.get("name").ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "job listing omits launch names")
        })?;
        if !actual_name.is_null() && !actual_name.is_string() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid job launch name",
            ));
        }
        if actual_name.as_str() != Some(name) {
            continue;
        }
        let short = job
            .get("short")
            .and_then(Value::as_str)
            .filter(|short| valid_short_id(short))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "named job has no valid short id",
                )
            })?;
        if matching.replace(short.to_owned()).is_some() {
            return Err(io::Error::other("multiple jobs match this launch name"));
        }
    }
    if let Some(short) = matching {
        kill_and_confirm(&endpoint, &short).await?;
    }
    Ok(())
}

async fn rollback_started_job(config_dir: &Path, short: &str) -> io::Result<()> {
    let endpoint = control::Endpoint::resolve(config_dir)?;
    let jobs = control::list(&endpoint).await?;
    if jobs
        .iter()
        .any(|value| value.get("short").and_then(Value::as_str) == Some(short))
    {
        kill_and_confirm(&endpoint, short).await?;
    }
    Ok(())
}

async fn kill_and_confirm(endpoint: &control::Endpoint, short: &str) -> io::Result<()> {
    confirm_job_removal(endpoint, short, None)
        .await
        .map_err(unconfirmed_stop)
}

/// Evidence that a job ended after Claude's background service went away. A
/// service manager can signal that service together with CCCC; the control
/// endpoint then disappears before it can confirm the stop.
#[derive(Clone)]
struct JobExit {
    executable: String,
    environment: BTreeMap<String, String>,
    cwd: PathBuf,
    session_id: String,
    /// Last unambiguous host of this job, even after it leaves the live list.
    host: Arc<Mutex<Option<NativeHost>>>,
}

impl JobExit {
    /// Whether the service lists exactly this job.
    async fn observe(&self, endpoint: &control::Endpoint, jobs: &[Value], short: &str) -> bool {
        let session_id = self.session_id.as_str();
        let mut matching = jobs
            .iter()
            .filter(|job| job["short"] == short || job["sessionId"] == session_id);
        let job = match (matching.next(), matching.next()) {
            // Claude can retire an idle job just before its service exits. A
            // list that no longer mentions it does not invalidate its last
            // host. Conflicting or incomplete identities still clear it.
            (None, None)
                if jobs.iter().all(|entry| {
                    entry["short"].as_str().is_some_and(valid_short_id)
                        && entry["sessionId"].as_str().is_some_and(|id| !id.is_empty())
                }) =>
            {
                return false;
            }
            (Some(job), None) if job["short"] == short && job["sessionId"] == session_id => {
                Some(job)
            }
            _ => None,
        };
        let pid = job.and_then(|job| u32::try_from(job["pid"].as_u64()?).ok());
        let unchanged = self.host.lock().is_ok_and(|host| {
            host.as_ref()
                .is_some_and(|host| Some(host.pid) == pid && host.alive())
        });
        if !unchanged {
            let host = match pid {
                Some(pid) if endpoint.shares_pid_namespace().await => NativeHost::capture(pid).ok(),
                _ => None,
            };
            if let Ok(mut current) = self.host.lock() {
                *current = host;
            }
        }
        job.is_some()
    }

    fn host_exited(&self) -> bool {
        self.host
            .lock()
            .is_ok_and(|host| host.as_ref().is_some_and(NativeHost::has_exited))
    }

    async fn reported(&self, short: &str) -> bool {
        let Ok(mut command) = command::process_command(
            &self.executable,
            &["agents".into(), "--json".into(), "--all".into()],
            &self.environment,
        ) else {
            return false;
        };
        command
            .current_dir(&self.cwd)
            .env_clear()
            .envs(&self.environment)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .is_ok_and(|output| {
                output.status.success() && session_ended(&output.stdout, short, &self.session_id)
            })
    }
}

/// Only an explicit final state of this exact job, without a process, counts.
/// The command also prints an empty list when it cannot read its records.
/// A running job can be `failed` too, after a model error, and lose its process
/// here if its record is unreadable, so callers also need its host's exit.
fn session_ended(listing: &[u8], short: &str, session_id: &str) -> bool {
    let Ok(sessions) = serde_json::from_slice::<Vec<Value>>(listing) else {
        return false;
    };
    let mut matching = sessions
        .iter()
        .filter(|session| session["id"] == short || session["sessionId"] == session_id);
    let (Some(session), None) = (matching.next(), matching.next()) else {
        return false;
    };
    session["id"] == short
        && session["sessionId"] == session_id
        && session["kind"] == "background"
        && matches!(
            session["state"].as_str(),
            Some("failed" | "stopped" | "done")
        )
        && session.get("pid").is_none()
        && session.get("status").is_none()
}

async fn stop_session(endpoint: &control::Endpoint, short: &str, exit: &JobExit) -> io::Result<()> {
    confirm_job_removal(endpoint, short, Some(exit))
        .await
        .map_err(unconfirmed_stop)
}

fn unconfirmed_stop(error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("Claude Agent View stop unconfirmed; ownership retained: {error}"),
    )
}

async fn confirm_job_removal(
    endpoint: &control::Endpoint,
    short: &str,
    exit: Option<&JobExit>,
) -> io::Result<()> {
    let mut kill_error = None;
    match control::list(endpoint).await {
        Ok(jobs)
            if !jobs
                .iter()
                .any(|value| value.get("short").and_then(Value::as_str) == Some(short)) =>
        {
            return Ok(());
        }
        Ok(jobs) => {
            if let Some(exit) = exit {
                exit.observe(endpoint, &jobs, short).await;
            }
        }
        Err(error) if interrupted_control_error(&error) => {}
        Err(error) => return Err(error),
    }
    if let Err(error) = control::kill(endpoint, short).await {
        kill_error = Some(error);
    }
    let deadline = tokio::time::Instant::now() + STOP_TIMEOUT;
    let mut last_error: Option<io::Error>;
    let mut next_question = tokio::time::Instant::now();
    // A service that returns knows nothing of an earlier request and restarts
    // the jobs it takes over.
    let mut kill_again = kill_error.as_ref().is_some_and(interrupted_control_error);
    // Agent View jobs can outlive their control harness. This adapter owns a
    // job identifier, not a process identity it can verify has exited, so only
    // a successful authoritative listing without that job confirms removal.
    // Once the service is gone, the job's host must have exited and the Claude
    // command must report the job ended.
    loop {
        match control::list(endpoint).await {
            Ok(jobs)
                if !jobs
                    .iter()
                    .any(|value| value.get("short").and_then(Value::as_str) == Some(short)) =>
            {
                return Ok(());
            }
            Ok(jobs) => {
                last_error = None;
                if let Some(exit) = exit
                    && exit.observe(endpoint, &jobs, short).await
                    && kill_again
                {
                    kill_error = control::kill(endpoint, short).await.err();
                    kill_again = kill_error.as_ref().is_some_and(interrupted_control_error);
                }
            }
            Err(error) if interrupted_control_error(&error) => {
                kill_again = true;
                if let Some(exit) = exit
                    && matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    )
                    && tokio::time::Instant::now() >= next_question
                    && exit.host_exited()
                {
                    // A new service can take over while the command runs.
                    // In that case let the live list decide on the next pass.
                    let ended =
                        async { exit.reported(short).await && endpoint.still_absent().await };
                    if tokio::time::timeout_at(deadline, ended)
                        .await
                        .unwrap_or(false)
                    {
                        return Ok(());
                    }
                    next_question = tokio::time::Instant::now() + EXIT_QUESTION_INTERVAL;
                }
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
        if tokio::time::Instant::now() >= deadline {
            let observation = last_error
                .map(|error| format!(": {error}"))
                .unwrap_or_default();
            let kill = kill_error
                .map(|error| format!("; kill request also failed: {error}"))
                .unwrap_or_default();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("job removal was not confirmed{observation}{kill}"),
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn retryable_control_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::WouldBlock
    )
}

fn retryable_liveness_error(error: &io::Error) -> bool {
    retryable_control_error(error)
        || matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::TimedOut | io::ErrorKind::BrokenPipe
        )
}

/// A service that ends while it answers cuts the connection. That says nothing
/// about the job, so a stop keeps asking until its deadline.
fn interrupted_control_error(error: &io::Error) -> bool {
    retryable_liveness_error(error) || error.kind() == io::ErrorKind::UnexpectedEof
}

fn sustained_liveness_failure(
    failure: &mut Option<(tokio::time::Instant, String)>,
    now: tokio::time::Instant,
    error: &io::Error,
) -> Option<String> {
    let failure = failure.get_or_insert_with(|| (now, error.to_string()));
    failure.1 = error.to_string();
    (now.duration_since(failure.0) >= LIVENESS_FAILURE_TIMEOUT).then(|| failure.1.clone())
}

fn observe_live_job(
    jobs: io::Result<Vec<Value>>,
    short: &str,
    session_id: &str,
) -> io::Result<bool> {
    let jobs = jobs?;
    let matching = jobs
        .iter()
        .filter(|value| {
            value.get("short").and_then(Value::as_str) == Some(short)
                && value.get("sessionId").and_then(Value::as_str) == Some(session_id)
        })
        .collect::<Vec<_>>();
    let [value] = matching.as_slice() else {
        return Err(io::Error::new(
            if matching.is_empty() {
                io::ErrorKind::NotFound
            } else {
                io::ErrorKind::InvalidData
            },
            if matching.is_empty() {
                "Claude Agent View temporarily does not report the managed session"
            } else {
                "Claude Agent View reported duplicate managed-session records"
            },
        ));
    };
    let job = parse_job_required(value)?;
    validate_worker_version(&job)?;
    Ok(!matches!(
        value.get("tempo").and_then(Value::as_str),
        None | Some("idle" | "blocked")
    ))
}

fn parse_job(value: &Value) -> Option<Job> {
    let short = value.get("short")?.as_str()?.trim();
    let session_id = value.get("sessionId")?.as_str()?.trim();
    let cwd = value.get("cwd")?.as_str()?.trim();
    let cli_version = command::parse_version(value.get("cliVersion")?.as_str()?)?;
    valid_short_id(short)
        .then_some(())
        .and_then(|_| validate_session_id(session_id).ok())?;
    (!cwd.is_empty()).then(|| Job {
        short: short.to_owned(),
        session_id: session_id.to_owned(),
        cwd: PathBuf::from(cwd),
        cli_version,
    })
}

fn parse_job_required(value: &Value) -> io::Result<Job> {
    parse_job(value).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Claude Agent View returned an invalid managed-session record",
        )
    })
}

fn validate_worker_version(job: &Job) -> io::Result<()> {
    // Agent View upgrades its supervisor independently of surviving workers,
    // and can migrate idle sessions to a new worker without changing identity.
    // Validate support, not equality with the launcher or a previous worker.
    if job.cli_version >= command::MIN_VERSION {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "Claude Agent View worker version {}.{}.{} is unsupported; the managed session requires {}.{}.{} or newer",
            job.cli_version.0,
            job.cli_version.1,
            job.cli_version.2,
            command::MIN_VERSION.0,
            command::MIN_VERSION.1,
            command::MIN_VERSION.2,
        ),
    ))
}

fn with_cleanup_error(primary: io::Error, cleanup: io::Error) -> io::Error {
    io::Error::new(
        primary.kind(),
        resume_failure::CleanupFailure { primary, cleanup },
    )
}

fn with_optional_cleanup_error(primary: io::Error, cleanup: Option<io::Error>) -> io::Error {
    match cleanup {
        Some(cleanup) => with_cleanup_error(primary, cleanup),
        None => primary,
    }
}

/// Whether a managed session can accept CCCC as its driver right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quiescence {
    /// The worker is at its prompt: safe to attach and send input.
    Settled,
    /// A turn is running.
    Busy,
}

/// Only `tempo` is trusted. Agent View's `inFlight` and `outcome` bookkeeping
/// is not a reliable signal for attachability: `queued` stays incremented after
/// input delivered mid-turn has already been answered, `tasks` counts background
/// monitors and shells that never stop the prompt from accepting input, and
/// `outcome` survives `--resume`. Gating on them locked sessions out forever.
fn classify_quiescence(state: &Value) -> Quiescence {
    match state.get("tempo").and_then(Value::as_str) {
        Some("idle" | "blocked") => Quiescence::Settled,
        _ => Quiescence::Busy,
    }
}

fn unsettled_error(short: &str, state: &Value) -> io::Error {
    let field = |pointer: &str| {
        state
            .pointer(pointer)
            .map(|value| match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .unwrap_or_else(|| "?".into())
    };
    io::Error::new(
        io::ErrorKind::WouldBlock,
        format!(
            "Claude Agent View session {short} is still running a turn (tempo={}, tasks={}, queued={}); retry once it settles, or stop it with `claude stop {short}`",
            field("/tempo"),
            field("/inFlight/tasks"),
            field("/inFlight/queued"),
        ),
    )
}

/// Wait briefly for the session to be at its prompt. For a live worker this
/// absorbs the tail of a finishing turn; for a freshly woken one it covers the
/// window between the job appearing in `list` and Agent View rewriting state.
async fn await_settled(config_dir: &Path, job: &Job, expected_cwd: &Path) -> io::Result<Value> {
    let deadline = tokio::time::Instant::now() + LIVE_SETTLE_TIMEOUT;
    loop {
        let state = read_job_state(config_dir, job, expected_cwd)?;
        if classify_quiescence(&state) == Quiescence::Settled {
            return Ok(state);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(unsettled_error(&job.short, &state));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn read_job_state(config_dir: &Path, job: &Job, expected_cwd: &Path) -> io::Result<Value> {
    let state_path = config_dir.join("jobs").join(&job.short).join("state.json");
    let state = resume_binding::read_state(&state_path)?;
    if state.get("sessionId").and_then(Value::as_str) != Some(job.session_id.as_str())
        || state.get("daemonShort").and_then(Value::as_str) != Some(job.short.as_str())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Claude Agent View state identity does not match the control record",
        ));
    }
    let observed_cwd = job.cwd.canonicalize()?;
    if observed_cwd != expected_cwd.canonicalize()? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Claude Agent View session is bound to a different working directory",
        ));
    }
    Ok(state)
}

enum ClientCommand {
    Prompt {
        delegation_id: String,
        text: String,
        response: oneshot::Sender<io::Result<String>>,
    },
    Cancel {
        turn_id: String,
        response: oneshot::Sender<io::Result<()>>,
    },
    RegisterNativeInput {
        delegation_id: String,
        text: String,
        response: oneshot::Sender<io::Result<()>>,
    },
    ForgetNativeInput {
        delegation_id: String,
        response: oneshot::Sender<()>,
    },
    Close {
        response: oneshot::Sender<io::Result<()>>,
    },
}

struct PendingControl {
    delegation_id: String,
    text: String,
    turn_id: String,
    accepted_at: tokio::time::Instant,
    saw_activity: bool,
    quiescent_since: Option<tokio::time::Instant>,
}

pub(super) struct ClaudeClient {
    commands: mpsc::Sender<ClientCommand>,
    pub(super) events: broadcast::Sender<AnalystEvent>,
    running: Arc<AtomicBool>,
    task: Mutex<Option<JoinHandle<()>>>,
    endpoint: control::Endpoint,
    exit: JobExit,
    short: String,
}

impl ClaudeClient {
    #[allow(clippy::too_many_arguments)]
    async fn new(
        endpoint: control::Endpoint,
        exit: JobExit,
        short: String,
        session_id: String,
        state_path: PathBuf,
        config_dir: PathBuf,
        generation: String,
        skip_existing_transcript: bool,
        private_values: Vec<String>,
    ) -> io::Result<Self> {
        let (commands, receiver) = mpsc::channel(COMMAND_CAPACITY);
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let running = Arc::new(AtomicBool::new(true));
        let mut transcript = TranscriptFollower::new(
            state_path,
            config_dir,
            session_id.clone(),
            skip_existing_transcript,
        );
        transcript.initialize().await?;
        let task = tokio::spawn(run_client(
            receiver,
            endpoint.clone(),
            exit.clone(),
            short.clone(),
            session_id,
            transcript,
            generation,
            events.clone(),
            Arc::clone(&running),
            private_values,
        ));
        Ok(Self {
            commands,
            events,
            running,
            task: Mutex::new(Some(task)),
            endpoint,
            exit,
            short,
        })
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<AnalystEvent> {
        self.events.subscribe()
    }

    pub(super) fn running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    // The liveness monitor tolerates a missing job for ten seconds. A new
    // input cannot rely on that grace period: writing to the old terminal
    // would consume the input even if the job has already retired.
    async fn listed_for_input(&self) -> bool {
        observe_live_job(
            control::list(&self.endpoint).await,
            &self.short,
            &self.exit.session_id,
        )
        .is_ok()
            && self.running()
    }

    pub(super) async fn start_prompt(&self, delegation_id: &str, text: &str) -> io::Result<String> {
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(ClientCommand::Prompt {
                delegation_id: delegation_id.to_owned(),
                text: text.to_owned(),
                response: sender,
            })
            .await
            .map_err(|_| closed_error())?;
        receiver.await.map_err(|_| closed_error())?
    }

    pub(super) async fn register_native_input(
        &self,
        delegation_id: &str,
        text: &str,
    ) -> io::Result<()> {
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(ClientCommand::RegisterNativeInput {
                delegation_id: delegation_id.to_owned(),
                text: text.to_owned(),
                response: sender,
            })
            .await
            .map_err(|_| closed_error())?;
        receiver.await.map_err(|_| closed_error())?
    }

    pub(super) async fn forget_native_input(&self, delegation_id: &str) -> io::Result<()> {
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(ClientCommand::ForgetNativeInput {
                delegation_id: delegation_id.to_owned(),
                response: sender,
            })
            .await
            .map_err(|_| closed_error())?;
        receiver.await.map_err(|_| closed_error())
    }

    pub(super) async fn cancel(&self, turn_id: &str) -> io::Result<()> {
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(ClientCommand::Cancel {
                turn_id: turn_id.to_owned(),
                response: sender,
            })
            .await
            .map_err(|_| closed_error())?;
        receiver.await.map_err(|_| closed_error())?
    }

    pub(super) async fn close(&self) -> io::Result<()> {
        let (sender, receiver) = oneshot::channel();
        if self
            .commands
            .send(ClientCommand::Close { response: sender })
            .await
            .is_ok()
        {
            tokio::time::timeout(STOP_TIMEOUT + Duration::from_secs(1), receiver)
                .await
                .map_err(|_| {
                    unconfirmed_stop(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "stop confirmation timed out",
                    ))
                })?
                .map_err(|_| unconfirmed_stop(closed_error()))??;
        } else {
            stop_session(&self.endpoint, &self.short, &self.exit).await?;
        }
        let task = self.task.lock().ok().and_then(|mut task| task.take());
        if let Some(mut task) = task
            && tokio::time::timeout(STOP_TIMEOUT, &mut task).await.is_err()
        {
            task.abort();
            let _ = task.await;
        }
        self.running.store(false, Ordering::Release);
        Ok(())
    }
}

impl ClaudeClient {
    /// Request an exact-session stop without waiting for job disappearance.
    /// The launcher bounds this request separately during forced exit.
    pub(super) async fn kill_request(&self) -> io::Result<()> {
        control::kill(&self.endpoint, &self.short).await
    }
}

impl Drop for ClaudeClient {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Ok(mut task) = self.task.lock()
            && let Some(task) = task.take()
        {
            task.abort();
        }
    }
}

impl super::AnalystSession {
    pub(crate) async fn ready_for_chet_input(&self) -> bool {
        match &self.protocol {
            super::ManagedProtocol::Claude(client) => client.listed_for_input().await,
            _ => true,
        }
    }
}

#[cfg(all(test, unix))]
impl super::AnalystSession {
    /// A disconnected observer with a live provider job. Shutdown must still
    /// address that exact job and confirm its absence before retiring it.
    pub(crate) fn claude_for_shutdown_test(
        config_dir: &Path,
        short: &str,
        cleanup_paths: Vec<PathBuf>,
        observer_running: bool,
    ) -> Self {
        let (commands, receiver) = mpsc::channel(1);
        drop(receiver);
        let (events, _) = broadcast::channel(16);
        Self {
            binding: super::WorkspaceBinding {
                root: config_dir.into(),
            },
            generation: short.into(),
            runtime: cccc_contracts::ActorRuntime::Claude,
            endpoint: String::new(),
            thread_id: short.into(),
            remote_tui_prefix: Vec::new(),
            environment: BTreeMap::new(),
            protocol: super::ManagedProtocol::Claude(ClaudeClient {
                commands,
                events,
                running: Arc::new(AtomicBool::new(observer_running)),
                task: Mutex::new(None),
                endpoint: control::Endpoint::resolve(config_dir).expect("fixture endpoint"),
                exit: JobExit {
                    executable: config_dir.join("no-claude").to_string_lossy().into_owned(),
                    environment: BTreeMap::new(),
                    cwd: config_dir.into(),
                    session_id: short.into(),
                    host: Arc::default(),
                },
                short: short.into(),
            }),
            process: None,
            auxiliary_processes: Vec::new(),
            native_tui_command: None,
            cleanup_paths,
            thread_resumed: false,
            delegations: tokio::sync::Mutex::new(Default::default()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_client(
    mut commands: mpsc::Receiver<ClientCommand>,
    endpoint: control::Endpoint,
    exit: JobExit,
    short: String,
    session_id: String,
    mut transcript: TranscriptFollower,
    generation: String,
    events: broadcast::Sender<AnalystEvent>,
    running: Arc<AtomicBool>,
    private_values: Vec<String>,
) {
    let mut state =
        transcript::TranscriptState::new(generation.clone(), session_id.clone(), events.clone())
            .redacting(private_values);
    let mut pending: Option<PendingControl> = None;
    let mut native_inputs = std::collections::VecDeque::new();
    let mut transcript_tick = tokio::time::interval(Duration::from_millis(50));
    transcript_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut liveness_tick = tokio::time::interval(Duration::from_secs(1));
    liveness_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut terminal_error = None;
    let mut expected_close = false;
    let mut liveness_failure: Option<(tokio::time::Instant, String)> = None;

    'client: loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(ClientCommand::Prompt { delegation_id, text, response }) => {
                    if pending.is_some() || state.active_turn_id().is_some() {
                        let _ = response.send(Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            "Claude managed session already has an active or pending turn",
                        )));
                        continue;
                    }
                    match control::reply(&endpoint, &short, &text).await {
                        Ok(()) => {
                            let turn_id = format!("claude-{}", uuid::Uuid::new_v4().simple());
                            pending = Some(PendingControl {
                                delegation_id,
                                text,
                                turn_id: turn_id.clone(),
                                accepted_at: tokio::time::Instant::now(),
                                saw_activity: false,
                                quiescent_since: None,
                            });
                            let _ = response.send(Ok(turn_id));
                        }
                        Err(error) => {
                            let kind = error.kind();
                            let detail = error.to_string();
                            let _ = response.send(Err(io::Error::new(kind, detail.clone())));
                            if kind != io::ErrorKind::WouldBlock {
                                terminal_error = Some(detail);
                                break 'client;
                            }
                        }
                    }
                }
                Some(ClientCommand::Cancel { turn_id, response }) => {
                    let pending_matches = pending
                        .as_ref()
                        .is_some_and(|pending| pending.turn_id == turn_id);
                    let result = if state.active_turn_id() != Some(turn_id.as_str())
                        && !pending_matches
                    {
                        Err(io::Error::new(
                            io::ErrorKind::NotFound,
                            "Claude managed session has no matching active turn",
                        ))
                    } else {
                        control::interrupt(&endpoint, &short).await
                    };
                    let _ = response.send(result);
                }
                Some(ClientCommand::RegisterNativeInput { delegation_id, text, response }) => {
                    let _ = response.send(super::native_input::register(
                        &mut native_inputs,
                        delegation_id,
                        text,
                    ));
                }
                Some(ClientCommand::ForgetNativeInput { delegation_id, response }) => {
                    super::native_input::forget(&mut native_inputs, &delegation_id);
                    let _ = response.send(());
                }
                Some(ClientCommand::Close { response }) => {
                    match stop_session(&endpoint, &short, &exit).await {
                        Ok(()) => {
                            expected_close = true;
                            let _ = response.send(Ok(()));
                            break 'client;
                        }
                        Err(error) => {
                            let kind = error.kind();
                            let detail = error.to_string();
                            let _ = response.send(Err(io::Error::new(kind, detail)));
                        }
                    }
                }
                None => {
                    terminal_error = Some("Claude managed session client closed".into());
                    break 'client;
                }
            },
            _ = transcript_tick.tick() => {
                match transcript.poll().await {
                    Ok(records) => {
                        for record in records {
                            let result = {
                                let controlled = pending.as_ref().map(|pending| transcript::PendingPrompt {
                                    delegation_id: &pending.delegation_id,
                                    text: &pending.text,
                                    turn_id: &pending.turn_id,
                                });
                                let native = transcript::matching_native_input(&record, &native_inputs);
                                state.ingest_with_native(&record, controlled, native)
                            };
                            match result {
                                Ok(transcript::IngestOutcome::Controlled(turn_id)) => {
                                    debug_assert_eq!(
                                        pending.as_ref().map(|pending| pending.turn_id.as_str()),
                                        Some(turn_id.as_str())
                                    );
                                    pending = None;
                                }
                                Ok(transcript::IngestOutcome::Native(delegation_id)) => {
                                    debug_assert!(
                                        native_inputs.iter().any(|input| input.delegation_id == delegation_id)
                                    );
                                    super::native_input::forget(&mut native_inputs, &delegation_id);
                                }
                                Ok(transcript::IngestOutcome::None) => {}
                                Err(error) => {
                                    let detail = error.to_string();
                                    terminal_error = Some(detail);
                                    break 'client;
                                }
                            }
                        }
                    }
                    Err(error) => {
                        terminal_error = Some(error.to_string());
                        break 'client;
                    }
                }
            },
            _ = liveness_tick.tick() => {
                let jobs = control::list(&endpoint).await;
                if let Ok(jobs) = &jobs {
                    exit.observe(&endpoint, jobs, &short).await;
                }
                let observation = observe_live_job(jobs, &short, &session_id);
                match observation {
                    Ok(active) => {
                        liveness_failure = None;
                        if let Some(pending) = pending.as_mut() {
                            let now = tokio::time::Instant::now();
                            if active {
                                pending.saw_activity = true;
                                pending.quiescent_since = None;
                            } else if pending.saw_activity {
                                let settled = pending.quiescent_since.get_or_insert(now);
                                if now.duration_since(*settled)
                                    >= PROMPT_SETTLED_CORRELATION_TIMEOUT
                                {
                                    terminal_error = Some("Claude completed a controlled prompt without publishing its transcript correlation".into());
                                    break 'client;
                                }
                            } else if now.duration_since(pending.accepted_at)
                                >= PROMPT_ACTIVITY_TIMEOUT
                            {
                                terminal_error = Some("Claude accepted a controlled prompt but neither started work nor published its transcript correlation".into());
                                break 'client;
                            }
                        }
                    }
                    Err(error) if retryable_liveness_error(&error) => {
                        let now = tokio::time::Instant::now();
                        if let Some(reason) = sustained_liveness_failure(
                            &mut liveness_failure,
                            now,
                            &error,
                        ) {
                            terminal_error = Some(reason);
                            break 'client;
                        }
                    }
                    Err(error) => {
                        terminal_error = Some(error.to_string());
                        break 'client;
                    }
                }
            }
        }
    }
    running.store(false, Ordering::Release);
    // Receivers may own the client through their session. Always wake them,
    // including a normal close, or their own sender keeps recv() alive forever.
    let _ = events.send(AnalystEvent {
        generation,
        message: json!({
            "method":MANAGED_AGENT_DISCONNECTED_METHOD,
            "params":{"threadId":session_id,"reason":terminal_error,"expected":expected_close}
        }),
        requested_delegation_id: None,
    });
}

async fn transcript_file_identity(file: &tokio::fs::File) -> io::Result<same_file::Handle> {
    // Retain an open handle: file identifiers must not be recycled between polls.
    // same-file uses stable platform APIs, including on our Windows MSRV.
    same_file::Handle::from_file(file.try_clone().await?.into_std().await)
}

struct TranscriptFollower {
    state_path: PathBuf,
    config_dir: PathBuf,
    session_id: String,
    path: Option<PathBuf>,
    identity: Option<same_file::Handle>,
    offset: u64,
    partial: Vec<u8>,
    partial_since: Option<tokio::time::Instant>,
    skip_existing: bool,
    discovered_from_store: bool,
    stale_published_path: Option<PathBuf>,
    continuity: transcript_continuity::Continuity,
}

impl TranscriptFollower {
    fn new(
        state_path: PathBuf,
        config_dir: PathBuf,
        session_id: String,
        skip_existing: bool,
    ) -> Self {
        Self {
            state_path,
            config_dir,
            session_id,
            path: None,
            identity: None,
            offset: 0,
            partial: Vec::new(),
            partial_since: None,
            skip_existing,
            discovered_from_store: false,
            stale_published_path: None,
            continuity: transcript_continuity::Continuity::default(),
        }
    }

    #[cfg(test)]
    fn set_continuity_timeout(&mut self, timeout: Duration) {
        self.continuity = std::mem::take(&mut self.continuity).with_timeout(timeout);
    }

    async fn initialize(&mut self) -> io::Result<()> {
        // A fresh Agent View job does not create linkScanPath or its transcript
        // until the first prompt. Validate an already-published path now, but
        // let poll() discover a fresh transcript after control admission.
        if !self.skip_existing {
            return self.discover_path().await;
        }
        let deadline = tokio::time::Instant::now() + TRANSCRIPT_READY_TIMEOUT;
        loop {
            match self.discover_path().await {
                Ok(()) => {}
                Err(error)
                    if error.kind() == io::ErrorKind::NotFound
                        && tokio::time::Instant::now() < deadline => {}
                Err(error) => return Err(error),
            }
            if self.path.is_some() {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(resume_failure::Rejection::MissingHistory.error());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn poll(&mut self) -> io::Result<Vec<Value>> {
        let active = self.path.is_some();
        let result = self.poll_inner().await;
        if active {
            self.continuity.settle(result)
        } else {
            result
        }
    }

    async fn poll_inner(&mut self) -> io::Result<Vec<Value>> {
        self.discover_path().await?;
        let Some(path) = self.path.as_ref() else {
            return Ok(Vec::new());
        };
        let mut file = tokio::fs::File::open(path).await?;
        let metadata = file.metadata().await?;
        if self.identity.as_ref() != Some(&transcript_file_identity(&file).await?) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude transcript file was replaced while the session was active",
            ));
        }
        if metadata.len() < self.offset {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude transcript was truncated while the session was active",
            ));
        }
        if metadata.len() == self.offset {
            self.require_complete_tail()?;
            return Ok(Vec::new());
        }
        file.seek(std::io::SeekFrom::Start(self.offset)).await?;
        let wanted = metadata
            .len()
            .saturating_sub(self.offset)
            .min(MAX_TRANSCRIPT_READ_BYTES);
        let mut bytes = Vec::with_capacity(wanted as usize);
        file.take(wanted).read_to_end(&mut bytes).await?;
        self.offset = self.offset.saturating_add(bytes.len() as u64);
        self.continuity.consume(&bytes);
        self.partial.extend(bytes);
        let records =
            transcript_buffer::take_records(&mut self.partial, MAX_TRANSCRIPT_LINE_BYTES)?;
        self.partial_since = (!self.partial.is_empty()).then(tokio::time::Instant::now);
        Ok(records)
    }

    fn require_complete_tail(&self) -> io::Result<()> {
        if self.partial_since.is_some_and(|started| {
            tokio::time::Instant::now().duration_since(started) >= PARTIAL_TAIL_TIMEOUT
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude transcript ended with an incomplete record",
            ));
        }
        Ok(())
    }

    async fn discover_path(&mut self) -> io::Result<()> {
        let metadata = match tokio::fs::symlink_metadata(&self.state_path).await {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || metadata.len() > MAX_STATE_BYTES
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude Agent View state file failed validation",
            ));
        }
        let bytes = tokio::fs::read(&self.state_path).await?;
        let Ok(state) = serde_json::from_slice::<Value>(&bytes) else {
            // Agent View may replace this small file while it is being read;
            // retry on the next poll before declaring transcript corruption.
            return Ok(());
        };
        let published = state
            .get("linkScanPath")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let path = if let Some(value) = published {
            PathBuf::from(value)
        } else {
            if self.path.is_some() && !self.discovered_from_store {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Claude Agent View stopped publishing the active transcript",
                ));
            }
            let Some(path) = transcript_path::find(&self.config_dir, &self.session_id)? else {
                return Ok(());
            };
            self.discovered_from_store = true;
            path
        };
        let filename = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        if filename != format!("{}.jsonl", self.session_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude Agent View state referenced a different transcript identity",
            ));
        }
        let path = transcript_path::recover_missing(
            &self.config_dir,
            &self.session_id,
            path,
            self.path.as_deref(),
            &mut self.stale_published_path,
            self.skip_existing,
        )
        .await?;
        let metadata = tokio::fs::symlink_metadata(&path).await?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude transcript must be a regular file",
            ));
        }
        let canonical = tokio::fs::canonicalize(&path).await?;
        let projects = tokio::fs::canonicalize(self.config_dir.join("projects")).await?;
        if !canonical.starts_with(&projects) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Claude transcript escaped the configured session store",
            ));
        }
        let mut file = tokio::fs::File::open(&canonical).await?;
        let metadata = file.metadata().await?;
        let identity = transcript_file_identity(&file).await?;
        if let Some(current) = self.path.as_ref() {
            if current != &canonical {
                // A move must retire the old path and leave exactly one session file.
                match tokio::fs::symlink_metadata(current).await {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                    Ok(_) => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Claude transcript move left competing history files",
                        ));
                    }
                }
                let candidate = transcript_path::find(&self.config_dir, &self.session_id)?
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::NotFound,
                            "Claude relocated transcript is missing",
                        )
                    })?;
                if tokio::fs::canonicalize(candidate).await? != canonical {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Claude transcript relocation candidate changed",
                    ));
                }
                self.continuity.verify(&mut file, self.offset).await?;
                self.identity = Some(identity);
                self.path = Some(canonical);
                self.stale_published_path = None;
                return Ok(());
            }
            if current != &canonical || self.identity.as_ref() != Some(&identity) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Claude Agent View rotated the transcript while the session was active",
                ));
            }
            return Ok(());
        }
        self.offset = if self.skip_existing {
            metadata.len()
        } else {
            0
        };
        self.skip_existing = false;
        self.continuity.initialize(&mut file, self.offset).await?;
        self.identity = Some(identity);
        self.path = Some(canonical);
        Ok(())
    }
}

fn parse_short_id(text: &str) -> Option<String> {
    text.split(|character: char| !character.is_ascii_hexdigit())
        .find(|value| valid_short_id(value))
        .map(|value| value.to_ascii_lowercase())
}

fn valid_short_id(value: &str) -> bool {
    value.len() == 8 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_session_id(value: &str) -> io::Result<()> {
    uuid::Uuid::parse_str(value)
        .map(|_| ())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid Claude session id"))
}

fn nonempty_detail<'a>(preferred: &'a str, fallback: &'a str) -> &'a str {
    if preferred.trim().is_empty() {
        fallback.trim()
    } else {
        preferred.trim()
    }
}

fn closed_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "Claude managed session is closed",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn only_native_prelaunch_refusals_prove_absence_after_an_unsuccessful_launch() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().expect("isolated test directory");
        for (detail, absent) in [
            (
                "--bg with bypassPermissions requires accepting the disclaimer first",
                true,
            ),
            ("background launcher failed unexpectedly", false),
        ] {
            let executable = temp.path().join("fake-claude");
            std::fs::write(&executable, format!("#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.281 (Claude Code)'; exit 0; fi\nprintf '%s\\n' '{detail}' >&2\nexit 1\n")).expect("write fixture file");
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
                .expect("make fake provider executable");
            let result = launch(
                command::PreparedClaude {
                    executable: executable.to_string_lossy().into_owned(),
                    arguments: Vec::new(),
                    launch_environment: BTreeMap::new(),
                    config_dir: temp.path().join("config"),
                    settings_path: temp.path().join("settings.json"),
                    private_values: Vec::new(),
                },
                temp.path(),
                "test-generation",
                SessionPurpose::Actor,
                None,
                false,
                None,
            )
            .await;
            let Err(failure) = result else {
                panic!("fixture must refuse launch");
            };
            assert_eq!(failure.job_absence_confirmed, absent, "{detail}");
        }
    }

    #[cfg(unix)]
    struct ControlDirectory(PathBuf);

    #[cfg(unix)]
    impl Drop for ControlDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Install a control key under `config_dir` and bind a control socket
    /// where `control::Endpoint::resolve` looks for it. Returns the canonical
    /// config directory that callers must resolve the endpoint from.
    #[cfg(unix)]
    fn bind_fake_control(
        config_dir: &Path,
    ) -> (PathBuf, tokio::net::UnixListener, ControlDirectory) {
        use sha2::{Digest, Sha256};
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        std::fs::create_dir_all(config_dir.join("daemon")).expect("daemon config");
        let control_key = config_dir.join("daemon/control.key");
        std::fs::write(&control_key, "0123456789abcdef0123456789abcdef\n").expect("control key");
        std::fs::set_permissions(&control_key, std::fs::Permissions::from_mode(0o600))
            .expect("control key permissions");
        let config_dir = config_dir.canonicalize().expect("canonical config");
        let digest = format!(
            "{:x}",
            Sha256::digest(config_dir.to_string_lossy().as_bytes())
        );
        let control_dir = Path::new("/tmp")
            .join(format!(
                "cc-daemon-{}",
                config_dir.metadata().expect("metadata").uid()
            ))
            .join(&digest[..8]);
        std::fs::create_dir_all(&control_dir).expect("control directory");
        std::fs::set_permissions(&control_dir, std::fs::Permissions::from_mode(0o700))
            .expect("control directory permissions");
        let guard = ControlDirectory(control_dir.clone());
        let listener = tokio::net::UnixListener::bind(control_dir.join("control.sock"))
            .expect("control socket");
        (config_dir, listener, guard)
    }

    #[cfg(unix)]
    async fn unconfirmed_after_logical_timeout(
        endpoint: &control::Endpoint,
        short: &str,
    ) -> io::Error {
        tokio::time::pause();
        let started = tokio::time::Instant::now();
        let error = kill_and_confirm(endpoint, short)
            .await
            .expect_err("unconfirmed stop must fail");
        // Every control request here fails at once, so the paused clock moves
        // only through the confirmation loop's own waits: this is the logical
        // time it actually waited.
        let waited = started.elapsed();
        assert!(
            waited >= STOP_TIMEOUT && waited < STOP_TIMEOUT + Duration::from_secs(1),
            "stop confirmation must wait the full configured timeout, waited {waited:?}"
        );
        error
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn named_rollback_confirms_only_its_exact_job_and_refuses_incomplete_lists() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        for (initial, confirmed, kills) in [
            (json!([]), true, 0),
            (
                json!([{"name":"another-member","short":"11111111"}]),
                true,
                0,
            ),
            (
                json!([{"name":"cccc-actor-fixture","short":"abcdef12"},{"name":"another-member","short":"11111111"}]),
                true,
                1,
            ),
            (json!([{"short":"abcdef12"}]), false, 0),
            (
                json!([{"name":"cccc-actor-fixture","short":"bad"}]),
                false,
                0,
            ),
            (
                json!([{"name":"cccc-actor-fixture","short":"abcdef12"},{"name":"cccc-actor-fixture","short":"12345678"}]),
                false,
                0,
            ),
        ] {
            let temp = tempfile::tempdir().expect("isolated test directory");
            let (config, listener, _directory) = bind_fake_control(&temp.path().join("config"));
            let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
            let recorded = seen.clone();
            let server = tokio::spawn(async move {
                let mut jobs = initial.as_array().expect("array result").clone();
                loop {
                    let (stream, _) = listener
                        .accept()
                        .await
                        .expect("accept fake control connection");
                    let mut stream = BufReader::new(stream);
                    let mut line = String::new();
                    stream
                        .read_line(&mut line)
                        .await
                        .expect("read fake control request");
                    let request: Value =
                        serde_json::from_str(&line).expect("decode test protocol frame");
                    let response = match request["op"].as_str().expect("string result") {
                        "list" => json!({"ok":true,"op":"list","jobs":jobs}),
                        "kill" => {
                            let short =
                                request["short"].as_str().expect("string result").to_owned();
                            recorded
                                .lock()
                                .expect("fixture registry lock")
                                .push(short.clone());
                            jobs.retain(|job| job["short"] != short);
                            json!({"ok":true,"op":"kill"})
                        }
                        other => panic!("unexpected operation {other}"),
                    };
                    stream
                        .get_mut()
                        .write_all(format!("{response}\n").as_bytes())
                        .await
                        .expect("write fake control response");
                }
            });
            let result = rollback_named_job(&config, "cccc-actor-fixture").await;
            server.abort();
            assert_eq!(result.is_ok(), confirmed, "{result:?}");
            let seen = seen.lock().expect("fixture registry lock");
            assert_eq!(seen.len(), kills);
            assert!(seen.iter().all(|short| short == "abcdef12"));
        }
    }

    #[test]
    fn parses_only_exact_short_ids() {
        assert_eq!(
            parse_short_id("backgrounded · a1B2c3D4 · analyst"),
            Some("a1b2c3d4".into())
        );
        assert_eq!(parse_short_id("abc def 123456789"), None);
    }

    #[test]
    fn validates_job_identity() {
        let temp = tempfile::tempdir().expect("tempdir");
        let config = temp.path().join("config");
        let cwd = temp.path().join("workspace");
        let short = "1234abcd";
        let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        std::fs::create_dir_all(config.join("jobs").join(short)).expect("jobs");
        std::fs::create_dir(&cwd).expect("cwd");
        let state_path = config.join("jobs").join(short).join("state.json");
        cccc_core::fs::write_json(
            &state_path,
            &json!({
                "sessionId":session_id,
                "daemonShort":short,
                "inFlight":{"tasks":0,"queued":0},
                "tempo":"idle",
                "outcome":null,
            }),
        )
        .expect("state");
        let job = Job {
            short: short.into(),
            session_id: session_id.into(),
            cwd: cwd.clone(),
            cli_version: (2, 1, 259),
        };
        read_job_state(&config, &job, &cwd).expect("valid job");

        cccc_core::fs::write_json(
            &state_path,
            &json!({
                "sessionId":"00000000-0000-4000-8000-000000000000",
                "daemonShort":short,
                "tempo":"idle",
            }),
        )
        .expect("foreign state");
        assert_eq!(
            read_job_state(&config, &job, &cwd)
                .expect_err("foreign session")
                .kind(),
            io::ErrorKind::InvalidData
        );

        let other_cwd = temp.path().join("elsewhere");
        std::fs::create_dir(&other_cwd).expect("other cwd");
        cccc_core::fs::write_json(
            &state_path,
            &json!({"sessionId":session_id,"daemonShort":short,"tempo":"idle"}),
        )
        .expect("state");
        assert_eq!(
            read_job_state(&config, &job, &other_cwd)
                .expect_err("different workspace")
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn classifies_session_quiescence_by_tempo_only() {
        let settled = json!({"tempo":"idle","inFlight":{"tasks":0,"queued":0},"outcome":null});
        assert_eq!(classify_quiescence(&settled), Quiescence::Settled);

        // Agent View bookkeeping that used to lock sessions out for good:
        // an outcome kept across --resume, a queued counter left behind by
        // input answered mid-turn, and background monitors of a dead turn.
        let stale_outcome = json!({
            "tempo":"blocked",
            "inFlight":{"tasks":0,"queued":0,"kinds":[]},
            "outcome":{"kind":"done","summary":"earlier turn"},
        });
        assert_eq!(classify_quiescence(&stale_outcome), Quiescence::Settled);
        let stale_queue = json!({"tempo":"blocked","inFlight":{"tasks":0,"queued":1,"kinds":[]}});
        assert_eq!(classify_quiescence(&stale_queue), Quiescence::Settled);
        let background_monitor = json!({
            "tempo":"blocked",
            "inFlight":{"tasks":1,"queued":0,"kinds":["monitor"]},
            "needs":"API unavailable — retry",
        });
        assert_eq!(
            classify_quiescence(&background_monitor),
            Quiescence::Settled
        );
        let background_shell =
            json!({"tempo":"idle","inFlight":{"tasks":1,"queued":0,"kinds":["local_bash"]}});
        assert_eq!(classify_quiescence(&background_shell), Quiescence::Settled);

        // A running turn is the only thing that must not be double-driven.
        let working = json!({"tempo":"working","inFlight":{"tasks":1,"queued":0}});
        assert_eq!(classify_quiescence(&working), Quiescence::Busy);
        let active = json!({"tempo":"active","inFlight":{"tasks":0,"queued":0}});
        assert_eq!(classify_quiescence(&active), Quiescence::Busy);
        let missing_tempo = json!({"inFlight":{"tasks":0,"queued":0}});
        assert_eq!(classify_quiescence(&missing_tempo), Quiescence::Busy);
    }

    #[test]
    fn unsettled_error_is_retryable_and_actionable() {
        let state = json!({"tempo":"active","inFlight":{"tasks":1,"queued":0}});
        let error = unsettled_error("1234abcd", &state);
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        let text = error.to_string();
        assert!(text.contains("tempo=active"), "{text}");
        assert!(text.contains("claude stop 1234abcd"), "{text}");
    }

    #[test]
    fn control_startup_retries_only_transient_endpoint_errors() {
        assert!(retryable_control_error(&io::Error::new(
            io::ErrorKind::ConnectionRefused,
            "starting"
        )));
        assert!(!retryable_control_error(&io::Error::new(
            io::ErrorKind::PermissionDenied,
            "wrong owner"
        )));
        assert!(!retryable_control_error(&io::Error::new(
            io::ErrorKind::InvalidData,
            "protocol drift"
        )));
    }

    #[test]
    fn managed_job_requires_a_supported_worker_version() {
        let value = json!({
            "short":"1234abcd",
            "sessionId":"52b41c61-e23c-4b7c-8b60-809c347451b5",
            "cwd":"/tmp/workspace",
            "cliVersion":"2.1.260",
        });
        let job = parse_job_required(&value).expect("versioned job");
        validate_worker_version(&job).expect("supported worker");
        let mut outdated = job;
        outdated.cli_version = (2, 1, 258);
        assert_eq!(
            validate_worker_version(&outdated)
                .expect_err("outdated worker")
                .kind(),
            io::ErrorKind::Unsupported
        );

        let mut missing_version = value;
        missing_version
            .as_object_mut()
            .expect("job object")
            .remove("cliVersion");
        assert_eq!(
            parse_job_required(&missing_version)
                .expect_err("unversioned worker")
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn liveness_accepts_supported_worker_upgrades_but_rejects_identity_changes() {
        let short = "1234abcd";
        let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        let mut job = json!({
            "short":short, "sessionId":session_id, "cwd":"/tmp/workspace",
            "cliVersion":"2.1.261", "tempo":"idle",
        });
        for version in ["2.1.261", "2.1.263"] {
            job["cliVersion"] = json!(version);
            assert!(
                !observe_live_job(Ok(vec![job.clone()]), short, session_id)
                    .expect("same session survives supported worker upgrade")
            );
        }
        let duplicate = observe_live_job(Ok(vec![job.clone(), job.clone()]), short, session_id)
            .expect_err("ambiguous identity");
        assert_eq!(duplicate.kind(), io::ErrorKind::InvalidData);
        job["cliVersion"] = json!("2.1.258");
        let outdated = observe_live_job(Ok(vec![job.clone()]), short, session_id)
            .expect_err("unsupported replacement worker");
        assert_eq!(outdated.kind(), io::ErrorKind::Unsupported);
        assert!(!retryable_liveness_error(&outdated));
        job["cliVersion"] = json!("2.1.263");
        job["sessionId"] = json!("52b41c61-e23c-4b7c-8b60-809c347451b6");
        assert_eq!(
            observe_live_job(Ok(vec![job]), short, session_id)
                .expect_err("same short ID cannot substitute another session")
                .kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn liveness_absence_is_retryable_but_protocol_drift_is_not() {
        let short = "1234abcd";
        let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        let missing = observe_live_job(Ok(Vec::new()), short, session_id).expect_err("missing job");
        assert!(retryable_liveness_error(&missing));

        let malformed = observe_live_job(
            Ok(vec![json!({
                "short":short,
                "sessionId":session_id,
                "cwd":"/tmp/workspace",
            })]),
            short,
            session_id,
        )
        .expect_err("missing version");
        assert_eq!(malformed.kind(), io::ErrorKind::InvalidData);
        assert!(!retryable_liveness_error(&malformed));

        assert!(
            observe_live_job(
                Ok(vec![json!({
                    "short":short,
                    "sessionId":session_id,
                    "cwd":"/tmp/workspace",
                    "cliVersion":"2.1.260",
                    "tempo":"active",
                })]),
                short,
                session_id,
            )
            .expect("active observation")
        );
        assert!(
            !observe_live_job(
                Ok(vec![json!({
                    "short":short,
                    "sessionId":session_id,
                    "cwd":"/tmp/workspace",
                    "cliVersion":"2.1.260",
                    "tempo":"idle",
                })]),
                short,
                session_id,
            )
            .expect("idle observation")
        );

        let now = tokio::time::Instant::now();
        let mut failure = None;
        assert!(sustained_liveness_failure(&mut failure, now, &missing).is_none());
        assert!(
            sustained_liveness_failure(
                &mut failure,
                now + LIVENESS_FAILURE_TIMEOUT - Duration::from_millis(1),
                &missing,
            )
            .is_none(),
            "one or more transient observations inside the grace period must keep the live TUI attached"
        );
        assert!(
            sustained_liveness_failure(&mut failure, now + LIVENESS_FAILURE_TIMEOUT, &missing,)
                .is_some(),
            "a sustained unverifiable session must eventually fail closed"
        );
    }

    #[tokio::test]
    async fn fresh_follower_discovers_transcript_after_first_prompt() {
        let temp = tempfile::tempdir().expect("tempdir");
        let config_dir = temp.path().join("config");
        let projects_dir = config_dir.join("projects/workspace");
        let job_dir = config_dir.join("jobs/1234abcd");
        let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        std::fs::create_dir_all(&projects_dir).expect("projects");
        std::fs::create_dir_all(&job_dir).expect("job");
        let state_path = job_dir.join("state.json");
        cccc_core::fs::write_json(
            &state_path,
            &json!({"sessionId":session_id,"detail":"(idle — send a prompt to start)"}),
        )
        .expect("idle state");

        let mut follower =
            TranscriptFollower::new(state_path.clone(), config_dir, session_id.into(), false);
        follower.initialize().await.expect("fresh idle follower");
        assert!(follower.poll().await.expect("idle poll").is_empty());

        let transcript_path = projects_dir.join(format!("{session_id}.jsonl"));
        let first = json!({
            "type":"user",
            "sessionId":session_id,
            "promptId":"first-prompt",
            "message":{"content":"first work"},
        });
        std::fs::write(&transcript_path, format!("{first}\n")).expect("first transcript");
        cccc_core::fs::write_json(&state_path, &json!({"linkScanPath":transcript_path}))
            .expect("materialized state");

        assert_eq!(follower.poll().await.expect("first records"), [first]);
    }

    #[tokio::test]
    async fn resumed_follower_fences_history_before_accepting_new_work() {
        use std::io::Write as _;

        let temp = tempfile::tempdir().expect("tempdir");
        let config_dir = temp.path().join("config");
        let projects_dir = config_dir.join("projects/workspace");
        let job_dir = config_dir.join("jobs/1234abcd");
        let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        std::fs::create_dir_all(&projects_dir).expect("projects");
        std::fs::create_dir_all(&job_dir).expect("job");
        let transcript_path = projects_dir.join(format!("{session_id}.jsonl"));
        std::fs::write(
            &transcript_path,
            format!(
                "{}\n",
                json!({
                    "type":"user",
                    "sessionId":session_id,
                    "promptId":"old-prompt",
                    "message":{"content":"old work"},
                })
            ),
        )
        .expect("old transcript");
        let state_path = job_dir.join("state.json");
        cccc_core::fs::write_json(&state_path, &json!({"linkScanPath":transcript_path}))
            .expect("state");

        let mut follower = TranscriptFollower::new(state_path, config_dir, session_id.into(), true);
        follower.initialize().await.expect("history fence");
        let next = json!({
            "type":"user",
            "sessionId":session_id,
            "promptId":"new-prompt",
            "message":{"content":"new work"},
        });
        let mut transcript = std::fs::OpenOptions::new()
            .append(true)
            .open(&transcript_path)
            .expect("open transcript");
        writeln!(transcript, "{next}").expect("append new record");

        assert_eq!(follower.poll().await.expect("new records"), [next]);
    }

    #[test]
    fn only_positive_empty_job_evidence_allows_transcript_free_resume() {
        let temp = tempfile::tempdir().expect("tempdir");

        let id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        let empty = json!({"sessionId":id,"intent":"","linkScanOffset":0,"linkScanPath":null,"output":null,"tokens":null});
        assert!(resume_binding::known_empty(temp.path(), id, &empty).expect("empty"));
        assert!(!resume_binding::known_empty(temp.path(), "other", &empty).expect("unknown"));
        let mut counted_empty = empty.clone();
        counted_empty["tokens"] = json!(0);
        assert!(
            resume_binding::known_empty(temp.path(), id, &counted_empty)
                .expect("zero usage is still empty")
        );
        for (field, value) in [
            ("intent", json!("first prompt")),
            ("linkScanOffset", json!(42)),
            ("linkScanPath", json!("missing-history.jsonl")),
            ("output", json!("answer")),
            ("tokens", json!(1)),
            ("tokens", json!("0")),
            ("tokens", json!(-1)),
        ] {
            let mut state = empty.clone();
            state[field] = value;
            assert!(
                !resume_binding::known_empty(temp.path(), id, &state).expect("history required"),
                "{field}"
            );
        }
        let project = temp.path().join("projects/workspace");
        std::fs::create_dir_all(&project).expect("project");
        std::fs::write(project.join(format!("{id}.jsonl")), b"{}\n").expect("unpublished history");
        assert!(
            !resume_binding::known_empty(temp.path(), id, &empty)
                .expect("unpublished history must be retained")
        );
    }

    #[tokio::test]
    async fn follower_detects_same_path_replacement_with_equal_length() {
        let temp = tempfile::tempdir().expect("tempdir");
        let project = temp.path().join("projects/workspace");
        std::fs::create_dir_all(&project).expect("project");
        let id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        let path = project.join(format!("{id}.jsonl"));
        let state = temp.path().join("state.json");
        std::fs::write(&path, b"{}\n").expect("transcript");
        cccc_core::fs::write_json(&state, &json!({"linkScanPath":path})).expect("state");
        let mut follower = TranscriptFollower::new(state, temp.path().into(), id.into(), true);
        follower.initialize().await.expect("initialize");
        std::fs::rename(&path, project.join("old.jsonl")).expect("retain old file");
        std::fs::write(&path, b"{}\n").expect("replacement");
        assert_eq!(
            follower
                .poll()
                .await
                .expect_err("replacement must fail")
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[tokio::test]
    async fn follower_rejects_transcript_rotation_and_stale_partial_tail() {
        let temp = tempfile::tempdir().expect("tempdir");
        let config_dir = temp.path().join("config");
        let first_dir = config_dir.join("projects/first");
        let second_dir = config_dir.join("projects/second");
        let job_dir = config_dir.join("jobs/1234abcd");
        let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        std::fs::create_dir_all(&first_dir).expect("first project");
        std::fs::create_dir_all(&second_dir).expect("second project");
        std::fs::create_dir_all(&job_dir).expect("job");
        let first = first_dir.join(format!("{session_id}.jsonl"));
        let second = second_dir.join(format!("{session_id}.jsonl"));
        std::fs::write(&first, b"{").expect("partial transcript");
        std::fs::write(&second, b"").expect("replacement transcript");
        let state_path = job_dir.join("state.json");
        cccc_core::fs::write_json(&state_path, &json!({"linkScanPath":first}))
            .expect("initial state");

        let mut follower =
            TranscriptFollower::new(state_path.clone(), config_dir, session_id.into(), false);
        follower.initialize().await.expect("initialize");
        assert!(follower.poll().await.expect("read partial").is_empty());
        follower.partial_since = Some(tokio::time::Instant::now() - PARTIAL_TAIL_TIMEOUT);
        assert_eq!(
            follower
                .poll()
                .await
                .expect_err("stale partial tail")
                .kind(),
            io::ErrorKind::InvalidData
        );

        follower.partial.clear();
        follower.partial_since = None;
        cccc_core::fs::write_json(&state_path, &json!({"linkScanPath":second}))
            .expect("rotated state");
        assert_eq!(
            follower
                .poll()
                .await
                .expect_err("rotated transcript")
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agent_view_launch_control_transcript_and_stop_share_one_session() {
        exercise_managed_session(false, true, false, ("2.1.259", "2.1.259"), false).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn transcript_failure_stops_the_owned_background_job() {
        exercise_managed_session(true, false, false, ("2.1.259", "2.1.259"), false).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn actor_transcript_failure_stops_job_and_releases_reader() {
        exercise_managed_session(true, true, false, ("2.1.259", "2.1.259"), false).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn resume_ack_keeps_managed_control_and_delivery_alive() {
        exercise_managed_session(false, true, true, ("2.1.259", "2.1.259"), false).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn upgraded_cli_can_start_with_a_supported_older_background_worker() {
        exercise_managed_session(false, true, false, ("2.1.263", "2.1.261"), false).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn upgraded_cli_can_readopt_and_use_a_supported_older_session() {
        exercise_managed_session(false, true, false, ("2.1.263", "2.1.261"), true).await;
    }

    #[cfg(unix)]
    async fn exercise_managed_session(
        fail_transcript: bool,
        actor_reader: bool,
        resume_ack: bool,
        versions: (&str, &'static str),
        re_adopt: bool,
    ) {
        use std::os::unix::fs::PermissionsExt;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let temp = tempfile::tempdir().expect("tempdir");
        let config_dir = temp.path().join("config");
        let workspace = temp.path().join("workspace");
        let executable = temp.path().join("claude");
        let short = "abcdef12";
        let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
        std::fs::create_dir_all(config_dir.join("daemon")).expect("daemon config");
        std::fs::create_dir_all(config_dir.join("jobs").join(short)).expect("job state");
        std::fs::create_dir_all(config_dir.join("projects/workspace")).expect("projects");
        std::fs::create_dir(&workspace).expect("workspace");
        std::fs::write(
            &executable,
            format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  printf '{} (Claude Code)\\n'\nelse\n  printf 'started · abcdef12\\n'\nfi\n", versions.0),
        )
        .expect("fake Claude");
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            .expect("executable permissions");
        let (config_dir, listener, _control_directory) = bind_fake_control(&config_dir);

        let transcript_path = config_dir
            .join("projects/workspace")
            .join(format!("{session_id}.jsonl"));
        let state_path = config_dir.join("jobs").join(short).join("state.json");
        let settings_path = temp.path().join("managed-settings.json");
        let arguments = vec![
            "--settings".to_owned(),
            settings_path.to_string_lossy().into_owned(),
            "--mcp-config".to_owned(),
            json!({"mcpServers":{"cccc":{"command":"cccc","args":["mcp"],"env":{
                "CCCC_HOME":"fixture","CCCC_GROUP_ID":"group","CCCC_ACTOR_ID":"actor"
            }}}})
            .to_string(),
        ];
        cccc_core::fs::write_json(
            &state_path,
            &json!({
                "sessionId":session_id,
                "daemonShort":short,
                "respawnFlags":arguments,
                "cwd":workspace,
                "inFlight":{"tasks":0,"queued":0},
                "tempo":"idle",
                "intent":"", "linkScanOffset":0, "linkScanPath":null, "output":null, "tokens":null,
                "outcome":null,
                "detail":"(idle — send a prompt to start)",
            }),
        )
        .expect("state");

        let transcript_release = Arc::new(tokio::sync::Notify::new());
        let server_transcript_release = Arc::clone(&transcript_release);
        let server_transcript = transcript_path.clone();
        let server_state = state_path.clone();
        let server_workspace = workspace.clone();
        let reject_control = Arc::new(AtomicBool::new(false));
        let server_reject_control = Arc::clone(&reject_control);
        let missing = Arc::new(AtomicBool::new(false));
        let server_missing = Arc::clone(&missing);
        let worker_version = versions.1;
        let server = tokio::spawn(async move {
            let mut stopped = false;
            // After a kill the real supervisor keeps answering `list` with an
            // empty job set — and it must: the session's liveness poll and
            // `kill_and_confirm` share this socket, so exiting on the first
            // post-kill `list` can strand whichever caller did not win the
            // race against a dead socket until STOP_TIMEOUT. Serve stragglers
            // for a bounded window, then exit so teardown can await this task.
            let mut post_kill_deadline = None;
            loop {
                let accepted = match post_kill_deadline {
                    Some(deadline) => {
                        match tokio::time::timeout_at(deadline, listener.accept()).await {
                            Ok(accepted) => accepted.expect("accept"),
                            Err(_) => break,
                        }
                    }
                    None => listener.accept().await.expect("accept"),
                };
                let (stream, _) = accepted;
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.expect("request");
                let request: Value = serde_json::from_str(&line).expect("request JSON");
                let operation = request["op"].as_str().expect("operation");
                let response = match operation {
                    "list" if server_reject_control.load(Ordering::Acquire) => {
                        json!({"ok":false,"op":"list","error":"test control failure"})
                    }
                    "list" => {
                        if stopped || server_missing.load(Ordering::Acquire) {
                            json!({"ok":true,"op":"list","jobs":[]})
                        } else {
                            json!({
                                "ok":true,
                                "op":"list",
                                "jobs":[{
                                    "short":short,
                                    "sessionId":session_id,
                                    "cwd":server_workspace,
                                    "cliVersion":worker_version,
                                }],
                            })
                        }
                    }
                    "reply" => {
                        let prompt = request["text"].as_str().expect("prompt").to_owned();
                        let transcript_path = server_transcript.clone();
                        let state_path = server_state.clone();
                        let workspace = server_workspace.clone();
                        let transcript_release = Arc::clone(&server_transcript_release);
                        tokio::spawn(async move {
                            transcript_release.notified().await;
                            let mut records = Vec::new();
                            if resume_ack {
                                records.extend([
                                    json!({"type":"user","sessionId":session_id,"isMeta":true,
                                        "message":{"content":"Continue from where you left off."}}),
                                    json!({"type":"assistant","sessionId":session_id,"isApiErrorMessage":false,
                                        "message":{"model":"<synthetic>","content":[{"type":"text","text":"No response requested."}]}}),
                                ]);
                            }
                            records.extend([
                                json!({
                                    "type":"user",
                                    "sessionId":session_id,
                                    "promptId":"prompt-controlled",
                                    "message":{"content":prompt},
                                }),
                                json!({
                                    "type":"assistant",
                                    "sessionId":session_id,
                                    "message":{"content":[{"type":"text","text":"managed answer"}]},
                                }),
                                json!({
                                    "type":"system",
                                    "sessionId":session_id,
                                    "subtype":"turn_duration",
                                }),
                            ]);
                            tokio::fs::write(&transcript_path, [])
                                .await
                                .expect("create transcript");
                            cccc_core::fs::write_json(
                                &state_path,
                                &json!({
                                    "sessionId":session_id,
                                    "daemonShort":short,
                                    "cwd":workspace,
                                    "linkScanPath":transcript_path,
                                    "inFlight":{"tasks":1,"queued":0},
                                    "tempo":"working",
                                    "outcome":null,
                                }),
                            )
                            .expect("materialize transcript state");
                            let mut transcript = tokio::fs::OpenOptions::new()
                                .append(true)
                                .open(&transcript_path)
                                .await
                                .expect("open transcript");
                            for record in records {
                                transcript
                                    .write_all(format!("{record}\n").as_bytes())
                                    .await
                                    .expect("append transcript");
                            }
                            transcript.flush().await.expect("flush transcript");
                        });
                        json!({"ok":true,"op":"reply"})
                    }
                    "kill" => {
                        stopped = true;
                        post_kill_deadline =
                            Some(tokio::time::Instant::now() + Duration::from_millis(1500));
                        json!({"ok":true,"op":"kill"})
                    }
                    other => panic!("unexpected control operation: {other}"),
                };
                let stream = stream.get_mut();
                stream
                    .write_all(format!("{response}\n").as_bytes())
                    .await
                    .expect("response");
                stream.flush().await.expect("response flush");
            }
        });

        let launched = launch(
            command::PreparedClaude {
                executable: executable.to_string_lossy().into_owned(),
                arguments,
                launch_environment: BTreeMap::new(),
                config_dir,
                settings_path,
                private_values: Vec::new(),
            },
            &workspace,
            "generation-12345678",
            SessionPurpose::Actor,
            re_adopt.then_some(session_id),
            false,
            None,
        )
        .await
        .expect("launch Agent View");
        assert_eq!(launched.session_id, session_id);
        assert_eq!(launched.resumed, re_adopt);
        // This supervisor reports no PID. The job, not its host, is the
        // authority, even after a brief gap in the list.
        missing.store(true, Ordering::Release);
        assert!(!launched.protocol.listed_for_input().await);
        missing.store(false, Ordering::Release);
        assert!(
            tokio::time::timeout(Duration::from_secs(2), launched.protocol.listed_for_input())
                .await
                .expect("no wait for a host PID")
        );
        assert_eq!(
            launched.tui_command,
            [
                executable.to_string_lossy().into_owned(),
                "attach".into(),
                short.into(),
            ]
        );
        let mut events = launched.protocol.subscribe();
        let turn_id = launched
            .protocol
            .start_prompt("delegation-1", "inspect this")
            .await
            .expect("controlled prompt");
        assert!(turn_id.starts_with("claude-"));
        assert!(
            events.try_recv().is_err(),
            "control acceptance must not wait for transcript publication"
        );
        transcript_release.notify_one();

        let mut final_text = None;
        let mut completed = false;
        while !completed {
            let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
                .await
                .expect("event timeout")
                .expect("event");
            if event.message["method"] == "item/completed"
                && event.message["params"]["item"]["type"] == "agentMessage"
            {
                final_text = event.message["params"]["item"]["text"]
                    .as_str()
                    .map(str::to_owned);
            }
            completed = event.message["method"] == "turn/completed";
        }
        assert_eq!(final_text.as_deref(), Some("managed answer"));
        if !fail_transcript {
            transcript_autonomous_client_tests::verify_hidden_input_turn(
                &launched.protocol,
                &transcript_path,
            )
            .await;
            transcript_move_client_tests::verify_round_trip(
                &launched.protocol,
                &transcript_path,
                &state_path,
            )
            .await;
        }
        let session = Arc::new(super::super::AnalystSession {
            binding: super::super::WorkspaceBinding { root: workspace },
            generation: "generation-12345678".into(),
            runtime: cccc_contracts::ActorRuntime::Claude,
            endpoint: String::new(),
            thread_id: launched.session_id,
            remote_tui_prefix: Vec::new(),
            environment: launched.environment,
            protocol: super::super::ManagedProtocol::Claude(launched.protocol),
            process: None,
            auxiliary_processes: Vec::new(),
            native_tui_command: Some(launched.tui_command),
            cleanup_paths: launched.cleanup_paths,
            thread_resumed: launched.resumed,
            delegations: tokio::sync::Mutex::new(Default::default()),
        });
        let _lifecycle = if fail_transcript && !actor_reader {
            let lifecycle = crate::ops::codex_voice_lifecycle::AnalystLifecycle::start(session);
            let mut transcript = tokio::fs::OpenOptions::new()
                .append(true)
                .open(&transcript_path)
                .await
                .expect("transcript");
            transcript
                .write_all(b"not-json\n")
                .await
                .expect("corrupt transcript");
            transcript.flush().await.expect("flush corruption");
            Some(lifecycle)
        } else {
            crate::ops::local_headless::verify_claude_reader_release(
                session,
                fail_transcript.then_some(transcript_path.as_path()),
                &reject_control,
            )
            .await;
            let ended = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    let event = events.recv().await.expect("close event");
                    if event.message["method"] == MANAGED_AGENT_DISCONNECTED_METHOD {
                        break event;
                    }
                }
            })
            .await
            .expect("normal close must wake event readers");
            assert_eq!(ended.message["params"]["expected"], !fail_transcript);
            None
        };
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("server timeout")
            .expect("server");
    }

    /// A live Agent View job plus a control server that records every
    /// control operation, so tests can prove attaching touches nothing.
    #[cfg(unix)]
    struct SettleFixture {
        _temp: tempfile::TempDir,
        _control_directory: ControlDirectory,
        config_dir: PathBuf,
        workspace: PathBuf,
        job: Job,
        operations: Arc<std::sync::Mutex<Vec<String>>>,
        server: JoinHandle<()>,
    }

    #[cfg(unix)]
    impl SettleFixture {
        fn new(initial_state: Value) -> Self {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

            let temp = tempfile::tempdir().expect("tempdir");
            let workspace = temp.path().join("workspace");
            std::fs::create_dir(&workspace).expect("workspace");
            let short = "abcdef12";
            let session_id = "52b41c61-e23c-4b7c-8b60-809c347451b5";
            let config_dir = temp.path().join("config");
            std::fs::create_dir_all(config_dir.join("jobs").join(short)).expect("job state");
            let (config_dir, listener, control_directory) = bind_fake_control(&config_dir);
            let state_path = config_dir.join("jobs").join(short).join("state.json");
            let mut state = initial_state;
            let object = state.as_object_mut().expect("state object");
            object.insert("sessionId".into(), json!(session_id));
            object.insert("daemonShort".into(), json!(short));
            cccc_core::fs::write_json(&state_path, &state).expect("state");

            let operations = Arc::new(std::sync::Mutex::new(Vec::new()));
            let listing = json!({
                "short":short,
                "sessionId":session_id,
                "cwd":workspace,
                "cliVersion":"2.1.260",
            });
            let server = {
                let operations = Arc::clone(&operations);
                tokio::spawn(async move {
                    loop {
                        let (stream, _) = listener.accept().await.expect("accept");
                        let mut stream = BufReader::new(stream);
                        let mut line = String::new();
                        stream.read_line(&mut line).await.expect("request");
                        let request: Value = serde_json::from_str(&line).expect("request JSON");
                        let operation = request["op"].as_str().expect("operation").to_owned();
                        operations
                            .lock()
                            .expect("operations")
                            .push(operation.clone());
                        let response = match operation.as_str() {
                            "list" => json!({"ok":true,"op":"list","jobs":[listing.clone()]}),
                            "attach" => json!({"ok":true,"op":"attach"}),
                            "kill" => json!({"ok":true,"op":"kill"}),
                            other => panic!("unexpected control operation: {other}"),
                        };
                        stream
                            .get_mut()
                            .write_all(format!("{response}\n").as_bytes())
                            .await
                            .expect("response");
                        stream.get_mut().flush().await.expect("response flush");
                    }
                })
            };
            Self {
                _temp: temp,
                _control_directory: control_directory,
                config_dir,
                job: Job {
                    short: short.into(),
                    session_id: session_id.into(),
                    cwd: workspace.clone(),
                    cli_version: (2, 1, 260),
                },
                workspace,
                operations,
                server,
            }
        }

        async fn settle(&self) -> io::Result<Value> {
            // Resolving the endpoint proves the fake control plane is reachable,
            // even though attaching must never need to talk to it.
            control::Endpoint::resolve(&self.config_dir).expect("endpoint");
            tokio::time::timeout(
                LIVE_SETTLE_TIMEOUT * 2,
                await_settled(&self.config_dir, &self.job, &self.workspace),
            )
            .await
            .expect("settle must finish within its own deadline")
        }

        fn operations(&self) -> Vec<String> {
            self.operations.lock().expect("operations").clone()
        }
    }

    #[cfg(unix)]
    impl Drop for SettleFixture {
        fn drop(&mut self) {
            self.server.abort();
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn prompt_reply_survives_an_agent_view_stall_past_one_request_window() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let temp = tempfile::tempdir().expect("tempdir");
        let (config_dir, listener, _control_directory) =
            bind_fake_control(&temp.path().join("config"));
        let endpoint = control::Endpoint::resolve(&config_dir).expect("control endpoint");
        let stall = Duration::from_secs(7);
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("accept the reply");
            let mut stream = BufReader::new(stream);
            let mut request = String::new();
            stream.read_line(&mut request).await.expect("reply frame");
            // A supervisor under load: the prompt is accepted, the answer is late.
            tokio::time::sleep(stall).await;
            stream
                .get_mut()
                .write_all(b"{\"ok\":true,\"op\":\"reply\"}\n")
                .await
                .expect("late answer");
            // A second connection here would be the prompt sent twice.
            let resent = tokio::time::timeout(Duration::from_secs(1), listener.accept())
                .await
                .is_ok();
            (request, resent)
        });

        let started = tokio::time::Instant::now();
        control::reply(&endpoint, "abcdef12", "late but accepted")
            .await
            .expect("a late answer from a live supervisor is still an answer");
        assert!(started.elapsed() >= stall, "the answer really was late");
        let (request, resent) = server.await.expect("control server");
        let request: Value = serde_json::from_str(&request).expect("reply frame JSON");
        assert_eq!(request["op"], "reply");
        assert_eq!(request["text"], "late but accepted");
        assert!(!resent, "the prompt must be written exactly once");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn idle_session_with_stale_bookkeeping_is_attached_untouched() {
        let fixture = SettleFixture::new(json!({
            "tempo":"blocked",
            "needs":"API unavailable — retry · API Error: Connection lost mid-response.",
            "inFlight":{"tasks":1,"queued":1,"kinds":["monitor"],"drainableMonitors":0},
            "fan":[{"id":"m1","kind":"monitor","label":"stale","startedAt":1}],
            "outcome":{"kind":"done","summary":"earlier turn"},
        }));
        fixture
            .settle()
            .await
            .expect("stale bookkeeping never blocks attaching");
        assert!(
            fixture.operations().is_empty(),
            "attaching must neither cancel nor stop the worker: {:?}",
            fixture.operations()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn running_turn_is_reported_without_being_touched() {
        let fixture = SettleFixture::new(
            json!({"tempo":"active","inFlight":{"tasks":1,"queued":0,"kinds":["prompt"]}}),
        );
        let error = fixture
            .settle()
            .await
            .expect_err("a running turn is not adopted");
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(
            error.to_string().contains("claude stop abcdef12"),
            "{error}"
        );
        assert!(
            fixture.operations().is_empty(),
            "{:?}",
            fixture.operations()
        );
    }

    /// A missing endpoint cannot establish whether the managed job exited.
    #[cfg(unix)]
    #[tokio::test]
    async fn stop_is_unconfirmed_when_the_endpoint_stays_missing() {
        use sha2::{Digest, Sha256};
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        let temp = tempfile::tempdir().expect("tempdir");
        let config_dir = temp.path().join("config");
        std::fs::create_dir_all(config_dir.join("daemon")).expect("daemon config");
        let control_key = config_dir.join("daemon/control.key");
        std::fs::write(&control_key, "0123456789abcdef0123456789abcdef\n").expect("key");
        std::fs::set_permissions(&control_key, std::fs::Permissions::from_mode(0o600))
            .expect("key permissions");
        let config_dir = config_dir.canonicalize().expect("canonical config");
        let digest = format!(
            "{:x}",
            Sha256::digest(config_dir.to_string_lossy().as_bytes())
        );
        let control_dir = Path::new("/tmp")
            .join(format!(
                "cc-daemon-{}",
                config_dir.metadata().expect("metadata").uid()
            ))
            .join(&digest[..8]);
        std::fs::create_dir_all(&control_dir).expect("control directory");
        std::fs::set_permissions(&control_dir, std::fs::Permissions::from_mode(0o700))
            .expect("control directory permissions");
        let _guard = ControlDirectory(control_dir); // no control.sock is bound

        let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
        let error = unconfirmed_after_logical_timeout(&endpoint, "deadbeef").await;
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("stop unconfirmed"), "{error}");
    }

    #[test]
    fn only_an_explicit_final_state_of_the_exact_job_ends_it() {
        let ended =
            json!({"id":"abcdef12","sessionId":"session","kind":"background","state":"failed"});
        let with = |key: &str, value: Value| {
            let mut entry = ended.clone();
            entry[key] = value;
            entry
        };
        let other =
            json!({"id":"12abcdef","sessionId":"other","kind":"background","state":"working"});
        for (listing, expected) in [
            (json!([other, ended]), true),
            (json!([with("state", json!("stopped"))]), true),
            // An unreadable configuration directory also prints an empty list.
            (json!([]), false),
            (json!([other]), false),
            (json!([with("state", json!("working"))]), false),
            (json!([with("state", json!("blocked"))]), false),
            (json!([with("state", json!("done"))]), true),
            (
                json!([{"id":"abcdef12","sessionId":"session","kind":"background","state":"done","pid":42}]),
                false,
            ),
            (
                json!([{"id":"abcdef12","sessionId":"session","kind":"background","state":"done","status":"idle"}]),
                false,
            ),
            (json!([with("pid", json!(42))]), false),
            (json!([with("status", json!("idle"))]), false),
            (json!([with("id", json!("12abcdef"))]), false),
            (json!([with("sessionId", json!("other"))]), false),
            (json!([with("kind", json!("interactive"))]), false),
            (json!([ended, ended]), false),
            (json!({"sessions":[ended]}), false),
        ] {
            assert_eq!(
                session_ended(listing.to_string().as_bytes(), "abcdef12", "session"),
                expected,
                "{listing}"
            );
        }
        assert!(!session_ended(b"", "abcdef12", "session"));
    }

    /// A service manager signals Claude's background service together with
    /// CCCC. The stop then needs both the exit of the job's host and the
    /// command's report that the job ended.
    #[cfg(unix)]
    #[tokio::test]
    async fn stop_without_the_service_needs_the_host_exit_and_the_final_state() {
        confirm_after_service_exit("failed", false).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_idle_job_retired_before_service_exit_still_needs_its_host_to_exit() {
        confirm_after_service_exit("done", false).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_service_returning_during_the_final_report_requires_another_check() {
        confirm_after_service_exit("stopped", true).await;
    }

    #[cfg(unix)]
    async fn confirm_after_service_exit(final_state: &str, service_returns: bool) {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("tempdir");
        let (config_dir, listener, guard) = bind_fake_control(&temp.path().join("config"));
        let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
        let executable = temp.path().join("claude");
        std::fs::write(
            &executable,
            "#!/bin/sh\n[ \"$*\" = 'agents --json --all' ] || exit 9\necho asked >> \"$ANSWERS/asked\"\ncat \"$ANSWERS/listing\"\nwhile [ -f \"$ANSWERS/hold\" ]; do sleep 0.02; done\nexit \"$(cat \"$ANSWERS/exit\")\"\n",
        )
        .expect("fake command");
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            .expect("executable permissions");
        let answers = temp.path().join("answers");
        std::fs::create_dir(&answers).expect("answers");
        let answer = |state: &str, exit: &str| {
            std::fs::write(answers.join("exit"), exit).expect("exit code");
            let next = answers.join("next");
            let listing =
                json!([{"id":"abcdef12","sessionId":"session","kind":"background","state":state}]);
            std::fs::write(&next, listing.to_string()).expect("listing");
            std::fs::rename(next, answers.join("listing")).expect("publish listing");
        };
        let asked = || {
            std::fs::read_to_string(answers.join("asked")).map_or(0, |asked| asked.lines().count())
        };
        let exit = JobExit {
            executable: executable.to_string_lossy().into_owned(),
            environment: BTreeMap::from([
                ("ANSWERS".into(), answers.to_string_lossy().into_owned()),
                ("PATH".into(), "/usr/bin:/bin".into()),
            ]),
            cwd: temp.path().into(),
            session_id: "session".into(),
            host: Arc::default(),
        };
        let mut host = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .expect("host process");
        exit.observe(
            &endpoint,
            &[json!({"short":"abcdef12","sessionId":"session","pid":host.id()})],
            "abcdef12",
        )
        .await;
        if final_state == "done" {
            // The control service omits a retired job before going away itself.
            assert!(!exit.observe(&endpoint, &[], "abcdef12").await);
        }
        drop(listener);
        std::fs::remove_file(guard.0.join("control.sock")).expect("service removed its socket");
        answer(final_state, "0");
        let stop = tokio::spawn(async move { stop_session(&endpoint, "abcdef12", &exit).await });
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!stop.is_finished(), "the host is still running");
        answer("working", "0");
        host.kill().expect("end the host");
        host.wait().expect("reap the host");
        let answered = async |count: usize| {
            tokio::time::timeout(Duration::from_secs(5), async {
                while asked() < count {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("the stop asks the command again");
            tokio::time::sleep(Duration::from_millis(200)).await;
        };
        answered(1).await;
        assert!(!stop.is_finished(), "a job still reported as working");
        answer(final_state, "1");
        answered(2).await;
        assert!(!stop.is_finished(), "a command that failed");
        let hold = answers.join("hold");
        if service_returns {
            std::fs::write(&hold, "").expect("hold the command");
        }
        answer(final_state, "0");
        if service_returns {
            answered(3).await;
            let socket = guard.0.join("control.sock");
            let service = tokio::net::UnixListener::bind(&socket).expect("service returns");
            std::fs::remove_file(hold).expect("let the command finish");
            let connection = tokio::time::timeout(Duration::from_secs(3), service.accept())
                .await
                .expect("check the service again")
                .expect("service connection");
            assert!(!stop.is_finished(), "the service has come back");
            drop(connection);
            drop(service);
            std::fs::remove_file(socket).expect("second service exits");
        }
        stop.await
            .expect("stop task")
            .expect("both facts together confirm the stop");
        if service_returns {
            assert!(
                asked() >= 4,
                "the old report must not outlive the reconnection"
            );
        }
    }

    /// Losing its service wakes a job's viewer, which can start another one.
    /// That service takes over the job and would restart it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_returning_service_is_asked_again_to_stop_exactly_this_job() {
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let temp = tempfile::tempdir().expect("tempdir");
        let (config_dir, listener, guard) = bind_fake_control(&temp.path().join("config"));
        let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
        let socket = guard.0.join("control.sock");
        // The first service ends while it is being asked.
        let ending = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                drop(stream);
            }
        });
        let exit = JobExit {
            executable: "/nonexistent/claude".into(),
            environment: BTreeMap::new(),
            cwd: temp.path().into(),
            session_id: "session".into(),
            host: Arc::default(),
        };
        let kills = Arc::new(AtomicUsize::new(0));
        let serve = |session_id: &'static str, accepts: bool| {
            let listener = tokio::net::UnixListener::bind(&socket).expect("another service");
            let kills = Arc::clone(&kills);
            tokio::spawn(async move {
                let mut listed = true;
                while let Ok((stream, _)) = listener.accept().await {
                    let mut stream = BufReader::new(stream);
                    let mut frame = String::new();
                    if stream.read_line(&mut frame).await.unwrap_or(0) == 0 {
                        continue; // only reads the peer identity
                    }
                    let request: Value = serde_json::from_str(&frame).expect("request");
                    let answer = if request["op"] == "list" {
                        let job = json!({"short":"abcdef12","sessionId":session_id,"pid":0});
                        let jobs = if listed { vec![job] } else { Vec::new() };
                        json!({"ok":true,"op":"list","jobs":jobs})
                    } else {
                        assert_eq!(request["op"], "kill");
                        kills.fetch_add(1, Ordering::AcqRel);
                        listed = !accepts;
                        if accepts {
                            json!({"ok":true,"op":"kill"})
                        } else {
                            json!({"ok":false,"code":"EAUTH","error":"refused"})
                        }
                    };
                    let _ = stream
                        .get_mut()
                        .write_all(format!("{answer}\n").as_bytes())
                        .await;
                }
            })
        };
        let stop = tokio::spawn(async move { stop_session(&endpoint, "abcdef12", &exit).await });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!stop.is_finished(), "a cut connection is no answer");
        ending.abort();
        let _ = ending.await;
        std::fs::remove_file(&socket).expect("the service removes its socket");
        for (session_id, accepts, expected) in [("other", true, 0), ("session", false, 1)] {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let service = serve(session_id, accepts);
            tokio::time::sleep(Duration::from_millis(600)).await;
            assert_eq!(kills.load(Ordering::Acquire), expected, "{session_id}");
            assert!(!stop.is_finished());
            service.abort();
            let _ = service.await;
            std::fs::remove_file(&socket).expect("the service removes its socket");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let _service = serve("session", true);
        stop.await
            .expect("stop task")
            .expect("the service confirms the removal");
        assert_eq!(kills.load(Ordering::Acquire), 2);
    }

    /// Only the service's latest unambiguous answer identifies the host.
    #[cfg(unix)]
    #[tokio::test]
    async fn job_host_follows_the_latest_unambiguous_listing() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (config_dir, listener, _guard) = bind_fake_control(&temp.path().join("config"));
        let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
        let exit = JobExit {
            executable: String::new(),
            environment: BTreeMap::new(),
            cwd: PathBuf::new(),
            session_id: "session".into(),
            host: Arc::default(),
        };
        let spawn = || {
            std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .expect("host process")
        };
        let end = |mut host: std::process::Child| {
            host.kill().expect("end the host");
            host.wait().expect("reap the host");
        };
        let (first, second) = (spawn(), spawn());
        let listed = |pid: u32| json!({"short":"abcdef12","sessionId":"session","pid":pid});
        assert!(!exit.host_exited(), "never reported");
        exit.observe(&endpoint, &[listed(first.id())], "abcdef12")
            .await;
        exit.observe(&endpoint, &[listed(second.id())], "abcdef12")
            .await;
        end(first);
        assert!(!exit.host_exited(), "the job moved to another host");
        for absent in [
            json!([]),
            json!([{"short":"12abcdef","sessionId":"other","pid":second.id()}]),
        ] {
            assert!(
                !exit
                    .observe(&endpoint, absent.as_array().expect("jobs"), "abcdef12")
                    .await
            );
            assert_eq!(
                exit.host
                    .lock()
                    .expect("host")
                    .as_ref()
                    .map(|host| host.pid),
                Some(second.id())
            );
        }
        for ambiguous in [
            json!([{}]),
            json!([{"short":"abcdef12","sessionId":"session"}]),
            json!([{"short":"abcdef12","sessionId":"other","pid":second.id()}]),
            json!([listed(second.id()), {"short":"12abcdef","sessionId":"session","pid":second.id()}]),
        ] {
            exit.observe(&endpoint, &[listed(second.id())], "abcdef12")
                .await;
            assert!(exit.host.lock().expect("host").is_some());
            exit.observe(&endpoint, ambiguous.as_array().expect("jobs"), "abcdef12")
                .await;
            assert!(exit.host.lock().expect("host").is_none(), "{ambiguous}");
        }
        exit.observe(&endpoint, &[listed(second.id())], "abcdef12")
            .await;
        end(second);
        assert!(exit.host_exited());
        // The process ID of an unreachable service proves nothing here.
        drop(listener);
        exit.observe(&endpoint, &[listed(std::process::id())], "abcdef12")
            .await;
        assert!(exit.host.lock().expect("host").is_none());
    }

    /// A task that stays listed keeps the full timeout: a stuck Agent View
    /// job must still fail the stop, not masquerade as gone.
    #[cfg(unix)]
    #[tokio::test]
    async fn stop_still_times_out_when_the_task_stays_listed() {
        let temp = tempfile::tempdir().expect("tempdir");
        let config_dir = temp.path().join("config");
        let (config_dir, listener, _guard) = bind_fake_control(&config_dir);
        let server = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut line = Vec::new();
                let mut byte = [0u8; 1];
                while tokio::io::AsyncReadExt::read(&mut stream, &mut byte)
                    .await
                    .expect("read")
                    > 0
                {
                    if byte[0] == b'\n' {
                        break;
                    }
                    line.push(byte[0]);
                }
                let request: Value = serde_json::from_slice(&line).expect("request json");
                let op = request.get("op").and_then(Value::as_str).unwrap_or("");
                let response = match op {
                    "list" => json!({"ok":true,"op":"list","jobs":[{"short":"deadbeef"}]}),
                    "kill" => json!({"ok":true,"op":"kill"}),
                    _ => json!({"ok":false,"op":op,"code":"EPROTO","error":"unexpected op"}),
                };
                let mut bytes = serde_json::to_vec(&response).expect("response");
                bytes.push(b'\n');
                tokio::io::AsyncWriteExt::write_all(&mut stream, &bytes)
                    .await
                    .expect("write");
            }
        });
        let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
        // Real time: while a reply is in flight a paused clock can jump to the
        // next timer, so logical time would not measure this loop.
        let started = std::time::Instant::now();
        let error = kill_and_confirm(&endpoint, "deadbeef")
            .await
            .expect_err("a stuck task still fails the stop");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("stop unconfirmed"), "{error}");
        assert!(started.elapsed() >= STOP_TIMEOUT, "{:?}", started.elapsed());
        server.abort();
    }

    /// A stale socket is not proof that the managed job has exited. Its owned
    /// directory is still cleaned by the test's guard after the failed stop.
    #[cfg(unix)]
    #[tokio::test]
    async fn stop_is_unconfirmed_when_a_stale_socket_refuses_connections() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (config_dir, listener, _guard) = bind_fake_control(&temp.path().join("config"));
        // The socket file outlives its listener, so connecting is refused.
        drop(listener);
        let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
        let error = unconfirmed_after_logical_timeout(&endpoint, "deadbeef").await;
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("stop unconfirmed"), "{error}");
        let socket = _guard.0.join("control.sock");
        assert!(socket.exists(), "unconfirmed stop preserves the socket");
        drop(_guard);
        assert!(!socket.exists(), "the owner can still clean a stale socket");
    }

    /// Neither missing nor refused observations confirm managed job removal.
    #[cfg(unix)]
    #[tokio::test]
    async fn stop_is_unconfirmed_when_the_endpoint_alternates_missing_and_refused() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (config_dir, listener, guard) = bind_fake_control(&temp.path().join("config"));
        let socket = guard.0.join("control.sock");
        drop(listener);
        let alternating = Arc::new(AtomicBool::new(true));
        let alternate = {
            let alternating = Arc::clone(&alternating);
            let socket = socket.clone();
            tokio::spawn(async move {
                while alternating.load(Ordering::Acquire) {
                    if socket.exists() {
                        // NotFound from here on.
                        let _ = std::fs::remove_file(&socket);
                    } else {
                        // ConnectionRefused from here on: bound, never accepted.
                        drop(std::os::unix::net::UnixListener::bind(&socket).expect("rebind"));
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
        };
        let endpoint = control::Endpoint::resolve(&config_dir).expect("endpoint resolves");
        let error = unconfirmed_after_logical_timeout(&endpoint, "deadbeef").await;
        alternating.store(false, Ordering::Release);
        alternate.await.expect("alternating endpoint");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("stop unconfirmed"), "{error}");
    }
}

#[cfg(test)]
#[path = "claude/transcript_buffer_tests.rs"]
mod transcript_buffer_tests;
