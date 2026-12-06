use super::*;
use cccc_contracts::RuntimeMode;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const FIXTURE_ROOT: &str = "CCCC_TEST_LAUNCH_PATH_ROOT";

fn program(path: &Path, script: &str) {
    std::fs::write(path, script).expect("test executable");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
        .expect("executable permissions");
}

fn launch_report(home: &HomeLayout, group: &GroupDoc, cwd: &Path) -> String {
    let record = cwd.join("started");
    if record.exists() {
        std::fs::remove_file(&record).expect("remove previous launch report");
    }
    apply(home, group, "worker", "actor.start").expect("start isolated member");
    let deadline = Instant::now() + Duration::from_secs(5);
    let report = loop {
        if let Ok(report) = std::fs::read_to_string(&record)
            && report.ends_with('\n')
        {
            break Some(report);
        }
        if Instant::now() >= deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    apply(home, group, "worker", "actor.stop").expect("stop isolated member");
    report.expect("fixture started and recorded its environment")
}

#[test]
fn member_path_selects_pty_and_acp_programs_before_adding_cccc_to_child_path() {
    let Some(root) = std::env::var_os(FIXTURE_ROOT).map(PathBuf::from) else {
        let temp = tempfile::tempdir().expect("isolated launcher fixture");
        let output = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "ops::actor_runtime::path_selection_tests::member_path_selects_pty_and_acp_programs_before_adding_cccc_to_child_path",
            ])
            .env_clear()
            .env(FIXTURE_ROOT, temp.path())
            .env("PATH", "/usr/bin:/bin")
            .env("TERM", "dumb")
            .env("HOME", temp.path().join("provider"))
            .env("USERPROFILE", temp.path().join("provider"))
            .env("CCCC_HOME", temp.path().join("cccc"))
            .env("CODEX_HOME", temp.path().join("codex"))
            .env("CCCC_LAUNCHER_PATH", temp.path().join("launcher/cccc"))
            .output()
            .expect("isolated test process");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("running 1 test"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };

    let launcher = root.join("launcher");
    std::fs::create_dir(&launcher).expect("fake launcher directory");
    program(&launcher.join("cccc"), "#!/bin/sh\nexit 0\n");
    let home = HomeLayout::from_path(root.join("cccc")).expect("test home");
    home.initialize().expect("initialize home");
    let store = GroupStore::new(home.clone()).expect("group store");

    for (runtime, name) in [
        (ActorRuntime::Custom, "fixture-pty"),
        (ActorRuntime::Kimi, "kimi"),
    ] {
        let cwd = root.join(name);
        let bin = cwd.join("bin");
        std::fs::create_dir_all(&bin).expect("workspace PATH");
        let mut group = store.create(name, "").expect("test group");
        group = cccc_core::group_scope::attach(
            &store,
            &group.group_id,
            cccc_core::scope::detect(&cwd).expect("workspace scope"),
        )
        .expect("attach workspace");

        let mut actor = Actor::new("worker");
        actor.runtime = runtime;
        let ambient = std::env::var_os("PATH").unwrap_or_default();
        actor.env.insert(
            "PATH".into(),
            std::env::join_paths(
                std::iter::once(PathBuf::from("bin")).chain(std::env::split_paths(&ambient)),
            )
            .expect("fixture PATH")
            .to_string_lossy()
            .into_owned(),
        );
        program(&bin.join("cccc"), "#!/bin/sh\nexit 99\n");
        if runtime == ActorRuntime::Kimi {
            actor.runtime_mode = RuntimeMode::Acp;
            for directory in [&launcher, &bin] {
                let fixture = include_str!("../codex_voice_analyst/native_acp/v3_fixture.py");
                let (shebang, body) = fixture.split_once('\n').expect("fixture shebang");
                program(
                    &directory.join(name),
                    &format!(
                        "{shebang}\nimport os, shutil, sys\nfrom pathlib import Path\nPath('started').write_text('\\n'.join([sys.argv[0], shutil.which('cccc'), os.environ['PATH'], '']))\n{body}"
                    ),
                );
            }
        } else {
            actor.command = vec![name.into()];
            for directory in [&launcher, &bin] {
                program(
                    &directory.join(name),
                    "#!/bin/sh\nprintf '%s\\n' \"$0\" \"$(command -v cccc)\" \"$PATH\" > started\nexec /bin/sleep 60\n",
                );
            }
        }
        group.actors.push(actor);
        store.save(&group).expect("save member");
        for directory in [&bin, &launcher] {
            let report = launch_report(&home, &group, &cwd);
            let mut parts = report.lines();
            let launched = Path::new(parts.next().expect("selected program"));
            assert_eq!(launched, directory.join(name));
            let entry = Path::new(parts.next().expect("cccc command"));
            let path = parts.next().expect("child PATH");
            #[cfg(target_os = "linux")]
            {
                assert!(entry.starts_with(home.daemon_dir().join("path-entry")));
                assert_eq!(
                    std::fs::read_link(entry).expect("CCCC entry"),
                    launcher.join("cccc")
                );
                assert!(!std::env::split_paths(path).any(|item| item == launcher));
            }
            #[cfg(not(target_os = "linux"))]
            {
                assert_eq!(entry, launcher.join("cccc"));
                assert!(std::env::split_paths(path).any(|item| item == launcher));
            }
            if directory == &bin {
                std::fs::remove_file(bin.join(name)).expect("leave only the beside program");
            } else {
                #[cfg(target_os = "linux")]
                {
                    std::fs::remove_file(entry).expect("remove CCCC fixture link");
                    std::fs::write(entry, b"occupied entry").expect("block entry creation");
                    let record = cwd.join("started");
                    std::fs::remove_file(&record).expect("remove successful start report");
                    let attempt = apply(&home, &group, "worker", "actor.start");
                    if attempt.is_ok() {
                        apply(&home, &group, "worker", "actor.stop")
                            .expect("stop unexpected member");
                    }
                    let error = attempt.expect_err("a blocked CCCC entry must fail startup");
                    assert!(
                        error.message.contains("CCCC_HOME/daemon/path-entry"),
                        "{error:?}"
                    );
                    assert!(!actor_is_running(&group, &group.actors[0]));
                    assert!(!record.exists());
                    std::fs::remove_file(entry).expect("unblock the fixture link");
                }
            }
        }
        if runtime == ActorRuntime::Custom {
            group.actors[0].command = vec![format!("./{name}")];
            store.save(&group).expect("save explicit relative command");
            let attempt = apply(&home, &group, "worker", "actor.start");
            if attempt.is_ok() {
                apply(&home, &group, "worker", "actor.stop").expect("stop unexpected terminal");
            }
            let error = attempt.expect_err("an explicit missing file must not launch a PATH copy");
            let expected_path = cwd
                .canonicalize()
                .expect("fixture cwd")
                .join(format!("./{name}"));
            assert!(
                error
                    .message
                    .contains(expected_path.to_str().expect("program path")),
                "{error:?}"
            );
        }
    }
}
