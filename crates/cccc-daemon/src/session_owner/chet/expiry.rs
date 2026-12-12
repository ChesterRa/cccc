//! Once OpenCode accepts a Group input into the host queue, only this
//! generation can determine that the input remained unsent at its deadline.
//! Keep the reservation until the daemon acknowledges its durable outcome.
use super::{CodexVoiceAnalyst, GroupWaitDeadline};
use crate::ops::codex_voice_lifecycle::VoiceDelegationAdmission;
use anyhow::{Context, Result, ensure};
use cccc_client::DaemonClient;
use cccc_contracts::DaemonRequest;
use cccc_core::HomeLayout;
use serde_json::json;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Mutex, watch},
    task::JoinSet,
};
use uuid::Uuid;

pub(super) struct Expiries {
    home: HomeLayout,
    tasks: Mutex<JoinSet<()>>,
    retiring: watch::Sender<bool>,
    failed: Arc<AtomicBool>,
}

impl Expiries {
    pub(super) fn new(home: &HomeLayout) -> Self {
        Self {
            home: home.clone(),
            tasks: Mutex::new(JoinSet::new()),
            retiring: watch::channel(false).0,
            failed: Arc::default(),
        }
    }

    pub(super) fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    pub(super) async fn submit(
        &self,
        owner: &Arc<CodexVoiceAnalyst>,
        id: &str,
        group_id: &str,
        text: &str,
        wait: &GroupWaitDeadline,
    ) -> Result<VoiceDelegationAdmission> {
        let input_id = id
            .strip_prefix("chet-group:")
            .and_then(|v| Uuid::parse_str(v).ok())
            .context("expected Chet Group input ID")?;
        ensure!(!group_id.trim().is_empty(), "expected Group ID");

        // A stop cannot drain the watchers between enqueue and registration.
        // The OpenCode path only enqueues here, with no provider or daemon RPC.
        let mut tasks = self.tasks.lock().await;
        ensure!(!*self.retiring.borrow(), "Chet is retiring");
        while let Some(done) = tasks.try_join_next() {
            if done.is_err() {
                self.failed.store(true, Ordering::Release);
            }
        }
        let duplicate = owner.input_was_admitted(id).await;
        let admission = owner.submit_group_input_until(id, text, wait).await?;
        if !duplicate && matches!(admission, VoiceDelegationAdmission::Queued { .. }) {
            let request = DaemonRequest {
                v: 1,
                op: "chet_group_wait_expired".into(),
                args: json!({"by":"user", "group_id":group_id, "input_id":input_id})
                    .as_object()
                    .expect("fixed object")
                    .clone(),
            };
            tasks.spawn(watch_queue(
                self.home.clone(),
                owner.clone(),
                id.to_owned(),
                request,
                self.retiring.subscribe(),
                self.failed.clone(),
            ));
        }
        Ok(admission)
    }

    /// Only after begin_retirement has frozen all deadline decisions. A keep
    /// restart leaves the watchers alive alongside their original queue.
    pub(super) async fn finish(&self) -> Result<()> {
        let mut tasks = self.tasks.lock().await;
        self.retiring.send_replace(true);
        while let Some(done) = tasks.join_next().await {
            done.context("Chet Group expiry watcher failed")?;
        }
        Ok(())
    }
}

async fn watch_queue(
    home: HomeLayout,
    owner: Arc<CodexVoiceAnalyst>,
    id: String,
    request: DaemonRequest,
    mut retiring: watch::Receiver<bool>,
    failed: Arc<AtomicBool>,
) {
    let mut retry = Duration::from_millis(250);
    loop {
        // Read the stop signal first, so a deadline latched by a concurrent
        // begin_retirement is always checked before this task can exit.
        let stopping = *retiring.borrow_and_update();
        let delay = if owner.group_wait_expired(&id).await {
            // Re-resolve the daemon after a maintenance handoff. A lost reply
            // retries the same input ID and completes any missing Group fact.
            let client = DaemonClient::new(home.clone())
                .without_voice_origin()
                .with_timeout(Duration::from_secs(5));
            match client.call(&request).await {
                Ok(reply) if reply.ok => {
                    owner.confirm_group_wait_expiry(&id).await;
                    return;
                }
                Ok(reply)
                    if reply
                        .error
                        .as_ref()
                        .is_some_and(|error| error.code == "chet_history_outcome_conflict") =>
                {
                    failed.store(true, Ordering::Release);
                    owner.release_group_wait_unconfirmed(&id).await;
                    return;
                }
                Ok(_) => failed.store(true, Ordering::Release),
                Err(_) => {}
            }
            if stopping {
                failed.store(true, Ordering::Release);
                tracing::warn!("Chet Group expiry was not confirmed before stop");
                return;
            }
            let delay = retry;
            retry = (retry * 2).min(Duration::from_secs(5));
            delay
        } else {
            if stopping
                || owner
                    .try_in_flight()
                    .is_some_and(|(queued, _)| !queued.contains(&id))
            {
                return;
            }
            Duration::from_millis(250)
        };
        tokio::select! {
            _ = tokio::time::sleep(delay) => {},
            _ = retiring.changed() => {},
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::ops::codex_voice_lifecycle::{
        AnalystCompletionSource, AnalystLifecycleEvent, lifecycle_test_session,
    };
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    async fn fixture() -> (
        tempfile::TempDir,
        HomeLayout,
        Arc<CodexVoiceAnalyst>,
        tokio::task::JoinHandle<()>,
    ) {
        let dir = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(dir.path().join("cccc")).expect("home");
        home.initialize().expect("initialize");
        let (session, server) = lifecycle_test_session().await;
        let session = session.into_opencode_lifecycle_fixture();
        (
            dir,
            home,
            Arc::new(CodexVoiceAnalyst::from_session(session)),
            server,
        )
    }

    async fn enqueue(expiries: &Expiries, owner: &Arc<CodexVoiceAnalyst>, id: &str) {
        let wait = GroupWaitDeadline::new(tokio::time::Instant::now());
        // The lifecycle already observed a private inbox blocker at the deadline.
        wait.mark_expired();
        expiries
            .submit(owner, id, "g", "request", &wait)
            .await
            .expect("queued");
    }

    #[tokio::test]
    async fn retained_expiry_retries_the_fact_and_frees_only_the_confirmed_reservation() {
        let (_dir, home, owner, server) = fixture().await;
        let expiries = Expiries::new(&home);
        let mut events = owner.subscribe_lifecycle();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        cccc_core::fs::write_json(&cccc_client::address_path(&home), &json!({
            "v":1, "transport":"tcp","host":"127.0.0.1","port":listener.local_addr().expect("address").port(),
            "pid":std::process::id(),"version":"test","ts":"test"
        })).expect("publish");
        tokio::time::timeout(Duration::from_secs(5), async {
            for conflict in [false, true] {
                let input = Uuid::new_v4();
                let id = format!("chet-group:{input}");
                enqueue(&expiries, &owner, &id).await;
                enqueue(&expiries, &owner, &id).await;
                assert_eq!(expiries.tasks.lock().await.len(), 1);
                assert!(matches!(events.recv().await, Ok(AnalystLifecycleEvent::Queued { .. })));
                for lost_reply in [true, false] {
                    let mut stream = BufReader::new(listener.accept().await.expect("accept").0);
                    let mut line = String::new();
                    stream.read_line(&mut line).await.expect("read");
                    let request: DaemonRequest = serde_json::from_str(&line).expect("request");
                    assert_eq!(request.op, "chet_group_wait_expired");
                    assert_eq!(json!(request.args), json!({"by":"user","input_id":input,"group_id":"g"}));
                    assert!(owner.group_wait_expired(&id).await);
                    if lost_reply {
                        continue;
                    }
                    let mut reply = if conflict {
                        json!({"ok":false,"error":{"code":"chet_history_outcome_conflict","message":"existing outcome"}})
                    } else {
                        json!({"ok":true,"result":{"registration":"existing","delivery":"existing"}})
                    }.to_string();
                    reply.push('\n');
                    stream.write_all(reply.as_bytes()).await.expect("reply");
                }
                let expected = if conflict {
                    AnalystCompletionSource::HostUnconfirmed
                } else {
                    AnalystCompletionSource::HostGroupWaitExpired
                };
                assert!(matches!(events.recv().await,
                    Ok(AnalystLifecycleEvent::Completed { source, delegation_id, .. })
                        if source == expected && delegation_id == id));
                assert_eq!(owner.queued_inputs(), 0);
                assert_eq!(expiries.failed(), conflict);
            }
            owner.begin_retirement(|| Ok::<_, ()>(())).await.expect("retire");
            expiries.finish().await.expect("drain");
        }).await.expect("bounded settlement");
        assert!(
            !server.is_finished(),
            "expired work must not reach the provider"
        );
        server.abort();
    }

    #[tokio::test]
    async fn explicit_stop_reports_unconfirmed_expiry_without_waiting_for_daemon_restart() {
        let (_dir, home, owner, server) = fixture().await;
        let expiries = Expiries::new(&home);
        let id = format!("chet-group:{}", Uuid::new_v4());
        enqueue(&expiries, &owner, &id).await;
        owner
            .begin_retirement(|| Ok::<_, ()>(()))
            .await
            .expect("retire");
        tokio::time::timeout(Duration::from_secs(3), expiries.finish())
            .await
            .expect("bounded stop")
            .expect("drain");
        assert!(expiries.failed());
        assert!(owner.group_wait_expired(&id).await);
        assert!(
            !server.is_finished(),
            "expired work must not reach the provider"
        );
        server.abort();
    }
}
