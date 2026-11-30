use super::AnalystSnapshot;
use super::persistence::{
    PersistedAnalyst, TEST_ANALYST_STATE_FILE, TEST_ANALYST_WORKSPACE_VERSION, resumable_thread,
    validate_client_session_id,
};
use cccc_contracts::ActorRuntime;
use cccc_core::{GroupStore, HomeLayout};
use std::collections::BTreeMap;

fn test_identity(codex_home: &str) -> String {
    cccc_core::codex_voice_settings::ResolvedAgentRuntime {
        runtime: ActorRuntime::Codex,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: vec!["codex".into()],
        environment: BTreeMap::from([("CODEX_HOME".into(), codex_home.into())]),
    }
    .identity_fingerprint()
}

#[test]
fn client_session_ids_are_bounded_and_path_safe() {
    assert_eq!(
        validate_client_session_id("call_123-abc").expect("valid client session id"),
        "call_123-abc"
    );
    assert!(validate_client_session_id("../call").is_err());
    assert!(validate_client_session_id(&"x".repeat(129)).is_err());
}

#[test]
fn a_disconnected_analyst_is_replaced_before_the_next_call() {
    assert!(
        AnalystSnapshot {
            progress: String::new(),
            last_error: String::new(),
            manual_task_id: None,
            manual_tasks: vec![],
            phase: "ready".into(),
            last_result: String::new(),
            warning: String::new(),
        }
        .reusable_for_call()
    );
    assert!(
        !AnalystSnapshot {
            progress: String::new(),
            last_error: String::new(),
            manual_task_id: None,
            manual_tasks: vec![],
            phase: "needs_attention".into(),
            last_result: String::new(),
            warning: "analyst_disconnected".into(),
        }
        .reusable_for_call()
    );
    assert!(
        !AnalystSnapshot {
            progress: String::new(),
            last_error: String::new(),
            manual_task_id: None,
            manual_tasks: vec![],
            phase: "needs_attention".into(),
            last_result: String::new(),
            warning: "analyst_event_gap".into(),
        }
        .reusable_for_call()
    );
}

#[test]
fn only_a_materialized_current_workspace_receipt_resumes() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let workdir = cccc_core::codex_voice_settings::workdir(&home).expect("workdir");
    let identity = test_identity("/tmp/codex-current");
    let state = home.daemon_dir().join(TEST_ANALYST_STATE_FILE);
    cccc_core::fs::write_json(
        &state,
        &PersistedAnalyst {
            workspace_version: TEST_ANALYST_WORKSPACE_VERSION,
            group_id: String::new(),
            root: workdir.to_string_lossy().into_owned(),
            thread_id: "thread-1".into(),
            provider_workspace_path: None,
            identity_fingerprint: identity.clone(),
            materialized: false,
            updated_at: cccc_contracts::utc_now(),
        },
    )
    .expect("write state");
    assert_eq!(
        resumable_thread(&home, &workdir, &identity)
            .expect("receipt")
            .0,
        None
    );

    let mut persisted: PersistedAnalyst = cccc_core::fs::read_json(&state).expect("state");
    persisted.materialized = true;
    cccc_core::fs::write_json(&state, &persisted).expect("write materialized state");
    assert_eq!(
        resumable_thread(&home, &workdir, &identity)
            .expect("resumable receipt")
            .0
            .map(|resume| resume.thread_id),
        Some("thread-1".into())
    );
}

#[tokio::test]
async fn an_invalid_grok_workspace_key_does_not_replace_the_saved_chet_thread() {
    use cccc_core::codex_voice_settings as settings;
    use serde_json::json;

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let workdir = settings::workdir(&home).expect("workdir");
    let config = cccc_contracts::AgentRuntimeSettings {
        runtime: ActorRuntime::Grok,
        command: vec!["grok-fixture-must-not-start".into()],
        ..Default::default()
    };
    settings::save(&home, &config).expect("save settings");
    let identity = settings::resolve(&home, &config, &BTreeMap::new())
        .expect("resolve Grok")
        .identity_fingerprint_at(&workdir)
        .expect("identity");
    let path = home.daemon_dir().join(TEST_ANALYST_STATE_FILE);
    for invalid in [json!(null), json!(4), json!("another Grok workspace")] {
        let record = json!({
            "workspace_version": TEST_ANALYST_WORKSPACE_VERSION,
            "root": workdir,
            "thread_id": "saved-thread",
            "provider_workspace_path": invalid,
            "identity_fingerprint": identity,
            "materialized": true,
            "updated_at": cccc_contracts::utc_now(),
        });
        cccc_core::fs::write_json(&path, &record).expect("write receipt");
        let original = std::fs::read(&path).expect("receipt");
        let error = super::persistence::launch_analyst(&home)
            .await
            .err()
            .expect("invalid receipt must fail");
        assert_eq!(
            error
                .downcast_ref::<std::io::Error>()
                .map(std::io::Error::kind),
            Some(std::io::ErrorKind::InvalidData)
        );
        assert_eq!(std::fs::read(&path).expect("retained receipt"), original);
    }
}

#[test]
fn a_legacy_repo_bound_receipt_starts_fresh_with_a_migration_warning() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let legacy_root = temp.path().join("legacy-repo");
    std::fs::create_dir_all(&legacy_root).expect("legacy root");
    cccc_core::fs::write_json(
        &home.daemon_dir().join(TEST_ANALYST_STATE_FILE),
        &PersistedAnalyst {
            workspace_version: 0,
            group_id: "g_legacy".into(),
            root: legacy_root.to_string_lossy().into_owned(),
            thread_id: "thread-legacy".into(),
            provider_workspace_path: None,
            identity_fingerprint: String::new(),
            materialized: true,
            updated_at: cccc_contracts::utc_now(),
        },
    )
    .expect("write legacy state");

    let workdir = cccc_core::codex_voice_settings::workdir(&home).expect("workdir");
    assert_eq!(
        resumable_thread(&home, &workdir, &test_identity("/tmp/codex-current"))
            .expect("migration result"),
        (None, "analyst_workspace_migrated".into())
    );
}

#[test]
fn the_latest_legacy_group_receipt_is_detected_when_global_state_is_missing() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("Legacy Voice", "").expect("group");
    let legacy_path = store
        .state_dir(&group.group_id)
        .expect("state")
        .join(TEST_ANALYST_STATE_FILE);
    cccc_core::fs::write_json(
        &legacy_path,
        &PersistedAnalyst {
            workspace_version: 0,
            group_id: group.group_id,
            root: temp
                .path()
                .join("legacy-repo")
                .to_string_lossy()
                .into_owned(),
            thread_id: "thread-legacy".into(),
            provider_workspace_path: None,
            identity_fingerprint: String::new(),
            materialized: true,
            updated_at: "2026-09-01T00:00:00Z".into(),
        },
    )
    .expect("write legacy state");

    let workdir = cccc_core::codex_voice_settings::workdir(&home).expect("workdir");
    assert_eq!(
        resumable_thread(&home, &workdir, &test_identity("/tmp/codex-current"))
            .expect("legacy migration"),
        (None, "analyst_workspace_migrated".into())
    );
}

#[test]
fn a_current_receipt_for_another_workdir_starts_fresh_with_a_warning() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let stale = temp.path().join("stale-workdir");
    std::fs::create_dir_all(&stale).expect("stale workdir");
    cccc_core::fs::write_json(
        &home.daemon_dir().join(TEST_ANALYST_STATE_FILE),
        &PersistedAnalyst {
            workspace_version: TEST_ANALYST_WORKSPACE_VERSION,
            group_id: String::new(),
            root: stale.to_string_lossy().into_owned(),
            thread_id: "thread-stranded".into(),
            provider_workspace_path: None,
            identity_fingerprint: test_identity("/tmp/codex-current"),
            materialized: true,
            updated_at: cccc_contracts::utc_now(),
        },
    )
    .expect("write state");

    let workdir = cccc_core::codex_voice_settings::workdir(&home).expect("workdir");
    assert_eq!(
        resumable_thread(&home, &workdir, &test_identity("/tmp/codex-current"))
            .expect("replacement warning"),
        (None, "analyst_resume_replaced".into())
    );
}

#[test]
fn a_current_receipt_from_another_codex_identity_starts_fresh() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let workdir = cccc_core::codex_voice_settings::workdir(&home).expect("workdir");
    cccc_core::fs::write_json(
        &home.daemon_dir().join(TEST_ANALYST_STATE_FILE),
        &PersistedAnalyst {
            workspace_version: TEST_ANALYST_WORKSPACE_VERSION,
            group_id: String::new(),
            root: workdir.to_string_lossy().into_owned(),
            thread_id: "thread-old-identity".into(),
            provider_workspace_path: None,
            identity_fingerprint: test_identity("/tmp/codex-old"),
            materialized: true,
            updated_at: cccc_contracts::utc_now(),
        },
    )
    .expect("write state");

    assert_eq!(
        resumable_thread(&home, &workdir, &test_identity("/tmp/codex-new"))
            .expect("identity replacement"),
        (None, "analyst_configuration_started_new_session".into())
    );
}

#[test]
fn failed_voice_turns_preserve_diagnostics_and_partial_output_until_the_next_outcome() {
    let mut snapshot = AnalystSnapshot::default();
    snapshot.complete("failed", "partial answer", "Provider rejected the request");
    assert_eq!(snapshot.phase, "needs_attention");
    assert_eq!(snapshot.last_error, "Provider rejected the request");
    assert_eq!(snapshot.last_result, "partial answer");
    assert!(snapshot.reusable_for_call());
    snapshot.complete("failed", "", "Admission could not be confirmed");
    assert_eq!(snapshot.last_result, "");
    assert_eq!(snapshot.last_error, "Admission could not be confirmed");
    snapshot.complete("cancelled", "", "");
    assert_eq!(snapshot.phase, "ready");
    assert!(snapshot.last_error.is_empty());
    snapshot.complete("completed", "fresh result", "");
    assert_eq!(snapshot.last_result, "fresh result");
    assert!(snapshot.warning.is_empty());
}

#[test]
fn terminal_outcomes_do_not_revive_a_disconnected_or_invalidated_analyst() {
    for warning in ["analyst_disconnected", "analyst_event_gap"] {
        let mut snapshot = AnalystSnapshot {
            phase: "needs_attention".into(),
            warning: warning.into(),
            ..Default::default()
        };
        snapshot.complete("failed", "", "Admission was lost");
        assert!(!snapshot.reusable_for_call());
        assert_eq!(snapshot.warning, warning);
        assert_eq!(snapshot.last_error, "Admission was lost");
        snapshot.complete("cancelled", "", "");
        assert!(!snapshot.reusable_for_call());
        assert_eq!(snapshot.warning, warning);
    }
}
