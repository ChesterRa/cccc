//! Release discovery shared by one Web host and its terminal interface.

use std::future::{Future, pending};
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cccc_core::settings::{AutoUpgradeMode, AutoUpgradeSettings};
use cccc_core::upgrade::{DEFAULT_UPGRADE_REPO, UpgradePaths, check_apply_blocked};
use cccc_core::{HomeLayout, fs, settings};
use cccc_web::{AutomaticUpdateAction, AutomaticUpdateStatus, ReleaseNotice, UpdateRejection};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};

use crate::commands::update::{self, InstallationOwner};
use crate::commands::upgrade::build_http_fetcher;
use crate::update_checker::release_notes_url;
use crate::upgrade::engine::{
    DaemonOps, LiveDaemonOps, UpgradeEngine, UpgradeMode, UpgradeOutcome, UpgradeRequest,
};
use crate::upgrade::release::ReleaseFetcher;
use crate::upgrade::systemd::{SystemctlClient, SystemdControl};

const FIRST_CHECK: i64 = 2 * 60;
const FIRST_JITTER: i64 = 8 * 60;
const PERIOD: i64 = 24 * 60 * 60;
const PERIOD_JITTER: i64 = 2 * 60 * 60;

#[derive(Clone)]
pub(crate) struct PeriodicUpdate {
    status: watch::Receiver<AutomaticUpdateStatus>,
    serving: watch::Sender<bool>,
    changes: mpsc::Sender<Change>,
}

type ChangeResult = Result<AutomaticUpdateStatus, UpdateRejection>;

struct Change {
    action: AutomaticUpdateAction,
    reply: oneshot::Sender<ChangeResult>,
}

impl PeriodicUpdate {
    /// The product's ordinary development and CI builds do not start a worker.
    pub(crate) fn for_release(home: HomeLayout) -> Option<Self> {
        if cfg!(any(test, debug_assertions))
            || option_env!("CCCC_RELEASE_ARTIFACT") != Some("1")
            || env_flag("CI")
            || !update::uses_official_release_source()
        {
            return None;
        }
        let installation = update::running_installation().ok()?;
        if !installation.platform_supported || installation.owner == InstallationOwner::Unrecognized
        {
            return None;
        }
        let channel = installation.channel;
        Some(Self::spawn(
            Worker::new(
                home,
                crate::PRODUCT_VERSION,
                update::channel_name(channel),
                env_flag("CCCC_DISABLE_UPDATE_CHECK"),
            ),
            || {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64
            },
            |range| (uuid::Uuid::new_v4().as_u128() % (range as u128 + 1)) as i64,
            move || update::check_official_release(channel),
        ))
    }

    fn spawn<N, J, C, F>(worker: Worker, now: N, jitter: J, check: C) -> Self
    where
        N: Fn() -> i64 + Send + 'static,
        J: Fn(i64) -> i64 + Send + 'static,
        C: Fn() -> F + Send + 'static,
        F: Future<Output = anyhow::Result<Option<String>>> + Send + 'static,
    {
        let (status_tx, status) = watch::channel(worker.snapshot(false));
        let (serving, serving_rx) = watch::channel(false);
        let (changes, changes_rx) = mpsc::channel(8);
        tokio::spawn(worker.run(status_tx, serving_rx, changes_rx, now, jitter, check));
        Self {
            status,
            serving,
            changes,
        }
    }

    pub(crate) fn snapshot(&self) -> AutomaticUpdateStatus {
        self.status.borrow().clone()
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<AutomaticUpdateStatus> {
        self.status.clone()
    }

    pub(crate) fn set_serving(&self, serving: bool) {
        self.serving.send_replace(serving);
    }

    pub(crate) async fn change(&self, action: AutomaticUpdateAction) -> ChangeResult {
        let (reply, result) = oneshot::channel();
        self.changes
            .send(Change { action, reply })
            .await
            .map_err(|_| unavailable())?;
        result.await.map_err(|_| unavailable())?
    }
}

pub(crate) fn unavailable() -> UpdateRejection {
    reject(
        "automatic_update_unavailable",
        "Automatic update checks are unavailable in this installation",
    )
}

fn reject(code: &str, message: &str) -> UpdateRejection {
    UpdateRejection {
        code: code.into(),
        message: message.into(),
    }
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|raw| {
        matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
struct Cache {
    channel: String,
    next_check_at: Option<i64>,
    latest: Option<String>,
    dismissed: Option<String>,
}

fn cache_path(home: &HomeLayout) -> PathBuf {
    home.root().join("update/check.json")
}

struct Worker {
    home: HomeLayout,
    current: &'static str,
    enabled: bool,
    disabled_by_environment: bool,
    cache: Cache,
}

impl Worker {
    fn new(
        home: HomeLayout,
        current: &'static str,
        channel: &str,
        disabled_by_environment: bool,
    ) -> Self {
        let mut cache = fs::read_json::<Cache>(&cache_path(&home)).unwrap_or_default();
        if cache.channel != channel {
            cache.channel = channel.into();
            cache.latest = None;
            cache.dismissed = None;
        }
        let enabled = !disabled_by_environment && preference(&home).unwrap_or(false);
        Self {
            home,
            current,
            enabled,
            disabled_by_environment,
            cache,
        }
    }

    fn snapshot(&self, serving: bool) -> AutomaticUpdateStatus {
        let notice = self.cache.latest.as_ref().filter(|version| {
            serving
                && self.enabled
                && update::is_newer_release(self.current, version)
                && self
                    .cache
                    .dismissed
                    .as_ref()
                    .is_none_or(|dismissed| update::is_newer_release(dismissed, version))
        });
        AutomaticUpdateStatus {
            enabled: self.enabled,
            disabled_by_environment: self.disabled_by_environment,
            notice: notice.map(|version| ReleaseNotice {
                version: version.clone(),
                release_notes_url: release_notes_url(version),
            }),
        }
    }

    fn store(&self, cache: &Cache) -> io::Result<()> {
        fs::write_json_committed(&cache_path(&self.home), cache)
    }

    fn delay(&mut self, now: i64, first_schedule: bool, jitter: &impl Fn(i64) -> i64) -> Duration {
        let next = self
            .cache
            .next_check_at
            .filter(|next| *next <= now + PERIOD + PERIOD_JITTER);
        let next = match next {
            Some(next) if !first_schedule => next,
            next => {
                let earliest = now + FIRST_CHECK + jitter(FIRST_JITTER);
                next.map_or(earliest, |next| next.max(earliest))
            }
        };
        if self.cache.next_check_at != Some(next) {
            self.cache.next_check_at = Some(next);
            let _ = self.store(&self.cache);
        }
        Duration::from_secs(next.saturating_sub(now).max(0) as u64)
    }

    /// Reserve a slot durably before connecting, including on an eventual timeout.
    fn reserve_attempt(&mut self, now: i64, jitter: &impl Fn(i64) -> i64) -> bool {
        self.enabled = !self.disabled_by_environment && preference(&self.home).unwrap_or(false);
        if !self.enabled {
            return false;
        }
        self.cache.next_check_at = Some(now + PERIOD + jitter(PERIOD_JITTER));
        self.store(&self.cache).is_ok()
    }

    fn check_finished(&mut self, result: anyhow::Result<Option<String>>) {
        if let Ok(latest) = result {
            let mut cache = self.cache.clone();
            cache.latest = latest;
            if self.store(&cache).is_ok() {
                self.cache = cache;
            }
        }
    }

    fn apply(&mut self, action: AutomaticUpdateAction, serving: bool) -> ChangeResult {
        match action {
            AutomaticUpdateAction::SetEnabled(enabled) => {
                if self.disabled_by_environment {
                    return Err(reject(
                        "automatic_update_disabled",
                        "Automatic update checks are disabled by CCCC_DISABLE_UPDATE_CHECK",
                    ));
                }
                let result = save_preference(&self.home, enabled);
                self.enabled = preference(&self.home).unwrap_or(false);
                result.map_err(|_| {
                    reject(
                        "automatic_update_settings",
                        "Could not save the automatic update setting",
                    )
                })?;
            }
            AutomaticUpdateAction::Dismiss(version) => {
                if self
                    .snapshot(serving)
                    .notice
                    .is_some_and(|notice| notice.version == version)
                {
                    let mut cache = self.cache.clone();
                    cache.dismissed = Some(version);
                    self.store(&cache).map_err(|_| {
                        reject(
                            "automatic_update_settings",
                            "Could not dismiss the update notice",
                        )
                    })?;
                    self.cache = cache;
                }
            }
        }
        Ok(self.snapshot(serving))
    }

    async fn run<N, J, C, F>(
        mut self,
        status: watch::Sender<AutomaticUpdateStatus>,
        mut serving: watch::Receiver<bool>,
        mut changes: mpsc::Receiver<Change>,
        now: N,
        jitter: J,
        check: C,
    ) where
        N: Fn() -> i64,
        J: Fn(i64) -> i64,
        C: Fn() -> F,
        F: Future<Output = anyhow::Result<Option<String>>>,
    {
        let mut checking: Option<Pin<Box<F>>> = None;
        let mut first_schedule = true;
        loop {
            let running = *serving.borrow_and_update();
            let delay = (running && self.enabled && checking.is_none()).then(|| {
                let delay = self.delay(now(), first_schedule, &jitter);
                first_schedule = false;
                delay
            });
            let snapshot = self.snapshot(running);
            status.send_if_modified(|current| {
                if *current == snapshot {
                    return false;
                }
                *current = snapshot;
                true
            });
            tokio::select! {
                biased;
                changed = serving.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    checking = None;
                }
                change = changes.recv() => {
                    let Some(change) = change else { return };
                    let answer = self.apply(change.action, running);
                    if !self.enabled {
                        checking = None;
                    }
                    status.send_replace(self.snapshot(running));
                    let _ = change.reply.send(answer);
                }
                result = wait_for_check(&mut checking) => {
                    checking = None;
                    self.check_finished(result);
                }
                () = wait_for_deadline(delay) => {
                    if self.reserve_attempt(now(), &jitter) {
                        checking = Some(Box::pin(check()));
                    }
                }
            }
        }
    }
}

async fn wait_for_deadline(delay: Option<Duration>) {
    match delay {
        Some(delay) if delay.is_zero() => {}
        Some(delay) => tokio::time::sleep(delay).await,
        None => pending().await,
    }
}

async fn wait_for_check<F: Future>(checking: &mut Option<Pin<Box<F>>>) -> F::Output {
    match checking {
        Some(check) => check.await,
        None => pending().await,
    }
}

fn preference(home: &HomeLayout) -> io::Result<bool> {
    let path = home.root().join("settings.yaml");
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        result => result?,
    };
    let global: settings::GlobalSettings = fs::read_yaml(&path)?;
    let Some(update) = global.extra.get("update") else {
        return Ok(true);
    };
    let invalid = || io::Error::other("invalid update.auto_check setting");
    let update = update.as_object().ok_or_else(invalid)?;
    match update.get("auto_check") {
        None => Ok(true),
        Some(value) => value.as_bool().ok_or_else(invalid),
    }
}

fn save_preference(home: &HomeLayout, enabled: bool) -> io::Result<()> {
    settings::update(home, |global| {
        let update = global.extra.entry("update").or_insert_with(|| json!({}));
        let update = update
            .as_object_mut()
            .ok_or_else(|| io::Error::other("invalid update settings"))?;
        update.insert("auto_check".into(), Value::Bool(enabled));
        Ok(())
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AutoUpgradeTickResult {
    Disabled,
    UpToDate {
        current_version: String,
        target_version: Option<String>,
    },
    Notified {
        current_version: String,
        target_version: String,
        asset_name: String,
    },
    Held {
        reason: String,
    },
    Applied(UpgradeOutcome),
    RolledBack(UpgradeOutcome),
    Failed(String),
}

#[must_use]
pub(crate) fn auto_upgrade_interval(settings: &AutoUpgradeSettings) -> Duration {
    Duration::from_secs(settings.check_interval_hours.max(1).saturating_mul(3600))
}

/// Executes one opt-in automatic upgrade tick according to `GlobalSettings.auto_upgrade`.
///
/// - Off by default (`settings.enabled == false` -> returns `Disabled` with no I/O).
/// - In `NotifyOnly` mode, checks for a newer release matching `channel` or `pin_tag`
///   and emits a loud notice via `daemon.broadcast_notice` without modifying binaries.
/// - In `Apply` mode, checks `check_apply_blocked(&paths)` first; if any hold file,
///   recovery hold, or rollback latch is present, blocks apply and emits a warning notice.
///   Otherwise invokes `UpgradeEngine::run` in `Apply` mode (which emits loud notices on
///   apply or rollback).
pub(crate) fn run_auto_upgrade_tick(
    home: &HomeLayout,
    settings: &AutoUpgradeSettings,
    os: &str,
    arch: &str,
    fetcher: &dyn ReleaseFetcher,
    daemon: &dyn DaemonOps,
    systemd: &dyn SystemdControl,
) -> AutoUpgradeTickResult {
    if !settings.enabled {
        return AutoUpgradeTickResult::Disabled;
    }

    let repo = {
        let trimmed = settings.repo.trim();
        if trimmed.is_empty() {
            DEFAULT_UPGRADE_REPO.to_owned()
        } else {
            trimmed.to_owned()
        }
    };
    let channel = {
        let trimmed = settings.channel.trim();
        if trimmed.is_empty() {
            "stable".to_owned()
        } else {
            trimmed.to_owned()
        }
    };
    let requested_tag = settings
        .pin_tag
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);

    let paths = UpgradePaths::from_home(home);

    match settings.mode {
        AutoUpgradeMode::NotifyOnly => {
            let req = UpgradeRequest {
                mode: UpgradeMode::Check,
                repo,
                channel,
                requested_tag,
                os: os.to_owned(),
                arch: arch.to_owned(),
                force_same_version: false,
            };
            let engine = UpgradeEngine::new(paths, fetcher, daemon, systemd);
            let outcome = engine.run(&req);
            match outcome.status.as_str() {
                "available" => {
                    let target_version = outcome.target_version.clone().unwrap_or_default();
                    let asset_name = outcome.asset_name.clone().unwrap_or_default();
                    let _ = daemon.broadcast_notice(
                        "info",
                        &format!("CCCC upgrade available: {target_version}"),
                        &outcome.message,
                    );
                    AutoUpgradeTickResult::Notified {
                        current_version: outcome.from_version,
                        target_version,
                        asset_name,
                    }
                }
                "up_to_date" => AutoUpgradeTickResult::UpToDate {
                    current_version: outcome.from_version,
                    target_version: outcome.target_version,
                },
                _ => AutoUpgradeTickResult::Failed(outcome.message),
            }
        }
        AutoUpgradeMode::Apply => {
            if let Some(reason) = check_apply_blocked(&paths) {
                let _ = daemon.broadcast_notice("warning", "CCCC automatic upgrade held", &reason);
                return AutoUpgradeTickResult::Held { reason };
            }
            let req = UpgradeRequest {
                mode: UpgradeMode::Apply,
                repo,
                channel,
                requested_tag,
                os: os.to_owned(),
                arch: arch.to_owned(),
                force_same_version: false,
            };
            let engine = UpgradeEngine::new(paths, fetcher, daemon, systemd);
            let outcome = engine.run(&req);
            match outcome.status.as_str() {
                "applied" => AutoUpgradeTickResult::Applied(outcome),
                "rolled_back" => AutoUpgradeTickResult::RolledBack(outcome),
                "up_to_date" => AutoUpgradeTickResult::UpToDate {
                    current_version: outcome.from_version,
                    target_version: outcome.target_version,
                },
                "held" => {
                    let _ = daemon.broadcast_notice(
                        "warning",
                        "CCCC automatic upgrade held",
                        &outcome.message,
                    );
                    AutoUpgradeTickResult::Held {
                        reason: outcome.message,
                    }
                }
                _ => AutoUpgradeTickResult::Failed(outcome.message),
            }
        }
    }
}

pub(crate) struct AutoUpgradeLoopGuard {
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for AutoUpgradeLoopGuard {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// Spawns the opt-in background automatic upgrade loop driven by
/// `GlobalSettings.auto_upgrade` at `check_interval_hours` cadence.
/// Does nothing when `settings.auto_upgrade.enabled` is `false` (the default).
pub(crate) fn spawn_auto_upgrade_loop(home: HomeLayout) -> Option<AutoUpgradeLoopGuard> {
    if cfg!(test) || env_flag("CI") {
        return None;
    }
    let handle = tokio::spawn(async move {
        loop {
            let current_settings = settings::load(&home)
                .map(|global| global.auto_upgrade)
                .unwrap_or_default();
            tokio::time::sleep(auto_upgrade_interval(&current_settings)).await;

            let latest_settings = settings::load(&home)
                .map(|global| global.auto_upgrade)
                .unwrap_or_default();
            if !latest_settings.enabled {
                continue;
            }

            let home_clone = home.clone();
            let rt_handle = tokio::runtime::Handle::current();
            let _ = tokio::task::spawn_blocking(move || {
                let Ok(fetcher) = build_http_fetcher() else {
                    return;
                };
                let daemon = LiveDaemonOps::new(home_clone.clone(), rt_handle);
                let systemd = SystemctlClient;
                let _ = run_auto_upgrade_tick(
                    &home_clone,
                    &latest_settings,
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    &fetcher,
                    &daemon,
                    &systemd,
                );
            })
            .await;
        }
    });
    Some(AutoUpgradeLoopGuard { handle })
}

#[cfg(test)]
#[path = "periodic_update_tests.rs"]
mod tests;
