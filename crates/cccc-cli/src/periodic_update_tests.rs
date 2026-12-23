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
        Worker::new(home.clone(), "0.4.63", "stable", false, true),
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
        Worker::new(home.clone(), "0.4.63", "stable", false, true),
        now,
        |_| 0,
        discovery,
    );
    second.set_serving(true);
    advance(PERIOD - 1).await;
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "a start soon after an answer does not ask again"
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
    assert_eq!(
        dismissed.available.expect("still out").version,
        "0.4.64",
        "dismissing the notice does not hide the release"
    );
    advance(RETRY - 1).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    advance(1).await;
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
    assert!(second.snapshot().available.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_start_checks_soon_unless_the_last_answer_is_recent() {
    for (channel, checked_at, expected) in [
        ("stable", Some(START - RECENT + 1), 0),
        ("stable", Some(START - RECENT), 1),
        ("stable", None, 1),
        // A clock that stepped back does not postpone it.
        ("stable", Some(START + RECENT), 1),
        // Nor does an answer about another channel.
        ("rc", Some(START - 1), 1),
    ] {
        let temp = tempfile::tempdir().expect("home");
        let home = home(temp.path());
        fs::write_json(
            &cache_path(&home),
            &Cache {
                channel: channel.into(),
                next_check_at: Some(START + PERIOD / 2),
                checked_at,
                ..Cache::default()
            },
        )
        .expect("cache");
        let attempts = Arc::new(AtomicUsize::new(0));
        let worker = PeriodicUpdate::spawn(
            Worker::new(home, "0.4.63", "stable", false, true),
            clock(),
            |_| 0,
            {
                let attempts = Arc::clone(&attempts);
                move || {
                    attempts.fetch_add(1, Ordering::SeqCst);
                    ready(Ok(None))
                }
            },
        );
        worker.set_serving(true);
        advance(FIRST_CHECK).await;
        assert_eq!(
            attempts.load(Ordering::SeqCst),
            expected,
            "last answer {channel} {checked_at:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_check_someone_asked_for_settles_the_notice() {
    let temp = tempfile::tempdir().expect("home");
    let home = home(temp.path());
    fs::write_json(
        &cache_path(&home),
        &Cache {
            channel: "stable".into(),
            latest: Some("0.4.64".into()),
            ..Cache::default()
        },
    )
    .expect("cache");
    let attempts = Arc::new(AtomicUsize::new(0));
    let worker = PeriodicUpdate::spawn(
        Worker::new(home.clone(), "0.4.63", "stable", false, true),
        clock(),
        |_| 0,
        {
            let attempts = Arc::clone(&attempts);
            move || {
                attempts.fetch_add(1, Ordering::SeqCst);
                pending::<anyhow::Result<Option<String>>>()
            }
        },
    );
    worker.set_serving(true);
    advance(FIRST_CHECK).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 1, "a check is under way");
    assert_eq!(
        worker.snapshot().available.expect("cached").version,
        "0.4.64"
    );
    // The page has just said that 0.4.63 is the latest release.
    worker.found("0.4.63".into()).await;
    assert_eq!(worker.snapshot().available, None);
    assert_eq!(worker.snapshot().notice, None);
    advance(PERIOD - 1).await;
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "the answer also counts as today's check"
    );
    worker.found("0.4.65".into()).await;
    assert_eq!(worker.snapshot().notice.expect("newer").version, "0.4.65");
    assert_eq!(
        Worker::new(home, "0.4.63", "stable", false, true)
            .snapshot(true)
            .available
            .expect("kept for the next start")
            .version,
        "0.4.65"
    );
}

#[tokio::test(start_paused = true)]
async fn an_answer_shows_even_when_it_cannot_be_saved() {
    let temp = tempfile::tempdir().expect("home");
    let home = home(temp.path());
    let mut worker = Worker::new(home.clone(), "0.4.63", "stable", false, true);
    worker.cache.latest = Some("0.4.64".into());
    // A directory where the file belongs: nothing can be written there.
    std::fs::create_dir_all(cache_path(&home)).expect("blocked cache");
    assert!(worker.store(&worker.cache).is_err());
    worker.check_finished(Ok(Some("0.4.63".into())), START, &|_| 0);
    assert_eq!(worker.snapshot(true).available, None);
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
        Worker::new(home, "0.4.63", "stable", false, true),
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
        Worker::new(home.clone(), "0.4.63", "stable", false, true),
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
    assert!(!preference(&home, true), "persistent setting");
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
    assert!(!Worker::new(first.clone(), "0.4.63", "stable", false, true).enabled);
    assert!(Worker::new(second.clone(), "0.4.63", "stable", false, true).enabled);
    assert!(!Worker::new(second.clone(), "0.4.63", "stable", true, true).enabled);
    fs::write_json(
        &cache_path(&second),
        &Cache {
            channel: "stable".into(),
            latest: Some("0.4.64".into()),
            dismissed: Some("0.4.64".into()),
            next_check_at: Some(START + PERIOD),
            checked_at: None,
        },
    )
    .expect("cached dismissal");
    let dismissed = Worker::new(second.clone(), "0.4.63", "stable", false, true).snapshot(true);
    assert!(dismissed.notice.is_none());
    assert_eq!(dismissed.available.expect("release").version, "0.4.64");
    assert!(
        Worker::new(second, "0.4.63-rc1", "rc", false, true)
            .snapshot(true)
            .available
            .is_none(),
        "another channel's release"
    );
    std::fs::write(
        first.root().join("settings.yaml"),
        "update:\n  auto_check: 'off'\n",
    )
    .expect("malformed setting");
    assert!(!Worker::new(first, "0.4.63", "stable", false, true).enabled);

    // A source build waits for the user's choice, then keeps it.
    let source = home(&temp.path().join("source"));
    let source_build = || Worker::new(source.clone(), "0.4.63", "stable", false, false);
    assert!(!source_build().enabled);
    save_preference(&source, true).expect("preference");
    assert!(source_build().enabled);
}
