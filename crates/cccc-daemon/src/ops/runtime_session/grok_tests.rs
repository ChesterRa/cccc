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
