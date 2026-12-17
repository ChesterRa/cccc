use super::operation::{
    Operation,
    Policy::{Read, Write},
};
use cccc_contracts::{ActorRuntime, DaemonRequest};
use cccc_core::HomeLayout;
use cccc_core::fs::with_exclusive_lock;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::dispatch::{OpError, OpResult, object, string_arg};

mod config;
mod process;

#[cfg(all(test, unix))]
mod tests;

use config::{PersistentEntry, find_executable, hermes_home, persistent_entry};
use process::run;

pub(super) const SERVER: &str = "cccc";

const ENTRY_KEY: &str = "mcp_servers.cccc";
const CLI_TIMEOUT: Duration = Duration::from_secs(60);

/// Ask the exact Hermes terminal to interrupt its turn before closing it.
/// A successful write confirms the request, not the provider's settlement.
pub fn request_terminal_interrupt(terminal: &cccc_runtime::SessionStatus) -> bool {
    // A paste or a terminal that stopped reading must not hold up retirement.
    if !terminal.running
        || !cccc_runtime::write_to_session_within(terminal, b"\x03", Duration::from_millis(500))
            .unwrap_or(false)
    {
        return false;
    }
    // Hermes forwarded Ctrl+C even when the terminal stopped 7 ms later.
    // Leave margin for forwarding without reading terminal output.
    std::thread::sleep(Duration::from_millis(300));
    true
}

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "runtime_hermes_status" => Operation::new(Read, |home, _request| status(home)),
        "runtime_hermes_prepare" => Operation::new(Write, prepare),
        "runtime_hermes_mcp_test" => Operation::new(Read, mcp_test),
        _ => return None,
    })
}

/// Only these categories cross the Chet API. CLI diagnostics can contain
/// paths, command output and private configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HermesLaunchFailure {
    EntryConflict,
    MissingCli,
    Profile,
    Setup,
    Gateway,
    Start,
}

impl HermesLaunchFailure {
    pub fn code(self) -> &'static str {
        match self {
            Self::EntryConflict => "hermes_mcp_entry_conflict",
            Self::MissingCli => "hermes_cli_missing",
            Self::Profile => "hermes_profile_unavailable",
            Self::Setup => "hermes_setup_required",
            Self::Gateway => "hermes_gateway_unavailable",
            Self::Start => "hermes_start_failed",
        }
    }

    pub(crate) fn from_profile(error: OpError) -> Self {
        match error.code.as_str() {
            "hermes_mcp_entry_conflict" => Self::EntryConflict,
            "hermes_cli_missing" => Self::MissingCli,
            HERMES_GATEWAY_UNSUPPORTED => Self::Gateway,
            _ => Self::Profile,
        }
    }
}

impl std::fmt::Display for HermesLaunchFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::EntryConflict => "This Hermes profile already defines a cccc MCP server. Choose a separate Hermes profile without that entry.",
            Self::MissingCli => "The Hermes CLI was not found. Check its installation and command.",
            Self::Profile => "Hermes could not read the selected profile. Check its name and configuration.",
            Self::Setup => "Complete initial setup in Hermes before starting Chet.",
            Self::Gateway => "Chet could not connect to the Hermes Gateway. Check the profile and update Hermes.",
            Self::Start => "Hermes could not open the Chet session. Check the command and Hermes setup.",
        })
    }
}

impl std::error::Error for HermesLaunchFailure {}

/// Inspect the selected profile before retiring a working session. Do not
/// configure a launcher or remove a legacy entry during this check.
pub(crate) const HERMES_GATEWAY_UNSUPPORTED: &str = "hermes_gateway_unsupported";

pub fn check_hermes_profile(
    command: &[String],
    cwd: &Path,
    env: &BTreeMap<String, String>,
) -> Result<(), HermesLaunchFailure> {
    session_command(None, command, cwd, env, false)
        .map(|_| ())
        .map_err(HermesLaunchFailure::from_profile)
}

/// Prepares a Hermes session and returns the command to launch.
///
/// Without `-p`, Hermes rereads its sticky profile (`hermes profile use`) on
/// every command. The profile it selects now is added to the command, so the
/// entry check, the ACP session, first setup and every later reopening of the
/// member's terminal use the same one; the member's saved command is unchanged.
///
/// Hermes attaches every enabled `mcp_servers` entry of a profile to every
/// session in it. Remove the old profile-wide CCCC command so each session
/// gets only its own CCCC identity. Leave unrelated servers alone.
pub(super) fn prepare_session_launch(
    home: &HomeLayout,
    command: &[String],
    cwd: &Path,
    env: &BTreeMap<String, String>,
    require_gateway: bool,
) -> Result<Vec<String>, OpError> {
    session_command(Some(home), command, cwd, env, require_gateway)
}

fn session_command(
    launch: Option<&HomeLayout>,
    command: &[String],
    cwd: &Path,
    env: &BTreeMap<String, String>,
    require_gateway: bool,
) -> Result<Vec<String>, OpError> {
    let mut command = if command.is_empty() {
        cccc_runtime::default_command(ActorRuntime::Hermes)
    } else {
        command.to_vec()
    };
    let named = crate::ops::codex_voice_analyst::hermes_profile(&command).map_err(OpError::io)?;
    let resolve = |env: &BTreeMap<String, String>| {
        cccc_runtime::resolve_launch_executable(ActorRuntime::Hermes, &command[0], env, cwd)
    };
    let preferred = resolve(env);
    let mut env = env.clone();
    let cccc = match launch {
        Some(home) => {
            crate::ops::codex_mcp::configure_actor_cli(home, &mut env).map_err(OpError::io)?
        }
        None => crate::ops::codex_mcp::set_actor_cli(&mut env),
    };
    let hermes = preferred
        .or_else(|| {
            crate::ops::codex_mcp::resolve_launch_fallback(
                ActorRuntime::Hermes,
                &command[0],
                &env,
                cwd,
                cccc.as_deref(),
            )
        })
        .ok_or_else(cli_missing)?;
    let values = env
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect::<Vec<_>>();
    let cli = Cli {
        hermes: &hermes,
        profile: named.as_deref(),
        cwd: Some(cwd),
        env: &values,
    };
    let hermes_home = env
        .get("HERMES_HOME")
        .cloned()
        .or_else(|| std::env::var("HERMES_HOME").ok());
    let (pinned, path) = match cli.pin(hermes_home.as_deref())? {
        Some((profile, path)) => (Some(profile), Some(path)),
        None => (None, None),
    };
    if let Some(profile) = &pinned {
        command.splice(1..1, ["--profile".to_owned(), profile.clone()]);
    }
    let selected = Cli {
        profile: pinned.as_deref().or(cli.profile),
        ..cli
    };
    if require_gateway {
        selected.require_gateway_attach()?;
    }
    if let Some(home) = launch {
        selected.retire(home, path)?;
    } else {
        selected.inspect(path)?;
    }
    Ok(command)
}

/// What a check finds in the profile a [`Cli`] runs in.
enum Finding {
    Absent,
    /// A profile-wide launcher for the CCCC MCP in this config file.
    CcccCommand(PathBuf),
}

/// The Hermes CLI as a member, or the user's own shell, runs it.
#[derive(Clone, Copy)]
struct Cli<'a> {
    hermes: &'a Path,
    profile: Option<&'a str>,
    cwd: Option<&'a Path>,
    env: &'a [(&'a str, String)],
}

impl Cli<'_> {
    fn run(&self, args: &[&str], input: Option<&str>) -> Result<Value, OpError> {
        let mut argv = Vec::new();
        if let Some(profile) = self.profile {
            argv.extend(["--profile".to_owned(), profile.to_owned()]);
        }
        argv.extend(args.iter().map(|arg| (*arg).to_owned()));
        run(self.hermes, &argv, self.cwd, input, self.env, CLI_TIMEOUT).map_err(OpError::io)
    }

    fn require_gateway_attach(&self) -> Result<(), OpError> {
        let argv = vec![
            "gateway".to_owned(),
            "attach".to_owned(),
            "--help".to_owned(),
        ];
        let output =
            run(self.hermes, &argv, self.cwd, None, self.env, CLI_TIMEOUT).map_err(OpError::io)?;
        if output["returncode"] == 0 {
            Ok(())
        } else {
            Err(gateway_unsupported())
        }
    }

    fn last_output_line(output: &Value) -> Option<&str> {
        output["stdout"]
            .as_str()
            .and_then(|stdout| stdout.lines().map(str::trim).rfind(|line| !line.is_empty()))
    }

    /// The config Hermes itself reads, a sticky `hermes profile use` included.
    fn config_path(&self) -> Result<PathBuf, OpError> {
        let output = self.run(&["config", "path"], None)?;
        Self::last_output_line(&output)
            .map(PathBuf::from)
            .filter(|path| output["returncode"] == 0 && path.is_absolute())
            .ok_or_else(|| profile_unavailable(&output))
    }

    /// The profile Hermes selects now, as `--profile` names it, with its config
    /// file. `None` when there is nothing to pin: the command names a profile,
    /// or HERMES_HOME names a profile directory, which Hermes uses as it is.
    fn pin(&self, hermes_home: Option<&str>) -> Result<Option<(String, PathBuf)>, OpError> {
        let profile_directory = hermes_home.is_some_and(|home| {
            Path::new(home)
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "profiles")
        });
        if self.profile.is_some() || profile_directory {
            return Ok(None);
        }
        let path = self.config_path()?;
        let profile = profile_of(&path);
        let resolved = Cli {
            profile: Some(&profile),
            ..*self
        }
        .config_path()?;
        if resolved != path {
            return Err(OpError::new(
                "hermes_profile_mismatch",
                format!(
                    "Hermes reported {}, but `hermes --profile {profile} config path` reports {}; CCCC changed nothing. If Hermes's active profile was being switched, start the member again.",
                    path.display(),
                    resolved.display()
                ),
            ));
        }
        Ok(Some((profile, path)))
    }

    /// The profile to name and the config file the user's own `hermes` selects now.
    fn select(&self) -> Result<(Option<String>, PathBuf), OpError> {
        let hermes_home = std::env::var("HERMES_HOME").ok();
        match self.pin(hermes_home.as_deref())? {
            Some((profile, path)) => Ok((Some(profile), path)),
            None => Ok((None, self.config_path()?)),
        }
    }

    /// Check the effective command too: a managed server may shadow a
    /// removable local one. Never include the entry's contents in diagnostics.
    fn effective_entry(&self) -> Result<PersistentEntry, OpError> {
        let output = self.run(&["config", "get", ENTRY_KEY, "--json"], None)?;
        if output["returncode"] == 0 {
            let entry = Self::last_output_line(&output)
                .and_then(|text| serde_json::from_str::<serde_yaml::Value>(text).ok());
            return Ok(if entry.as_ref().is_some_and(config::launches_cccc_mcp) {
                PersistentEntry::CcccCommand
            } else {
                PersistentEntry::Other
            });
        }
        if output["stderr"]
            .as_str()
            .is_some_and(|stderr| stderr.contains("Config key not set"))
        {
            return Ok(PersistentEntry::Absent);
        }
        Err(profile_unavailable(&output))
    }

    /// Only the selected profile's own file can identify a removable command.
    /// Hermes reports whether a server exists in the effective configuration.
    fn inspect(&self, path: Option<PathBuf>) -> Result<Finding, OpError> {
        let effective = self.effective_entry()?;
        if matches!(effective, PersistentEntry::Absent) {
            return Ok(Finding::Absent);
        }
        let path = match path {
            Some(path) => path,
            None => self.config_path()?,
        };
        let finding = self.classify(&path)?;
        if matches!(finding, Finding::CcccCommand(_)) && matches!(effective, PersistentEntry::Other)
        {
            return Err(entry_elsewhere(&path));
        }
        Ok(finding)
    }

    fn classify(&self, path: &Path) -> Result<Finding, OpError> {
        match persistent_entry(path)? {
            PersistentEntry::CcccCommand => Ok(Finding::CcccCommand(path.to_path_buf())),
            PersistentEntry::Other => Err(entry_conflict(path, &self.removal())),
            PersistentEntry::Absent
                if !matches!(self.effective_entry()?, PersistentEntry::Absent) =>
            {
                Err(entry_elsewhere(path))
            }
            PersistentEntry::Absent => Ok(Finding::Absent),
        }
    }

    /// The command that removes the entry from this profile's config file.
    fn removal(&self) -> String {
        match self.profile {
            Some(profile) => format!("`hermes --profile {profile} config unset {ENTRY_KEY}`"),
            None => format!("`hermes config unset {ENTRY_KEY}` with the same HERMES_HOME"),
        }
    }

    fn retire(&self, home: &HomeLayout, path: Option<PathBuf>) -> Result<Value, OpError> {
        let Finding::CcccCommand(path) = self.inspect(path)? else {
            return Ok(json!({"persistent_entry":"absent"}));
        };
        let lock = home.daemon_dir().join("hermes-runtime-setup.lock");
        with_exclusive_lock(&lock, || Ok(self.remove(&path))).map_err(OpError::io)?
    }

    /// Remove the CCCC command from this profile after rechecking under the lock.
    fn remove(&self, path: &Path) -> Result<Value, OpError> {
        // Another member's start may have removed it while this one waited.
        if matches!(self.classify(path)?, Finding::Absent) {
            return Ok(json!({"persistent_entry":"absent","config_path":path}));
        }
        // Only the key: `hermes mcp remove` also deletes OAuth data kept under
        // the server's name, which this stdio entry cannot be shown to own.
        let removed = self.run(&["config", "unset", ENTRY_KEY], None)?;
        // Read again rather than trust the exit status.
        match self.classify(path)? {
            Finding::Absent => Ok(json!({"persistent_entry":"removed","config_path":path})),
            Finding::CcccCommand(_) => Err(OpError::new(
                "hermes_mcp_cleanup_failed",
                format!(
                    "Hermes kept the 'cccc' MCP entry in {}: {}",
                    path.display(),
                    cli_error(&removed, "the removal did not take effect")
                ),
            )),
        }
    }
}

/// The profile name Hermes resolves to the config file at `path`.
fn profile_of(path: &Path) -> String {
    let home = path.parent();
    match (
        home.and_then(Path::file_name),
        home.and_then(Path::parent).and_then(Path::file_name),
    ) {
        (Some(name), Some(parent)) if parent == "profiles" => name.to_string_lossy().into_owned(),
        _ => "default".to_owned(),
    }
}

fn profile_unavailable(output: &Value) -> OpError {
    OpError::new(
        "hermes_profile_unavailable",
        cli_error(output, "Hermes did not report its configuration"),
    )
}

fn entry_conflict(path: &Path, removal: &str) -> OpError {
    OpError::new(
        "hermes_mcp_entry_conflict",
        format!(
            "{} defines a 'cccc' MCP server that CCCC does not recognize as its own command. Choose another Hermes profile or review the entry before removing it with {removal}.",
            path.display()
        ),
    )
}

fn entry_elsewhere(path: &Path) -> OpError {
    OpError::new(
        "hermes_mcp_entry_conflict",
        format!(
            "Hermes reads a 'cccc' MCP server that is not a plain entry in {}. It may come from a managed configuration layer. Choose another profile or review it where it is defined.",
            path.display()
        ),
    )
}

fn cli_error(output: &Value, fallback: &str) -> String {
    ["stderr", "stdout"]
        .iter()
        .find_map(|stream| {
            output[*stream]
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
        })
        .unwrap_or(fallback)
        .chars()
        .take(600)
        .collect()
}

fn cli_missing() -> OpError {
    OpError::new(
        "hermes_cli_missing",
        "Hermes CLI is not installed or not in PATH",
    )
}

fn gateway_unsupported() -> OpError {
    OpError::new(
        HERMES_GATEWAY_UNSUPPORTED,
        "Hermes CLI does not support `hermes gateway attach`, which is required for default mode. Upgrade Hermes to v0.23.1 or newer, or switch this member to ACP mode.",
    )
}

fn status(home: &HomeLayout) -> OpResult {
    let hermes = find_executable("hermes");
    let version = hermes
        .as_ref()
        .and_then(|path| {
            run(
                path,
                &["--version".into()],
                None,
                None,
                &[],
                Duration::from_secs(10),
            )
            .ok()
        })
        .filter(|output| output["returncode"] == 0)
        .and_then(|output| {
            output["stdout"]
                .as_str()
                .map(|value| value.trim().lines().next().unwrap_or("").to_owned())
        })
        .unwrap_or_default();
    // The check a member start without `-p` makes; each issue is the error
    // code that start would fail with.
    let (selected, entry) = match hermes.as_deref() {
        None => (None, Err(cli_missing())),
        Some(hermes) => {
            let cli = Cli {
                hermes,
                profile: None,
                cwd: None,
                env: &[],
            };
            match cli.select() {
                Ok((profile, path)) => {
                    let entry = Cli {
                        profile: profile.as_deref(),
                        ..cli
                    }
                    .inspect(Some(path.clone()));
                    (Some(path), entry)
                }
                Err(error) => (None, Err(error)),
            }
        }
    };
    let config_path_verified = selected.is_some();
    // Unverified, this is only where the default profile keeps its file.
    let config_path = selected.unwrap_or_else(|| hermes_home().join("config.yaml"));
    let (persistent_entry, error) = match entry {
        Ok(Finding::Absent) => ("absent", None),
        // Removed when a member next starts, or by prepare.
        Ok(Finding::CcccCommand(_)) => ("cccc_written", None),
        Err(error) => {
            let entry = match error.code.as_str() {
                "hermes_mcp_entry_conflict" => "conflict",
                "hermes_config_unreadable" | "hermes_config_invalid" => "unreadable",
                _ => "unknown",
            };
            (entry, Some(error))
        }
    };
    let issues = Vec::from_iter(error.as_ref().map(|error| error.code.clone()));
    object(json!({
        "runtime":"hermes",
        "launch_ready":issues.is_empty(),
        "hermes_cli":{"available":hermes.is_some(),"path":hermes,"version":version},
        "config_path":config_path,
        "config_path_verified":config_path_verified,
        "config_exists":config_path.exists(),
        "mcp":{
            "mode":"injected_per_session",
            "persistent_entry":persistent_entry,
            "error":error.map(|error| error.message)
        },
        "issues":issues,
        "commands":{
            "prepare":"cccc runtime hermes prepare",
            "setup":"hermes model",
            "launch":cccc_runtime::default_command(ActorRuntime::Hermes).join(" ")
        },
        "cccc_home":home.root()
    }))
}

/// Members get CCCC's server in their own sessions. Prepare only removes,
/// from the profile Hermes selects, the persistent entry earlier versions
/// wrote, as a member start would, and reports what it found.
fn prepare(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let hermes = find_executable("hermes").ok_or_else(cli_missing)?;
    let cwd = string_arg(request, "cwd").map(PathBuf::from);
    let cli = Cli {
        hermes: &hermes,
        profile: None,
        cwd: cwd.as_deref(),
        env: &[],
    };
    let (profile, path) = cli.select()?;
    let cleanup = Cli {
        profile: profile.as_deref(),
        ..cli
    }
    .retire(home, Some(path))?;
    object(json!({
        "ok":true,"mcp":"injected_per_session","cleanup":cleanup,"status":status(home)?
    }))
}

/// No saved `cccc` server exists to test: each member's session gets its own.
fn mcp_test(_home: &HomeLayout, _request: &DaemonRequest) -> OpResult {
    object(json!({
        "ok":true,"applicable":false,"mcp":"injected_per_session",
        "message":"CCCC gives each Hermes member its own CCCC server in its session, so there is no saved server to test. Start the member and send it a message to check its tools."
    }))
}
