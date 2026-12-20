//! End-to-end fixture proofs for `cccc upgrade`: a real daemon-side
//! stub speaks the cccc IPC protocol over a unix socket, a fixture HTTP
//! server plays the release API, and the real `cccc` binary performs the
//! apply. No live host, daemon, or agent is touched.

#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cccc_core::upgrade::{platform_asset_name, sha256_file, sha256_hex};
use flate2::Compression;
use flate2::write::GzEncoder;
use tar::Builder;

const STUB_SOURCE: &str = r#"
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process;
use std::time::{Duration, Instant};

const VERSION: &str = env!("FIXTURE_VERSION");

fn field_str<'a>(hay: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\"");
    let i = hay.find(&pat)? + pat.len();
    let rest = hay[i..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn field_num(hay: &str, key: &str) -> Option<u64> {
    let pat = format!("\"{key}\"");
    let i = hay.find(&pat)? + pat.len();
    let rest = hay[i..].trim_start().strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn agents(home: &str) -> Vec<(String, String)> {
    let path = PathBuf::from(home).join("fixture-agents.txt");
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(2, '\t');
            Some((parts.next()?.to_owned(), parts.next()?.to_owned()))
        })
        .collect()
}

fn write_addr(home: &str, sock: &PathBuf, pid: u32) {
    let dir = PathBuf::from(home).join("daemon");
    let _ = std::fs::create_dir_all(&dir);
    let path = json_escape(&sock.display().to_string());
    let json = format!(
        "{{\"v\":1,\"transport\":\"unix\",\"path\":\"{path}\",\"pid\":{pid},\"version\":\"{VERSION}\",\"ts\":\"fixture\"}}"
    );
    let _ = std::fs::write(dir.join("ccccd.addr.json"), json);
}

fn receipt_path(home: &str) -> PathBuf {
    PathBuf::from(home).join("daemon").join("shutdown-result.json")
}

fn handle_shutdown(home: &str, pid: u32, line: &str) {
    let request_id = field_str(line, "request_id").unwrap_or("").to_owned();
    let roster = agents(home);
    let retained: Vec<String> = roster
        .iter()
        .map(|(id, created)| {
            format!(
                "{{\"group_id\":\"g_fixture\",\"actor_id\":\"{}\",\"actor_created_at\":\"{}\",\"generation\":null}}",
                json_escape(id),
                json_escape(created)
            )
        })
        .collect();
    if let Ok(gate) = std::env::var("FIXTURE_STOP_GATE") {
        let marker = std::env::var("FIXTURE_STOP_MARKER").unwrap_or_else(|_| format!("{gate}.marker"));
        let _ = std::fs::write(&marker, b"stop received");
        let deadline = Instant::now() + Duration::from_secs(120);
        while !PathBuf::from(&gate).exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let report = format!(
        "{{\"v\":1,\"daemon_pid\":{pid},\"request_id\":\"{}\",\"mode\":\"preserve_agents\",\"confirmed_stopped\":[],\"retained\":[{}],\"unconfirmed\":[]}}",
        json_escape(&request_id),
        retained.join(",")
    );
    let _ = std::fs::create_dir_all(PathBuf::from(home).join("daemon"));
    let _ = std::fs::write(receipt_path(home), report);
}

fn respond<W: Write>(w: &mut W, result: &str) {
    let _ = writeln!(w, "{{\"v\":1,\"ok\":true,\"result\":{result}}}");
    let _ = w.flush();
}

fn handle_conn(stream: std::os::unix::net::UnixStream, home: String, pid: u32) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut writer = stream;
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let op = field_str(&line, "op").unwrap_or("");
        match op {
            "ping" => respond(
                &mut writer,
                &format!(
                    "{{\"pid\":{pid},\"version\":\"{VERSION}\",\"implementation\":\"rust\",\"compatibility\":\"cccc-rust-daemon-v2\"}}"
                ),
            ),
            "groups" => respond(&mut writer, "{\"groups\":[{\"group_id\":\"g_fixture\"}]}"),
            "actor_list" => {
                let actors: Vec<String> = agents(&home)
                    .iter()
                    .map(|(id, created)| {
                        format!(
                            "{{\"id\":\"{}\",\"running\":true,\"created_at\":\"{}\"}}",
                            json_escape(id),
                            json_escape(created)
                        )
                    })
                    .collect();
                respond(&mut writer, &format!("{{\"actors\":[{}]}}", actors.join(",")));
            }
            "shutdown_preserving_agents" => {
                handle_shutdown(&home, pid, &line);
                respond(&mut writer, "{\"mode\":\"preserve_agents\",\"daemon_running\":false}");
                let _ = writer.shutdown(Shutdown::Both);
                process::exit(0);
            }
            _ => respond(&mut writer, "{}"),
        }
    }
}

fn daemon() {
    let home = std::env::var("CCCC_HOME").expect("CCCC_HOME");
    let dir = PathBuf::from(&home).join("daemon");
    let _ = std::fs::create_dir_all(&dir);
    let sock = dir.join("ccccd.sock");
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).expect("bind daemon socket");
    let pid = process::id();
    write_addr(&home, &sock, pid);
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let home = home.clone();
                std::thread::spawn(move || handle_conn(s, home, pid));
            }
            Err(_) => break,
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "daemon" && args[2] == "run" {
        daemon();
    } else {
        eprintln!("fixture daemon: expected `daemon run`");
        process::exit(2);
    }
}
"#;

struct ReleaseServer {
    addr: String,
    state: Arc<Mutex<ServerState>>,
}

struct ServerState {
    releases: Vec<serde_json::Value>,
    assets: HashMap<(String, String), Vec<u8>>,
    stall: bool,
}

impl ReleaseServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let addr = format!("http://{}", listener.local_addr().expect("local addr"));
        let state = Arc::new(Mutex::new(ServerState {
            releases: Vec::new(),
            assets: HashMap::new(),
            stall: false,
        }));
        let worker = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let worker = worker.clone();
                std::thread::spawn(move || handle_http(stream, &worker));
            }
        });
        Self { addr, state }
    }

    fn add_release(&self, tag: &str, archive: &[u8], sums: &[u8], asset_name: &str) {
        let mut st = self.state.lock().expect("server state");
        st.assets
            .insert((tag.to_owned(), asset_name.to_owned()), archive.to_vec());
        st.assets
            .insert((tag.to_owned(), "SHA256SUMS".to_owned()), sums.to_vec());
        let base = format!("{}/dl/{tag}", self.addr);
        st.releases.push(serde_json::json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": false,
            "html_url": format!("{base}/release"),
            "assets": [
                {"name": "SHA256SUMS", "browser_download_url": format!("{base}/SHA256SUMS")},
                {"name": asset_name, "browser_download_url": format!("{base}/{asset_name}")},
            ],
        }));
    }

    fn set_stall(&self, stall: bool) {
        self.state.lock().expect("server state").stall = stall;
    }
}

fn handle_http(mut stream: std::net::TcpStream, state: &Mutex<ServerState>) {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let mut content_length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        let lower = header.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    if content_length > 0 {
        let mut sink = vec![0u8; content_length.min(1 << 20)];
        let _ = reader.read_exact(&mut sink);
    }
    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_owned();
    // Stall mode holds asset downloads so a test can kill the client mid-fetch.
    if path.starts_with("/dl/") && state.lock().expect("server state").stall {
        std::thread::sleep(Duration::from_secs(30));
    }
    let st = state.lock().expect("server state");
    let (status, body): (&str, Vec<u8>) =
        if path.starts_with("/repos/") && path.ends_with("/releases") {
            let json = serde_json::to_string(&st.releases).unwrap_or_else(|_| "[]".into());
            ("200 OK", json.into_bytes())
        } else if let Some(rest) = path.strip_prefix("/dl/") {
            let mut parts = rest.splitn(2, '/');
            let (tag, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            match st.assets.get(&(tag.to_owned(), name.to_owned())) {
                Some(bytes) => ("200 OK", bytes.clone()),
                None => ("404 Not Found", b"missing".to_vec()),
            }
        } else {
            ("404 Not Found", b"missing".to_vec())
        };
    drop(st);
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
}

fn tar_gz(binary_name: &str, bytes: &[u8]) -> Vec<u8> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = Builder::new(encoder);
    let mut header = tar::Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o755);
    header.set_cksum();
    builder
        .append_data(&mut header, binary_name, bytes)
        .expect("append tar entry");
    builder
        .into_inner()
        .expect("finish tar")
        .finish()
        .expect("finish gz")
}

fn compile_stub(dir: &Path, version: &str) -> PathBuf {
    let src = dir.join(format!("stub-{version}.rs"));
    fs::write(&src, STUB_SOURCE).expect("write stub source");
    let out = dir.join(format!("stub-{version}"));
    let status = Command::new("rustc")
        .args(["--edition=2021", "-O", "--crate-name", "stub"])
        .arg(&src)
        .arg("-o")
        .arg(&out)
        .env("FIXTURE_VERSION", version)
        .status()
        .expect("rustc available");
    assert!(status.success(), "fixture stub compile failed");
    out
}

struct Fixture {
    _temp: tempfile::TempDir,
    home: PathBuf,
    bin: PathBuf,
    server: ReleaseServer,
    daemon: Option<Child>,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().to_path_buf();
        let home = root.join("home");
        let bin_dir = root.join("bin");
        fs::create_dir_all(&home).expect("home dir");
        fs::create_dir_all(&bin_dir).expect("bin dir");
        fs::write(home.join(".cccc-rust-v1"), b"CCCC Rust home v1\n").expect("marker");
        fs::create_dir_all(home.join("daemon")).expect("daemon dir");
        fs::create_dir_all(home.join("groups")).expect("groups dir");
        fs::write(
            home.join("fixture-agents.txt"),
            "agent-a\t2026-01-01T00:00:00Z\nagent-b\t2026-01-02T00:00:00Z\n",
        )
        .expect("agents file");

        let stub_v1 = compile_stub(&root, "0.4.78");
        let bin = bin_dir.join("cccc");
        fs::copy(&stub_v1, &bin).expect("install stub v1 as daemon exe");

        let server = ReleaseServer::start();
        Self {
            _temp: temp,
            home,
            bin,
            server,
            daemon: None,
        }
    }

    fn publish(&self, version: &str, stub: &Path) {
        let bytes = fs::read(stub).expect("read stub binary");
        let tag = format!("v{version}");
        let asset_name = platform_asset_name(&tag, std::env::consts::OS, std::env::consts::ARCH)
            .expect("asset name");
        let archive = tar_gz("cccc", &bytes);
        let sums = format!("{}  {}\n", sha256_hex(&archive), asset_name);
        self.server
            .add_release(&tag, &archive, sums.as_bytes(), &asset_name);
    }

    fn start_daemon(&mut self, extra_env: &[(&str, &str)]) {
        assert!(self.daemon.is_none(), "daemon already running");
        let mut cmd = Command::new(&self.bin);
        cmd.args(["daemon", "run"])
            .env("CCCC_HOME", &self.home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let previous_addr = fs::read_to_string(self.addr_file()).ok();
        self.daemon = Some(cmd.spawn().expect("spawn fixture daemon"));
        self.wait_addr(previous_addr.as_deref());
    }

    fn addr_file(&self) -> PathBuf {
        self.home.join("daemon").join("ccccd.addr.json")
    }

    fn wait_addr(&self, previous: Option<&str>) {
        let addr = self.addr_file();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let current = fs::read_to_string(&addr).unwrap_or_default();
            if !current.is_empty() && Some(current.as_str()) != previous {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "daemon address file never updated"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        // Give the listener a moment to accept after publishing the address.
        std::thread::sleep(Duration::from_millis(150));
    }

    fn stop_daemon(&mut self) {
        if let Some(mut child) = self.daemon.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn daemon_pid(&self) -> u32 {
        let raw = fs::read_to_string(self.addr_file()).expect("read addr file");
        Self::addr_pid(&raw).expect("pid field")
    }

    fn addr_pid(raw: &str) -> Option<u32> {
        let marker = "\"pid\":";
        let i = raw.find(marker)? + marker.len();
        let digits: String = raw[i..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        digits.parse().ok()
    }

    fn run_upgrade(&self, args: &[&str]) -> (i32, serde_json::Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_cccc"))
            .arg("upgrade")
            .args(args)
            .env("CCCC_HOME", &self.home)
            .env("CCCC_UPGRADE_API_BASE_URL", &self.server.addr)
            .env("CCCC_UPGRADE_NO_SYSTEMD", "1")
            .output()
            .expect("spawn cccc upgrade");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let json: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("upgrade outcome JSON");
        (output.status.code().unwrap_or(-1), json)
    }

    fn apply(&self) -> (i32, serde_json::Value) {
        self.run_upgrade(&["--apply", "--json"])
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop_daemon();
        // The engine-spawned post-upgrade daemon is not our Child; stop it
        // best-effort so fixture processes do not leak past the test.
        if let Ok(raw) = fs::read_to_string(self.addr_file())
            && let Some(pid) = Self::addr_pid(&raw)
        {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
    }
}

fn wait_for(path: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

fn process_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[test]
fn upgrade_apply_swaps_binary_and_preserves_agents() {
    let mut fx = Fixture::new();
    let root = fx._temp.path().to_path_buf();
    let stub_v2 = compile_stub(&root, "0.4.79");
    fx.publish("0.4.79", &stub_v2);
    fx.start_daemon(&[]);

    let (code, outcome) = fx.apply();
    assert_eq!(code, 0, "apply failed: {outcome}");
    assert_eq!(outcome["status"], "applied", "outcome: {outcome}");
    assert_ne!(outcome["pre_pid"], outcome["post_pid"]);
    let preserved: Vec<&str> = outcome["preserved_agents"]
        .as_array()
        .expect("preserved_agents")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(preserved.iter().any(|a| a.contains("agent-a")));
    assert!(preserved.iter().any(|a| a.contains("agent-b")));

    // The swapped exe is the v2 stub: a second run reports up_to_date.
    let (code, outcome) = fx.apply();
    assert_eq!(code, 0, "second apply failed: {outcome}");
    assert_eq!(outcome["status"], "up_to_date", "outcome: {outcome}");
}

#[test]
fn upgrade_apply_repeats_to_newer_release_with_same_agents() {
    let mut fx = Fixture::new();
    let root = fx._temp.path().to_path_buf();
    let stub_v2 = compile_stub(&root, "0.4.79");
    let stub_v3 = compile_stub(&root, "0.4.80");
    fx.publish("0.4.79", &stub_v2);
    fx.start_daemon(&[]);
    let (code, outcome) = fx.apply();
    assert_eq!(code, 0, "first apply failed: {outcome}");

    // A newer release appears; a repeated partial-fleet-style run upgrades again
    // while the same agent roster survives.
    fx.publish("0.4.80", &stub_v3);
    let (code, outcome) = fx.apply();
    assert_eq!(code, 0, "second apply failed: {outcome}");
    assert_eq!(outcome["status"], "applied", "outcome: {outcome}");
    assert_eq!(outcome["target_version"], "0.4.80");
    let preserved: Vec<&str> = outcome["preserved_agents"]
        .as_array()
        .expect("preserved_agents")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(preserved.iter().any(|a| a.contains("agent-a")));
    assert!(preserved.iter().any(|a| a.contains("agent-b")));
}

#[test]
fn upgrade_interrupted_during_download_leaves_daemon_untouched() {
    let mut fx = Fixture::new();
    let root = fx._temp.path().to_path_buf();
    let stub_v2 = compile_stub(&root, "0.4.79");
    fx.publish("0.4.79", &stub_v2);
    fx.start_daemon(&[]);
    let pid_before = fx.daemon_pid();
    let exe_sha_before = sha256_file(&fx.bin).expect("sha before");

    fx.server.set_stall(true);
    let mut child = Command::new(env!("CARGO_BIN_EXE_cccc"))
        .arg("upgrade")
        .args(["--apply", "--json"])
        .env("CCCC_HOME", &fx.home)
        .env("CCCC_UPGRADE_API_BASE_URL", &fx.server.addr)
        .env("CCCC_UPGRADE_NO_SYSTEMD", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn upgrade");
    std::thread::sleep(Duration::from_secs(3));
    child.kill().expect("kill upgrade");
    let _ = child.wait();
    fx.server.set_stall(false);

    // Daemon still running the old binary; nothing on disk changed.
    assert!(
        process_alive(pid_before),
        "daemon died during download stall"
    );
    assert_eq!(sha256_file(&fx.bin).expect("sha after"), exe_sha_before);

    // Retry converges to the target.
    let (code, outcome) = fx.apply();
    assert_eq!(code, 0, "retry apply failed: {outcome}");
    assert_eq!(outcome["status"], "applied", "outcome: {outcome}");
}

#[test]
fn upgrade_interrupted_after_stop_is_recoverable() {
    let mut fx = Fixture::new();
    let root = fx._temp.path().to_path_buf();
    let stub_v2 = compile_stub(&root, "0.4.79");
    fx.publish("0.4.79", &stub_v2);

    let gate = root.join("stop-gate");
    let marker = root.join("stop.marker");
    let gate_s = gate.display().to_string();
    let marker_s = marker.display().to_string();
    fx.start_daemon(&[
        ("FIXTURE_STOP_GATE", gate_s.as_str()),
        ("FIXTURE_STOP_MARKER", marker_s.as_str()),
    ]);
    let exe_sha_before = sha256_file(&fx.bin).expect("sha before");

    let mut child = Command::new(env!("CARGO_BIN_EXE_cccc"))
        .arg("upgrade")
        .args(["--apply", "--json"])
        .env("CCCC_HOME", &fx.home)
        .env("CCCC_UPGRADE_API_BASE_URL", &fx.server.addr)
        .env("CCCC_UPGRADE_NO_SYSTEMD", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn upgrade");

    // The stub parks inside shutdown_preserving_agents: the updater is blocked
    // mid-transaction with the daemon still alive.
    assert!(
        wait_for(&marker, Duration::from_secs(60)),
        "stub never received the keep-agents stop"
    );
    child.kill().expect("kill upgrade");
    let _ = child.wait();

    // Release the gate: the orphaned daemon finishes its shutdown.
    fs::write(&gate, b"go").expect("release stop gate");
    if let Some(mut daemon) = fx.daemon.take() {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match daemon.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = daemon.kill();
                    let _ = daemon.wait();
                    panic!("fixture daemon did not exit after stop gate release");
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }

    // No partial swap: the binary on disk is still the old one.
    assert_eq!(
        sha256_file(&fx.bin).expect("sha after kill"),
        exe_sha_before,
        "binary changed while the updater was dead"
    );

    // With the daemon down, a retry fails closed instead of half-applying.
    let (code, outcome) = fx.apply();
    assert_ne!(
        code, 0,
        "apply with dead daemon unexpectedly succeeded: {outcome}"
    );

    // Operator/systemd recovery: restart the daemon, retry converges.
    fx.start_daemon(&[]);
    let (code, outcome) = fx.apply();
    assert_eq!(code, 0, "post-recovery apply failed: {outcome}");
    assert_eq!(outcome["status"], "applied", "outcome: {outcome}");
}
