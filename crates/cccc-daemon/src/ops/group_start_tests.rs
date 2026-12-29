//! A Group start leaves out only a member whose process certainly never came
//! up; every other failure still stops the members it started.
use cccc_contracts::{Actor, ActorRuntime, DaemonRequest, DaemonResponse, RunnerKind};
use cccc_core::{GroupStore, HomeLayout, Scope, ledger};
use serde_json::{Value, json};
use std::path::PathBuf;

struct Fixture {
    temp: tempfile::TempDir,
    home: HomeLayout,
    group_id: String,
}

impl Fixture {
    fn new(actors: Vec<Actor>) -> Self {
        let temp = tempfile::tempdir().expect("temporary directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("group start", "").expect("group");
        let fixture = Self {
            temp,
            home,
            group_id: group.group_id.clone(),
        };
        let shared = fixture.scope("s_shared");
        store
            .mutate(&group.group_id, |group| {
                group.scopes.push(shared.clone());
                group.active_scope_key = shared.scope_key.clone();
                group.actors.clone_from(&actors);
                Ok(())
            })
            .expect("members");
        fixture
    }

    fn folder(&self, key: &str) -> PathBuf {
        self.temp.path().join(key)
    }

    fn scope(&self, key: &str) -> Scope {
        std::fs::create_dir_all(self.folder(key)).expect("project");
        Scope {
            scope_key: key.into(),
            url: self.folder(key).to_string_lossy().into_owned(),
            label: key.into(),
            git_remote: String::new(),
        }
    }

    fn call(&self, op: &str, mut args: Value) -> DaemonResponse {
        args["group_id"] = json!(self.group_id);
        args["by"] = json!("user");
        crate::handle_request(
            &self.home,
            &DaemonRequest {
                v: 1,
                op: op.into(),
                args: args.as_object().expect("arguments").clone(),
            },
        )
    }

    fn running(&self, actor: &str) -> bool {
        cccc_runtime::status(&self.group_id, actor).is_ok_and(|status| status.running)
    }

    fn group_running(&self) -> bool {
        GroupStore::new(self.home.clone())
            .expect("store")
            .load(&self.group_id)
            .expect("group")
            .running
    }

    fn started_events(&self) -> Vec<Value> {
        let path = GroupStore::new(self.home.clone())
            .expect("store")
            .ledger_path(&self.group_id)
            .expect("ledger");
        ledger::read_all(&path)
            .expect("events")
            .into_iter()
            .filter(|event| event.kind == "group.start")
            .map(|event| Value::Object(event.data))
            .collect()
    }

    /// Start the Group and require that exactly `absent` was left out.
    fn starts_without(&self, present: &[&str], absent: Value) {
        let started = self.call("group_start", json!({}));
        assert!(started.ok, "{:?}", started.error);
        assert_eq!(started.result["failed_actors"], absent);
        for actor in present {
            assert!(self.running(actor), "{actor} must run");
        }
        assert!(self.group_running());
        assert_eq!(self.started_events(), [json!({"failed_actors": absent})]);
    }

    /// Start the Group and require that it failed as a whole.
    fn refuses(&self, stopped: &[&str]) -> cccc_contracts::DaemonError {
        let started = self.call("group_start", json!({}));
        let error = started.error.expect("the start must fail");
        for actor in stopped {
            assert!(!self.running(actor), "{actor} must not stay");
        }
        assert!(!self.group_running());
        assert!(self.started_events().is_empty());
        error
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.call("group_stop", json!({}));
    }
}

fn member(id: &str, command: &[&str]) -> Actor {
    let mut actor = Actor::new(id);
    actor.runtime = ActorRuntime::Custom;
    actor.runner = RunnerKind::Pty;
    actor.command = command.iter().map(|part| (*part).to_owned()).collect();
    actor
}

fn works(id: &str) -> Actor {
    member(id, &["/bin/sleep", "60"])
}

fn missing(id: &str) -> Actor {
    member(id, &["/nonexistent/no-such-cli", "--private-argument"])
}

#[test]
fn a_member_whose_command_cannot_start_is_left_out_wherever_it_stands() {
    // The first enabled member is the foreman.
    for position in 0..3 {
        let mut actors = vec![works("a"), works("b")];
        actors.insert(position, missing("broken"));
        let fixture = Fixture::new(actors);
        fixture.starts_without(
            &["a", "b"],
            json!([{"actor_id": "broken", "reason": "command_not_found"}]),
        );
        assert!(!fixture.running("broken"));
    }
}

#[test]
fn a_member_already_running_is_enough_to_keep_the_start() {
    let fixture = Fixture::new(vec![missing("broken"), works("a")]);
    let alone = fixture.call("actor_start", json!({"actor_id": "a"}));
    assert!(alone.ok, "{:?}", alone.error);
    let before = cccc_runtime::status(&fixture.group_id, "a")
        .expect("running")
        .pid;
    let started = fixture.call("group_start", json!({}));
    assert!(started.ok, "{:?}", started.error);
    assert_eq!(
        started.result["failed_actors"],
        json!([{"actor_id": "broken", "reason": "command_not_found"}])
    );
    assert_eq!(
        cccc_runtime::status(&fixture.group_id, "a")
            .expect("still running")
            .pid,
        before
    );
}

#[test]
fn a_start_that_reached_nobody_fails_and_names_everyone_without_their_commands() {
    let fixture = Fixture::new(vec![missing("broken")]);
    let error = fixture.refuses(&["broken"]);
    assert_eq!(error.code, "actors_not_started");
    assert_eq!(
        error.message,
        "broken did not start: its command was not found. \
         Start it on its own to see the full error."
    );

    let mut second = missing("other");
    second.profile_id = "gone".into();
    let fixture = Fixture::new(vec![missing("broken"), second]);
    let error = fixture.refuses(&["broken", "other"]);
    assert_eq!(
        error.details["failed_actors"],
        json!([
            {"actor_id": "broken", "reason": "command_not_found"},
            {"actor_id": "other", "reason": "profile_missing"},
        ])
    );
    let shown = serde_json::to_string(&json!([error.message, error.details])).expect("error");
    assert!(!shown.contains("no-such-cli") && !shown.contains("private-argument"));
}

#[test]
fn a_member_whose_profile_or_own_project_is_gone_is_left_out() {
    let mut profile = works("profile");
    profile.profile_id = "gone".into();
    let mut project = works("project");
    project.default_scope_key = "s_own".into();
    let fixture = Fixture::new(vec![profile, project, works("a")]);
    let own = fixture.scope("s_own");
    GroupStore::new(fixture.home.clone())
        .expect("store")
        .mutate(&fixture.group_id, |group| {
            group.scopes.push(own.clone());
            Ok(())
        })
        .expect("second project");
    std::fs::remove_dir(fixture.folder("s_own")).expect("remove the project");
    fixture.starts_without(
        &["a"],
        json!([
            {"actor_id": "profile", "reason": "profile_missing"},
            {"actor_id": "project", "reason": "project_missing"},
        ]),
    );
}

#[test]
fn a_missing_group_project_is_not_one_members_failure() {
    let mut pinned = works("pinned");
    pinned.default_scope_key = "s_shared".into();
    let fixture = Fixture::new(vec![pinned, works("a")]);
    std::fs::remove_dir(fixture.folder("s_shared")).expect("remove the project");
    assert_eq!(
        fixture.refuses(&["pinned", "a"]).code,
        "invalid_project_root"
    );
}

#[test]
fn a_command_found_only_in_the_project_folder_still_starts() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new(vec![member("local", &["tool", "60"])]);
    let tool = fixture.folder("s_shared").join("tool");
    std::fs::write(&tool, "#!/bin/sh\nexec /bin/sleep \"$1\"\n").expect("tool");
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).expect("executable");
    let started = fixture.call("group_start", json!({}));
    assert!(started.ok, "{:?}", started.error);
    assert!(started.result.get("failed_actors").is_none());
    assert_eq!(fixture.started_events(), [json!({})]);
    assert!(fixture.running("local"));
}

#[test]
fn a_managed_member_whose_cli_is_missing_is_left_out() {
    let mut codex = Actor::new("codex");
    codex.runtime = ActorRuntime::Codex;
    codex.runner = RunnerKind::Headless;
    codex.env.insert("PATH".into(), "/nonexistent".into());
    let fixture = Fixture::new(vec![codex, works("a")]);
    fixture.starts_without(
        &["a"],
        json!([{"actor_id": "codex", "reason": "command_not_found"}]),
    );
}

fn codex(id: &str, arguments: &[&str]) -> Actor {
    let mut actor = member(id, &[&["codex"], arguments].concat());
    actor.runtime = ActorRuntime::Codex;
    actor.runner = RunnerKind::Headless;
    actor
}

#[test]
fn a_member_whose_limit_cannot_be_kept_is_left_out() {
    let fixture = Fixture::new(vec![codex("asks", &["-a", "on-request"]), works("a")]);
    fixture.starts_without(
        &["a"],
        json!([{"actor_id": "asks", "reason": "process_not_started"}]),
    );

    // With only that member to start, the page says what to correct.
    let fixture = Fixture::new(vec![codex("asks", &["-a", "on-request"])]);
    let error = fixture.refuses(&["asks"]);
    assert_eq!(error.code, "command_limit_unsupported");
    assert_eq!(
        json!(error.details),
        json!({"reason": "codex_approval", "option": "-a on-request", "actor_id": "asks"})
    );

    let mut claude = member("plans", &["claude", "--permission-mode", "plan"]);
    claude.runtime = ActorRuntime::Claude;
    claude.runner = RunnerKind::Headless;
    let fixture = Fixture::new(vec![codex("asks", &["-s", "readonly"]), claude]);
    let error = fixture.refuses(&["asks", "plans"]);
    assert_eq!(error.code, "actors_not_started");
    assert_eq!(
        error.details["failed_actors"],
        json!([
            {"actor_id": "asks", "reason": "process_not_started"},
            {"actor_id": "plans", "reason": "process_not_started"},
        ])
    );
}

#[test]
fn a_limit_that_cannot_be_kept_is_refused_where_it_is_written() {
    let fixture = Fixture::new(vec![
        codex("old", &["-a", "on-request"]),
        codex("plain", &[]),
    ]);
    let commands = || {
        let group = GroupStore::new(fixture.home.clone())
            .expect("store")
            .load(&fixture.group_id)
            .expect("group");
        group
            .actors
            .into_iter()
            .map(|actor| actor.command)
            .collect::<Vec<_>>()
    };
    let before = commands();
    let limited = json!(["codex", "--sandbox", "readonly"]);
    let update = fixture.call(
        "actor_update",
        json!({"actor_id": "plain", "patch": {"command": limited}}),
    );
    assert_eq!(
        update.error.expect("refused").code,
        "command_limit_unsupported"
    );
    let added = fixture.call(
        "actor_add",
        json!({"actor_id": "new", "runtime": "codex", "command": limited}),
    );
    assert_eq!(
        added.error.expect("refused").code,
        "command_limit_unsupported"
    );
    assert_eq!(commands(), before);

    // One saved before stays, and does not get in the way of other changes.
    let renamed = fixture.call(
        "actor_update",
        json!({"actor_id": "old", "patch": {"title": "Reviewer"}}),
    );
    assert!(renamed.ok, "{:?}", renamed.error);
    assert_eq!(commands(), before);
    let kept = fixture.call(
        "actor_update",
        json!({"actor_id": "old", "patch": {"command": ["codex", "--sandbox", "read-only"]}}),
    );
    assert!(kept.ok, "{:?}", kept.error);
}

#[test]
fn a_profile_takes_no_new_limit_that_cannot_be_kept() {
    let fixture = Fixture::new(vec![]);
    let save = |profile: Value| fixture.call("actor_profile_upsert", json!({"profile": profile}));
    let profiles = cccc_core::profiles::ProfileStore::new(fixture.home.clone()).expect("profiles");
    let asks = json!({"id": "old", "name": "Old", "runtime": "codex", "command": ["codex", "-a", "on-request"]});
    profiles
        .upsert(asks.as_object().expect("profile").clone(), None)
        .expect("saved by an earlier version");

    let mut renamed = asks.clone();
    renamed["name"] = json!("Reviewer");
    let renamed = save(renamed);
    assert!(renamed.ok, "{:?}", renamed.error);
    for (id, runtime, command) in [
        ("new", "codex", json!(["codex", "-a", "on-request"])),
        ("new", "codex", json!(["codex", "--sandbox"])),
        (
            "new",
            "claude",
            json!(["claude", "--permission-mode", "plan"]),
        ),
        ("old", "codex", json!(["codex", "-s", "readonly"])),
    ] {
        let refused = save(json!({"id": id, "name": "x", "runtime": runtime, "command": command}));
        assert_eq!(
            refused.error.expect("refused").code,
            "command_limit_unsupported",
            "{command}"
        );
    }
    let kept =
        save(json!({"id": "old", "runtime": "codex", "command": ["codex", "-s", "read-only"]}));
    assert!(kept.ok, "{:?}", kept.error);
}

#[test]
fn a_refused_restart_leaves_the_running_member_and_says_so() {
    let fixture = Fixture::new(vec![works("a")]);
    let started = fixture.call("actor_start", json!({"actor_id": "a"}));
    assert!(started.ok, "{:?}", started.error);
    let pid = || {
        cccc_runtime::status(&fixture.group_id, "a")
            .expect("status")
            .pid
    };
    let before = pid();
    // As after an update that kept the member running with its old command.
    GroupStore::new(fixture.home.clone())
        .expect("store")
        .mutate(&fixture.group_id, |group| {
            group.actors[0] = codex("a", &["-a", "on-request"]);
            Ok(())
        })
        .expect("saved command");
    let refused = fixture.call("actor_restart", json!({"actor_id": "a"}));
    let error = refused.error.expect("refused");
    assert_eq!(error.code, "command_limit_unsupported");
    assert_eq!(error.details["still_running"], true);
    assert!(fixture.running("a"));
    assert_eq!(pid(), before);
}

#[test]
fn members_skipped_on_purpose_do_not_count_as_started() {
    let mut retired = works("old");
    retired.runtime = ActorRuntime::Cursor;
    let fixture = Fixture::new(vec![retired.clone(), missing("broken")]);
    let error = fixture.refuses(&["old", "broken"]);
    assert_eq!(error.code, "actors_not_started");
    assert_eq!(
        error.details["failed_actors"],
        json!([{"actor_id": "broken", "reason": "command_not_found"}])
    );

    // Without a failure, a start with nobody left to start succeeds as before.
    let fixture = Fixture::new(vec![retired]);
    let started = fixture.call("group_start", json!({}));
    assert!(started.ok, "{:?}", started.error);
    assert!(started.result.get("failed_actors").is_none());
}

#[test]
fn an_offline_connected_session_counts_by_its_own_rule() {
    let mut connected = Actor::new("native");
    connected.runtime = ActorRuntime::Claude;
    connected.external_session_id = "not-connected-now".into();
    let fixture = Fixture::new(vec![missing("broken"), connected]);
    fixture.starts_without(
        &[],
        json!([{"actor_id": "broken", "reason": "command_not_found"}]),
    );
}
