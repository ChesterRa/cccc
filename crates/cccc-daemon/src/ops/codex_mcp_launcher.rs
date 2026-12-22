use cccc_contracts::ActorRuntime;
use cccc_core::HomeLayout;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) fn configure_actor_cli(
    home: &HomeLayout,
    env: &mut BTreeMap<String, String>,
) -> io::Result<Option<PathBuf>> {
    configure_actor_cli_with_process_path(home, env, true)
}

pub(crate) fn configure_actor_cli_with_process_path(
    home: &HomeLayout,
    env: &mut BTreeMap<String, String>,
    inherit_process_path: bool,
) -> io::Result<Option<PathBuf>> {
    let Some(executable) = set_actor_cli(env) else {
        return Ok(None);
    };
    configure_actor_path(home, env, &executable, inherit_process_path)?;
    Ok(Some(executable))
}

pub(super) fn configure_actor_path(
    home: &HomeLayout,
    env: &mut BTreeMap<String, String>,
    executable: &Path,
    inherit_process_path: bool,
) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let directory = linux_path_entry(home, executable).map_err(path_entry_error)?;
        prepend_directory(env, &directory, inherit_process_path).map_err(|error| {
            path_entry_error(io::Error::new(io::ErrorKind::InvalidInput, error))
        })?;
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = home;
        if let Some(directory) = executable.parent() {
            let _ = prepend_directory(env, directory, inherit_process_path);
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn path_entry_error(error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("cannot prepare the CCCC PATH entry under CCCC_HOME/daemon/path-entry: {error}"),
    )
}

#[cfg(target_os = "linux")]
fn linux_path_entry(home: &HomeLayout, executable: &Path) -> io::Result<PathBuf> {
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::os::unix::fs::{DirBuilderExt, symlink};

    let key = format!(
        "{:x}",
        Sha256::digest(executable.as_os_str().as_encoded_bytes())
    );
    let directory = home.daemon_dir().join("path-entry").join(&key[..16]);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)?;
    let link = directory.join(executable_name());
    match symlink(executable, &link) {
        Ok(()) => Ok(directory),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if fs::read_link(&link).is_ok_and(|target| target == executable) {
                Ok(directory)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "the CCCC PATH entry is not a link to the selected cccc",
                ))
            }
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn resolve_beside_cccc(
    runtime: ActorRuntime,
    program: &str,
    executable: &Path,
) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        cccc_runtime::resolve_launch_executable_in_directory(runtime, program, executable.parent()?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (runtime, program, executable);
        None
    }
}

pub(crate) fn resolve_launch_fallback(
    runtime: ActorRuntime,
    program: &str,
    env: &BTreeMap<String, String>,
    cwd: &Path,
    executable: Option<&Path>,
) -> Option<PathBuf> {
    if cfg!(target_os = "linux") {
        resolve_beside_cccc(runtime, program, executable?)
    } else {
        cccc_runtime::resolve_launch_executable(runtime, program, env, cwd)
    }
}

pub(crate) fn set_actor_cli(env: &mut BTreeMap<String, String>) -> Option<PathBuf> {
    // The owner uses the current controller's explicit tool path when present.
    let executable = if crate::session_owner::is_owner() {
        env.get("CCCC_CLI")
            .map(PathBuf::from)
            .filter(|path| valid_public_launcher(path))
            .or_else(resolve_cccc_executable)
    } else {
        resolve_cccc_executable()
    }?;
    env.insert("CCCC_CLI".into(), executable.to_string_lossy().into_owned());
    Some(executable)
}

pub(crate) fn resolve_cccc_executable() -> Option<PathBuf> {
    if let Some(launcher) = std::env::var_os("CCCC_LAUNCHER_PATH")
        .map(PathBuf::from)
        .filter(|path| valid_public_launcher(path))
    {
        return Some(launcher);
    }
    let current = std::env::current_exe().ok()?;
    if executable_stem(&current) == "cccc" {
        return Some(current);
    }
    let sibling = current.with_file_name(executable_name());
    if sibling.is_file() {
        return Some(sibling);
    }
    let cwd = std::env::current_dir().ok();
    std::env::var_os("PATH").and_then(|paths| resolve_on_path(&paths, cwd.as_deref()))
}

pub(super) fn resolve_on_path(paths: &OsStr, cwd: Option<&Path>) -> Option<PathBuf> {
    std::env::split_paths(paths)
        .filter_map(|directory| {
            if directory.is_absolute() {
                Some(directory.join(executable_name()))
            } else {
                cwd.map(|cwd| cwd.join(directory).join(executable_name()))
            }
        })
        .find(|candidate| candidate.is_file())
}

pub(super) fn valid_public_launcher(path: &Path) -> bool {
    path.is_absolute() && path.is_file() && executable_stem(path) == "cccc"
}

fn prepend_directory(
    env: &mut BTreeMap<String, String>,
    directory: &Path,
    inherit_process_path: bool,
) -> Result<(), std::env::JoinPathsError> {
    cccc_runtime::normalize_pty_launch_path(env, cfg!(windows));
    let inherited = env.get("PATH").map(std::ffi::OsString::from).or_else(|| {
        if inherit_process_path {
            std::env::var_os("PATH")
        } else {
            None
        }
    });
    let mut paths = inherited
        .as_deref()
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .filter(|path| path != directory)
        .collect::<Vec<_>>();
    paths.insert(0, directory.to_path_buf());
    let value = std::env::join_paths(paths)?;
    env.insert("PATH".into(), value.to_string_lossy().into_owned());
    Ok(())
}

const fn executable_name() -> &'static str {
    if cfg!(windows) { "cccc.exe" } else { "cccc" }
}

fn executable_stem(path: &Path) -> &str {
    path.file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("")
}
