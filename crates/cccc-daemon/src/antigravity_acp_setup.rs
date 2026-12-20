//! Antigravity ACP runs the user's own `agy acp`, like the other native ACP runtimes. It
//! uses agy's default data directory, so the sign-in, conversations and settings are the
//! ones the user's own agy and Antigravity TUI members use. HOME and the XDG directories
//! stay the user's; PATH and CCCC_CLI still carry CCCC's MCP entries, as for the other
//! runtimes.
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const LOGIN_COMMAND: &str = "cccc setup --runtime antigravity --runtime-mode acp --login";
pub const NOT_FOUND: &str =
    "Antigravity CLI (agy) was not found. Install it on the CCCC host and put agy on its PATH.";

/// The launch for an Antigravity ACP session. `program` is the agy the profile names
/// (its command's first word); the caller resolves it on the launch PATH like any other
/// native ACP program. `--process-per-session` serves each session from its own worker,
/// which takes its MCP servers from the session: a `cccc` entry in the user's or the
/// workspace's agy configuration, such as the one Antigravity TUI setup registers, then
/// does not replace the CCCC server the session names (observed with agy 1.5.25).
pub fn launch(program: &str, unrestricted: bool) -> Vec<String> {
    let mut command = vec![
        program.to_owned(),
        "acp".into(),
        "--process-per-session".into(),
    ];
    if unrestricted {
        command.push("--dangerously-skip-permissions".into());
    }
    command
}

/// agy's data directory for this launch environment: `.gemini` in the home directory
/// agy itself uses. A member's resume receipt records it, so a receipt applies only to
/// the conversation store it was written against.
pub fn data_dir(cwd: &Path, environment: &BTreeMap<String, String>) -> PathBuf {
    cccc_runtime::resolve_antigravity_home(cwd, environment, false)
        .map(|home| home.join(".gemini"))
        .unwrap_or_default()
}

/// A launch that could not start agy names the missing CLI instead of a bare OS error.
pub fn explain_spawn_error(error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::NotFound {
        io::Error::new(io::ErrorKind::NotFound, NOT_FOUND)
    } else {
        error
    }
}

/// The agy a terminal command would run, found on this process's PATH without starting
/// it. Setup has no profile, so it uses the default program name.
pub fn locate() -> io::Result<PathBuf> {
    cccc_runtime::resolve_executable_in_path("agy", None)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, NOT_FOUND))
}

/// agy's own terminal sign-in (`agy acp --login`), the same credentials interactive `agy`
/// caches. agy prints the link and reads the code on this terminal; its output goes to
/// stderr so the caller's stdout stays one JSON document.
#[expect(
    clippy::disallowed_methods,
    reason = "The sign-in runs in the foreground and reads the code from the user's terminal"
)]
pub fn login() -> io::Result<()> {
    let program = locate()?;
    let status = Command::new(program)
        .args(["acp", "--login"])
        .stdin(Stdio::inherit())
        .stdout(Stdio::from(io::stderr()))
        .stderr(Stdio::inherit())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Antigravity sign-in did not complete (agy {status}). Run `{LOGIN_COMMAND}` again."
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_serves_each_session_from_a_worker_in_agys_default_directory() {
        assert_eq!(
            launch("/opt/agy/bin/agy", false),
            ["/opt/agy/bin/agy", "acp", "--process-per-session"]
        );
        assert_eq!(
            launch("agy", true),
            [
                "agy",
                "acp",
                "--process-per-session",
                "--dangerously-skip-permissions"
            ]
        );
    }

    #[test]
    fn the_data_directory_follows_the_launch_home() {
        let home = Path::new("/home/someone");
        let environment = BTreeMap::from([
            ("HOME".to_owned(), home.display().to_string()),
            ("USERPROFILE".to_owned(), home.display().to_string()),
        ]);
        assert_eq!(
            data_dir(Path::new("/work"), &environment),
            home.join(".gemini")
        );
    }

    #[test]
    fn a_missing_agy_is_named() {
        let error = explain_spawn_error(io::Error::from(io::ErrorKind::NotFound));
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(
            error
                .to_string()
                .contains("Antigravity CLI (agy) was not found")
        );
        let other = explain_spawn_error(io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(other.kind(), io::ErrorKind::PermissionDenied);
    }
}
