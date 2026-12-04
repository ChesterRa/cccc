use super::*;
use cccc_contracts::session_node::{SessionNodeEndpoint, SessionNodeSource};

const GATEWAY: &str = "switch-gateway";
const DEVICE: &str = "switch-laptop";

fn pair(fixture: &Fixture) {
    session_nodes::register_endpoint(
        &fixture.home,
        SessionNodeEndpoint {
            endpoint_id: "switch-hub".into(),
            addresses: vec!["127.0.0.1:2345".into()],
            relay_url: None,
        },
        NativeHost::capture(std::process::id()).expect("host"),
        GATEWAY,
    )
    .expect("gateway");
    let ticket = session_nodes::create_invite(&fixture.home).expect("pairing ticket");
    session_nodes::pair(
        &fixture.home,
        GATEWAY,
        DEVICE,
        "Laptop",
        Some((&ticket.invite_id, &ticket.secret)),
    )
    .expect("paired device");
}

fn advertise(fixture: &Fixture, revision: &str) -> RemoteSessionSource {
    let mut source = fixture.claude_source().source(true);
    source.cwd = "/only/on/the/paired/device".into();
    session_nodes::update_sources(
        &fixture.home,
        GATEWAY,
        DEVICE,
        vec![SessionNodeSource {
            source,
            session_revision: revision.into(),
            alive: true,
        }],
    )
    .expect("source snapshot")
    .remove(0)
}

fn attach(fixture: &Fixture, source: &RemoteSessionSource) {
    let attached = fixture.request(
        "local_session_receiver_attach",
        json!({"source_id": source.source.source_id, "connection_id": "device-receiver"}),
    );
    assert!(attached.ok, "{:?}", attached.error);
}

fn target(source: &RemoteSessionSource) -> Value {
    json!({
        "kind": "device",
        "source_id": source.source.source_id,
        "expected_source_revision": source.session_revision,
    })
}

#[test]
fn paired_source_replaces_the_owner_without_attaching_its_device_path() {
    let fixture = Fixture::new();
    pair(&fixture);
    let source = advertise(&fixture, "device-revision");
    attach(&fixture, &source);
    assert!(
        session_nodes::memberships(&fixture.home, DEVICE)
            .expect("device membership directory")
            .is_empty()
    );
    fixture.mutate(|doc| {
        doc.state = GroupState::Paused;
        doc.actors[0].default_scope_key = doc.scopes[0].scope_key.clone();
        doc.actors[0].enabled = false;
        doc.actors[0].title = "Keep my name".into();
    });
    fixture.set_private();
    let before = fixture.group();
    let original = fixture.actor();

    let switched = fixture.switch(target(&source));

    assert_eq!(switched["to"]["kind"], "native");
    assert_eq!(switched["to"]["source_id"], source.source.source_id);
    assert_eq!(switched["access_paused"], true);
    assert_eq!(switched["completion"], "done");
    let after = fixture.group();
    let actor = fixture.actor();
    assert_eq!(after.scopes, before.scopes);
    assert_eq!(after.state, before.state);
    assert_eq!(after.running, before.running);
    assert_eq!(after.actors.len(), 1);
    assert_eq!(actor.id, original.id);
    assert_eq!(
        actors::generation_identity(&actor),
        actors::generation_identity(&original)
    );
    assert_eq!(
        actors::effective_role(&after, &actor.id),
        actors::effective_role(&before, &original.id)
    );
    assert_eq!(actor.external_session_id, source.source.source_id);
    assert_eq!(actor.runtime, ActorRuntime::Claude);
    assert_eq!(actor.title, original.title);
    assert_eq!(actor.default_scope_key, original.default_scope_key);
    assert!(!actor.enabled);
    assert!(actor.command.is_empty());
    assert!(fixture.private_keys().is_empty());
}

#[test]
fn inherited_title_follows_the_new_source_when_the_device_is_offline() {
    let fixture = Fixture::new();
    pair(&fixture);
    let source = advertise(&fixture, "device-revision");
    attach(&fixture, &source);
    fixture.switch(target(&source));
    assert_eq!(fixture.actor().title, source.source.title);
    session_nodes::set_connected(&fixture.home, GATEWAY, DEVICE, false).expect("disconnect");
    let replacement = fixture.source("replacement", true);

    fixture.switch(native_target(&replacement));

    assert_eq!(fixture.actor().title, replacement.title);
}

#[test]
fn device_targets_require_the_current_revision_receive_lease_and_administrator() {
    let fixture = Fixture::new();
    pair(&fixture);
    let source = advertise(&fixture, "device-revision");
    let request = target(&source);
    let original = fixture.actor();

    assert_eq!(fixture.refused(request.clone()), "local_session_offline");
    attach(&fixture, &source);
    assert_eq!(
        code(fixture.try_switch(request.clone(), json!({"by":"x"}))),
        "permission_denied"
    );
    let mut bad_revision = request.clone();
    bad_revision["expected_source_revision"] = json!("earlier revision");
    assert_eq!(
        fixture.refused(bad_revision),
        "local_session_source_changed"
    );
    assert_eq!(
        fixture.refused(
            json!({"kind":"device","source_id":"codex:local","expected_source_revision":"revision"})
        ),
        "invalid_args"
    );
    assert_eq!(
        fixture.refused(json!({"kind":"device","source_id":source.source.source_id})),
        "invalid_args"
    );
    fixture.mutate(|group| {
        let mut owner = Actor::new("already-using-device");
        owner.runtime = ActorRuntime::Claude;
        owner
            .external_session_id
            .clone_from(&source.source.source_id);
        owner.normalize_runtime_constraints();
        actors::add(group, owner).expect("other member");
    });
    assert_eq!(fixture.refused(request), "local_session_source_in_use");
    assert_eq!(fixture.actor(), original);
    assert!(runtime_switches::records(&fixture.group()).is_empty());
}

#[test]
fn commit_rechecks_the_device_revision_and_grant_before_replacing_the_owner() {
    let fixture = Fixture::new();
    pair(&fixture);
    let source = advertise(&fixture, "earlier-revision");
    attach(&fixture, &source);
    let current = fixture.actor();
    let plan = plan_native(
        &fixture.home,
        &fixture.group(),
        &current,
        &source.source.source_id,
        &NativeExpectation::Device(source.session_revision.clone()),
    )
    .expect("ready when confirmed");
    let record = SwitchRecord {
        op_id: "device-switch".into(),
        actor_id: current.id.clone(),
        actor_generation: actors::generation_identity(&current),
        from: Endpoint::of(&current),
        to: Endpoint::of(&plan.actor),
        at: utc_now(),
        pending: true,
        clear_private_env: plan.clear_private_env,
    };
    let rejected = || {
        commit(
            &fixture.home,
            &fixture.store(),
            &fixture.group_id,
            &current,
            &plan,
            &record,
        )
        .expect("lock and store")
        .expect_err("binding should be refused")
        .code
    };
    let changed = advertise(&fixture, "current-revision");
    assert_eq!(changed.source.source_id, source.source.source_id);
    assert_eq!(rejected(), "local_session_source_changed");

    session_nodes::revoke(&fixture.home, DEVICE).expect("revoke device");
    assert_eq!(rejected(), "local_session_offline");
    assert_eq!(fixture.actor(), current);
    assert!(runtime_switches::records(&fixture.group()).is_empty());
}
