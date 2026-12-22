use super::super::*;
use cccc_core::HomeLayout;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const CHILD: &str = "CCCC_CHET_HOST_PROVIDER_FIXTURE";

fn executable(path: &Path, body: &str) {
    std::fs::write(path, body).expect("stand-in");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
        .expect("executable stand-in");
}

/// The variables Chet's Claude session is started with, read from the settings
/// file CCCC writes before it runs the executable. The stand-in then fails.
async fn session_variables(private: &[(&str, &str)], user_settings: Value) -> Value {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize home");
    let root = temp.path().join("project");
    std::fs::create_dir(&root).expect("project");
    let config_dir = temp.path().join(".claude");
    std::fs::create_dir(&config_dir).expect("user configuration");
    std::fs::write(config_dir.join("settings.json"), user_settings.to_string())
        .expect("user settings");
    let program = temp.path().join("claude");
    executable(&program, "#!/bin/sh\nexit 1\n");

    let mut config = LaunchConfig::new(&root);
    config.runtime = ActorRuntime::Claude;
    config.command = vec![program.to_string_lossy().into_owned()];
    config.environment = variables(private);
    let mut host = variables(&[
        ("PATH", "/usr/bin:/bin"),
        ("HTTPS_PROXY", "http://127.0.0.1:9"),
        ("ANTHROPIC_AUTH_TOKEN", "host"),
        ("ANTHROPIC_BASE_URL", "https://host.invalid"),
        ("ANTHROPIC_MODEL", "host-large"),
    ]);
    host.insert("HOME".into(), temp.path().to_string_lossy().into_owned());
    assert!(
        AnalystSession::launch_with_group_terminal(&home, config, None, host)
            .await
            .is_err()
    );
    let settings: Value =
        cccc_core::fs::read_json(&super::super::claude::settings_path(&home, "voice-analyst"))
            .expect("session settings");
    let env = &settings["env"];
    // CCCC puts its own directory first.
    assert!(
        env["PATH"]
            .as_str()
            .is_some_and(|path| path.ends_with("/usr/bin:/bin"))
    );
    assert_eq!(env["HTTPS_PROXY"], "http://127.0.0.1:9");
    env.as_object()
        .expect("variables")
        .iter()
        .filter(|(key, _)| key.starts_with("ANTHROPIC_"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn variables(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

#[tokio::test]
async fn chet_uses_the_hosts_provider_only_when_nothing_else_chose_one() {
    if std::env::var_os(CHILD).is_none() {
        // A launch needs a CCCC program, which only the process can name.
        let temp = tempfile::tempdir().expect("launcher");
        let launcher = temp.path().join("cccc");
        executable(&launcher, "#!/bin/sh\nexit 0\n");
        let output = std::process::Command::new(std::env::current_exe().expect("test"))
            .args(["--exact", "ops::codex_voice_analyst::tests::claude_host_provider::chet_uses_the_hosts_provider_only_when_nothing_else_chose_one", "--nocapture"])
            .env(CHILD, "1")
            .env("CCCC_LAUNCHER_PATH", &launcher)
            .output()
            .expect("isolated fixture");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    assert_eq!(
        session_variables(&[], json!({})).await,
        json!({"ANTHROPIC_AUTH_TOKEN":"host","ANTHROPIC_BASE_URL":"https://host.invalid",
            "ANTHROPIC_MODEL":"host-large"})
    );
    assert_eq!(
        session_variables(&[("ANTHROPIC_AUTH_TOKEN", "private")], json!({})).await,
        json!({"ANTHROPIC_AUTH_TOKEN":"private"})
    );
    assert_eq!(
        session_variables(&[], json!({"apiKeyHelper":"helper"})).await,
        json!({})
    );
}
