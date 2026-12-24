//! Also run on Windows: there the evidence rests on how portable-pty fails.

#[test]
fn a_command_the_system_cannot_create_never_started() {
    let _guard = crate::test_support::test_guard();
    let temp = tempfile::tempdir().expect("tempdir");
    let error = super::start(crate::LaunchSpec {
        group_id: "g_never_started".into(),
        actor_id: "peer1".into(),
        runner: cccc_contracts::RunnerKind::Pty,
        command: vec![
            temp.path()
                .join("no-such-program.exe")
                .to_string_lossy()
                .into_owned(),
        ],
        cwd: temp.path().into(),
        env: std::collections::BTreeMap::new(),
        cols: 80,
        rows: 24,
    })
    .expect_err("nothing to run");
    let crate::RuntimeError::Io(error) = error else {
        panic!("unexpected {error:?}");
    };
    assert!(
        error
            .get_ref()
            .is_some_and(|cause| cause.is::<crate::ProcessNotStarted>()),
        "{error:?}"
    );
}

#[test]
fn a_background_command_the_system_cannot_create_never_started() {
    let _guard = crate::test_support::test_guard();
    let temp = tempfile::tempdir().expect("tempdir");
    let mut command = crate::background_command(temp.path().join("no-such-program.exe"));
    let error = crate::OwnedProcessTree::spawn_with_start_evidence(&mut command)
        .expect_err("nothing to run");
    assert!(error.program_not_started(), "{error:?}");
    // Callers still read the system's own error.
    assert!(error.into_io_error().raw_os_error().is_some());
}
