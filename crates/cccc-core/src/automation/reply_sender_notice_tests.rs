use super::*;
use cccc_contracts::Actor;
use std::path::PathBuf;

const ACCEPTED_AT: &str = "2000-01-01T00:00:00Z";
const ACTORS: [&str; 3] = ["lead", "worker", "reviewer"];

struct Fixture {
    _temporary: tempfile::TempDir,
    home: HomeLayout,
    store: GroupStore,
    group: GroupDoc,
    ledger: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let home = HomeLayout::from_path(temporary.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("Reply sender reminders", "").expect("group");
        store
            .mutate(&group.group_id, |group| {
                group.state = GroupState::Active;
                for id in ACTORS {
                    actors::add(group, Actor::new(id))?;
                }
                Ok(())
            })
            .expect("actors");
        let group = store.load(&group.group_id).expect("load group");
        let ledger = store.ledger_path(&group.group_id).expect("ledger path");
        let fixture = Self {
            _temporary: temporary,
            home,
            store,
            group,
            ledger,
        };
        for actor in &fixture.group.actors {
            fixture.append("actor.add", "user", json!({"actor":actor}));
        }
        fixture
    }

    fn append(&self, kind: &str, by: &str, data: Value) -> String {
        self.append_at(kind, by, data, ACCEPTED_AT)
    }

    fn append_at(&self, kind: &str, by: &str, data: Value, at: &str) -> String {
        let mut event = Event::new(kind, &self.group.group_id);
        event.by = by.into();
        event.ts = at.into();
        event.data = data.as_object().expect("event data").clone();
        ledger::append(&self.ledger, &event).expect("append event");
        event.id
    }

    fn accepted_request(&self, sender: &str, targets: &[&str]) -> String {
        self.accepted_at(sender, targets, ACCEPTED_AT)
    }

    fn accepted_at(&self, sender: &str, targets: &[&str], at: &str) -> String {
        let source = self.append(
            "chat.message",
            sender,
            json!({"message_mode":"request_reply","to":targets}),
        );
        for actor in targets {
            self.append_at(
                "runtime.delivery",
                "system",
                json!({"actor_id":actor,"source_event_id":source,"state":"accepted"}),
                at,
            );
        }
        source
    }

    // Also compares the production projection against a fresh ordered ledger
    // replay on every call, including the partially committed state.
    fn due(&self, running: &[&str]) -> Vec<Event> {
        self.due_with_errors(running, &HashSet::new())
    }

    fn due_with_errors(&self, running: &[&str], errors: &HashSet<String>) -> Vec<Event> {
        let running = running.iter().map(|id| (*id).to_owned()).collect();
        due_unread_notices(
            &self.home,
            &self.store,
            &self.group,
            Some(&running),
            &HashSet::new(),
            UnreadPass::Scheduled(errors),
        )
        .expect("sender reminders")
        .expect("eligible actors")
        .1
    }

    fn save(&self, notices: &[Event]) {
        for notice in notices {
            ledger::append(&self.ledger, notice).expect("append notice");
        }
    }
}

#[test]
fn reply_sender_notice_batches_by_sender_and_retries_partial_append() {
    let fixture = Fixture::new();
    let shared = fixture.accepted_request("lead", &["worker", "reviewer"]);
    let second = fixture.accepted_request("lead", &["worker"]);
    let notices = fixture.due(&ACTORS);
    assert_eq!(notices.len(), 3);
    let sender_notice = &notices[0];
    assert!(reply_sender_notice::is_notice(sender_notice));
    assert_eq!(sender_notice.data["target_actor_id"], "lead");
    assert_eq!(sender_notice.data["im_visibility"], "internal");
    assert!(!sender_notice.data.contains_key("to"));
    assert_eq!(sender_notice.data["related_event_id"], shared);
    let context = &sender_notice.data["context"];
    assert_eq!(context["source_event_ids"], json!([shared, second]));
    assert_eq!(context["count"], 3);
    let items = reply_sender_notice::obligations(sender_notice);
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].recipient_actor_id, "worker");
    assert_eq!(items[0].source_event_id, shared);
    assert_eq!(items[1].recipient_actor_id, "worker");
    assert_eq!(items[1].source_event_id, second);
    assert_eq!(items[2].recipient_actor_id, "reviewer");
    assert_eq!(items[2].source_event_id, shared);
    assert!(items.iter().all(|item| item.accepted_at == ACCEPTED_AT));

    fixture.save(&notices[..1]);
    let retried = fixture.due(&ACTORS);
    assert_eq!(retried.len(), 2);
    for (retry, original) in retried.iter().zip(&notices[1..]) {
        assert_eq!(retry.data["kind"], "reply_notice");
        assert_eq!(retry.data, original.data);
    }
    fixture.save(&retried);
    assert!(fixture.due(&ACTORS).is_empty());
}

#[test]
fn ordinary_notifications_do_not_claim_automatic_reminders() {
    let fixture = Fixture::new();
    fixture.accepted_request("lead", &["worker"]);
    fixture.append(
        "chat.message",
        "lead",
        json!({"message_mode":"mail","to":["worker"]}),
    );
    let reminders = fixture.due(&ACTORS);
    assert_eq!(
        reminders
            .iter()
            .map(inbox::targeted_prompt_kind)
            .collect::<Vec<_>>(),
        [
            Some("reply_sender_notice"),
            Some("mail_notice"),
            Some("reply_notice")
        ]
    );

    for reminder in &reminders {
        fixture.append(
            "system.notify",
            "reviewer",
            Value::Object(reminder.data.clone()),
        );
    }
    let due = fixture.due(&ACTORS);
    assert_eq!(due.len(), reminders.len());
    for (actual, expected) in due.iter().zip(&reminders) {
        assert_eq!(actual.data, expected.data);
    }
    fixture.save(&due);
    assert!(fixture.due(&ACTORS).is_empty());
}

#[test]
fn reply_sender_notice_skips_old_unavailable_members_and_does_not_backfill() {
    let fixture = Fixture::new();
    let open = fixture.accepted_request("lead", &["worker"]);
    let replied = fixture.accepted_request("lead", &["worker"]);
    fixture.append("chat.message", "worker", json!({"reply_to":replied}));
    let cancelled = fixture.accepted_request("lead", &["worker"]);
    fixture.append(
        "chat.reply_request.cancelled",
        "lead",
        json!({"source_event_id":cancelled}),
    );
    let human = fixture.accepted_request("user", &["worker"]);

    assert!(fixture.due(&["lead", "reviewer"]).is_empty());
    let initial = fixture.due(&["worker"]);
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].data["kind"], "reply_notice");
    assert_eq!(
        initial[0].data["context"]["source_event_ids"],
        json!([open, human])
    );
    fixture.save(&initial);
    assert!(fixture.due(&ACTORS).is_empty());
}

#[test]
fn reply_sender_notice_requires_the_current_local_registration() {
    let mut fixture = Fixture::new();
    fixture.accepted_request("lead", &["worker"]);
    fixture
        .store
        .mutate(&fixture.group.group_id, |group| {
            let lead = group
                .actors
                .iter_mut()
                .find(|actor| actor.id == "lead")
                .expect("lead");
            lead.generation = "new-lead-generation".into();
            Ok(())
        })
        .expect("change registration");
    fixture.group = fixture
        .store
        .load(&fixture.group.group_id)
        .expect("load group");

    // Saving the Group alone doesn't prove registration. Writing the new
    // actor.add also cannot transfer an old request to the replacement.
    let without_registration = fixture.due(&ACTORS);
    assert_eq!(without_registration.len(), 1);
    assert_eq!(without_registration[0].data["kind"], "reply_notice");
    fixture.append(
        "actor.add",
        "user",
        json!({"actor":actors::find(&fixture.group, "lead")}),
    );
    assert_eq!(fixture.due(&ACTORS).len(), 1);

    let local = fixture.accepted_request("lead", &["reviewer"]);
    let after_registration = fixture.due(&ACTORS);
    assert_eq!(after_registration.len(), 3);
    let sender = &after_registration[0];
    assert!(reply_sender_notice::is_notice(sender));
    assert_eq!(sender.data["context"]["source_event_ids"], json!([local]));

    fixture.append("group.create", "user", json!({"imported":true}));
    let imported = fixture.due(&ACTORS);
    assert_eq!(imported.len(), 2);
    assert!(
        imported
            .iter()
            .all(|event| event.data["kind"] == "reply_notice")
    );
}

#[test]
fn reply_sender_notice_uses_the_existing_disable_setting() {
    let mut fixture = Fixture::new();
    fixture.accepted_request("lead", &["worker"]);
    fixture
        .group
        .extra
        .insert("delivery".into(), json!({"reply_notice_after_seconds":0}));
    assert!(fixture.due(&ACTORS).is_empty());
    assert!(
        fixture
            .due_with_errors(&ACTORS, &HashSet::from(["worker".to_owned()]))
            .is_empty()
    );
}

#[test]
fn a_managed_error_brings_forward_only_the_senders_one_notice() {
    let mut fixture = Fixture::new();
    let errors = HashSet::from(["worker".to_owned()]);
    let shared = fixture.accepted_request("lead", &["worker", "reviewer"]);
    let another = fixture.accepted_request("lead", &["worker"]);
    // All deliveries in this fixture are dated 2000. Keep the timer in the future.
    fixture.group.extra.insert(
        "delivery".into(),
        json!({"reply_notice_after_seconds":i64::MAX}),
    );
    assert!(fixture.due(&ACTORS).is_empty());
    assert!(
        fixture
            .due_with_errors(&["worker", "reviewer"], &errors)
            .is_empty()
    );
    let early = fixture.due_with_errors(&ACTORS, &errors);
    assert_eq!(early.len(), 1);
    let items = reply_sender_notice::obligations(&early[0]);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].source_event_id, shared);
    assert_eq!(items[1].source_event_id, another);
    assert!(
        items
            .iter()
            .all(|o| o.error_at_check && o.recipient_actor_id == "worker")
    );
    fixture.save(&early);
    assert!(fixture.due_with_errors(&ACTORS, &errors).is_empty());
    fixture.group.extra.remove("delivery");
    let later = fixture.due(&ACTORS);
    assert_eq!(later.len(), 3);
    let items = reply_sender_notice::obligations(&later[0]);
    assert_eq!(items.len(), 1);
    assert!(!items[0].error_at_check);
    assert_eq!(items[0].recipient_actor_id, "reviewer");
    assert_eq!(items[0].source_event_id, shared);
    assert!(later[1..].iter().all(|e| e.data["kind"] == "reply_notice"));
}

#[test]
fn a_fresh_request_gets_time_to_start_without_delaying_a_short_timer() {
    use reply_sender_notice::Timing;
    let errors = HashSet::from(["worker".into()]);
    let timing = Timing {
        after: 900,
        errors: &errors,
    };
    assert_eq!(timing.due("worker", 29), (false, false));
    assert_eq!(timing.due("worker", 30), (false, true));
    assert_eq!(timing.due("other", 30), (false, false));
    assert_eq!(timing.due("worker", 900), (true, true));
    assert_eq!(Timing { after: 8, ..timing }.due("worker", 8), (true, true));
    assert_eq!(
        Timing { after: 0, ..timing }.due("worker", 901),
        (false, false)
    );
}

#[test]
fn reply_sender_notice_reaches_the_sender_when_a_recipient_loses_its_receive_path() {
    let fixture = Fixture::new();
    let at = (Utc::now() - chrono::Duration::minutes(20)).to_rfc3339();
    let open = fixture.accepted_at("lead", &["worker", "reviewer"], &at);
    let closed = fixture.accepted_at("lead", &["worker"], &at);
    fixture.append("chat.message", "worker", json!({"reply_to":closed}));
    let cancelled = fixture.accepted_at("lead", &["worker"], &at);
    fixture.append(
        "chat.reply_request.cancelled",
        "lead",
        json!({"source_event_id":cancelled}),
    );
    fixture.accepted_at("user", &["worker"], &at);
    fixture.append(
        "chat.message",
        "lead",
        json!({"message_mode":"mail","to":["worker"]}),
    );

    let notices = fixture.due(&["lead", "reviewer"]);
    assert_eq!(notices.len(), 2);
    let items = reply_sender_notice::obligations(&notices[0]);
    assert_eq!(items.len(), 2);
    assert!(
        items
            .iter()
            .all(|o| o.source_event_id == open && !o.error_at_check)
    );
    assert!(items.iter().any(|o| o.recipient_actor_id == "worker"));
    assert_eq!(notices[1].data["target_actor_id"], "reviewer");
    fixture.save(&notices);
    assert!(fixture.due(&["lead", "reviewer"]).is_empty());
    let after_restart = fixture.due(&ACTORS);
    assert_eq!(after_restart.len(), 2);
    assert!(
        after_restart
            .iter()
            .all(|notice| notice.data["target_actor_id"] == "worker")
    );
    assert_eq!(after_restart[0].data["kind"], "mail_notice");
    assert_eq!(after_restart[1].data["kind"], "reply_notice");
}

#[test]
fn reply_sender_notice_does_not_reassign_old_receipts_or_reset_the_cutoff() {
    let mut fixture = Fixture::new();
    let ago = |seconds| (Utc::now() - chrono::Duration::seconds(seconds)).to_rfc3339();
    fixture.accepted_at("lead", &["worker"], &ago(90_000));
    fixture.append_at("group.start", "user", json!({}), &ago(1_800));
    let fresh = fixture.accepted_at("lead", &["worker"], &ago(1_200));
    fixture.accepted_at("lead", &["worker"], &ago(90));

    assert!(fixture.due(&["reviewer"]).is_empty());
    let notices = fixture.due(&["lead"]);
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].data["context"]["source_event_ids"],
        json!([fresh])
    );
    fixture
        .group
        .extra
        .insert("delivery".into(), json!({"reply_notice_after_seconds":0}));
    assert!(fixture.due(&["lead"]).is_empty());
    fixture.group.extra.remove("delivery");
    let worker = fixture
        .group
        .actors
        .iter_mut()
        .find(|a| a.id == "worker")
        .expect("worker");
    worker.enabled = false;
    let when_disabled = fixture.due(&ACTORS);
    assert_eq!(when_disabled.len(), 1);
    assert_eq!(when_disabled[0].data, notices[0].data);
    let worker = fixture
        .group
        .actors
        .iter_mut()
        .find(|a| a.id == "worker")
        .expect("worker");
    worker.enabled = true;
    worker.generation = "new-worker".into();
    assert!(fixture.due(&["lead"]).is_empty());
}

#[test]
fn reply_sender_notice_grace_period_starts_at_the_original_deadline() {
    let errors = HashSet::new();
    let timing = reply_sender_notice::Timing {
        after: 172_800,
        errors: &errors,
    };
    let base = timestamp(ACCEPTED_AT, 0);
    let due = |seconds: i64| {
        timing
            .check("worker", false, ACCEPTED_AT, None, base + seconds)
            .is_some()
    };
    assert!(!due(172_799));
    assert!(due(172_800));
    assert!(due(259_200));
    assert!(!due(259_201));
}

#[test]
fn reply_sender_notice_does_not_wake_a_disabled_recipient_or_notify_the_sender_twice() {
    let mut fixture = Fixture::new();
    let at = (Utc::now() - chrono::Duration::minutes(20)).to_rfc3339();
    let open = fixture.accepted_at("lead", &["worker"], &at);
    let set_enabled = |group: &mut GroupDoc, enabled| {
        group
            .actors
            .iter_mut()
            .find(|a| a.id == "worker")
            .expect("worker")
            .enabled = enabled;
    };
    set_enabled(&mut fixture.group, false);
    let notices = fixture.due(&ACTORS);
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].data["target_actor_id"], "lead");
    let items = reply_sender_notice::obligations(&notices[0]);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].source_event_id, open);
    fixture.save(&notices);
    assert!(fixture.due(&ACTORS).is_empty());
    set_enabled(&mut fixture.group, true);
    let resumed = fixture.due(&ACTORS);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].data["kind"], "reply_notice");
    assert_eq!(resumed[0].data["target_actor_id"], "worker");
}
