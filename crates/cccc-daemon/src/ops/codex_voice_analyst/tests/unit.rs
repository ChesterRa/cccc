use super::super::*;
use super::super::{launch, launch_command, process};

#[cfg(unix)]
#[test]
fn resume_failure_keeps_unresolved_cleanup_owner_and_removes_private_startup_details() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    home.initialize().expect("initialize");
    let command = vec!["codex".to_owned()];
    let environment = BTreeMap::new();
    let launch =
        crate::ops::runtime_session::CodexLaunch::new(temp.path(), &command, &[], &environment);
    let receipt = crate::ops::runtime_session::CodexAppThread {
        id: "retained-thread",
        resumed: true,
    };
    crate::ops::runtime_session::record_codex_app_thread(
        &home,
        "g_cleanup",
        "peer",
        &launch,
        receipt,
    )
    .expect("receipt");
    let attempt =
        crate::ops::runtime_session::prepare_codex_app_thread(&home, "g_cleanup", "peer", &launch)
            .expect("lookup")
            .expect("attempt");
    let owner = Arc::new(
        process::spawn_background(
            &["/bin/sh".into(), "-c".into(), "sleep 300".into()],
            temp.path(),
            &BTreeMap::new(),
            "cleanup-fixture",
        )
        .expect("owned process"),
    );
    let error = io::Error::other(StartupCleanupFailure {
        owner: PendingManagedStartup(Arc::clone(&owner)),
        startup: io::Error::other("synthetic-private-startup-value"),
        cleanup: io::Error::other("fixture stop has not completed"),
    });
    let result: io::Result<()> = crate::ops::runtime_session::resume_failure::finish_launch(
        &home,
        Some(("g_cleanup", "peer")),
        Some(&attempt),
        Err(error),
    );
    let error = result.expect_err("startup failed");
    assert!(
        !error
            .to_string()
            .contains("synthetic-private-startup-value")
    );
    assert!(error.to_string().contains("cleanup is unresolved"));
    let retained = PendingManagedStartup::from_error(&error).expect("process ownership preserved");
    assert!(Arc::ptr_eq(&retained.0, &owner));
    retained.stop().expect("complete cleanup");
}

#[test]
fn workspace_binding_requires_an_existing_directory() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path().join("analyst-workdir");
    std::fs::create_dir_all(&root).expect("root");

    let binding = launch::bind_workspace(&root).expect("binding");
    assert_eq!(binding.root, root.canonicalize().expect("canonical root"));
    assert!(launch::bind_workspace(&temp.path().join("missing")).is_err());
}

#[test]
fn an_unconfirmed_sandbox_leaves_the_saved_conversation_ready() {
    use crate::ops::runtime_session as saved;
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    home.initialize().expect("initialize");
    let command = vec!["codex".to_owned()];
    let environment = BTreeMap::new();
    let launch = saved::CodexLaunch::new(temp.path(), &command, &[], &environment);
    let thread = saved::CodexAppThread {
        id: "saved-thread",
        resumed: false,
    };
    saved::record_codex_app_thread(&home, "g_sandbox", "peer", &launch, thread).expect("record");
    let record = || {
        saved::paths::read(
            &home,
            "g_sandbox",
            "peer",
            cccc_contracts::ActorRuntime::Codex,
        )
        .expect("read")
        .expect("saved")
    };
    let resume = || {
        saved::prepare_codex_app_thread(&home, "g_sandbox", "peer", &launch)
            .expect("lookup")
            .expect("the saved conversation")
    };
    let before = record();
    let refused: io::Result<()> = saved::resume_failure::finish_launch(
        &home,
        Some(("g_sandbox", "peer")),
        Some(&resume()),
        Err(UnkeptLimit::error(UnkeptLimit::UNCONFIRMED, "read-only")),
    );
    let error = refused.expect_err("refused");
    let limit = UnkeptLimit::from_io(&error).expect("typed refusal");
    assert_eq!(
        (limit.reason, limit.option.as_str()),
        ("codex_unconfirmed", "read-only")
    );
    // The next start resumes the same conversation without a pause to clear.
    assert_eq!(record()["status"], before["status"]);
    assert_eq!(
        record().get("last_resume_error"),
        before.get("last_resume_error")
    );
    assert_eq!(resume().session_id, "saved-thread");
}

#[test]
fn codex_pins_the_selected_program_instead_of_searching_the_child_path() {
    let temp = tempfile::tempdir().expect("program directories");
    let first = temp.path().join("member");
    let competing = temp.path().join("competing");
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    for directory in [&first, &competing] {
        std::fs::create_dir(directory).expect("program directory");
        let program = directory.join(name);
        std::fs::write(&program, "fixture").expect("program");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o700))
                .expect("executable fixture");
        }
    }
    let original = BTreeMap::from([("PATH".into(), first.to_string_lossy().into_owned())]);
    let preferred = cccc_runtime::resolve_launch_executable(
        ActorRuntime::Codex,
        "codex",
        &original,
        temp.path(),
    )
    .expect("program on member PATH");
    assert_eq!(preferred, first.join(name));
    let child_path = std::env::join_paths([&competing]).expect("child PATH");
    let child_env = BTreeMap::from([("PATH".into(), child_path.to_string_lossy().into_owned())]);
    let prepared =
        launch_command::prepare_codex(&[], &child_env, Some(&preferred)).expect("command");
    assert_eq!(prepared.app_server[0], preferred.to_string_lossy());
    assert_eq!(prepared.remote_tui_prefix[0], preferred.to_string_lossy());
    let from_path = launch_command::prepare_codex(&[], &child_env, None).expect("program on PATH");
    assert_eq!(
        from_path.app_server[0],
        competing.join(name).to_string_lossy()
    );
}

#[test]
fn default_launch_keeps_search_and_permission_overrides_on_app_server_only() {
    let executable = std::env::current_exe().expect("test executable");
    let prepared = launch_command::prepare(
        &[executable.to_string_lossy().into_owned()],
        &BTreeMap::new(),
    )
    .expect("command");

    assert_eq!(
        &prepared.app_server[..prepared.remote_tui_prefix.len()],
        prepared.remote_tui_prefix.as_slice()
    );
    assert_eq!(
        &prepared.app_server[prepared.remote_tui_prefix.len()..],
        [
            "-c",
            "web_search=\"live\"",
            "--dangerously-bypass-approvals-and-sandbox",
            "-c",
            "shell_environment_policy.inherit=all",
            "-c",
            "approval_policy=\"never\"",
            "-c",
            "sandbox_mode=\"danger-full-access\"",
            "app-server",
            "--listen",
            "ws://127.0.0.1:0"
        ]
    );
    assert_eq!(
        &prepared.remote_tui_prefix[1..],
        ["-c", "check_for_update_on_startup=false"]
    );
    let prefixes = launch_command::codex_prefixes(&[], &BTreeMap::new(), Some(&executable))
        .expect("secretary command prefixes");
    assert_eq!(prefixes.remote_tui_prefix, prepared.remote_tui_prefix);
    assert_eq!(prefixes.app_server, prepared.app_server[..5]);
}

#[test]
fn startup_update_default_preserves_explicit_overrides() {
    let executable = std::env::current_exe().expect("test executable");
    for value in ["true", "false"] {
        let config = format!("check_for_update_on_startup={value}");
        for flags in [
            vec!["-c".to_owned(), config.clone()],
            vec!["--config".to_owned(), config.clone()],
            vec![format!("--config={config}")],
        ] {
            let mut configured = vec![executable.to_string_lossy().into_owned()];
            configured.extend(flags.clone());
            let prepared = launch_command::prepare(&configured, &BTreeMap::new()).expect("command");
            for command in [&prepared.remote_tui_prefix, &prepared.app_server] {
                assert_eq!(&command[1..3], ["-c", "check_for_update_on_startup=false"]);
                assert_eq!(&command[3..3 + flags.len()], flags.as_slice());
            }
        }
    }
}

#[test]
fn app_server_launch_matches_the_codex_actor_yolo_policy() {
    let executable = std::env::current_exe().expect("test executable");
    let configured = vec![
        executable.to_string_lossy().into_owned(),
        "-c".into(),
        "shell_environment_policy.inherit=all".into(),
        "--dangerously-bypass-approvals-and-sandbox".into(),
        "--search".into(),
        "--profile".into(),
        "voice".into(),
        "-c".into(),
        "model=\"gpt-5.6-sol\"".into(),
    ];
    let prepared = launch_command::prepare(&configured, &BTreeMap::new()).expect("command");
    assert_eq!(
        prepared.remote_tui_prefix,
        vec![
            executable.to_string_lossy().as_ref(),
            "-c",
            "check_for_update_on_startup=false",
            "--search",
            "--profile",
            "voice",
            "-c",
            "model=\"gpt-5.6-sol\"",
        ]
    );
    assert_eq!(
        prepared.app_server,
        vec![
            executable.to_string_lossy().as_ref(),
            "-c",
            "check_for_update_on_startup=false",
            "--search",
            "--profile",
            "voice",
            "-c",
            "model=\"gpt-5.6-sol\"",
            "--dangerously-bypass-approvals-and-sandbox",
            "-c",
            "shell_environment_policy.inherit=all",
            "-c",
            "approval_policy=\"never\"",
            "-c",
            "sandbox_mode=\"danger-full-access\"",
            "app-server",
            "--listen",
            "ws://127.0.0.1:0",
        ]
    );
}

#[test]
fn app_server_rejects_actor_commands_with_a_subcommand_or_prompt() {
    let executable = std::env::current_exe().expect("test executable");
    for trailing in ["resume", "inspect this repository"] {
        assert!(
            launch_command::prepare(
                &[executable.to_string_lossy().into_owned(), trailing.into()],
                &BTreeMap::new(),
            )
            .is_err()
        );
    }
}

#[test]
fn app_server_replaces_actor_host_policy_but_preserves_user_model_options() {
    let executable = std::env::current_exe().expect("test executable");
    let configured = vec![
        executable.to_string_lossy().into_owned(),
        "--model".into(),
        "gpt-test".into(),
        "-c".into(),
        "approval_policy=\"on-request\"".into(),
        "-c".into(),
        "mcp_servers.cccc.enabled=false".into(),
        "--sandbox".into(),
        "read-only".into(),
    ];
    let prepared = launch_command::prepare(&configured, &BTreeMap::new()).expect("command");
    let command = &prepared.app_server;
    assert!(
        command
            .windows(2)
            .any(|pair| pair == ["--model", "gpt-test"])
    );
    assert!(!command.iter().any(|value| value == "on-request"));
    assert!(
        !command
            .iter()
            .any(|value| value == "mcp_servers.cccc.enabled=false")
    );
    assert!(!command.iter().any(|value| value == "read-only"));
    assert!(
        command
            .iter()
            .any(|value| value == "approval_policy=\"never\"")
    );
    assert!(
        command
            .iter()
            .any(|value| value == "sandbox_mode=\"danger-full-access\"")
    );
    assert_eq!(
        prepared.remote_tui_prefix,
        vec![
            executable.to_string_lossy().as_ref(),
            "-c",
            "check_for_update_on_startup=false",
            "--model",
            "gpt-test",
        ]
    );
}

#[test]
fn configured_permission_flags_never_reach_the_remote_tui() {
    let executable = std::env::current_exe().expect("test executable");
    let configured = vec![executable.to_string_lossy().into_owned()];
    let expected = launch_command::prepare(&configured, &BTreeMap::new()).expect("default command");
    for flags in [
        vec!["--yolo"],
        vec!["--dangerously-bypass-approvals-and-sandbox"],
        vec!["-a", "on-request"],
        vec!["--ask-for-approval", "on-request"],
        vec!["--ask-for-approval=on-request"],
        vec!["-s", "read-only"],
        vec!["--sandbox", "read-only"],
        vec!["--sandbox=read-only"],
        vec!["-c", "approval_policy=\"on-request\""],
        vec!["--config", "sandbox_mode=\"read-only\""],
        vec!["--config=approval_policy=\"on-request\""],
        vec!["--config=sandbox_mode=\"read-only\""],
        vec!["-c", "shell_environment_policy.inherit=none"],
        vec!["--config", "shell_environment_policy={inherit=\"none\"}"],
        vec!["--config=shell_environment_policy.inherit=none"],
    ] {
        let mut command = configured.clone();
        command.extend(flags.iter().map(|flag| (*flag).to_owned()));
        let prepared = launch_command::prepare(&command, &BTreeMap::new()).expect("command");
        assert_eq!(prepared, expected, "configured flags: {flags:?}");
    }
}

#[test]
fn app_server_and_remote_tui_preserve_custom_codex_provider_configuration() {
    let executable = std::env::current_exe().expect("test executable");
    let configured = vec![
        executable.to_string_lossy().into_owned(),
        "-c".into(),
        "model_provider=\"ZAI\"".into(),
        "--model".into(),
        "glm-5.3".into(),
        "-c".into(),
        "model_providers.ZAI.env_key=\"ZAI_API_KEY\"".into(),
        "-c".into(),
        "web_search=\"disabled\"".into(),
    ];
    let prepared = launch_command::prepare(&configured, &BTreeMap::new()).expect("command");
    for expected in [
        ["-c", "model_provider=\"ZAI\""],
        ["--model", "glm-5.3"],
        ["-c", "model_providers.ZAI.env_key=\"ZAI_API_KEY\""],
        ["-c", "web_search=\"disabled\""],
    ] {
        assert!(prepared.app_server.windows(2).any(|pair| pair == expected));
        assert!(
            prepared
                .remote_tui_prefix
                .windows(2)
                .any(|pair| pair == expected)
        );
    }
    assert_eq!(
        prepared
            .app_server
            .iter()
            .filter(|argument| argument.as_str() == "web_search=\"disabled\"")
            .count(),
        1
    );
    assert_eq!(
        prepared
            .remote_tui_prefix
            .iter()
            .filter(|argument| argument.as_str() == "web_search=\"disabled\"")
            .count(),
        1
    );
    assert!(
        !prepared
            .remote_tui_prefix
            .iter()
            .any(|argument| argument == "app-server" || argument == "--listen")
    );
    assert!(
        !prepared
            .remote_tui_prefix
            .iter()
            .any(|argument| argument.starts_with("mcp_servers.cccc"))
    );
}

#[test]
fn app_server_endpoint_must_be_an_ip_loopback_websocket() {
    assert_eq!(
        process::parse_listening_endpoint("  listening on: ws://127.0.0.1:43123  ").as_deref(),
        Some("ws://127.0.0.1:43123")
    );
    assert!(process::validate_loopback_endpoint("ws://127.0.0.1:43123").is_ok());
    assert!(process::validate_loopback_endpoint("ws://[::1]:43123").is_ok());
    assert!(process::validate_loopback_endpoint("ws://0.0.0.0:43123").is_err());
    assert!(process::validate_loopback_endpoint("wss://127.0.0.1:43123").is_err());
    assert!(process::validate_loopback_endpoint("ws://localhost:43123").is_err());
    assert_eq!(ElicitationAction::Decline.as_str(), "decline");
}
