use super::windows::{runs_cmd_in_prefixed_directory, wrap_resolved_command};
use super::{
    normalize_pty_launch_path, prepare_pty_command_for, resolve_executable, resolve_in_environment,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[test]
fn windows_resolution_skips_extensionless_shim_and_follows_pathext_order() {
    let temp = tempfile::tempdir().expect("tempdir");
    fs::write(temp.path().join("claude"), "#!/bin/sh").expect("shim");
    fs::write(temp.path().join("claude.cmd"), "@echo off").expect("cmd shim");
    fs::write(temp.path().join("claude.exe"), "binary").expect("exe shim");

    assert_eq!(
        resolve_executable(
            "claude",
            Some(&temp.path().display().to_string()),
            true,
            Some(".CMD;.EXE"),
            None,
        ),
        Some(temp.path().join("claude.cmd"))
    );
    fs::remove_file(temp.path().join("claude.cmd")).expect("remove cmd");
    assert_eq!(
        resolve_executable(
            "claude",
            Some(&temp.path().display().to_string()),
            true,
            Some(".CMD;.EXE"),
            None,
        ),
        Some(temp.path().join("claude.exe"))
    );
}

#[test]
fn windows_resolution_does_not_restore_extensions_excluded_by_pathext() {
    let temp = tempfile::tempdir().expect("tempdir");
    fs::write(temp.path().join("tool.exe"), "binary").expect("exe");

    assert_eq!(
        resolve_executable(
            "tool",
            Some(&temp.path().display().to_string()),
            true,
            Some(".CMD"),
            None,
        ),
        None
    );
}

#[cfg(target_os = "linux")]
#[test]
fn installation_lookup_accepts_the_qoder_alias_for_a_bare_command() {
    use cccc_contracts::ActorRuntime;
    use std::os::unix::fs::PermissionsExt;

    let install = tempfile::tempdir().expect("installation");
    let alias = install.path().join("qodercli");
    fs::write(&alias, "#!/bin/sh").expect("Qoder alias");
    fs::set_permissions(&alias, fs::Permissions::from_mode(0o700)).expect("executable alias");
    assert_eq!(
        super::resolve_launch_executable_in_directory(ActorRuntime::Qoder, "qoder", install.path()),
        Some(alias)
    );
    assert!(
        super::resolve_launch_executable_in_directory(
            ActorRuntime::Qoder,
            "./qodercli",
            install.path(),
        )
        .is_none()
    );
}

#[test]
fn launch_lookup_uses_relative_windows_path_and_pathext_from_the_member() {
    let temp = tempfile::tempdir().expect("tempdir");
    let workspace = temp.path().join("workspace");
    let bin = workspace.join("bin");
    fs::create_dir_all(&bin).expect("member PATH directory");
    fs::write(bin.join("actor.exe"), "wrong extension").expect("exe fixture");
    fs::write(bin.join("actor.cmd"), "@echo off").expect("cmd fixture");
    fs::write(temp.path().join("actor.exe"), "wrong directory").expect("host executable");
    let mut env = BTreeMap::from([
        ("PATH".into(), temp.path().display().to_string()),
        ("Path".into(), "bin".into()),
        ("PATHEXT".into(), ".EXE".into()),
        ("pathext".into(), ".CMD".into()),
    ]);

    assert_eq!(
        resolve_in_environment("actor", &env, true, Some(&workspace)),
        Some(bin.join("actor.cmd"))
    );
    env.insert("Path".into(), "../workspace/bin".into());
    let absolute_bin = bin.canonicalize().expect("absolute installation path");
    assert_eq!(
        resolve_in_environment("actor", &env, true, Some(&workspace)),
        Some(crate::compatible_path(&absolute_bin).join("actor.cmd"))
    );
}

#[test]
fn windows_launch_env_case_and_empty_overrides() {
    let mut env = BTreeMap::from([
        ("Path".into(), "host".into()),
        ("USERPROFILE".into(), "home".into()),
    ]);
    super::extend_launch_env(
        &mut env,
        BTreeMap::from([
            ("PATH".into(), "member".into()),
            ("userprofile".into(), String::new()),
        ]),
    );
    assert_eq!(super::launch_env_value(&env, "PATH"), Some("member"));
    assert_eq!(
        super::launch_env_value(&env, "USERPROFILE"),
        Some(if cfg!(windows) { "" } else { "home" })
    );
    assert_eq!(env.contains_key("Path"), !cfg!(windows));
}

#[test]
fn pty_path_normalization_keeps_the_effective_windows_override() {
    let unrelated = BTreeMap::from([("COMSPEC".into(), "member-shell".into())]);
    for (upper, mixed, effective) in [
        (None, None, None),
        (Some("member-bin"), None, Some("member-bin")),
        (None, Some("member-bin"), Some("member-bin")),
        (Some("other-bin"), Some("member-bin"), Some("member-bin")),
        (Some("other-bin"), Some(""), Some("")),
    ] {
        let mut env = unrelated.clone();
        if let Some(path) = upper {
            env.insert("PATH".into(), path.into());
        }
        if let Some(path) = mixed {
            env.insert("Path".into(), path.into());
        }

        let original = env.clone();
        normalize_pty_launch_path(&mut env, false);
        assert_eq!(env, original, "case-sensitive environment");

        normalize_pty_launch_path(&mut env, true);
        assert_eq!(
            env.remove("PATH").as_deref(),
            effective,
            "{upper:?} {mixed:?}"
        );
        assert_eq!(env, unrelated);
    }
}

#[test]
fn windows_batch_shims_are_routed_through_command_processor() {
    assert_eq!(
        wrap_resolved_command(
            &["claude".into(), "--version".into()],
            Path::new(r"C:\Program Files\npm\claude.cmd"),
            true,
            Some(r"C:\Windows\System32\cmd.exe")
        ),
        [
            r"C:\Windows\System32\cmd.exe",
            "/D",
            "/S",
            "/C",
            "call",
            r"C:\Program Files\npm\claude.cmd",
            "--version",
        ]
    );
}

#[test]
fn windows_refuses_cmd_only_in_a_directory_that_keeps_a_prefix() {
    let cmd = r"C:\Windows\System32\cmd.exe";
    let shim = wrap_resolved_command(
        &["claude".into()],
        Path::new(r"C:\npm\claude.cmd"),
        true,
        Some(cmd),
    );
    let prefixed = [
        r"\\?\UNC\wsl.localhost\Ubuntu\home\demo",
        r"\\server\share\demo",
        r"\\?\C:\work\aux",
    ];
    for command in [vec![cmd.to_owned(), "/k".into()], vec!["CMD".into()], shim] {
        for cwd in prefixed {
            assert!(
                runs_cmd_in_prefixed_directory(&command, Path::new(cwd), true),
                "{command:?} in {cwd}"
            );
            assert!(!runs_cmd_in_prefixed_directory(
                &command,
                Path::new(cwd),
                false
            ));
        }
        assert!(!runs_cmd_in_prefixed_directory(
            &command,
            Path::new(r"C:\work\demo"),
            true
        ));
    }
    let other = [r"C:\tools\codex.exe".to_owned()];
    for cwd in prefixed {
        assert!(!runs_cmd_in_prefixed_directory(
            &other,
            Path::new(cwd),
            true
        ));
    }
}

#[test]
fn windows_batch_arguments_are_escaped_after_call_prefix() {
    assert_eq!(
        wrap_resolved_command(
            &[
                "tool".into(),
                "two words".into(),
                "left&right".into(),
                "%PATH%".into(),
                String::new(),
            ],
            Path::new(r"C:\Program Files\tools\tool.bat"),
            true,
            None,
        ),
        [
            "cmd.exe",
            "/D",
            "/S",
            "/C",
            "call",
            r"C:\Program Files\tools\tool.bat",
            "two words",
            "left^&right",
            "%%PATH%%",
            "",
        ]
    );
}

#[test]
fn windows_batch_program_path_is_escaped_before_cmd_parses_it() {
    assert_eq!(
        wrap_resolved_command(
            &["tool".into(), "--version".into()],
            Path::new(r"C:\tools&more\actor.cmd"),
            true,
            None,
        ),
        [
            "cmd.exe",
            "/D",
            "/S",
            "/C",
            "call",
            r"C:\tools^&more\actor.cmd",
            "--version",
        ]
    );
}

#[test]
fn windows_actor_environment_keys_are_case_insensitive() {
    let temp = tempfile::tempdir().expect("tempdir");
    let inherited = temp.path().join("inherited");
    let custom = temp.path().join("custom");
    fs::create_dir_all(&inherited).expect("inherited directory");
    fs::create_dir_all(&custom).expect("custom directory");
    fs::write(inherited.join("actor.exe"), "wrong executable").expect("inherited actor");
    fs::write(custom.join("actor.cmd"), "@echo off").expect("custom actor");

    let command = prepare_pty_command_for(
        &["actor".into(), "--version".into()],
        &BTreeMap::from([
            ("PATH".into(), inherited.display().to_string()),
            ("Path".into(), custom.display().to_string()),
            ("PATHEXT".into(), ".EXE".into()),
            ("pathext".into(), ".CMD".into()),
            ("COMSPEC".into(), r"C:\wrong\cmd.exe".into()),
            ("ComSpec".into(), r"C:\Windows\System32\cmd.exe".into()),
        ]),
        true,
    );

    assert_eq!(
        command,
        [
            r"C:\Windows\System32\cmd.exe".to_owned(),
            "/D".into(),
            "/S".into(),
            "/C".into(),
            "call".into(),
            custom.join("actor.cmd").display().to_string(),
            "--version".into(),
        ]
    );
}

#[test]
fn windows_native_stdio_resolution_preserves_acp_arguments_and_prefers_pathext_shims() {
    for runtime in ["copilot", "devin", "cursor-agent"] {
        let temp = tempfile::tempdir().expect("shim directory");
        fs::write(temp.path().join(runtime), "shell shim").expect("extensionless shim");
        fs::write(temp.path().join(format!("{runtime}.cmd")), "@echo off").expect("npm shim");
        let args = vec![
            runtime.to_owned(),
            "--acp".into(),
            "--additional-mcp-config".into(),
            r#"{"mcpServers":{"cccc":{"args":["two words","literal%value&data"]}}}"#.into(),
        ];
        let env = BTreeMap::from([
            ("Path".into(), temp.path().display().to_string()),
            ("pathext".into(), ".CMD;.EXE".into()),
        ]);
        let resolved = super::resolve_command_executable_for(&args, &env, true);
        assert_eq!(
            resolved[0],
            temp.path()
                .join(format!("{runtime}.cmd"))
                .display()
                .to_string()
        );
        assert_eq!(
            &resolved[1..],
            &args[1..],
            "std::Command owns batch argument quoting"
        );
    }
}
