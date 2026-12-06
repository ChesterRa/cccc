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
        let report = "printf '%s\\n' \"$(command -v cccc)\" > started";
        if runtime == ActorRuntime::Kimi {
            actor.runtime_mode = RuntimeMode::Acp;
            for directory in [&launcher, &bin] {
                let fixture = include_str!("../codex_voice_analyst/native_acp/v3_fixture.py");
                let (shebang, body) = fixture.split_once('\n').expect("fixture shebang");
                let selected = directory == &bin;
                program(
                    &directory.join(name),
                    &format!(
                        "{shebang}\nimport shutil\nfrom pathlib import Path\nPath('started').write_text(str({selected}) + '\\n' + shutil.which('cccc'))\n{body}",
                        selected = if selected { "True" } else { "False" },
                    ),
                );
            }
        } else {
            actor.command = vec![name.into()];
            program(
                &bin.join(name),
                &format!("#!/bin/sh\n{report}\nexec /bin/sleep 60\n"),
            );
            program(
                &launcher.join(name),
                "#!/bin/sh\nprintf incorrect > started\nexec /bin/sleep 60\n",
            );
        }
        group.actors.push(actor);
        store.save(&group).expect("save member");
        apply(&home, &group, "worker", "actor.start").expect("start isolated member");
        let deadline = Instant::now() + Duration::from_secs(5);
        let launched = loop {
            if let Ok(report) = std::fs::read_to_string(cwd.join("started"))
                && !report.is_empty()
            {
                break Some(report);
            }
            if Instant::now() >= deadline {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        apply(&home, &group, "worker", "actor.stop").expect("stop isolated member");
        let expected = launcher.join("cccc");
        let launched = launched.expect("fixture started and recorded its environment");
        let expected = expected.to_string_lossy();
        if runtime == ActorRuntime::Kimi {
            assert_eq!(launched, format!("True\n{expected}"));
        } else {
            assert_eq!(launched.trim(), expected);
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
