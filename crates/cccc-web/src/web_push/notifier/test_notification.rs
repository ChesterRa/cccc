//! A manual test is scoped to one browser binding. It never enters a Group
//! ledger or the retry queue for open requests.
use super::super::store::endpoint_hash;
use super::{HomeLayout, Outcome, Owner, Permit, PushStore, Sender, Subscription, owner_permit};
use futures_util::{StreamExt, stream};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until};

pub(crate) const DELAY: Duration = Duration::from_secs(5);
pub(crate) const COOLDOWN: Duration = Duration::from_secs(30);
const LIMIT: usize = 64;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Locale {
    Zh,
    En,
    Ja,
}

impl Locale {
    fn body(self) -> &'static str {
        match self {
            Self::Zh => "这是 CCCC 测试通知。",
            Self::En => "This is a CCCC test notification.",
            Self::Ja => "CCCC のテスト通知です。",
        }
    }
}

pub(super) struct Pending {
    due: Instant,
    binding: String,
    owner: Owner,
    origin: String,
    endpoint_hash: String,
    locale: Locale,
}

#[derive(Default)]
pub(crate) struct Queue {
    tx: OnceLock<mpsc::Sender<Pending>>,
    cooldowns: Mutex<HashMap<String, Instant>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ScheduleError {
    Cooldown(u64),
    Unavailable,
}

impl Queue {
    pub(super) fn listen(&self) -> mpsc::Receiver<Pending> {
        let (tx, rx) = mpsc::channel(LIMIT);
        self.tx.set(tx).expect("one sender per Web runtime");
        rx
    }

    pub(crate) fn schedule(
        &self,
        target: Subscription,
        locale: Locale,
    ) -> Result<(), ScheduleError> {
        let tx = self.tx.get().ok_or(ScheduleError::Unavailable)?;
        let hash = endpoint_hash(&target.endpoint);
        let mut cooldowns = self
            .cooldowns
            .lock()
            .map_err(|_| ScheduleError::Unavailable)?;
        let now = Instant::now();
        cooldowns.retain(|_, until| *until > now);
        if let Some(until) = cooldowns.get(&hash) {
            let remaining = *until - now;
            return Err(ScheduleError::Cooldown(
                remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0),
            ));
        }
        if cooldowns.len() >= LIMIT {
            return Err(ScheduleError::Unavailable);
        }
        tx.try_send(Pending {
            due: now + DELAY,
            binding: target.binding,
            owner: target.owner,
            origin: target.origin,
            endpoint_hash: hash.clone(),
            locale,
        })
        .map_err(|_| ScheduleError::Unavailable)?;
        cooldowns.insert(hash, now + COOLDOWN);
        Ok(())
    }
}

pub(super) async fn run(home: &HomeLayout, sender: &Sender, rx: mpsc::Receiver<Pending>) {
    stream::unfold(rx, |mut rx| async {
        rx.recv().await.map(|item| (item, rx))
    })
    .for_each_concurrent(LIMIT, |item| send(home, sender, item))
    .await;
}

async fn send(home: &HomeLayout, sender: &Sender, item: Pending) {
    sleep_until(item.due).await;
    // Re-read the current key and binding after the user has had time to
    // lock the device. Neither a replacement binding nor a new token inherits a test.
    let store = PushStore::new(home.clone());
    let Ok(Some((key, subscriptions))) = store.snapshot() else {
        return;
    };
    let Some(target) = subscriptions.into_iter().find(|s| {
        s.binding == item.binding
            && s.owner == item.owner
            && s.origin == item.origin
            && endpoint_hash(&s.endpoint) == item.endpoint_hash
    }) else {
        return;
    };
    if !matches!(owner_permit(home, &target.owner, None), Permit::Send) {
        return;
    }
    let payload = json!({"web_push":8030, "notification":{
        "title":"CCCC", "body":item.locale.body(), "tag":"cccc-test",
        "navigate":format!("{}/ui/",target.origin),
    }})
    .to_string();
    if sender.send(&key, &target, payload.as_bytes()).await == Outcome::Gone {
        let _ = store.forget(&[target.binding].into());
    }
}
