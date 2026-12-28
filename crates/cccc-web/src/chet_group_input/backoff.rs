//! Waiting after Chet's turn for a Group message failed.
//!
//! A message handed over is never handed over again. While the provider refuses
//! every turn, reading on would therefore use up all that waits within seconds.
//! So Chet pauses, then tries one message at a time until a turn completes.

use std::time::Duration;

use cccc_daemon::experimental_codex_voice::{AnalystCompletionSource, AnalystLifecycleEvent};
use chrono::{DateTime, SecondsFormat, Utc};
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio::time::Instant;

/// The pause after the first failure in a row, the second, and so on. The last
/// one repeats.
pub(super) const PAUSES: [Duration; 5] = [
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(10 * 60),
    Duration::from_secs(20 * 60),
    Duration::from_secs(30 * 60),
];

pub(super) type Events = Receiver<AnalystLifecycleEvent>;

/// Group messages wait because Chet's turn for the last one failed.
pub(super) struct Backoff {
    failures: usize,
    until: Instant,
    next_try_at: DateTime<Utc>,
    /// From the Chet that failed, everything after that turn.
    events: Events,
}

impl Backoff {
    pub fn after(previous: Option<&Self>, events: Events, pauses: &[Duration; 5]) -> Self {
        let failures = previous.map_or(0, |previous| previous.failures) + 1;
        let pause = pauses[failures.min(pauses.len()) - 1];
        Self {
            failures,
            until: Instant::now() + pause,
            next_try_at: Utc::now() + pause,
            events,
        }
    }

    /// When the next try is due, as Chet's status shows it.
    pub fn shown_time(&self) -> String {
        self.next_try_at.to_rfc3339_opts(SecondsFormat::Secs, true)
    }

    /// By either clock: only one of them goes on while the computer sleeps.
    pub fn is_due(&self) -> bool {
        Instant::now() >= self.until || Utc::now() >= self.next_try_at
    }

    /// When to ask again whether it is due.
    pub fn look_again_at(&self) -> Instant {
        self.until.min(Instant::now() + Duration::from_secs(5))
    }

    /// Returns once Chet completes any turn, or is no longer the Chet that failed.
    pub async fn recovered(&mut self) {
        loop {
            match self.events.recv().await {
                Ok(AnalystLifecycleEvent::Disconnected | AnalystLifecycleEvent::Retired)
                | Err(RecvError::Closed) => return,
                Ok(event) if completed(&event) == Some(true) => return,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
            }
        }
    }
}

/// Whether the Runtime completed this turn or failed it. A turn that was
/// stopped, or whose end nobody saw, says nothing about the next one.
fn completed(event: &AnalystLifecycleEvent) -> Option<bool> {
    match event {
        AnalystLifecycleEvent::Completed {
            source: AnalystCompletionSource::Runtime,
            status,
            ..
        } => match status.as_str() {
            "completed" | "result_too_large" => Some(true),
            "failed" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Reads on to the end of Chet's turn for this input and returns whether the
/// Runtime completed or failed it. None when that is not known.
pub(super) async fn turn_of(events: &mut Events, id: &str) -> Option<bool> {
    loop {
        match events.recv().await {
            Ok(AnalystLifecycleEvent::Disconnected | AnalystLifecycleEvent::Retired)
            | Err(RecvError::Closed) => return None,
            Ok(event) => {
                if let AnalystLifecycleEvent::Completed { delegation_ids, .. } = &event
                    && delegation_ids.iter().any(|own| own == id)
                {
                    return completed(&event);
                }
            }
            Err(RecvError::Lagged(_)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::broadcast::{Sender, channel};

    fn end(id: &str, source: AnalystCompletionSource, status: &str) -> AnalystLifecycleEvent {
        AnalystLifecycleEvent::Completed {
            source,
            turn_id: "turn".into(),
            delegation_id: id.into(),
            delegation_ids: vec!["earlier".into(), id.into()],
            status: status.into(),
            error: String::new(),
            result: String::new(),
            speakable: false,
        }
    }

    fn by_runtime(id: &str, status: &str) -> AnalystLifecycleEvent {
        end(id, AnalystCompletionSource::Runtime, status)
    }

    fn failed(events: Events, previous: Option<&Backoff>) -> Backoff {
        Backoff::after(previous, events, &PAUSES)
    }

    #[tokio::test(start_paused = true)]
    async fn each_failure_in_a_row_waits_longer_up_to_half_an_hour() {
        let (sender, _) = channel(1);
        let mut last = None::<Backoff>;
        for minutes in [1, 5, 10, 20, 30, 30] {
            let next = failed(sender.subscribe(), last.as_ref());
            let pause = Duration::from_secs(minutes * 60);
            assert!(
                next.next_try_at - Utc::now() > chrono::TimeDelta::seconds(minutes as i64 * 60 - 5)
            );
            tokio::time::advance(pause - Duration::from_millis(1)).await;
            assert!(!next.is_due(), "{minutes}");
            tokio::time::advance(Duration::from_millis(1)).await;
            assert!(next.is_due(), "{minutes}");
            last = Some(next);
        }
    }

    #[tokio::test]
    async fn a_pause_that_the_computer_slept_through_is_due() {
        let (sender, _) = channel(1);
        let mut backoff = failed(sender.subscribe(), None);
        assert!(!backoff.is_due());
        backoff.next_try_at = Utc::now() - chrono::TimeDelta::hours(6);
        assert!(backoff.is_due());
    }

    async fn told(send: impl FnOnce(&Sender<AnalystLifecycleEvent>)) -> Option<bool> {
        let (sender, mut events) = channel(4);
        send(&sender);
        drop(sender);
        turn_of(&mut events, "mine").await
    }

    #[tokio::test]
    async fn only_the_runtimes_word_on_this_turn_counts() {
        use AnalystCompletionSource as Source;
        let ends = [
            (Source::Runtime, "completed", Some(true)),
            (Source::Runtime, "result_too_large", Some(true)),
            (Source::Runtime, "failed", Some(false)),
            // The user stopped it.
            (Source::Runtime, "cancelled", None),
            (Source::Runtime, "interrupted", None),
            // CCCC did not see how it ended, or never sent it.
            (Source::HostUnconfirmed, "failed", None),
            (Source::HostNotStarted, "failed", None),
            (Source::RuntimeNotStarted, "failed", None),
            (Source::HostGroupWaitExpired, "cancelled", None),
        ];
        for (source, status, expected) in ends {
            let result = told(|sender| {
                sender.send(by_runtime("other", "failed")).ok();
                sender.send(end("mine", source, status)).ok();
                sender.send(by_runtime("other", "completed")).ok();
            });
            assert_eq!(result.await, expected, "{source:?} {status}");
        }
        assert_eq!(told(|_| ()).await, None, "Chet is gone");
        let gap = told(|sender| {
            for _ in 0..9 {
                sender.send(by_runtime("other", "completed")).ok();
            }
            sender.send(by_runtime("mine", "failed")).ok();
        });
        assert_eq!(gap.await, Some(false), "older events were dropped");
    }

    #[tokio::test(start_paused = true)]
    async fn any_completed_turn_or_another_chet_ends_the_pause() {
        let recovers = async |event: Option<AnalystLifecycleEvent>| {
            let (sender, events) = channel(4);
            let mut backoff = failed(events, None);
            sender.send(by_runtime("private", "failed")).ok();
            sender.send(by_runtime("private", "cancelled")).ok();
            match event {
                Some(event) => sender.send(event).map(drop).expect("subscribed"),
                None => drop(sender.clone()),
            }
            let wait = tokio::time::timeout(Duration::from_secs(9), backoff.recovered());
            wait.await.is_ok()
        };
        assert!(!recovers(None).await, "nothing but failures");
        assert!(recovers(Some(by_runtime("private", "completed"))).await);
        assert!(recovers(Some(AnalystLifecycleEvent::Disconnected)).await);
        assert!(recovers(Some(AnalystLifecycleEvent::Retired)).await);
        let (sender, events) = channel(4);
        let mut backoff = failed(events, None);
        drop(sender);
        backoff.recovered().await;
    }
}
