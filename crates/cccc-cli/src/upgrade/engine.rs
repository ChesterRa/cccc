use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use cccc_client::DaemonClient;
use cccc_core::HomeLayout;
use cccc_core::upgrade::{
    HoldState, RollbackLatch, UpgradePaths, UpgradeRecord, check_apply_blocked, sha256_file,
    sha256_hex, write_atomic_fsync, write_atomic_fsync_preserving_mode, write_last_record,
    write_recovery_hold, write_rollback_latch,
};
use cccc_daemon::DetachedDaemon;
use cccc_daemon::session_owner::{ShutdownMode, ShutdownReport};
use chrono::Utc;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::commands::common::call;
use crate::daemon_lifecycle::{self, Receipt, StopFailure, StopIntent};
use crate::upgrade::release::{
    ReleaseFetcher, check_release, compare_versions, fetch_and_verify_release,
};
use crate::upgrade::systemd::{
    DetachedUnitSpec, SystemdControl, SystemdUnitInfo, cancel_queued_stop_or_restart_jobs,
};

pub const EXIT_OK: i32 = 0;
pub const EXIT_FAIL: i32 = 1;
pub const EXIT_DEFERRED_OR_HELD: i32 = 10;
pub const EXIT_ROLLED_BACK: i32 = 20;

const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeMode {
    Check,
    DryRun,
    Apply,
}

impl UpgradeMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::DryRun => "dry_run",
            Self::Apply => "apply",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeRequest {
    pub mode: UpgradeMode,
    pub repo: String,
    pub channel: String,
    pub requested_tag: Option<String>,
    pub os: String,
    pub arch: String,
    pub force_same_version: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeOutcome {
    pub exit_code: i32,
    pub attempt_id: String,
    pub mode: String,
    pub status: String,
    pub from_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_pid: Option<u32>,
    #[serde(default)]
    pub preserved_agents: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub systemd_unit: Option<String>,
    #[serde(default)]
    pub cancelled_jobs: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonSnapshot {
    pub pid: u32,
    pub exe_path: PathBuf,
    pub binary_sha256: String,
    pub version: String,
    /// Display names ("group_id/actor_id") of running agents.
    pub running_agents: Vec<String>,
    /// Canonical preserved-identity keys "group_id/actor_id/actor_created_at"
    /// used for health comparisons — a recreated actor reusing an id gets a
    /// different created_at and is NOT reported as preserved.
    pub agent_keys: Vec<String>,
}

pub trait DaemonOps: Send + Sync {
    fn snapshot(&self) -> Result<DaemonSnapshot>;
    fn stop_preserving_agents(&self, expected_pid: u32) -> Result<ShutdownReport, StopFailure>;
    fn start_daemon(&self, exe_path: &Path) -> Result<()>;
    fn wait_for_ready(&self, previous_pid: u32, timeout: Duration) -> Result<DaemonSnapshot>;
    fn broadcast_notice(&self, kind: &str, title: &str, message: &str) -> Result<()>;
}

pub struct LiveDaemonOps {
    home: HomeLayout,
    handle: tokio::runtime::Handle,
}

impl LiveDaemonOps {
    #[must_use]
    pub fn new(home: HomeLayout, handle: tokio::runtime::Handle) -> Self {
        Self { home, handle }
    }

    fn client(&self) -> DaemonClient {
        DaemonClient::new(self.home.clone())
    }

    fn resolve_daemon_exe(pid: u32) -> Result<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            if let Ok(path) = fs::read_link(format!("/proc/{pid}/exe")) {
                let raw = path.to_string_lossy();
                if let Some(stripped) = raw.strip_suffix(" (deleted)") {
                    return Ok(PathBuf::from(stripped));
                }
                return Ok(path);
            }
        }
        let _ = pid;
        std::env::current_exe().context("failed to resolve current cccc executable path")
    }

    /// Inventories running agents. Fail-closed: a failed `groups` or
    /// `actor_list` call is an error, never an empty/partial inventory —
    /// a silently dropped group would later be reported as preserved.
    async fn list_running_agents_async(
        client: &DaemonClient,
    ) -> Result<(Vec<String>, Vec<String>)> {
        let groups_resp = call(client, "groups", json!({}))
            .await
            .context("agent inventory failed: groups call")?;
        if !groups_resp.ok {
            bail!("agent inventory failed: groups call returned an error");
        }
        let groups = groups_resp
            .result
            .get("groups")
            .and_then(Value::as_array)
            .context("agent inventory failed: groups response has no groups array")?;
        let mut agents = Vec::new();
        let mut keys = Vec::new();
        for group in groups {
            let Some(group_id) = group.get("group_id").and_then(Value::as_str) else {
                bail!("agent inventory failed: group entry missing group_id");
            };
            let actors_resp = call(
                client,
                "actor_list",
                json!({ "group_id": group_id, "include_unread": false }),
            )
            .await
            .with_context(|| format!("agent inventory failed: actor_list for {group_id}"))?;
            if !actors_resp.ok {
                bail!("agent inventory failed: actor_list for {group_id} returned an error");
            }
            let actors = actors_resp
                .result
                .get("actors")
                .and_then(Value::as_array)
                .with_context(|| {
                    format!("agent inventory failed: actor_list for {group_id} has no actors array")
                })?;
            for actor in actors {
                let running = actor
                    .get("running")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !running {
                    continue;
                }
                let Some(actor_id) = actor.get("id").and_then(Value::as_str) else {
                    bail!("agent inventory failed: running actor in {group_id} missing id");
                };
                let created_at = actor
                    .get("created_at")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                agents.push(format!("{group_id}/{actor_id}"));
                keys.push(format!("{group_id}/{actor_id}/{created_at}"));
            }
        }
        agents.sort();
        agents.dedup();
        keys.sort();
        keys.dedup();
        Ok((agents, keys))
    }
}

impl DaemonOps for LiveDaemonOps {
    fn snapshot(&self) -> Result<DaemonSnapshot> {
        let client = self.client();
        self.handle.block_on(async {
            let ping = call(&client, "ping", json!({})).await?;
            if !ping.ok {
                bail!("daemon ping returned error");
            }
            let pid = ping
                .result
                .get("pid")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| anyhow::anyhow!("daemon ping did not return pid"))?;
            let version = ping
                .result
                .get("version")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| anyhow::anyhow!("daemon ping did not return version"))?
                .to_owned();
            let exe_path = Self::resolve_daemon_exe(pid)?;
            // Hash the live inode via /proc/<pid>/exe, not the pathname:
            // the path may already have been replaced and no longer match
            // the running (possibly deleted) executable.
            #[cfg(target_os = "linux")]
            let hash_source = PathBuf::from(format!("/proc/{pid}/exe"));
            #[cfg(not(target_os = "linux"))]
            let hash_source = exe_path.clone();
            let binary_sha256 = sha256_file(&hash_source).with_context(|| {
                format!("failed to hash daemon binary {}", hash_source.display())
            })?;
            let (running_agents, agent_keys) = Self::list_running_agents_async(&client).await?;
            Ok(DaemonSnapshot {
                pid,
                exe_path,
                binary_sha256,
                version,
                running_agents,
                agent_keys,
            })
        })
    }

    fn stop_preserving_agents(&self, expected_pid: u32) -> Result<ShutdownReport, StopFailure> {
        let client = self.client();
        let home = self.home.clone();
        self.handle.block_on(async {
            let (response, receipt) = daemon_lifecycle::stop_for_user_with_expected_pid(
                &client,
                &home,
                StopIntent::KeepAgents,
                Some(expected_pid),
            )
            .await?;
            // `response.ok` is the delivery signal: an accepted request means
            // the daemon is exiting and its pid may keep answering for a
            // moment; a refusal means the old pid legitimately still runs.
            let delivered = response.ok;
            if !response.ok {
                let detail = response
                    .error
                    .as_ref()
                    .map(|e| format!("{}: {}", e.code, e.message))
                    .unwrap_or_else(|| "unknown daemon stop error".to_owned());
                return Err(StopFailure {
                    delivered: false,
                    detail: format!("keep-agents daemon stop failed: {detail}"),
                });
            }
            match receipt {
                Receipt::Confirmed(report) => {
                    if report.daemon_pid != expected_pid {
                        return Err(StopFailure {
                            delivered,
                            detail: format!(
                                "keep-agents receipt daemon_pid mismatch: expected {expected_pid}, got {}",
                                report.daemon_pid
                            ),
                        });
                    }
                    Ok(report)
                }
                Receipt::Missing => Err(StopFailure {
                    delivered,
                    detail:
                        "keep-agents daemon stop did not produce a confirmed shutdown receipt"
                            .to_owned(),
                }),
                Receipt::NotSupported => Err(StopFailure {
                    delivered,
                    detail:
                        "running daemon does not support confirmed keep-agents shutdown receipts"
                            .to_owned(),
                }),
                Receipt::WithoutDaemon(_) => Err(StopFailure {
                    delivered: false,
                    detail:
                        "keep-agents daemon stop unexpectedly observed no running daemon".to_owned(),
                }),
            }
        })
    }

    fn start_daemon(&self, exe_path: &Path) -> Result<()> {
        let home = self.home.clone();
        let exe = exe_path.to_path_buf();
        self.handle.block_on(async {
            let _ = DetachedDaemon::new(exe, ["daemon", "run"])
                .start(&home)
                .await?;
            Ok(())
        })
    }

    fn wait_for_ready(&self, previous_pid: u32, timeout: Duration) -> Result<DaemonSnapshot> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(snap) = self.snapshot()
                && snap.pid != previous_pid
            {
                return Ok(snap);
            }
            if Instant::now() >= deadline {
                // Return the latest snapshot if reachable so caller can report stale PID clearly.
                if let Ok(snap) = self.snapshot() {
                    return Ok(snap);
                }
                bail!(
                    "timed out after {}s waiting for restarted daemon to answer",
                    timeout.as_secs()
                );
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn broadcast_notice(&self, kind: &str, title: &str, message: &str) -> Result<()> {
        let client = self.client();
        let kind = kind.to_owned();
        let title = title.to_owned();
        let message = message.to_owned();
        self.handle.block_on(async {
            let groups_resp = call(&client, "groups", json!({})).await?;
            if !groups_resp.ok {
                return Ok(());
            }
            let Some(groups) = groups_resp.result.get("groups").and_then(Value::as_array) else {
                return Ok(());
            };
            for group in groups {
                let Some(group_id) = group.get("group_id").and_then(Value::as_str) else {
                    continue;
                };
                let _ = call(
                    &client,
                    "system_notify",
                    json!({
                        "group_id": group_id,
                        "by": "system",
                        "kind": kind,
                        "title": title,
                        "message": message,
                        "to": ["@all"],
                    }),
                )
                .await;
            }
            Ok(())
        })
    }
}

pub struct UpgradeEngine<'a> {
    paths: UpgradePaths,
    fetcher: &'a dyn ReleaseFetcher,
    daemon: &'a dyn DaemonOps,
    systemd: &'a dyn SystemdControl,
    ready_timeout: Duration,
}

impl<'a> UpgradeEngine<'a> {
    #[must_use]
    pub fn new(
        paths: UpgradePaths,
        fetcher: &'a dyn ReleaseFetcher,
        daemon: &'a dyn DaemonOps,
        systemd: &'a dyn SystemdControl,
    ) -> Self {
        Self {
            paths,
            fetcher,
            daemon,
            systemd,
            ready_timeout: DEFAULT_READY_TIMEOUT,
        }
    }

    #[must_use]
    pub fn with_ready_timeout(mut self, timeout: Duration) -> Self {
        self.ready_timeout = timeout;
        self
    }

    pub fn run(&self, req: &UpgradeRequest) -> UpgradeOutcome {
        let attempt_id = uuid::Uuid::new_v4().to_string();
        match req.mode {
            UpgradeMode::Check => self.run_check(&attempt_id, req),
            UpgradeMode::DryRun => self.run_dry_run(&attempt_id, req),
            UpgradeMode::Apply => self.run_apply(&attempt_id, req),
        }
    }

    fn run_check(&self, attempt_id: &str, req: &UpgradeRequest) -> UpgradeOutcome {
        // Fail closed: never report up_to_date/available from the CLI's own
        // version when the live daemon cannot be snapshotted.
        let pre = match self.daemon.snapshot() {
            Ok(snap) => snap,
            Err(err) => {
                return UpgradeOutcome {
                    exit_code: EXIT_FAIL,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "failed".to_owned(),
                    from_version: crate::PRODUCT_VERSION.to_owned(),
                    target_version: None,
                    asset_name: None,
                    asset_sha256: None,
                    pre_pid: None,
                    post_pid: None,
                    preserved_agents: Vec::new(),
                    systemd_unit: None,
                    cancelled_jobs: Vec::new(),
                    message: format!("upgrade check failed: cannot snapshot running daemon: {err}"),
                };
            }
        };
        let from_version = pre.version.clone();
        let pre_pid = Some(pre.pid);

        match check_release(
            self.fetcher,
            &req.repo,
            &req.channel,
            req.requested_tag.as_deref(),
            &req.os,
            &req.arch,
        ) {
            Ok(candidate) => match compare_versions(&from_version, &candidate.version) {
                // A channel or pin that resolves older than the live daemon
                // is a downgrade apply would refuse — say so instead of
                // reporting it as an available upgrade.
                Ok(std::cmp::Ordering::Less) => UpgradeOutcome {
                    exit_code: EXIT_FAIL,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "failed".to_owned(),
                    from_version: from_version.clone(),
                    target_version: Some(candidate.version.clone()),
                    asset_name: Some(candidate.asset_name.clone()),
                    asset_sha256: None,
                    pre_pid,
                    post_pid: None,
                    preserved_agents: Vec::new(),
                    systemd_unit: None,
                    cancelled_jobs: Vec::new(),
                    message: format!(
                        "refusing downgrade: target version {} is older than live version {from_version}",
                        candidate.version
                    ),
                },
                Ok(ordering) => {
                    let up_to_date = ordering == std::cmp::Ordering::Equal;
                    let status = if up_to_date {
                        "up_to_date"
                    } else {
                        "available"
                    };
                    let message = if up_to_date {
                        format!("cccc is already up to date ({from_version})")
                    } else {
                        format!(
                            "upgrade available: {from_version} -> {} (asset {})",
                            candidate.version, candidate.asset_name
                        )
                    };
                    UpgradeOutcome {
                        exit_code: EXIT_OK,
                        attempt_id: attempt_id.to_owned(),
                        mode: req.mode.as_str().to_owned(),
                        status: status.to_owned(),
                        from_version,
                        target_version: Some(candidate.version.clone()),
                        asset_name: Some(candidate.asset_name.clone()),
                        asset_sha256: None,
                        pre_pid,
                        post_pid: None,
                        preserved_agents: pre.running_agents.clone(),
                        systemd_unit: self.systemd.detect_unit(pre.pid),
                        cancelled_jobs: Vec::new(),
                        message,
                    }
                }
                Err(err) => UpgradeOutcome {
                    exit_code: EXIT_FAIL,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "failed".to_owned(),
                    from_version,
                    target_version: Some(candidate.version.clone()),
                    asset_name: Some(candidate.asset_name.clone()),
                    asset_sha256: None,
                    pre_pid,
                    post_pid: None,
                    preserved_agents: Vec::new(),
                    systemd_unit: None,
                    cancelled_jobs: Vec::new(),
                    message: format!("failed to compare versions: {err}"),
                },
            },
            Err(err) => UpgradeOutcome {
                exit_code: EXIT_FAIL,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "failed".to_owned(),
                from_version,
                target_version: None,
                asset_name: None,
                asset_sha256: None,
                pre_pid,
                post_pid: None,
                preserved_agents: Vec::new(),
                systemd_unit: None,
                cancelled_jobs: Vec::new(),
                message: format!("upgrade check failed: {err}"),
            },
        }
    }

    fn run_dry_run(&self, attempt_id: &str, req: &UpgradeRequest) -> UpgradeOutcome {
        let pre = match self.daemon.snapshot() {
            Ok(snap) => snap,
            Err(err) => {
                return UpgradeOutcome {
                    exit_code: EXIT_FAIL,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "failed".to_owned(),
                    from_version: crate::PRODUCT_VERSION.to_owned(),
                    target_version: None,
                    asset_name: None,
                    asset_sha256: None,
                    pre_pid: None,
                    post_pid: None,
                    preserved_agents: Vec::new(),
                    systemd_unit: None,
                    cancelled_jobs: Vec::new(),
                    message: format!("dry-run failed: cannot snapshot running daemon: {err}"),
                };
            }
        };
        let from_version = pre.version.clone();
        let pre_pid = Some(pre.pid);
        let systemd_unit = self.systemd.detect_unit(pre.pid);

        if let Some(reason) = check_apply_blocked(&self.paths) {
            return UpgradeOutcome {
                exit_code: EXIT_DEFERRED_OR_HELD,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "held".to_owned(),
                from_version,
                target_version: None,
                asset_name: None,
                asset_sha256: None,
                pre_pid,
                post_pid: None,
                preserved_agents: pre.running_agents.clone(),
                systemd_unit,
                cancelled_jobs: Vec::new(),
                message: reason,
            };
        }

        match fetch_and_verify_release(
            self.fetcher,
            &req.repo,
            &req.channel,
            req.requested_tag.as_deref(),
            &req.os,
            &req.arch,
        ) {
            Ok(verified) => UpgradeOutcome {
                exit_code: EXIT_OK,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "dry_run".to_owned(),
                from_version,
                target_version: Some(verified.version.clone()),
                asset_name: Some(verified.asset_name.clone()),
                asset_sha256: Some(verified.asset_sha256.clone()),
                pre_pid,
                post_pid: None,
                preserved_agents: pre.running_agents.clone(),
                systemd_unit,
                cancelled_jobs: Vec::new(),
                message: format!(
                    "dry-run verified {} ({}, sha256={}); no files modified",
                    verified.version, verified.asset_name, verified.asset_sha256
                ),
            },
            Err(err) => UpgradeOutcome {
                exit_code: EXIT_FAIL,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "failed".to_owned(),
                from_version,
                target_version: None,
                asset_name: None,
                asset_sha256: None,
                pre_pid,
                post_pid: None,
                preserved_agents: Vec::new(),
                systemd_unit,
                cancelled_jobs: Vec::new(),
                message: format!("dry-run verification failed: {err}"),
            },
        }
    }

    fn run_apply(&self, attempt_id: &str, req: &UpgradeRequest) -> UpgradeOutcome {
        if let Err(err) = self.paths.ensure_dirs() {
            return self.simple_failure(
                attempt_id,
                req,
                crate::PRODUCT_VERSION.to_owned(),
                format!("failed to prepare upgrade directories: {err}"),
            );
        }

        // 1. Acquire exclusive upgrade lock.
        let lock_file = match OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&self.paths.lock_file)
        {
            Ok(f) => f,
            Err(err) => {
                return self.simple_failure(
                    attempt_id,
                    req,
                    crate::PRODUCT_VERSION.to_owned(),
                    format!("failed to open upgrade lock file: {err}"),
                );
            }
        };
        if let Err(err) = lock_file.try_lock_exclusive() {
            // Only genuine contention means another attempt holds the lock;
            // any other I/O error is a real failure, not a busy signal.
            if upgrade_lock_contended(&err) {
                return UpgradeOutcome {
                    exit_code: EXIT_DEFERRED_OR_HELD,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "held".to_owned(),
                    from_version: crate::PRODUCT_VERSION.to_owned(),
                    target_version: None,
                    asset_name: None,
                    asset_sha256: None,
                    pre_pid: None,
                    post_pid: None,
                    preserved_agents: Vec::new(),
                    systemd_unit: None,
                    cancelled_jobs: Vec::new(),
                    message: "another upgrade attempt already holds upgrade.lock".to_owned(),
                };
            }
            return self.simple_failure(
                attempt_id,
                req,
                crate::PRODUCT_VERSION.to_owned(),
                format!("failed to acquire upgrade lock: {err}"),
            );
        }
        let _lock_guard = lock_file;

        // 2. Check hold / recovery-hold / rollback-latch before apply.
        if let Some(reason) = check_apply_blocked(&self.paths) {
            let mut outcome = UpgradeOutcome {
                exit_code: EXIT_DEFERRED_OR_HELD,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "held".to_owned(),
                from_version: crate::PRODUCT_VERSION.to_owned(),
                target_version: None,
                asset_name: None,
                asset_sha256: None,
                pre_pid: None,
                post_pid: None,
                preserved_agents: Vec::new(),
                systemd_unit: None,
                cancelled_jobs: Vec::new(),
                message: reason,
            };
            self.persist_record(&mut outcome);
            return outcome;
        }

        // 3. Snapshot live daemon.
        let mut pre = match self.daemon.snapshot() {
            Ok(snap) => snap,
            Err(err) => {
                let mut outcome = self.simple_failure(
                    attempt_id,
                    req,
                    crate::PRODUCT_VERSION.to_owned(),
                    format!("failed to snapshot running daemon: {err}"),
                );
                self.persist_record(&mut outcome);
                return outcome;
            }
        };

        // 4. Detect systemd unit (never calling systemctl stop).
        let systemd_unit = self.systemd.detect_unit(pre.pid);
        let unit_info: Option<SystemdUnitInfo> = systemd_unit
            .as_deref()
            .and_then(|unit| self.systemd.inspect_unit(unit).ok());
        let caller_inside_unit = systemd_unit
            .as_deref()
            .is_some_and(|unit| self.systemd.caller_in_unit(unit));
        // An updater running inside the daemon's own unit cgroup is killed by
        // KillMode=control-group/mixed when the daemon exits for the swap, and
        // a Restart=always unit can race the swap onto the pre-swap binary.
        // Hand the apply to a detached transient unit outside that cgroup.
        let self_inside_dangerous_cgroup = caller_inside_unit
            && unit_info
                .as_ref()
                .is_none_or(|info| matches!(info.kill_mode.as_str(), "control-group" | "mixed"));
        if self_inside_dangerous_cgroup {
            // Release upgrade.lock so the detached child can take it.
            drop(_lock_guard);
            return self.run_apply_detached(
                attempt_id,
                req,
                systemd_unit.as_deref(),
                unit_info.as_ref(),
            );
        }

        // Supported unit shape: the unit's MainPID must be the daemon
        // itself. A supervising ExecStart that spawns the daemon leaves
        // MainPID on the supervisor — the stop/swap/restart flow cannot
        // manage that shape, so hold before touching anything instead of
        // discovering it after the swap and rolling back.
        if let Some(info) = unit_info.as_ref()
            && info.main_pid != 0
            && info.main_pid != pre.pid
        {
            let mut outcome = UpgradeOutcome {
                exit_code: EXIT_DEFERRED_OR_HELD,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "held".to_owned(),
                from_version: pre.version.clone(),
                target_version: None,
                asset_name: None,
                asset_sha256: None,
                pre_pid: Some(pre.pid),
                post_pid: None,
                preserved_agents: pre.running_agents.clone(),
                systemd_unit,
                cancelled_jobs: Vec::new(),
                message: format!(
                    "systemd unit {} MainPID {} is not the daemon pid {}; unsupported unit shape",
                    info.unit, info.main_pid, pre.pid
                ),
            };
            self.persist_record(&mut outcome);
            return outcome;
        }
        let pre_n_restarts = unit_info.as_ref().map(|info| info.n_restarts);

        // 5. Fetch & verify release BEFORE touching disk.
        let verified = match fetch_and_verify_release(
            self.fetcher,
            &req.repo,
            &req.channel,
            req.requested_tag.as_deref(),
            &req.os,
            &req.arch,
        ) {
            Ok(v) => v,
            Err(err) => {
                let mut outcome = UpgradeOutcome {
                    exit_code: EXIT_FAIL,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "failed".to_owned(),
                    from_version: pre.version.clone(),
                    target_version: None,
                    asset_name: None,
                    asset_sha256: None,
                    pre_pid: Some(pre.pid),
                    post_pid: None,
                    preserved_agents: pre.running_agents.clone(),
                    systemd_unit,
                    cancelled_jobs: Vec::new(),
                    message: format!("release verification failed (binary untouched): {err}"),
                };
                self.persist_record(&mut outcome);
                return outcome;
            }
        };

        if !req.force_same_version && verified.version == pre.version {
            let mut outcome = UpgradeOutcome {
                exit_code: EXIT_OK,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "up_to_date".to_owned(),
                from_version: pre.version.clone(),
                target_version: Some(verified.version.clone()),
                asset_name: Some(verified.asset_name.clone()),
                asset_sha256: Some(verified.asset_sha256.clone()),
                pre_pid: Some(pre.pid),
                post_pid: Some(pre.pid),
                preserved_agents: pre.running_agents.clone(),
                systemd_unit,
                cancelled_jobs: Vec::new(),
                message: format!("cccc is already running target version {}", pre.version),
            };
            self.persist_record(&mut outcome);
            return outcome;
        }

        // Refuse any target below the live version: a stale pin or an
        // older published build must never replace a newer running daemon.
        // When either version cannot be parsed the ordering is unknown —
        // refuse rather than guess.
        let live_ver = semver::Version::parse(pre.version.trim_start_matches('v'));
        let target_ver = semver::Version::parse(verified.version.trim_start_matches('v'));
        let refuse_reason = match (&live_ver, &target_ver) {
            (Ok(live), Ok(target)) if target < live => Some(format!(
                "refusing downgrade: live {} is newer than target {}",
                pre.version, verified.version
            )),
            (Ok(_), Ok(_)) => None,
            _ => Some(format!(
                "refusing upgrade: cannot order live version {} against target {}",
                pre.version, verified.version
            )),
        };
        if let Some(reason) = refuse_reason {
            let mut outcome = UpgradeOutcome {
                exit_code: EXIT_FAIL,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "failed".to_owned(),
                from_version: pre.version.clone(),
                target_version: Some(verified.version.clone()),
                asset_name: Some(verified.asset_name.clone()),
                asset_sha256: Some(verified.asset_sha256.clone()),
                pre_pid: Some(pre.pid),
                post_pid: None,
                preserved_agents: pre.running_agents.clone(),
                systemd_unit,
                cancelled_jobs: Vec::new(),
                message: reason,
            };
            self.persist_record(&mut outcome);
            return outcome;
        }

        // 6. Backup prior binary with fsync + SHA-256 readback.
        let backup_path = self
            .paths
            .backup_dir
            .join(format!("cccc.prev.{attempt_id}"));
        if let Err(err) = backup_binary(&pre.exe_path, &backup_path, &pre.binary_sha256) {
            let mut outcome = UpgradeOutcome {
                exit_code: EXIT_FAIL,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "failed".to_owned(),
                from_version: pre.version.clone(),
                target_version: Some(verified.version.clone()),
                asset_name: Some(verified.asset_name.clone()),
                asset_sha256: Some(verified.asset_sha256.clone()),
                pre_pid: Some(pre.pid),
                post_pid: None,
                preserved_agents: pre.running_agents.clone(),
                systemd_unit,
                cancelled_jobs: Vec::new(),
                message: format!("failed to back up prior binary: {err}"),
            };
            self.persist_record(&mut outcome);
            return outcome;
        }

        // 6b. Re-baseline immediately before the stop window: a manual
        // restart or crash+Restart=always during the download may have
        // replaced the daemon. Never stop a successor against a stale
        // snapshot — if identity-defining fields changed, refuse and let
        // the caller retry against the new baseline.
        let fresh = match self.daemon.snapshot() {
            Ok(snap) => snap,
            Err(err) => {
                let mut outcome = self.simple_failure(
                    attempt_id,
                    req,
                    pre.version.clone(),
                    format!("daemon became unreachable during upgrade: {err}"),
                );
                self.persist_record(&mut outcome);
                return outcome;
            }
        };
        if fresh.pid != pre.pid
            || fresh.binary_sha256 != pre.binary_sha256
            || fresh.version != pre.version
        {
            let mut outcome = UpgradeOutcome {
                exit_code: EXIT_FAIL,
                attempt_id: attempt_id.to_owned(),
                mode: req.mode.as_str().to_owned(),
                status: "failed".to_owned(),
                from_version: fresh.version.clone(),
                target_version: Some(verified.version.clone()),
                asset_name: Some(verified.asset_name.clone()),
                asset_sha256: Some(verified.asset_sha256.clone()),
                pre_pid: Some(fresh.pid),
                post_pid: None,
                preserved_agents: fresh.running_agents.clone(),
                systemd_unit,
                cancelled_jobs: Vec::new(),
                message: format!(
                    "daemon changed during upgrade download (pid {} -> {}, version {} -> {}); retry the upgrade",
                    pre.pid, fresh.pid, pre.version, fresh.version
                ),
            };
            self.persist_record(&mut outcome);
            return outcome;
        }
        // Same daemon process: adopt the freshest agent inventory so
        // post-swap health compares against current truth.
        pre.running_agents = fresh.running_agents;
        pre.agent_keys = fresh.agent_keys;

        let expected_bin_sha = sha256_hex(&verified.binary_bytes);

        // Under Restart=always the keep-agents exit makes systemd respawn the
        // daemon immediately, exec'ing whatever binary is on disk at that
        // moment. Swap BEFORE the stop so the respawn already runs the new
        // binary; swapping afterwards races the respawn onto the old one and
        // post-swap health rolls the upgrade back. Any abort path restores
        // the backup, so a failed stop still returns to the old binary.
        let mut swapped_before_stop = false;
        if unit_info
            .as_ref()
            .is_some_and(|info| info.restart_policy == "always")
        {
            if let Err(err) =
                swap_binary_atomic(&pre.exe_path, &verified.binary_bytes, &expected_bin_sha)
            {
                let mut outcome = UpgradeOutcome {
                    exit_code: EXIT_FAIL,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "failed".to_owned(),
                    from_version: pre.version.clone(),
                    target_version: Some(verified.version.clone()),
                    asset_name: Some(verified.asset_name.clone()),
                    asset_sha256: Some(verified.asset_sha256.clone()),
                    pre_pid: Some(pre.pid),
                    post_pid: None,
                    preserved_agents: pre.running_agents.clone(),
                    systemd_unit,
                    cancelled_jobs: Vec::new(),
                    message: format!("atomic binary swap before stop failed: {err}"),
                };
                self.persist_record(&mut outcome);
                return outcome;
            }
            swapped_before_stop = true;
        }

        // 7. Stop ONLY the daemon via keep-agents (ShutdownMode::PreserveAgents).
        let stop_report = match self.daemon.stop_preserving_agents(pre.pid) {
            Ok(report) => report,
            Err(err) => {
                let delivered = err.delivered;
                return self.abort_apply(
                    attempt_id,
                    req,
                    &pre,
                    &verified,
                    &backup_path,
                    systemd_unit,
                    delivered,
                    format!("keep-agents daemon stop failed: {err}"),
                );
            }
        };

        if let Err(err) = validate_keep_agents_report(&stop_report, &pre) {
            return self.abort_apply(
                attempt_id,
                req,
                &pre,
                &verified,
                &backup_path,
                systemd_unit,
                true,
                format!("keep-agents shutdown validation failed: {err}"),
            );
        }

        // Suppress Restart=always from racing the swap onto the pre-swap
        // binary: cancel any queued stop/restart job for the unit. Never
        // `systemctl stop` here — preserved agents may still be inside the
        // unit cgroup and a control-group stop would kill them. Best-effort:
        // post-swap health checks and rollback still cover a lost race.
        self.suppress_pending_unit_jobs(systemd_unit.as_deref());

        // 8. Atomic in-place binary swap with fsync + SHA-256 readback.
        // Under Restart=always this already happened before the stop so the
        // systemd respawn execs the new binary.
        if !swapped_before_stop
            && let Err(err) =
                swap_binary_atomic(&pre.exe_path, &verified.binary_bytes, &expected_bin_sha)
        {
            return self.abort_apply(
                attempt_id,
                req,
                &pre,
                &verified,
                &backup_path,
                systemd_unit,
                true,
                format!("atomic binary swap failed: {err}"),
            );
        }

        // 9. Restart daemon ONLY (never calling systemctl stop).
        if let Err(err) = self.restart_daemon_only(&pre.exe_path, systemd_unit.as_deref()) {
            return self.rollback_after_failure(
                attempt_id,
                req,
                &pre,
                &verified,
                &backup_path,
                systemd_unit,
                format!("daemon restart after swap failed: {err}"),
            );
        }

        // 10. Post-swap health check.
        let health = self.verify_post_swap_health(
            &pre,
            &verified.version,
            &expected_bin_sha,
            systemd_unit.as_deref(),
            pre_n_restarts,
        );
        match health {
            Ok(post) => {
                let mut outcome = UpgradeOutcome {
                    exit_code: EXIT_OK,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "applied".to_owned(),
                    from_version: pre.version.clone(),
                    target_version: Some(verified.version.clone()),
                    asset_name: Some(verified.asset_name.clone()),
                    asset_sha256: Some(verified.asset_sha256.clone()),
                    pre_pid: Some(pre.pid),
                    post_pid: Some(post.pid),
                    preserved_agents: post.running_agents.clone(),
                    systemd_unit,
                    cancelled_jobs: Vec::new(),
                    message: format!(
                        "upgraded cccc {} -> {} (pid {} -> {}, preserved {} agents)",
                        pre.version,
                        verified.version,
                        pre.pid,
                        post.pid,
                        pre.running_agents.len()
                    ),
                };
                self.persist_record(&mut outcome);
                let _ = self.daemon.broadcast_notice(
                    "info",
                    &format!("CCCC upgraded to {}", verified.version),
                    &outcome.message,
                );
                outcome
            }
            Err(health_err) => self.rollback_after_failure(
                attempt_id,
                req,
                &pre,
                &verified,
                &backup_path,
                systemd_unit,
                health_err.to_string(),
            ),
        }
    }

    /// Runs `cccc upgrade --apply` in a transient systemd unit outside the
    /// caller's cgroup, then returns the child's recorded outcome. Used when
    /// the caller itself lives inside the daemon unit's cgroup.
    fn run_apply_detached(
        &self,
        attempt_id: &str,
        req: &UpgradeRequest,
        daemon_unit: Option<&str>,
        unit_info: Option<&SystemdUnitInfo>,
    ) -> UpgradeOutcome {
        let failed = |message: String| UpgradeOutcome {
            exit_code: EXIT_FAIL,
            attempt_id: attempt_id.to_owned(),
            mode: req.mode.as_str().to_owned(),
            status: "failed".to_owned(),
            from_version: crate::PRODUCT_VERSION.to_owned(),
            target_version: None,
            asset_name: None,
            asset_sha256: None,
            pre_pid: None,
            post_pid: None,
            preserved_agents: Vec::new(),
            systemd_unit: daemon_unit.map(str::to_owned),
            cancelled_jobs: Vec::new(),
            message,
        };
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(err) => {
                return failed(format!(
                    "cannot locate cccc binary for detached upgrade: {err}"
                ));
            }
        };
        let mut argv = vec![
            exe.to_string_lossy().into_owned(),
            "upgrade".to_owned(),
            "--apply".to_owned(),
            "--json".to_owned(),
        ];
        if let Some(tag) = &req.requested_tag {
            argv.push("--version".to_owned());
            argv.push(tag.clone());
        }
        argv.push("--repo".to_owned());
        argv.push(req.repo.clone());
        // channel/os/arch are not CLI flags: the child re-reads the same
        // settings and target triple, so they stay identical.

        let outcome_path = self
            .paths
            .root
            .join(format!("detached-{attempt_id}.outcome.json"));
        let cccc_home = self
            .paths
            .root
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.paths.root.clone());
        let mut env = vec![
            (
                "CCCC_HOME".to_owned(),
                cccc_home.to_string_lossy().into_owned(),
            ),
            (
                "CCCC_UPGRADE_OUTCOME_FILE".to_owned(),
                outcome_path.to_string_lossy().into_owned(),
            ),
        ];
        if let Ok(api_base) = std::env::var(crate::commands::upgrade::ENV_UPGRADE_API_BASE_URL) {
            let trimmed = api_base.trim();
            if !trimmed.is_empty() {
                env.push((
                    crate::commands::upgrade::ENV_UPGRADE_API_BASE_URL.to_owned(),
                    trimmed.to_owned(),
                ));
            }
        }
        let unit_suffix: String = attempt_id.chars().take(8).collect();
        let spec = DetachedUnitSpec {
            name: format!("cccc-upgrade-{unit_suffix}"),
            user_manager: unit_info.is_some_and(|info| info.control_group.contains("/user.slice/")),
            run_as_user: unit_info.and_then(|info| {
                let user = info.user.trim();
                (!user.is_empty() && user != "root").then(|| user.to_owned())
            }),
            env,
            argv,
        };
        let spawn_result = self.systemd.run_detached_unit(&spec);
        // `systemd-run --wait` returns only after the unit finished, so the
        // outcome file is complete (or absent) here; consume it either way.
        let recorded = fs::read_to_string(&outcome_path)
            .ok()
            .and_then(|text| serde_json::from_str::<UpgradeOutcome>(&text).ok());
        let _ = fs::remove_file(&outcome_path);
        if let Some(outcome) = recorded {
            return outcome;
        }
        match spawn_result {
            Err(err) => failed(format!(
                "detached upgrade unit {} failed before recording an outcome: {err}",
                spec.name
            )),
            Ok(()) => failed(format!(
                "detached upgrade unit {} finished without an outcome record; inspect its journal",
                spec.name
            )),
        }
    }

    /// Shared abort path for failures after the keep-agents stop window
    /// opened (stop error/lost confirmation, invalid report, swap error).
    /// The daemon may already be down and the binary may be half-swapped:
    /// always attempt restore + restart, and never discard those errors —
    /// a host left down is the worst outcome. `stop_delivered` records
    /// whether the pre-stop daemon may have accepted the shutdown request:
    /// when it did, the old pid can still answer while exiting, so a
    /// "recovered" daemon reporting that same pid is not a recovery.
    #[allow(clippy::too_many_arguments)]
    fn abort_apply(
        &self,
        attempt_id: &str,
        req: &UpgradeRequest,
        pre: &DaemonSnapshot,
        verified: &crate::upgrade::release::VerifiedRelease,
        backup_path: &Path,
        systemd_unit: Option<String>,
        stop_delivered: bool,
        failure_reason: String,
    ) -> UpgradeOutcome {
        let cancelled = self.cancel_systemd_jobs(systemd_unit.as_deref());
        let restore = restore_binary_atomic(backup_path, &pre.exe_path, &pre.binary_sha256);
        let restart = self
            .restart_daemon_only(&pre.exe_path, systemd_unit.as_deref())
            .and_then(|()| {
                let restored = self.daemon.wait_for_ready(0, self.ready_timeout)?;
                if stop_delivered && restored.pid == pre.pid {
                    bail!(
                        "recovered daemon still reports the pre-stop pid {}",
                        pre.pid
                    );
                }
                // A Restart=always respawn may have exec'd the NEW binary
                // before the restore rewrote the old one: the live daemon
                // must run the restored bytes or the next restart silently
                // downgrades over an unverified process.
                if restored.binary_sha256 != pre.binary_sha256 {
                    bail!(
                        "restored live daemon binary sha256 mismatch: expected {}, got {}",
                        pre.binary_sha256,
                        restored.binary_sha256
                    );
                }
                if let Some(unit) = systemd_unit.as_deref() {
                    let unit_info = self.systemd.inspect_unit(unit)?;
                    verify_restarted_unit(&unit_info, unit, restored.pid)?;
                }
                Ok(())
            });
        let recovery = match (&restore, &restart) {
            (Ok(()), Ok(())) => None,
            _ => {
                let detail = format!(
                    "restore: {}; restart: {}",
                    match &restore {
                        Ok(()) => "ok".to_owned(),
                        Err(err) => err.to_string(),
                    },
                    match &restart {
                        Ok(()) => "ok".to_owned(),
                        Err(err) => err.to_string(),
                    },
                );
                let hold = HoldState {
                    reason: format!(
                        "upgrade aborted ({failure_reason}) and daemon recovery failed ({detail})"
                    ),
                    created_at: Utc::now().to_rfc3339(),
                    attempt_id: Some(attempt_id.to_owned()),
                    failed_version: Some(verified.version.clone()),
                    details: Some(detail.clone()),
                };
                let hold_err = write_recovery_hold(&self.paths, &hold).err();
                Some(match hold_err {
                    Some(err) => format!("{detail}; failed to write recovery hold: {err}"),
                    None => detail,
                })
            }
        };
        let message = match &recovery {
            Some(detail) => {
                format!("{failure_reason}; recovery incomplete ({detail}) — host may be down")
            }
            None => failure_reason,
        };
        let mut outcome = UpgradeOutcome {
            exit_code: EXIT_FAIL,
            attempt_id: attempt_id.to_owned(),
            mode: req.mode.as_str().to_owned(),
            status: "failed".to_owned(),
            from_version: pre.version.clone(),
            target_version: Some(verified.version.clone()),
            asset_name: Some(verified.asset_name.clone()),
            asset_sha256: Some(verified.asset_sha256.clone()),
            pre_pid: Some(pre.pid),
            post_pid: None,
            preserved_agents: pre.running_agents.clone(),
            systemd_unit,
            cancelled_jobs: cancelled,
            message,
        };
        self.persist_record(&mut outcome);
        outcome
    }

    fn restart_daemon_only(&self, exe_path: &Path, systemd_unit: Option<&str>) -> Result<()> {
        if let Some(unit) = systemd_unit {
            // Under systemd (especially Restart=always + KillMode=control-group),
            // never call `systemctl stop`. Re-inspect the unit; only call
            // `systemctl start` if inactive/failed. A failed reinspection
            // must NOT reuse stale state — assume the unit needs a start so
            // a down daemon is never left down (`start` on an active unit
            // is a harmless no-op).
            let needs_start = self
                .systemd
                .inspect_unit(unit)
                .map(|info| {
                    matches!(
                        info.active_state.as_str(),
                        "inactive" | "failed" | "deactivating" | ""
                    )
                })
                .unwrap_or(true);
            if needs_start {
                self.systemd.start_unit(unit)?;
            }
            return Ok(());
        }
        self.daemon.start_daemon(exe_path)
    }

    fn verify_post_swap_health(
        &self,
        pre: &DaemonSnapshot,
        target_version: &str,
        expected_binary_sha256: &str,
        systemd_unit: Option<&str>,
        pre_n_restarts: Option<u32>,
    ) -> Result<DaemonSnapshot> {
        let post = self.daemon.wait_for_ready(pre.pid, self.ready_timeout)?;
        if post.pid == pre.pid {
            bail!(
                "post-swap health check failed: daemon PID did not change (still {})",
                post.pid
            );
        }
        if post.version != target_version {
            bail!(
                "post-swap health check failed: expected version {target_version}, got {}",
                post.version
            );
        }
        // The restarted daemon must be executing the swapped binary: its
        // live /proc/<pid>/exe hash must equal the verified release bytes.
        if post.binary_sha256 != expected_binary_sha256 {
            bail!(
                "post-swap health check failed: daemon binary sha256 {} does not match expected {expected_binary_sha256}",
                post.binary_sha256
            );
        }
        let post_keys: BTreeSet<&str> = post.agent_keys.iter().map(String::as_str).collect();
        let missing: Vec<&str> = pre
            .agent_keys
            .iter()
            .map(String::as_str)
            .filter(|key| !post_keys.contains(key))
            .collect();
        if !missing.is_empty() {
            bail!(
                "post-swap health check failed: preserved agents missing after restart: {}",
                missing.join(", ")
            );
        }
        if let Some(unit) = systemd_unit {
            let post_unit = self.systemd.inspect_unit(unit)?;
            // NRestarts counts automatic restarts and is cumulative for the
            // unit's lifetime, so an absolute zero check fails on any unit
            // that has ever restarted — and on Restart=always units the
            // daemon's own exit legitimately produces one auto-restart.
            // Compare against the pre-swap baseline instead: more than one
            // additional restart inside the window means the unit is
            // flapping. Without a baseline, keep the strict zero check.
            let restarts_ok = match pre_n_restarts {
                Some(pre_restarts) => post_unit.n_restarts <= pre_restarts.saturating_add(1),
                None => post_unit.n_restarts == 0,
            };
            if !restarts_ok {
                bail!(
                    "post-swap health check failed: systemd unit {unit} NRestarts={} (pre-swap {})",
                    post_unit.n_restarts,
                    pre_n_restarts
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "unknown".to_owned())
                );
            }
            verify_restarted_unit(&post_unit, unit, post.pid)
                .map_err(|err| anyhow::anyhow!("post-swap health check failed: {err}"))?;
        }
        Ok(post)
    }

    #[allow(clippy::too_many_arguments)]
    fn rollback_after_failure(
        &self,
        attempt_id: &str,
        req: &UpgradeRequest,
        pre: &DaemonSnapshot,
        verified: &crate::upgrade::release::VerifiedRelease,
        backup_path: &Path,
        systemd_unit: Option<String>,
        failure_reason: String,
    ) -> UpgradeOutcome {
        let cancelled = self.cancel_systemd_jobs(systemd_unit.as_deref());

        // Best-effort keep-agents stop of the unhealthy daemon before
        // restoring the binary — but never silently: if a daemon was
        // reachable and the stop failed, the restore chain must fail so a
        // recovery hold is written instead of restarting over a live daemon.
        let current = self.daemon.snapshot().ok();
        let stopped_pid = current.as_ref().map(|snap| snap.pid);
        let pre_stop = match &current {
            Some(snap) => self
                .daemon
                .stop_preserving_agents(snap.pid)
                .map(|_| ())
                .map_err(anyhow::Error::new),
            None => Ok(()),
        };

        let restore_result = pre_stop
            .and_then(|()| restore_binary_atomic(backup_path, &pre.exe_path, &pre.binary_sha256))
            .and_then(|()| self.restart_daemon_only(&pre.exe_path, systemd_unit.as_deref()))
            .and_then(|()| {
                let restored = self.daemon.wait_for_ready(0, self.ready_timeout)?;
                // Do not accept the very daemon we just stopped: a healthy
                // rollback must be a new process, not the stale survivor.
                if let Some(old_pid) = stopped_pid
                    && restored.pid == old_pid
                {
                    bail!("restored daemon still reports stopped PID {old_pid}");
                }
                let disk_sha = sha256_file(&pre.exe_path)?;
                if disk_sha != pre.binary_sha256 {
                    bail!(
                        "restored binary digest mismatch: expected {}, got {disk_sha}",
                        pre.binary_sha256
                    );
                }
                if restored.version != pre.version {
                    bail!(
                        "restored daemon version mismatch: expected {}, got {}",
                        pre.version,
                        restored.version
                    );
                }
                if restored.binary_sha256 != pre.binary_sha256 {
                    bail!(
                        "restored live daemon binary sha256 mismatch: expected {}, got {}",
                        pre.binary_sha256,
                        restored.binary_sha256
                    );
                }
                if let Some(unit) = systemd_unit.as_deref() {
                    let post_unit = self.systemd.inspect_unit(unit)?;
                    verify_restarted_unit(&post_unit, unit, restored.pid)?;
                }
                Ok(restored)
            });

        let now = Utc::now().to_rfc3339();
        match restore_result {
            Ok(restored) => {
                let latch = RollbackLatch {
                    reason: failure_reason.clone(),
                    created_at: now,
                    attempt_id: attempt_id.to_owned(),
                    from_version: pre.version.clone(),
                    failed_version: verified.version.clone(),
                    restored_sha256: Some(pre.binary_sha256.clone()),
                };
                let latch_err = write_rollback_latch(&self.paths, &latch).err();
                // The latch is what stops the next run from retrying the
                // release that just failed — a rollback that cannot record
                // it is a failure, not a rolled_back success.
                let (exit_code, rollback_msg) = match &latch_err {
                    None => (
                        EXIT_ROLLED_BACK,
                        format!(
                            "rolled back to {} after upgrade to {} failed: {failure_reason}",
                            pre.version, verified.version
                        ),
                    ),
                    Some(err) => (
                        EXIT_FAIL,
                        format!(
                            "rolled back to {} after upgrade to {} failed: {failure_reason}; failed to persist rollback latch: {err}",
                            pre.version, verified.version
                        ),
                    ),
                };

                let mut outcome = UpgradeOutcome {
                    exit_code,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "rolled_back".to_owned(),
                    from_version: pre.version.clone(),
                    target_version: Some(verified.version.clone()),
                    asset_name: Some(verified.asset_name.clone()),
                    asset_sha256: Some(verified.asset_sha256.clone()),
                    pre_pid: Some(pre.pid),
                    post_pid: Some(restored.pid),
                    preserved_agents: restored.running_agents.clone(),
                    systemd_unit,
                    cancelled_jobs: cancelled,
                    message: rollback_msg,
                };
                self.persist_record(&mut outcome);
                let _ = self.daemon.broadcast_notice(
                    "error",
                    &format!("CCCC upgrade to {} rolled back", verified.version),
                    &outcome.message,
                );
                outcome
            }
            Err(restore_err) => {
                let hold = HoldState {
                    reason: format!(
                        "upgrade failed ({failure_reason}) and rollback restore failed ({restore_err})"
                    ),
                    created_at: now,
                    attempt_id: Some(attempt_id.to_owned()),
                    failed_version: Some(verified.version.clone()),
                    details: Some(restore_err.to_string()),
                };
                let hold_err = write_recovery_hold(&self.paths, &hold).err();
                let mut hold_reason = hold.reason.clone();
                if let Some(err) = &hold_err {
                    hold_reason = format!("{hold_reason}; failed to persist recovery hold: {err}");
                }

                let mut outcome = UpgradeOutcome {
                    exit_code: EXIT_FAIL,
                    attempt_id: attempt_id.to_owned(),
                    mode: req.mode.as_str().to_owned(),
                    status: "failed".to_owned(),
                    from_version: pre.version.clone(),
                    target_version: Some(verified.version.clone()),
                    asset_name: Some(verified.asset_name.clone()),
                    asset_sha256: Some(verified.asset_sha256.clone()),
                    pre_pid: Some(pre.pid),
                    post_pid: None,
                    preserved_agents: pre.running_agents.clone(),
                    systemd_unit,
                    cancelled_jobs: cancelled,
                    message: hold_reason,
                };
                self.persist_record(&mut outcome);
                let _ = self.daemon.broadcast_notice(
                    "error",
                    &format!("CCCC upgrade recovery hold ({})", verified.version),
                    &outcome.message,
                );
                outcome
            }
        }
    }

    /// Cancels queued `stop`/`restart` jobs for `unit` until none remain
    /// (bounded). Used after a keep-agents shutdown to keep `Restart=always`
    /// from restarting the daemon onto the pre-swap binary mid-upgrade.
    fn suppress_pending_unit_jobs(&self, systemd_unit: Option<&str>) {
        let Some(unit) = systemd_unit else {
            return;
        };
        for _ in 0..20 {
            let pending = self
                .systemd
                .list_jobs()
                .map(|jobs| {
                    jobs.iter().any(|job| {
                        job.unit == unit
                            && job.state != "running"
                            && matches!(job.job_type.as_str(), "stop" | "restart")
                    })
                })
                .unwrap_or(false);
            if !pending {
                return;
            }
            let _ = cancel_queued_stop_or_restart_jobs(self.systemd, unit);
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn cancel_systemd_jobs(&self, systemd_unit: Option<&str>) -> Vec<String> {
        match systemd_unit {
            Some(unit) => cancel_queued_stop_or_restart_jobs(self.systemd, unit),
            None => Vec::new(),
        }
    }

    fn simple_failure(
        &self,
        attempt_id: &str,
        req: &UpgradeRequest,
        from_version: String,
        message: String,
    ) -> UpgradeOutcome {
        UpgradeOutcome {
            exit_code: EXIT_FAIL,
            attempt_id: attempt_id.to_owned(),
            mode: req.mode.as_str().to_owned(),
            status: "failed".to_owned(),
            from_version,
            target_version: None,
            asset_name: None,
            asset_sha256: None,
            pre_pid: None,
            post_pid: None,
            preserved_agents: Vec::new(),
            systemd_unit: None,
            cancelled_jobs: Vec::new(),
            message,
        }
    }

    /// Persists the last-upgrade record. A failed write is never silent:
    /// the error is appended to the outcome message so the operator sees
    /// that audit state may be missing.
    fn persist_record(&self, outcome: &mut UpgradeOutcome) {
        let record = UpgradeRecord {
            attempt_id: outcome.attempt_id.clone(),
            timestamp: Utc::now().to_rfc3339(),
            mode: outcome.mode.clone(),
            status: outcome.status.clone(),
            from_version: outcome.from_version.clone(),
            target_version: outcome.target_version.clone(),
            asset_name: outcome.asset_name.clone(),
            asset_sha256: outcome.asset_sha256.clone(),
            pre_pid: outcome.pre_pid,
            post_pid: outcome.post_pid,
            preserved_agents: outcome.preserved_agents.clone(),
            reason: if outcome.status == "applied" || outcome.status == "up_to_date" {
                None
            } else {
                Some(outcome.message.clone())
            },
            systemd_unit: outcome.systemd_unit.clone(),
            cancelled_jobs: outcome.cancelled_jobs.clone(),
        };
        if let Err(err) = write_last_record(&self.paths, &record) {
            // The run's durable record is the audit trail for every later
            // decision (holds, latches, up_to_date). A run that cannot write
            // it must not report success.
            outcome.message = format!("{}; failed to persist last.json: {err}", outcome.message);
            outcome.exit_code = EXIT_FAIL;
        }
    }
}

fn validate_keep_agents_report(report: &ShutdownReport, pre: &DaemonSnapshot) -> Result<()> {
    if report.mode != ShutdownMode::PreserveAgents {
        bail!(
            "expected ShutdownMode::PreserveAgents, got {:?}",
            report.mode
        );
    }
    if report.unconfirmed_count() > 0 {
        bail!(
            "shutdown receipt reported {} unconfirmed agents/terminals",
            report.unconfirmed_count()
        );
    }
    if !pre.agent_keys.is_empty() {
        // Every inventoried agent must appear in the receipt under its full
        // preserved identity (group, actor id, actor created_at) — a name
        // match alone would let a recreated actor pass as preserved.
        let retained: BTreeSet<String> = report
            .retained
            .iter()
            .map(|agent| {
                format!(
                    "{}/{}/{}",
                    agent.group_id, agent.actor_id, agent.actor_created_at
                )
            })
            .collect();
        let missing: Vec<&str> = pre
            .agent_keys
            .iter()
            .map(String::as_str)
            .filter(|key| !retained.contains(*key))
            .collect();
        if !missing.is_empty() {
            bail!(
                "keep-agents receipt did not retain expected agents: {}",
                missing.join(", ")
            );
        }
    }
    Ok(())
}

/// Verifies the systemd unit is genuinely running the daemon we just
/// restarted: active, with MainPID on the daemon process when the unit
/// reports one (MainPID 0 means "no main process recorded" — nothing to
/// contradict).
fn verify_restarted_unit(unit_info: &SystemdUnitInfo, unit: &str, daemon_pid: u32) -> Result<()> {
    if unit_info.active_state != "active" {
        bail!("systemd unit {unit} ActiveState={}", unit_info.active_state);
    }
    if unit_info.main_pid != 0 && unit_info.main_pid != daemon_pid {
        bail!(
            "systemd unit {unit} MainPID {} does not match daemon PID {}",
            unit_info.main_pid,
            daemon_pid
        );
    }
    Ok(())
}

/// True only when `try_lock_exclusive` failed because another process holds
/// the lock — `WouldBlock` or the platform's lock-contended errno. Any other
/// error (permissions, filesystem without lock support, EMFILE) is a real
/// failure and must not be reported as "another upgrade is running".
fn upgrade_lock_contended(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::WouldBlock
        || err.raw_os_error() == fs2::lock_contended_error().raw_os_error()
}

fn backup_binary(source: &Path, backup_path: &Path, expected_sha256: &str) -> Result<()> {
    let bytes = fs::read(source)
        .with_context(|| format!("failed to read current binary {}", source.display()))?;
    write_atomic_fsync(backup_path, &bytes)
        .with_context(|| format!("failed to write backup {}", backup_path.display()))?;
    let actual_sha = sha256_file(backup_path)
        .with_context(|| format!("failed to verify backup {}", backup_path.display()))?;
    if actual_sha != expected_sha256 {
        bail!("backup SHA-256 mismatch: expected {expected_sha256}, got {actual_sha}");
    }
    Ok(())
}

fn swap_binary_atomic(target_path: &Path, new_bytes: &[u8], expected_sha256: &str) -> Result<()> {
    write_atomic_fsync_preserving_mode(target_path, new_bytes)
        .with_context(|| format!("failed to atomically swap {}", target_path.display()))?;
    let actual_sha = sha256_file(target_path).with_context(|| {
        format!(
            "failed to read back swapped binary {}",
            target_path.display()
        )
    })?;
    if actual_sha != expected_sha256 {
        bail!("swapped binary SHA-256 mismatch: expected {expected_sha256}, got {actual_sha}");
    }
    Ok(())
}

fn restore_binary_atomic(
    backup_path: &Path,
    target_path: &Path,
    expected_sha256: &str,
) -> Result<()> {
    let bytes = fs::read(backup_path)
        .with_context(|| format!("failed to read backup {}", backup_path.display()))?;
    let backup_sha = sha256_hex(&bytes);
    if backup_sha != expected_sha256 {
        bail!("backup file corrupted: expected {expected_sha256}, got {backup_sha}");
    }
    write_atomic_fsync_preserving_mode(target_path, &bytes)
        .with_context(|| format!("failed to restore binary {}", target_path.display()))?;
    let restored_sha = sha256_file(target_path)?;
    if restored_sha != expected_sha256 {
        bail!("restored binary SHA-256 mismatch: expected {expected_sha256}, got {restored_sha}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use cccc_core::upgrade::{
        read_last_record, read_recovery_hold, read_rollback_latch, write_hold_file,
    };
    use cccc_daemon::session_owner::AgentIdentity;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    use crate::upgrade::release::HttpReleaseFetcher;
    use crate::upgrade::systemd::SystemdJob;

    fn make_tar_gz_binary(binary_bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut builder = tar::Builder::new(&mut encoder);
            let mut header = tar::Header::new_gnu();
            header.set_size(binary_bytes.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, "cccc-v0.4.79/cccc", binary_bytes)
                .expect("append cccc");
            builder.finish().expect("finish tar");
        }
        encoder.finish().expect("finish gz")
    }

    /// Starts a local zero-network HTTP server serving configured paths.
    fn spawn_fake_github_server(routes: HashMap<String, Vec<u8>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local listener");
        let addr = listener.local_addr().expect("local addr");
        let routes = Arc::new(routes);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let routes = Arc::clone(&routes);
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/");
                    if let Some(body) = routes.get(path) {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(body);
                    } else {
                        let body = b"not found";
                        let header = format!(
                            "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(body);
                    }
                });
            }
        });
        format!("http://{addr}")
    }

    fn build_fake_server(
        asset_name: &str,
        archive_bytes: Vec<u8>,
        sums_text: String,
        tag: &str,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let addr = listener.local_addr().expect("local addr");
        let base = format!("http://{addr}");
        let releases_json = serde_json::to_vec(&json!([
            {
                "tag_name": "v0.4.78",
                "draft": false,
                "prerelease": false,
                "assets": []
            },
            {
                "tag_name": tag,
                "draft": false,
                "prerelease": false,
                "html_url": format!("{base}/releases/{tag}"),
                "assets": [
                    {
                        "name": "SHA256SUMS",
                        "browser_download_url": format!("{base}/download/{tag}/SHA256SUMS")
                    },
                    {
                        "name": asset_name,
                        "browser_download_url": format!("{base}/download/{tag}/{asset_name}")
                    }
                ]
            }
        ]))
        .expect("releases json");

        let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
        routes.insert("/repos/ChesterRa/cccc/releases".to_owned(), releases_json);
        routes.insert(
            format!("/download/{tag}/SHA256SUMS"),
            sums_text.into_bytes(),
        );
        routes.insert(format!("/download/{tag}/{asset_name}"), archive_bytes);
        let routes = Arc::new(routes);

        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let routes = Arc::clone(&routes);
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/");
                    if let Some(body) = routes.get(path) {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(body);
                    } else {
                        let header = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found";
                        let _ = stream.write_all(header.as_bytes());
                    }
                });
            }
        });
        base
    }

    #[derive(Default)]
    struct MockDaemonState {
        pid: u32,
        exe_path: PathBuf,
        version: String,
        running_agents: Vec<String>,
        post_swap_pid: Option<u32>,
        post_swap_version: Option<String>,
        post_swap_agents: Option<Vec<String>>,
        post_swap_sha256: Option<String>,
        snapshot_calls: usize,
        bump_pid_once: bool,
        stop_calls: Vec<u32>,
        start_calls: Vec<PathBuf>,
        notices: Vec<(String, String, String)>,
        fail_stop: bool,
        stop_delivered: bool,
        stale_pid_on_restart: bool,
        fail_restore_version: bool,
        bad_report: bool,
        fail_snapshot: bool,
        swapped_once: bool,
        auto_restart_on_stop: bool,
        sticky_post_swap_sha256: bool,
        create_dir_on_stop: Option<PathBuf>,
        live_sha256: Option<String>,
    }

    struct MockDaemon {
        state: Mutex<MockDaemonState>,
    }

    impl MockDaemon {
        fn new(exe_path: PathBuf, pid: u32, version: &str, agents: Vec<&str>) -> Self {
            Self {
                state: Mutex::new(MockDaemonState {
                    pid,
                    exe_path,
                    version: version.to_owned(),
                    running_agents: agents.into_iter().map(str::to_owned).collect(),
                    ..Default::default()
                }),
            }
        }
    }

    impl DaemonOps for MockDaemon {
        fn snapshot(&self) -> Result<DaemonSnapshot> {
            let mut st = self.state.lock().expect("lock");
            if st.fail_snapshot {
                bail!("simulated daemon unreachable");
            }
            st.snapshot_calls += 1;
            if st.bump_pid_once && st.snapshot_calls == 2 {
                st.pid += 1000;
                st.bump_pid_once = false;
            }
            // live_sha256 simulates /proc/<pid>/exe: a respawned process
            // keeps reporting the bytes it exec'd even after the on-disk
            // binary is restored underneath it.
            let sha = match &st.live_sha256 {
                Some(live) => live.clone(),
                None => match (&st.post_swap_sha256, st.swapped_once) {
                    (Some(fake), true) => fake.clone(),
                    _ => sha256_file(&st.exe_path)?,
                },
            };
            Ok(DaemonSnapshot {
                pid: st.pid,
                exe_path: st.exe_path.clone(),
                binary_sha256: sha,
                version: st.version.clone(),
                running_agents: st.running_agents.clone(),
                // Matches the retained identities stop_preserving_agents emits.
                agent_keys: st
                    .running_agents
                    .iter()
                    .map(|agent| format!("g1/{agent}/2026-12-18T00:00:00Z"))
                    .collect(),
            })
        }

        fn stop_preserving_agents(&self, expected_pid: u32) -> Result<ShutdownReport, StopFailure> {
            let mut st = self.state.lock().expect("lock");
            st.stop_calls.push(expected_pid);
            if st.fail_stop {
                return Err(StopFailure {
                    delivered: st.stop_delivered,
                    detail: "simulated keep-agents stop failure".to_owned(),
                });
            }
            let mut report = ShutdownReport::new(
                expected_pid,
                "req-test".to_owned(),
                ShutdownMode::PreserveAgents,
            );
            for agent in &st.running_agents {
                report.retained.push(AgentIdentity {
                    group_id: "g1".to_owned(),
                    actor_id: agent.clone(),
                    actor_created_at: "2026-12-18T00:00:00Z".to_owned(),
                    generation: None,
                    owner_id: None,
                });
            }
            if st.bad_report {
                report.mode = ShutdownMode::Stop;
            }
            if st.auto_restart_on_stop {
                // Restart=always respawn: the new process execs whatever
                // binary is on disk at this moment.
                st.pid += 100;
                let disk = fs::read_to_string(&st.exe_path).unwrap_or_default();
                st.version = if disk.contains("0.4.79") {
                    "0.4.79".to_owned()
                } else {
                    "0.4.78".to_owned()
                };
                st.live_sha256 = sha256_file(&st.exe_path).ok();
            }
            if let Some(dir) = st.create_dir_on_stop.clone() {
                // A filesystem obstacle appearing mid-run (after the
                // blocked-check reads): the durable write must fail.
                let _ = fs::create_dir_all(&dir);
            }
            Ok(report)
        }

        fn start_daemon(&self, exe_path: &Path) -> Result<()> {
            let mut st = self.state.lock().expect("lock");
            st.start_calls.push(exe_path.to_path_buf());
            let disk = fs::read_to_string(exe_path).unwrap_or_default();
            if !st.swapped_once {
                st.swapped_once = true;
                if !st.stale_pid_on_restart {
                    if let Some(pid) = st.post_swap_pid {
                        st.pid = pid;
                    } else {
                        st.pid += 100;
                    }
                }
                if let Some(ver) = st.post_swap_version.clone() {
                    st.version = ver;
                } else if disk.contains("0.4.79") {
                    st.version = "0.4.79".to_owned();
                }
                if let Some(agents) = st.post_swap_agents.clone() {
                    st.running_agents = agents;
                }
            } else {
                // Rollback restart
                if !st.stale_pid_on_restart {
                    st.pid += 100;
                }
                if !st.sticky_post_swap_sha256 {
                    st.post_swap_sha256 = None;
                }
                if st.fail_restore_version {
                    st.version = "0.0.0-broken".to_owned();
                } else if disk.contains("0.4.78") {
                    st.version = "0.4.78".to_owned();
                }
            }
            // An explicit (re)start execs the current on-disk binary: the
            // live inode now matches the pathname again.
            if st.live_sha256.is_some() {
                st.live_sha256 = sha256_file(exe_path).ok();
            }
            Ok(())
        }

        fn wait_for_ready(&self, _previous_pid: u32, _timeout: Duration) -> Result<DaemonSnapshot> {
            self.snapshot()
        }

        fn broadcast_notice(&self, kind: &str, title: &str, message: &str) -> Result<()> {
            let mut st = self.state.lock().expect("lock");
            st.notices
                .push((kind.to_owned(), title.to_owned(), message.to_owned()));
            Ok(())
        }
    }

    #[derive(Default)]
    struct MockSystemdState {
        unit: Option<String>,
        unit_info: Option<SystemdUnitInfo>,
        caller_in_unit: bool,
        jobs: Vec<SystemdJob>,
        started_units: Vec<String>,
        cancelled_jobs: Vec<String>,
        commands_called: Vec<String>,
        detached_specs: Vec<DetachedUnitSpec>,
        detached_outcome: Option<UpgradeOutcome>,
        fail_detached: bool,
        stale_main_pid: bool,
        track_main_pid: bool,
        active_state_queue: Vec<String>,
    }

    struct MockSystemd {
        state: Mutex<MockSystemdState>,
        on_start_daemon: Option<Arc<MockDaemon>>,
    }

    impl MockSystemd {
        fn none() -> Self {
            Self {
                state: Mutex::new(MockSystemdState::default()),
                on_start_daemon: None,
            }
        }
    }

    impl SystemdControl for MockSystemd {
        fn detect_unit(&self, _daemon_pid: u32) -> Option<String> {
            self.state.lock().expect("lock").unit.clone()
        }

        fn inspect_unit(&self, unit: &str) -> Result<SystemdUnitInfo> {
            let mut st = self.state.lock().expect("lock");
            st.commands_called.push(format!("show {unit}"));
            let mut info = st
                .unit_info
                .clone()
                .ok_or_else(|| anyhow::anyhow!("unit {unit} not found"))?;
            if st.track_main_pid
                && let Some(daemon) = &self.on_start_daemon
            {
                info.main_pid = daemon.state.lock().expect("lock").pid;
            }
            if !st.active_state_queue.is_empty() {
                info.active_state = st.active_state_queue.remove(0);
            }
            Ok(info)
        }

        fn caller_in_unit(&self, _unit: &str) -> bool {
            self.state.lock().expect("lock").caller_in_unit
        }

        fn list_jobs(&self) -> Result<Vec<SystemdJob>> {
            let mut st = self.state.lock().expect("lock");
            st.commands_called.push("list-jobs".to_owned());
            Ok(st.jobs.clone())
        }

        fn cancel_job(&self, job_id: &str) -> Result<()> {
            let mut st = self.state.lock().expect("lock");
            st.commands_called.push(format!("cancel {job_id}"));
            st.cancelled_jobs.push(job_id.to_owned());
            st.jobs.retain(|job| job.id != job_id);
            Ok(())
        }

        fn start_unit(&self, unit: &str) -> Result<()> {
            {
                let mut st = self.state.lock().expect("lock");
                st.commands_called.push(format!("start {unit}"));
                st.started_units.push(unit.to_owned());
                if let Some(info) = st.unit_info.as_mut() {
                    info.active_state = "active".to_owned();
                }
            }
            if let Some(daemon) = &self.on_start_daemon {
                let exe = daemon.state.lock().expect("lock").exe_path.clone();
                daemon.start_daemon(&exe)?;
                let (pid, stale) = {
                    let dst = daemon.state.lock().expect("lock");
                    (dst.pid, self.state.lock().expect("lock").stale_main_pid)
                };
                let mut st = self.state.lock().expect("lock");
                if let Some(info) = st.unit_info.as_mut()
                    && !stale
                {
                    info.main_pid = pid;
                }
            }
            Ok(())
        }

        fn run_detached_unit(&self, spec: &DetachedUnitSpec) -> Result<()> {
            let (outcome, fail) = {
                let mut st = self.state.lock().expect("lock");
                st.commands_called
                    .push(format!("run-detached {}", spec.name));
                st.detached_specs.push(spec.clone());
                (st.detached_outcome.clone(), st.fail_detached)
            };
            if fail {
                bail!("simulated systemd-run failure");
            }
            if let Some(outcome) = outcome
                && let Some((_, path)) = spec
                    .env
                    .iter()
                    .find(|(key, _)| key == "CCCC_UPGRADE_OUTCOME_FILE")
                && let Ok(text) = serde_json::to_string(&outcome)
            {
                let _ = std::fs::write(path, text);
            }
            Ok(())
        }
    }

    fn base_request(mode: UpgradeMode, requested_tag: Option<&str>) -> UpgradeRequest {
        UpgradeRequest {
            mode,
            repo: "ChesterRa/cccc".to_owned(),
            channel: "stable".to_owned(),
            requested_tag: requested_tag.map(str::to_owned),
            os: "linux".to_owned(),
            arch: "x86_64".to_owned(),
            force_same_version: false,
        }
    }

    #[test]
    fn fake_github_server_check_version_valid_mismatch_and_missing_sum() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        let old_bytes = b"cccc-binary-0.4.78";
        fs::write(&exe_path, old_bytes).expect("write old binary");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let good_sha = sha256_hex(&archive);
        let good_sums = format!("{good_sha}  {asset_name}\n");

        // 1. Valid server: --check and --version <tag>
        let base_url = build_fake_server(asset_name, archive.clone(), good_sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");
        let daemon = MockDaemon::new(exe_path.clone(), 1001, "0.4.78", vec!["agent-a"]);
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let check = engine.run(&base_request(UpgradeMode::Check, None));
        assert_eq!(check.exit_code, EXIT_OK);
        assert_eq!(check.status, "available");
        assert_eq!(check.target_version.as_deref(), Some("0.4.79"));

        let check_tag = engine.run(&base_request(UpgradeMode::Check, Some("0.4.79")));
        assert_eq!(check_tag.exit_code, EXIT_OK);
        assert_eq!(check_tag.target_version.as_deref(), Some("0.4.79"));

        // 2. Checksum mismatch: fails closed, binary untouched
        let bad_sums = format!("{}  {asset_name}\n", "0".repeat(64));
        let bad_url = build_fake_server(asset_name, archive.clone(), bad_sums, "v0.4.79");
        let bad_fetcher = HttpReleaseFetcher::with_api_base(bad_url).expect("bad fetcher");
        let bad_engine = UpgradeEngine::new(paths.clone(), &bad_fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));
        let mismatch = bad_engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(mismatch.exit_code, EXIT_FAIL);
        assert!(mismatch.message.contains("SHA-256 mismatch"));
        assert_eq!(fs::read(&exe_path).expect("read exe"), old_bytes);

        // 3. Missing sum: fails closed, binary untouched
        let missing_sums = format!("{}  other-asset.tar.gz\n", "f".repeat(64));
        let missing_url = build_fake_server(asset_name, archive, missing_sums, "v0.4.79");
        let missing_fetcher =
            HttpReleaseFetcher::with_api_base(missing_url).expect("missing fetcher");
        let missing_engine = UpgradeEngine::new(paths.clone(), &missing_fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));
        let missing = missing_engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(missing.exit_code, EXIT_FAIL);
        assert!(missing.message.contains("missing SHA-256 checksum"));
        assert_eq!(fs::read(&exe_path).expect("read exe"), old_bytes);

        // 4. Operator hold file blocks apply with exit code 10
        write_hold_file(&paths, "operator pause").expect("write hold");
        let held = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(held.exit_code, EXIT_DEFERRED_OR_HELD);
        assert_eq!(held.status, "held");
        assert_eq!(fs::read(&exe_path).expect("read exe"), old_bytes);
    }

    #[test]
    fn keep_agents_survival_across_binary_swap_and_daemon_restart() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");

        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");
        let daemon = MockDaemon::new(exe_path.clone(), 2000, "0.4.78", vec!["agent-a", "agent-b"]);
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_OK);
        assert_eq!(outcome.status, "applied");
        assert_eq!(outcome.pre_pid, Some(2000));
        assert_eq!(outcome.post_pid, Some(2100));
        assert_eq!(outcome.target_version.as_deref(), Some("0.4.79"));
        assert_eq!(outcome.preserved_agents, vec!["agent-a", "agent-b"]);
        assert_eq!(fs::read(&exe_path).expect("read swapped"), new_bytes);

        let st = daemon.state.lock().expect("lock");
        assert_eq!(st.stop_calls, vec![2000]);
        assert_eq!(st.start_calls, vec![exe_path]);
        assert_eq!(st.notices.len(), 1);
        assert_eq!(st.notices[0].0, "info");

        let record = read_last_record(&paths)
            .expect("read last")
            .expect("record present");
        assert_eq!(record.status, "applied");
        assert_eq!(record.preserved_agents, vec!["agent-a", "agent-b"]);
    }

    #[test]
    fn systemd_restart_always_control_group_never_stops_unit_and_cancels_queued_jobs_on_abort() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = Arc::new(MockDaemon::new(
            exe_path.clone(),
            3000,
            "0.4.78",
            vec!["agent-a"],
        ));
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(SystemdUnitInfo {
                    unit: "cccc.service".to_owned(),
                    active_state: "inactive".to_owned(),
                    main_pid: 3000,
                    n_restarts: 0,
                    restart_policy: "always".to_owned(),
                    kill_mode: "control-group".to_owned(),
                    control_group: "/system.slice/cccc.service".to_owned(),
                    user: String::new(),
                }),
                caller_in_unit: false,
                jobs: vec![],
                started_units: vec![],
                cancelled_jobs: vec![],
                commands_called: vec![],
                ..Default::default()
            }),
            on_start_daemon: Some(Arc::clone(&daemon)),
        };

        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, daemon.as_ref(), &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let ok = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(ok.exit_code, EXIT_OK);
        assert_eq!(ok.status, "applied");
        assert_eq!(ok.systemd_unit.as_deref(), Some("cccc.service"));
        {
            let st = systemd.state.lock().expect("lock");
            assert!(
                st.commands_called
                    .iter()
                    .all(|cmd| !cmd.starts_with("stop")),
                "systemctl stop must never be called"
            );
            assert!(st.detached_specs.is_empty());
            assert_eq!(st.started_units, vec!["cccc.service"]);
        }

        // Now test aborting mid-swap cancels queued `stop` and `restart` jobs
        let daemon_abort = MockDaemon::new(exe_path.clone(), 4000, "0.4.78", vec!["agent-a"]);
        daemon_abort.state.lock().expect("lock").fail_stop = true;
        let systemd_abort = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(SystemdUnitInfo {
                    unit: "cccc.service".to_owned(),
                    active_state: "active".to_owned(),
                    main_pid: 4000,
                    n_restarts: 0,
                    restart_policy: "always".to_owned(),
                    kill_mode: "control-group".to_owned(),
                    control_group: "/system.slice/cccc.service".to_owned(),
                    user: String::new(),
                }),
                caller_in_unit: false,
                jobs: vec![
                    SystemdJob {
                        id: "501".to_owned(),
                        unit: "cccc.service".to_owned(),
                        job_type: "stop".to_owned(),
                        state: "waiting".to_owned(),
                    },
                    SystemdJob {
                        id: "502".to_owned(),
                        unit: "cccc.service".to_owned(),
                        job_type: "restart".to_owned(),
                        state: "waiting".to_owned(),
                    },
                    SystemdJob {
                        id: "503".to_owned(),
                        unit: "other.service".to_owned(),
                        job_type: "stop".to_owned(),
                        state: "waiting".to_owned(),
                    },
                ],
                started_units: vec![],
                cancelled_jobs: vec![],
                commands_called: vec![],
                ..Default::default()
            }),
            on_start_daemon: None,
        };
        let abort_paths = UpgradePaths::from_root(temp.path().join("upgrade-abort"));
        let abort_engine = UpgradeEngine::new(abort_paths, &fetcher, &daemon_abort, &systemd_abort)
            .with_ready_timeout(Duration::from_secs(2));
        let aborted = abort_engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(aborted.exit_code, EXIT_FAIL);
        assert_eq!(aborted.cancelled_jobs, vec!["501", "502"]);
        let st = systemd_abort.state.lock().expect("lock");
        assert_eq!(st.cancelled_jobs, vec!["501", "502"]);
    }

    #[test]
    fn apply_under_restart_always_respawn_gets_the_swapped_binary() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // Restart=always: the keep-agents exit makes systemd respawn the
        // daemon immediately, exec'ing whatever binary is on disk at that
        // moment. The swap must land BEFORE the stop or the respawn comes
        // up on the old binary and post-swap health rolls the upgrade back.
        let daemon = Arc::new(MockDaemon::new(
            exe_path.clone(),
            3000,
            "0.4.78",
            vec!["agent-a"],
        ));
        daemon.state.lock().expect("lock").auto_restart_on_stop = true;
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(SystemdUnitInfo {
                    unit: "cccc.service".to_owned(),
                    active_state: "active".to_owned(),
                    main_pid: 3000,
                    n_restarts: 0,
                    restart_policy: "always".to_owned(),
                    kill_mode: "control-group".to_owned(),
                    control_group: "/system.slice/cccc.service".to_owned(),
                    user: String::new(),
                }),
                caller_in_unit: false,
                track_main_pid: true,
                ..Default::default()
            }),
            on_start_daemon: Some(Arc::clone(&daemon)),
        };
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths, &fetcher, daemon.as_ref(), &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_OK, "{}", outcome.message);
        assert_eq!(outcome.status, "applied");
        assert_eq!(outcome.target_version.as_deref(), Some("0.4.79"));
        assert_eq!(fs::read(&exe_path).expect("read swapped"), new_bytes);
    }

    fn cccc_unit_info(active_state: &str, kill_mode: &str) -> SystemdUnitInfo {
        SystemdUnitInfo {
            unit: "cccc.service".to_owned(),
            active_state: active_state.to_owned(),
            main_pid: 3000,
            n_restarts: 0,
            restart_policy: "always".to_owned(),
            kill_mode: kill_mode.to_owned(),
            control_group: "/system.slice/cccc.service".to_owned(),
            user: "cccc".to_owned(),
        }
    }

    #[test]
    fn apply_inside_dangerous_unit_cgroup_hands_off_to_detached_unit() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let daemon = Arc::new(MockDaemon::new(
            exe_path.clone(),
            3000,
            "0.4.78",
            vec!["agent-a"],
        ));
        // The detached child's recorded outcome is what the parent returns.
        let child_outcome = UpgradeOutcome {
            exit_code: EXIT_OK,
            attempt_id: "child-attempt".to_owned(),
            mode: "apply".to_owned(),
            status: "applied".to_owned(),
            from_version: "0.4.78".to_owned(),
            target_version: Some("0.4.79".to_owned()),
            asset_name: None,
            asset_sha256: None,
            pre_pid: Some(3000),
            post_pid: Some(3100),
            preserved_agents: vec!["agent-a".to_owned()],
            systemd_unit: Some("cccc.service".to_owned()),
            cancelled_jobs: Vec::new(),
            message: "upgraded cccc 0.4.78 -> 0.4.79".to_owned(),
        };
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(cccc_unit_info("active", "control-group")),
                caller_in_unit: true,
                detached_outcome: Some(child_outcome.clone()),
                ..Default::default()
            }),
            on_start_daemon: None,
        };
        let fetcher = HttpReleaseFetcher::new().expect("fetcher");
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths, &fetcher, daemon.as_ref(), &systemd);

        let outcome = engine.run(&base_request(UpgradeMode::Apply, Some("v0.4.79")));
        assert_eq!(outcome, child_outcome);
        {
            let st = daemon.state.lock().expect("lock");
            assert!(
                st.stop_calls.is_empty() && st.start_calls.is_empty(),
                "in-process transaction must not run inside the unit cgroup"
            );
        }
        let st = systemd.state.lock().expect("lock");
        assert_eq!(st.detached_specs.len(), 1);
        let spec = &st.detached_specs[0];
        assert!(spec.name.starts_with("cccc-upgrade-"));
        assert!(!spec.user_manager);
        assert_eq!(spec.run_as_user.as_deref(), Some("cccc"));
        assert!(
            spec.argv
                .windows(2)
                .any(|w| w[0] == "upgrade" && w[1] == "--apply")
        );
        assert!(
            spec.argv
                .windows(2)
                .any(|w| w[0] == "--version" && w[1] == "v0.4.79")
        );
        assert!(
            spec.env
                .iter()
                .any(|(key, _)| key == "CCCC_UPGRADE_OUTCOME_FILE")
        );
    }

    #[test]
    fn apply_inside_safe_unit_cgroup_stays_in_process() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = Arc::new(MockDaemon::new(
            exe_path.clone(),
            3000,
            "0.4.78",
            vec!["agent-a"],
        ));
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                // KillMode=process does not kill cgroup siblings on daemon exit.
                unit_info: Some(cccc_unit_info("inactive", "process")),
                caller_in_unit: true,
                ..Default::default()
            }),
            on_start_daemon: Some(Arc::clone(&daemon)),
        };
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths, &fetcher, daemon.as_ref(), &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.status, "applied");
        let st = systemd.state.lock().expect("lock");
        assert!(st.detached_specs.is_empty());
        assert_eq!(st.started_units, vec!["cccc.service"]);
    }

    #[test]
    fn lost_stop_confirmation_still_restarts_daemon() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // Simulates: daemon actually stopped, but the keep-agents
        // confirmation was lost on the way back. The restart brings the
        // daemon back on a NEW pid — the old one must not count as recovery.
        let daemon = Arc::new(MockDaemon::new(
            exe_path.clone(),
            3000,
            "0.4.78",
            vec!["agent-a"],
        ));
        {
            let mut st = daemon.state.lock().expect("lock");
            st.fail_stop = true;
            st.stop_delivered = true;
        }
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(cccc_unit_info("inactive", "control-group")),
                ..Default::default()
            }),
            on_start_daemon: Some(Arc::clone(&daemon)),
        };
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, daemon.as_ref(), &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(outcome.message.contains("keep-agents daemon stop failed"));
        {
            let st = systemd.state.lock().expect("lock");
            // The unit was down, so the abort path must have restarted it.
            assert_eq!(st.started_units, vec!["cccc.service"]);
        }
        // Binary was never swapped and no recovery hold was needed.
        assert_eq!(
            fs::read(&exe_path).expect("read exe"),
            b"cccc-binary-0.4.78"
        );
        assert!(check_apply_blocked(&paths).is_none());
    }

    /// The keep-agents stop was delivered (the daemon accepted it and is
    /// exiting), the confirmation was lost, and the OLD pid still answers the
    /// post-restart readiness probe. Reporting that as a clean recovery would
    /// leave the host down silently once the old daemon finishes exiting —
    /// abort must write a recovery hold instead.
    #[test]
    fn abort_after_delivered_stop_on_stale_pid_writes_recovery_hold() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = MockDaemon::new(exe_path.clone(), 3000, "0.4.78", vec!["agent-a"]);
        {
            let mut st = daemon.state.lock().expect("lock");
            st.fail_stop = true;
            st.stop_delivered = true;
            // The "restart" does not produce a new pid: the pre-stop daemon
            // is still the one answering, mid-exit.
            st.stale_pid_on_restart = true;
        }
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(outcome.message.contains("keep-agents daemon stop failed"));
        assert!(
            outcome.message.contains("recovery incomplete"),
            "{}",
            outcome.message
        );
        assert!(outcome.message.contains("host may be down"));
        assert!(
            check_apply_blocked(&paths).is_some(),
            "a delivered stop answered by the old pid must hold the host"
        );
        // The binary was restored untouched.
        assert_eq!(
            fs::read(&exe_path).expect("read exe"),
            b"cccc-binary-0.4.78"
        );
    }

    /// The mirror case: the stop was refused before the daemon saw it, so the
    /// same pid answering after the abort is the still-running daemon — a
    /// clean abort, no hold.
    #[test]
    fn abort_after_undelivered_stop_on_same_pid_is_clean() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = MockDaemon::new(exe_path.clone(), 3000, "0.4.78", vec!["agent-a"]);
        {
            let mut st = daemon.state.lock().expect("lock");
            st.fail_stop = true;
            st.stop_delivered = false;
            st.stale_pid_on_restart = true;
        }
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(outcome.message.contains("keep-agents daemon stop failed"));
        assert!(
            !outcome.message.contains("recovery incomplete"),
            "{}",
            outcome.message
        );
        assert!(check_apply_blocked(&paths).is_none());
    }

    /// Under Restart=always the swap lands before the keep-agents stop, so
    /// systemd's respawn execs the NEW binary. If the stop then fails (or
    /// its receipt fails validation) abort_apply restores the OLD binary —
    /// but the respawned daemon is still running the new one. Reporting a
    /// clean abort would leave an unverified daemon over the old on-disk
    /// binary and a silent downgrade at the next restart: abort must treat
    /// the live-sha mismatch as recovery incomplete and hold the host.
    #[test]
    fn abort_after_respawned_new_binary_writes_recovery_hold() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = Arc::new(MockDaemon::new(
            exe_path.clone(),
            3000,
            "0.4.78",
            vec!["agent-a"],
        ));
        {
            let mut st = daemon.state.lock().expect("lock");
            st.auto_restart_on_stop = true;
            st.fail_stop = true;
            st.stop_delivered = true;
        }
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                // The respawned unit is already active: abort's restart
                // must not start it again, it must verify what is running.
                unit_info: Some(cccc_unit_info("active", "control-group")),
                track_main_pid: true,
                ..Default::default()
            }),
            on_start_daemon: Some(Arc::clone(&daemon)),
        };
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, daemon.as_ref(), &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(outcome.message.contains("keep-agents daemon stop failed"));
        assert!(
            outcome.message.contains("recovery incomplete"),
            "{}",
            outcome.message
        );
        assert!(outcome.message.contains("host may be down"));
        assert!(
            check_apply_blocked(&paths).is_some(),
            "a respawned new binary over the restored old one must hold the host"
        );
        // The on-disk binary was still restored to the old bytes.
        assert_eq!(
            fs::read(&exe_path).expect("read exe"),
            b"cccc-binary-0.4.78"
        );
        {
            let st = systemd.state.lock().expect("lock");
            assert!(
                st.started_units.is_empty(),
                "the already-active respawned unit must not be started again"
            );
        }
    }

    #[test]
    fn invalid_shutdown_report_attempts_daemon_restart() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = Arc::new(MockDaemon::new(
            exe_path.clone(),
            3000,
            "0.4.78",
            vec!["agent-a"],
        ));
        daemon.state.lock().expect("lock").bad_report = true;
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(cccc_unit_info("inactive", "control-group")),
                ..Default::default()
            }),
            on_start_daemon: Some(Arc::clone(&daemon)),
        };
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, daemon.as_ref(), &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert!(
            outcome
                .message
                .contains("keep-agents shutdown validation failed")
        );
        let st = systemd.state.lock().expect("lock");
        assert_eq!(st.started_units, vec!["cccc.service"]);
        assert_eq!(
            fs::read(&exe_path).expect("read exe"),
            b"cccc-binary-0.4.78"
        );
        assert!(check_apply_blocked(&paths).is_none());
    }

    #[test]
    fn restart_daemon_only_starts_unit_when_reinspection_fails() {
        let temp = tempfile::tempdir().expect("tempdir");
        // inspect_unit always fails (no unit_info) — a stale "active" guess
        // must not leave a down daemon down.
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: None,
                ..Default::default()
            }),
            on_start_daemon: None,
        };
        let fetcher = HttpReleaseFetcher::new().expect("fetcher");
        let daemon = MockDaemon::new(temp.path().join("bin/cccc"), 3000, "0.4.78", vec![]);
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths, &fetcher, &daemon, &systemd);

        engine
            .restart_daemon_only(Path::new("/nonexistent/cccc"), Some("cccc.service"))
            .expect("restart");
        let st = systemd.state.lock().expect("lock");
        assert_eq!(st.started_units, vec!["cccc.service"]);
    }

    #[test]
    fn queued_restart_job_is_cancelled_before_binary_swap() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = Arc::new(MockDaemon::new(
            exe_path.clone(),
            3000,
            "0.4.78",
            vec!["agent-a"],
        ));
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(cccc_unit_info("inactive", "control-group")),
                jobs: vec![SystemdJob {
                    id: "777".to_owned(),
                    unit: "cccc.service".to_owned(),
                    job_type: "restart".to_owned(),
                    state: "waiting".to_owned(),
                }],
                ..Default::default()
            }),
            on_start_daemon: Some(Arc::clone(&daemon)),
        };
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths, &fetcher, daemon.as_ref(), &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.status, "applied");
        let st = systemd.state.lock().expect("lock");
        // The auto-restart job queued by Restart=always was cancelled before
        // the swap, then the unit was explicitly started after it.
        assert!(st.cancelled_jobs.contains(&"777".to_owned()));
        assert_eq!(st.started_units, vec!["cccc.service"]);
    }

    #[test]
    fn keep_agents_report_rejects_recreated_actor_identity() {
        use cccc_daemon::session_owner::AgentIdentity;

        let mut report =
            ShutdownReport::new(1, "req-test".to_owned(), ShutdownMode::PreserveAgents);
        report.retained.push(AgentIdentity {
            group_id: "g1".to_owned(),
            actor_id: "agent-a".to_owned(),
            actor_created_at: "2026-01-01T00:00:00Z".to_owned(),
            generation: None,
            owner_id: None,
        });
        let pre = DaemonSnapshot {
            pid: 1,
            exe_path: PathBuf::from("/x/cccc"),
            binary_sha256: "aa".to_owned(),
            version: "0.4.78".to_owned(),
            running_agents: vec!["g1/agent-a".to_owned()],
            agent_keys: vec!["g1/agent-a/2026-12-18T00:00:00Z".to_owned()],
        };
        // Same actor id but a different created_at = a recreated actor, not
        // the preserved one: the receipt must not pass.
        let err = validate_keep_agents_report(&report, &pre).expect_err("must reject");
        assert!(err.to_string().contains("did not retain"));

        report.retained[0].actor_created_at = "2026-12-18T00:00:00Z".to_owned();
        validate_keep_agents_report(&report, &pre).expect("matching identity passes");
    }

    #[test]
    fn daemon_restart_during_download_refuses_stale_baseline() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // The second snapshot (the pre-stop re-baseline) sees a new PID:
        // the daemon was restarted while the release was downloading.
        let daemon = MockDaemon::new(exe_path.clone(), 3000, "0.4.78", vec!["agent-a"]);
        daemon.state.lock().expect("lock").bump_pid_once = true;
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(
            outcome
                .message
                .contains("daemon changed during upgrade download")
        );
        let st = daemon.state.lock().expect("lock");
        assert!(st.stop_calls.is_empty(), "must not stop the successor");
        drop(st);
        assert_eq!(
            fs::read(&exe_path).expect("read exe"),
            b"cccc-binary-0.4.78"
        );
        assert!(check_apply_blocked(&paths).is_none());
    }

    #[test]
    fn post_swap_health_rejects_mismatched_live_binary_sha() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        let old_bytes = b"cccc-binary-0.4.78";
        fs::write(&exe_path, old_bytes).expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // After the "restart" the live daemon reports a binary sha that does
        // not match the verified release bytes.
        let daemon = MockDaemon::new(exe_path.clone(), 5000, "0.4.78", vec![]);
        {
            let mut st = daemon.state.lock().expect("lock");
            st.post_swap_sha256 = Some("0".repeat(64));
        }
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_ROLLED_BACK);
        assert!(outcome.message.contains("binary sha256"));
        assert_eq!(fs::read(&exe_path).expect("read restored"), old_bytes);
    }

    #[test]
    fn post_swap_health_rejects_main_pid_mismatch() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.79").expect("write new");

        let new_bytes = b"cccc-binary-0.4.79";
        let expected_sha = sha256_hex(new_bytes);
        let daemon = MockDaemon::new(exe_path.clone(), 3100, "0.4.79", vec![]);
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(SystemdUnitInfo {
                    main_pid: 9999,
                    ..cccc_unit_info("active", "control-group")
                }),
                ..Default::default()
            }),
            on_start_daemon: None,
        };
        let fetcher = HttpReleaseFetcher::new().expect("fetcher");
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths, &fetcher, &daemon, &systemd);

        let pre = DaemonSnapshot {
            pid: 3000,
            exe_path: exe_path.clone(),
            binary_sha256: "aa".to_owned(),
            version: "0.4.78".to_owned(),
            running_agents: vec![],
            agent_keys: vec![],
        };
        let err = engine
            .verify_post_swap_health(&pre, "0.4.79", &expected_sha, Some("cccc.service"), Some(0))
            .expect_err("MainPID mismatch must fail health");
        assert!(err.to_string().contains("MainPID"));
    }

    #[test]
    fn apply_refuses_downgrade_below_live_version() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.80").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // Live daemon is NEWER than the newest published release: a stale
        // pin or rolled-back channel must never downgrade it.
        let daemon = MockDaemon::new(exe_path.clone(), 6000, "0.4.80", vec![]);
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(outcome.message.contains("refusing downgrade"));
        assert_eq!(
            fs::read(&exe_path).expect("read exe"),
            b"cccc-binary-0.4.80"
        );
        assert!(daemon.state.lock().expect("lock").stop_calls.is_empty());
    }

    #[test]
    fn apply_refuses_when_versions_cannot_be_ordered() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-dev").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // A live version that does not parse as semver cannot be ordered
        // against the target — the downgrade check must fail closed.
        let daemon = MockDaemon::new(exe_path.clone(), 6100, "not-a-version", vec![]);
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(outcome.message.contains("cannot order"));
        assert_eq!(fs::read(&exe_path).expect("read exe"), b"cccc-binary-dev");
        assert!(daemon.state.lock().expect("lock").stop_calls.is_empty());
    }

    #[test]
    fn apply_holds_on_supervisor_unit_shape() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // ExecStart supervises and spawns the daemon: MainPID is the
        // supervisor, not the daemon. The stop/swap/restart flow cannot
        // manage that shape — hold before touching anything.
        let daemon = MockDaemon::new(exe_path.clone(), 3000, "0.4.78", vec!["agent-a"]);
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(SystemdUnitInfo {
                    main_pid: 9999,
                    ..cccc_unit_info("active", "control-group")
                }),
                ..Default::default()
            }),
            on_start_daemon: None,
        };
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_DEFERRED_OR_HELD);
        assert_eq!(outcome.status, "held");
        assert!(outcome.message.contains("unsupported unit shape"));
        assert!(daemon.state.lock().expect("lock").stop_calls.is_empty());
        assert_eq!(
            fs::read(&exe_path).expect("read exe"),
            b"cccc-binary-0.4.78"
        );
        // The held outcome is still recorded: last.json is the audit trail.
        let record = read_last_record(&paths)
            .expect("read last")
            .expect("record present");
        assert_eq!(record.status, "held");
    }

    #[test]
    fn check_fails_closed_when_daemon_unsnapshotable() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let daemon = MockDaemon::new(exe_path, 7000, "0.4.78", vec![]);
        daemon.state.lock().expect("lock").fail_snapshot = true;
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let fetcher = HttpReleaseFetcher::new().expect("fetcher");
        let engine = UpgradeEngine::new(paths, &fetcher, &daemon, &systemd);

        let outcome = engine.run(&base_request(UpgradeMode::Check, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(outcome.message.contains("cannot snapshot running daemon"));
        // Must NOT claim up_to_date from the CLI's own version.
        assert_ne!(outcome.status, "up_to_date");
    }

    #[test]
    fn check_fails_when_release_lacks_platform_asset() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = MockDaemon::new(exe_path, 8000, "0.4.78", vec![]);
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths, &fetcher, &daemon, &systemd);

        // aarch64 asset is absent from the release: check must fail rather
        // than report "available" for a platform that cannot be served.
        let mut req = base_request(UpgradeMode::Check, None);
        req.arch = "aarch64".to_owned();
        let outcome = engine.run(&req);
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(outcome.message.contains("platform asset"));
    }

    #[test]
    fn check_refuses_downgrade_and_fails_closed_on_unordered_versions() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.79").expect("write current");

        // The channel's newest release is OLDER than the live daemon: check
        // must refuse the downgrade exactly like apply would, not report an
        // upgrade as available.
        let old_bytes = b"cccc-binary-0.4.78";
        let asset_name = "cccc-v0.4.78-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(old_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.78");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = MockDaemon::new(exe_path.clone(), 8000, "0.4.79", vec![]);
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths, &fetcher, &daemon, &systemd);

        let outcome = engine.run(&base_request(UpgradeMode::Check, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(outcome.message.contains("refusing downgrade"));

        // A live version that cannot be ordered against the target fails
        // closed rather than guessing at availability.
        let daemon_bad = MockDaemon::new(exe_path, 8001, "not-a-version", vec![]);
        let engine_bad = UpgradeEngine::new(
            UpgradePaths::from_root(temp.path().join("u2")),
            &fetcher,
            &daemon_bad,
            &systemd,
        );
        let outcome_bad = engine_bad.run(&base_request(UpgradeMode::Check, None));
        assert_eq!(outcome_bad.exit_code, EXIT_FAIL);
        assert!(outcome_bad.message.contains("failed to compare versions"));
    }

    struct RollbackCase<'a> {
        name: &'a str,
        post_pid: Option<u32>,
        post_ver: Option<&'a str>,
        post_agents: Option<&'a [&'a str]>,
        expected_substr: &'a str,
    }

    #[test]
    fn rollback_triggers_on_stale_pid_wrong_version_and_missing_agent() {
        let cases = [
            RollbackCase {
                name: "stale_pid",
                post_pid: Some(5000),
                post_ver: Some("0.4.79"),
                post_agents: None,
                expected_substr: "PID did not change",
            },
            RollbackCase {
                name: "wrong_version",
                post_pid: Some(5100),
                post_ver: Some("0.4.78"),
                post_agents: None,
                expected_substr: "expected version 0.4.79",
            },
            RollbackCase {
                name: "missing_agent",
                post_pid: Some(5100),
                post_ver: Some("0.4.79"),
                post_agents: Some(&["agent-a"]),
                expected_substr: "preserved agents missing",
            },
        ];

        for RollbackCase {
            name,
            post_pid,
            post_ver,
            post_agents,
            expected_substr,
        } in cases
        {
            let temp = tempfile::tempdir().expect("tempdir");
            let exe_path = temp.path().join("bin/cccc");
            fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
            let old_bytes = b"cccc-binary-0.4.78";
            fs::write(&exe_path, old_bytes).expect("write old");

            let new_bytes = b"cccc-binary-0.4.79";
            let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
            let archive = make_tar_gz_binary(new_bytes);
            let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
            let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
            let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

            let daemon =
                MockDaemon::new(exe_path.clone(), 5000, "0.4.78", vec!["agent-a", "agent-b"]);
            {
                let mut st = daemon.state.lock().expect("lock");
                st.post_swap_pid = post_pid;
                st.post_swap_version = post_ver.map(str::to_owned);
                st.post_swap_agents =
                    post_agents.map(|list| list.iter().map(|s| (*s).to_owned()).collect());
            }
            let systemd = MockSystemd::none();
            let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
            let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
                .with_ready_timeout(Duration::from_secs(2));

            let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
            assert_eq!(outcome.exit_code, EXIT_ROLLED_BACK, "case {name}");
            assert_eq!(outcome.status, "rolled_back", "case {name}");
            assert!(
                outcome.message.contains(expected_substr),
                "case {name}: {}",
                outcome.message
            );
            // Prior binary restored byte-for-byte on disk
            assert_eq!(
                fs::read(&exe_path).expect("read restored"),
                old_bytes,
                "case {name}"
            );

            // last.json and rollback-latch.json persisted
            let record = read_last_record(&paths)
                .expect("read last")
                .expect("record present");
            assert_eq!(record.status, "rolled_back", "case {name}");
            assert!(
                record
                    .reason
                    .as_deref()
                    .unwrap_or("")
                    .contains(expected_substr),
                "case {name}"
            );

            let latch = read_rollback_latch(&paths)
                .expect("read latch")
                .expect("latch present");
            assert_eq!(latch.failed_version, "0.4.79", "case {name}");
            assert!(latch.reason.contains(expected_substr), "case {name}");

            // Loud ledger notice emitted
            let st = daemon.state.lock().expect("lock");
            assert_eq!(st.notices.len(), 1, "case {name}");
            assert_eq!(st.notices[0].0, "error", "case {name}");
        }
    }

    #[test]
    fn recovery_hold_is_written_when_rollback_restore_verification_fails() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        let daemon = MockDaemon::new(exe_path.clone(), 6000, "0.4.78", vec!["agent-a"]);
        {
            let mut st = daemon.state.lock().expect("lock");
            st.post_swap_pid = Some(6000); // stale PID -> triggers rollback
            st.fail_restore_version = true; // restored daemon reports wrong version -> recovery hold
        }
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert_eq!(outcome.status, "failed");
        assert!(read_recovery_hold(&paths).expect("read hold").is_some());
        assert!(check_apply_blocked(&paths).is_some());
    }

    #[test]
    fn rollback_holds_when_restored_daemon_runs_a_different_binary() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // Post-swap the live daemon reports a foreign binary sha (triggers
        // rollback); after the restore it STILL reports that sha — the
        // "restored" daemon is not running the backup, so recovery must
        // hold instead of reporting a clean rollback.
        let daemon = MockDaemon::new(exe_path.clone(), 6100, "0.4.78", vec!["agent-a"]);
        {
            let mut st = daemon.state.lock().expect("lock");
            st.post_swap_sha256 = Some("f".repeat(64));
            st.sticky_post_swap_sha256 = true;
        }
        let systemd = MockSystemd::none();
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_FAIL);
        assert!(outcome.message.contains("sha256"), "{}", outcome.message);
        assert!(read_recovery_hold(&paths).expect("read hold").is_some());
    }

    #[test]
    fn verify_restarted_unit_requires_active_state_and_matching_main_pid() {
        let mut info = cccc_unit_info("active", "control-group");
        info.main_pid = 0;
        assert!(verify_restarted_unit(&info, "cccc.service", 4242).is_ok());

        info.main_pid = 4242;
        assert!(verify_restarted_unit(&info, "cccc.service", 4242).is_ok());

        info.main_pid = 9999;
        let err = verify_restarted_unit(&info, "cccc.service", 4242)
            .expect_err("MainPID mismatch must fail");
        assert!(err.to_string().contains("MainPID"), "{err}");

        info.main_pid = 4242;
        info.active_state = "activating".to_owned();
        let err = verify_restarted_unit(&info, "cccc.service", 4242)
            .expect_err("non-active unit must fail");
        assert!(err.to_string().contains("ActiveState"), "{err}");
    }

    #[test]
    fn post_swap_health_rejects_unit_that_is_not_active() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // The daemon answers ping/version/sha correctly after the swap, but
        // systemd still reports the unit as activating — the upgrade must
        // not report applied while the unit is not active.
        let daemon = Arc::new(MockDaemon::new(
            exe_path.clone(),
            3000,
            "0.4.78",
            vec!["agent-a"],
        ));
        let systemd = MockSystemd {
            state: Mutex::new(MockSystemdState {
                unit: Some("cccc.service".to_owned()),
                unit_info: Some(SystemdUnitInfo {
                    unit: "cccc.service".to_owned(),
                    active_state: "inactive".to_owned(),
                    main_pid: 3000,
                    n_restarts: 0,
                    restart_policy: "on-failure".to_owned(),
                    kill_mode: "control-group".to_owned(),
                    control_group: "/system.slice/cccc.service".to_owned(),
                    user: String::new(),
                }),
                caller_in_unit: false,
                // pre-fetch inspect, restart_daemon_only inspect (inactive ->
                // start), post-swap health inspect (still activating).
                active_state_queue: vec![
                    "active".to_owned(),
                    "inactive".to_owned(),
                    "activating".to_owned(),
                ],
                ..Default::default()
            }),
            on_start_daemon: Some(Arc::clone(&daemon)),
        };
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, daemon.as_ref(), &systemd)
            .with_ready_timeout(Duration::from_secs(2));

        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_ne!(outcome.exit_code, EXIT_OK, "{}", outcome.message);
        assert!(
            outcome.message.contains("ActiveState"),
            "{}",
            outcome.message
        );
    }

    #[test]
    fn durability_write_failures_escalate_the_outcome() {
        let temp = tempfile::tempdir().expect("tempdir");
        let exe_path = temp.path().join("cccc");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");

        let new_bytes = b"cccc-binary-0.4.79";
        let asset_name = "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz";
        let archive = make_tar_gz_binary(new_bytes);
        let sums = format!("{}  {asset_name}\n", sha256_hex(&archive));
        let base_url = build_fake_server(asset_name, archive, sums, "v0.4.79");
        let fetcher = HttpReleaseFetcher::with_api_base(base_url).expect("fetcher");

        // 1. last.json unwritable: the run applied but cannot record it —
        // the outcome must fail, not report success.
        let p_last = UpgradePaths::from_root(temp.path().join("u-last"));
        fs::create_dir_all(&p_last.last_record_file).expect("dir obstacle");
        let d_last = MockDaemon::new(exe_path.clone(), 9000, "0.4.78", vec!["agent-a"]);
        let systemd_last = MockSystemd::none();
        let e_last = UpgradeEngine::new(p_last, &fetcher, &d_last, &systemd_last)
            .with_ready_timeout(Duration::from_secs(2));
        let o_last = e_last.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(o_last.exit_code, EXIT_FAIL, "{}", o_last.message);
        assert!(o_last.message.contains("failed to persist last.json"));

        // 2. rollback latch unwritable: the rollback happened but the
        // failed-version latch is lost — report failure, not rolled_back.
        // The obstacle appears mid-run (during the stop) so the initial
        // blocked-check still sees no latch.
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("rewrite old");
        let p_latch = UpgradePaths::from_root(temp.path().join("u-latch"));
        let d_latch = MockDaemon::new(exe_path.clone(), 9100, "0.4.78", vec!["agent-a"]);
        {
            let mut st = d_latch.state.lock().expect("lock");
            st.post_swap_pid = Some(9100);
            st.create_dir_on_stop = Some(p_latch.rollback_latch_file.clone());
        }
        let systemd_latch = MockSystemd::none();
        let e_latch = UpgradeEngine::new(p_latch, &fetcher, &d_latch, &systemd_latch)
            .with_ready_timeout(Duration::from_secs(2));
        let o_latch = e_latch.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(o_latch.exit_code, EXIT_FAIL, "{}", o_latch.message);
        assert!(o_latch.message.contains("failed to persist rollback latch"));

        // 3. recovery hold unwritable: the restore verification failed and
        // the hold that would block the next run is lost — the message must
        // say so instead of only warning.
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("rewrite old");
        let p_hold = UpgradePaths::from_root(temp.path().join("u-hold"));
        let d_hold = MockDaemon::new(exe_path.clone(), 9200, "0.4.78", vec!["agent-a"]);
        {
            let mut st = d_hold.state.lock().expect("lock");
            st.post_swap_pid = Some(9200);
            st.fail_restore_version = true;
            st.create_dir_on_stop = Some(p_hold.recovery_hold_file.clone());
        }
        let systemd_hold = MockSystemd::none();
        let e_hold = UpgradeEngine::new(p_hold, &fetcher, &d_hold, &systemd_hold)
            .with_ready_timeout(Duration::from_secs(2));
        let o_hold = e_hold.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(o_hold.exit_code, EXIT_FAIL, "{}", o_hold.message);
        assert!(o_hold.message.contains("failed to persist recovery hold"));
    }

    #[test]
    fn spawn_fake_github_server_handles_404_cleanly() {
        let base = spawn_fake_github_server(HashMap::new());
        let fetcher = HttpReleaseFetcher::with_api_base(base).expect("fetcher");
        assert!(fetcher.fetch_releases("ChesterRa/cccc").is_err());
    }

    #[test]
    fn upgrade_lock_contended_only_matches_contention_errors() {
        use std::io::ErrorKind;
        assert!(upgrade_lock_contended(&std::io::Error::from(
            ErrorKind::WouldBlock
        )));
        assert!(upgrade_lock_contended(&fs2::lock_contended_error()));
        // Real I/O failures are not "another upgrade holds the lock".
        assert!(!upgrade_lock_contended(&std::io::Error::from(
            ErrorKind::PermissionDenied
        )));
        assert!(!upgrade_lock_contended(&std::io::Error::from(
            ErrorKind::StorageFull
        )));
        assert!(!upgrade_lock_contended(&std::io::Error::other("boom")));
    }

    #[test]
    fn apply_reports_held_only_for_real_lock_contention() {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = UpgradePaths::from_root(temp.path().join("upgrade"));
        paths.ensure_dirs().expect("dirs");

        // A second holder of upgrade.lock makes this run report held.
        let holder = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&paths.lock_file)
            .expect("open lock");
        holder.try_lock_exclusive().expect("take lock");

        let exe_path = temp.path().join("bin/cccc");
        fs::create_dir_all(exe_path.parent().expect("parent")).expect("mkdir");
        fs::write(&exe_path, b"cccc-binary-0.4.78").expect("write old");
        let daemon = MockDaemon::new(exe_path, 9000, "0.4.78", vec![]);
        let fetcher = HttpReleaseFetcher::new().expect("fetcher");
        let systemd = MockSystemd::none();
        let engine = UpgradeEngine::new(paths.clone(), &fetcher, &daemon, &systemd);
        let outcome = engine.run(&base_request(UpgradeMode::Apply, None));
        assert_eq!(outcome.exit_code, EXIT_DEFERRED_OR_HELD);
        assert_eq!(outcome.status, "held");
        assert!(outcome.message.contains("already holds upgrade.lock"));
    }
}
