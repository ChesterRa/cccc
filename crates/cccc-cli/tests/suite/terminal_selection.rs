//! A Group shell and an ordinary shell share a daemon and a home.
use cccc_contracts::group_terminal::CLI_SELECTION_ENV;
use cccc_core::HomeLayout;
use serde_json::Value;
use std::process::Command;

struct Cli(tempfile::TempDir);

impl Cli {
    fn command(&self, marker: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cccc"));
        cmd.env_remove("CCCC_GROUP_ID")
            .env_remove("CCCC_ACTOR_ID")
            .env_remove(CLI_SELECTION_ENV)
            .env("CCCC_HOME", self.0.path().join("data"))
            .env("HOME", self.0.path())
            .env("USERPROFILE", self.0.path())
            .current_dir(self.0.path());
        if !marker.is_empty() {
            cmd.env(CLI_SELECTION_ENV, marker);
        }
        cmd
    }

    fn result(&self, marker: &str, args: &[&str]) -> Value {
        let out = self.command(marker).args(args).output().expect("run cccc");
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("JSON")
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.command("").args(["daemon", "stop"]).output();
        }
    }
}

#[test]
fn the_shell_follows_its_own_selections_but_not_other_shells() {
    let cli = Cli(tempfile::tempdir().expect("temporary workspace"));
    // BaseDirs checks both known folders under the temporary USERPROFILE
    // before CCCC can use the explicit CCCC_HOME.
    #[cfg(windows)]
    for leaf in ["Roaming", "Local"] {
        std::fs::create_dir_all(cli.0.path().join("AppData").join(leaf))
            .expect("isolated Windows known folder");
    }
    let home = HomeLayout::from_path(cli.0.path().join("data")).expect("home");
    let start = cli
        .command("")
        .args(["daemon", "start"])
        .output()
        .expect("start daemon");
    assert!(
        start.status.success(),
        "daemon start failed: {}",
        super::detail(&start)
    );
    let attached = cli.result("", &["attach", "."]);
    let a = attached["group_id"].as_str().expect("A").to_owned();
    let first = "0123456789abcdef0123456789abcdef";
    let shell = format!("{a}:{first}:{}", home.root().display());
    let b = cli.result("", &["group", "create", "--title", "B"])["group_id"]
        .as_str()
        .expect("B")
        .to_owned();
    let active = |marker: &str| cli.result(marker, &["active"])["group"]["group_id"].clone();

    // The same folder and recipient exist in both Groups. A misrouted send
    // would still succeed, so check both ledgers after sending both ways.
    let other = cli.result("", &["attach", ".", "--group", &b]);
    assert_ne!(a, b);
    assert_eq!(other["group_id"], b);
    assert!(attached["scope_key"].is_string());
    assert_eq!(other["scope_key"], attached["scope_key"]);
    let shell_b = format!(
        "{b}:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb:{}",
        home.root().display()
    );
    for group in [&a, &b] {
        cli.result(
            "",
            &[
                "actor",
                "add",
                "lead",
                "--group",
                group,
                "--runtime",
                "custom",
                "--command",
                "fixture-agent",
            ],
        );
    }
    for (marker, target, shared) in [(&shell, &a, &b), (&shell_b, &b, &a)] {
        cli.result("", &["use", shared]);
        assert_eq!(active(marker), *target);
        cli.result(marker, &["send", target, "--to", "lead"]);
    }
    let store = cccc_core::GroupStore::new(home.clone()).expect("Groups");
    for group in [&a, &b] {
        let events = cccc_core::ledger::read_all(&store.ledger_path(group).expect("ledger"))
            .expect("messages");
        let mut messages = events.iter().filter(|event| event.kind == "chat.message");
        let message = messages.next().expect("message in the Group ledger");
        assert_eq!(&message.group_id, group);
        assert_eq!(message.data["text"], *group);
        assert!(messages.next().is_none(), "unexpected message in {group}");
    }
    cli.result("", &["use", &b]);
    assert_eq!(active(""), b);
    assert_eq!(active(&shell), a);
    // A login script can reset CCCC_HOME to the same directory with a trailing slash.
    for suffix in ["/", "/."] {
        let output = cli
            .command(&shell)
            .env("CCCC_HOME", format!("{}{suffix}", home.root().display()))
            .args(["group", "update", "--topic", "alias"])
            .output()
            .expect("update using the same directory");
        assert!(output.status.success(), "{output:?}");
        let updated: Value = serde_json::from_slice(&output.stdout).expect("group result");
        assert_eq!(updated["group_id"], a);
    }
    let shown = cli.command(&shell).arg("status").output().expect("status");
    assert!(String::from_utf8_lossy(&shown.stdout).contains(&format!("({a}) *")));
    assert_eq!(
        cli.result(&shell, &["group", "update", "--topic", "here"])["group_id"],
        a
    );
    assert_eq!(
        cli.result(
            &shell,
            &["group", "update", "--topic", "there", "--group", &b]
        )["group_id"],
        b
    );
    assert_eq!(active(&shell), a);
    let overridden = cli
        .command(&shell)
        .env("CCCC_GROUP_ID", &b)
        .arg("status")
        .output()
        .expect("status");
    assert!(String::from_utf8_lossy(&overridden.stdout).contains(&format!("({b}) *")));
    for args in [
        &["use", b.as_str()][..],
        &["attach", "."],
        &["group", "create", "--title", "other"],
    ] {
        let selected = cli
            .command(&shell)
            .env("CCCC_GROUP_ID", &b)
            .args(args)
            .output()
            .expect("select with a Group override");
        assert!(selected.status.success(), "{args:?}");
        let result: Value = serde_json::from_slice(&selected.stdout).expect("JSON");
        let saved = result
            .get("group_id")
            .unwrap_or(&result["group"]["group_id"]);
        assert_eq!(active(""), *saved);
        assert_ne!(active(""), a);
        assert_eq!(active(&shell), a);
    }
    assert_eq!(cli.result(&shell, &["use", &b])["group"]["group_id"], b);
    cli.result("", &["use", &a]);
    assert_eq!(active(&shell), b);
    cli.result(&shell, &["group", "use", &a, "."]);
    assert_eq!(active(&shell), b);
    cli.result(&shell, &["attach", ".", "--group", &a]);
    assert_eq!(active(&shell), a);
    for args in [&["attach", "."][..], &["group", "create", "--title", "D"]] {
        let created = cli.result(&shell, args);
        assert_ne!(created["group_id"], a);
        assert_eq!(active(&shell), created["group_id"]);
        assert_eq!(active(""), created["group_id"]);
    }
    assert!(
        !cli.command(&shell)
            .args(["use", "g_missing"])
            .output()
            .expect("reject")
            .status
            .success()
    );
    assert_eq!(active(&shell), active(""));
    let second = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let reopened = format!("{a}:{second}:{}", home.root().display());
    assert_eq!(active(&reopened), a);
    cli.result(&shell, &["use", &b]);
    assert_eq!(active(&shell), b);
    assert_eq!(active(&reopened), a);
    let foreign = format!("{a}:{first}:{}", cli.0.path().join("another").display());
    assert_eq!(active(&foreign), b);

    cli.result("", &["group", "delete", "--group", &a, "--confirm", &a]);
    let gone = cli
        .command(&shell)
        .args(["attach", "."])
        .output()
        .expect("deleted owner");
    assert!(!gone.status.success());
    assert!(String::from_utf8_lossy(&gone.stderr).contains("unset CCCC_CLI_TERMINAL"));
    assert_eq!(active(""), b);
    let stop = cli
        .command("")
        .args(["daemon", "stop"])
        .output()
        .expect("stop");
    assert!(stop.status.success());
    super::wait_for_daemon_exit(home.root());
    super::assert_daemon_lock_released(home.root());
}
