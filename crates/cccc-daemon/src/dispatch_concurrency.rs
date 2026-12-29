use cccc_contracts::DaemonRequest;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::{
    Mutex as AsyncMutex, OwnedMutexGuard, OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock,
};

use crate::ops::operation::Policy;

#[derive(Clone, Default)]
pub struct DispatchLocks {
    global: Arc<RwLock<()>>,
    remote_access: Arc<AsyncMutex<()>>,
    groups: Arc<Mutex<HashMap<String, Weak<RwLock<()>>>>>,
    pub(crate) host_status: Arc<crate::host_status::HostStatusSampler>,
}

pub enum DispatchPermit {
    ResourceOwned,
    RemoteAccess {
        _guard: OwnedMutexGuard<()>,
    },
    GlobalRead {
        _guard: OwnedRwLockReadGuard<()>,
    },
    GlobalWrite {
        _remote: OwnedMutexGuard<()>,
        _guard: OwnedRwLockWriteGuard<()>,
    },
    GroupRead {
        _global: OwnedRwLockReadGuard<()>,
        _group: OwnedRwLockReadGuard<()>,
    },
    PairWrite {
        _global: OwnedRwLockReadGuard<()>,
        _first: OwnedRwLockWriteGuard<()>,
        _second: OwnedRwLockWriteGuard<()>,
    },
    GroupWrite {
        _global: OwnedRwLockReadGuard<()>,
        _group: OwnedRwLockWriteGuard<()>,
    },
}

impl DispatchLocks {
    pub(crate) async fn acquire_for(
        &self,
        home: &cccc_core::HomeLayout,
        request: &DaemonRequest,
    ) -> DispatchPermit {
        let permit = self.acquire(request).await;
        if request.op != "reply" || !matches!(permit, DispatchPermit::GroupWrite { .. }) {
            return permit;
        }
        let owned_home = home.clone();
        let owned_request = request.clone();
        let crosses_groups = tokio::task::spawn_blocking(move || {
            crate::ops::reply_crosses_groups(&owned_home, &owned_request)
        })
        .await
        .unwrap_or(true);
        if !crosses_groups {
            return permit;
        }
        // Never wait for a global writer while retaining a global read permit.
        // The append-only parent is revalidated by reply after reacquisition.
        drop(permit);
        DispatchPermit::GlobalWrite {
            _remote: self.remote_access.clone().lock_owned().await,
            _guard: self.global.clone().write_owned().await,
        }
    }

    pub async fn acquire(&self, request: &DaemonRequest) -> DispatchPermit {
        match access(request) {
            Access::ResourceOwned => DispatchPermit::ResourceOwned,
            Access::GlobalRead => DispatchPermit::GlobalRead {
                _guard: self.global.clone().read_owned().await,
            },
            Access::Remote => DispatchPermit::RemoteAccess {
                _guard: self.remote_access.clone().lock_owned().await,
            },
            // Acquire remote ownership first. A queued global mutation must not
            // queue a global writer while it waits for account network I/O.
            Access::GlobalWrite => DispatchPermit::GlobalWrite {
                _remote: self.remote_access.clone().lock_owned().await,
                _guard: self.global.clone().write_owned().await,
            },
            Access::PairWrite(mut first, mut second) => {
                // Both directions must lock in the same order. Take the global
                // read lock only once: a queued writer could block a second read
                // while waiting for us to release the first one.
                if first > second {
                    std::mem::swap(&mut first, &mut second);
                }
                DispatchPermit::PairWrite {
                    _global: self.global.clone().read_owned().await,
                    _first: self.group(first).write_owned().await,
                    _second: self.group(second).write_owned().await,
                }
            }
            Access::GroupRead(group_id) => {
                let global = self.global.clone().read_owned().await;
                let group = self.group(group_id).read_owned().await;
                DispatchPermit::GroupRead {
                    _global: global,
                    _group: group,
                }
            }
            Access::GroupWrite(group_id) => {
                let global = self.global.clone().read_owned().await;
                let group = self.group(group_id).write_owned().await;
                DispatchPermit::GroupWrite {
                    _global: global,
                    _group: group,
                }
            }
        }
    }

    pub async fn global_read(&self) -> DispatchPermit {
        DispatchPermit::GlobalRead {
            _guard: self.global.clone().read_owned().await,
        }
    }

    // Background reconciliation must not queue a writer behind Actor startup:
    // startup can need another read permit for its own MCP discovery.
    pub(crate) fn try_global_write(&self) -> Option<DispatchPermit> {
        let remote = self.remote_access.clone().try_lock_owned().ok()?;
        self.global
            .clone()
            .try_write_owned()
            .ok()
            .map(|guard| DispatchPermit::GlobalWrite {
                _remote: remote,
                _guard: guard,
            })
    }

    pub async fn group_write(&self, group_id: &str) -> DispatchPermit {
        let global = self.global.clone().read_owned().await;
        let group = self.group(lock_key(group_id)).write_owned().await;
        DispatchPermit::GroupWrite {
            _global: global,
            _group: group,
        }
    }

    pub(crate) fn with_group_write_blocking<T>(
        &self,
        group_id: &str,
        operation: impl FnOnce() -> T,
    ) -> T {
        let _global = self.global.blocking_read();
        let group = self.group(lock_key(group_id));
        let _group = group.blocking_write();
        operation()
    }

    fn group(&self, key: String) -> Arc<RwLock<()>> {
        let mut groups = self
            .groups
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(lock) = groups.get(&key).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(RwLock::new(()));
        groups.insert(key, Arc::downgrade(&lock));
        lock
    }
}

// Case variants can reach the same Group on a case-insensitive volume.
// Fold only lock keys, before comparing or ordering the two endpoints.
fn lock_key(group_id: &str) -> String {
    group_id.to_ascii_lowercase()
}

enum Access {
    ResourceOwned,
    Remote,
    GlobalRead,
    GlobalWrite,
    GroupRead(String),
    PairWrite(String, String),
    GroupWrite(String),
}

// The notification file serializes updates across processes. Protect the
// referenced ledger against replacement without excluding unrelated groups.
fn viewed_access(request: &DaemonRequest) -> Access {
    let Some(messages) = crate::ops::ordinary_viewed_batch(request) else {
        return Access::GlobalWrite;
    };
    let Some(first) = messages.first() else {
        return Access::GlobalRead;
    };
    let group = &first.group_id;
    if cccc_core::group::validate_group_id(group).is_err()
        || messages.iter().any(|message| message.group_id != *group)
    {
        return Access::GlobalWrite;
    }
    Access::GroupRead(lock_key(group))
}

fn access(request: &DaemonRequest) -> Access {
    let policy = crate::dispatch::resolve_operation(request)
        .map_or(Policy::Write, |operation| operation.policy);
    match policy {
        Policy::ResourceOwned => return Access::ResourceOwned,
        Policy::RemoteAccess => return Access::Remote,
        Policy::GlobalWrite => return Access::GlobalWrite,
        Policy::Read | Policy::Write => {}
    }
    if request.op == "voice_messages_viewed" {
        return viewed_access(request);
    }
    let group_key = |field: &str| {
        request
            .args
            .get(field)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(lock_key)
    };
    let group_id = group_key("group_id");
    // A direct local relay appends only to the source and destination.
    // Other operations with a destination retain their original policy.
    if request.op == "send_cross_group"
        && let Some(destination) = group_key("dst_group_id")
        && let Some(source) = group_id
    {
        if source == destination {
            return Access::GroupWrite(source);
        }
        return Access::PairWrite(source, destination);
    }
    if request.args.contains_key("dst_group_id") {
        return Access::GlobalWrite;
    }
    match (group_id, matches!(policy, Policy::Read)) {
        (Some(group_id), true) => Access::GroupRead(group_id),
        (Some(group_id), false) => Access::GroupWrite(group_id),
        (None, true) => Access::GlobalRead,
        (None, false) => Access::GlobalWrite,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};

    fn request(op: &str, args: serde_json::Value) -> DaemonRequest {
        DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().unwrap_or_else(Map::new),
        }
    }

    #[tokio::test]
    async fn cross_group_send_only_excludes_its_two_groups_and_global_mutations() {
        use std::time::Duration;
        use tokio::time::timeout;

        let locks = DispatchLocks::default();
        let relay = |from: &str, to: &str| {
            request(
                "send_cross_group",
                json!({"group_id":from,"dst_group_id":to}),
            )
        };
        let unrelated = locks.group_write("g_three").await;
        let permit = timeout(
            Duration::from_secs(2),
            locks.acquire(&relay("g_two", "g_one")),
        )
        .await
        .expect("unrelated writer must not delay a relay");
        drop(unrelated);
        let other = timeout(Duration::from_secs(2), locks.group_write("g_three"))
            .await
            .expect("relay must not delay unrelated groups");
        drop(other);
        assert!(locks.try_global_write().is_none());
        for group in ["g_one", "g_two"] {
            assert!(locks.group(lock_key(group)).try_read().is_err());
        }
        let reverse = relay("g_one", "g_two");
        let waiting = locks.acquire(&reverse);
        tokio::pin!(waiting);
        assert!(
            timeout(Duration::from_millis(50), &mut waiting)
                .await
                .is_err()
        );
        drop(permit);
        drop(
            timeout(Duration::from_secs(2), waiting)
                .await
                .expect("reverse relay"),
        );
        assert!(locks.try_global_write().is_some());
        let same = timeout(
            Duration::from_secs(2),
            locks.acquire(&relay("g_one", "g_ONE")),
        )
        .await
        .expect("a shared endpoint must only be locked once");
        assert!(matches!(same, DispatchPermit::GroupWrite { .. }));
    }

    #[tokio::test]
    async fn reverse_relay_locks_the_earlier_group_first_and_releases_it_on_cancel() {
        use futures_util::FutureExt;

        let locks = DispatchLocks::default();
        let held = locks.group_write("g_two").await;
        let reverse = request(
            "send_cross_group",
            json!({"group_id":"g_TWO","dst_group_id":"g_one"}),
        );
        {
            // Poll exactly once while the later key is held. An unsorted
            // relay would still leave the earlier key available here.
            let mut waiting = std::pin::pin!(locks.acquire(&reverse));
            assert!(waiting.as_mut().now_or_never().is_none());
            assert!(locks.group_write("g_ONE").now_or_never().is_none());
            assert!(locks.group_write("g_three").now_or_never().is_some());
        }
        assert!(locks.group_write("g_one").now_or_never().is_some());
        drop(held);
        assert!(locks.try_global_write().is_some());
    }

    #[tokio::test]
    async fn cross_group_reply_waits_for_destination_ownership() {
        use cccc_core::{GroupStore, HomeLayout, ledger};
        let temp = tempfile::tempdir().expect("temporary home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut source = store.create("source", "").expect("source Group");
        cccc_core::actors::add(&mut source, cccc_contracts::Actor::new("worker")).expect("worker");
        store.save(&source).expect("save source Group");
        let destination = store.create("destination", "").expect("destination Group");
        let mut parent = cccc_contracts::Event::new("chat.message", &source.group_id);
        parent.by = format!("{}::sender", destination.group_id);
        parent.data = json!({
            "src_group_id":destination.group_id,"src_event_id":"original","to":["worker"]
        })
        .as_object()
        .expect("valid test fixture")
        .clone();
        ledger::append(
            &store.ledger_path(&source.group_id).expect("ledger path"),
            &parent,
        )
        .expect("append parent");
        let cross_request = request(
            "reply",
            json!({"group_id":source.group_id,"reply_to":parent.id}),
        );
        let locks = DispatchLocks::default();
        let blocked = locks.group_write(&destination.group_id).await;
        let waiting = locks.acquire_for(&home, &cross_request);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), &mut waiting)
                .await
                .is_err()
        );
        drop(blocked);
        let permit = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
            .await
            .expect("valid test fixture");
        assert!(matches!(permit, DispatchPermit::GlobalWrite { .. }));
        drop(permit);

        // An agent naming the parent by its short ID gets the same ownership.
        let short_request = request(
            "reply",
            json!({"group_id":source.group_id,"by":"worker","reply_to":&parent.id[..8]}),
        );
        let blocked = locks.group_write(&destination.group_id).await;
        let waiting = locks.acquire_for(&home, &short_request);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), &mut waiting)
                .await
                .is_err()
        );
        drop(blocked);
        let permit = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
            .await
            .expect("short parent ID");
        assert!(matches!(permit, DispatchPermit::GlobalWrite { .. }));
        drop(permit);

        let local = request(
            "reply",
            json!({"group_id":source.group_id,"reply_to":parent.id,"to":["local_actor"]}),
        );
        let blocked = locks.group_write(&destination.group_id).await;
        assert!(matches!(
            locks.acquire_for(&home, &local).await,
            DispatchPermit::GroupWrite { .. }
        ));
        let mut remote_parent = cccc_contracts::Event::new("chat.message", &source.group_id);
        remote_parent.data = json!({"connect_message":{},"src_group_id":destination.group_id})
            .as_object()
            .expect("remote parent data")
            .clone();
        ledger::append(
            &store.ledger_path(&source.group_id).expect("ledger path"),
            &remote_parent,
        )
        .expect("append remote parent");
        let remote = request(
            "reply",
            json!({"group_id":source.group_id,"reply_to":remote_parent.id,"to":[format!("{}::sender",destination.group_id)]}),
        );
        let permit = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            locks.acquire_for(&home, &remote),
        )
        .await
        .expect("Connect replies only write the local outbox");
        assert!(matches!(permit, DispatchPermit::GroupWrite { .. }));
        drop(blocked);
    }

    #[tokio::test]
    async fn account_waits_do_not_block_group_work_even_with_a_global_mutation_queued() {
        use std::future::{Future, poll_fn};
        use std::task::Poll;
        let locks = DispatchLocks::default();
        let status = locks
            .acquire(&request("membership_status", json!({})))
            .await;
        for op in [
            "membership_logout",
            "membership_login_poll",
            "connect_rename",
            "remote_access_configure",
            "settings_update",
        ] {
            let mutation = request(op, json!({}));
            let waiting = locks.acquire(&mutation);
            tokio::pin!(waiting);
            poll_fn(|cx| {
                assert!(
                    waiting.as_mut().poll(cx).is_pending(),
                    "{op} must serialize with status"
                );
                Poll::Ready(())
            })
            .await;
            for group_op in ["ledger_tail", "send"] {
                let permit = tokio::time::timeout(
                    std::time::Duration::from_millis(250),
                    locks.acquire(&request(group_op, json!({"group_id":"g_other"}))),
                )
                .await
                .expect("account I/O must not hold or queue a global permit");
                drop(permit);
            }
            assert!(
                locks.try_global_write().is_none(),
                "restore must wait for membership ownership"
            );
        }
        drop(status);
        assert!(locks.try_global_write().is_some());
    }

    #[test]
    fn classifies_group_reads_and_writes_without_relaxing_global_mutations() {
        assert!(matches!(
            access(&request("ledger_tail", json!({"group_id":"g_one"}))),
            Access::GroupRead(group_id) if group_id == "g_one"
        ));
        assert!(matches!(
            access(&request(
                "terminal_snapshot",
                json!({"group_id":"g_one","actor_id":"peer1"})
            )),
            Access::GroupRead(group_id) if group_id == "g_one"
        ));
        assert!(matches!(
            access(&request(
                "terminal_replay",
                json!({"group_id":"g_one","actor_id":"peer1"})
            )),
            Access::GroupRead(group_id) if group_id == "g_one"
        ));
        assert!(matches!(
            access(&request(
                "capability_state",
                json!({"group_id":"g_one","actor_id":"peer1"})
            )),
            Access::GroupRead(group_id) if group_id == "g_one"
        ));
        assert!(matches!(
            access(&request(
                "capability_state",
                json!({"group_id":"g_one","actor_id":"peer1","view":"mcp_catalog"})
            )),
            Access::ResourceOwned
        ));
        assert!(matches!(
            access(&request(
                "term_attachment_status",
                json!({"group_id":"g_one","actor_id":"peer1","attachment_id":1})
            )),
            Access::ResourceOwned
        ));
        assert!(matches!(
            access(&request("send", json!({"group_id":"g_one"}))),
            Access::GroupWrite(group_id) if group_id == "g_one"
        ));
        for op in ["group_delete", "group_reset"] {
            assert!(
                matches!(
                    access(&request(op, json!({"group_id":"g_one"}))),
                    Access::GlobalWrite
                ),
                "{op} replaces or removes a Group other requests may reach"
            );
        }
        assert!(matches!(
            access(&request(
                "send_cross_group",
                json!({"group_id":"g_one","dst_group_id":"g_two"})
            )),
            Access::PairWrite(first, second) if first == "g_one" && second == "g_two"
        ));
        assert!(matches!(
            access(&request(
                "send_files",
                json!({"group_id":"g_one","dst_group_id":"g_two"})
            )),
            Access::GlobalWrite
        ));
        assert!(matches!(
            access(&request(
                "message_upload_preflight",
                json!({"group_id":"g_one","dst_group_id":"g_two","operation":"send_cross_group"})
            )),
            Access::GlobalWrite
        ));
        for op in ["capability_enable", "capability_install_target"] {
            assert!(
                matches!(
                    access(&request(op, json!({"group_id":"g_one"}))),
                    Access::GlobalWrite
                ),
                "{op} mutates the global capability catalog"
            );
        }
        assert!(matches!(
            access(&request(
                "assistant_voice_recording_lease",
                json!({"group_id":"g_one","action":"acquire"})
            )),
            Access::GlobalWrite
        ));
        assert!(matches!(
            access(&request(
                "assistant_state",
                json!({"group_id":"g_one"})
            )),
            Access::GroupWrite(group_id) if group_id == "g_one"
        ));
    }

    #[test]
    fn profile_secret_key_aliases_share_the_read_policy() {
        for op in [
            "actor_profile_env_private_keys",
            "actor_profile_secret_keys",
        ] {
            assert!(matches!(
                access(&request(op, json!({}))),
                Access::GlobalRead
            ));
            assert!(matches!(
                access(&request(op, json!({"group_id":"g_one"}))),
                Access::GroupRead(group_id) if group_id == "g_one"
            ));
        }
    }

    #[test]
    fn mutation_names_that_look_like_reads_still_take_write_locks() {
        for op in [
            "group_set_state",
            "headless_set_status",
            "inbox_read",
            "ledger_snapshot",
            "runtime_wait_next_turn",
            "runtime_complete_turn",
            "web_model_browser_delivery_record",
            "future_unknown_operation",
        ] {
            assert!(
                matches!(
                    access(&request(op, json!({"group_id":"g_one"}))),
                    Access::GroupWrite(group_id) if group_id == "g_one"
                ),
                "{op} must be serialized as a group write"
            );
        }
    }

    #[tokio::test]
    async fn status_polling_during_actor_start_does_not_block_nested_mcp_discovery() {
        use std::future::{Future, poll_fn};
        use std::task::Poll;

        for op in [
            "voice_preferences_get",
            "voice_notifications_get",
            "runtime_hermes_status",
            "group_space_provider_credential_status",
        ] {
            let locks = DispatchLocks::default();
            let _startup = locks
                .acquire(&request("actor_start", json!({"group_id":"g_one"})))
                .await;
            let poll_request = request(op, json!({}));
            let polling = locks.acquire(&poll_request);
            tokio::pin!(polling);
            let mut poll_permit = None;
            // Poll once before discovery: a misclassified GET queues a writer,
            // which prevents the startup's nested read from making progress.
            poll_fn(|cx| {
                if let Poll::Ready(permit) = polling.as_mut().poll(cx) {
                    poll_permit = Some(permit);
                }
                Poll::Ready(())
            })
            .await;
            tokio::time::timeout(
                std::time::Duration::from_millis(250),
                locks.acquire(&request(
                    "capability_state",
                    json!({
                        "group_id":"g_one", "actor_id":"worker", "view":"mcp_catalog"
                    }),
                )),
            )
            .await
            .expect("Status polling must not create an actor-start/MCP lock cycle");
            assert!(matches!(
                poll_permit,
                Some(DispatchPermit::GlobalRead { .. })
            ));
        }
        assert!(matches!(
            access(&request("voice_preferences_set", json!({}))),
            Access::GlobalWrite
        ));
    }

    #[test]
    fn viewed_batches_use_only_unambiguous_message_references() {
        let classify = |args| access(&request("voice_messages_viewed", args));
        let row = json!({"group_id":"g_One","event_id":"e1"});
        let chet = "00000000-0000-0000-0000-000000000001";
        for args in [json!({}), json!({"messages":[], "chet_result_ids":[]})] {
            assert!(matches!(classify(args), Access::GlobalRead));
        }
        for args in [
            json!({"messages":[row]}),
            json!({"messages":vec![row.clone();128], "chet_result_ids":[]}),
        ] {
            assert!(matches!(
                classify(args),
                Access::GroupRead(id) if id == "g_one"
            ));
        }
        for args in [
            json!({"messages":[row,{"group_id":"g_two","event_id":"e2"}]}),
            json!({"messages":[row],"group_id":"g_two"}),
            json!({"messages":[row],"dst_group_id":"g_two"}),
            json!({"messages":[row],"chet_result_ids":[chet]}),
            json!({"chet_result_ids":[chet]}),
            json!({"messages":[row],"chet_result_ids":null}),
            json!({"messages":null}),
            json!({"messages":[{"group_id":" g_One ","event_id":"e1"}]}),
            json!({"messages":[{"group_id":"g_One","event_id":"e1","extra":true}]}),
            json!({"messages":vec![row.clone();129]}),
        ] {
            assert!(matches!(classify(args), Access::GlobalWrite));
        }
    }

    #[tokio::test]
    async fn queued_view_does_not_block_an_unrelated_send() {
        use futures_util::FutureExt;

        let locks = DispatchLocks::default();
        let writer = locks.group_write("g_one").await;
        let view = request(
            "voice_messages_viewed",
            json!({"messages":[{"group_id":"g_One","event_id":"e1"}]}),
        );
        let mut waiting = std::pin::pin!(locks.acquire(&view));
        assert!(waiting.as_mut().now_or_never().is_none());
        // A queued global writer would prevent even a different group's
        // send from taking its global read lock.
        let send = request("send", json!({"group_id":"g_two"}));
        let other = locks.acquire(&send).now_or_never().expect("unrelated send");
        drop(writer);
        let reading = waiting.now_or_never().expect("group lock released");
        drop(other);
        let group = locks.group(lock_key("g_one"));
        assert!(group.try_read().is_ok());
        assert!(group.try_write().is_err());
        assert!(locks.try_global_write().is_none());
        drop(reading);
        assert!(group.try_write().is_ok());
        assert!(locks.try_global_write().is_some());
    }

    #[tokio::test]
    async fn startup_catalog_discovery_can_finish_with_a_global_writer_queued() {
        use std::future::{Future, poll_fn};
        use std::task::Poll;

        let locks = DispatchLocks::default();
        let startup = locks.group_write("g_one").await;
        let update = request("settings_update", json!({}));
        let writer = locks.acquire(&update);
        tokio::pin!(writer);
        poll_fn(|cx| {
            assert!(writer.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;

        for op in [
            "capability_state",
            "term_attachment_status",
            "terminal_write",
        ] {
            tokio::time::timeout(
                std::time::Duration::from_millis(250),
                locks.acquire(&request(
                    op,
                    json!({"group_id":"g_one","actor_id":"peer","view":"mcp_catalog"}),
                )),
            )
            .await
            .unwrap_or_else(|_| {
                panic!("{op} must not queue behind a writer waiting for its caller")
            });
        }
        // Discovery is independent; the actual mutation still waits for the
        // lifecycle operation to complete.
        poll_fn(|cx| {
            assert!(writer.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        drop(startup);
        tokio::time::timeout(std::time::Duration::from_millis(250), writer)
            .await
            .expect("global mutation proceeds after startup releases its permit");
    }

    #[tokio::test]
    async fn capability_catalog_can_be_read_while_runtime_start_holds_the_group_lock() {
        let locks = DispatchLocks::default();
        let _runtime_start = locks.group_write("g_one").await;

        tokio::time::timeout(
            std::time::Duration::from_millis(50),
            locks.acquire(&request(
                "capability_state",
                json!({"group_id":"g_one","actor_id":"peer1","view":"mcp_catalog"}),
            )),
        )
        .await
        .expect("managed runtime MCP discovery must not deadlock actor startup");
    }

    #[test]
    fn presentation_mutations_are_serialized_as_group_writes() {
        for op in ["presentation_publish", "presentation_clear"] {
            assert!(
                matches!(
                    access(&request(op, json!({"group_id":"g_one"}))),
                    Access::GroupWrite(group_id) if group_id == "g_one"
                ),
                "{op} must be serialized as a group write"
            );
        }
    }

    #[tokio::test]
    async fn group_writes_are_isolated_without_blocking_other_groups() {
        let locks = DispatchLocks::default();
        let first = locks.group_write("g_one").await;
        let second = tokio::time::timeout(
            std::time::Duration::from_millis(50),
            locks.group_write("g_two"),
        )
        .await;
        assert!(second.is_ok(), "another group should remain available");

        let shutdown = request("shutdown", json!({}));
        let global = tokio::time::timeout(
            std::time::Duration::from_millis(20),
            locks.acquire(&shutdown),
        )
        .await;
        assert!(global.is_err(), "global writes must wait for active groups");
        drop(first);
    }
}
