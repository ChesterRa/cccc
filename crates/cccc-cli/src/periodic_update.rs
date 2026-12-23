//! Release discovery shared by one Web host and its terminal interface.

use std::future::{Future, pending};
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cccc_core::{HomeLayout, fs, settings};
use cccc_web::{AutomaticUpdateAction, AutomaticUpdateStatus, ReleaseNotice, UpdateRejection};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};

use crate::commands::update::{self, InstallationOwner};
use crate::update_checker::release_notes_url;

/// A start checks once it has settled, unless the last answer is this recent.
const FIRST_CHECK: i64 = 10;
const FIRST_JITTER: i64 = 20;
const RECENT: i64 = 60 * 60;
/// After a check that got no answer.
const RETRY: i64 = 60 * 60;
const RETRY_JITTER: i64 = 10 * 60;
const PERIOD: i64 = 24 * 60 * 60;
const PERIOD_JITTER: i64 = 2 * 60 * 60;

#[derive(Clone)]
pub(crate) struct PeriodicUpdate {
    status: watch::Receiver<AutomaticUpdateStatus>,
    serving: watch::Sender<bool>,
    changes: mpsc::Sender<Change>,
}

type ChangeResult = Result<AutomaticUpdateStatus, UpdateRejection>;

enum Change {
    Set {
        action: AutomaticUpdateAction,
        reply: oneshot::Sender<ChangeResult>,
    },
    /// Someone asked the release index and it answered.
    Found {
        latest: String,
        reply: oneshot::Sender<()>,
    },
}

impl PeriodicUpdate {
    /// Debug and CI builds do not start a worker. A source build has one, but
    /// checks only once its user turned that on.
    pub(crate) fn for_host(home: HomeLayout) -> Option<Self> {
        if cfg!(any(test, debug_assertions))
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
                update::is_release_build(),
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
            .send(Change::Set { action, reply })
            .await
            .map_err(|_| unavailable())?;
        result.await.map_err(|_| unavailable())?
    }

    /// Takes the answer of a check someone asked for, so the notice agrees with
    /// what that check showed. Returns once the status has changed.
    pub(crate) async fn found(&self, latest: String) {
        let (reply, done) = oneshot::channel();
        if self
            .changes
            .send(Change::Found { latest, reply })
            .await
            .is_ok()
        {
            let _ = done.await;
        }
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
    /// When the release index last answered.
    checked_at: Option<i64>,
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
    /// Whether to check while the user has not chosen.
    by_default: bool,
    cache: Cache,
}

impl Worker {
    fn new(
        home: HomeLayout,
        current: &'static str,
        channel: &str,
        disabled_by_environment: bool,
        by_default: bool,
    ) -> Self {
        let mut cache = fs::read_json::<Cache>(&cache_path(&home)).unwrap_or_default();
        if cache.channel != channel {
            cache.channel = channel.into();
            cache.latest = None;
            cache.checked_at = None;
            cache.dismissed = None;
        }
        let enabled = !disabled_by_environment && preference(&home, by_default);
        Self {
            home,
            current,
            enabled,
            disabled_by_environment,
            by_default,
            cache,
        }
    }

    fn snapshot(&self, serving: bool) -> AutomaticUpdateStatus {
        let available = self
            .cache
            .latest
            .as_ref()
            .filter(|version| {
                serving && self.enabled && update::is_newer_release(self.current, version)
            })
            .map(|version| ReleaseNotice {
                version: version.clone(),
                release_notes_url: release_notes_url(version),
            });
        let notice = available.clone().filter(|release| {
            self.cache
                .dismissed
                .as_ref()
                .is_none_or(|dismissed| update::is_newer_release(dismissed, &release.version))
        });
        AutomaticUpdateStatus {
            enabled: self.enabled,
            disabled_by_environment: self.disabled_by_environment,
            available,
            notice,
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
                let soon = now + FIRST_CHECK + jitter(FIRST_JITTER);
                let recent = self
                    .cache
                    .checked_at
                    .is_some_and(|checked| (0..RECENT).contains(&(now - checked)));
                next.filter(|_| recent).map_or(soon, |next| next.max(soon))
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
        self.enabled = !self.disabled_by_environment && preference(&self.home, self.by_default);
        if !self.enabled {
            return false;
        }
        self.cache.next_check_at = Some(now + PERIOD + jitter(PERIOD_JITTER));
        self.store(&self.cache).is_ok()
    }

    fn check_finished(
        &mut self,
        result: anyhow::Result<Option<String>>,
        now: i64,
        jitter: &impl Fn(i64) -> i64,
    ) {
        match result {
            Ok(latest) => {
                self.cache.latest = latest;
                self.cache.checked_at = Some(now);
                self.cache.next_check_at = Some(now + PERIOD + jitter(PERIOD_JITTER));
            }
            Err(_) => self.cache.next_check_at = Some(now + RETRY + jitter(RETRY_JITTER)),
        }
        // This run shows the answer even if the next start cannot read it.
        let _ = self.store(&self.cache);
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
                self.enabled = preference(&self.home, self.by_default);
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
                    match change {
                        Change::Set { action, reply } => {
                            let answer = self.apply(action, running);
                            if !self.enabled {
                                checking = None;
                            }
                            status.send_replace(self.snapshot(running));
                            let _ = reply.send(answer);
                        }
                        Change::Found { latest, reply } => {
                            // It is at least as new as what a check under way would say.
                            checking = None;
                            self.check_finished(Ok(Some(latest)), now(), &jitter);
                            status.send_replace(self.snapshot(running));
                            let _ = reply.send(());
                        }
                    }
                }
                result = wait_for_check(&mut checking) => {
                    checking = None;
                    self.check_finished(result, now(), &jitter);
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

/// The user's choice, or `by_default` without one. Settings that cannot be
/// read never turn checks on.
fn preference(home: &HomeLayout, by_default: bool) -> bool {
    stored_preference(home).is_ok_and(|choice| choice.unwrap_or(by_default))
}

fn stored_preference(home: &HomeLayout) -> io::Result<Option<bool>> {
    let path = home.root().join("settings.yaml");
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let global: settings::GlobalSettings = fs::read_yaml(&path)?;
    let Some(update) = global.extra.get("update") else {
        return Ok(None);
    };
    let invalid = || io::Error::other("invalid update.auto_check setting");
    let update = update.as_object().ok_or_else(invalid)?;
    match update.get("auto_check") {
        None => Ok(None),
        Some(value) => value.as_bool().map(Some).ok_or_else(invalid),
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

#[cfg(test)]
#[path = "periodic_update_tests.rs"]
mod tests;
