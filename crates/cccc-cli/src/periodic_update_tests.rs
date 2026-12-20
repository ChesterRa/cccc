use super::*;
use std::future::ready;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const START: i64 = 1_795_944_000;

fn home(path: &std::path::Path) -> HomeLayout {
    HomeLayout::from_path(path.to_owned()).expect("home")
}

fn clock() -> impl Fn() -> i64 {
    let started = tokio::time::Instant::now();
    move || START + started.elapsed().as_secs() as i64
}

async fn advance(seconds: i64) {
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(seconds as u64)).await;
    tokio::task::yield_now().await;
}

#[tokio::test(start_paused = true)]
async fn snapshot_reads_are_passive_and_restarts_resume_the_deadline() {
    let temp = tempfile::tempdir().expect("home");
    let home = home(temp.path());
    let now = clock();
    let attempts = Arc::new(AtomicUsize::new(0));
    let discovery = {
        let attempts = Arc::clone(&attempts);
        move || {
            let result = match attempts.fetch_add(1, Ordering::SeqCst) {
                0 => Ok(Some("0.4.64".into())),
                1 => Err(anyhow::anyhow!("offline")),
                2 => Ok(Some("0.4.65".into())),
                _ => Ok(None),
            };
            ready(result)
        }
    };
    // Both launches use the same Tokio-time origin.
    let first = PeriodicUpdate::spawn(
        Worker::new(home.clone(), "0.4.63", "stable", false),
        clock(),
        |_| 0,
        discovery.clone(),
    );
    advance(FIRST_CHECK).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 0, "before Web listens");
    first.set_serving(true);
    advance(FIRST_CHECK - 1).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 0);
    advance(1).await;
    let mut subscriber = first.subscribe();
    let shown = subscriber
        .wait_for(|state| state.notice.is_some())
        .await
        .expect("notice")
        .clone();
    assert_eq!(first.snapshot(), shown);
    assert_eq!(shown.notice.expect("release").version, "0.4.64");
    assert_eq!(attempts.load(Ordering::SeqCst), 1);

    first.set_serving(false);
    drop(first);
    let second = PeriodicUpdate::spawn(
        Worker::new(home.clone(), "0.4.63", "stable", false),
        now,
        |_| 0,
        discovery,
    );
    second.set_serving(true);
    advance(PERIOD - 1).await;
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "restart does not check again"
    );
    advance(1).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 2, "one failed attempt");
    assert_eq!(
        second.snapshot().notice.expect("cached release").version,
        "0.4.64"
    );
    let dismissed = second
        .change(AutomaticUpdateAction::Dismiss("0.4.64".into()))
        .await
        .expect("dismiss");
    assert!(dismissed.notice.is_none());
    advance(PERIOD).await;
    assert_eq!(
        second.snapshot().notice.expect("newer version").version,
        "0.4.65"
    );
    assert!(
        second
            .change(AutomaticUpdateAction::Dismiss("0.4.64".into()))
            .await
            .expect("outdated dismissal")
            .notice
            .is_some()
    );
    advance(PERIOD).await;
    assert!(
        second.snapshot().notice.is_none(),
        "published index withdrew the offer"
    );
}

#[tokio::test(start_paused = true)]
async fn an_overdue_restart_keeps_the_startup_delay() {
    let temp = tempfile::tempdir().expect("home");
    let home = home(temp.path());
    fs::write_json(
        &cache_path(&home),
        &Cache {
            channel: "stable".into(),
            next_check_at: Some(START - PERIOD),
            ..Cache::default()
        },
    )
    .expect("overdue deadline");
    let attempts = Arc::new(AtomicUsize::new(0));
    let worker = PeriodicUpdate::spawn(
        Worker::new(home, "0.4.63", "stable", false),
        clock(),
        |_| 15,
        {
            let attempts = Arc::clone(&attempts);
            move || {
                attempts.fetch_add(1, Ordering::SeqCst);
                ready(Ok(None))
            }
        },
    );
    worker.set_serving(true);
    advance(FIRST_CHECK + 14).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 0);
    advance(1).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn turning_off_cancels_a_pending_check_and_stays_off() {
    struct InFlight(Arc<AtomicUsize>);

    impl Drop for InFlight {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let temp = tempfile::tempdir().expect("home");
    let home = home(temp.path());
    let cancelled = Arc::new(AtomicUsize::new(0));
    let attempts = Arc::new(AtomicUsize::new(0));
    let worker = PeriodicUpdate::spawn(
        Worker::new(home.clone(), "0.4.63", "stable", false),
        clock(),
        |_| 0,
        {
            let cancelled = Arc::clone(&cancelled);
            let attempts = Arc::clone(&attempts);
            move || {
                attempts.fetch_add(1, Ordering::SeqCst);
                let in_flight = InFlight(Arc::clone(&cancelled));
                async move {
                    let _in_flight = in_flight;
                    pending().await
                }
            }
        },
    );
    worker.set_serving(true);
    advance(FIRST_CHECK).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    assert!(
        !worker
            .change(AutomaticUpdateAction::SetEnabled(false))
            .await
            .expect("disable")
            .enabled
    );
    assert_eq!(cancelled.load(Ordering::SeqCst), 1);
    assert!(!preference(&home).expect("persistent setting"));
    advance(PERIOD * 2).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    assert!(
        worker
            .change(AutomaticUpdateAction::SetEnabled(true))
            .await
            .expect("enable")
            .enabled
    );
    advance(0).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    worker.set_serving(false);
    advance(0).await;
    assert_eq!(
        cancelled.load(Ordering::SeqCst),
        2,
        "shutdown cancels discovery"
    );
}

#[test]
fn home_settings_and_cache_have_independent_lifetimes() {
    let temp = tempfile::tempdir().expect("home");
    let first = home(&temp.path().join("first"));
    let second = home(&temp.path().join("second"));
    save_preference(&first, false).expect("preference");
    assert!(!Worker::new(first.clone(), "0.4.63", "stable", false).enabled);
    assert!(Worker::new(second.clone(), "0.4.63", "stable", false).enabled);
    assert!(!Worker::new(second.clone(), "0.4.63", "stable", true).enabled);
    fs::write_json(
        &cache_path(&second),
        &Cache {
            channel: "stable".into(),
            latest: Some("0.4.64".into()),
            dismissed: Some("0.4.64".into()),
            next_check_at: Some(START + PERIOD),
        },
    )
    .expect("cached dismissal");
    assert!(
        Worker::new(second.clone(), "0.4.63", "stable", false)
            .snapshot(true)
            .notice
            .is_none()
    );
    assert!(
        Worker::new(second, "0.4.63-rc1", "rc", false)
            .snapshot(true)
            .notice
            .is_none()
    );
    std::fs::write(
        first.root().join("settings.yaml"),
        "update:\n  auto_check: 'off'\n",
    )
    .expect("malformed setting");
    assert!(!Worker::new(first, "0.4.63", "stable", false).enabled);
}

mod auto_upgrade_tick_tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use anyhow::{Result, bail};
    use cccc_core::upgrade::{
        GitHubAsset, GitHubRelease, SHA256SUMS_ASSET_NAME, sha256_file, sha256_hex, write_hold_file,
    };
    use cccc_daemon::session_owner::{AgentIdentity, ShutdownMode, ShutdownReport};
    use flate2::Compression;
    use flate2::write::GzEncoder;

    use crate::upgrade::engine::DaemonSnapshot;
    use crate::upgrade::systemd::{DetachedUnitSpec, SystemdJob, SystemdUnitInfo};

    fn make_tar_gz_binary(binary_bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut builder = tar::Builder::new(&mut encoder);
            let mut header = tar::Header::new_gnu();
            header.set_size(binary_bytes.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, "cccc-bin/cccc", binary_bytes)
                .expect("append cccc");
            builder.finish().expect("finish tar");
        }
        encoder.finish().expect("finish gz")
    }

    struct FakeFetcher {
        releases: Vec<GitHubRelease>,
        downloads: HashMap<String, Vec<u8>>,
        fetch_calls: AtomicUsize,
    }

    impl FakeFetcher {
        fn new(releases: Vec<GitHubRelease>, downloads: HashMap<String, Vec<u8>>) -> Self {
            Self {
                releases,
                downloads,
                fetch_calls: AtomicUsize::new(0),
            }
        }
    }

    impl ReleaseFetcher for FakeFetcher {
        fn fetch_releases(&self, _repo: &str) -> Result<Vec<GitHubRelease>> {
            self.fetch_calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.releases.clone())
        }

        fn download_bytes(&self, url: &str) -> Result<Vec<u8>> {
            self.downloads
                .get(url)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("missing fake url: {url}"))
        }
    }

    struct FakeDaemon {
        exe_path: PathBuf,
        version: Mutex<String>,
        pid: Mutex<u32>,
        next_version: String,
        stop_calls: AtomicUsize,
        notices: Mutex<Vec<(String, String, String)>>,
    }

    impl FakeDaemon {
        fn new(exe_path: PathBuf, current_version: &str, next_version: &str) -> Self {
            Self {
                exe_path,
                version: Mutex::new(current_version.to_owned()),
                pid: Mutex::new(4001),
                next_version: next_version.to_owned(),
                stop_calls: AtomicUsize::new(0),
                notices: Mutex::new(Vec::new()),
            }
        }
    }

    impl DaemonOps for FakeDaemon {
        fn snapshot(&self) -> Result<DaemonSnapshot> {
            let pid = *self.pid.lock().expect("pid lock");
            let version = self.version.lock().expect("version lock").clone();
            let binary_sha256 = sha256_file(&self.exe_path)?;
            Ok(DaemonSnapshot {
                pid,
                exe_path: self.exe_path.clone(),
                binary_sha256,
                version,
                running_agents: vec!["g_1/peer".to_owned()],
                agent_keys: vec!["g_1/peer/2026-12-18T00:00:00Z".to_owned()],
            })
        }

        fn stop_preserving_agents(
            &self,
            expected_pid: u32,
        ) -> Result<ShutdownReport, crate::daemon_lifecycle::StopFailure> {
            self.stop_calls.fetch_add(1, Ordering::SeqCst);
            let mut report = ShutdownReport::new(
                expected_pid,
                "req-auto-upgrade-test".to_owned(),
                ShutdownMode::PreserveAgents,
            );
            report.retained.push(AgentIdentity {
                group_id: "g_1".to_owned(),
                actor_id: "peer".to_owned(),
                actor_created_at: "2026-12-18T00:00:00Z".to_owned(),
                generation: None,
                owner_id: None,
            });
            Ok(report)
        }

        fn start_daemon(&self, _exe_path: &Path) -> Result<()> {
            let mut pid = self.pid.lock().expect("pid lock");
            *pid += 1;
            let mut ver = self.version.lock().expect("version lock");
            *ver = self.next_version.clone();
            Ok(())
        }

        fn wait_for_ready(&self, previous_pid: u32, _timeout: Duration) -> Result<DaemonSnapshot> {
            let snap = self.snapshot()?;
            if snap.pid == previous_pid {
                bail!("pid unchanged");
            }
            Ok(snap)
        }

        fn broadcast_notice(&self, kind: &str, title: &str, message: &str) -> Result<()> {
            self.notices.lock().expect("notices lock").push((
                kind.to_owned(),
                title.to_owned(),
                message.to_owned(),
            ));
            Ok(())
        }
    }

    struct NoopSystemd;

    impl SystemdControl for NoopSystemd {
        fn detect_unit(&self, _daemon_pid: u32) -> Option<String> {
            None
        }

        fn inspect_unit(&self, _unit: &str) -> Result<SystemdUnitInfo> {
            bail!("no systemd")
        }

        fn caller_in_unit(&self, _unit: &str) -> bool {
            false
        }

        fn list_jobs(&self) -> Result<Vec<SystemdJob>> {
            Ok(Vec::new())
        }

        fn cancel_job(&self, _job_id: &str) -> Result<()> {
            Ok(())
        }

        fn start_unit(&self, _unit: &str) -> Result<()> {
            Ok(())
        }

        fn run_detached_unit(&self, _spec: &DetachedUnitSpec) -> Result<()> {
            bail!("no detached units in tests")
        }
    }

    fn build_release_fixture(
        tag: &str,
        prerelease: bool,
        binary_bytes: &[u8],
    ) -> (GitHubRelease, HashMap<String, Vec<u8>>) {
        let asset_name = format!("cccc-{tag}-x86_64-unknown-linux-gnu.tar.gz");
        let archive = make_tar_gz_binary(binary_bytes);
        let archive_sha = sha256_hex(&archive);
        let sums = format!("{archive_sha}  {asset_name}\n").into_bytes();
        let archive_url = format!("https://example.invalid/{tag}/{asset_name}");
        let sums_url = format!("https://example.invalid/{tag}/{SHA256SUMS_ASSET_NAME}");
        let release = GitHubRelease {
            tag_name: tag.to_owned(),
            draft: false,
            prerelease,
            published_at: Some("2026-12-18T00:00:00Z".to_owned()),
            html_url: Some(format!("https://example.invalid/releases/{tag}")),
            assets: vec![
                GitHubAsset {
                    name: asset_name,
                    browser_download_url: archive_url.clone(),
                    size: Some(archive.len() as u64),
                },
                GitHubAsset {
                    name: SHA256SUMS_ASSET_NAME.to_owned(),
                    browser_download_url: sums_url.clone(),
                    size: Some(sums.len() as u64),
                },
            ],
        };
        let mut downloads = HashMap::new();
        downloads.insert(archive_url, archive);
        downloads.insert(sums_url, sums);
        (release, downloads)
    }

    #[test]
    fn auto_upgrade_is_off_by_default_and_interval_honors_hours() {
        let defaults = AutoUpgradeSettings::default();
        assert!(!defaults.enabled);
        assert_eq!(defaults.check_interval_hours, 24);
        assert_eq!(
            auto_upgrade_interval(&defaults),
            Duration::from_secs(24 * 3600)
        );
        let custom = AutoUpgradeSettings {
            check_interval_hours: 6,
            ..defaults.clone()
        };
        assert_eq!(
            auto_upgrade_interval(&custom),
            Duration::from_secs(6 * 3600)
        );
        let zero = AutoUpgradeSettings {
            check_interval_hours: 0,
            ..defaults.clone()
        };
        assert_eq!(auto_upgrade_interval(&zero), Duration::from_secs(3600));

        let temp = tempfile::tempdir().expect("tempdir");
        let home = home(&temp.path().join("home"));
        let exe = temp.path().join("cccc");
        std::fs::write(&exe, b"old-bin").expect("write bin");
        let (rel, dl) = build_release_fixture("v0.4.79", false, b"new-bin");
        let fetcher = FakeFetcher::new(vec![rel], dl);
        let daemon = FakeDaemon::new(exe, "0.4.78", "0.4.79");

        let res = run_auto_upgrade_tick(
            &home,
            &defaults,
            "linux",
            "x86_64",
            &fetcher,
            &daemon,
            &NoopSystemd,
        );
        assert_eq!(res, AutoUpgradeTickResult::Disabled);
        assert_eq!(fetcher.fetch_calls.load(Ordering::SeqCst), 0);
        assert_eq!(daemon.stop_calls.load(Ordering::SeqCst), 0);
        assert!(daemon.notices.lock().expect("notices").is_empty());
    }

    #[test]
    fn notify_only_checks_and_emits_loud_notice_without_modifying_binary() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = home(&temp.path().join("home"));
        let exe = temp.path().join("cccc");
        std::fs::write(&exe, b"old-bin").expect("write bin");
        let (rel, dl) = build_release_fixture("v0.4.79", false, b"new-bin");
        let fetcher = FakeFetcher::new(vec![rel], dl);
        let daemon = FakeDaemon::new(exe.clone(), "0.4.78", "0.4.79");
        let settings = AutoUpgradeSettings {
            enabled: true,
            mode: AutoUpgradeMode::NotifyOnly,
            ..AutoUpgradeSettings::default()
        };

        let res = run_auto_upgrade_tick(
            &home,
            &settings,
            "linux",
            "x86_64",
            &fetcher,
            &daemon,
            &NoopSystemd,
        );
        assert!(matches!(
            res,
            AutoUpgradeTickResult::Notified {
                ref current_version,
                ref target_version,
                ..
            } if current_version == "0.4.78" && target_version == "0.4.79"
        ));
        assert_eq!(daemon.stop_calls.load(Ordering::SeqCst), 0);
        assert_eq!(std::fs::read(&exe).expect("read bin"), b"old-bin");
        let notices = daemon.notices.lock().expect("notices");
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].0, "info");
        assert!(notices[0].1.contains("0.4.79"));
    }

    #[test]
    fn apply_mode_swaps_binary_and_emits_loud_notice() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = home(&temp.path().join("home"));
        let exe = temp.path().join("cccc");
        std::fs::write(&exe, b"old-bin").expect("write bin");
        let (rel, dl) = build_release_fixture("v0.4.79", false, b"new-bin");
        let fetcher = FakeFetcher::new(vec![rel], dl);
        let daemon = FakeDaemon::new(exe.clone(), "0.4.78", "0.4.79");
        let settings = AutoUpgradeSettings {
            enabled: true,
            mode: AutoUpgradeMode::Apply,
            ..AutoUpgradeSettings::default()
        };

        let res = run_auto_upgrade_tick(
            &home,
            &settings,
            "linux",
            "x86_64",
            &fetcher,
            &daemon,
            &NoopSystemd,
        );
        assert!(matches!(
            res,
            AutoUpgradeTickResult::Applied(ref outcome) if outcome.status == "applied"
                && outcome.target_version.as_deref() == Some("0.4.79")
        ));
        assert_eq!(daemon.stop_calls.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read(&exe).expect("read bin"), b"new-bin");
        let notices = daemon.notices.lock().expect("notices");
        assert_eq!(notices.len(), 1);
        assert!(notices[0].1.contains("0.4.79"));
    }

    #[test]
    fn hold_file_blocks_apply_and_emits_warning_without_touching_binary() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = home(&temp.path().join("home"));
        let paths = UpgradePaths::from_home(&home);
        write_hold_file(&paths, "maintenance freeze").expect("write hold");

        let exe = temp.path().join("cccc");
        std::fs::write(&exe, b"old-bin").expect("write bin");
        let (rel, dl) = build_release_fixture("v0.4.79", false, b"new-bin");
        let fetcher = FakeFetcher::new(vec![rel], dl);
        let daemon = FakeDaemon::new(exe.clone(), "0.4.78", "0.4.79");
        let settings = AutoUpgradeSettings {
            enabled: true,
            mode: AutoUpgradeMode::Apply,
            ..AutoUpgradeSettings::default()
        };

        let res = run_auto_upgrade_tick(
            &home,
            &settings,
            "linux",
            "x86_64",
            &fetcher,
            &daemon,
            &NoopSystemd,
        );
        assert!(matches!(
            res,
            AutoUpgradeTickResult::Held { ref reason } if reason.contains("maintenance freeze")
        ));
        assert_eq!(fetcher.fetch_calls.load(Ordering::SeqCst), 0);
        assert_eq!(daemon.stop_calls.load(Ordering::SeqCst), 0);
        assert_eq!(std::fs::read(&exe).expect("read bin"), b"old-bin");
        let notices = daemon.notices.lock().expect("notices");
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].0, "warning");
        assert!(notices[0].2.contains("maintenance freeze"));
    }

    #[test]
    fn respects_channel_and_pin_tag_selection() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = home(&temp.path().join("home"));
        let exe = temp.path().join("cccc");
        std::fs::write(&exe, b"old-bin").expect("write bin");

        let (stable_rel, mut dl) = build_release_fixture("v0.4.79", false, b"stable-bin");
        let (rc_rel, rc_dl) = build_release_fixture("v0.4.80-rc.1", true, b"rc-bin");
        // The pin must stay below v0.4.80-rc.1 so the rc channel still
        // resolves the prerelease, and above the live v0.4.78 so the pin
        // leg is not refused as a downgrade.
        let (pinned_rel, pinned_dl) = build_release_fixture("v0.4.80-alpha.1", true, b"pinned-bin");
        dl.extend(rc_dl);
        dl.extend(pinned_dl);

        let fetcher = FakeFetcher::new(vec![rc_rel, stable_rel, pinned_rel], dl);
        let daemon = FakeDaemon::new(exe, "0.4.78", "0.4.80-rc.1");

        // Channel "rc" picks the prerelease v0.4.80-rc.1.
        let rc_settings = AutoUpgradeSettings {
            enabled: true,
            mode: AutoUpgradeMode::NotifyOnly,
            channel: "rc".to_owned(),
            pin_tag: None,
            ..AutoUpgradeSettings::default()
        };
        let rc_res = run_auto_upgrade_tick(
            &home,
            &rc_settings,
            "linux",
            "x86_64",
            &fetcher,
            &daemon,
            &NoopSystemd,
        );
        assert!(matches!(
            rc_res,
            AutoUpgradeTickResult::Notified { ref target_version, .. } if target_version == "0.4.80-rc.1"
        ));

        // Explicit pin_tag overrides channel and selects v0.4.80-alpha.1.
        let pinned_settings = AutoUpgradeSettings {
            enabled: true,
            mode: AutoUpgradeMode::NotifyOnly,
            channel: "rc".to_owned(),
            pin_tag: Some("v0.4.80-alpha.1".to_owned()),
            ..AutoUpgradeSettings::default()
        };
        let pinned_res = run_auto_upgrade_tick(
            &home,
            &pinned_settings,
            "linux",
            "x86_64",
            &fetcher,
            &daemon,
            &NoopSystemd,
        );
        assert!(matches!(
            pinned_res,
            AutoUpgradeTickResult::Notified { ref target_version, .. } if target_version == "0.4.80-alpha.1"
        ));
    }
}
