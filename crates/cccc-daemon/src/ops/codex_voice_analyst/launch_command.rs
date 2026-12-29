use super::{ActorRuntime, ManagedActorLaunch, required_value};
use crate::ops::not_started;
use cccc_contracts::NotStarted;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// A whole version number, not a fragment of a warning, path or IP address.
pub(super) fn version_number(text: &str) -> Option<(u64, u64, u64)> {
    let number = text.strip_prefix('v').unwrap_or(text);
    let mut parts = number.split('.');
    let mut part = || parts.next()?.parse::<u64>().ok();
    let (a, b, c) = (part()?, part()?, part()?);
    (number == format!("{a}.{b}.{c}")).then_some((a, b, c))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PreparedLaunch {
    pub(super) app_server: Vec<String>,
    pub(super) remote_tui_prefix: Vec<String>,
    /// The member's own arguments, without the program or what CCCC adds.
    pub(super) arguments: Vec<String>,
}

pub(super) fn prepare(
    configured: &[String],
    environment: &BTreeMap<String, String>,
) -> io::Result<PreparedLaunch> {
    prepare_codex(configured, environment, None)
}

pub(super) fn prepare_codex(
    configured: &[String],
    environment: &BTreeMap<String, String>,
    executable: Option<&Path>,
) -> io::Result<PreparedLaunch> {
    let mut launch = codex_prefixes(configured, environment, executable)?;
    // Remote resume clients cannot override permissions owned by app-server.
    // Saved conversations are compared with this command, so the member's own
    // limits change only what is launched, in `CodexLimits::apply`.
    launch.app_server.extend([
        super::launch_limits::SKIP_ALL.into(),
        "-c".into(),
        "shell_environment_policy.inherit=all".into(),
        "-c".into(),
        "approval_policy=\"never\"".into(),
        "-c".into(),
        "sandbox_mode=\"danger-full-access\"".into(),
        "app-server".into(),
        "--listen".into(),
        "ws://127.0.0.1:0".into(),
    ]);
    Ok(launch)
}

/// Build the command prefixes for the server and the attached TUI.
/// The caller completes `app_server` with its own policy and listener.
pub(super) fn codex_prefixes(
    configured: &[String],
    environment: &BTreeMap<String, String>,
    executable: Option<&Path>,
) -> io::Result<PreparedLaunch> {
    let default_command = ["codex".to_owned()];
    let configured = if configured.is_empty() {
        &default_command[..]
    } else {
        configured
    };
    let executable = resolve_runtime_executable(&configured[0], environment, executable)?;
    let (arguments, has_web_search) = codex_global_arguments(&configured[1..])?;
    // Operators manage updates. Keep the startup menu from consuming delivered
    // messages as upgrade choices; explicit arguments can override this default.
    let mut remote_tui_prefix = vec![
        executable.to_string_lossy().into_owned(),
        "-c".into(),
        "check_for_update_on_startup=false".into(),
    ];
    remote_tui_prefix.extend(arguments.iter().cloned());
    let mut app_server = remote_tui_prefix.clone();
    if !has_web_search {
        // The attached TUI uses the thread's search setting. Repeating this
        // default there triggers a deprecation warning in Codex 0.179.0.
        app_server.extend(["-c".into(), "web_search=\"live\"".into()]);
    }
    Ok(PreparedLaunch {
        app_server,
        remote_tui_prefix,
        arguments,
    })
}

/// The app-server command a launch of `configured` runs with `executable`,
/// built as the launch builds it. A record saved before the parts were kept
/// compares this whole command.
pub(in crate::ops) fn codex_app_server_command(
    configured: &[String],
    environment: &BTreeMap<String, String>,
    executable: Option<&Path>,
) -> io::Result<Vec<String>> {
    Ok(prepare_codex(configured, environment, executable)?.app_server)
}

/// The member's own Codex arguments, as a launch passes them on.
pub(in crate::ops) fn codex_member_arguments(configured: &[String]) -> io::Result<Vec<String>> {
    Ok(codex_global_arguments(configured.get(1..).unwrap_or_default())?.0)
}

pub(super) fn model_from_arguments(arguments: &[String]) -> String {
    arguments
        .windows(2)
        .find(|items| matches!(items[0].as_str(), "-m" | "--model"))
        .map(|items| items[1].clone())
        .or_else(|| {
            arguments
                .iter()
                .find_map(|item| item.strip_prefix("--model=").map(str::to_owned))
        })
        .unwrap_or_default()
}

pub(super) fn preferred_dedicated_executable(
    actor: Option<ManagedActorLaunch<'_>>,
    runtime: ActorRuntime,
    command: &[String],
    environment: &BTreeMap<String, String>,
) -> Option<PathBuf> {
    if let Some(actor) = actor {
        return actor.preferred_executable.map(Path::to_path_buf);
    }
    let program = dedicated_program(runtime, command)?;
    // Voice readiness uses the existing process lookup. Only pin an absolute
    // hit here so a relative result keeps the adapter's regular fallback.
    find_dedicated_program(runtime, program, environment).filter(|path| path.is_absolute())
}

pub(super) fn fallback_dedicated_executable(
    runtime: ActorRuntime,
    command: &[String],
    environment: &BTreeMap<String, String>,
    cccc: &Path,
) -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let program = dedicated_program(runtime, command)?;
    // A relative PATH hit stays with the adapter's regular lookup.
    if find_dedicated_program(runtime, program, environment).is_some() {
        return None;
    }
    super::super::codex_mcp::resolve_beside_cccc(runtime, program, cccc)
}

fn dedicated_program(runtime: ActorRuntime, command: &[String]) -> Option<&str> {
    let program = command
        .first()
        .map_or(runtime.wire_name(), String::as_str)
        .trim();
    is_bare_runtime_program(program).then_some(program)
}

fn find_dedicated_program(
    runtime: ActorRuntime,
    program: &str,
    environment: &BTreeMap<String, String>,
) -> Option<PathBuf> {
    if runtime == ActorRuntime::Pi {
        cccc_runtime::resolve_executable_in_environment(program, environment)
    } else {
        cccc_runtime::resolve_executable_in_path(
            program,
            cccc_runtime::launch_env_value(environment, "PATH"),
        )
    }
}

pub(in crate::ops) fn is_bare_runtime_program(value: &str) -> bool {
    Path::new(value).components().count() == 1 && !explicit_program(value)
}

fn explicit_program(value: &str) -> bool {
    Path::new(value).is_absolute()
        || value == "~"
        || value.starts_with("~/")
        || value.starts_with("~\\")
        || value.contains('/')
        || value.contains('\\')
}

pub(super) fn resolve_runtime_executable(
    value: &str,
    environment: &BTreeMap<String, String>,
    preferred: Option<&Path>,
) -> io::Result<PathBuf> {
    let value = required_value(value, "runtime executable")?;
    let path = if let Some(preferred) = preferred {
        preferred.to_path_buf()
    } else if explicit_program(value) {
        cccc_core::path_input::expand_user_path(value)?
    } else {
        cccc_runtime::resolve_executable_in_path(
            value,
            cccc_runtime::launch_env_value(environment, "PATH"),
        )
        .ok_or_else(|| {
            not_started::error(
                NotStarted::Command,
                io::ErrorKind::NotFound,
                format!("runtime executable is not installed or not in PATH: {value}"),
            )
        })?
    };
    if !path.is_file() {
        let display = if preferred.is_some() {
            value.into()
        } else {
            path.display().to_string()
        };
        return Err(not_started::error(
            NotStarted::Command,
            io::ErrorKind::NotFound,
            format!("runtime executable does not exist: {display}"),
        ));
    }
    Ok(path)
}

pub(super) fn codex_global_arguments(arguments: &[String]) -> io::Result<(Vec<String>, bool)> {
    let mut result = Vec::new();
    let mut has_web_search = false;
    let mut index = 0usize;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        match argument {
            "--dangerously-bypass-approvals-and-sandbox" | "--yolo" => index += 1,
            "--ask-for-approval" | "-a" | "--sandbox" | "-s" => {
                require_following_argument(arguments, index, argument)?;
                index += 2;
            }
            "--config" | "-c" => {
                let value = require_following_argument(arguments, index, argument)?;
                if !host_owned_codex_config(value) {
                    has_web_search |= config_key(value) == "web_search";
                    result.extend([argument.to_owned(), value.to_owned()]);
                }
                index += 2;
            }
            "--profile" | "-p" | "--model" | "-m" | "--enable" | "--disable"
            | "--local-provider" => {
                let value = require_following_argument(arguments, index, argument)?;
                result.extend([argument.to_owned(), value.to_owned()]);
                index += 2;
            }
            "--search" => {
                has_web_search = true;
                result.push(argument.to_owned());
                index += 1;
            }
            "--oss" | "--strict-config" | "--dangerously-bypass-hook-trust" => {
                result.push(argument.to_owned());
                index += 1;
            }
            _ if argument.starts_with("--config=") => {
                let value = argument.trim_start_matches("--config=");
                if value.is_empty() {
                    return invalid_command("--config requires key=value");
                }
                if !host_owned_codex_config(value) {
                    has_web_search |= config_key(value) == "web_search";
                    result.push(argument.to_owned());
                }
                index += 1;
            }
            _ if value_flag_with_equals(argument) => {
                result.push(argument.to_owned());
                index += 1;
            }
            _ if argument.starts_with("--ask-for-approval=")
                || argument.starts_with("--sandbox=") =>
            {
                index += 1;
            }
            _ => {
                return invalid_command(format!(
                    "Codex runtime command contains an unsupported app-server argument: {argument}"
                ));
            }
        }
    }
    Ok((result, has_web_search))
}

fn value_flag_with_equals(argument: &str) -> bool {
    [
        "--profile=",
        "--model=",
        "--enable=",
        "--disable=",
        "--local-provider=",
    ]
    .iter()
    .any(|prefix| argument.starts_with(prefix) && argument.len() > prefix.len())
}

fn require_following_argument<'a>(
    arguments: &'a [String],
    index: usize,
    flag: &str,
) -> io::Result<&'a str> {
    arguments
        .get(index + 1)
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Codex runtime command flag {flag} requires a value"),
            )
        })
}

fn config_key(value: &str) -> &str {
    value.split_once('=').map_or(value, |(key, _)| key).trim()
}

fn host_owned_codex_config(value: &str) -> bool {
    let key = config_key(value);
    matches!(key, "approval_policy" | "sandbox_mode" | "mcp_servers")
        || key == "shell_environment_policy"
        || key.starts_with("shell_environment_policy.")
        || key == "mcp_servers.cccc"
        || key.starts_with("mcp_servers.cccc.")
}

fn invalid_command<T>(message: impl Into<String>) -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::InvalidInput, message.into()))
}
