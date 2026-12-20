use crate::RuntimeError;
use crate::output::HistoryPage;
use crate::output_reader::OutputReader;
use crate::process_tree::{CommandError, OwnedProcessTree};
use crate::pty_input::SharedPtyWriter;
use crate::session_history::SessionHistory;
use crate::terminal_attach::{
    AttachmentRegistry, TerminalAttachMode, TerminalAttachOptions, TerminalAttachment,
};
use crate::transcript_archive::HistoryConfig;
use cccc_contracts::{ActorRuntime, ActorSubmit, RunnerKind, utc_now};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub(crate) fn native_pty_spawn_error(error: impl std::fmt::Display) -> CommandError {
    let error = std::io::Error::other(error.to_string());
    // This is specific to the locked portable-pty 0.8.1 Unix native backend:
    // it registers a pre_exec hook, forcing std's fork/exec path, and does no
    // fallible work after spawn. Its Err is therefore before target exec. An
    // Ok is not proof of exec, and a panic is not an Err. Recheck this when
    // portable-pty or the spawning implementation changes.
    #[cfg(unix)]
    return CommandError::NotStarted(error);
    #[cfg(windows)]
    CommandError::Started(error)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchSpec {
    pub group_id: String,
    pub actor_id: String,
    pub runner: RunnerKind,
    pub command: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
    pub cols: u16,
    pub rows: u16,
}

/// What the daemon launched an Actor's primary PTY as. Delivery to this process
/// follows it, not the saved configuration, which applies from the next launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorLaunch {
    pub runtime: ActorRuntime,
    pub submit: ActorSubmit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionStatus {
    pub group_id: String,
    pub actor_id: String,
    pub runner: RunnerKind,
    pub running: bool,
    pub pid: Option<u32>,
    /// Immutable canonical launch directory; saved Actor configuration does not
    /// change the workspace of this registered process.
    pub cwd: PathBuf,
    /// Daemon-owned launch attribution, captured before child environment is
    /// consumed. Generic non-Actor sessions leave these fields empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scope_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub actor_generation: String,
    pub started_at: String,
    pub exit_code: Option<u32>,
    /// How the process ended, as `portable_pty::ExitStatus` renders it
    /// ("Exited with code 1", "Terminated by Killed"). On Unix, a signal death
    /// also reports `exit_code` 1. The diagnostic is platform dependent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_detail: Option<String>,
    /// Set only on an Actor's primary PTY; confirmation, viewer and other generic
    /// terminals have none. Only the daemon reads it.
    #[serde(skip)]
    pub launch: Option<ActorLaunch>,
    /// A primary PTY or managed Codex viewer is still awaiting startup input.
    /// The owning Session retains this fact across daemon reconnections.
    #[serde(default)]
    pub startup_input_pending: bool,
}

pub struct Session {
    status: SessionStatus,
    codex_viewer_gate: bool,
    group_terminal_generation: Option<String>,
    collaboration: Option<Arc<crate::group_terminal::Collaboration>>,
    antigravity_onboarding_file: Option<PathBuf>,
    master: Option<Box<dyn MasterPty + Send>>,
    child: Box<dyn Child + Send + Sync>,
    process_tree: OwnedProcessTree,
    writer: SharedPtyWriter,
    input_gate: Arc<Mutex<()>>,
    attachments: AttachmentRegistry,
    history: SessionHistory,
    reader: Option<OutputReader>,
    exit_collected: bool,
}

pub(crate) enum PtyEnvironment {
    Inherited,
    Isolated,
    GroupTerminal {
        home: PathBuf,
        generation: String,
        variables: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    },
}

impl Session {
    pub(crate) fn start_with_history(
        spec: LaunchSpec,
        history_config: Option<HistoryConfig>,
        history_cursor_floor: u64,
    ) -> Result<Self, RuntimeError> {
        Self::start_with_environment(
            spec,
            history_config,
            history_cursor_floor,
            PtyEnvironment::Inherited,
            None,
        )
    }

    pub(crate) fn start_with_environment(
        spec: LaunchSpec,
        history_config: Option<HistoryConfig>,
        history_cursor_floor: u64,
        environment: PtyEnvironment,
        launch: Option<ActorLaunch>,
    ) -> Result<Self, RuntimeError> {
        Self::start_with_environment_and_hook(
            spec,
            history_config,
            history_cursor_floor,
            environment,
            launch,
            || {},
        )
    }

    #[cfg(test)]
    pub(crate) fn start_with_post_spawn_hook(
        spec: LaunchSpec,
        history_config: Option<HistoryConfig>,
        history_cursor_floor: u64,
        environment: PtyEnvironment,
        launch: Option<ActorLaunch>,
        after_spawn: impl FnOnce(),
    ) -> Result<Self, RuntimeError> {
        Self::start_with_environment_and_hook(
            spec,
            history_config,
            history_cursor_floor,
            environment,
            launch,
            after_spawn,
        )
    }

    fn start_with_environment_and_hook(
        spec: LaunchSpec,
        history_config: Option<HistoryConfig>,
        history_cursor_floor: u64,
        environment: PtyEnvironment,
        launch: Option<ActorLaunch>,
        after_spawn: impl FnOnce(),
    ) -> Result<Self, RuntimeError> {
        let cwd = spec.cwd.canonicalize()?;
        let clear_environment = matches!(&environment, PtyEnvironment::Isolated);
        let group_terminal = matches!(&environment, PtyEnvironment::GroupTerminal { .. });
        if group_terminal && !cwd.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotADirectory,
                "the Group workspace is not a directory",
            )
            .into());
        }
        let scope_key = spec.env.get("CCCC_SCOPE_KEY").cloned().unwrap_or_default();
        let actor_generation = spec
            .env
            .get("CCCC_ACTOR_GENERATION")
            .cloned()
            .unwrap_or_default();
        let prepared_command = crate::prepare_pty_command(&spec.command, &spec.env);
        let (program, args) = prepared_command
            .split_first()
            .ok_or(RuntimeError::EmptyCommand)?;
        let working_directory = crate::compatible_path(&cwd);
        let antigravity_onboarding_file = if group_terminal {
            None
        } else {
            crate::startup_input::antigravity_onboarding_path(
                working_directory,
                &spec.env,
                clear_environment,
            )
        };
        // A primary PTY of every runtime that requires the startup-input gate
        // starts held. Antigravity also needs `onboardingComplete` in its
        // onboarding file before its ready screen can release input.
        let startup_input_pending = spec.runner == RunnerKind::Pty
            && launch.is_some_and(|launch| crate::startup_input::required(launch.runtime));
        if crate::executable::runs_cmd_in_prefixed_directory(&prepared_command, working_directory) {
            return Err(RuntimeError::CmdInPrefixedDirectory(
                spec.cwd.display().to_string(),
            ));
        }
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: spec.rows.max(1),
                cols: spec.cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        let mut command = CommandBuilder::new(program);
        command.args(args);
        command.cwd(working_directory);
        let started_at = utc_now();
        let group_terminal_generation = match environment {
            PtyEnvironment::GroupTerminal {
                home,
                generation,
                variables,
            } => {
                command.env_clear();
                for (name, value) in variables {
                    if should_keep_group_terminal_env(&name) {
                        command.env(name, value);
                    }
                }
                command.env("CCCC_HOME", home.as_os_str());
                #[cfg(unix)]
                command.env("SHELL", program);
                Some(generation)
            }
            PtyEnvironment::Inherited | PtyEnvironment::Isolated => {
                if clear_environment {
                    command.env_clear();
                }
                for (key, value) in spec.env {
                    command.env(key, value);
                }
                command.env("CCCC_GROUP_ID", &spec.group_id);
                command.env("CCCC_ACTOR_ID", &spec.actor_id);
                command.env("CCCC_RUNNER", runner_name(spec.runner));
                if launch.is_some() {
                    command.env(
                        cccc_contracts::group_terminal::MEMBER_INSTANCE_ENV,
                        &started_at,
                    );
                }
                None
            }
        };
        command.env("TERM", "xterm-256color");
        let (child, process_tree) = OwnedProcessTree::spawn_pty(|| {
            pair.slave
                .spawn_command(command)
                .map_err(native_pty_spawn_error)
        })?;
        after_spawn();
        let pid = child.process_id();
        #[cfg(target_os = "linux")]
        let (reader, writer) = {
            let (reader, writer) = crate::pty_io::open(pair.master.as_ref())?;
            (
                Box::new(reader) as Box<dyn std::io::Read + Send>,
                Box::new(writer) as Box<dyn crate::pty_input::PtyInput>,
            )
        };
        #[cfg(not(target_os = "linux"))]
        let (reader, writer) = (
            pair.master
                .try_clone_reader()
                .map_err(|error| std::io::Error::other(error.to_string()))?,
            pair.master
                .take_writer()
                .map_err(|error| std::io::Error::other(error.to_string()))?,
        );
        #[cfg(not(target_os = "linux"))]
        let writer =
            Box::new(crate::pty_input::NativeInput(writer)) as Box<dyn crate::pty_input::PtyInput>;
        let writer = Arc::new(Mutex::new(writer));
        let input_gate = Arc::new(Mutex::new(()));
        let collaboration =
            group_terminal.then(|| Arc::new(crate::group_terminal::Collaboration::new()));
        let history = SessionHistory::new_at_with_size(
            history_config,
            history_cursor_floor,
            spec.cols,
            spec.rows,
        )?;
        if group_terminal {
            history.enable_displayed_output()?;
        }
        let reader = OutputReader::start(
            format!("cccc-runtime:{}:{}", spec.group_id, spec.actor_id),
            reader,
            history.clone(),
            Arc::clone(&writer),
            Arc::clone(&input_gate),
            collaboration.clone(),
        )?;
        Ok(Self {
            status: SessionStatus {
                group_id: spec.group_id,
                actor_id: spec.actor_id,
                runner: spec.runner,
                running: true,
                pid,
                cwd,
                scope_key,
                actor_generation,
                started_at,
                exit_code: None,
                exit_detail: None,
                launch,
                startup_input_pending,
            },
            codex_viewer_gate: false,
            group_terminal_generation,
            collaboration,
            antigravity_onboarding_file,
            master: Some(pair.master),
            child,
            process_tree,
            writer,
            input_gate,
            attachments: AttachmentRegistry::default(),
            history,
            reader: Some(reader),
            exit_collected: false,
        })
    }

    fn antigravity_onboarding_complete(&self) -> bool {
        self.antigravity_onboarding_file
            .as_deref()
            .is_some_and(crate::startup_input::antigravity_onboarding_complete)
    }

    pub(crate) fn hold_codex_viewer(&mut self) {
        self.codex_viewer_gate = true;
        self.status.startup_input_pending = true;
    }

    fn startup_input_satisfied(&self) -> Result<bool, RuntimeError> {
        if self.codex_viewer_gate {
            return self.history.codex_input_ready();
        }
        let Some(launch) = self.status.launch else {
            return Ok(false);
        };
        let runtime = launch.runtime;
        if runtime == ActorRuntime::Antigravity {
            if !self.antigravity_onboarding_complete() {
                return Ok(false);
            }
            return self.history.antigravity_onboarding_screen_clear();
        }
        self.history.startup_input_ready(runtime)
    }

    pub(crate) fn startup_input_ready(&mut self) -> Result<bool, RuntimeError> {
        if !self.status.startup_input_pending {
            return Ok(true);
        }
        if self.startup_input_satisfied()? {
            self.status.startup_input_pending = false;
        }
        Ok(!self.status.startup_input_pending)
    }

    pub(crate) fn release_startup_input(&mut self, generation: &str) -> bool {
        if self.status().running
            && self.status.started_at == generation
            && (self.codex_viewer_gate
                || self
                    .status
                    .launch
                    .is_some_and(|launch| crate::startup_input::supports_gate(launch.runtime)))
        {
            self.status.startup_input_pending = false;
            return true;
        }
        false
    }

    pub fn status(&mut self) -> SessionStatus {
        if self.status.running
            && let Ok(Some(exit)) = self.process_tree.try_wait(|| self.child.try_wait())
        {
            self.status.running = false;
            self.status.exit_code = Some(exit.exit_code());
            self.status.exit_detail = Some(exit.to_string());
            if let Some(collaboration) = &self.collaboration {
                collaboration.close();
            }
            let _ = self.process_tree.terminate();
        }
        let mut observed = self.status.clone();
        if self.codex_viewer_gate && !observed.running {
            // An exited viewer is replaceable; only a primary PTY stays paused.
            observed.startup_input_pending = false;
        } else if observed.running && observed.startup_input_pending {
            // A status read observes readiness without granting a later write.
            // Submission checks the current input region again under its gate.
            observed.startup_input_pending = !self.startup_input_satisfied().unwrap_or(false);
        }
        observed
    }

    pub fn stop(&mut self) -> Result<SessionStatus, RuntimeError> {
        if let Some(collaboration) = &self.collaboration {
            collaboration.close();
        }
        #[cfg(unix)]
        if self.group_terminal_generation.is_some()
            && self.status.running
            && self.process_tree.hang_up().is_ok()
        {
            // Give a login shell time to forward SIGHUP to its jobs before
            // forcibly terminating the shell's owned process group.
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
            while std::time::Instant::now() < deadline && self.status().running {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        self.process_tree.terminate()?;
        if self.status.running {
            self.child
                .kill()
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            let exit = self
                .child
                .wait()
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            self.status.running = false;
            self.status.exit_code = Some(exit.exit_code());
            self.status.exit_detail = Some(exit.to_string());
        }
        self.finish_output()?;
        Ok(self.status())
    }

    pub(crate) fn input_writer(&mut self) -> Result<SharedPtyWriter, RuntimeError> {
        let status = self.status();
        if !status.running {
            return Err(RuntimeError::NotFound(status.group_id, status.actor_id));
        }
        Ok(Arc::clone(&self.writer))
    }

    pub(crate) fn input_gate(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.input_gate)
    }

    pub(crate) fn group_terminal_generation(&self) -> Option<&str> {
        self.group_terminal_generation.as_deref()
    }

    pub(crate) fn group_terminal_collaboration(
        &self,
    ) -> Option<&Arc<crate::group_terminal::Collaboration>> {
        self.collaboration.as_ref()
    }

    pub(crate) fn revoke_terminal_attachments(&self) -> Result<(), RuntimeError> {
        self.attachments.revoke_all()
    }

    pub(crate) fn group_terminal_observation(
        &self,
        query_unread: bool,
    ) -> crate::group_terminal::InputObservation {
        #[cfg(unix)]
        if let Some(master) = self.master.as_deref() {
            return crate::group_terminal::InputObservation::sample(
                master,
                self.status.pid,
                query_unread,
            );
        }
        #[cfg(not(unix))]
        let _ = query_unread;
        crate::group_terminal::InputObservation::default()
    }

    pub(crate) fn attach(
        &mut self,
        mode: TerminalAttachMode,
        takeover: bool,
        since: Option<u64>,
        prefer_snapshot: bool,
        initial_size: Option<(u16, u16)>,
    ) -> Result<TerminalAttachment, RuntimeError> {
        if !self.status().running {
            return Err(RuntimeError::NotRunning(
                self.status.group_id.clone(),
                self.status.actor_id.clone(),
            ));
        }
        if mode == TerminalAttachMode::Control
            && takeover
            && let Some((cols, rows)) = initial_size
        {
            self.resize(cols, rows)?;
        }
        TerminalAttachment::new(
            self.status.group_id.clone(),
            self.status.actor_id.clone(),
            TerminalAttachOptions {
                mode,
                takeover,
                since,
                prefer_snapshot,
            },
            self.attachments.clone(),
            self.history.clone(),
        )
    }

    pub(crate) fn input_writer_from_attachment(
        &mut self,
        registry: &AttachmentRegistry,
        attachment_id: u64,
    ) -> Result<Option<SharedPtyWriter>, RuntimeError> {
        if !self.attachments.same_session(registry) || !registry.is_writer(attachment_id)? {
            return Ok(None);
        }
        self.input_writer().map(Some)
    }

    pub(crate) fn attachment_writable(&self, attachment_id: u64) -> Result<bool, RuntimeError> {
        self.attachments.is_writer(attachment_id)
    }

    pub(crate) fn terminal_size(&self) -> Result<(u16, u16), RuntimeError> {
        self.history.terminal_size()
    }

    pub(crate) fn resize_from_attachment(
        &self,
        attachment_id: u64,
        cols: u16,
        rows: u16,
    ) -> Result<bool, RuntimeError> {
        self.attachments
            .run_if_writer(attachment_id, || self.resize(cols, rows))
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), RuntimeError> {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.history.resize_terminal_with(cols, rows, || {
            self.master
                .as_ref()
                .ok_or_else(|| {
                    RuntimeError::NotRunning(
                        self.status.group_id.clone(),
                        self.status.actor_id.clone(),
                    )
                })?
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|error| RuntimeError::Io(std::io::Error::other(error.to_string())))
        })
    }

    pub fn history(&self, before: Option<u64>, limit: usize) -> Result<HistoryPage, RuntimeError> {
        self.history.page(before, limit)
    }

    pub(crate) fn history_handle(&self) -> SessionHistory {
        self.history.clone()
    }

    pub fn history_since(&self, after: u64, limit: usize) -> Result<HistoryPage, RuntimeError> {
        self.history.page_since(after, limit)
    }

    pub fn clear(&self) -> Result<(), RuntimeError> {
        self.history.clear()
    }

    pub fn bracketed_paste_enabled(&self) -> Result<bool, RuntimeError> {
        self.history.bracketed_paste_enabled()
    }

    pub(crate) fn finish_output(&mut self) -> Result<(), RuntimeError> {
        if !self.status.running {
            // ConPTY owns its console through this handle. Release it even if
            // an in-flight input operation still pins the stopped Session.
            self.master.take();
        }
        if let Some(reader) = self.reader.take()
            && !reader.finish()?
        {
            self.history.seal_output()?;
        }
        self.history.flush()
    }

    pub(crate) fn prepare_reap(&mut self) -> Result<Option<SessionStatus>, RuntimeError> {
        let status = self.status();
        if status.running || self.exit_collected {
            return Ok(None);
        }
        self.finish_output()?;
        Ok(Some(status))
    }

    pub(crate) fn report_retained_exit(&mut self) -> bool {
        !std::mem::replace(&mut self.exit_collected, true)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(collaboration) = &self.collaboration {
            collaboration.close();
        }
        let _ = self.process_tree.terminate();
        if self.status.running {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.status.running = false;
        }
        let _ = self.finish_output();
    }
}

fn runner_name(runner: RunnerKind) -> &'static str {
    match runner {
        RunnerKind::Pty => "pty",
        RunnerKind::Headless => "headless",
    }
}

#[cfg(all(test, unix))]
mod exit_tests {
    use super::{LaunchSpec, Session, SessionStatus};
    use cccc_contracts::RunnerKind;
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    fn observed_exit(temp: &tempfile::TempDir, script: &str) -> SessionStatus {
        let provider = temp.path().join("provider");
        std::fs::create_dir_all(&provider).expect("isolated shell home");
        let mut session = Session::start_with_history(
            LaunchSpec {
                group_id: "exit-detail-fixture".into(),
                actor_id: "shell".into(),
                runner: RunnerKind::Pty,
                command: vec!["/bin/sh".into(), "-c".into(), script.into()],
                cwd: temp.path().to_path_buf(),
                env: BTreeMap::from([
                    ("HOME".into(), provider.to_string_lossy().into_owned()),
                    (
                        "CCCC_HOME".into(),
                        temp.path().join("cccc").to_string_lossy().into_owned(),
                    ),
                    (
                        "CODEX_HOME".into(),
                        provider.join("codex").to_string_lossy().into_owned(),
                    ),
                ]),
                cols: 80,
                rows: 24,
            },
            None,
            0,
        )
        .expect("owned PTY shell");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let status = session.status();
            if !status.running {
                session.finish_output().expect("drain owned shell output");
                return status;
            }
            assert!(Instant::now() < deadline, "owned shell must exit");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn process_exit_detail_distinguishes_normal_failure_from_signal() {
        let temp = tempfile::tempdir().expect("isolated exit fixture");
        let normal = observed_exit(&temp, "exit 1");
        let signal = observed_exit(&temp, "kill -KILL $$");
        assert_eq!(normal.exit_code, Some(1));
        assert_eq!(signal.exit_code, Some(1));
        assert!(!normal.running && !signal.running);
        assert!(
            normal
                .exit_detail
                .as_ref()
                .is_some_and(|detail| !detail.is_empty())
        );
        assert!(
            signal
                .exit_detail
                .as_ref()
                .is_some_and(|detail| !detail.is_empty())
        );
        // Keep the provider's diagnostic text; it is not a stable classification.
        assert_ne!(normal.exit_detail, signal.exit_detail);
    }

    #[test]
    fn group_terminal_env_filter_preserves_runtime_dir_and_drops_other_cccc_vars() {
        use super::should_keep_group_terminal_env;
        use std::ffi::OsStr;
        assert!(should_keep_group_terminal_env(OsStr::new("PATH")));
        assert!(should_keep_group_terminal_env(OsStr::new(
            "CCCC_RUNTIME_DIR"
        )));
        assert!(should_keep_group_terminal_env(OsStr::new(
            "cccc_runtime_dir"
        )));
        assert!(!should_keep_group_terminal_env(OsStr::new("CCCC_HOME")));
        assert!(!should_keep_group_terminal_env(OsStr::new("CCCC_GROUP_ID")));
        assert!(!should_keep_group_terminal_env(OsStr::new("CCCC_ACTOR_ID")));
        assert!(!should_keep_group_terminal_env(OsStr::new("cccc_runner")));
    }
}

fn should_keep_group_terminal_env(name: &std::ffi::OsStr) -> bool {
    let bytes = name.as_encoded_bytes();
    bytes.eq_ignore_ascii_case(b"CCCC_RUNTIME_DIR")
        || !bytes
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"CCCC_"))
}
