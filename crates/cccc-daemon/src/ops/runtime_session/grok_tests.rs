use super::grok::{prepare_managed, record_managed, terminal_resume};
use super::{read, workspace_path, write};
use cccc_core::HomeLayout;
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn native_grok_session_options_are_recognized_before_the_prompt_separator() {
    for (args, expected) in [
        (vec!["--resume", "session"], true),
        (vec!["--session-id=session"], true),
        (vec!["-rsession"], true),
        (vec!["-c"], true),
        (vec!["--fork-session"], true),
        (vec!["--model", "test", "--", "--resume"], false),
    ] {
        let command = std::iter::once("grok")
            .chain(args)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert_eq!(super::grok::terminal_selects_session(&command), expected);
    }
}

fn fixture() -> (tempfile::TempDir, HomeLayout, String, std::path::PathBuf) {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let cwd = temp.path().join("workspace");
    std::fs::create_dir(&cwd).expect("workspace");
    (temp, home, "g_managed".into(), cwd)
}

#[test]
fn managed_receipt_resumes_only_the_same_command_workspace_and_identity() {
    let (_temp, home, group_id, cwd) = fixture();
    let command = vec!["grok".into(), "--model".into(), "grok-test".into()];
    let environment = BTreeMap::from([
        (
            "GROK_HOME".into(),
            cwd.join("grok-home").to_string_lossy().into_owned(),
        ),
        ("GROK_API_KEY".into(), "secret-not-fingerprinted".into()),
    ]);
    let session_id = uuid::Uuid::new_v4().to_string();
    record_managed(
        &home,
        &group_id,
        "peer1",
        &cwd,
        &cwd,
        &command,
        &environment,
        &session_id,
        false,
    )
    .expect("record");
    let stored = read(&home, &group_id, "peer1").expect("receipt");
    assert!(stored.get("runner").is_none());
    assert_eq!(
        prepare_managed(&home, &group_id, "peer1", &cwd, &command, &environment)
            .expect("prepare")
            .map(|resume| resume.attempt.session_id),
        Some(session_id.clone())
    );

    let mut changed_secret = environment.clone();
    changed_secret.insert("GROK_API_KEY".into(), "rotated".into());
    assert!(
        prepare_managed(&home, &group_id, "peer1", &cwd, &command, &changed_secret,)
            .expect("secret rotation")
            .is_some()
    );
    let stored = read(&home, &group_id, "peer1").expect("receipt before terminal resume");
    assert_eq!(
        terminal_resume(&home, &group_id, "peer1", &cwd, &command, &changed_secret)
            .expect("native launch hint"),
        Some(session_id)
    );
    assert_eq!(
        read(&home, &group_id, "peer1").expect("receipt after terminal resume"),
        stored
    );

    let mut changed_identity = environment;
    changed_identity.insert(
        "GROK_HOME".into(),
        cwd.join("other-home").to_string_lossy().into_owned(),
    );
    assert!(
        prepare_managed(&home, &group_id, "peer1", &cwd, &command, &changed_identity,)
            .expect("identity change")
            .is_none()
    );
}

#[test]
fn legacy_raw_pty_receipt_is_not_resumed() {
    let (_temp, home, group_id, cwd) = fixture();
    let command = vec!["grok".into()];
    let environment = BTreeMap::new();
    let session_id = uuid::Uuid::new_v4().to_string();
    record_managed(
        &home,
        &group_id,
        "peer1",
        &cwd,
        &cwd,
        &command,
        &environment,
        &session_id,
        false,
    )
    .expect("record");
    let mut legacy = read(&home, &group_id, "peer1").expect("receipt");
    legacy.insert("v".into(), json!(1));
    legacy.remove("transport");
    write(&home, &group_id, "peer1", &legacy).expect("legacy receipt");

    assert!(
        prepare_managed(&home, &group_id, "peer1", &cwd, &command, &environment)
            .expect("prepare")
            .is_none()
    );
}

#[test]
fn grok_receipt_keeps_the_working_directory_used_at_creation() {
    let (_temp, home, group_id, cwd) = fixture();
    let cwd = cwd.canonicalize().expect("canonical workspace");
    let compatible_cwd = cccc_runtime::compatible_path(&cwd);
    #[cfg(windows)]
    assert_ne!(compatible_cwd.as_os_str(), cwd.as_os_str());
    let command = ["grok".to_owned()];
    let session_id = "01a0623c-19b3-7ec3-b777-95e24279ec67";
    let environment = std::collections::BTreeMap::new();

    for (actor_id, provider_cwd) in [("legacy", cwd.as_path()), ("current", compatible_cwd)] {
        record_managed(
            &home,
            &group_id,
            actor_id,
            &cwd,
            provider_cwd,
            &command,
            &environment,
            session_id,
            false,
        )
        .expect("write managed receipt");
        let stored = read(&home, &group_id, actor_id).expect("read managed receipt");
        assert_eq!(stored["v"], 2);
        assert_eq!(stored["workspace_path"], workspace_path(&cwd));
        let saved_provider_path = (provider_cwd.as_os_str() != cwd.as_os_str())
            .then(|| json!(provider_cwd.to_string_lossy()));
        assert_eq!(
            stored.get("provider_workspace_path"),
            saved_provider_path.as_ref()
        );
        let resumed = prepare_managed(&home, &group_id, actor_id, &cwd, &command, &environment)
            .expect("prepare receipt")
            .expect("resume existing session");
        assert_eq!(resumed.attempt.session_id, session_id);
        assert_eq!(resumed.provider_cwd.as_os_str(), provider_cwd.as_os_str());
        let native = terminal_resume(&home, &group_id, actor_id, &cwd, &command, &environment);
        if provider_cwd == compatible_cwd {
            assert_eq!(
                native.expect("resume from a native terminal"),
                Some(session_id.into())
            );
        } else {
            assert!(
                native.is_err(),
                "native launch cannot transmit the older path spelling"
            );
        }
    }

    let mut invalid = read(&home, &group_id, "current").expect("read receipt");
    invalid.insert(
        "provider_workspace_path".into(),
        json!(cwd.join("different-dir").to_string_lossy()),
    );
    write(&home, &group_id, "current", &invalid).expect("write invalid field");
    let result = prepare_managed(&home, &group_id, "current", &cwd, &command, &environment);
    assert!(matches!(result, Err(error) if error.kind() == std::io::ErrorKind::InvalidData));
    assert_eq!(
        read(&home, &group_id, "current").expect("retained receipt"),
        invalid
    );
}

#[test]
fn usage_distinguishes_missing_and_saved_sessions_by_exact_id() {
    let id = uuid::Uuid::new_v4().to_string();
    let check = |code, out: &str, err: &str| {
        super::grok::usage_result(&id, code, out.as_bytes(), err.as_bytes())
    };
    let ready = json!({"sessionId": id, "turns": [{"turnNumber": 1}]}).to_string();
    let missing = format!("Error: Session '{id}' not found.\n");
    assert!(check(Some(0), &ready, "").expect("first turn confirmed"));
    for bad in [json!([null]), json!([{}]), json!([{"turnNumber":2}])] {
        let body = json!({"sessionId":id,"turns":bad}).to_string();
        assert!(check(Some(0), &body, "").is_err());
    }
    assert!(!check(Some(1), "", &missing).expect("missing conversation"));
    let empty = format!("Error: No usage recorded for session '{id}'.\n");
    assert!(check(Some(1), "", &empty).expect("saved without usage"));
    for (code, out, err) in [
        (None, "", missing.clone()),
        (Some(1), "", "Error: Session 'other' not found.".into()),
        (
            Some(1),
            "",
            "Error: No usage recorded for session 'other'.".into(),
        ),
        (Some(1), "", format!("{empty}other error")),
        (Some(0), "", empty.clone()),
        (Some(1), "private", empty),
        (Some(1), "", format!("{missing}other error")),
        (Some(1), "private", missing),
        (Some(0), "{", String::new()),
        (
            Some(0),
            r#"{"sessionId":"other","turns":[{"turnNumber":1}]}"#,
            String::new(),
        ),
        (
            Some(0),
            &json!({"sessionId": id, "turns": []}).to_string(),
            String::new(),
        ),
    ] {
        let error = check(code, out, &err).expect_err("inconclusive");
        assert!(!error.to_string().contains("private"));
    }
}

#[test]
fn a_terminal_reservation_is_private_and_never_overwrites_another_identity() {
    let (_temp, home, group_id, cwd) = fixture();
    let command = vec!["grok".into(), "--always-approve".into()];
    let environment = BTreeMap::new();
    let launch = super::grok::GrokLaunch {
        home: &home,
        group_id: &group_id,
        actor_id: "peer1",
        cwd: &cwd,
        command: &command,
        environment: &environment,
        executable: "/unused/grok",
    };
    for option in [
        "--help",
        "sessions",
        "--resume",
        "--session-id=custom",
        "-c",
        "--",
    ] {
        let custom = vec!["grok".into(), option.into()];
        let explicit = super::grok::GrokLaunch {
            command: &custom,
            ..launch
        };
        assert_eq!(explicit.terminal_arguments().expect("custom command"), None);
        assert!(read(&home, &group_id, "peer1").is_err());
    }
    let [flag, id] = launch
        .terminal_arguments()
        .expect("prepare conversation")
        .expect("new terminal ID");
    assert_eq!(flag, "--session-id");
    assert!(uuid::Uuid::parse_str(&id).is_ok());
    let saved = read(&home, &group_id, "peer1").expect("pending record");
    assert!(!saved.contains_key("provider_session_id"));
    assert!(!saved.contains_key("status"));
    assert!(!saved.contains_key("resume_eligible"));
    let other = BTreeMap::from([("GROK_HOME".into(), "different".into())]);
    let switched = super::grok::GrokLaunch {
        environment: &other,
        ..launch
    };
    assert_eq!(
        switched.terminal_arguments().expect("different Grok home"),
        None
    );
    assert!(
        switched
            .managed_resume()
            .expect("different Grok home")
            .is_none()
    );
    assert!(launch.terminal_arguments().is_err());
    assert_eq!(
        read(&home, &group_id, "peer1").expect("retained reservation"),
        saved
    );
    write(&home, &group_id, "peer2", &saved).expect("copy reservation");
    let copied = super::grok::GrokLaunch {
        actor_id: "peer2",
        ..launch
    };
    assert_eq!(copied.terminal_arguments().expect("different actor"), None);
    assert_eq!(
        read(&home, &group_id, "peer2").expect("retained copy"),
        saved
    );
}

#[cfg(unix)]
#[test]
fn unused_native_ids_stay_unconfirmed_and_used_ones_resume_in_both_modes() {
    use std::os::unix::fs::PermissionsExt;
    let (_temp, home, group_id, cwd) = fixture();
    let program = cwd.join("grok");
    std::fs::write(
        &program,
        r#"#!/bin/sh
test "$1" = usage && test "$3" = 1 && test "$2" = "$(cat expected)" || exit 2
if test ! -f used; then
    echo "Error: Session '$2' not found." >&2
    exit 1
fi
printf '{"sessionId":"%s","turns":[{"turnNumber":1}]}' "$2"
"#,
    )
    .expect("write usage fixture");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))
        .expect("make usage fixture executable");
    let command = vec!["grok".into()];
    let environment = BTreeMap::new();
    for (actor_id, native_first) in [("one", true), ("two", false)] {
        let launch = super::grok::GrokLaunch {
            home: &home,
            group_id: &group_id,
            actor_id,
            cwd: &cwd,
            command: &command,
            environment: &environment,
            executable: program.to_str().expect("fixture path"),
        };
        let [_, first] = launch
            .terminal_arguments()
            .expect("prepare terminal")
            .expect("first ID");
        std::fs::write(cwd.join("expected"), &first).expect("first expected ID");
        assert!(
            launch
                .managed_resume()
                .expect("unused terminal ID")
                .is_none()
        );
        let [flag, second] = launch
            .terminal_arguments()
            .expect("prepare next terminal")
            .expect("rotated ID");
        assert_eq!(flag, "--session-id");
        assert_ne!(first, second);
        std::fs::write(cwd.join("expected"), &second).expect("second expected ID");
        std::fs::write(cwd.join("used"), "").expect("mark conversation used");
        let expected = ["--resume".to_owned(), second.clone()];
        if native_first {
            assert_eq!(
                launch
                    .terminal_arguments()
                    .expect("resume in terminal")
                    .expect("resume flags"),
                expected
            );
        }
        assert_eq!(
            launch
                .managed_resume()
                .expect("resume via ACP")
                .expect("confirmed ACP session")
                .attempt
                .session_id,
            second
        );
        std::fs::remove_file(cwd.join("used")).expect("remove usage marker");
        // No further probe or replacement once the shared receipt is confirmed.
        assert_eq!(
            launch
                .terminal_arguments()
                .expect("reuse confirmed session")
                .expect("resume flags"),
            expected
        );
        let saved = read(&home, &group_id, actor_id).expect("confirmed record");
        assert_eq!(saved["provider_session_id"], second);
        assert!(!saved.contains_key("pending_native_session_id"));
        assert!(!saved.contains_key("replaced"));
        write(&home, &group_id, "copied", &saved).expect("copy confirmed record");
        let other = super::grok::GrokLaunch {
            actor_id: "copied",
            ..launch
        };
        assert_eq!(
            other.terminal_arguments().expect("other terminal actor"),
            None
        );
        assert!(other.managed_resume().expect("other ACP actor").is_none());
    }
}
