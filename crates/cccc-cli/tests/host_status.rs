//! `cccc host-status` reads in the calling process: it needs no daemon and
//! leaves the CCCC home alone.

use std::process::Command;

#[test]
fn host_status_answers_without_a_daemon_and_creates_no_home() {
    let temp = tempfile::tempdir().expect("test directory");
    let home = temp.path().join("cccc-home");
    let work = temp.path().join("work");
    std::fs::create_dir(&work).expect("working directory");
    let mut command = Command::new(env!("CARGO_BIN_EXE_cccc"));
    for (key, _) in std::env::vars().filter(|(key, _)| key.starts_with("CCCC_")) {
        command.env_remove(key);
    }
    let output = command
        .arg("host-status")
        .env("CCCC_HOME", &home)
        .current_dir(&work)
        .output()
        .expect("run cccc host-status");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Piped output is JSON without --json, as agents read it.
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("JSON report on a pipe");
    assert!(report["sampled_at"].is_string(), "{report}");
    assert!(
        report["disk_directory"]
            .as_str()
            .is_some_and(|directory| directory.ends_with("work")),
        "{report}"
    );
    assert!(!home.exists(), "host-status created {}", home.display());
}

/// Resolving the CCCC home can fail where the readings still work, here a
/// relative `CCCC_HOME` under a removed working directory. Only the disk
/// reading needs that directory.
#[cfg(target_os = "linux")]
#[test]
fn host_status_answers_where_the_cccc_home_cannot_be_resolved() {
    let temp = tempfile::tempdir().expect("test directory");
    let removed = temp.path().join("removed");
    std::fs::create_dir(&removed).expect("working directory");
    let mut command = Command::new("sh");
    for (key, _) in std::env::vars().filter(|(key, _)| key.starts_with("CCCC_")) {
        command.env_remove(key);
    }
    let output = command
        .args([
            "-c",
            r#"cd "$1" && rmdir "$1" && exec "$2" host-status"#,
            "sh",
        ])
        .arg(&removed)
        .arg(env!("CARGO_BIN_EXE_cccc"))
        .env("CCCC_HOME", "relative-home")
        .output()
        .expect("run cccc host-status");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("JSON report on a pipe");
    assert!(report["memory"].is_object(), "{report}");
    assert!(report["disk"].is_null(), "{report}");
    assert!(report["disk_directory"].is_null(), "{report}");
}
