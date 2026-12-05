use serde_json::Value;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

/// A stand-in `agy` that records its arguments and HOME, prints a sign-in prompt on its
/// stdout and exits with `AGY_FIXTURE_EXIT`.
fn fake_agy(bin: &Path) {
    std::fs::create_dir_all(bin).expect("fixture bin");
    let script = bin.join("agy");
    std::fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" \"HOME=$HOME\" > \"$AGY_FIXTURE_ARGS\"\n\
         echo 'Open this link in a browser to log in with Google:'\n\
         exit \"${AGY_FIXTURE_EXIT:-0}\"\n",
    )
    .expect("fixture agy");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).expect("executable");
}

fn setup(
    home: &cccc_core::HomeLayout,
    native: &Path,
    path: &str,
    args: &[&str],
    exit: &str,
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cccc"));
    for (key, _) in std::env::vars().filter(|(key, _)| key.starts_with("CCCC_")) {
        command.env_remove(key);
    }
    command
        .env("CCCC_HOME", home.root())
        .env("HOME", native)
        .env("PATH", path)
        .env("AGY_FIXTURE_ARGS", native.join("agy-args"))
        .env("AGY_FIXTURE_EXIT", exit)
        .args(["setup", "--runtime", "antigravity", "--runtime-mode", "acp"])
        .args(args)
        .output()
        .expect("isolated CLI")
}

fn fixture() -> (tempfile::TempDir, cccc_core::HomeLayout, std::path::PathBuf) {
    let temp = tempfile::tempdir().expect("fixture");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("cccc-home")).expect("home");
    home.initialize().expect("initialize");
    let native = temp.path().join("native-home");
    std::fs::create_dir_all(&native).expect("native home");
    (temp, home, native)
}

#[test]
fn acp_setup_login_runs_agys_own_terminal_sign_in() {
    let (temp, home, native) = fixture();
    let bin = temp.path().join("bin");
    fake_agy(&bin);
    let output = setup(
        &home,
        &native,
        &bin.display().to_string(),
        &["--login"],
        "0",
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // agy's prompt goes to stderr; stdout stays one JSON document.
    let result: Value = serde_json::from_slice(&output.stdout).expect("setup result");
    assert_eq!(result["status"], "authenticated");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Open this link"));
    // The same sign-in interactive agy uses: no CCCC data directory, the user's HOME.
    let recorded = std::fs::read_to_string(native.join("agy-args")).expect("agy ran");
    assert_eq!(
        recorded,
        format!("acp\n--login\nHOME={}\n", native.display())
    );
    assert!(!home.root().join("state/antigravity-acp").exists());
}

#[test]
fn acp_setup_login_failure_does_not_report_authenticated() {
    let (temp, home, native) = fixture();
    let bin = temp.path().join("bin");
    fake_agy(&bin);
    let output = setup(
        &home,
        &native,
        &bin.display().to_string(),
        &["--login"],
        "1",
    );
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stdout).contains("authenticated"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--login"));
}

#[test]
fn acp_setup_without_login_only_finds_agy() {
    let (temp, home, native) = fixture();
    let bin = temp.path().join("bin");
    fake_agy(&bin);
    let output = setup(&home, &native, &bin.display().to_string(), &[], "0");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).expect("setup result");
    assert_eq!(result["status"], "ready");
    assert!(
        !native.join("agy-args").exists(),
        "setup must not start agy"
    );
    assert!(!home.root().join("state/antigravity-acp").exists());

    // Only the fixture's own directory is on PATH, so a real agy on this machine is never found.
    let empty = temp.path().join("empty-bin");
    std::fs::create_dir_all(&empty).expect("empty bin");
    let missing = setup(&home, &native, &empty.display().to_string(), &[], "0");
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("Antigravity CLI (agy) was not found")
    );
}
