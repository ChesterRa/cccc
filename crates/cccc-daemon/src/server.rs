use anyhow::{Context, Result, bail};
use cccc_contracts::{DaemonAddress, Transport, utc_now};
use cccc_core::HomeLayout;
use cccc_core::attended_update::{self, BuildIdentity};
use cccc_core::fs::write_json;
use fs2::FileExt;
use std::fs::{File, OpenOptions};
use std::net::IpAddr;
use std::path::Path;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::watch;

#[cfg(unix)]
use tokio::net::UnixListener;

use crate::dispatch_concurrency::DispatchLocks;
use crate::paths::DaemonPaths;
use crate::server_actor_activity::ActorActivityService;
use crate::server_automation::AutomationScheduler;
use crate::server_connection::spawn_connection;
use crate::server_connections::ConnectionTasks;
use crate::server_lifecycle::{DaemonLifecycle, cleanup_stale};

type RuntimeRestoreSpawner = fn(HomeLayout, DispatchLocks);

pub async fn run(home: HomeLayout) -> Result<()> {
    run_with_restore(home, crate::ops::runtime_restore::spawn, false).await
}

/// Run the CLI-owned daemon with bounded, content-free diagnostics. The library
/// entry point leaves subscriber ownership with its embedding application.
pub async fn run_with_diagnostics(home: HomeLayout) -> Result<()> {
    run_with_restore(home, crate::ops::runtime_restore::spawn, true).await
}

/// Continue a prepared, supervised update using an explicit startup permit.
/// The executable must match the target recorded before the old daemon stopped.
pub async fn run_with_diagnostics_resuming(home: HomeLayout, transaction_dir: &Path) -> Result<()> {
    run_with_restore_resuming(
        home,
        crate::ops::runtime_restore::spawn,
        true,
        Some(transaction_dir),
    )
    .await
}

async fn run_with_restore(
    home: HomeLayout,
    restore: RuntimeRestoreSpawner,
    diagnostics: bool,
) -> Result<()> {
    run_with_restore_resuming(home, restore, diagnostics, None).await
}

async fn run_with_restore_resuming(
    home: HomeLayout,
    restore: RuntimeRestoreSpawner,
    diagnostics: bool,
    resume: Option<&Path>,
) -> Result<()> {
    home.initialize().context("initialize Rust home")?;
    let paths = DaemonPaths::new(home);
    std::fs::create_dir_all(&paths.daemon_dir)?;
    let lock = match resume {
        Some(transaction) => claim_home_resuming(&paths, Some(transaction))?,
        None => claim_home(&paths)?,
    };
    #[cfg(unix)]
    validate_endpoint_path(&paths)?;
    let owner_home = paths.home.clone();
    let retained =
        tokio::task::spawn_blocking(move || crate::session_owner::initialize(&owner_home))
            .await??;
    crate::session_owner::prepare_shutdown(&paths.home, retained)?;
    if diagnostics {
        crate::diagnostic_log::install(&paths.daemon_dir);
    }
    if let Err(error) = cccc_core::group_bridge_retirement::retire(&paths.home) {
        tracing::warn!(%error, "manual Group Bridge state retained for retirement on next startup");
    }
    crate::runtime_start_gate::allow(&paths.home).map_err(anyhow::Error::msg)?;
    cleanup_stale(&paths);
    let mut lifecycle = DaemonLifecycle::new(paths, lock);
    std::fs::write(&lifecycle.paths.pid, format!("{}\n", std::process::id()))?;
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let actor_activity = ActorActivityService::start(lifecycle.paths.home.clone());
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    let memory_maintenance = crate::server_memory::MemoryMaintenance::start();
    let dispatch_locks = DispatchLocks::default();

    let result = if use_tcp() {
        serve_tcp(
            &lifecycle.paths,
            shutdown_tx,
            shutdown_rx,
            dispatch_locks,
            restore,
        )
        .await
    } else {
        serve_platform_default(
            &lifecycle.paths,
            shutdown_tx,
            shutdown_rx,
            dispatch_locks,
            restore,
        )
        .await
    };
    actor_activity.finish().await;
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    memory_maintenance.finish().await;
    lifecycle.finish(result)
}

async fn serve_tcp(
    paths: &DaemonPaths,
    shutdown_tx: watch::Sender<bool>,
    mut shutdown_rx: watch::Receiver<bool>,
    dispatch_locks: DispatchLocks,
    restore: RuntimeRestoreSpawner,
) -> Result<()> {
    let host =
        daemon_tcp_host(&std::env::var("CCCC_DAEMON_HOST").unwrap_or_else(|_| "127.0.0.1".into()))?;
    let port = std::env::var("CCCC_DAEMON_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let listener = TcpListener::bind((host.as_str(), port)).await?;
    let local = listener.local_addr()?;
    publish_address_and_restore(
        paths,
        Transport::Tcp,
        "",
        local.ip().to_string(),
        local.port(),
        dispatch_locks.clone(),
        restore,
    )?;
    let mut automation_interval = tokio::time::interval(Duration::from_secs(5));
    automation_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut automation = AutomationScheduler::new();
    let reach_restore = crate::ops::ReachRestore::start(paths.home.clone(), dispatch_locks.clone());
    let connect_service =
        crate::ops::ConnectService::start(paths.home.clone(), dispatch_locks.clone());
    crate::session_node_host::spawn_restore(&paths.home);
    let mut connections = ConnectionTasks::default();
    let signal = shutdown_signal();
    tokio::pin!(signal);
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                connections.push(spawn_connection(stream, paths.home.clone(), shutdown_tx.clone(), dispatch_locks.clone()));
            }
            changed = shutdown_rx.changed() => {
                changed?;
                if *shutdown_rx.borrow() { break; }
            }
            signal = &mut signal => {
                signal?;
                break;
            }
            _ = automation_interval.tick() => {
                automation.trigger(paths.home.clone(), dispatch_locks.clone());
            },
        }
    }
    begin_runtime_shutdown(&paths.home);
    drain_chet(
        &paths.home,
        || listener.accept(),
        &shutdown_tx,
        &dispatch_locks,
        &mut connections,
    )
    .await;
    drop(reach_restore);
    drop(connect_service);
    crate::session_node_host::shutdown(&paths.home).await;
    automation.finish().await;
    connections.finish().await;
    Ok(())
}

fn daemon_tcp_host(value: &str) -> Result<String> {
    let value = value.trim();
    let normalized = if value.is_empty() || value.eq_ignore_ascii_case("localhost") {
        "127.0.0.1"
    } else {
        value.trim_matches(['[', ']'])
    };
    let address = normalized.parse::<IpAddr>().with_context(|| {
        format!("CCCC_DAEMON_HOST must be a loopback IP address, got {value:?}")
    })?;
    if !address.is_loopback() {
        bail!(
            "refusing unauthenticated daemon IPC binding on non-loopback address {address}; use a Unix socket or a loopback TCP address"
        );
    }
    Ok(address.to_string())
}

#[cfg(unix)]
async fn serve_platform_default(
    paths: &DaemonPaths,
    shutdown_tx: watch::Sender<bool>,
    mut shutdown_rx: watch::Receiver<bool>,
    dispatch_locks: DispatchLocks,
    restore: RuntimeRestoreSpawner,
) -> Result<()> {
    let listener = UnixListener::bind(&paths.socket)?;
    publish_address_and_restore(
        paths,
        Transport::Unix,
        &paths.socket.to_string_lossy(),
        String::new(),
        0,
        dispatch_locks.clone(),
        restore,
    )?;
    let mut automation_interval = tokio::time::interval(Duration::from_secs(5));
    automation_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut automation = AutomationScheduler::new();
    let reach_restore = crate::ops::ReachRestore::start(paths.home.clone(), dispatch_locks.clone());
    let connect_service =
        crate::ops::ConnectService::start(paths.home.clone(), dispatch_locks.clone());
    crate::session_node_host::spawn_restore(&paths.home);
    let mut connections = ConnectionTasks::default();
    let signal = shutdown_signal();
    tokio::pin!(signal);
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                connections.push(spawn_connection(stream, paths.home.clone(), shutdown_tx.clone(), dispatch_locks.clone()));
            }
            changed = shutdown_rx.changed() => {
                changed?;
                if *shutdown_rx.borrow() { break; }
            }
            signal = &mut signal => {
                signal?;
                break;
            }
            _ = automation_interval.tick() => {
                automation.trigger(paths.home.clone(), dispatch_locks.clone());
            },
        }
    }
    begin_runtime_shutdown(&paths.home);
    drain_chet(
        &paths.home,
        || listener.accept(),
        &shutdown_tx,
        &dispatch_locks,
        &mut connections,
    )
    .await;
    drop(reach_restore);
    drop(connect_service);
    crate::session_node_host::shutdown(&paths.home).await;
    automation.finish().await;
    connections.finish().await;
    Ok(())
}

#[cfg(not(unix))]
async fn serve_platform_default(
    paths: &DaemonPaths,
    shutdown_tx: watch::Sender<bool>,
    shutdown_rx: watch::Receiver<bool>,
    dispatch_locks: DispatchLocks,
    restore: RuntimeRestoreSpawner,
) -> Result<()> {
    serve_tcp(paths, shutdown_tx, shutdown_rx, dispatch_locks, restore).await
}

/// Take the home's exclusive daemon lock, then protect its process tree. Only the
/// lock holder may terminate what a previous owner left behind: a rejected second
/// start must never touch the running daemon's process groups.
pub(crate) fn claim_home(paths: &DaemonPaths) -> Result<File> {
    claim_home_resuming(paths, None)
}

fn claim_home_resuming(paths: &DaemonPaths, resume: Option<&Path>) -> Result<File> {
    let actual = BuildIdentity::current();
    attended_update::check_start(&paths.home, resume, &actual)?;
    let lock = acquire_daemon_lock(&paths.lock)?;
    attended_update::check_start(&paths.home, resume, &actual)?;
    paths
        .home
        .write_runtime_dir_pointer()
        .context("record active daemon runtime directory")?;
    crate::process_tree::protect_daemon_host(&paths.home).context("protect daemon process tree")?;
    Ok(lock)
}

fn acquire_daemon_lock(path: &Path) -> Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    if file.try_lock_exclusive().is_err() {
        bail!("another Rust daemon already owns {}", path.display());
    }
    Ok(file)
}

fn write_address(
    paths: &DaemonPaths,
    transport: Transport,
    path: &str,
    host: String,
    port: u16,
) -> Result<()> {
    write_json(
        &paths.address,
        &DaemonAddress {
            v: 1,
            transport,
            path: path.into(),
            host,
            port,
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").into(),
            source_id: cccc_core::build_info::source_id()
                .unwrap_or_default()
                .into(),
            ts: utc_now(),
        },
    )?;
    Ok(())
}

fn publish_address_and_restore(
    paths: &DaemonPaths,
    transport: Transport,
    path: &str,
    host: String,
    port: u16,
    dispatch_locks: DispatchLocks,
    restore: RuntimeRestoreSpawner,
) -> Result<()> {
    // Claims from the previous process must be settled before publishing an
    // address that lets this process accept new claims. Runtime recreation can
    // remain asynchronous once that ownership boundary is established.
    crate::ops::runtime_restore::settle_stranded(&paths.home)
        .map_err(|error| anyhow::anyhow!(error.message.clone()))?;
    write_address(paths, transport, path, host, port)?;
    if let Err(error) =
        crate::ops::voice_secretary::start(&paths.home, Some(dispatch_locks.clone()))
    {
        tracing::error!(%error, "global Voice Secretary startup failed; other daemon ports remain available");
    }
    restore(paths.home.clone(), dispatch_locks);
    Ok(())
}

async fn shutdown_signal() -> Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        let mut hangup = signal(SignalKind::hangup())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result?,
            _ = terminate.recv() => {},
            _ = hangup.recv() => {},
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
        let mut interrupt = ctrl_c()?;
        let mut r#break = ctrl_break()?;
        let mut close = ctrl_close()?;
        let mut logoff = ctrl_logoff()?;
        let mut shutdown = ctrl_shutdown()?;
        tokio::select! {
            _ = interrupt.recv() => {},
            _ = r#break.recv() => {},
            _ = close.recv() => {},
            _ = logoff.recv() => {},
            _ = shutdown.recv() => {},
        }
    }
    #[cfg(not(any(unix, windows)))]
    tokio::signal::ctrl_c().await?;
    Ok(())
}

fn use_tcp() -> bool {
    cfg!(not(unix)) || std::env::var("CCCC_DAEMON_TRANSPORT").is_ok_and(|value| value == "tcp")
}

#[cfg(unix)]
pub(super) fn validate_endpoint_path(paths: &DaemonPaths) -> Result<()> {
    if !use_tcp() {
        std::os::unix::net::SocketAddr::from_pathname(&paths.socket).with_context(|| {
            format!(
                "The daemon's Unix socket path is too long: {}. Set CCCC_RUNTIME_DIR or CCCC_HOME to a shorter path, such as a symlink in a directory you control pointing to the same directory.",
                paths.socket.display()
            )
        })?;
    }
    Ok(())
}

fn begin_runtime_shutdown(home: &HomeLayout) {
    crate::session_owner::begin_shutdown(home);
    let _ = crate::runtime_start_gate::prevent(home);
}

/// The owner reports final Chet receipts to this daemon during an ordinary
/// stop. Keep the listener available solely for those writes until it returns.
async fn drain_chet<S, A, F>(
    home: &HomeLayout,
    accept: impl Fn() -> F,
    shutdown: &watch::Sender<bool>,
    locks: &DispatchLocks,
    connections: &mut ConnectionTasks,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    F: Future<Output = std::io::Result<(S, A)>>,
{
    if crate::session_owner::maintenance_selected(home) {
        return;
    }
    shutdown.send_replace(true);
    let owner_home = home.clone();
    let mut stop =
        tokio::task::spawn_blocking(move || crate::session_owner::drain_chet(&owner_home));
    let result = loop {
        tokio::select! {
            biased;
            result = &mut stop => break result,
            incoming = accept() => {
                let Ok((stream, _)) = incoming else { break stop.await };
                connections.push(spawn_connection(stream, home.clone(), shutdown.clone(), locks.clone()));
            }
        }
    };
    if !matches!(result, Ok(Ok(()))) {
        tracing::warn!("Chet drain unconfirmed, checking again during owner shutdown");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::Actor;
    use cccc_core::{GroupStore, ledger};

    #[cfg(unix)]
    #[tokio::test]
    async fn hangup_selects_the_same_normal_shutdown_path_as_terminate() {
        use tokio::signal::unix::{SignalKind, signal};
        // Keep a test-local handler so the old implementation times out rather
        // than terminating the entire test process on an unhandled HUP.
        let _hangup = signal(SignalKind::hangup()).expect("install test HUP handler");
        let waiting = tokio::spawn(shutdown_signal());
        tokio::task::yield_now().await;
        nix::sys::signal::kill(nix::unistd::Pid::this(), nix::sys::signal::Signal::SIGHUP)
            .expect("send HUP to test process");
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("HUP must request shutdown")
            .expect("shutdown task completes")
            .expect("HUP selects normal stop");
    }

    #[tokio::test]
    async fn startup_reconciles_saved_reach_without_a_status_poll() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        cccc_core::settings::update(&home, |global| {
            global
                .remote_access
                .insert("provider".into(), "reach".into());
            global.remote_access.insert("enabled".into(), true.into());
            Ok(())
        })
        .expect("enable Reach");
        cccc_core::membership::save(
            &home,
            &cccc_core::membership::MembershipState {
                logged_in: true,
                account_origin: Some("http://127.0.0.1:1".into()),
                device_token: Some("isolated-device-fixture".into()),
                ..Default::default()
            },
        )
        .expect("membership");
        let (shutdown, receiver) = watch::channel(false);
        let worker_home = home.clone();
        let worker_shutdown = shutdown.clone();
        let worker = tokio::spawn(async move {
            let paths = DaemonPaths::new(worker_home);
            serve_tcp(
                &paths,
                worker_shutdown,
                receiver,
                DispatchLocks::default(),
                |_, _| {},
            )
            .await
        });
        let observed = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if cccc_core::membership::load(&home)
                    .expect("state")
                    .last_error
                    .is_some_and(|error| error.contains("administrator access token"))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        shutdown.send(true).expect("shutdown fixture");
        worker.await.expect("server task").expect("server");
        assert!(
            observed.is_ok(),
            "daemon startup must reconcile saved Reach intent even without polling settings"
        );
    }

    fn assert_address_is_published(home: HomeLayout, _locks: DispatchLocks) {
        let paths = DaemonPaths::new(home);
        assert!(paths.address.exists());
        let address: DaemonAddress =
            serde_json::from_slice(&std::fs::read(&paths.address).expect("read daemon address"))
                .expect("daemon address");
        assert_eq!(
            address.source_id,
            cccc_core::build_info::source_id().unwrap_or_default()
        );
        std::fs::write(paths.daemon_dir.join("restore.started"), b"").expect("mark restore start");
    }

    /// On Unix, a child spawned by a concurrently running test can keep an
    /// inherited copy of the lock's descriptor until it execs, and the flock
    /// with it, so a released lock can stay busy until that copy closes.
    fn reclaim<T>(mut attempt: impl FnMut() -> Option<T>) -> Option<T> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let claimed = attempt();
            if claimed.is_some() || std::time::Instant::now() >= deadline {
                return claimed;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn reclaims_an_unlocked_stale_daemon_lock_file() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("ccccd.lock");
        std::fs::write(&path, "stale pid\n").expect("write stale lock");

        let lock = acquire_daemon_lock(&path).expect("claim stale lock");

        assert!(path.exists());
        drop(lock);
        let mut last_error = None;
        reclaim(|| {
            acquire_daemon_lock(&path)
                .map_err(|error| last_error = Some(error))
                .ok()
        })
        .unwrap_or_else(|| panic!("reclaim released lock: {last_error:?}"));
    }

    #[test]
    fn refuses_second_daemon_with_different_or_absent_runtime_dir() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("home");
        let rt1 = temp.path().join("rt1");
        let rt2 = temp.path().join("rt2");

        let home_rt1 = HomeLayout::from_path(&root)
            .expect("home")
            .with_runtime_dir(&rt1)
            .expect("rt1");
        let paths_rt1 = DaemonPaths::new(home_rt1.clone());
        let lock = claim_home(&paths_rt1).expect("first daemon claims home");
        assert_eq!(paths_rt1.lock, root.join("daemon/ccccd.lock"));
        assert!(paths_rt1.lock.is_file());
        assert_eq!(
            std::fs::read_to_string(home_rt1.runtime_dir_pointer_path())
                .expect("pointer file")
                .trim(),
            rt1.to_string_lossy()
        );

        let home_rt2 = HomeLayout::from_path(&root)
            .expect("home")
            .with_runtime_dir(&rt2)
            .expect("rt2");
        let paths_rt2 = DaemonPaths::new(home_rt2);
        assert!(
            claim_home(&paths_rt2).is_err(),
            "second daemon with different CCCC_RUNTIME_DIR must be refused"
        );

        let home_default = HomeLayout::from_path(&root).expect("default home");
        let paths_default = DaemonPaths::new(home_default);
        assert!(
            claim_home(&paths_default).is_err(),
            "second daemon with absent CCCC_RUNTIME_DIR must be refused"
        );

        drop(lock);
        home_rt1.clear_runtime_dir_pointer().expect("clear pointer");
    }

    #[test]
    fn daemon_tcp_binding_is_loopback_only() {
        assert_eq!(daemon_tcp_host("").expect("default"), "127.0.0.1");
        assert_eq!(
            daemon_tcp_host("localhost").expect("localhost"),
            "127.0.0.1"
        );
        assert_eq!(daemon_tcp_host("::1").expect("IPv6 loopback"), "::1");
        for host in ["0.0.0.0", "192.168.1.10", "::", "daemon.internal"] {
            assert!(daemon_tcp_host(host).is_err(), "{host} must be rejected");
        }
    }

    #[test]
    fn publishes_ipc_address_before_starting_runtime_restore() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize home");
        let paths = DaemonPaths::new(home.clone());

        publish_address_and_restore(
            &paths,
            Transport::Tcp,
            "",
            "127.0.0.1".into(),
            4242,
            DispatchLocks::default(),
            assert_address_is_published,
        )
        .expect("publish daemon address");

        assert!(paths.daemon_dir.join("restore.started").exists());
    }

    #[test]
    fn settles_prior_process_claims_before_publishing_ipc() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("stranded claim", "").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        store.save(&group).expect("save actor");
        crate::ops::runtime_delivery::claim(&home, &group, &actor, "source-1", "pty", false)
            .expect("claim");
        let paths = DaemonPaths::new(home);

        publish_address_and_restore(
            &paths,
            Transport::Tcp,
            "",
            "127.0.0.1".into(),
            4242,
            DispatchLocks::default(),
            assert_address_is_published,
        )
        .expect("publish daemon address");

        let states = ledger::read_all(&store.ledger_path(&group.group_id).expect("ledger"))
            .expect("read ledger")
            .into_iter()
            .filter(|event| event.kind == "runtime.delivery")
            .filter_map(|event| event.data["state"].as_str().map(str::to_owned))
            .collect::<Vec<_>>();
        assert_eq!(states, ["claimed", "ambiguous"]);
    }
}
