use cccc_contracts::codex_voice::relay::{
    MAX_TRANSCRIPT_BYTES, ORIGIN_FIELD, VOICE_RELAY_ORIGIN, VoiceRelayGroup, VoiceRelayMember,
    VoiceRelayReceipt, VoiceRelayState, VoiceRelayTarget, VoiceTargetGroup, VoiceTargetMember,
    VoiceTargetRoster,
};
use cccc_contracts::{Actor, DaemonRequest, Event, GroupState};
use cccc_core::{GroupDoc, HomeLayout, actors, connect_groups, ledger, voice_recording_lease};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::super::{actor_delivery, actor_runtime};
use crate::dispatch::{OpError, OpResult, object, required_arg, store};

const SOURCE_PREFIX: &str = "voice-relay:";

pub(super) fn roster(home: &HomeLayout) -> OpResult {
    crate::session_owner::read_scope(|| {
        let store = store(home)?;
        let groups = store
            .list()
            .map_err(OpError::io)?
            .into_iter()
            .filter_map(|meta| store.load(&meta.group_id).ok())
            .filter(active)
            .filter_map(|group| {
                let members = eligible_receivers(home, &group)
                    .map(|actor| VoiceTargetMember {
                        actor_id: actor.id.clone(),
                        name: member_name(actor).to_owned(),
                        runtime: actor.runtime,
                    })
                    .collect::<Vec<_>>();
                (!members.is_empty()).then_some(VoiceTargetGroup {
                    group_id: group.group_id,
                    group_title: group.title,
                    members,
                })
            })
            .collect();
        object(json!(VoiceTargetRoster { groups }))
    })
}

pub(super) fn group(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = super::load(home, request)?;
    if !active(&group) {
        return Err(OpError::new(
            "voice_relay_group_inactive",
            "Start the Group before opening voice relay",
        ));
    }
    let members = eligible_receivers(home, &group)
        .map(|actor| VoiceRelayMember {
            id: actor.id.clone(),
            name: member_name(actor).to_owned(),
            generation: actors::generation_identity(actor),
        })
        .collect::<Vec<_>>();
    if members.is_empty() {
        return Err(OpError::new(
            "voice_relay_no_members",
            "This Group has no running local members",
        ));
    }
    let group_generation = connect_groups::generation(&group);
    object(json!({"relay":VoiceRelayGroup {
        group_id: group.group_id,
        group_title: group.title,
        group_generation,
        scope_key: group.active_scope_key,
        members,
    }}))
}

pub(super) fn record(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = super::load(home, request)?;
    let proposal_id = required_arg(request, "proposal_id")?;
    if proposal_id.len() > 256 || request.args.contains_key("corrects") {
        return Err(OpError::new("invalid_args", "Invalid Voice relay proposal"));
    }
    let target = target(request)?;
    let inspect_only = request.args.get("inspect_only") == Some(&Value::Bool(true));
    let path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    let mut recorded = None;
    let record = |call_prefix: &str, revision| {
        let proposal = proposal_prefix(call_prefix, &proposal_id);
        let payload = serde_json::to_vec(&(&group.active_scope_key, revision, &target))
            .expect("serializable Voice relay target");
        let version = format!("{proposal}{:.32x}:", Sha256::digest(payload));
        // A reused proposal ID with a different payload must never append again.
        let conflict = ledger::inspect(&path, |events, _| {
            events.iter().rev().any(|event| {
                relay_source(event, &proposal)
                    && !event
                        .data
                        .get("client_id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| id.starts_with(&version))
            })
        })
        .map_err(OpError::io)?;
        if conflict {
            return Ok(rejected(&target, "relay_conflict"));
        }
        let client_id = format!(
            "{version}{:.16x}",
            Sha256::digest(target.member.id.as_bytes())
        );
        let unconfirmed = || receipt(&target, VoiceRelayState::Unconfirmed, None, None);
        match ledger::find_idempotent(&path, "chat.message", "user", &client_id) {
            Ok(Some(event))
                if original_for(&event, call_prefix, &group.active_scope_key, &target) =>
            {
                return Ok(receipt(
                    &target,
                    VoiceRelayState::Recorded,
                    Some(event.id),
                    None,
                ));
            }
            Ok(Some(_)) => return Ok(rejected(&target, "relay_conflict")),
            Err(_) => return Ok(unconfirmed()),
            Ok(None) if inspect_only => return Ok(unconfirmed()),
            Ok(None) => {}
        }
        if !current_member(&group, &target.member).is_some_and(|actor| {
            actor_runtime::local_receiver_launch(home, &group.group_id, actor).is_some()
        }) {
            return Ok(rejected(&target, "recipient_unavailable"));
        }
        let mut event = Event::new("chat.message", &group.group_id);
        event.by = "user".into();
        event.scope_key.clone_from(&group.active_scope_key);
        event.data = object(json!({
            "text": target.text, "message_mode":"send", "to":[target.member.id],
            "reply_to": null, "client_id": client_id,
            (ORIGIN_FIELD): VOICE_RELAY_ORIGIN,
        }))?;
        match ledger::append(&path, &event) {
            Ok(()) => {
                let saved = receipt(
                    &target,
                    VoiceRelayState::Recorded,
                    Some(event.id.clone()),
                    None,
                );
                recorded = Some(event);
                Ok(saved)
            }
            // Even an I/O failure can happen after appending the record.
            Err(_) => Ok(unconfirmed()),
        }
    };
    let receipt = admitted(home, request, &group, !inspect_only, record)?;
    // Delivery can enqueue work for the running Runtime after releasing the recording lease.
    if let Some(event) = recorded {
        let _ = actor_delivery::dispatch(home, &group, &event);
    }
    object(json!({"recipients":[receipt]}))
}

fn original_for(
    event: &Event,
    call_prefix: &str,
    scope_key: &str,
    target: &VoiceRelayTarget,
) -> bool {
    relay_source(event, call_prefix)
        && event.scope_key == scope_key
        && event
            .data
            .get("to")
            .and_then(Value::as_array)
            .is_some_and(|recipients| {
                recipients.len() == 1 && recipients[0].as_str() == Some(target.member.id.as_str())
            })
}

fn relay_source(event: &Event, prefix: &str) -> bool {
    event.kind == "chat.message"
        && event.by == "user"
        && event.data.get(ORIGIN_FIELD).and_then(Value::as_str) == Some(VOICE_RELAY_ORIGIN)
        && event
            .data
            .get("client_id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.starts_with(prefix))
}

fn proposal_prefix(call_prefix: &str, proposal_id: &str) -> String {
    format!(
        "{call_prefix}{:.32x}:",
        Sha256::digest(proposal_id.as_bytes())
    )
}

fn active(group: &GroupDoc) -> bool {
    group.running && group.state == GroupState::Active
}

fn eligible_receivers<'a>(
    home: &'a HomeLayout,
    group: &'a GroupDoc,
) -> impl Iterator<Item = &'a Actor> {
    actors::visible(group).filter(move |actor| {
        actor_runtime::local_receiver_launch(home, &group.group_id, actor).is_some()
    })
}

fn member_name(actor: &Actor) -> &str {
    if actor.title.trim().is_empty() {
        &actor.id
    } else {
        &actor.title
    }
}

fn current_member<'a>(
    group: &'a GroupDoc,
    member: &VoiceRelayMember,
) -> Option<&'a cccc_contracts::Actor> {
    actors::visible(group).find(|actor| {
        actor.id == member.id && actors::generation_identity(actor) == member.generation
    })
}

fn admitted<T>(
    home: &HomeLayout,
    request: &DaemonRequest,
    group: &GroupDoc,
    writes: bool,
    apply: impl FnOnce(&str, u64) -> Result<T, OpError>,
) -> Result<T, OpError> {
    let generation = required_arg(request, "call_generation")?;
    let lease_id = required_arg(request, "lease_id")?;
    let group_generation = required_arg(request, "group_generation")?;
    let scope_key = request
        .args
        .get("scope_key")
        .and_then(Value::as_str)
        .ok_or_else(|| OpError::new("invalid_args", "scope_key must be a string"))?;
    let target_revision = request
        .args
        .get("target_revision")
        .and_then(Value::as_u64)
        .filter(|revision| *revision > 0)
        .ok_or_else(|| {
            OpError::new("invalid_args", "target_revision must be a positive integer")
        })?;
    let lost = || {
        OpError::new(
            "voice_relay_closed",
            "Voice relay is no longer active in this Group",
        )
    };
    let owner = format!("codex-voice:{generation}");
    voice_recording_lease::with_realtime_voice_lease(
        home,
        &owner,
        &lease_id,
        |_, current_revision| {
            if writes && target_revision < current_revision {
                return Err(OpError::new(
                    "previous_target_superseded",
                    "The Voice target changed before the message could be recorded",
                ));
            }
            if target_revision > current_revision {
                return Err(OpError::new(
                    "invalid_args",
                    "The Voice target revision is not confirmed",
                ));
            }
            if group_generation != connect_groups::generation(group)
                || scope_key != group.active_scope_key
                || !active(group)
            {
                return Err(lost());
            }
            let prefix = format!(
                "{SOURCE_PREFIX}{generation}:{:.32x}:",
                Sha256::digest(group_generation.as_bytes()),
            );
            apply(&prefix, target_revision)
        },
    )
    .map_err(|error| match error.code {
        "assistant_voice_recording_lease_lost" => lost(),
        "assistant_voice_recording_lease_failed" => OpError::new("io_error", error.message),
        _ => OpError::new(error.code, error.message),
    })?
}

fn target(request: &DaemonRequest) -> Result<VoiceRelayTarget, OpError> {
    let [target]: [VoiceRelayTarget; 1] =
        serde_json::from_value(request.args.get("targets").cloned().unwrap_or_default())
            .map_err(|_| OpError::new("invalid_args", "Voice relay requires one recipient"))?;
    if target.text.trim().is_empty()
        || target.text.len() > MAX_TRANSCRIPT_BYTES
        || target
            .text
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    {
        return Err(OpError::new("invalid_args", "Invalid Voice relay message"));
    }
    Ok(target)
}

fn receipt(
    target: &VoiceRelayTarget,
    state: VoiceRelayState,
    event_id: Option<String>,
    reason: Option<String>,
) -> VoiceRelayReceipt {
    VoiceRelayReceipt {
        name: target.member.name.clone(),
        asked: target.text.clone(),
        state,
        event_id,
        reason,
    }
}

fn rejected(target: &VoiceRelayTarget, reason: &str) -> VoiceRelayReceipt {
    receipt(
        target,
        VoiceRelayState::Rejected,
        None,
        Some(reason.to_owned()),
    )
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use cccc_contracts::codex_voice::relay::{VoiceRelayPrincipal, with_source_note};
    use cccc_contracts::local_session::LocalSessionRuntime;
    use cccc_core::local_sessions::{self, NativeHost, NativeSession};

    struct Fixture {
        _temp: tempfile::TempDir,
        home: HomeLayout,
        group: GroupDoc,
        member: VoiceRelayMember,
        lease: String,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().expect("isolated Voice relay home");
            let home = HomeLayout::from_path(temp.path()).expect("home");
            let store = store(&home).expect("Group store");
            let mut group = store.create("Relay fixture", "").expect("Group");
            let host = NativeHost::capture(std::process::id()).expect("live fixture source");
            let runtime = LocalSessionRuntime::Claude;
            let source_id = runtime.source_id(&host.key());
            local_sessions::write(
                &home,
                NativeSession {
                    source_id: source_id.clone(),
                    runtime,
                    native_session_id: "relay-fixture".into(),
                    host,
                    cwd: temp.path().display().to_string(),
                    title: "Review".into(),
                    origin: None,
                    revision: "fixture-revision".into(),
                    context_epoch: 0,
                    codex_home: None,
                    codex_can_receive: false,
                    codex_program: None,
                    claude_config_dir: None,
                    pi_agent_dir: None,
                    opencode_config_dir: None,
                    opencode_server: None,
                    retired: None,
                },
            )
            .expect("source");
            let mut actor = cccc_contracts::Actor::new("review");
            actor.title = "Review".into();
            actor.runtime = cccc_contracts::ActorRuntime::Claude;
            actor.external_session_id = source_id;
            actors::add(&mut group, actor).expect("receiver");
            actors::add(&mut group, cccc_contracts::Actor::new("stopped"))
                .expect("stopped receiver");
            group.state = GroupState::Active;
            group.running = true;
            store.save(&group).expect("save fixture");

            let roster = group_roster(&home, &group.group_id);
            assert_eq!(roster.members.len(), 1);
            let member = roster.members[0].clone();
            assert_eq!(member.id, "review");
            let lease = voice_recording_lease::acquire_realtime_voice(
                &home,
                &VoiceRelayPrincipal::Local,
                "codex-voice:call-1",
                30,
            )
            .expect("lease")["lease_id"]
                .as_str()
                .expect("private lease ID")
                .to_owned();
            Self {
                _temp: temp,
                home,
                group,
                member,
                lease,
            }
        }

        fn args(&self, id: &str, text: &str) -> Value {
            json!({"group_id":self.group.group_id,"call_generation":"call-1","lease_id":self.lease,
                "group_generation":connect_groups::generation(&self.group),
                "scope_key":self.group.active_scope_key,"target_revision":1,
                "proposal_id":id,"targets":[{"member":self.member,"text":text}]})
        }

        fn record(&self, args: Value) -> Value {
            response(&self.home, "voice_relay_record", args)
        }

        fn entries(&self) -> Vec<Event> {
            let path = super::store(&self.home)
                .expect("fixture group store")
                .ledger_path(&self.group.group_id)
                .expect("fixture group ledger path");
            ledger::read_all(&path)
                .expect("ledger")
                .into_iter()
                .filter(|e| e.kind == "chat.message")
                .collect()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            actor_delivery::shutdown_group(&self.group.group_id);
        }
    }

    fn group_roster(home: &HomeLayout, id: &str) -> VoiceRelayGroup {
        let value = response(home, "voice_relay_group", json!({"group_id":id}));
        serde_json::from_value(value["relay"].clone()).expect("eligible fixture members")
    }

    fn request(op: &str, args: Value) -> DaemonRequest {
        DaemonRequest {
            v: 1,
            op: op.into(),
            args: object(args).expect("object"),
        }
    }

    fn response(home: &HomeLayout, op: &str, args: Value) -> Value {
        let answer = crate::dispatch::dispatch(home, &request(op, args));
        assert!(answer.ok, "{op}: {:?}", answer.error);
        Value::Object(answer.result)
    }

    #[test]
    fn voice_target_roster_only_exposes_eligible_members_and_display_data() {
        let fixture = Fixture::new();
        let store = store(&fixture.home).expect("Group store");
        let mut empty = store.create("No eligible members", "").expect("Group");
        empty.state = GroupState::Active;
        empty.running = true;
        actors::add(&mut empty, Actor::new("stopped")).expect("inactive member");
        store.save(&empty).expect("save inactive member");
        let mut inactive = store.create("Inactive Group", "").expect("Group");
        inactive.actors = fixture.group.actors.clone();
        store.save(&inactive).expect("save inactive Group");
        assert_eq!(
            response(&fixture.home, "voice_relay_targets", json!({})),
            json!({
                "groups": [{
                    "group_id": fixture.group.group_id,
                    "group_title": fixture.group.title,
                    "members": [{"actor_id": "review", "name": "Review", "runtime": "claude"}]
                }]
            })
        );
    }

    #[test]
    fn relay_records_an_ordinary_user_message_and_reconciles_by_exact_proposal() {
        let f = Fixture::new();
        let mut args = f.args("first", "Look without changing files");
        let first = f.record(args.clone());
        assert_eq!(first["recipients"][0]["state"], "recorded");
        assert_eq!(
            first["recipients"][0]["asked"],
            "Look without changing files"
        );
        args["inspect_only"] = json!(true);
        assert_eq!(f.record(args.clone()), first);
        args["targets"][0]["text"] = json!("Change files");
        assert_eq!(f.record(args)["recipients"][0]["reason"], "relay_conflict");
        let events = f.entries();
        assert_eq!(events.len(), 1);
        let original = &events[0];
        assert_eq!(original.by, "user");
        assert_eq!(original.data[ORIGIN_FIELD], VOICE_RELAY_ORIGIN);
        assert_eq!(original.data["text"], "Look without changing files");
        assert_eq!(original.data["to"], json!(["review"]));
        let delivered = super::super::super::actor_delivery_render::render_batch(&f.group, &events)
            .expect("member delivery");
        assert!(delivered.contains("delivered by voice relay"));
        assert!(delivered.contains(&with_source_note("Look without changing files")));

        let forged = crate::dispatch::dispatch(
            &f.home,
            &request(
                "send",
                json!({
                    "group_id":f.group.group_id, "to":["review"],"text":"forged", "origin":"voice_relay"
                }),
            ),
        );
        assert!(!forged.ok);
        assert_eq!(f.entries().len(), 1);
    }

    #[test]
    fn voice_relay_admits_only_one_recipient_and_no_correction_fields() {
        let f = Fixture::new();
        let mut args = f.args("multiple", "Check the log.");
        let other = args["targets"][0].clone();
        args["targets"].as_array_mut().expect("targets").push(other);
        let multiple = crate::dispatch::dispatch(&f.home, &request("voice_relay_record", args));
        assert_eq!(
            multiple.error.expect("multiple recipients").code,
            "invalid_args"
        );
        let mut correction = f.args("correction", "Do a different task.");
        correction["corrects"] = json!(["prior"]);
        let correction =
            crate::dispatch::dispatch(&f.home, &request("voice_relay_record", correction));
        assert_eq!(correction.error.expect("correction").code, "invalid_args");
        assert!(f.entries().is_empty());
    }

    #[test]
    fn generic_recording_acquire_cannot_replace_the_public_owner_of_a_relay() {
        let f = Fixture::new();
        let public = voice_recording_lease::current(&f.home).expect("public lease");
        let reissue = voice_recording_lease::update(
            &f.home,
            "",
            "",
            &json!({
                "action":"acquire","owner_id":public["owner_id"],"capture_mode":"voice_secretary",
            }),
        );
        assert_eq!(
            reissue.expect_err("relay lease cannot be reissued").code,
            "assistant_voice_recording_busy"
        );
        assert_eq!(
            f.record(f.args("intact", "Lease intact"))["recipients"][0]["state"],
            "recorded"
        );
    }

    #[tokio::test]
    async fn relay_checks_the_administrator_again_after_waiting_for_the_group_permit() {
        use crate::dispatch_concurrency::DispatchLocks;
        use cccc_core::access_tokens::AccessTokenStore;
        use std::time::Duration;

        let mut f = Fixture::new();
        let credentials = AccessTokenStore::new(f.home.clone()).expect("credential store");
        credentials
            .ensure_administrator()
            .expect("other administrator");
        let credential = credentials
            .create("voice fixture", Vec::new(), true, None)
            .expect("initiating administrator");
        let authority = VoiceRelayPrincipal::Administrator {
            user_id: credential.user_id.clone(),
            token_id: credential.token_id(),
        };
        voice_recording_lease::release(&f.home, "", "codex-voice:call-1", &f.lease)
            .expect("release local lease");
        f.lease = voice_recording_lease::acquire_realtime_voice(
            &f.home,
            &authority,
            "codex-voice:call-1",
            30,
        )
        .expect("remote lease")["lease_id"]
            .as_str()
            .expect("lease ID")
            .to_owned();
        let locks = DispatchLocks::default();
        let permit = locks.group_write(&f.group.group_id).await;
        let request = request(
            "voice_relay_record",
            f.args("queued", "Do not append after revocation"),
        );
        let waiting = locks.acquire(&request);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut waiting)
                .await
                .is_err()
        );
        credentials
            .delete(&credential.token_id())
            .expect("revoke")
            .expect("removed token");
        drop(permit);
        let _permit = waiting.await;
        let reply = crate::dispatch::dispatch(&f.home, &request);
        assert_eq!(
            reply.error.expect("revoked authority").code,
            "permission_denied"
        );
        assert!(f.entries().is_empty());
    }

    #[test]
    fn relay_refuses_changed_generation_and_revoked_lease_before_append() {
        let f = Fixture::new();
        let mut stale = f.args("stale", "Never send this");
        stale["targets"][0]["member"]["generation"] = json!("another generation");
        assert_eq!(
            f.record(stale)["recipients"][0]["reason"],
            "recipient_unavailable"
        );
        let mut stale_scope = f.args("stale-scope", "Never send this");
        stale_scope["scope_key"] = json!("another-scope");
        let wrong_scope =
            crate::dispatch::dispatch(&f.home, &request("voice_relay_record", stale_scope));
        assert_eq!(
            wrong_scope.error.expect("wrong Group scope").code,
            "voice_relay_closed"
        );
        let mut replaced = f.group.clone();
        replaced.generation = "another-group-generation".into();
        store(&f.home)
            .expect("fixture group store")
            .save(&replaced)
            .expect("Group replaced");
        let try_record = |id| {
            crate::dispatch::dispatch(
                &f.home,
                &request("voice_relay_record", f.args(id, "Never send this")),
            )
        };
        assert_eq!(
            try_record("changed-group")
                .error
                .expect("wrong Group lifetime")
                .code,
            "voice_relay_closed"
        );
        store(&f.home)
            .expect("fixture group store")
            .save(&f.group)
            .expect("original Group");
        voice_recording_lease::release(&f.home, "", "codex-voice:call-1", &f.lease)
            .expect("stop call");
        assert_eq!(
            try_record("closed").error.expect("closed call").code,
            "voice_relay_closed"
        );
        assert!(f.entries().is_empty());
    }

    #[tokio::test]
    async fn a_switch_fences_a_queued_write_but_preserves_exact_readback() {
        use crate::dispatch_concurrency::DispatchLocks;
        use std::time::Duration;

        let f = Fixture::new();
        let committed = f.args("committed", "Recorded before switching");
        let receipt = f.record(committed.clone());
        assert_eq!(receipt["recipients"][0]["state"], "recorded");

        let locks = DispatchLocks::default();
        let group_write = locks.group_write(&f.group.group_id).await;
        let delayed = f.args("delayed", "Must never be sent");
        let delayed_request = request("voice_relay_record", delayed.clone());
        let waiting = locks.acquire(&delayed_request);
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut waiting)
                .await
                .is_err()
        );
        voice_recording_lease::advance_voice_target(
            &f.home,
            "codex-voice:call-1",
            &f.lease,
            1,
            2,
            std::time::Instant::now() + std::time::Duration::from_secs(5),
        )
        .expect("switch while the old write waits for its Group");
        drop(group_write);
        let permit = waiting.await;
        let stale = crate::dispatch::dispatch(&f.home, &delayed_request);
        assert_eq!(
            stale.error.expect("late write").code,
            "previous_target_superseded"
        );
        drop(permit);

        let mut committed_lookup = committed;
        committed_lookup["inspect_only"] = json!(true);
        assert_eq!(f.record(committed_lookup), receipt);
        let mut delayed_lookup = delayed;
        delayed_lookup["inspect_only"] = json!(true);
        assert_eq!(
            f.record(delayed_lookup)["recipients"][0]["state"],
            "unconfirmed"
        );
        assert_eq!(f.entries().len(), 1);
    }
}
