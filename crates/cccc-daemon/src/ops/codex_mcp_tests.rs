use super::launcher::{configure_actor_path, resolve_on_path, valid_public_launcher};
use super::overrides::{append_global_user_mcp_overrides, append_mcp_overrides};
use cccc_core::HomeLayout;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

fn assert_only_cccc_required(overrides: &[String]) {
    let startup = overrides
        .windows(2)
        .filter(|pair| {
            pair[1].contains(".required=") || pair[1].starts_with("mcp_optional_startup_grace_ms=")
        })
        .map(|pair| (pair[0].as_str(), pair[1].as_str()))
        .collect::<Vec<_>>();
    assert_eq!(startup, [("-c", "mcp_servers.cccc.required=true")]);
}

#[test]
fn actor_mcp_overrides_are_scoped_and_precede_app_server() {
    let mut command = vec![
        "codex".into(),
        "-m".into(),
        "glm-test".into(),
        "app-server".into(),
        "--listen".into(),
        "ws://127.0.0.1:0".into(),
    ];
    append_mcp_overrides(
        &mut command,
        Path::new("/tmp/cccc home"),
        Path::new("/tmp/cccc bin/cccc"),
        "g_test",
        "backend",
    );

    let app_server = command
        .iter()
        .position(|item| item == "app-server")
        .expect("app-server");
    let overrides = &command[..app_server];
    assert_only_cccc_required(overrides);
    assert!(overrides.contains(&"mcp_servers.cccc.command=\"/tmp/cccc bin/cccc\"".into()));
    assert!(overrides.contains(&"mcp_servers.cccc.args=[\"mcp\"]".into()));
    assert!(overrides.contains(&"mcp_servers.cccc.env.CCCC_HOME=\"/tmp/cccc home\"".into()));
    assert!(overrides.contains(&"mcp_servers.cccc.env.CCCC_GROUP_ID=\"g_test\"".into()));
    assert!(overrides.contains(&"mcp_servers.cccc.env.CCCC_ACTOR_ID=\"backend\"".into()));
    assert_eq!(
        &command[app_server..],
        ["app-server", "--listen", "ws://127.0.0.1:0"]
    );
    assert!(!command.iter().any(|item| item.starts_with("hooks.")));
}

#[test]
fn actor_mcp_overrides_stay_before_a_prompt_tail() {
    let mut command = vec![
        "codex".into(),
        "--search".into(),
        "--".into(),
        "prompt".into(),
    ];
    append_mcp_overrides(
        &mut command,
        Path::new("/tmp/home"),
        Path::new("/tmp/cccc"),
        "g_test",
        "peer",
    );

    let separator = command
        .iter()
        .position(|item| item == "--")
        .expect("separator");
    assert_eq!(&command[separator..], ["--", "prompt"]);
    assert!(
        command[..separator]
            .iter()
            .any(|item| item.starts_with("mcp_servers.cccc.command="))
    );
}

#[test]
fn global_voice_mcp_has_user_authority_without_an_implicit_group() {
    let mut command = vec![
        "codex".into(),
        "-c".into(),
        "model=\"gpt-test\"".into(),
        "app-server".into(),
    ];
    append_global_user_mcp_overrides(
        &mut command,
        Path::new("/tmp/cccc home"),
        Path::new("/tmp/cccc bin/cccc"),
    );

    let app_server = command
        .iter()
        .position(|item| item == "app-server")
        .expect("app-server");
    let overrides = &command[..app_server];
    assert_only_cccc_required(overrides);
    assert!(overrides.contains(&"mcp_servers.cccc.env.CCCC_GROUP_ID=\"\"".into()));
    assert!(overrides.contains(&"mcp_servers.cccc.env.CCCC_ACTOR_ID=\"user\"".into()));
    assert!(overrides.contains(&"mcp_servers.cccc.env.CCCC_MCP_TOOL_PROFILE=\"full\"".into()));
    assert!(command[app_server + 1..].is_empty());
}

#[test]
fn public_launcher_override_requires_an_absolute_cccc_file() {
    let temp = tempfile::tempdir().expect("tempdir");
    let launcher = temp
        .path()
        .join(if cfg!(windows) { "cccc.exe" } else { "cccc" });
    let private = temp.path().join(if cfg!(windows) {
        "cccc-rust.exe"
    } else {
        "cccc-rust"
    });
    fs::write(&launcher, b"launcher").expect("write launcher");
    fs::write(&private, b"private").expect("write private");

    assert!(valid_public_launcher(&launcher));
    assert!(!valid_public_launcher(&private));
    assert!(!valid_public_launcher(Path::new("cccc")));
}

#[test]
#[cfg(not(target_os = "linux"))]
fn prepends_binary_directory_without_duplicate() {
    let temp = tempfile::tempdir().expect("install");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("CCCC home");
    let installation = temp.path().join("install");
    let paths = std::env::join_paths([Path::new("member"), &installation]).expect("original PATH");
    let mut env = BTreeMap::from([("PATH".into(), paths.into_string().expect("UTF-8 PATH"))]);
    configure_actor_path(&home, &mut env, &installation.join("cccc"), true).expect("prepare PATH");
    let paths = std::env::split_paths(env.get("PATH").expect("path")).collect::<Vec<_>>();
    assert_eq!(paths, [installation, Path::new("member").to_owned()]);
}

#[test]
fn an_owner_without_a_controller_path_only_adds_the_cccc_entry() {
    let dir = tempfile::tempdir().expect("CCCC installation directory");
    let home = HomeLayout::from_path(dir.path().join("home")).expect("CCCC home");
    let executable = dir.path().join("cccc");
    let mut env = BTreeMap::new();
    configure_actor_path(&home, &mut env, &executable, false).expect("prepare PATH");
    let paths = std::env::split_paths(&env["PATH"]).collect::<Vec<_>>();
    assert_eq!(paths.len(), 1);
    #[cfg(target_os = "linux")]
    assert_eq!(
        fs::read_link(paths[0].join("cccc")).expect("entry"),
        executable
    );
    #[cfg(not(target_os = "linux"))]
    assert_eq!(paths[0], dir.path());
}

#[test]
#[cfg(target_os = "linux")]
fn linux_path_entry_retains_the_member_path_and_the_launcher_it_was_created_for() {
    use std::os::unix::fs::MetadataExt;

    let temp = tempfile::tempdir().expect("fixture directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("CCCC home");
    let first_install = temp.path().join("first");
    let second_install = temp.path().join("second");
    for installation in [&first_install, &second_install] {
        fs::create_dir(installation).expect("installation directory");
        fs::write(installation.join("cccc"), b"old executable").expect("binary");
    }
    let first = first_install.join("cccc");
    let second = second_install.join("cccc");
    let member_path = [
        Path::new("project/bin"),
        &first_install,
        Path::new("/usr/bin"),
    ];
    let original = std::env::join_paths(member_path).expect("original PATH");
    let mut env = BTreeMap::from([("PATH".into(), original.into_string().expect("UTF-8 PATH"))]);
    configure_actor_path(&home, &mut env, &first, true).expect("prepare PATH");

    let paths = std::env::split_paths(&env["PATH"]).collect::<Vec<_>>();
    let entry = &paths[0];
    assert_eq!(&paths[1..], member_path);
    assert_eq!(
        entry.parent(),
        Some(home.daemon_dir().join("path-entry").as_path())
    );
    let files = fs::read_dir(entry)
        .expect("read entry directory")
        .map(|item| item.expect("entry").file_name())
        .collect::<Vec<_>>();
    assert_eq!(files, ["cccc"]);
    let link = entry.join("cccc");
    assert_eq!(fs::read_link(&link).expect("entry target"), first);
    let inode = fs::symlink_metadata(&link).expect("link metadata").ino();
    let expected_env = env.clone();
    configure_actor_path(&home, &mut env, &first, true).expect("reuse entry");
    assert_eq!(env, expected_env);
    assert_eq!(
        fs::symlink_metadata(&link).expect("reused link").ino(),
        inode
    );

    let replacement = first_install.join("updated");
    fs::write(&replacement, b"new executable").expect("new binary");
    fs::rename(replacement, &first).expect("replace installation");
    assert_eq!(
        fs::read(&link).expect("follow updated installation"),
        b"new executable"
    );

    configure_actor_path(&home, &mut env, &second, true).expect("second installation entry");
    let mut paths = std::env::split_paths(&env["PATH"]);
    let second_entry = paths.next().expect("second entry");
    assert_ne!(&second_entry, entry);
    assert_eq!(
        fs::read_link(second_entry.join("cccc")).expect("second target"),
        second
    );
    assert_eq!(fs::read_link(&link).expect("retained first target"), first);
}

#[test]
#[cfg(target_os = "linux")]
fn linux_path_entry_refuses_to_replace_an_occupied_entry() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().expect("fixture directory");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("CCCC home");
    let executable = temp.path().join("cccc");
    let original = BTreeMap::from([("PATH".into(), "/usr/bin".into())]);
    let mut env = original.clone();
    configure_actor_path(&home, &mut env, &executable, true).expect("prepare PATH");
    let link = std::env::split_paths(&env["PATH"])
        .next()
        .expect("entry directory")
        .join("cccc");
    let assert_collision = || {
        let mut env = original.clone();
        let error =
            configure_actor_path(&home, &mut env, &executable, true).expect_err("refuse collision");
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert!(error.to_string().contains("CCCC_HOME/daemon/path-entry"));
        assert_eq!(env, original);
    };

    let other = temp.path().join("other-launcher");
    fs::write(&other, b"other executable").expect("other launcher");
    fs::remove_file(&link).expect("remove selected link");
    symlink(&other, &link).expect("create a link to the other launcher");
    assert_collision();
    assert_eq!(fs::read_link(&link).expect("retain other target"), other);

    fs::remove_file(&link).expect("remove link to the other launcher");
    fs::write(&link, b"unexpected file").expect("occupy entry path");
    assert_collision();
    assert_eq!(
        fs::read(&link).expect("retain existing file"),
        b"unexpected file"
    );
}

#[test]
fn resolves_relative_path_entries_against_the_daemon_cwd() {
    let temp = tempfile::tempdir().expect("tempdir");
    let bin = temp.path().join("bin");
    fs::create_dir(&bin).expect("bin");
    let executable = bin.join(if cfg!(windows) { "cccc.exe" } else { "cccc" });
    fs::write(&executable, b"launcher").expect("write launcher");
    let paths = std::env::join_paths([Path::new("bin")]).expect("relative PATH");

    assert_eq!(
        resolve_on_path(&paths, Some(temp.path())).as_deref(),
        Some(executable.as_path())
    );
}

#[test]
fn resolves_absolute_path_entries_without_a_daemon_cwd() {
    let temp = tempfile::tempdir().expect("tempdir");
    let executable = temp
        .path()
        .join(if cfg!(windows) { "cccc.exe" } else { "cccc" });
    fs::write(&executable, b"launcher").expect("write launcher");
    let paths = std::env::join_paths([temp.path()]).expect("absolute PATH");

    assert_eq!(
        resolve_on_path(&paths, None).as_deref(),
        Some(executable.as_path())
    );
}
