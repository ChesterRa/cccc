// Included by the crate-level integration test harness.
#[path = "terminal_selection.rs"]
mod terminal_selection;

use fs2::FileExt;
use std::fs::OpenOptions;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

#[cfg(unix)]
#[test]
fn long_unix_socket_path_reports_the_short_home_alias_workaround() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path().join("x".repeat(120));
    let output = Command::new(env!("CARGO_BIN_EXE_cccc"))
        .args(["daemon", "start"])
        .env("CCCC_HOME", &home)
        .env("CCCC_DAEMON_TRANSPORT", "unix")
        .output()
        .expect("start daemon with long home");
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains(home.join("daemon/ccccd.sock").to_string_lossy().as_ref()),
        "{error}"
    );
    assert!(
        error.contains("Set CCCC_HOME") && error.contains("symlink"),
        "{error}"
    );
}

#[test]
fn installed_cli_starts_daemon_without_a_sibling_daemon_binary() {
    let temp = tempfile::tempdir().expect("tempdir");
    let bin_dir = temp.path().join("bin");
    std::fs::create_dir(&bin_dir).expect("create bin dir");

    let installed = bin_dir.join(executable_name("cccc"));
    std::fs::copy(env!("CARGO_BIN_EXE_cccc"), &installed).expect("copy cccc");

    // A decoy catches regressions to the old sibling `ccccd start` contract.
    let decoy = bin_dir.join(executable_name("ccccd"));
    std::fs::copy(env!("CARGO_BIN_EXE_cccc"), decoy).expect("copy decoy ccccd");

    let home = temp.path().join("home");
    let start = run(&installed, &home, &["daemon", "start"]);
    if !start.status.success() {
        panic!("daemon start failed: {}", detail(&start));
    }

    let status = run(&installed, &home, &["daemon", "status"]);
    let stop = run(&installed, &home, &["daemon", "stop"]);
    wait_for_daemon_exit(&home);

    assert!(
        status.status.success(),
        "daemon status failed: {}",
        detail(&status)
    );
    assert!(
        stop.status.success(),
        "daemon stop failed: {}",
        detail(&stop)
    );
    assert_daemon_lock_released(&home);
}

#[test]
fn daemon_stop_waits_for_the_combined_web_process_to_exit() {
    let temp = tempfile::tempdir().expect("tempdir");
    let installed = temp.path().join(executable_name("cccc"));
    std::fs::copy(env!("CARGO_BIN_EXE_cccc"), &installed).expect("copy cccc");
    let home = temp.path().join("home");
    let mut web = Command::new(&installed)
        .args(["--host", "127.0.0.1", "--port", "0"])
        .env("CCCC_HOME", &home)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start combined CCCC");

    wait_for_combined_web_start(&home, &mut web);
    let stop = run(&installed, &home, &["daemon", "stop"]);
    if !stop.status.success() {
        // Recover the combined process output so CI failures show which
        // shutdown stage hung instead of only the CLI timeout.
        let _ = web.kill();
        let output = web
            .wait_with_output()
            .expect("collect combined CCCC output");
        panic!(
            "daemon stop failed: {} combined CCCC output: {}",
            detail(&stop),
            detail(&output)
        );
    }
    assert!(
        web.try_wait().expect("combined CCCC status").is_some(),
        "daemon stop returned before the combined Web process exited"
    );
    let output = web
        .wait_with_output()
        .expect("collect combined CCCC output");
    assert!(
        output.status.success(),
        "combined CCCC failed: {}",
        detail(&output)
    );
    assert_daemon_lock_released(&home);
    assert_web_lock_released(&home);
}

#[test]
fn combined_web_bind_failure_stops_its_owned_daemon() {
    let temp = tempfile::tempdir().expect("tempdir");
    let installed = temp.path().join(executable_name("cccc"));
    std::fs::copy(env!("CARGO_BIN_EXE_cccc"), &installed).expect("copy cccc");
    let home = temp.path().join("home");
    let occupied = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("occupy Web port");
    let port = occupied.local_addr().expect("occupied address").port();

    let output = run(
        &installed,
        &home,
        &["--host", "127.0.0.1", "--port", &port.to_string()],
    );

    assert!(
        !output.status.success()
            && String::from_utf8_lossy(&output.stderr)
                .contains(&format!("Web port {port} on 127.0.0.1 is already in use")),
        "expected combined CCCC to report the occupied Web port: {}",
        detail(&output)
    );
    wait_for_daemon_exit(&home);
    assert_daemon_lock_released(&home);
    assert_web_lock_released(&home);
}

fn assert_daemon_lock_released(home: &Path) {
    let lock_path = home.join("daemon").join("ccccd.lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .expect("open daemon lock");
    lock.try_lock_exclusive().unwrap_or_else(|error| {
        panic!(
            "daemon stop returned before releasing {}: {error}",
            lock_path.display()
        )
    });
    FileExt::unlock(&lock).expect("release daemon lock probe");
}

fn assert_web_lock_released(home: &Path) {
    let lock_path = home.join("daemon").join("cccc-web.lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .expect("open Web lock");
    lock.try_lock_exclusive().unwrap_or_else(|error| {
        panic!(
            "daemon stop returned before releasing {}: {error}",
            lock_path.display()
        )
    });
    FileExt::unlock(&lock).expect("release Web lock probe");
}

fn executable_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_owned()
    }
}

fn run(executable: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(executable)
        .args(args)
        .env("CCCC_HOME", home)
        .output()
        .expect("run installed cccc")
}

fn wait_for_daemon_exit(home: &Path) {
    let address = home.join("daemon").join("ccccd.addr.json");
    let deadline = Instant::now() + Duration::from_secs(10);
    while address.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        !address.exists(),
        "daemon did not remove {}",
        address.display()
    );
}

fn wait_for_combined_web_start(home: &Path, web: &mut std::process::Child) {
    let runtime_path = home.join("daemon").join("web_runtime.json");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(web_status) = web.try_wait().expect("combined CCCC status") {
            panic!("combined CCCC exited before Web startup: {web_status}");
        }
        // Daemon IPC becomes available before its combined Web owner has
        // finished startup. Test shutdown of a listening Web, not that race.
        if let Ok(bytes) = std::fs::read(&runtime_path)
            && let Ok(runtime) = serde_json::from_slice::<serde_json::Value>(&bytes)
            && runtime["pid"].as_u64() == Some(u64::from(web.id()))
            && let Some(port) = runtime["port"]
                .as_u64()
                .and_then(|port| u16::try_from(port).ok())
            && std::net::TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
                Duration::from_millis(100),
            )
            .is_ok()
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "combined CCCC Web did not start within 30 seconds"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn detail(output: &Output) -> String {
    format!(
        "status={} stdout={} stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    )
}

#[cfg(target_os = "linux")]
mod kept_deepseek {
    use super::{Command, Duration, Instant, Path, detail, run, wait_for_daemon_exit};
    use cccc_client::DaemonClient;
    use cccc_contracts::DaemonRequest;
    use cccc_core::HomeLayout;
    use cccc_runtime::{
        DEEPSEEK_PACKAGE, DEEPSEEK_RELEASE_VERSION, canonical_deepseek_runtime_manifest,
        deepseek_home,
    };
    use nix::{
        sys::signal::{Signal, kill},
        unistd::Pid,
    };
    use serde_json::{Value, json};
    use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

    const CLI: &str = env!("CARGO_BIN_EXE_cccc");
    const ACTOR: &str = "fake-deepseek";
    const ACP_PROVIDER: &str = r#"#!/bin/sh
set -eu
printf '%s\n' "$$" > fixture-provider-pid
while IFS= read -r line; do
    case "$line" in
        *'"method":"initialize"'*)
            printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"fake"}}}' ;;
        *'"method":"session/new"'*)
            printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fixture-session"}}' ;;
        *'"method":"session/prompt"'*)
            request_id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
            [ -n "$request_id" ]
            printf '%s\n' "$request_id" >> fixture-prompts
            remaining=1200
            until [ -e fixture-release ]; do
                [ "$remaining" -gt 0 ] || exit 1
                remaining=$((remaining - 1))
                sleep 0.025
            done
            printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$request_id" ;;
        *) exit 2 ;;
    esac
done
"#;

    #[tokio::test]
    async fn a_kept_deepseek_turn_stays_working_across_a_failed_start_and_a_restart() {
        let temp = tempfile::tempdir().expect("isolated fixture");
        let home = temp.path().join("cccc");
        let workspace = temp.path().join("work");
        fs::create_dir(&workspace).expect("workspace");
        let mut cleanup = StopOnDrop {
            home: &home,
            release: workspace.join("fixture-release"),
            kept: false,
        };
        let client = DaemonClient::new(HomeLayout::from_path(&home).expect("home"))
            .with_timeout(Duration::from_secs(3));
        daemon(&home, &["start"]);
        let initial = call(&client, "ping", json!({})).await;
        let (group, event_id) = start_fake_turn(&client, &home, &workspace).await;
        let active = wait_for_state(&client, &group, "working").await;
        let turn_id = active["effective_active_task_id"]
            .as_str()
            .expect("active turn ID");
        let started_at = active["effective_working_updated_at"]
            .as_str()
            .expect("active turn time");

        cleanup.kept = true;
        let stopped = daemon(&home, &["stop", "--keep-agents"]);
        let stopped: Value = serde_json::from_slice(&stopped.stdout).expect("stop receipt");
        let retained = &stopped["receipt"]["retained"];
        assert_eq!(
            retained.as_array().expect("retained actors").len(),
            1,
            "{stopped}"
        );
        assert_eq!(retained[0]["actor_id"], ACTOR, "{stopped}");
        wait_for_daemon_exit(&home);

        // A start that fails, here because another program has the Web port, is no
        // request to stop the turn that was kept.
        let occupied = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("occupy Web port");
        let port = occupied.local_addr().expect("occupied address").port();
        let failed = run(
            Path::new(CLI),
            &home,
            &[
                "--headless",
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
            ],
        );
        let said = detail(&failed);
        assert!(
            !failed.status.success()
                && said.contains(&format!("Web port {port} on 127.0.0.1 is already in use"))
                && said.contains("CCCC stopped: kept 1 agent running"),
            "{said}"
        );
        wait_for_daemon_exit(&home);

        daemon(&home, &["start"]);
        let restarted = call(&client, "ping", json!({})).await;
        assert_ne!(restarted["pid"], initial["pid"]);
        assert_eq!(&restarted["retained_agents"], retained);
        let after_restart = actor(&client, &group).await;
        assert_eq!(
            after_restart["effective_working_state"], "working",
            "{after_restart}"
        );
        assert_eq!(after_restart["effective_active_task_id"], turn_id);
        assert_eq!(after_restart["effective_working_updated_at"], started_at);

        let journal = home
            .join("groups")
            .join(&group)
            .join("state/headless/events.jsonl");
        let turns = || {
            fs::read_to_string(&journal)
                .expect("headless journal")
                .split_inclusive('\n')
                .filter(|line| line.ends_with('\n'))
                .map(|line| serde_json::from_str::<Value>(line).expect("headless event"))
                .filter(|event| {
                    event["data"]["event_id"] == event_id
                        && event["type"]
                            .as_str()
                            .is_some_and(|kind| kind.starts_with("headless.turn."))
                })
                .collect::<Vec<Value>>()
        };
        // Writing the prompt shows work. Only the response will confirm admission.
        assert!(turns().is_empty());
        let released_at = cccc_contracts::utc_now();
        fs::write(&cleanup.release, b"").expect("release the active prompt");
        let idle = wait_for_state(&client, &group, "idle").await;
        assert!(idle["effective_active_task_id"].is_null());
        // The managed session publishes idle just before appending the completion.
        let deadline = Instant::now() + Duration::from_secs(5);
        let recorded = loop {
            let rows = turns();
            if rows.len() >= 2 {
                break rows;
            }
            assert!(Instant::now() < deadline, "missing turn record: {rows:?}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        };
        assert_eq!(recorded.len(), 2, "{recorded:?}");
        assert_eq!(recorded[0]["type"], "headless.turn.started");
        assert_eq!(recorded[0]["data"]["turn_id"], turn_id);
        let admitted_at = recorded[0]["ts"].as_str().expect("admission time");
        assert!(started_at <= released_at.as_str() && released_at.as_str() <= admitted_at);
        assert_eq!(recorded[1]["type"], "headless.turn.completed");
        assert_eq!(recorded[1]["data"]["turn_id"], turn_id);
        let idle_at = idle["effective_working_updated_at"]
            .as_str()
            .expect("idle time");
        let completed_at = recorded[1]["ts"].as_str().expect("completion time");
        assert!(admitted_at <= idle_at && idle_at <= completed_at);
        let prompts =
            fs::read_to_string(workspace.join("fixture-prompts")).expect("provider prompts");
        assert_eq!(prompts.lines().count(), 1, "{prompts}");
        cleanup.kept = false;
        daemon(&home, &["stop"]);
        wait_for_daemon_exit(&home);
        super::assert_daemon_lock_released(&home);
    }

    #[tokio::test]
    async fn ordinary_stop_writes_a_receipt_after_an_owner_retires_on_signal() {
        let temp = tempfile::tempdir().expect("isolated fixture");
        let home = temp.path().join("cccc");
        let workspace = temp.path().join("work");
        fs::create_dir(&workspace).expect("workspace");
        let _cleanup = StopOnDrop {
            home: &home,
            release: workspace.join("fixture-release"),
            kept: false,
        };
        let client = DaemonClient::new(HomeLayout::from_path(&home).expect("home"))
            .with_timeout(Duration::from_secs(3));
        daemon(&home, &["start"]);
        let daemon_pid = call(&client, "ping", json!({})).await["pid"].clone();
        let (group, _) = start_fake_turn(&client, &home, &workspace).await;
        wait_for_state(&client, &group, "working").await;

        let mut addresses = fs::read_dir(home.join("daemon/session-owners"))
            .expect("owner registry")
            .map(|entry| entry.expect("registry entry").path().join("address.json"))
            .filter(|path| path.is_file());
        let address = addresses.next().expect("the fixture owner's address");
        assert!(
            addresses.next().is_none(),
            "expected a single fixture owner"
        );
        let owner: Value = serde_json::from_slice(&fs::read(&address).expect("owner address"))
            .expect("address JSON");
        let owner_pid =
            i32::try_from(owner["pid"].as_u64().expect("owner PID")).expect("PID range");
        assert!(owner_pid > 1 && owner["pid"] != daemon_pid);
        assert_eq!(
            fs::read_link(format!("/proc/{owner_pid}/exe")).expect("fixture owner executable"),
            fs::canonicalize(CLI).expect("fixture CLI executable")
        );
        let provider_pid: i32 = fs::read_to_string(workspace.join("fixture-provider-pid"))
            .expect("provider PID")
            .trim()
            .parse()
            .expect("fixture provider PID");
        assert!(process_is_running(provider_pid));

        kill(Pid::from_raw(owner_pid), Signal::SIGTERM).expect("signal the isolated owner");
        let deadline = Instant::now() + Duration::from_secs(10);
        while address.exists() || process_is_running(owner_pid) || process_is_running(provider_pid)
        {
            assert!(
                Instant::now() < deadline,
                "fixture owner did not retire cleanly"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let lock =
            fs::File::open(address.with_file_name("owner.lock")).expect("original owner lock");
        fs2::FileExt::try_lock_exclusive(&lock).expect("the retired owner released its lock");
        drop(lock);
        assert_eq!(call(&client, "ping", json!({})).await["pid"], daemon_pid);

        let stopped = daemon(&home, &["stop"]);
        let payload: Value = serde_json::from_slice(&stopped.stdout).expect("stop output");
        let receipt = &payload["receipt"];
        assert_eq!(receipt["v"], 1, "{}", detail(&stopped));
        assert_eq!(receipt["mode"], "stop");
        assert_eq!(receipt["daemon_pid"], daemon_pid);
        assert!(payload["request_id"].is_string());
        assert_eq!(receipt["request_id"], payload["request_id"]);
        assert_eq!(
            receipt["confirmed_stopped"],
            json!([]),
            "no snapshot identities to count"
        );
        assert_eq!(receipt["unconfirmed"], json!([]));
        assert_eq!(receipt["retained"], json!([]));
        assert!(stopped.stderr.is_empty(), "{}", detail(&stopped));
        wait_for_daemon_exit(&home);
        super::assert_daemon_lock_released(&home);
    }

    fn process_is_running(pid: i32) -> bool {
        match fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => {
                stat.rsplit_once(')')
                    .expect("process stat")
                    .1
                    .split_whitespace()
                    .next()
                    != Some("Z")
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => panic!("read fixture process {pid}: {error}"),
        }
    }

    async fn start_fake_turn(
        client: &DaemonClient,
        home: &Path,
        workspace: &Path,
    ) -> (String, String) {
        let provider = install_fake_provider(home);
        let group = call(
            client,
            "group_create",
            json!({"title":"DeepSeek lifecycle fixture"}),
        )
        .await["group_id"]
            .as_str()
            .expect("created Group")
            .to_owned();
        call(
            client,
            "attach",
            json!({"group_id":group,"path":workspace,"by":"user"}),
        )
        .await;
        let path = format!(
            "{}:/usr/bin:/bin",
            home.parent().expect("fixture directory").display()
        );
        call(client, "actor_add", json!({
            "group_id":group, "actor_id":ACTOR, "runtime":"deepseek", "role":"peer", "by":"user",
            "command":["/bin/sh", provider], "env":{"PATH":path}
        })).await;
        call(client, "group_start", json!({"group_id":group,"by":"user"})).await;
        let sent = call(client, "send", json!({
            "group_id":group, "by":"user", "to":[ACTOR], "text":"Hold this turn", "message_mode":"send"
        })).await;
        let event_id = sent["event"]["id"].as_str().expect("message ID").to_owned();
        (group, event_id)
    }

    fn daemon(home: &Path, args: &[&str]) -> super::Output {
        let args = [&["daemon"][..], args].concat();
        let output = run(Path::new(CLI), home, &args);
        assert!(output.status.success(), "{args:?}: {}", detail(&output));
        output
    }

    struct StopOnDrop<'a> {
        home: &'a Path,
        release: PathBuf,
        kept: bool,
    }

    impl Drop for StopOnDrop<'_> {
        fn drop(&mut self) {
            let _ = fs::write(&self.release, b"");
            let address = self.home.join("daemon/ccccd.addr.json");
            let try_daemon = |op: &str| {
                Command::new(CLI)
                    .args(["daemon", op])
                    .env("CCCC_HOME", self.home)
                    .output()
            };
            // Reattach first if a failed assertion occurred between keep-stop and start.
            if self.kept && !address.exists() {
                let _ = try_daemon("start");
            }
            if address.exists() {
                let _ = try_daemon("stop");
            }
        }
    }

    async fn call(client: &DaemonClient, op: &str, args: Value) -> Value {
        let response = client
            .call(&DaemonRequest {
                v: 1,
                op: op.into(),
                args: args.as_object().expect("IPC arguments").clone(),
            })
            .await
            .unwrap_or_else(|error| panic!("{op}: {error}"));
        assert!(response.ok, "{op}: {:?}", response.error);
        Value::Object(response.result)
    }

    async fn actor(client: &DaemonClient, group: &str) -> Value {
        let list = call(client, "actor_list", json!({"group_id":group})).await;
        list["actors"]
            .as_array()
            .expect("actors")
            .iter()
            .find(|row| row["id"] == ACTOR)
            .expect("fixture actor")
            .clone()
    }

    async fn wait_for_state(client: &DaemonClient, group: &str, state: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let row = actor(client, group).await;
            if row["effective_working_state"] == state {
                return row;
            }
            assert!(Instant::now() < deadline, "waiting for {state}: {row}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    fn install_fake_provider(home: &Path) -> PathBuf {
        let runtime = deepseek_home(&[("CCCC_HOME".into(), home.display().to_string())].into())
            .expect("managed installation path");
        let manifest = canonical_deepseek_runtime_manifest();
        let mut lock = json!({
            "lockfileVersion":3, "packages":{"":{"dependencies":manifest["dependencies"]}}
        });
        // Launch preflight checks the pinned installation even with a custom ACP command.
        for package in [
            DEEPSEEK_PACKAGE,
            "@deepseek-ai/dsh-acp-app",
            "@deepseek-ai/dsh-acp",
        ] {
            let relative = format!("node_modules/{package}");
            let directory = runtime.join(&relative);
            fs::create_dir_all(&directory).expect("fixture package");
            let mut entry = json!({"version":DEEPSEEK_RELEASE_VERSION});
            lock["packages"][relative] = entry.clone();
            if package == "@deepseek-ai/dsh-acp-app" {
                entry["dsh"] = json!({"bundle":{"patch":"./cordis.patch.yml"}});
                fs::write(directory.join("cordis.patch.yml"), "[]\n").expect("fixture patch");
            }
            fs::write(directory.join("package.json"), entry.to_string()).expect("fixture manifest");
        }
        fs::write(runtime.join("package.json"), manifest.to_string()).expect("runtime manifest");
        fs::write(runtime.join("package-lock.json"), lock.to_string()).expect("runtime lockfile");
        let provider = runtime.join("node_modules/.bin/dsh");
        fs::create_dir_all(provider.parent().expect("launcher parent"))
            .expect("launcher directory");
        let node = home.parent().expect("fixture directory").join("node");
        for (file, source) in [
            (&provider, ACP_PROVIDER),
            (&node, "#!/bin/sh\nprintf 'v24.22.3\\n'\n"),
        ] {
            fs::write(file, source).expect("fixture executable");
            fs::set_permissions(file, fs::Permissions::from_mode(0o700)).expect("executable mode");
        }
        provider
    }
}
