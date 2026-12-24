#![cfg(unix)]

use cccc_core::{HomeLayout, access_tokens::AccessTokenStore};
use serde_json::{Value, json};
use std::process::Stdio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn cli_override_is_replaced_by_saved_binding_when_apply_is_requested() {
    const ACCESS_TOKEN: &str = "acc_web_restart_test";

    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    AccessTokenStore::new(home.clone())
        .expect("token store")
        .create("admin", Vec::new(), true, Some(ACCESS_TOKEN))
        .expect("admin token");
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_cccc"));
    command
        .args(["--port", "0"])
        .env("CCCC_HOME", home.root())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().expect("CCCC CLI");
    let live_port = wait_for_web_port(&home, &mut child).await;
    let initial_runtime: Value =
        cccc_core::fs::read_json(&home.daemon_dir().join("web_runtime.json"))
            .expect("initial Web runtime");
    let initial_id = initial_runtime["runtime_id"]
        .as_str()
        .expect("initial runtime id")
        .to_owned();
    let desired_port = free_port().await;

    let configured = request(
        live_port,
        "PUT",
        "/api/v1/remote_access",
        &json!({
            "web_host":"127.0.0.1",
            "web_port":desired_port,
            "by":"user"
        })
        .to_string(),
        ACCESS_TOKEN,
    )
    .await;
    assert!(configured.starts_with("HTTP/1.1 200"), "{configured}");

    let applied = request(
        live_port,
        "POST",
        "/api/v1/remote_access/apply",
        "",
        ACCESS_TOKEN,
    )
    .await;
    assert!(applied.starts_with("HTTP/1.1 200"), "{applied}");
    assert!(applied.contains(r#""accepted":true"#), "{applied}");

    // The desired port was released before Web could bind it. Wait for this
    // isolated Home to report its new runtime before sending a request there.
    wait_for_rebound_web(&home, &mut child, desired_port, &initial_id).await;
    let _old_port = hold_released_port(live_port).await;
    assert!(child.try_wait().expect("CLI status").is_none());

    let state = request(
        desired_port,
        "GET",
        "/api/v1/remote_access",
        "",
        ACCESS_TOKEN,
    )
    .await;
    assert!(state.starts_with("HTTP/1.1 200"), "{state}");
    assert!(state.contains(r#""apply_supported":true"#), "{state}");
    assert!(state.contains(r#""restart_required":false"#), "{state}");
    assert!(state.contains(&format!(r#""live_runtime_port":{desired_port}"#)));

    child.start_kill().expect("stop CLI");
    child.wait().await.expect("wait for CLI");
}

/// A new instance has no access tokens. Its own commands may still change what they manage, and
/// nothing else may use what lets them.
#[tokio::test]
async fn chat_commands_need_no_token_and_open_nothing_else() {
    use cccc_core::web_runtime_proof::{LOCAL_CLIENT, sign};

    let temp = tempfile::tempdir().expect("tempdir");
    let new_home = |name: &str| {
        let home = HomeLayout::from_path(temp.path().join(name)).expect("home");
        home.initialize().expect("initialize");
        home
    };
    let (home, other) = (new_home("home"), new_home("other"));
    let store = cccc_core::GroupStore::new(home.clone()).expect("store");
    let group = store.create("Chat", "").expect("group").group_id;
    let cccc = |home: &HomeLayout, args: &[&str]| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_cccc"));
        command
            .args(args)
            .env("CCCC_HOME", home.root())
            .env_remove("CCCC_WEB_PORT")
            .env_remove("CCCC_WEB_HOST")
            .env_remove("CCCC_WEB_MODE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        command
    };
    let platform = || {
        let state = cccc_core::im_state::load(&store, &group).expect("bridge state");
        state["config"]["platform"].as_str().map(str::to_owned)
    };
    let set = |home: &HomeLayout, options: &[&str], platform: &str| {
        let mut args = options.to_vec();
        args.extend([
            "im",
            "set",
            platform,
            "--token-env",
            "UNSET",
            "--group",
            &group,
        ]);
        cccc(home, &args).status()
    };
    let record = home.daemon_dir().join("web_runtime.json");
    let key = |name: &str| {
        let runtime: Value = cccc_core::fs::read_json(&record).expect("Web runtime");
        runtime[name].as_str().expect("runtime key").to_owned()
    };
    let credential = || sign(&key("runtime_client_key"), LOCAL_CLIENT).expect("credential");
    let status = |answer: &str| answer.split(' ').nth(1).map(str::to_owned);
    let body = json!({"group_id":group}).to_string();

    let mut web = cccc(&home, &["--port", "0"]).spawn().expect("CCCC");
    let port = wait_for_web_port(&home, &mut web).await;
    let address = port.to_string();

    // The commands work, from the terminal and through the daemon.
    assert!(set(&home, &[], "telegram").await.expect("own").success());
    assert_eq!(platform().as_deref(), Some("telegram"));
    let stop = cccc_contracts::DaemonRequest {
        v: 1,
        op: "im_stop".into(),
        args: json!({"group_id":group})
            .as_object()
            .cloned()
            .expect("args"),
    };
    let stopped = cccc_client::DaemonClient::new(home.clone())
        .call(&stop)
        .await
        .expect("daemon answer");
    assert!(stopped.ok, "{stopped:?}");
    let signed_in = cccc(&home, &["space", "auth", "status"]).status().await;
    assert!(signed_in.expect("space auth status").success());

    // A command of another home cannot change it.
    let foreign = set(&other, &["--port", &address], "discord").await;
    assert!(!foreign.expect("foreign command").success());

    // The Web signs any challenge with its proof key, so that signature must open nothing.
    let first = credential();
    let ready = sign(&key("runtime_proof_key"), LOCAL_CLIENT).expect("signature");
    let raw_key = key("runtime_client_key");
    let group_path = format!("/api/v1/groups/{group}");
    let proxied = format!("{first}\r\nX-Forwarded-For: 203.0.113.9");
    let cookie = format!("\r\nCookie: cccc_access_{port}={first}");
    for (what, method, path, bearer) in [
        ("no credential", "POST", "/api/im/unset", ""),
        ("the key itself", "POST", "/api/im/unset", &raw_key),
        ("a readiness signature", "POST", "/api/im/unset", &ready),
        ("a proxied request", "POST", "/api/im/unset", &proxied),
        ("a cookie", "POST", "/api/im/unset", &cookie),
        (
            "access tokens",
            "DELETE",
            "/api/v1/access-tokens/any",
            &first,
        ),
        (
            "remote access",
            "POST",
            "/api/v1/remote_access/apply",
            &first,
        ),
        ("a Group", "DELETE", &group_path, &first),
        ("a longer path", "POST", "/api/im/set/other", &first),
    ] {
        let answer = request(port, method, path, &body, bearer).await;
        assert_eq!(status(&answer).as_deref(), Some("401"), "{what}: {answer}");
    }
    assert_eq!(platform().as_deref(), Some("telegram"));
    let accepted = request(port, "POST", "/api/im/unset", &body, &first).await;
    assert_eq!(status(&accepted).as_deref(), Some("200"), "{accepted}");
    assert!(!accepted.to_ascii_lowercase().contains("set-cookie"));

    // With any access token, even one for a single Group, it opens nothing.
    let tokens = AccessTokenStore::new(home.clone()).expect("token store");
    let member = tokens
        .create("member", vec![group.clone()], false, None)
        .expect("Group token");
    let refused = request(port, "POST", "/api/im/unset", &body, &first).await;
    assert_eq!(status(&refused).as_deref(), Some("401"), "{refused}");
    assert!(!set(&home, &[], "discord").await.expect("own").success());
    let removed = tokens.delete(&member.token_id()).expect("remove token");
    assert!(removed.is_some());

    // It ends with the Web it belongs to, and a read-only Web takes none.
    for mode in ["exhibit", "normal"] {
        web.kill().await.expect("stop CCCC");
        std::fs::remove_file(&record).expect("remove the old record");
        web = cccc(&home, &["--port", "0"])
            .env("CCCC_WEB_MODE", mode)
            .spawn()
            .expect("CCCC");
        let port = wait_for_web_port(&home, &mut web).await;
        let own = if mode == "normal" { "200" } else { "401" };
        for (bearer, expected) in [(first.clone(), "401"), (credential(), own)] {
            let answer = request(port, "POST", "/api/im/unset", &body, &bearer).await;
            assert_eq!(
                status(&answer).as_deref(),
                Some(expected),
                "{mode}: {answer}"
            );
        }
    }

    // An administrator's command works as before.
    tokens
        .create("admin", Vec::new(), true, None)
        .expect("admin token");
    assert!(set(&home, &[], "discord").await.expect("own").success());
    assert_eq!(platform().as_deref(), Some("discord"));
    web.kill().await.expect("stop CCCC");
}

async fn free_port() -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind port");
    listener.local_addr().expect("address").port()
}

/// Web binds a free port itself and records it in this home. A number picked here and
/// released first can reach another test's server, or nothing, before this Web binds it.
async fn wait_for_web_port(home: &HomeLayout, web: &mut tokio::process::Child) -> u16 {
    let runtime = home.daemon_dir().join("web_runtime.json");
    // Debug builds can take several seconds to start under load.
    for _ in 0..2_000 {
        if let Ok(state) = cccc_core::fs::read_json::<Value>(&runtime)
            && let Some(port) = state["port"].as_u64().filter(|port| *port != 0)
        {
            return u16::try_from(port).expect("web port");
        }
        assert!(
            web.try_wait().expect("web status").is_none(),
            "web exited before it was ready"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("web did not report its port");
}

async fn wait_for_rebound_web(
    home: &HomeLayout,
    web: &mut tokio::process::Child,
    port: u16,
    previous_id: &str,
) {
    let runtime = home.daemon_dir().join("web_runtime.json");
    let pid = u64::from(web.id().expect("Web process id"));
    for _ in 0..2_000 {
        if let Ok(state) = cccc_core::fs::read_json::<Value>(&runtime)
            && state["port"].as_u64() == Some(u64::from(port))
            && state["pid"].as_u64() == Some(pid)
            && state["runtime_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && id != previous_id)
        {
            return;
        }
        assert!(web.try_wait().expect("web status").is_none(), "web exited");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("Web did not report its new runtime on port {port}");
}

async fn hold_released_port(port: u16) -> tokio::net::TcpListener {
    for _ in 0..200 {
        if let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            return listener;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("old Web port {port} could not be reserved");
}

async fn request(port: u16, method: &str, path: &str, body: &str, token: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect Web");
    stream
        .write_all(
            format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .expect("write request");
    let mut response = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        stream.read_to_end(&mut response),
    )
    .await
    .expect("response timeout")
    .expect("read response");
    String::from_utf8(response).expect("UTF-8 response")
}

// This exercises the actual CLI shutdown path. Provider traffic stays on
// loopback and the Analyst is a fixture; no user runtime or credentials are used.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn web_exit_detaches_an_active_call_and_only_daemon_stop_terminates_chet() {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;
    use tokio::net::{TcpListener, TcpStream};

    const TOKEN: &str = "acc_voice_shutdown_fixture";
    let temp = tempfile::Builder::new()
        .prefix("cccc-voice-shutdown-test-")
        .tempdir()
        .expect("isolated fixture");
    for directory in ["home", "codex", "config", "cache", "data", "tmp"] {
        std::fs::create_dir_all(temp.path().join(directory)).expect("fixture directory");
    }
    let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
    home.initialize().expect("initialize");
    AccessTokenStore::new(home.clone())
        .expect("token store")
        .create("fixture admin", Vec::new(), true, Some(TOKEN))
        .expect("fixture token");
    std::fs::write(
        temp.path().join("codex/auth.json"),
        r#"{"tokens":{"access_token":"fixture","account_id":"fixture"}}"#,
    )
    .expect("fixture credentials");

    let source =
        include_str!("../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py");
    let marker = "session_id = \"\"";
    assert!(source.contains(marker));
    let injection = r#"
import signal, time
Path(os.environ["HOME"]).mkdir(parents=True, exist_ok=True)
with Path(os.environ["HOME"]).joinpath("analyst-pids").open("a") as output:
    print(os.getpid(), file=output)
def slow_stop(signum, frame):
    Path(os.environ["HOME"]).joinpath("analyst-received-term").write_text("term")
    time.sleep(6)
signal.signal(signal.SIGTERM, slow_stop)
"#;
    let fake = temp.path().join("devin");
    std::fs::write(
        &fake,
        format!(
            // SIGTERM can arrive just before Python starts sleeping after EOF.
            // Give its handler a chance to run before the two-second kill deadline.
            "{}\nfor _ in range(60):\n    time.sleep(0.05)\n",
            source.replacen(marker, &format!("{injection}\n{marker}"), 1)
        ),
    )
    .expect("fake ACP runtime");
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700))
        .expect("fake runtime permissions");

    let provider = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback provider");
    let provider_address = provider.local_addr().expect("provider address");
    let provider_task = tokio::spawn(async move {
        let (mut stream, _) = provider.accept().await.expect("fixture provider request");
        let mut request = Vec::new();
        let mut buffer = [0_u8; 8192];
        let header_end = loop {
            let read = stream
                .read(&mut buffer)
                .await
                .expect("provider request read");
            assert!(read != 0, "provider request ended before headers");
            request.extend_from_slice(&buffer[..read]);
            if let Some(index) = request.windows(4).position(|chunk| chunk == b"\r\n\r\n") {
                break index + 4;
            }
        };
        let headers = std::str::from_utf8(&request[..header_end]).expect("provider headers");
        let length = headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
            .expect("provider request content length");
        while request.len() - header_end < length {
            let read = stream.read(&mut buffer).await.expect("provider body read");
            assert!(read != 0, "provider request ended before body");
            request.extend_from_slice(&buffer[..read]);
        }
        stream
            .write_all(b"HTTP/1.1 201 Created\r\nContent-Type: application/sdp\r\nContent-Length: 14\r\nConnection: close\r\n\r\nfixture-answer")
            .await
            .expect("fixture response");
    });

    let isolated = |command: &mut tokio::process::Command| {
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C.UTF-8")
            .env("HOME", temp.path().join("home"))
            .env("CCCC_HOME", home.root())
            .env("CODEX_HOME", temp.path().join("codex"))
            .env("XDG_CONFIG_HOME", temp.path().join("config"))
            .env("XDG_CACHE_HOME", temp.path().join("cache"))
            .env("XDG_DATA_HOME", temp.path().join("data"))
            .env("TMPDIR", temp.path().join("tmp"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("CCCC_LAUNCHER_PATH", env!("CARGO_BIN_EXE_cccc"))
            .env(
                "CCCC_CODEX_VOICE_BASE_URL",
                format!("http://{provider_address}"),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
    };
    let mut daemon_command = tokio::process::Command::new(env!("CARGO_BIN_EXE_cccc"));
    daemon_command.args(["daemon", "run"]);
    isolated(&mut daemon_command);
    let mut daemon = daemon_command.spawn().expect("isolated daemon");
    tokio::time::timeout(Duration::from_secs(10), async {
        while !home.daemon_dir().join("ccccd.sock").exists() {
            assert!(daemon.try_wait().expect("daemon status").is_none());
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("daemon startup");

    let mut web_command = tokio::process::Command::new(env!("CARGO_BIN_EXE_cccc"));
    web_command.args(["--host", "127.0.0.1", "--port", "0", "web"]);
    isolated(&mut web_command);
    let mut web = web_command.spawn().expect("isolated Web");
    let port = wait_for_web_port(&home, &mut web).await;
    let base = format!("http://127.0.0.1:{port}");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("local HTTP client");
    let settings = client
        .put(format!("{base}/api/v1/codex_voice/analyst-settings"))
        .bearer_auth(TOKEN)
        .json(&json!({"settings":{"runtime":"devin","runtime_mode":"acp","command":[fake]}}))
        .send()
        .await
        .expect("save fake Analyst settings");
    assert!(settings.status().is_success(), "{settings:?}");
    let response: serde_json::Value = client
        .post(format!("{base}/api/v1/codex_voice/calls"))
        .bearer_auth(TOKEN)
        .json(&json!({"client_session_id":"fixture-session","offer_sdp":"v=0\r\n"}))
        .send()
        .await
        .expect("start fake Voice")
        .json()
        .await
        .expect("Voice response");
    assert_eq!(response["ok"], true, "{response}");
    let generation = response["result"]["call"]["generation"]
        .as_str()
        .expect("call generation");
    let mut control = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("control socket");
    control
        .write_all(
            format!(
                "GET /api/v1/codex_voice/calls/{generation}/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {TOKEN}\r\nOrigin: {base}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .expect("control upgrade");
    let mut headers = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !headers.windows(4).any(|chunk| chunk == b"\r\n\r\n") {
            let mut buffer = [0_u8; 1024];
            let read = control.read(&mut buffer).await.expect("control response");
            assert!(read != 0, "control socket closed before upgrade");
            headers.extend_from_slice(&buffer[..read]);
        }
    })
    .await
    .expect("control upgrade timeout");
    assert!(headers.starts_with(b"HTTP/1.1 101"));
    let active: serde_json::Value = client
        .get(format!("{base}/api/v1/codex_voice/calls/active"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .expect("active call")
        .json()
        .await
        .expect("active call response");
    assert_eq!(active["result"]["call"]["connected"], true, "{active}");

    let pid = web.id().expect("Web PID");
    kill(Pid::from_raw(pid as i32), Signal::SIGTERM).expect("stop fixture Web");
    let status = tokio::time::timeout(Duration::from_secs(8), web.wait())
        .await
        .expect("Web shutdown deadline")
        .expect("Web exit");
    assert!(status.success(), "Web exited {status}");
    drop(control);
    provider_task.await.expect("fixture provider completed");
    let term = temp.path().join("home/analyst-received-term");
    let pids = temp.path().join("home/analyst-pids");
    let launched = std::fs::read_to_string(&pids).expect("provider started");
    let pid: u32 = launched.trim().parse().expect("exactly one launch");
    let process = std::path::PathBuf::from(format!("/proc/{pid}"));
    assert!(
        process.exists() && !term.exists(),
        "Web must detach without stopping Chet"
    );

    let generation = active["result"]["analyst"]["generation"]
        .as_str()
        .expect("live Chet generation");
    let mut web = web_command.spawn().expect("reopen Web");
    let port = wait_for_web_port(&home, &mut web).await;
    let current: Value = client
        .get(format!(
            "http://127.0.0.1:{port}/api/v1/codex_voice/calls/active"
        ))
        .bearer_auth(TOKEN)
        .send()
        .await
        .expect("read reopened Web")
        .json()
        .await
        .expect("current Voice state");
    assert!(current["result"]["call"].is_null());
    assert_eq!(current["result"]["analyst"]["generation"], generation);
    assert_eq!(std::fs::read_to_string(pids).expect("launches"), launched);

    let mut stop = tokio::process::Command::new(env!("CARGO_BIN_EXE_cccc"));
    stop.args(["daemon", "stop"]);
    isolated(&mut stop);
    stop.stdout(Stdio::piped());
    let stopped = tokio::time::timeout(Duration::from_secs(30), stop.output())
        .await
        .expect("shutdown deadline")
        .expect("stop daemon");
    assert!(
        stopped.status.success(),
        "daemon stop exited {}",
        stopped.status
    );
    let outcome: Value = serde_json::from_slice(&stopped.stdout).expect("stop receipt");
    assert_eq!(outcome["receipt"]["unconfirmed"], json!([]));
    tokio::time::timeout(Duration::from_secs(15), async {
        daemon.wait().await.expect("reap isolated daemon");
        web.wait().await.expect("reap reopened Web");
    })
    .await
    .expect("exit after daemon shutdown");
    assert!(
        term.exists(),
        "ordinary daemon shutdown must request graceful Chet termination"
    );
    assert!(
        !process.exists(),
        "daemon shutdown must reap even a slow Chet process"
    );
}
