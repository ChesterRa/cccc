use cccc_contracts::codex_voice::relay::{
    MAX_ACTION_BYTES, MAX_RECIPIENTS, ORIGIN_FIELD, VOICE_RELAY_ORIGIN, VoiceRelayGroup,
    VoiceRelayMember, VoiceRelayReceipt, VoiceRelayReply, VoiceRelayState, VoiceRelayTarget,
    VoiceTargetGroup, VoiceTargetMember, VoiceTargetRoster,
};
use cccc_contracts::{Actor, DaemonRequest, Event, GroupState};
use cccc_core::{GroupDoc, HomeLayout, actors, connect_groups, ledger, voice_recording_lease};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;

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
    let corrects: Vec<String> = request
        .args
        .get("corrects")
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()
        .map_err(|_| OpError::new("invalid_args", "Invalid Voice relay correction sources"))?
        .unwrap_or_default();
    let targets = targets(request)?;
    let inspect_only = request.args.get("inspect_only") == Some(&Value::Bool(true));
    if proposal_id.len() > 256
        || corrects
            .iter()
            .any(|id| id.is_empty() || id.len() > 256 || id == &proposal_id)
    {
        return Err(OpError::new(
            "invalid_args",
            "Voice relay proposal ID is oversized",
        ));
    }
    let path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    let mut recorded = Vec::new();
    let record = |call_prefix: &str, lease: &Value, revision| {
        let proposal = proposal_prefix(call_prefix, &proposal_id);
        let payload = serde_json::to_vec(&(&group.active_scope_key, revision, &targets, &corrects))
            .expect("serializable Voice relay targets");
        let version = format!("{proposal}{:.32x}:", Sha256::digest(payload));
        // Use the unmodified source key for replay. A provider reusing an ID
        // for a different recipient set must not append any further messages.
        let earlier: Vec<_> = corrects
            .iter()
            .map(|id| proposal_prefix(call_prefix, id))
            .collect();
        let (conflict, prior) = ledger::inspect(&path, |events, _| {
            let conflict = events.iter().rev().any(|event| {
                relay_source(event, &proposal)
                    && !event
                        .data
                        .get("client_id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| id.starts_with(&version))
            });
            let prior = events
                .iter()
                .rev()
                .filter(|event| earlier.iter().any(|prefix| relay_source(event, prefix)))
                .cloned()
                .collect::<Vec<_>>();
            (conflict, prior)
        })
        .map_err(OpError::io)?;
        let mut receipts = Vec::with_capacity(targets.len());
        for target in &targets {
            if conflict {
                receipts.push(rejected(target, "relay_conflict"));
                continue;
            }
            let client_id = format!(
                "{version}{:.16x}",
                Sha256::digest(target.member.id.as_bytes())
            );
            match ledger::find_idempotent(&path, "chat.message", "user", &client_id) {
                Ok(Some(event))
                    if original_for(&event, call_prefix, &group.active_scope_key, target) =>
                {
                    receipts.push(receipt(
                        target,
                        VoiceRelayState::Recorded,
                        Some(event.id),
                        None,
                    ));
                    continue;
                }
                Ok(Some(_)) => {
                    receipts.push(rejected(target, "relay_conflict"));
                    continue;
                }
                Err(_) => {
                    receipts.push(receipt(target, VoiceRelayState::Unconfirmed, None, None));
                    continue;
                }
                Ok(None) if inspect_only => {
                    receipts.push(receipt(target, VoiceRelayState::Unconfirmed, None, None));
                    continue;
                }
                Ok(None) => {}
            }
            if !current_member(&group, &target.member).is_some_and(|actor| {
                actor_runtime::local_receiver_launch(home, &group.group_id, actor).is_some()
            }) {
                receipts.push(rejected(target, "recipient_unavailable"));
                continue;
            }
            if was_superseded(lease, &proposal_id, &target.member.id) {
                receipts.push(rejected(target, "relay_superseded"));
                continue;
            }
            let parent = if !corrects.is_empty() {
                if let Some(original) = prior
                    .iter()
                    .find(|event| original_for(event, call_prefix, &group.active_scope_key, target))
                {
                    Some(
                        original
                            .data
                            .get("reply_to")
                            .and_then(Value::as_str)
                            .unwrap_or(&original.id)
                            .to_owned(),
                    )
                } else if corrects
                    .iter()
                    .all(|previous_id| was_superseded(lease, previous_id, &target.member.id))
                {
                    target.reply_to.clone()
                } else {
                    receipts.push(rejected(target, "relay_reference_unknown"));
                    continue;
                }
            } else {
                target.reply_to.clone()
            };
            if let Some(parent) = &parent {
                match ledger::find_event(&path, parent) {
                    Ok(Some(event))
                        if original_for(&event, call_prefix, &group.active_scope_key, target) => {}
                    Ok(_) => {
                        receipts.push(rejected(target, "relay_reference_unknown"));
                        continue;
                    }
                    Err(_) => {
                        receipts.push(receipt(target, VoiceRelayState::Unconfirmed, None, None));
                        continue;
                    }
                }
            }
            let mut event = Event::new("chat.message", &group.group_id);
            event.by = "user".into();
            event.scope_key.clone_from(&group.active_scope_key);
            event.data = object(json!({
                "text": target.text, "message_mode":"send", "to":[target.member.id],
                "reply_to": parent, "client_id": client_id,
                (ORIGIN_FIELD): VOICE_RELAY_ORIGIN,
            }))?;
            match ledger::append(&path, &event) {
                Ok(()) => {
                    receipts.push(receipt(
                        target,
                        VoiceRelayState::Recorded,
                        Some(event.id.clone()),
                        None,
                    ));
                    recorded.push(event);
                }
                // Even an I/O failure can happen after appending the record.
                Err(_) => receipts.push(receipt(target, VoiceRelayState::Unconfirmed, None, None)),
            }
        }
        Ok(receipts)
    };
    let receipts = admitted(home, request, &group, !inspect_only, record)?;
    // Delivery can enqueue work for the Runtime. Admission never wakes a
    // stopped Group or member, and no delivery holds the recording lease lock.
    for event in recorded {
        let _ = actor_delivery::dispatch(home, &group, &event);
    }
    object(json!({"recipients":receipts}))
}

pub(super) fn replies(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group = super::load(home, request)?;
    let targets = targets(request)?;
    let path = store(home)?
        .ledger_path(&group.group_id)
        .map_err(OpError::io)?;
    let (replies, partial) = admitted(home, request, &group, false, |call_prefix, _, _| {
        let current: Vec<_> = targets
            .iter()
            .filter(|target| {
                target.reply_to.is_some() && current_member(&group, &target.member).is_some()
            })
            .collect();
        if current.is_empty() {
            return Err(OpError::new(
                "relay_reference_unknown",
                "The original recipient changed",
            ));
        }
        let partial = current.len() < targets.len();
        Ok((
            read_replies(&path, call_prefix, &group.active_scope_key, &current)?,
            partial,
        ))
    })?;
    object(json!({"replies":replies,"partial":partial}))
}

fn read_replies(
    path: &Path,
    call_prefix: &str,
    scope_key: &str,
    targets: &[&VoiceRelayTarget],
) -> Result<Vec<VoiceRelayReply>, OpError> {
    ledger::inspect(path, |events, positions| {
        let mut roots = Vec::with_capacity(targets.len());
        for target in targets {
            let original = target.reply_to.as_ref().and_then(|id| positions.get(id));
            let Some(original) = original
                .filter(|index| original_for(&events[**index], call_prefix, scope_key, target))
            else {
                return Err(OpError::new(
                    "relay_reference_unknown",
                    "No matching relay message in this call",
                ));
            };
            let root = events[*original]
                .data
                .get("reply_to")
                .and_then(Value::as_str)
                .and_then(|root| positions.get(root))
                .filter(|index| original_for(&events[**index], call_prefix, scope_key, target))
                .copied()
                .unwrap_or(*original);
            roots.push((root, *target));
        }
        let first = roots
            .iter()
            .map(|(index, _)| *index)
            .min()
            .unwrap_or(events.len());
        let sources: HashMap<_, _> = events[first..]
            .iter()
            .filter_map(|event| {
                let (_, target) = roots.iter().find(|(index, target)| {
                    let root = &events[*index].id;
                    (event.id == *root
                        || event.data.get("reply_to").and_then(Value::as_str)
                            == Some(root.as_str()))
                        && original_for(event, call_prefix, scope_key, target)
                })?;
                Some((event.id.as_str(), &target.member))
            })
            .collect();
        let mut replies = events[first..]
            .iter()
            .rev()
            .filter_map(|event| {
                // A Group-wide reply can omit a workspace path. Its original event fixes the scope.
                if event.kind != "chat.message"
                    || (!event.scope_key.is_empty() && event.scope_key != scope_key)
                    || !event
                        .data
                        .get("to")?
                        .as_array()?
                        .iter()
                        .any(|to| to == "user")
                    || event.data.contains_key("src_group_id")
                    || event.data.contains_key("dst_group_id")
                {
                    return None;
                }
                let reply_to = event.data.get("reply_to")?.as_str()?;
                let member = sources.get(reply_to)?;
                if event.by != member.id {
                    return None;
                }
                let text: String = event
                    .data
                    .get("text")?
                    .as_str()?
                    .chars()
                    .take(900)
                    .collect();
                Some(VoiceRelayReply {
                    from: member.name.clone(),
                    text,
                    event_id: event.id.clone(),
                    actor_id: event.by.clone(),
                    reply_to: reply_to.to_owned(),
                })
            })
            .take(6)
            .collect::<Vec<_>>();
        replies.reverse();
        Ok(replies)
    })
    .map_err(OpError::io)?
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

fn was_superseded(lease: &Value, proposal_id: &str, target: &str) -> bool {
    lease["relay_superseded"][proposal_id]
        .as_array()
        .is_some_and(|members| members.iter().any(|member| member == target))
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
    apply: impl FnOnce(&str, &Value, u64) -> Result<T, OpError>,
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
        |lease, current_revision| {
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
            apply(&prefix, lease, target_revision)
        },
    )
    .map_err(|error| match error.code {
        "assistant_voice_recording_lease_lost" => lost(),
        "assistant_voice_recording_lease_failed" => OpError::new("io_error", error.message),
        _ => OpError::new(error.code, error.message),
    })?
}

fn targets(request: &DaemonRequest) -> Result<Vec<VoiceRelayTarget>, OpError> {
    let targets: Vec<VoiceRelayTarget> =
        serde_json::from_value(request.args.get("targets").cloned().unwrap_or_default())
            .map_err(|_| OpError::new("invalid_args", "Invalid Voice relay targets"))?;
    let mut seen = HashSet::new();
    if targets.is_empty()
        || targets.len() > MAX_RECIPIENTS
        || targets
            .iter()
            .map(|target| target.text.len())
            .sum::<usize>()
            > MAX_ACTION_BYTES
        || targets
            .iter()
            .any(|target| target.text.trim().is_empty() || !seen.insert(target.member.id.as_str()))
    {
        return Err(OpError::new(
            "invalid_args",
            "Voice relay requires bounded, distinct recipients with a message",
        ));
    }
    Ok(targets)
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
    use cccc_contracts::codex_voice::relay::VoiceRelayPrincipal;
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
                "proposal_id":id,"targets":[{"member":self.member,"text":text,"reply_to":null}]})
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
        assert!(
            super::super::super::actor_delivery_render::render_batch(&f.group, &events)
                .expect("member delivery")
                .contains("organized by voice relay")
        );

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
    fn relay_replaces_unadmitted_text_then_corrects_the_recorded_thread() {
        let f = Fixture::new();
        voice_recording_lease::supersede_realtime_voice(
            &f.home,
            "codex-voice:call-1",
            &f.lease,
            1,
            &["old".into()],
            &["review".into()],
        )
        .expect("replace pending proposal");
        assert!(
            voice_recording_lease::renew(&f.home, "", "", "codex-voice:call-1", &f.lease)
                .expect("heartbeat")
        );
        assert_eq!(
            f.record(f.args("old", "Do it at 6"))["recipients"][0]["reason"],
            "relay_superseded"
        );
        let mut revised = f.args("new", "Do it at 7");
        revised["corrects"] = json!(["old"]);
        let result = f.record(revised);
        let first = result["recipients"][0]["event_id"]
            .as_str()
            .expect("recorded version");
        assert_eq!(f.entries().len(), 1);

        let mut correction = f.args("newest", "Do it at 8");
        correction["corrects"] = json!(["old", "new"]);
        assert_eq!(f.record(correction)["recipients"][0]["state"], "recorded");
        let entries = f.entries();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].data["reply_to"], first);
        assert_eq!(entries[1].data["text"], "Do it at 8");
    }

    #[test]
    fn relay_readback_includes_replies_to_earlier_corrections_of_the_same_message() {
        let mut f = Fixture::new();
        f.group.active_scope_key = "relay-scope".into();
        let groups = store(&f.home).expect("fixture group store");
        groups.save(&f.group).expect("active relay scope");
        let path = groups
            .ledger_path(&f.group.group_id)
            .expect("fixture group ledger path");
        let mut ordinary = Event::new("chat.message", &f.group.group_id);
        ordinary.by = "user".into();
        ordinary.data = object(json!({"text":"Earlier ordinary message"})).expect("ordinary data");
        ledger::append(&path, &ordinary).expect("fixture ordinary message");

        f.record(f.args("original", "Do it at 6"));
        let mut correction = f.args("second", "Do it at 7");
        correction["corrects"] = json!(["original"]);
        let first_correction = f.record(correction)["recipients"][0]["event_id"].clone();
        let mut correction = f.args("third", "Do it at 8");
        correction["corrects"] = json!(["original", "second"]);
        let latest = f.record(correction)["recipients"][0]["event_id"].clone();

        let mut unthreaded = Event::new("chat.message", &f.group.group_id);
        unthreaded.by = "review".into();
        unthreaded.data = object(json!({"text":"A separate thought","to":["user"]}))
            .expect("unthreaded reply data");
        ledger::append(&path, &unthreaded).expect("fixture unthreaded message");
        let mut actual_reply = Event::new("chat.message", &f.group.group_id);
        actual_reply.by = "review".into();
        actual_reply.data = object(json!({
            "text":"The earlier time was recorded","to":["user"],"reply_to":first_correction,
            "message_mode":"send"
        }))
        .expect("ordinary unscoped reply to the relay's scoped message");
        ledger::append(&path, &actual_reply).expect("fixture reply");
        let mut attachment_reply = Event::new("chat.message", &f.group.group_id);
        attachment_reply.by = "review".into();
        attachment_reply.data = object(json!({
            "text":"","to":["user"],"reply_to":latest,"message_mode":"send",
            "attachments":[{"name":"report.pdf","path":"fixture-private"}]
        }))
        .expect("attachment-only reply");
        ledger::append(&path, &attachment_reply).expect("fixture attachment reply");
        for (by, parent, scope, text) in [
            ("stopped", first_correction.clone(), "", "Wrong author"),
            (
                "review",
                json!("another-conversation"),
                "",
                "Unrelated reply",
            ),
            (
                "review",
                first_correction.clone(),
                "another-scope",
                "Outside the original scope",
            ),
        ] {
            let mut reply = Event::new("chat.message", &f.group.group_id);
            reply.by = by.into();
            reply.scope_key = scope.into();
            reply.data =
                object(json!({"text":text,"to":["user"],"reply_to":parent,"message_mode":"send"}))
                    .expect("fixture reply data");
            ledger::append(&path, &reply).expect("fixture reply");
        }
        let mut read = f.args("read", "Do it at 8");
        read["targets"][0]["reply_to"] = latest.clone();
        voice_recording_lease::advance_voice_target(
            &f.home,
            "codex-voice:call-1",
            &f.lease,
            1,
            2,
            std::time::Instant::now() + std::time::Duration::from_secs(5),
        )
        .expect("switch after recording");
        assert_eq!(
            response(&f.home, "voice_relay_replies", read)["replies"],
            json!([
                {"from":"Review","text":"The earlier time was recorded",
                    "event_id":actual_reply.id,"actor_id":"review","reply_to":first_correction},
                {"from":"Review","text":"", "event_id":attachment_reply.id,
                    "actor_id":"review","reply_to":latest},
            ]),
        );
        let mut correction = f.args("after-switch", "Do it at 9");
        correction["target_revision"] = json!(2);
        correction["corrects"] = json!(["original", "second", "third"]);
        assert_eq!(f.record(correction)["recipients"][0]["state"], "recorded");
        let entries = f.entries();
        let original = entries
            .iter()
            .find(|event| event.data["text"] == "Do it at 6");
        assert_eq!(
            entries.last().expect("correction").data["reply_to"],
            original.expect("original").id.as_str()
        );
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
