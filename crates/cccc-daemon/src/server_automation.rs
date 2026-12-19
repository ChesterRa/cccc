use cccc_core::HomeLayout;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, JoinSet};

use crate::dispatch_concurrency::DispatchLocks;
use crate::dispatch_timing::Work;
use crate::ops::{actor_delivery, automation_runtime};
use crate::session_owner::OwnerObservations;

const GROUP_CONCURRENCY: usize = 4;
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(250);
/// Drain passes one wake run may chain before yielding. Work still pending
/// afterwards keeps its level flag or waits for the next wake or the 5 s
/// tick, so the bound cannot lose it.
const MAX_DRAIN_PASSES: usize = 8;

pub struct AutomationScheduler {
    task: Option<JoinHandle<()>>,
    cancelled: Arc<AtomicBool>,
    last_unread_tick: Instant,
}

impl AutomationScheduler {
    const UNREAD_INTERVAL: Duration = Duration::from_secs(60);

    pub fn new() -> Self {
        Self {
            task: None,
            cancelled: Arc::new(AtomicBool::new(false)),
            last_unread_tick: Instant::now(),
        }
    }

    pub fn trigger(&mut self, home: HomeLayout, locks: DispatchLocks, drain_only: bool) {
        if self.task.as_ref().is_some_and(|task| !task.is_finished()) {
            return;
        }
        self.task.take();
        // A drain wake must not consume the periodic unread check: only a
        // full pass may run it, and the 5 s tick stays its fallback.
        let include_unread = !drain_only && self.take_unread_due();
        self.task = Some(tokio::spawn(run(
            home,
            locks,
            include_unread,
            drain_only,
            Arc::clone(&self.cancelled),
        )));
    }

    pub fn is_running(&self) -> bool {
        self.task.is_some()
    }

    pub async fn wait_current(&mut self) {
        if let Some(task) = self.task.as_mut() {
            let _ = task.await;
        }
        self.task = None;
    }

    pub async fn finish(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(mut task) = self.task.take()
            && tokio::time::timeout(SHUTDOWN_TIMEOUT, &mut task)
                .await
                .is_err()
        {
            task.abort();
            let _ = task.await;
            tracing::warn!("automation shutdown timed out; cancelled the active maintenance task");
        }
    }

    fn take_unread_due(&mut self) -> bool {
        if self.last_unread_tick.elapsed() < Self::UNREAD_INTERVAL {
            return false;
        }
        self.last_unread_tick = Instant::now();
        true
    }
}

async fn run(
    home: HomeLayout,
    locks: DispatchLocks,
    include_unread: bool,
    drain_only: bool,
    cancelled: Arc<AtomicBool>,
) {
    // Consume the wake before deciding there is nothing to drain, so the
    // level flag cannot retrigger this run forever. Work arriving after the
    // check sets it again and wakes the next run.
    let _ = actor_delivery::take_drain_pending();
    if drain_only && automation_runtime::pending_delivery_group_ids().is_empty() {
        return;
    }
    // One owner observation per run; every pass below shares the snapshot.
    let observed_home = home.clone();
    let observation = tokio::task::spawn_blocking(move || {
        let local = automation_runtime::prepare_local_exited(&observed_home);
        let owners = crate::session_owner::observe_owners_for_maintenance(&observed_home)
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "maintenance owner observation failed");
                OwnerObservations::unavailable(&observed_home)
            });
        (local, owners)
    })
    .await;
    let (mut local, observed) = match observation {
        Ok(observation) => observation,
        Err(error) => {
            tracing::warn!(%error, "maintenance owner observation task failed");
            (BTreeMap::new(), OwnerObservations::unavailable(&home))
        }
    };
    let observed = Arc::new(observed);
    let mut unread = include_unread;
    let mut full_pending = !drain_only;
    let mut drain_passes = 0usize;
    loop {
        let _ = actor_delivery::take_drain_pending();
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        if full_pending {
            full_pending = false;
            full_pass(
                &home,
                &locks,
                unread,
                std::mem::take(&mut local),
                &observed,
                &cancelled,
            )
            .await;
        } else {
            drain_passes += 1;
            drain_pass(&home, &locks, &observed, &cancelled).await;
        }
        unread = false;
        if cancelled.load(Ordering::Acquire)
            || !actor_delivery::has_drain_pending()
            || drain_passes >= MAX_DRAIN_PASSES
        {
            return;
        }
    }
}

#[cfg(test)]
static MAINTENANCE_PASSES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
static MAINTAINED_GROUPS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn record_maintained(group_id: &str) {
    if let Ok(mut groups) = MAINTAINED_GROUPS.lock() {
        groups.push(group_id.to_owned());
    }
}

/// The periodic pass: every Group, local exits and the due unread check.
async fn full_pass(
    home: &HomeLayout,
    locks: &DispatchLocks,
    include_unread: bool,
    local: BTreeMap<String, Vec<cccc_runtime::SessionStatus>>,
    observed: &Arc<OwnerObservations>,
    cancelled: &Arc<AtomicBool>,
) {
    #[cfg(test)]
    MAINTENANCE_PASSES.fetch_add(1, Ordering::AcqRel);
    if cancelled.load(Ordering::Acquire) {
        return;
    }
    let pending = automation_runtime::pending_delivery_group_ids();
    drain_local_completions(home, locks, &pending, cancelled).await;
    if cancelled.load(Ordering::Acquire) {
        return;
    }
    let mut group_ids = discover_groups(home.clone(), locks.clone())
        .await
        .into_iter()
        .collect::<BTreeSet<_>>();
    group_ids.extend(automation_runtime::pending_delivery_group_ids());
    group_ids.extend(local.keys().cloned());
    group_ids.extend(observed.exit_group_ids());
    run_groups(
        home.clone(),
        locks.clone(),
        include_unread,
        group_ids,
        local,
        Arc::clone(observed),
        Arc::clone(cancelled),
    )
    .await;
}

/// A wake pass: only the Groups with pending delivery work, sharing the
/// run's owner observation. Exit reconciliation stays with the periodic pass.
async fn drain_pass(
    home: &HomeLayout,
    locks: &DispatchLocks,
    observed: &Arc<OwnerObservations>,
    cancelled: &Arc<AtomicBool>,
) {
    #[cfg(test)]
    MAINTENANCE_PASSES.fetch_add(1, Ordering::AcqRel);
    let groups = automation_runtime::pending_delivery_group_ids();
    drain_local_completions(home, locks, &groups, cancelled).await;
    if cancelled.load(Ordering::Acquire) {
        return;
    }
    let group_ids = groups.into_iter().collect::<BTreeSet<_>>();
    run_groups(
        home.clone(),
        locks.clone(),
        false,
        group_ids,
        BTreeMap::new(),
        Arc::clone(observed),
        Arc::clone(cancelled),
    )
    .await;
}

async fn drain_local_completions(
    home: &HomeLayout,
    locks: &DispatchLocks,
    groups: &[String],
    cancelled: &AtomicBool,
) {
    let semaphore = Arc::new(Semaphore::new(GROUP_CONCURRENCY));
    let mut tasks = JoinSet::new();
    for group_id in groups {
        let Ok(permit) = semaphore.clone().acquire_owned().await else {
            break;
        };
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        let (home, locks, group_id) = (home.clone(), locks.clone(), group_id.clone());
        tasks.spawn(async move {
            let started = Instant::now();
            let lock = locks.group_write(&group_id).await.timed(started);
            let _ = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                lock.run(Work::Maintenance("delivery_drain", &group_id), || {
                    actor_delivery::drain_local_completions(&home, &group_id);
                });
            })
            .await;
        });
    }
    while tasks.join_next().await.is_some() {}
}

async fn run_groups(
    home: HomeLayout,
    locks: DispatchLocks,
    include_unread: bool,
    group_ids: BTreeSet<String>,
    mut exited: BTreeMap<String, Vec<cccc_runtime::SessionStatus>>,
    observed: Arc<OwnerObservations>,
    cancelled: Arc<AtomicBool>,
) {
    let semaphore = Arc::new(Semaphore::new(GROUP_CONCURRENCY));
    let mut tasks = JoinSet::new();
    for group_id in group_ids {
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        let group_exits = exited.remove(&group_id).unwrap_or_default();
        let permit = semaphore.clone().acquire_owned().await;
        let Ok(concurrency_permit) = permit else {
            break;
        };
        let home = home.clone();
        let locks = locks.clone();
        let task_cancelled = Arc::clone(&cancelled);
        let observed = Arc::clone(&observed);
        tasks.spawn(async move {
            #[cfg(test)]
            record_maintained(&group_id);
            let (prepare_home, prepare_group, prepare_observed) =
                (home.clone(), group_id.clone(), observed.clone());
            let prepared = tokio::task::spawn_blocking(move || {
                automation_runtime::prepare_maintenance(
                    &prepare_home,
                    &prepare_group,
                    include_unread,
                    &prepare_observed,
                )
            })
            .await
            .ok()
            .flatten();
            if task_cancelled.load(Ordering::Acquire) {
                return;
            }
            let started = Instant::now();
            let lock = locks.group_write(&group_id).await.timed(started);
            if task_cancelled.load(Ordering::Acquire) {
                return;
            }
            let _ = tokio::task::spawn_blocking(move || {
                let _concurrency_permit = concurrency_permit;
                lock.run(
                    Work::Maintenance("automation_group_tick", &group_id),
                    || {
                        if task_cancelled.load(Ordering::Acquire) {
                            return;
                        }
                        automation_runtime::maintain_group(
                            &home,
                            &group_id,
                            group_exits,
                            &observed,
                        );
                        if task_cancelled.load(Ordering::Acquire) {
                            return;
                        }
                        if let Some(prepared) = prepared {
                            automation_runtime::apply_maintenance(
                                &home,
                                prepared,
                                &observed,
                                &task_cancelled,
                            );
                        }
                    },
                );
            })
            .await;
        });
    }
    while tasks.join_next().await.is_some() {}
}

async fn discover_groups(home: HomeLayout, locks: DispatchLocks) -> Vec<String> {
    let lock = locks.global_read().await;
    tokio::task::spawn_blocking(move || {
        let _lock = lock;
        crate::ops::automation_runtime::group_ids(&home)
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::DaemonRequest;
    use cccc_core::GroupStore;
    use serde_json::{Map, json};

    #[test]
    fn unread_work_runs_at_most_once_per_interval() {
        let mut scheduler = AutomationScheduler {
            task: None,
            cancelled: Arc::new(AtomicBool::new(false)),
            last_unread_tick: Instant::now() - AutomationScheduler::UNREAD_INTERVAL,
        };
        assert!(scheduler.take_unread_due());
        assert!(!scheduler.take_unread_due());
    }

    #[tokio::test]
    async fn a_busy_group_does_not_block_global_reads_during_automation() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("automation", "")
            .expect("group");
        let locks = DispatchLocks::default();
        let blocked = locks.group_write(&group.group_id).await;
        let task = tokio::spawn(run_groups(
            home,
            locks.clone(),
            false,
            BTreeSet::from([group.group_id]),
            BTreeMap::new(),
            Arc::new(OwnerObservations::default()),
            Arc::new(AtomicBool::new(false)),
        ));
        tokio::time::sleep(Duration::from_millis(20)).await;

        let request = DaemonRequest {
            v: 1,
            op: "group_list".into(),
            args: json!({}).as_object().cloned().unwrap_or_else(Map::new),
        };
        assert!(
            tokio::time::timeout(Duration::from_millis(50), locks.acquire(&request))
                .await
                .is_ok(),
            "automation must not queue a global writer behind one busy group"
        );
        drop(blocked);
        task.await.expect("automation task");
    }

    #[tokio::test]
    async fn shutdown_cancels_a_stalled_automation_task() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let mut scheduler = AutomationScheduler {
            task: Some(tokio::spawn(async move {
                let _ = tokio::task::spawn_blocking(move || {
                    while !worker_cancelled.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                })
                .await;
            })),
            cancelled,
            last_unread_tick: Instant::now(),
        };

        tokio::time::timeout(Duration::from_secs(1), scheduler.finish())
            .await
            .expect("automation shutdown must be bounded");
        assert!(scheduler.task.is_none());
    }

    #[tokio::test]
    async fn repeated_refill_source_read_errors_do_not_busy_loop_maintenance() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("refill error loop", "").expect("group");
        let mut actor = cccc_contracts::Actor::new("peer1");
        actor.external_session_id = "ext-session-1".into();
        group.actors.push(actor.clone());
        store.save(&group).expect("save actor");
        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let _ = std::fs::remove_file(&ledger_path);
        std::fs::create_dir_all(&ledger_path).expect("replace ledger with dir to force read error");

        let _ = actor_delivery::take_drain_pending();
        let before = MAINTENANCE_PASSES.load(Ordering::Acquire);
        let locks = DispatchLocks::default();
        let mut scheduler = AutomationScheduler::new();

        actor_delivery::dispatch_unread(&home, &group, &actor.id);
        assert!(actor_delivery::has_drain_pending());
        scheduler.trigger(home.clone(), locks.clone(), true);

        let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(deadline) => break,
                _ = actor_delivery::drain_notified() => {
                    scheduler.trigger(home.clone(), locks.clone(), true);
                }
                _ = scheduler.wait_current(), if scheduler.is_running() => {
                    if actor_delivery::has_drain_pending() {
                        scheduler.trigger(home.clone(), locks.clone(), true);
                    }
                }
            }
        }

        scheduler.finish().await;
        actor_delivery::shutdown_group(&group.group_id);
        let passes = MAINTENANCE_PASSES
            .load(Ordering::Acquire)
            .saturating_sub(before);
        assert!(
            (1..=2).contains(&passes),
            "expected 1..=2 bounded maintenance passes in 500 ms on persistent source read error, got {passes}"
        );
    }

    #[tokio::test]
    async fn drain_passes_visit_only_groups_with_pending_work() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut pending = Vec::new();
        for name in ["pending one", "pending two", "pending three"] {
            let mut group = store.create(name, "").expect("group");
            let mut actor = cccc_contracts::Actor::new("peer1");
            actor.external_session_id = "ext-session-1".into();
            group.actors.push(actor.clone());
            store.save(&group).expect("save actor");
            let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
            let _ = std::fs::remove_file(&ledger_path);
            std::fs::create_dir_all(&ledger_path).expect("replace ledger with dir");
            pending.push((group, actor));
        }
        let idle = store.create("idle group", "").expect("idle group");

        let _ = actor_delivery::take_drain_pending();
        if let Ok(mut groups) = MAINTAINED_GROUPS.lock() {
            groups.clear();
        }
        let before = MAINTENANCE_PASSES.load(Ordering::Acquire);

        // Sustained load: every pending Group fails its source read on each
        // pass, so the work never clears during the run.
        for (group, actor) in &pending {
            actor_delivery::dispatch_unread(&home, group, &actor.id);
        }
        assert!(actor_delivery::has_drain_pending());
        run(
            home.clone(),
            DispatchLocks::default(),
            false,
            true,
            Arc::new(AtomicBool::new(false)),
        )
        .await;
        for (group, _) in &pending {
            actor_delivery::shutdown_group(&group.group_id);
        }

        let visited = MAINTAINED_GROUPS.lock().expect("maintained").clone();
        for (group, _) in &pending {
            assert!(
                visited.contains(&group.group_id),
                "pending group {} was not drained: {visited:?}",
                group.group_id
            );
        }
        assert!(
            visited
                .iter()
                .all(|id| pending.iter().any(|(group, _)| &group.group_id == id)),
            "drain pass visited groups without pending work: {visited:?}"
        );
        assert!(!visited.contains(&idle.group_id));
        let passes = MAINTENANCE_PASSES.load(Ordering::Acquire) - before;
        assert!(
            passes <= MAX_DRAIN_PASSES,
            "sustained pending work must stay within the drain bound, got {passes} passes"
        );
    }
}
