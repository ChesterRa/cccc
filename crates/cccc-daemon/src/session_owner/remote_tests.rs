use super::*;
use cccc_contracts::RunnerKind;
use serde_json::json;
use std::time::Duration;

struct Fixture {
    _temp: tempfile::TempDir,
    home: HomeLayout,
    group: GroupDoc,
    connector: String,
}

impl Fixture {
    fn new(runtime: ActorRuntime) -> Self {
        let temp = tempfile::tempdir().expect("isolated remote facts");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let groups = GroupStore::new(home.clone()).expect("store");
        let mut group = groups.create("Remote facts", "").expect("group");
        let mut actor = Actor::new("worker");
        actor.runtime = runtime;
        actor.runner = RunnerKind::Headless;
        actor.enabled = true;
        group.actors.push(actor);
        group.running = true;
        group.state = GroupState::Active;
        groups.save(&group).expect("save");
        let configured = web_model_connectors::configure_provider(
            &home,
            runtime.web_model_provider().expect("remote provider"),
        )
        .expect("connector");
        let connector = configured["connector"]["connector_id"]
            .as_str()
            .expect("id")
            .to_owned();
        let generation = cccc_core::actors::generation_identity(&group.actors[0]);
        if runtime == ActorRuntime::ChatgptDots {
            web_model_connectors::bind_dots(
                &home,
                &connector,
                &group.group_id,
                "worker",
                &generation,
            )
            .expect("Dot route");
        } else {
            web_model_connectors::bind_grok(
                &home,
                &connector,
                &group.group_id,
                "worker",
                &generation,
                "https://grok.com/bot/00000000-0000-4000-8000-000000000001",
            )
            .expect("Grok route");
            web_model_connectors::grok_webhook::configure(
                &home,
                &connector,
                &group.group_id,
                "worker",
                &generation,
                "https://api2.cursor.sh/automations/webhook/fixture",
                "synthetic-facts-key",
            )
            .expect("Routine");
        }
        Self {
            _temp: temp,
            home,
            group,
            connector,
        }
    }

    fn snapshot(&self) -> Snapshot {
        read(
            &self.home,
            Instant::now() + Duration::from_secs(5),
            &BTreeSet::new(),
        )
        .expect("read facts")
    }

    fn work(&self, change: impl FnOnce(&mut Value)) {
        if self.group.actors[0].runtime == ActorRuntime::ChatgptDots {
            web_model_connectors::dots_update(&self.home, &self.connector, |connector| {
                change(&mut connector["dots"]);
                Ok(())
            })
            .expect("Dot work");
        } else {
            web_model_connectors::grok_webhook::change(
                &self.home,
                &self.connector,
                &self.group.group_id,
                "worker",
                |_, private| {
                    change(private);
                    Ok(())
                },
            )
            .expect("Grok work");
        }
    }

    fn store_path(&self) -> std::path::PathBuf {
        self.home.root().join("web_model_connectors.yaml")
    }

    /// Edit the saved connector document directly, as an older release could
    /// have left it.
    fn edit_store(&self, change: impl FnOnce(&mut Value, &str)) {
        let path = self.store_path();
        let mut root: Value = cccc_core::fs::read_yaml(&path).expect("saved connections");
        change(&mut root, &self.connector);
        cccc_core::fs::write_secret_yaml(&path, &root).expect("saved connections");
    }

    fn edit_connector(&self, change: impl FnOnce(&mut Value)) {
        self.edit_store(|root, id| {
            let connector = root["connectors"]
                .as_object_mut()
                .expect("connectors")
                .values_mut()
                .find(|connector| connector["connector_id"] == id)
                .expect("fixture connector");
            change(connector);
        });
    }

    fn strip_routes(&self, field: &str) {
        self.edit_connector(|connector| {
            for route in connector["bindings"]
                .as_object_mut()
                .expect("routes")
                .values_mut()
            {
                route.as_object_mut().expect("route").remove(field);
            }
        });
    }

    /// The route as bind_grok saved it before webhook delivery (v0.4.45): no
    /// transport, and no Routine state for any member.
    fn make_legacy_grok(&self) {
        self.strip_routes("transport");
        self.edit_connector(|connector| {
            connector
                .as_object_mut()
                .expect("connector")
                .remove("grok_webhooks");
        });
    }

    fn unfinished_turn(&self) {
        GroupStore::new(self.home.clone())
            .expect("store")
            .mutate(&self.group.group_id, |group| {
                group.extra.insert(
                    "runtime_states".into(),
                    json!({"worker":{"active_turn_id":"original-turn"}}),
                );
                Ok(())
            })
            .expect("canonical accepted work");
    }
}

fn member_key(fixture: &Fixture) -> String {
    json!([fixture.group.group_id, "worker"]).to_string()
}

#[test]
fn idle_remote_routes_have_no_process_or_unconfirmed_activity() {
    for runtime in [ActorRuntime::ChatgptDots, ActorRuntime::GrokWebModel] {
        let fixture = Fixture::new(runtime);
        let before =
            std::fs::read(fixture.home.root().join("web_model_connectors.yaml")).expect("state");
        let snapshot = fixture.snapshot();
        assert!(snapshot.refusals.is_empty());
        assert_eq!(snapshot.covered.len(), 1);
        assert!(snapshot.active.is_empty());
        assert!(
            before
                == std::fs::read(fixture.home.root().join("web_model_connectors.yaml"))
                    .expect("state")
        );
    }
}

#[test]
fn an_observed_local_launch_outweighs_next_start_remote_settings() {
    let fixture = Fixture::new(ActorRuntime::ChatgptDots);
    let held = BTreeSet::from([(
        fixture.group.group_id.clone(),
        "worker".into(),
        fixture.group.actors[0].created_at.clone(),
    )]);
    std::fs::write(
        fixture.home.root().join("web_model_connectors.yaml"),
        "invalid: [",
    )
    .expect("unusable next-start connection");
    let snapshot = read(
        &fixture.home,
        Instant::now() + Duration::from_secs(5),
        &held,
    )
    .expect("actual holder remains authority");
    assert!(
        snapshot.covered.is_empty() && snapshot.active.is_empty() && snapshot.refusals.is_empty()
    );
}

#[test]
fn an_unfinished_canonical_turn_survives_a_missing_private_execution_projection() {
    for runtime in [ActorRuntime::ChatgptDots, ActorRuntime::GrokWebModel] {
        let fixture = Fixture::new(runtime);
        GroupStore::new(fixture.home.clone())
            .expect("store")
            .mutate(&fixture.group.group_id, |group| {
                group.extra.insert(
                    "runtime_states".into(),
                    json!({"worker":{
                "active_turn_id":"original-turn","active_event_ids":["original-event"]}}),
                );
                Ok(())
            })
            .expect("canonical accepted work");
        let snapshot = fixture.snapshot();
        assert!(snapshot.refusals.is_empty());
        assert_eq!(snapshot.active.len(), 1);
        assert!(snapshot.active[0].owner_id.is_none());
        assert!(snapshot.active[0].generation.is_none());
        assert_eq!(
            snapshot.active[0].actor_created_at,
            fixture.group.actors[0].created_at
        );
    }
}

#[test]
fn pending_wakes_are_unknown_activity_but_failed_delivery_is_not_an_endless_row() {
    for runtime in [ActorRuntime::ChatgptDots, ActorRuntime::GrokWebModel] {
        let fixture = Fixture::new(runtime);
        fixture.work(|state| {
            state["subscription"] = json!({"enabled":true,"expires_at_ms":null});
        });
        for state in [
            "pending",
            "sending",
            "delivered",
            "claimed",
            "failed",
            "completed",
        ] {
            fixture.work(|private| private["wake"] = json!({"event_id":"same-wake","state":state}));
            let snapshot = fixture.snapshot();
            assert!(snapshot.refusals.is_empty());
            assert_eq!(
                snapshot.active.len(),
                usize::from(!matches!(state, "failed" | "completed")),
                "{runtime:?}: {state}"
            );
        }
        // This cohort classification does not change authorization: Grok may
        // accept a late failed-wake claim, whereas Dots requires a live wake.
        fixture.work(|private| {
            private["wake"]["state"] = json!("failed");
            private["execution"] = json!({"state":"active"});
        });
        assert_eq!(fixture.snapshot().active.len(), 1);
    }
}

#[test]
fn an_expired_dots_subscription_does_not_make_an_unclaimed_wake_active_forever() {
    let fixture = Fixture::new(ActorRuntime::ChatgptDots);
    fixture.work(|private| {
        private["subscription"] = json!({"enabled":true,"expires_at_ms":1});
        private["wake"] = json!({"event_id":"expired-wake","state":"delivered"});
    });
    assert!(fixture.snapshot().active.is_empty());
}

#[test]
fn stale_routes_and_unreadable_connector_documents_refuse_without_mutation() {
    let fixture = Fixture::new(ActorRuntime::ChatgptDots);
    GroupStore::new(fixture.home.clone())
        .expect("store")
        .mutate(&fixture.group.group_id, |group| {
            group.actors[0].generation = "replacement-generation".into();
            Ok(())
        })
        .expect("replace actor");
    let path = fixture.home.root().join("web_model_connectors.yaml");
    let before = std::fs::read(&path).expect("state");
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.refusals[0].code, "remote_resource_unconfirmed");
    assert!(before == std::fs::read(&path).expect("unchanged state"));
    std::fs::write(&path, "invalid: [").expect("corrupt fixture");
    let snapshot = fixture.snapshot();
    assert_eq!(snapshot.refusals[0].code, "remote_resource_unconfirmed");
    assert_eq!(
        std::fs::read_to_string(path).expect("unchanged corruption"),
        "invalid: ["
    );
}

#[test]
fn an_idle_grok_member_with_a_route_from_before_webhooks_has_nothing_to_keep() {
    // Delivery and claims need the webhook transport, and with no Routine
    // state nothing can create or retry this member's work during the stop.
    for other_routines in [
        None,
        Some(json!({"[\"other-group\",\"other\"]":{"epoch":"other"}})),
    ] {
        let fixture = Fixture::new(ActorRuntime::GrokWebModel);
        fixture.make_legacy_grok();
        if let Some(routines) = other_routines.clone() {
            fixture.edit_connector(|connector| connector["grok_webhooks"] = routines);
        }
        let before = std::fs::read(fixture.store_path()).expect("state");
        let snapshot = fixture.snapshot();
        assert!(
            snapshot.refusals.is_empty() && snapshot.active.is_empty(),
            "{other_routines:?}: {:?}",
            snapshot.refusals
        );
        assert_eq!(snapshot.covered.len(), 1);
        assert!(before == std::fs::read(fixture.store_path()).expect("unchanged state"));
    }
}

#[test]
fn other_stale_routes_still_refuse_even_when_idle() {
    // Each of these can still receive work after the final check, or cannot
    // show that it will not, and the stop could not confirm that work.
    for case in [
        "unfinished turn",
        "configured Routine",
        "failed wake",
        "Routine in another connector",
        "unreadable Routine map",
        "route without revision",
        "replaced member",
        "second route",
        "Dots route without transport",
    ] {
        let runtime = if case.starts_with("Dots") {
            ActorRuntime::ChatgptDots
        } else {
            ActorRuntime::GrokWebModel
        };
        let fixture = Fixture::new(runtime);
        match case {
            "configured Routine" | "Dots route without transport" => {
                fixture.strip_routes("transport");
            }
            "failed wake" => {
                fixture.work(|private| {
                    private["wake"] = json!({"event_id":"old-wake","state":"failed"});
                });
                fixture.strip_routes("transport");
            }
            _ => fixture.make_legacy_grok(),
        }
        match case {
            "unfinished turn" => fixture.unfinished_turn(),
            "Routine in another connector" => {
                let key = member_key(&fixture);
                fixture.edit_store(|root, id| {
                    let connectors = root["connectors"].as_object_mut().expect("connectors");
                    let mut other = connectors
                        .values()
                        .find(|connector| connector["connector_id"] == id)
                        .expect("fixture connector")
                        .clone();
                    other["connector_id"] = json!("other-grok-connector");
                    other["bindings"] = json!({});
                    other["grok_webhooks"] = json!({ key: {"epoch":"other-epoch"} });
                    connectors.insert("other-grok-connector".into(), other);
                });
            }
            "unreadable Routine map" => {
                fixture
                    .edit_connector(|connector| connector["grok_webhooks"] = json!("unreadable"));
            }
            "route without revision" => fixture.strip_routes("revision"),
            "replaced member" => GroupStore::new(fixture.home.clone())
                .expect("store")
                .mutate(&fixture.group.group_id, |group| {
                    group.actors[0].generation = "replacement-generation".into();
                    Ok(())
                })
                .map(|_| ())
                .expect("replace actor"),
            "second route" => fixture.edit_connector(|connector| {
                let routes = connector["bindings"].as_object_mut().expect("routes");
                let route = routes.values().next().expect("route").clone();
                routes.insert("conflicting-route".into(), route);
            }),
            _ => {}
        }
        let before = std::fs::read(fixture.store_path()).expect("state");
        let snapshot = fixture.snapshot();
        assert_eq!(snapshot.refusals.len(), 1, "{case}");
        assert_eq!(
            snapshot.refusals[0].code, "remote_resource_unconfirmed",
            "{case}"
        );
        assert_eq!(
            snapshot.refusals[0].actor_id.as_deref(),
            Some("worker"),
            "{case}"
        );
        assert!(snapshot.active.is_empty(), "{case}");
        assert!(
            before == std::fs::read(fixture.store_path()).expect("unchanged"),
            "{case}"
        );
    }
}
