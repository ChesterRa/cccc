mod windows;

use cccc_contracts::ActorRuntime;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

pub fn resolve_executable_in_path(command: &str, path_override: Option<&str>) -> Option<PathBuf> {
    resolve_executable(
        command,
        path_override,
        cfg!(windows),
        std::env::var("PATHEXT").ok().as_deref(),
        None,
    )
}

/// Resolve the actor executable before handing it to `portable-pty`.
/// Windows batch shims must be run through `cmd.exe`; `CreateProcessW` cannot
/// execute them directly.
#[must_use]
pub fn prepare_pty_command(command: &[String], env: &BTreeMap<String, String>) -> Vec<String> {
    prepare_pty_command_for(command, env, cfg!(windows))
}

fn prepare_pty_command_for(
    command: &[String],
    env: &BTreeMap<String, String>,
    windows: bool,
) -> Vec<String> {
    let resolved_command = resolve_command_executable_for(command, env, windows);
    let Some(program) = resolved_command.first() else {
        return Vec::new();
    };
    windows::wrap_resolved_command(
        &resolved_command,
        Path::new(program),
        windows,
        environment_value(env, "COMSPEC", windows),
    )
}

/// Whether a prepared PTY command would start cmd.exe in a directory it cannot
/// use. Pass the working directory in the form given to the launcher.
#[must_use]
pub(crate) fn runs_cmd_in_prefixed_directory(prepared_command: &[String], cwd: &Path) -> bool {
    windows::runs_cmd_in_prefixed_directory(prepared_command, cwd, cfg!(windows))
}

#[must_use]
pub fn resolve_command_executable(
    command: &[String],
    env: &BTreeMap<String, String>,
) -> Vec<String> {
    resolve_command_executable_for(command, env, cfg!(windows))
}

/// Locate a program using the launch environment and the current directory.
#[must_use]
pub fn resolve_executable_in_environment(
    program: &str,
    env: &BTreeMap<String, String>,
) -> Option<PathBuf> {
    resolve_in_environment(program, env, cfg!(windows), None)
}

/// Locate the provider executable using the launch's PATH and working directory.
/// A bare Qoder command also accepts the CLI's alternate installed name.
#[must_use]
pub fn resolve_launch_executable(
    runtime: ActorRuntime,
    program: &str,
    env: &BTreeMap<String, String>,
    cwd: &Path,
) -> Option<PathBuf> {
    resolve_program_name(runtime, program, |name| {
        resolve_in_environment(name, env, cfg!(windows), Some(cwd))
    })
}

/// Look for a bare launch command in one installation directory.
#[cfg(target_os = "linux")]
#[must_use]
pub fn resolve_launch_executable_in_directory(
    runtime: ActorRuntime,
    program: &str,
    directory: &Path,
) -> Option<PathBuf> {
    if !directory.is_absolute()
        || program.contains('/')
        || !matches!(
            Path::new(program).components().next(),
            Some(Component::Normal(_))
        )
    {
        return None;
    }
    resolve_program_name(runtime, program, |name| {
        let path = directory.join(name);
        is_executable_file_for(&path, false, None).then_some(path)
    })
}

fn resolve_program_name(
    runtime: ActorRuntime,
    program: &str,
    mut resolve: impl FnMut(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    resolve(program).or_else(|| {
        if runtime == ActorRuntime::Qoder && program == "qoder" {
            resolve("qodercli")
        } else {
            None
        }
    })
}

fn resolve_command_executable_for(
    command: &[String],
    env: &BTreeMap<String, String>,
    windows: bool,
) -> Vec<String> {
    let Some(program) = command.first() else {
        return Vec::new();
    };
    let mut resolved = command.to_vec();
    if let Some(path) = resolve_in_environment(program, env, windows, None) {
        resolved[0] = path.to_string_lossy().into_owned();
    }
    resolved
}

fn resolve_in_environment(
    program: &str,
    env: &BTreeMap<String, String>,
    windows: bool,
    cwd: Option<&Path>,
) -> Option<PathBuf> {
    let path = environment_value(env, "PATH", windows);
    let pathext = environment_value(env, "PATHEXT", windows)
        .map(str::to_owned)
        .or_else(|| std::env::var("PATHEXT").ok());
    resolve_executable(program, path, windows, pathext.as_deref(), cwd)
}

/// Lookup in a launch map using the child platform's environment key rules.
pub fn launch_env_value<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    environment_value(env, key, cfg!(windows))
}

fn environment_value<'a>(
    env: &'a BTreeMap<String, String>,
    key: &str,
    case_insensitive: bool,
) -> Option<&'a str> {
    if case_insensitive {
        // CommandBuilder applies the sorted map in iteration order, so the
        // last case-insensitive duplicate is the effective Windows value.
        env.iter()
            .rev()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(key))
            .map(|(_, value)| value.as_str())
    } else {
        env.get(key).map(String::as_str)
    }
}

/// Apply each source in launch order. On Windows a differently spelled key
/// in a higher-priority source still replaces the previous value.
pub fn extend_launch_env(env: &mut BTreeMap<String, String>, overrides: BTreeMap<String, String>) {
    if cfg!(windows) && !overrides.is_empty() {
        let names: std::collections::BTreeSet<_> = overrides
            .keys()
            .map(|key| key.to_ascii_uppercase())
            .collect();
        env.retain(|key, _| !names.contains(&key.to_ascii_uppercase()));
    }
    env.extend(overrides);
}

/// Make the effective PATH explicit before prepending to it for a Windows PTY.
pub fn normalize_pty_launch_path(env: &mut BTreeMap<String, String>, case_insensitive: bool) {
    if !case_insensitive {
        return;
    }
    let Some(path) = environment_value(env, "PATH", case_insensitive).map(str::to_owned) else {
        return;
    };
    env.retain(|key, _| !key.eq_ignore_ascii_case("PATH"));
    env.insert("PATH".into(), path);
}

fn resolve_executable(
    command: &str,
    path_override: Option<&str>,
    windows: bool,
    pathext: Option<&str>,
    cwd: Option<&Path>,
) -> Option<PathBuf> {
    if command.is_empty() {
        return None;
    }
    let find = |candidate: &Path| {
        let path = match cwd {
            Some(cwd) if candidate.is_relative() => cwd.join(candidate).components().collect(),
            _ => candidate.to_path_buf(),
        };
        let found = windows::executable_candidates(&path, windows, pathext)
            .into_iter()
            .find(|path| is_executable_file_for(path, windows, pathext))?;
        if cwd.is_some()
            && candidate.is_relative()
            && candidate
                .components()
                .any(|part| part == Component::ParentDir)
            && let Some(directory) = found.parent()
            && let Some(name) = found.file_name()
            && let Ok(directory) = directory.canonicalize()
        {
            // Give a relative search entry the same spelling as its absolute
            // directory, while preserving the executable's own name.
            return Some(crate::compatible_path(&directory).join(name));
        }
        Some(found)
    };
    let candidate = Path::new(command);
    if candidate.components().count() > 1 {
        return find(candidate);
    }
    let path_value = path_override
        .map(std::ffi::OsString::from)
        .or_else(|| std::env::var_os("PATH"))?;
    std::env::split_paths(&path_value).find_map(|directory| find(&directory.join(candidate)))
}

fn is_executable_file_for(path: &Path, windows: bool, pathext: Option<&str>) -> bool {
    if !path.is_file() {
        return false;
    }
    if windows {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| format!(".{value}").to_ascii_uppercase());
        return extension.is_some_and(|value| windows::is_supported_extension(&value, pathext));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    true
}

#[cfg(test)]
mod tests;
