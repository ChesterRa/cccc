use super::block_on_managed;
use super::supervisor::{supports, uses_managed_session};
use cccc_contracts::{Actor, ActorRuntime, RunnerKind, RuntimeMode};

#[test]
fn admitted_runtimes_use_one_managed_session_and_always_expose_their_terminal() {
    let mut direct = Actor::new("codex-direct");
    direct.runtime = ActorRuntime::Codex;
    direct.runner = RunnerKind::Pty;
    direct.command = vec![
        "codex".into(),
        "-c".into(),
        "model_provider=\"ZAI\"".into(),
        "-m".into(),
        "glm-test".into(),
    ];
    assert!(supports(&direct));
    assert!(uses_managed_session(&direct));

    let mut legacy_runner = direct.clone();
    legacy_runner.id = "codex-legacy-runner".into();
    legacy_runner.runner = RunnerKind::Headless;
    assert!(supports(&legacy_runner));
    assert!(uses_managed_session(&legacy_runner));

    let mut claude = Actor::new("claude");
    claude.runtime = ActorRuntime::Claude;
    claude.runner = RunnerKind::Pty;
    claude.command = vec!["claude".into(), "--model".into(), "sonnet".into()];
    assert!(supports(&claude));
    assert!(uses_managed_session(&claude));
    claude.runner = RunnerKind::Headless;
    assert!(supports(&claude));
    assert!(uses_managed_session(&claude));

    let mut wrapped_claude = claude;
    wrapped_claude.runner = RunnerKind::Pty;
    wrapped_claude.command = vec!["sh".into(), "-lc".into(), "exec claude".into()];
    assert!(supports(&wrapped_claude));
    assert!(uses_managed_session(&wrapped_claude));

    let mut wrapped = direct.clone();
    wrapped.id = "codex-wrapper".into();
    wrapped.command = vec![
        "sh".into(),
        "-lc".into(),
        "exec codex --dangerously-bypass-approvals-and-sandbox".into(),
    ];
    assert!(supports(&wrapped));
    assert!(uses_managed_session(&wrapped));

    wrapped.runner = RunnerKind::Headless;
    assert!(supports(&wrapped));
    assert!(uses_managed_session(&wrapped));

    let mut unsupported_direct = direct;
    unsupported_direct.command = vec!["codex".into(), "exec".into()];
    assert!(supports(&unsupported_direct));
    assert!(uses_managed_session(&unsupported_direct));

    let mut grok = Actor::new("grok");
    grok.runtime = ActorRuntime::Grok;
    grok.runner = RunnerKind::Pty;
    grok.command = vec!["sh".into(), "-lc".into(), "exec grok".into()];
    assert!(!supports(&grok));
    assert!(!uses_managed_session(&grok));
    grok.runtime_mode = RuntimeMode::Acp;
    grok.runner = RunnerKind::Headless;
    assert!(supports(&grok));
    assert!(uses_managed_session(&grok));

    let mut opencode = Actor::new("opencode");
    opencode.runtime = ActorRuntime::Opencode;
    opencode.runner = RunnerKind::Pty;
    opencode.command = vec!["opencode".into(), "--auto".into()];
    assert!(supports(&opencode));
    assert!(uses_managed_session(&opencode));
    opencode.runner = RunnerKind::Headless;
    assert!(supports(&opencode));
    assert!(uses_managed_session(&opencode));

    let mut kilo = Actor::new("kilo");
    kilo.runtime = ActorRuntime::Kilo;
    kilo.command = vec!["kilo".into()];
    assert!(supports(&kilo));
    assert!(uses_managed_session(&kilo));
    assert!(super::provider_cli::uses_managed_provider_cli(&kilo));
}

#[test]
fn precise_headless_runtimes_share_the_managed_owner_without_an_optional_pi_mode() {
    use cccc_contracts::RuntimeMode;
    let mut pi = Actor::new("pi");
    pi.runtime = ActorRuntime::Pi;
    pi.normalize_runtime_constraints();
    assert!(supports(&pi));
    assert!(super::provider_cli::uses_managed_provider_cli(&pi));
    assert_eq!(pi.runner, RunnerKind::Headless);
    for runtime in [
        ActorRuntime::Auggie,
        ActorRuntime::Kimi,
        ActorRuntime::Kiro,
        ActorRuntime::Droid,
    ] {
        let mut actor = Actor::new("native");
        actor.runtime = runtime;
        assert!(!supports(&actor));
        actor.runtime_mode = RuntimeMode::Acp;
        assert!(supports(&actor));
    }
    // Hermes's terminal views the member's ACP session, so both modes are
    // managed sessions.
    let mut hermes = Actor::new("hermes");
    hermes.runtime = ActorRuntime::Hermes;
    assert!(supports(&hermes));
    hermes.runtime_mode = RuntimeMode::Acp;
    assert!(supports(&hermes));
}

#[tokio::test]
async fn managed_runtime_bridge_is_safe_inside_an_async_runtime() {
    assert_eq!(block_on_managed(async { 42 }), 42);
}

#[test]
fn managed_launch_preserves_errors_and_reports_task_failure() {
    let error = super::run_managed_launch(async {
        Err::<(), _>(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "launch rejected",
        ))
    })
    .expect_err("provider launch failure");
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(error.to_string(), "launch rejected");

    let error = super::run_managed_launch::<_, ()>(async { panic!("fixture launch panic") })
        .expect_err("launch task failure");
    assert!(
        error
            .to_string()
            .contains("managed Agent launch task failed")
    );
    assert_eq!(
        super::run_managed_launch(async { Ok(42) }).expect("next launch"),
        42
    );
}

#[cfg(unix)]
mod structured_admission {
    use crate::ops::local_headless::gateway_fixture::GatewayFixture;
    use crate::ops::{actor_delivery, local_headless, runtime_delivery};
    use cccc_contracts::{Actor, ActorRuntime, Event, RuntimeMode};
    use cccc_core::{GroupDoc, GroupStore, HomeLayout};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    const SECRET: &str = "synthetic-admission-credential";
    /// Makes the ACP fixture refuse session setup as its signed-out CLI does.
    const NEEDS_LOGIN: &str = "v3_needs_login";

    struct Fixture {
        temp: tempfile::TempDir,
        home: HomeLayout,
        group: GroupDoc,
        _gateway: Option<GatewayFixture>,
    }

    impl Fixture {
        fn new() -> Self {
            Self::with_runtime(ActorRuntime::Kiro)
        }

        fn with_runtime(runtime: ActorRuntime) -> Self {
            Self::with_markers(runtime, &[])
        }

        /// Marker files in the workspace switch on fixture behaviours that
        /// must be in place before the provider starts.
        fn with_markers(runtime: ActorRuntime, markers: &[&str]) -> Self {
            let mode = if runtime == ActorRuntime::Opencode {
                RuntimeMode::Default
            } else {
                RuntimeMode::Acp
            };
            Self::build(runtime, mode, markers)
        }

        fn build(runtime: ActorRuntime, mode: RuntimeMode, markers: &[&str]) -> Self {
            let (fixture, actor) = Self::unstarted(runtime, mode, markers);
            local_headless::start(&fixture.home, &fixture.group, &actor)
                .expect("start owned fixture");
            fixture
        }

        fn unstarted(runtime: ActorRuntime, mode: RuntimeMode, markers: &[&str]) -> (Self, Actor) {
            let temp = tempfile::tempdir().expect("isolated admission fixture");
            for marker in markers {
                std::fs::write(temp.path().join(marker), "").expect("fixture marker");
            }
            let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
            home.initialize().expect("initialize home");
            std::fs::write(temp.path().join("AGENTS.md"), "initial instructions")
                .expect("initial instruction file");
            let store = GroupStore::new(home.clone()).expect("store");
            let group = store.create("ACP admission diagnostic", "").expect("group");
            let mut group = cccc_core::group_scope::attach(
                &store,
                &group.group_id,
                cccc_core::scope::detect(temp.path()).expect("fixture scope"),
            )
            .expect("attach scope");
            let opencode = runtime == ActorRuntime::Opencode;
            let executable = temp.path().join(match runtime {
                ActorRuntime::Opencode => "opencode",
                ActorRuntime::Hermes => "hermes",
                ActorRuntime::Kimi => "kimi",
                ActorRuntime::Omp => "omp",
                ActorRuntime::Qoder => "qoder",
                ActorRuntime::Vibe => "vibe-acp",
                ActorRuntime::Copilot => "copilot",
                ActorRuntime::Auggie => "auggie",
                ActorRuntime::Droid => "droid",
                _ => "kiro-cli",
            });
            std::fs::write(
                &executable,
                if opencode {
                    include_str!("../codex_voice_analyst/tests/opencode_v2_fixture.py")
                } else {
                    include_str!("../codex_voice_analyst/native_acp/v3_fixture.py")
                },
            )
            .expect("write ACP fixture");
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
                .expect("fixture permissions");
            let mut actor = Actor::new("worker");
            actor.runtime = runtime;
            actor.runtime_mode = mode;
            actor.command = vec![executable.to_string_lossy().into_owned()];
            actor.env = BTreeMap::from([
                ("AAAA_OVERLAPPING_SECRET".into(), "synthetic".into()),
                (
                    "HOME".into(),
                    temp.path().join("provider").to_string_lossy().into_owned(),
                ),
                (
                    "CODEX_HOME".into(),
                    temp.path().join("codex").to_string_lossy().into_owned(),
                ),
                ("ACP_FIXTURE_CLI".into(), "/bin/true".into()),
                ("CCCC_TEST_ADMISSION_SECRET".into(), SECRET.into()),
                (
                    "OPENCODE_FIXTURE_DIR".into(),
                    temp.path()
                        .join("opencode-events")
                        .to_string_lossy()
                        .into_owned(),
                ),
            ]);
            let gateway = if runtime == ActorRuntime::Hermes && mode == RuntimeMode::Default {
                let gateway = GatewayFixture::start(temp.path().to_path_buf());
                actor
                    .env
                    .insert("CCCC_GATEWAY_FIXTURE_PORT".into(), gateway.port.to_string());
                Some(gateway)
            } else {
                None
            };
            group.actors.push(actor.clone());
            store.save(&group).expect("save actor");
            (
                Self {
                    temp,
                    home,
                    group,
                    _gateway: gateway,
                },
                actor,
            )
        }

        fn put_launcher_on_path(&mut self, actor: &mut Actor) {
            let ambient_path = std::env::var_os("PATH").unwrap_or_default();
            let fixture_path = std::env::join_paths(
                std::iter::once(self.temp.path().to_path_buf())
                    .chain(std::env::split_paths(&ambient_path)),
            )
            .expect("fixture PATH");
            actor.env.insert(
                "PATH".into(),
                fixture_path.into_string().expect("Unicode fixture PATH"),
            );
            self.group.actors[0] = actor.clone();
            GroupStore::new(self.home.clone())
                .expect("store")
                .save(&self.group)
                .expect("save fixture launcher");
        }

        fn requests(&self) -> Vec<Value> {
            std::fs::read_to_string(self.temp.path().join("v3_requests.jsonl"))
                .expect("fixture requests")
                .lines()
                .map(|line| serde_json::from_str(line).expect("request"))
                .collect()
        }

        /// The arguments of each setup the member's terminal ran.
        fn setup_runs(&self) -> Vec<Value> {
            std::fs::read_to_string(self.temp.path().join("v3_setup_runs.jsonl"))
                .unwrap_or_default()
                .lines()
                .map(|line| serde_json::from_str(line).expect("setup run"))
                .collect()
        }

        fn send(&self, text: &str) -> Event {
            self.send_expecting_queue(text, 1)
        }

        fn send_expecting_queue(&self, text: &str, expected: usize) -> Event {
            let mut event = Event::new("chat.message", &self.group.group_id);
            event.by = "user".into();
            event.data = json!({"text":text,"to":["worker"],"message_mode":"send"})
                .as_object()
                .expect("message fields")
                .clone();
            let store = GroupStore::new(self.home.clone()).expect("store");
            cccc_core::ledger::append(
                &store.ledger_path(&self.group.group_id).expect("ledger"),
                &event,
            )
            .expect("source event");
            assert_eq!(
                actor_delivery::dispatch(&self.home, &self.group, &event).queued,
                expected,
                "queued deliveries for {text}"
            );
            event
        }

        fn wait(&self, ready: impl Fn() -> bool) {
            let deadline = Instant::now() + Duration::from_secs(4);
            while !ready() {
                assert!(Instant::now() < deadline, "fixture event deadline");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn journal(&self) -> Vec<Value> {
            let path = GroupStore::new(self.home.clone())
                .expect("store")
                .state_dir(&self.group.group_id)
                .expect("state")
                .join("headless/events.jsonl");
            // Polling can overlap an append. Take the writer's lock in shared
            // mode so an incomplete event cannot look like corrupt JSON.
            let lock =
                std::fs::File::open(path.with_file_name("events.lock")).expect("journal lock");
            fs2::FileExt::lock_shared(&lock).expect("read journal under lock");
            std::fs::read_to_string(path)
                .expect("headless journal")
                .lines()
                .map(|line| serde_json::from_str(line).expect("journal event"))
                .collect()
        }

        fn outcome(&self, event: &Event) -> Option<String> {
            runtime_delivery::latest_state(&self.home, &self.group.group_id, "worker", &event.id)
                .expect("delivery state")
                .map(|(state, _)| state)
        }

        fn request(&self, op: &str, mut args: Value) -> cccc_contracts::DaemonResponse {
            args["group_id"] = json!(self.group.group_id);
            crate::handle_request(
                &self.home,
                &cccc_contracts::DaemonRequest {
                    v: 1,
                    op: op.into(),
                    args: args.as_object().expect("arguments").clone(),
                },
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            actor_delivery::shutdown_actor(&self.group.group_id, "worker");
            let _ = local_headless::stop(&self.group.group_id, "worker");
        }
    }

    #[test]
    fn kimi_acp_inherited_command_upgrade_loads_the_attempted_session_once() {
        let upgrades: [(&[&str], bool, Option<&str>); 3] = [
            (&[], false, None),
            (&["kimi", "--auto"], false, Some("resume_settings")),
            (&[], true, Some("resume_storage")),
        ];
        for (command, change_home, refusal) in upgrades {
            let (mut fixture, mut actor) =
                Fixture::unstarted(ActorRuntime::Kimi, RuntimeMode::Acp, &[]);
            // The v0.4.62 supervisor resolved the empty command to this exact argv.
            actor.command = vec!["kimi".into(), "--yolo".into()];
            fixture.put_launcher_on_path(&mut actor);
            let control = |fixture: &Fixture, op| {
                let response = fixture.request(op, json!({"actor_id":actor.id,"by":"user"}));
                assert!(response.ok, "{op}: {:?}", response.error);
            };
            let group_id = fixture.group.group_id.clone();
            let receipt = crate::ops::runtime_session::native_acp::receipt_path(
                &fixture.home,
                &group_id,
                &actor.id,
                ActorRuntime::Kimi,
            )
            .expect("Kimi ACP receipt path");
            let saved = || cccc_core::fs::read_json::<Value>(&receipt).expect("read ACP receipt");

            control(&fixture, "actor_start");
            let first = fixture.send("BEFORE_KIMI_UPGRADE");
            fixture.wait(|| fixture.outcome(&first).as_deref() == Some("accepted"));
            control(&fixture, "actor_stop");
            let mut old = saved();
            assert_eq!(old["attempted"], true);
            if refusal.is_none() {
                // Reproduce the v0.4.62 receipt as well as its inherited argv.
                // Explicit changes below start from a current receipt.
                let fields = old.as_object_mut().expect("record");
                for key in ["parts", "model", "runtime_mode"] {
                    fields.remove(key);
                }
                cccc_core::fs::write_json(&receipt, &old).expect("legacy receipt");
            }

            let mut patch = json!({"command":command});
            if change_home {
                let mut environment = actor.env.clone();
                environment.insert(
                    "KIMI_CODE_HOME".into(),
                    fixture
                        .temp
                        .path()
                        .join("other-provider")
                        .to_string_lossy()
                        .into_owned(),
                );
                patch["env"] = json!(environment);
            }
            let updated = fixture.request(
                "actor_update",
                json!({"actor_id":actor.id,"by":"user","patch":patch}),
            );
            assert!(updated.ok, "{:?}", updated.error);
            let at_restart = fixture.requests().len();
            if let Some(reason) = refusal {
                let refused =
                    fixture.request("actor_start", json!({"actor_id":actor.id,"by":"user"}));
                let error = refused.error.expect("refuse before loading the session");
                assert_eq!(error.code, "resume_settings_changed");
                assert_eq!(error.details["reason"], reason);
                assert_eq!(saved(), old);
                assert_eq!(fixture.requests().len(), at_restart);
                control(&fixture, "actor_new_session");
            } else {
                control(&fixture, "actor_start");
            }
            fixture.group = GroupStore::new(fixture.home.clone())
                .expect("store")
                .load(&group_id)
                .expect("restarted group");
            let new = saved();
            let current_id = &new["provider_session_id"];
            let should_resume = refusal.is_none();
            assert_eq!(current_id == &old["provider_session_id"], should_resume);
            assert_ne!(new["identity"], old["identity"]);
            let requests = fixture.requests();
            let launch = &requests[at_restart..];
            assert_eq!(
                launch[1]["method"],
                if should_resume {
                    "session/load"
                } else {
                    "session/new"
                }
            );
            if should_resume {
                assert_eq!(launch[1]["params"]["sessionId"], *current_id);
                assert!(new["replaced"].is_null());
            }
            assert_eq!(launch[2]["method"], "session/set_mode");
            assert_eq!(launch[2]["params"]["modeId"], "auto");
            assert_eq!(launch[2]["params"]["sessionId"], *current_id);

            let second = fixture.send("AFTER_KIMI_UPGRADE");
            fixture.wait(|| fixture.outcome(&second).as_deref() == Some("accepted"));
            let requests = fixture.requests();
            let prompts = requests
                .iter()
                .filter(|request| request["method"] == "session/prompt")
                .collect::<Vec<_>>();
            assert_eq!(prompts.len(), 2);
            assert!(prompts[0].to_string().contains("BEFORE_KIMI_UPGRADE"));
            assert!(prompts[1].to_string().contains("AFTER_KIMI_UPGRADE"));
            assert_eq!(prompts[1]["params"]["sessionId"], *current_id);
        }
    }

    #[test]
    fn adding_qoder_tui_returns_a_startup_advisory() {
        let (fixture, _) = Fixture::unstarted(ActorRuntime::Kiro, RuntimeMode::Acp, &[]);
        for (id, runtime, mode, has_advisory) in [
            ("implicit", "qoder", None, true),
            ("terminal", "qoder", Some("default"), true),
            ("structured", "qoder", Some("acp"), false),
            ("vibe", "vibe", Some("default"), false),
        ] {
            let mut args = json!({"actor_id":id,"by":"user","runtime":runtime});
            if let Some(mode) = mode {
                args["runtime_mode"] = json!(mode);
            }
            let response = fixture.request("actor_add", args);
            assert!(response.ok, "{id}: {:?}", response.error);
            assert_eq!(response.result["event"]["kind"], "actor.add");
            if has_advisory {
                let advisory = response.result["startup_advisory"]
                    .as_str()
                    .expect("Qoder TUI startup guidance");
                assert!(advisory.contains("Web terminal"));
                assert!(advisory.contains("runtime_mode=acp"));
            } else {
                assert!(response.result.get("startup_advisory").is_none());
            }
        }
    }

    #[test]
    fn omp_empty_model_catalog_pauses_delivery_before_any_prompt_until_the_user_retries() {
        check_authentication_pause_and_retry(ActorRuntime::Omp, "omp_setup_required", "/model");
    }

    #[test]
    fn qoder_login_refusal_pauses_delivery_until_the_user_retries() {
        check_authentication_pause_and_retry(
            ActorRuntime::Qoder,
            "qoder_login_required",
            "qoder login",
        );
    }

    #[test]
    fn vibe_credential_refusal_pauses_delivery_until_the_user_retries() {
        check_authentication_pause_and_retry(
            ActorRuntime::Vibe,
            "vibe_credentials_required",
            "vibe-acp --setup",
        );
    }

    #[test]
    fn auggie_login_refusal_pauses_delivery_until_the_user_retries() {
        check_authentication_pause_and_retry(
            ActorRuntime::Auggie,
            "auggie_login_required",
            "auggie auth login",
        );
    }

    #[test]
    fn copilot_login_refusal_pauses_delivery_until_the_user_retries() {
        check_authentication_pause_and_retry(
            ActorRuntime::Copilot,
            "copilot_login_required",
            "copilot login",
        );
    }

    #[test]
    fn kimi_login_refusal_pauses_delivery_until_the_user_retries() {
        check_authentication_pause_and_retry(
            ActorRuntime::Kimi,
            "kimi_login_required",
            "kimi login",
        );
    }

    #[test]
    fn kiro_login_refusal_pauses_delivery_until_the_user_retries() {
        check_authentication_pause_and_retry(
            ActorRuntime::Kiro,
            "kiro_login_required",
            "kiro-cli login",
        );
    }

    #[test]
    fn droid_authentication_refusal_pauses_delivery_until_the_user_retries() {
        check_authentication_pause_and_retry(
            ActorRuntime::Droid,
            "droid_login_required",
            "FACTORY_API_KEY",
        );
    }

    fn pty_member() -> Actor {
        let mut other = Actor::new("other");
        other.runtime = ActorRuntime::Custom;
        other.runner = cccc_contracts::RunnerKind::Pty;
        other.command = vec!["/bin/sleep".into(), "60".into()];
        other
    }

    #[test]
    fn a_failed_managed_turn_notifies_only_the_waiting_sender_on_the_next_check() {
        use cccc_core::{automation::reply_sender_notice, ledger};
        let mut fixture = Fixture::new();
        let group = fixture.group.group_id.clone();
        let store = GroupStore::new(fixture.home.clone()).expect("store");
        let path = store.ledger_path(&group).expect("ledger");
        let sender = pty_member();
        fixture.group.state = cccc_contracts::GroupState::Active;
        fixture.group.actors.push(sender.clone());
        store.save(&fixture.group).expect("add sender");
        let append = |kind: &str, by: &str, data: Value| {
            let mut event = Event::new(kind, &group);
            event.by = by.into();
            event.data = data.as_object().expect("event fields").clone();
            // Age the receipt without sleeping or changing the group's reply timer.
            event.ts = (chrono::Utc::now() - chrono::Duration::seconds(60)).to_rfc3339();
            ledger::append(&path, &event).expect("append fixture event");
            event.id
        };
        append("actor.add", "user", json!({"actor":sender}));
        let started = fixture.request("actor_start", json!({"by":"user","actor_id":"other"}));
        assert!(started.ok, "{:?}", started.error);
        let ask = || {
            let id = append(
                "chat.message",
                "other",
                json!({"message_mode":"request_reply","to":["worker"],"text":"Review"}),
            );
            append(
                "runtime.delivery",
                "system",
                json!({"actor_id":"worker","source_event_id":id,"state":"accepted"}),
            );
            id
        };
        let check = || {
            crate::ops::automation_runtime::tick_group(
                &fixture.home,
                &group,
                true,
                &std::sync::atomic::AtomicBool::new(false),
            );
            ledger::inspect(&path, |events, _| {
                events
                    .iter()
                    .filter(|e| reply_sender_notice::is_notice(e))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .expect("notices")
        };
        let first = ask();
        let generation = local_headless::structured_state(&group, "worker")
            .expect("running managed session")["generation"]
            .as_str()
            .expect("owner generation")
            .to_owned();
        let turn = fixture.send("KEEP_OPEN UNKNOWN_AFTER_CANCEL");
        fixture.wait(|| fixture.outcome(&turn).as_deref() == Some("accepted"));
        assert!(local_headless::cancel_turn(&group, "worker", &generation).expect("cancel turn"));
        fixture
            .wait(|| local_headless::status(&group, "worker").is_some_and(|s| s.status == "error"));
        let notices = check();
        assert_eq!(notices.len(), 1, "error should reach the waiting sender");
        assert_eq!(notices[0].data["target_actor_id"], "other");
        let items = reply_sender_notice::obligations(&notices[0]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].source_event_id, first);
        assert!(items[0].error_at_check);
        assert!(
            crate::ops::actor_delivery_render::render_batch(&fixture.group, &notices)
                .expect("sender notice text")
                .contains("When checked, this member was in an error state")
        );
        fixture.send("KEEP_OPEN");
        fixture.wait(|| {
            local_headless::status(&group, "worker").is_some_and(|s| s.status == "working")
        });
        ask();
        assert_eq!(check().len(), 1, "a new turn cleared the previous error");
        assert!(fixture.request("group_stop", json!({"by":"user"})).ok);
    }

    fn running(fixture: &Fixture, actor_id: &str) -> bool {
        cccc_runtime::status(&fixture.group.group_id, actor_id).is_ok_and(|status| status.running)
    }

    #[test]
    fn group_start_skips_a_member_that_needs_a_sign_in_and_starts_the_next() {
        let (mut fixture, _) =
            Fixture::unstarted(ActorRuntime::Copilot, RuntimeMode::Acp, &[NEEDS_LOGIN]);
        // The signed-out member comes first, so only a skip lets the next one start.
        fixture.group.actors.push(pty_member());
        GroupStore::new(fixture.home.clone())
            .expect("store")
            .save(&fixture.group)
            .expect("add a terminal member after it");

        let started = fixture.request("group_start", json!({"by":"user"}));
        assert!(started.ok, "{:?}", started.error);
        assert!(running(&fixture, "other"), "the next member must start");
        let listed = fixture.request("actor_list", json!({})).result;
        let worker = listed["actors"]
            .as_array()
            .expect("actors")
            .iter()
            .find(|row| row["id"] == "worker")
            .expect("signed-out member");
        assert_eq!(
            worker["runtime_confirmation_pause_reason"],
            "copilot_login_required"
        );
        assert!(!local_headless::running(&fixture.group.group_id, "worker"));
        let stopped = fixture.request("group_stop", json!({"by":"user"}));
        assert!(stopped.ok, "{:?}", stopped.error);
    }

    #[test]
    fn a_grok_sign_in_pause_shows_on_the_member_and_holds_new_messages() {
        // The Grok ACP refusal itself is covered in grok_session.
        let (fixture, actor) = Fixture::unstarted(ActorRuntime::Grok, RuntimeMode::Acp, &[]);
        local_headless::pause_authentication(
            &fixture.home,
            &fixture.group.group_id,
            &actor,
            crate::ops::codex_voice_analyst::AcpAuthenticationRequired::GrokSignIn,
        )
        .expect("record the pause a refused new session leaves");

        let listed = fixture.request("actor_list", json!({}));
        assert!(listed.ok, "{:?}", listed.error);
        assert_eq!(listed.result["actors"][0]["id"], "worker");
        assert_eq!(
            listed.result["actors"][0]["runtime_confirmation_paused"],
            true
        );
        assert_eq!(
            listed.result["actors"][0]["runtime_confirmation_pause_reason"],
            "grok_login_required"
        );
        let held = fixture.send_expecting_queue("PENDING_DURING_GROK_SIGN_IN", 0);
        assert_eq!(fixture.outcome(&held), None);
        let refused = crate::ops::actor_runtime::apply(
            &fixture.home,
            &fixture.group,
            &actor.id,
            "actor.start",
        )
        .expect_err("automatic start stays paused");
        assert_eq!(refused.code, "grok_login_required");
        assert!(refused.message.contains("`grok login`"), "{refused:?}");
        assert!(!running(&fixture, "worker"));
    }

    #[test]
    fn group_start_reports_another_failure_and_stops_the_members_it_started() {
        let (mut fixture, _) = Fixture::unstarted(ActorRuntime::Copilot, RuntimeMode::Acp, &[]);
        std::fs::write(
            fixture.temp.path().join("v3_rpc_rejection.json"),
            json!({"method":"session/new","error":{"code":-32603,"message":"workspace unavailable"}})
                .to_string(),
        )
        .expect("ordinary session failure");
        // The terminal member starts first and must be stopped again.
        fixture.group.actors.insert(0, pty_member());
        GroupStore::new(fixture.home.clone())
            .expect("store")
            .save(&fixture.group)
            .expect("add a terminal member before it");

        // Prove the terminal member was running when the failing member started, so the
        // check below sees a stop, not a member that never started.
        let (sent, received) = std::sync::mpsc::channel();
        let group_id = fixture.group.group_id.clone();
        crate::ops::actor_runtime::start_interleaving::after_running_check(
            &fixture.group.group_id,
            "worker",
            move || {
                let _ = sent.send(
                    cccc_runtime::status(&group_id, "other").is_ok_and(|status| status.running),
                );
            },
        );

        let started = fixture.request("group_start", json!({"by":"user"}));
        let error = started.error.expect("an ordinary failure fails the start");
        assert!(error.message.contains("workspace unavailable"), "{error:?}");
        assert_eq!(
            received.try_recv(),
            Ok(true),
            "the terminal member started before the failing one"
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while running(&fixture, "other") {
            assert!(
                Instant::now() < deadline,
                "the started member was not stopped"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let listed = fixture.request("actor_list", json!({})).result;
        let worker = listed["actors"]
            .as_array()
            .expect("actors")
            .iter()
            .find(|row| row["id"] == "worker")
            .expect("failed member");
        assert_ne!(worker["runtime_confirmation_paused"], true);
    }

    fn check_authentication_pause_and_retry(runtime: ActorRuntime, code: &str, instruction: &str) {
        let (mut fixture, mut actor) =
            Fixture::unstarted(runtime, RuntimeMode::Acp, &[NEEDS_LOGIN]);
        // An omitted command is resolved by the supervisor on every start.
        // Keep the provider on the actor's private PATH so this exercises that path.
        actor.command.clear();
        fixture.put_launcher_on_path(&mut actor);
        let store = GroupStore::new(fixture.home.clone()).expect("store");
        let group_id = &fixture.group.group_id;
        let receipt = crate::ops::runtime_session::native_acp::receipt_path(
            &fixture.home,
            group_id,
            &actor.id,
            runtime,
        )
        .expect("ACP receipt path");
        assert!(!receipt.exists());

        let event = fixture.send("PENDING_BEFORE_LOGIN");
        fixture.wait(|| fixture.outcome(&event).as_deref() == Some("failed"));
        assert!(!local_headless::running(group_id, &actor.id));
        let ledger_path = store.ledger_path(group_id).expect("ledger path");
        let events = cccc_core::ledger::read_all(&ledger_path).expect("delivery state");
        let failure = events
            .iter()
            .rfind(|row| row.kind == "runtime.delivery" && row.data["source_event_id"] == event.id)
            .expect("login refusal written to the ledger");
        assert_eq!(failure.data["retryable"], true);
        // The sender's status names the sign-in by this code.
        assert_eq!(failure.data["reason_code"], code);
        assert!(!events.iter().any(|row| row.kind == "system.notify"));
        let paused = fixture.request("actor_list", json!({}));
        assert!(paused.ok, "{:?}", paused.error);
        assert_eq!(
            paused.result["actors"][0]["runtime_confirmation_paused"],
            true
        );
        assert_eq!(
            paused.result["actors"][0]["runtime_confirmation_pause_reason"],
            code
        );
        let second = fixture.send_expecting_queue("PENDING_DURING_LOGIN_PAUSE", 0);
        assert_eq!(fixture.outcome(&second), None);
        assert_eq!(
            fixture
                .journal()
                .iter()
                .filter(
                    |row| row["type"] == "headless.session.exited" && row["data"]["reason"] == code
                )
                .count(),
            1,
        );
        let paused = crate::ops::actor_runtime::apply(
            &fixture.home,
            &fixture.group,
            &actor.id,
            "actor.start",
        )
        .expect_err("automatic start stays paused");
        assert_eq!(paused.code, code);
        assert!(paused.message.contains(instruction));
        let requests = fixture.requests();
        assert_eq!(
            requests
                .iter()
                .filter(|request| request["method"] == "session/new")
                .count(),
            1
        );
        assert!(
            !requests
                .iter()
                .any(|request| request["method"] == "session/prompt")
        );
        assert!(!receipt.exists());

        // The fixture can now accept a session. The normal explicit Start path
        // redispatches both pending messages to that session once.
        std::fs::remove_file(fixture.temp.path().join(NEEDS_LOGIN))
            .expect("admit the fixture session");
        let started = fixture.request("actor_start", json!({"actor_id":actor.id,"by":"user"}));
        assert!(started.ok, "{:?}", started.error);
        assert_eq!(
            started.result["actor"]["runtime_confirmation_paused"],
            false
        );
        assert_eq!(
            started.result["actor"]["runtime_confirmation_pause_reason"],
            Value::Null
        );
        fixture.wait(|| {
            fixture.outcome(&event).as_deref() == Some("accepted")
                && fixture.outcome(&second).as_deref() == Some("accepted")
        });
        let requests = fixture.requests();
        let setup = requests
            .iter()
            .rfind(|req| req["method"] == "session/new")
            .expect("session establishment");
        if runtime == ActorRuntime::Copilot {
            // Copilot takes CCCC's MCP server on its command line instead.
            assert_eq!(setup["params"]["mcpServers"], json!([]));
        } else {
            assert_eq!(setup["params"]["mcpServers"][0]["name"], "cccc");
        }
        assert_eq!(
            requests
                .iter()
                .filter(|req| req["method"] == "session/prompt")
                .count(),
            2
        );
        assert_eq!(
            requests
                .iter()
                .filter(|req| req["method"] == "session/new")
                .count(),
            2
        );
        assert!(receipt.exists());
    }

    #[test]
    fn vibe_acp_rejects_old_and_prerelease_versions_and_admits_newer_stable() {
        for version in ["3.1.4", "3.1.6-rc.1", "3.1.6"] {
            let (fixture, actor) = Fixture::unstarted(ActorRuntime::Vibe, RuntimeMode::Acp, &[]);
            std::fs::write(fixture.temp.path().join("v3_vibe_version"), version)
                .expect("fixture version");
            let result = local_headless::start(&fixture.home, &fixture.group, &actor);
            if version == "3.1.6" {
                result.expect("compatible newer stable release");
                assert!(
                    fixture
                        .requests()
                        .iter()
                        .any(|request| request["method"] == "session/new")
                );
                continue;
            }
            let error = result.expect_err("version gate");
            assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
            assert!(error.to_string().contains(cccc_runtime::VIBE_ACP_VERSION));
            let requests = fixture.requests();
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0]["method"], "initialize");
        }
    }

    #[test]
    fn qoder_login_pause_reports_the_effective_profile_after_start_rollback() {
        use cccc_core::profiles::ProfileStore;
        let (fixture, actor) =
            Fixture::unstarted(ActorRuntime::Qoder, RuntimeMode::Acp, &[NEEDS_LOGIN]);
        let profile = ProfileStore::new(fixture.home.clone())
            .expect("profiles")
            .upsert(
                json!({"name":"Qoder fixture","runtime":"qoder","runtime_mode":"acp","command":actor.command,
                    "env":{"ACP_FIXTURE_CLI":"/bin/true"}})
                .as_object()
                .expect("profile")
                .clone(),
                None,
            )
            .expect("save Qoder profile");
        GroupStore::new(fixture.home.clone())
            .expect("store")
            .mutate(&fixture.group.group_id, |group| {
                let member = &mut group.actors[0];
                member.runtime = ActorRuntime::Custom;
                member.profile_id = profile["id"].as_str().expect("profile id").to_owned();
                member.normalize_runtime_constraints();
                Ok(())
            })
            .expect("save member with an earlier profile snapshot");

        let started = fixture.request("actor_start", json!({"actor_id":actor.id,"by":"user"}));
        assert_eq!(
            started.error.expect("sign-in refusal").code,
            "qoder_login_required"
        );
        let result = fixture.request("actor_list", json!({})).result;
        let row = &result["actors"][0];
        assert_eq!(row["runtime"], "custom");
        assert_eq!(row["runtime_confirmation_paused"], true);
        assert_eq!(
            row["runtime_confirmation_pause_reason"],
            "qoder_login_required"
        );
    }

    #[test]
    fn qoder_failed_restart_or_new_session_keeps_the_sign_in_error_and_saved_session() {
        for op in ["actor_restart", "actor_new_session"] {
            let fixture = Fixture::with_markers(ActorRuntime::Qoder, &[]);
            let event = fixture.send("ORIGINAL_SESSION_TURN");
            fixture.wait(|| fixture.outcome(&event).as_deref() == Some("accepted"));
            let group = &fixture.group.group_id;
            let receipt = || {
                crate::ops::runtime_session::snapshot(&fixture.home, group, "worker")
                    .expect("read receipt")
                    .expect("saved receipt")
            };
            let before = receipt();
            assert_eq!(before["attempted"], true);
            std::fs::write(fixture.temp.path().join(NEEDS_LOGIN), "").expect("require sign-in");
            let response = fixture.request(op, json!({"actor_id":"worker","by":"user"}));
            let error = response.error.expect("sign-in refusal");
            assert_eq!(error.code, "qoder_login_required", "{op}");
            assert_eq!(error.details["previous_runtime_stopped"], true);
            assert!(!local_headless::running(group, "worker"));
            assert_eq!(receipt(), before, "{op} must keep the saved conversation");
            let rows = fixture.request("actor_list", json!({})).result;
            assert_eq!(
                rows["actors"][0]["runtime_confirmation_pause_reason"],
                "qoder_login_required"
            );
        }
    }

    #[test]
    fn switching_out_of_acp_does_not_keep_the_preview_authentication_pause() {
        let (fixture, actor) =
            Fixture::unstarted(ActorRuntime::Vibe, RuntimeMode::Acp, &[NEEDS_LOGIN]);
        let refused = fixture.request("actor_start", json!({"actor_id":actor.id,"by":"user"}));
        assert_eq!(
            refused.error.expect("credential refusal").code,
            "vibe_credentials_required"
        );
        let updated = fixture.request(
            "actor_update",
            json!({"actor_id":actor.id,"by":"user","patch":{"runtime_mode":"default","command":[]}}),
        );
        assert!(updated.error.is_none(), "{:?}", updated.error);
        let result = fixture.request("actor_list", json!({})).result;
        let row = &result["actors"][0];
        assert_eq!(row["runner_effective"], "pty");
        assert_eq!(row["runtime_confirmation_paused"], false);
        assert!(row["runtime_confirmation_pause_reason"].is_null());
    }

    #[test]
    fn omp_release_below_the_version_floor_does_not_create_a_session() {
        let (fixture, actor) =
            Fixture::unstarted(ActorRuntime::Omp, RuntimeMode::Acp, &["v3_old_omp_version"]);
        let error =
            local_headless::start(&fixture.home, &fixture.group, &actor).expect_err("version gate");
        assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
        assert!(error.to_string().contains(cccc_runtime::OMP_VERSION));
        let requests = fixture.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["method"], "initialize");
    }

    #[test]
    fn qoder_release_below_the_version_floor_does_not_create_a_session() {
        let (fixture, actor) = Fixture::unstarted(
            ActorRuntime::Qoder,
            RuntimeMode::Acp,
            &["v3_old_qoder_version"],
        );
        let error =
            local_headless::start(&fixture.home, &fixture.group, &actor).expect_err("version gate");
        assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
        assert!(error.to_string().contains(cccc_runtime::QODER_ACP_VERSION));
        let requests = fixture.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["method"], "initialize");
    }

    #[test]
    fn qoder_newer_stable_release_can_negotiate_the_same_protocol() {
        let fixture = Fixture::with_markers(ActorRuntime::Qoder, &["v3_new_qoder_version"]);
        assert!(local_headless::running(&fixture.group.group_id, "worker"));
        assert!(
            fixture
                .requests()
                .iter()
                .any(|request| request["method"] == "session/new")
        );
    }

    #[test]
    fn prepared_managed_input_stays_bound_to_its_validated_generation() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let fixture = Fixture::new();
        let actor = &fixture.group.actors[0];
        let generation = || {
            local_headless::registered_generation(&fixture.group.group_id, &actor.id)
                .expect("registered managed holder")
                .0
        };
        let old = generation();
        local_headless::stop(&fixture.group.group_id, &actor.id).expect("stop old holder");
        local_headless::start(&fixture.home, &fixture.group, actor).expect("start replacement");
        let current = generation();
        assert_ne!(current, old);
        let cancelled = AtomicBool::new(false);
        let started = AtomicBool::new(false);
        let event = Event::new("chat.message", &fixture.group.group_id);
        let submit = |generation| {
            local_headless::submit_prepared(
                &fixture.home,
                &fixture.group,
                actor,
                generation,
                std::slice::from_ref(&event),
                "GENERATION_BOUND_INPUT",
                &cancelled,
                &started,
            )
        };
        assert!(matches!(
            submit(&old),
            local_headless::BatchSubmission::Deferred
        ));
        assert!(!started.load(Ordering::Acquire));
        assert!(
            !fixture
                .requests()
                .iter()
                .any(|request| request.to_string().contains("GENERATION_BOUND_INPUT"))
        );

        assert!(matches!(
            submit(&current),
            local_headless::BatchSubmission::Accepted(_)
        ));
        assert!(started.load(Ordering::Acquire));
        assert_eq!(
            fixture
                .requests()
                .iter()
                .filter(|request| request.to_string().contains("GENERATION_BOUND_INPUT"))
                .count(),
            1
        );
    }

    fn isolated_opencode(test: &str) -> bool {
        if std::env::var_os("OPENCODE_ACTOR_FIXTURE_CHILD").is_some() {
            return false;
        }
        let temp = tempfile::tempdir().expect("isolated Actor launcher");
        let launcher = temp.path().join("cccc");
        std::fs::write(&launcher, "#!/bin/sh\nexit 1\n").expect("offline MCP launcher");
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700))
            .expect("launcher executable");
        let name =
            format!("ops::local_headless::supervisor_managed_tests::structured_admission::{test}");
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", &name, "--nocapture"])
            .env("OPENCODE_ACTOR_FIXTURE_CHILD", "1")
            .env("CCCC_LAUNCHER_PATH", launcher)
            .env("HOME", temp.path().join("home"))
            .env("CCCC_HOME", temp.path().join("cccc-home"))
            .env("CODEX_HOME", temp.path().join("codex"))
            .output()
            .expect("Actor fixture child");
        crate::ops::isolated_test::assert_one_passed(output, test);
        true
    }

    #[test]
    fn an_old_opencode_launcher_leaves_the_saved_conversation_ready_for_group_start() {
        if isolated_opencode(
            "an_old_opencode_launcher_leaves_the_saved_conversation_ready_for_group_start",
        ) {
            return;
        }
        let f = Fixture::with_runtime(ActorRuntime::Opencode);
        let stopped = f.request("group_stop", json!({"by":"user"}));
        assert!(stopped.ok, "{:?}", stopped.error);
        let receipt = || {
            crate::ops::runtime_session::snapshot(&f.home, &f.group.group_id, "worker")
                .expect("receipt")
                .expect("saved conversation")
        };
        let original = receipt();
        assert_eq!(original["provider_session_id"], "ses_chet_fixture");
        let root = f.temp.path().join("opencode-events");
        let marker = root.join("old-launcher");
        std::fs::write(&marker, "").expect("old OpenCode");
        let error = f
            .request("group_start", json!({"by":"user"}))
            .error
            .expect("no member started");
        assert_eq!(error.code, "actors_not_started");
        assert_eq!(
            error.details["failed_actors"],
            json!([{"actor_id":"worker","reason":"command_outdated"}])
        );
        assert_eq!(receipt(), original);
        assert!(!root.join("resumed").exists());
        std::fs::remove_file(marker).expect("update OpenCode");
        let started = f.request("group_start", json!({"by":"user"}));
        assert!(started.ok, "{:?}", started.error);
        assert!(started.result.get("failed_actors").is_none());
        assert_eq!(
            std::fs::read_to_string(root.join("resumed")).expect("resume"),
            "ses_chet_fixture"
        );
        assert_eq!(receipt()["captured_from"], "opencode_managed_session_load");
        assert_eq!(receipt()["status"], "usable");
    }

    #[test]
    fn opencode_actor_delivery_uses_ordinary_input_on_its_bound_session() {
        if isolated_opencode("opencode_actor_delivery_uses_ordinary_input_on_its_bound_session") {
            return;
        }
        let fixture = Fixture::with_runtime(ActorRuntime::Opencode);
        let event = fixture.send("OPENCODE_ACTOR_DELIVERY");
        fixture.wait(|| fixture.outcome(&event).as_deref() == Some("accepted"));
        let root = fixture.temp.path().join("opencode-events");
        let requests = std::fs::read_to_string(root.join("requests.jsonl"))
            .expect("HTTP admission trace")
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("request"))
            .collect::<Vec<_>>();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0]["sessionID"], "ses_chet_fixture");
        assert!(requests[0].get("delivery").is_none());
        assert!(
            requests[0]["text"]
                .as_str()
                .expect("Actor HTTP request text")
                .contains("OPENCODE_ACTOR_DELIVERY")
        );
        assert!(
            !root.join("terminal-inputs.jsonl").exists(),
            "Actor input uses HTTP, not its viewer"
        );
    }

    #[test]
    fn rejected_actor_admission_projects_a_safe_diagnostic_without_claiming_a_turn() {
        let fixture = Fixture::new();
        let event = fixture.send("REJECT_BEFORE_RECEIPT");
        fixture.wait(|| fixture.outcome(&event).as_deref() == Some("ambiguous"));
        let journal = fixture.journal();
        let failed = journal
            .iter()
            .find(|item| item["type"] == "headless.control.failed")
            .expect("pre-admission rejection must be visible in the existing execution journal");
        assert_eq!(failed["data"]["control_kind"], "input");
        assert_eq!(failed["data"]["status"], "unconfirmed");
        assert_eq!(failed["data"]["event_id"], event.id);
        assert_eq!(failed["data"]["source_event_ids"], json!([event.id]));
        let diagnostic = failed["data"]["error"]["message"]
            .as_str()
            .expect("safe diagnostic");
        assert!(
            diagnostic.contains("-32001"),
            "numeric RPC code must remain visible"
        );
        assert!(diagnostic.contains("Synthetic admission failure"));
        assert!(diagnostic.contains("[redacted]"));
        assert!(
            diagnostic.chars().count() <= 1600,
            "diagnostic remains bounded"
        );
        let projected = serde_json::to_string(&journal).expect("projected journal");
        assert!(
            !projected.contains(SECRET),
            "private launch value must not be published"
        );
        assert!(
            !projected.contains("-admission-credential"),
            "shorter private values must not expose a longer value's suffix"
        );
        assert!(!projected.contains("DO_NOT_PUBLISH_PROVIDER_DATA"));
        assert!(!projected.contains("jsonrpc"));
        assert!(!journal.iter().any(|item| matches!(
            item["type"].as_str(),
            Some("headless.turn.started" | "headless.turn.failed")
        )));
        let state = local_headless::structured_state(&fixture.group.group_id, "worker")
            .expect("retained owner");
        assert_eq!(state["running"], true);
        assert_eq!(state["working"], false);
        assert_eq!(
            actor_delivery::dispatch_unread(&fixture.home, &fixture.group, "worker"),
            0
        );
        assert_eq!(fixture.outcome(&event).as_deref(), Some("ambiguous"));
    }

    #[test]
    fn stopping_pending_actor_admission_does_not_report_provider_rejection() {
        let fixture = Fixture::new();
        let event = fixture.send("DELAY_RECEIPT");
        fixture.wait(|| {
            std::fs::read_to_string(fixture.temp.path().join("v3_requests.jsonl"))
                .is_ok_and(|frames| frames.contains("DELAY_RECEIPT"))
        });
        actor_delivery::shutdown_actor(&fixture.group.group_id, "worker");
        assert_eq!(fixture.outcome(&event).as_deref(), Some("ambiguous"));
        assert!(
            !fixture
                .journal()
                .iter()
                .any(|item| item["type"] == "headless.control.failed")
        );
        assert_eq!(
            actor_delivery::dispatch_unread(&fixture.home, &fixture.group, "worker"),
            0
        );
    }
    #[test]
    fn cancel_reaches_a_written_prompt_and_an_idle_cancel_keeps_the_session() {
        let fixture = Fixture::new();
        let group = fixture.group.group_id.clone();
        let generation =
            local_headless::structured_state(&group, "worker").expect("running")["generation"]
                .as_str()
                .expect("generation")
                .to_owned();
        let requests = || {
            std::fs::read_to_string(fixture.temp.path().join("v3_requests.jsonl"))
                .unwrap_or_default()
        };
        let working = || {
            local_headless::structured_state(&group, "worker").expect("running")["working"]
                .as_bool()
                .expect("working")
        };
        assert!(!working(), "an idle session offers no cancel");
        assert!(
            !local_headless::cancel_turn(&group, "worker", &generation).expect("idle cancel"),
            "an idle session has nothing to cancel"
        );
        let delayed = fixture.send("DELAY_RECEIPT");
        fixture.wait(|| requests().contains("DELAY_RECEIPT"));
        // The provider has reported nothing, yet the written prompt is shown as
        // work the cancel control can stop.
        fixture.wait(working);
        assert!(
            !fixture
                .journal()
                .iter()
                .any(|item| item["type"] == "headless.turn.started"),
            "the provider has not started the turn"
        );
        assert!(
            local_headless::cancel_turn(&group, "worker", &generation).expect("cancel"),
            "a written prompt is cancellable before the provider reports it started"
        );
        fixture.wait(|| requests().contains("session/cancel"));
        // The provider ends it as cancelled: delivered, then cancelled, as a
        // started turn's cancel is recorded.
        fixture.wait(|| fixture.outcome(&delayed).as_deref() == Some("accepted"));
        fixture.wait(|| {
            fixture
                .journal()
                .iter()
                .any(|item| item["type"] == "headless.turn.cancelled")
        });
        fixture.wait(|| !working());
        let next = fixture.send("AFTER_CANCEL");
        fixture.wait(|| fixture.outcome(&next).as_deref() == Some("accepted"));
        let state = local_headless::structured_state(&group, "worker").expect("same owner");
        assert_eq!(state["running"], true);
        assert_eq!(state["generation"], generation.as_str());
    }

    /// A requested cancel alone does not confirm that a turn was cancelled. An
    /// error or a missing stop reason after it fails the turn with that reason;
    /// an end_turn answer stays cancelled, because some agents answer a cancel
    /// that way.
    #[test]
    fn a_cancel_records_an_error_or_missing_stop_reason_as_a_failure() {
        for (prompt, kind, reason) in [
            (
                "KEEP_OPEN UNKNOWN_AFTER_CANCEL",
                "headless.turn.failed",
                Some("unknown_execution"),
            ),
            (
                "KEEP_OPEN EMPTY_AFTER_CANCEL",
                "headless.turn.failed",
                Some("without a stop reason"),
            ),
            (
                "KEEP_OPEN END_AFTER_CANCEL",
                "headless.turn.cancelled",
                None,
            ),
        ] {
            let fixture = Fixture::new();
            let group = fixture.group.group_id.clone();
            let generation =
                local_headless::structured_state(&group, "worker").expect("running")["generation"]
                    .as_str()
                    .expect("generation")
                    .to_owned();
            let event = fixture.send(prompt);
            fixture.wait(|| fixture.outcome(&event).as_deref() == Some("accepted"));
            assert!(
                local_headless::cancel_turn(&group, "worker", &generation).expect("cancel"),
                "{prompt}: the open turn is cancellable"
            );
            fixture.wait(|| fixture.journal().iter().any(|item| item["type"] == kind));
            let journal = fixture.journal();
            let settled: Vec<_> = journal
                .iter()
                .filter_map(|item| item["type"].as_str())
                .filter(|kind| {
                    matches!(
                        *kind,
                        "headless.turn.failed"
                            | "headless.turn.cancelled"
                            | "headless.turn.completed"
                    )
                })
                .collect();
            assert_eq!(settled, [kind], "{prompt}: settled once, as {kind}");
            if let Some(reason) = reason {
                let failed = journal
                    .iter()
                    .find(|item| item["type"] == kind)
                    .expect("failed turn");
                assert!(
                    failed["data"]["error"]
                        .as_str()
                        .is_some_and(|error| error.contains(reason)),
                    "{prompt}: the provider's reason is kept: {failed}"
                );
            }
            let next = fixture.send("AFTER_CANCEL");
            fixture.wait(|| fixture.outcome(&next).as_deref() == Some("accepted"));
        }
    }

    /// Hermes finishes a turn in its shared gateway after the client closes,
    /// so stop must cancel it first and record what it observed. Only the
    /// prompt's own stopReason proves it ended; an error leaves it unknown.
    #[test]
    fn stopping_hermes_cancels_its_open_turn_before_closing_the_client() {
        for (prompt, expected) in [
            ("DELAY_RECEIPT", "settled"),
            ("KEEP_OPEN", "settled"),
            ("DELAY_RECEIPT IGNORE_CANCEL", "interrupt_requested"),
            ("DELAY_RECEIPT UNKNOWN_AFTER_CANCEL", "interrupt_requested"),
            ("KEEP_OPEN UNKNOWN_AFTER_CANCEL", "interrupt_requested"),
        ] {
            let fixture = Fixture::with_runtime(ActorRuntime::Hermes);
            let group = fixture.group.group_id.clone();
            let requests = || {
                std::fs::read_to_string(fixture.temp.path().join("v3_requests.jsonl"))
                    .unwrap_or_default()
            };
            fixture.send(prompt);
            fixture.wait(|| requests().contains(prompt));
            actor_delivery::shutdown_actor(&group, "worker");
            let started = Instant::now();
            local_headless::stop(&group, "worker").expect("stop Hermes");
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "{prompt}: stop is bounded"
            );
            assert!(
                requests().contains("session/cancel"),
                "{prompt}: cancel before close"
            );
            let journal = fixture.journal();
            let stopped = journal
                .iter()
                .rfind(|item| item["type"] == "headless.session.stopped")
                .expect("stopped event");
            assert_eq!(stopped["data"]["interrupt"]["acp"], expected, "{prompt}");
            assert!(
                stopped["data"]["interrupt"].get("terminal").is_none(),
                "{prompt}: an ACP-mode member has no terminal"
            );
        }
    }

    /// A Hermes profile without a provider advertises only its own setup. The
    /// member's terminal runs it while messages wait; when it exits the member
    /// connects once, opens its own terminal and gets them.
    #[test]
    fn hermes_first_setup_runs_in_the_member_terminal_and_connects_once_it_exits() {
        let fixture = Fixture::build(
            ActorRuntime::Hermes,
            RuntimeMode::Default,
            &["v3_setup_needed"],
        );
        let group = fixture.group.group_id.clone();
        let root = fixture.temp.path().to_path_buf();
        fixture.wait(|| !fixture.setup_runs().is_empty());
        assert_eq!(fixture.setup_runs(), [json!(["acp", "--setup"])]);
        assert!(local_headless::confirmation_terminal_owns(&group, "worker").expect("owner"));
        assert!(local_headless::confirmation_pending_active(&group, "worker").expect("recovery"));
        assert!(!local_headless::running(&group, "worker"));
        let event = fixture.send("AFTER_SETUP");
        std::fs::write(root.join("v3_setup_finish"), "").expect("finish the setup");
        fixture.wait(|| fixture.outcome(&event).as_deref() == Some("accepted"));
        assert!(local_headless::running(&group, "worker"));
        fixture.wait(|| root.join("v3_viewer_ready").exists());
        let requests = fixture.requests();
        // One session refused before the setup, one created after it.
        assert_eq!(
            requests
                .iter()
                .filter(|request| request["method"] == "session/new")
                .count(),
            2
        );
        assert!(
            !requests
                .iter()
                .any(|request| request["method"] == "session/prompt")
        );
        let prompt: Value = cccc_core::fs::read_json(&root.join("v3_gateway_prompt.json"))
            .expect("delivery through Gateway after setup");
        assert!(
            prompt["text"]
                .as_str()
                .expect("input")
                .contains("AFTER_SETUP")
        );
        assert_eq!(fixture.setup_runs().len(), 1);
        assert!(!local_headless::confirmation_paused(&group, "worker").expect("pause"));
    }

    /// A setup left without a provider gets one connection attempt and no
    /// second setup; automatic starts then wait for the user's own start.
    #[test]
    fn a_hermes_setup_left_without_a_provider_waits_for_the_user_to_start_again() {
        let fixture = Fixture::build(
            ActorRuntime::Hermes,
            RuntimeMode::Default,
            &["v3_setup_needed", "v3_setup_quit"],
        );
        let group = fixture.group.group_id.clone();
        fixture.wait(|| !fixture.setup_runs().is_empty());
        std::fs::write(fixture.temp.path().join("v3_setup_finish"), "").expect("leave setup");
        fixture.wait(|| local_headless::confirmation_paused(&group, "worker").expect("pause"));
        fixture.wait(|| {
            !local_headless::confirmation_pending_active(&group, "worker").expect("recovery")
        });
        assert!(!local_headless::running(&group, "worker"));
        assert_eq!(
            fixture
                .requests()
                .iter()
                .filter(|request| request["method"] == "session/new")
                .count(),
            2
        );
        assert_eq!(fixture.setup_runs().len(), 1);
        assert!(fixture.journal().iter().any(|item| {
            item["type"] == "headless.session.exited"
                && item["data"]["reason"] == "interactive_confirmation_ended"
        }));
        let actor = fixture.group.actors[0].clone();
        let paused = local_headless::start(&fixture.home, &fixture.group, &actor)
            .expect_err("automatic starts wait");
        assert_eq!(paused.kind(), std::io::ErrorKind::WouldBlock);
        local_headless::retry_confirmation(&group, "worker").expect("the user's start");
        local_headless::start(&fixture.home, &fixture.group, &actor).expect("setup again");
        fixture.wait(|| fixture.setup_runs().len() == 2);
    }

    /// Without a terminal there is nowhere to run the setup: the start fails
    /// and names it.
    #[test]
    fn hermes_in_acp_mode_names_its_setup_without_opening_a_terminal() {
        let (fixture, actor) =
            Fixture::unstarted(ActorRuntime::Hermes, RuntimeMode::Acp, &["v3_setup_needed"]);
        let error = local_headless::start(&fixture.home, &fixture.group, &actor)
            .expect_err("no provider yet");
        let message = error.to_string();
        assert!(
            message.contains("acp --setup") && message.contains("storage_unavailable"),
            "{message}"
        );
        assert!(
            cccc_runtime::status(&fixture.group.group_id, "worker")
                .map_or(true, |status| !status.running)
        );
        assert!(fixture.setup_runs().is_empty());
    }

    /// The terminal and Gateway use the same session from the ACP bootstrap.
    #[test]
    fn hermes_default_connects_its_gateway_and_terminal_to_the_bootstrapped_session() {
        let fixture = Fixture::build(ActorRuntime::Hermes, RuntimeMode::Default, &[]);
        let group = fixture.group.group_id.clone();
        let state = local_headless::structured_state(&group, "worker").expect("managed Hermes");
        assert_eq!(state["runner"], "pty");
        assert_eq!(state["runtime_mode"], "default");
        let viewer = cccc_runtime::status(&group, "worker").expect("Hermes terminal");
        assert!(viewer.running);
        fixture.wait(|| fixture.temp.path().join("v3_viewer_ready").exists());
        let process: Value = serde_json::from_slice(
            &std::fs::read(fixture.temp.path().join("v3_viewer_process.json"))
                .expect("viewer process observation"),
        )
        .expect("viewer process record");
        assert_eq!(
            process["pid"].as_u64(),
            Some(u64::from(viewer.pid.expect("viewer pid")))
        );
        let args: Vec<String> =
            serde_json::from_value(process["argv"].clone()).expect("actual viewer arguments");
        assert!(args.iter().any(|arg| arg == "--tui"), "{args:?}");
        assert!(!args.iter().any(|arg| arg == "--yolo"), "{args:?}");
        let resume = args
            .iter()
            .position(|arg| arg == "--resume")
            .expect("the terminal resumes the member session");

        let event = fixture.send("THROUGH_GATEWAY");
        fixture.wait(|| fixture.outcome(&event).as_deref() == Some("accepted"));
        let prompt: Value =
            cccc_core::fs::read_json(&fixture.temp.path().join("v3_gateway_prompt.json"))
                .expect("delivered through Gateway");
        assert_eq!(args[resume + 1], prompt["session_id"].as_str().expect("id"));
        assert!(
            prompt["text"]
                .as_str()
                .expect("input")
                .contains("THROUGH_GATEWAY")
        );
        assert!(
            !fixture
                .requests()
                .iter()
                .any(|request| request["method"] == "session/prompt")
        );
        fixture.wait(|| {
            fixture
                .journal()
                .iter()
                .any(|row| row["type"] == "headless.turn.completed")
        });
        let journal = fixture.journal();
        assert_eq!(
            journal
                .iter()
                .filter(|row| row["type"] == "headless.turn.started")
                .count(),
            1
        );
        assert!(
            !journal
                .iter()
                .any(|row| row.to_string().contains("TERMINAL_ONLY"))
        );

        actor_delivery::shutdown_actor(&group, "worker");
        local_headless::stop(&group, "worker").expect("stop");
        assert!(
            cccc_runtime::status(&group, "worker").map_or(true, |status| !status.running),
            "stop closes the terminal"
        );
        // The Gateway prompt finished; the terminal gets Ctrl+C for any turn
        // typed there, and CCCC records only that it asked.
        let journal = fixture.journal();
        let stopped = journal
            .iter()
            .rfind(|item| item["type"] == "headless.session.stopped")
            .expect("stopped event");
        assert_eq!(
            stopped["data"]["interrupt"],
            serde_json::json!({"terminal":"requested"})
        );
    }

    #[test]
    fn hermes_reports_a_terminal_typed_turn_as_work_without_owning_it() {
        let fixture = Fixture::build(
            ActorRuntime::Hermes,
            RuntimeMode::Default,
            &["v3_gateway_native_turn"],
        );
        let group = fixture.group.group_id.clone();
        let status = || local_headless::status(&group, "worker").expect("running");
        let cancellable = || {
            local_headless::structured_state(&group, "worker").expect("running")["working"]
                .as_bool()
                .expect("working")
        };
        // Hermes runs a turn typed in its terminal: the member shows as working
        // and a Mail notice waits, but CCCC owns no task it could cancel.
        fixture.wait(|| status().status == "working");
        let working = status();
        assert!(working.task_id.is_none());
        assert!(!cancellable(), "a typed turn is not CCCC's to cancel");
        assert!(!local_headless::ready_for_mail_notice(&group, "worker"));

        std::fs::write(
            fixture.temp.path().join("v3_gateway_native_turn_release"),
            "",
        )
        .expect("finish the typed turn");
        fixture.wait(|| status().status == "idle");
        // Each change carries its own time, so views ordering updates by time
        // do not keep showing the earlier state.
        let at = |state: &local_headless::HeadlessStatus| {
            chrono::DateTime::parse_from_rfc3339(&state.updated_at).expect("status time")
        };
        assert!(at(&status()) > at(&working), "{working:?}");
        assert!(local_headless::ready_for_mail_notice(&group, "worker"));
        assert!(!cancellable());

        // CCCC submitted nothing and recorded no turn of its own.
        assert!(
            !fixture
                .temp
                .path()
                .join("v3_gateway_requests.jsonl")
                .exists()
        );
        assert!(
            !fixture
                .journal()
                .iter()
                .any(|row| row["type"] == "headless.turn.started")
        );
        local_headless::stop(&group, "worker").expect("stop");
    }

    /// Work sent while a turn runs is delivered once, soon after the turn ends.
    #[test]
    fn work_sent_during_a_turn_is_accepted_once_with_few_receipts() {
        let fixture = Fixture::with_runtime(ActorRuntime::Hermes);
        let group = fixture.group.group_id.clone();
        let state = || local_headless::structured_state(&group, "worker").expect("running");
        let generation = state()["generation"]
            .as_str()
            .expect("generation")
            .to_owned();
        let open = fixture.send("KEEP_OPEN");
        fixture.wait(|| fixture.outcome(&open).as_deref() == Some("accepted"));
        fixture.wait(|| state()["working"] == true);

        let first = fixture.send("FIRST_DURING_TURN");
        std::thread::sleep(Duration::from_millis(600));
        let second = fixture.send("SECOND_DURING_TURN");
        std::thread::sleep(Duration::from_millis(600));
        for event in [&first, &second] {
            assert_ne!(fixture.outcome(event).as_deref(), Some("accepted"));
        }
        assert!(local_headless::cancel_turn(&group, "worker", &generation).expect("end the turn"));
        let deadline = Instant::now() + Duration::from_secs(12);
        while [&first, &second]
            .iter()
            .any(|event| fixture.outcome(event).as_deref() != Some("accepted"))
        {
            assert!(Instant::now() < deadline, "delivery after the turn");
            std::thread::sleep(Duration::from_millis(20));
        }

        let store = GroupStore::new(fixture.home.clone()).expect("store");
        let rows = cccc_core::ledger::read_all(&store.ledger_path(&group).expect("ledger"))
            .expect("read ledger");
        for event in [&first, &second] {
            let states = rows
                .iter()
                .filter(|row| {
                    row.kind == "runtime.delivery" && row.data["source_event_id"] == event.id
                })
                .map(|row| row.data["state"].as_str().expect("state"))
                .collect::<Vec<_>>();
            assert_eq!(
                states.iter().filter(|state| **state == "accepted").count(),
                1,
                "{states:?}"
            );
            assert!(states.len() <= 6, "{states:?}");
        }
        let prompts = fixture
            .requests()
            .iter()
            .filter(|request| request["method"] == "session/prompt")
            .map(Value::to_string)
            .collect::<String>();
        for text in ["FIRST_DURING_TURN", "SECOND_DURING_TURN"] {
            assert_eq!(prompts.matches(text).count(), 1, "{text}");
        }
    }

    #[test]
    fn hermes_permissions_follow_the_owned_execution_and_its_one_time_policy() {
        for allow_once in [false, true] {
            let (fixture, mut actor) = Fixture::unstarted(
                ActorRuntime::Hermes,
                RuntimeMode::Default,
                &["v3_gateway_permissions"],
            );
            if allow_once {
                actor.command.push("--yolo".into());
            }
            local_headless::start(&fixture.home, &fixture.group, &actor).expect("Hermes");
            let group = &fixture.group.group_id;
            let event = fixture.send("ASK_FOR_ONE_APPROVAL");
            fixture.wait(|| fixture.outcome(&event).as_deref() == Some("accepted"));
            let log = fixture.temp.path().join("v3_gateway_approvals.jsonl");
            if !allow_once {
                let state =
                    || local_headless::structured_state(group, "worker").expect("Hermes state");
                fixture.wait(|| {
                    state()["permissions"]
                        .as_array()
                        .is_some_and(|value| !value.is_empty())
                });
                assert_eq!(
                    state()["permissions"],
                    json!([{
                        "request_id":"fixture-approval", "kind":"permission", "title":"Fixture action",
                    }])
                );
                assert!(
                    !log.exists(),
                    "interactive runs wait for the user to answer"
                );
                let state = state();
                let generation = state["generation"].as_str().expect("generation");
                local_headless::respond_interaction(
                    group,
                    "worker",
                    generation,
                    "fixture-approval",
                    json!({"allow":false}),
                )
                .expect("deny this approval");
            }
            fixture.wait(|| {
                fixture
                    .journal()
                    .iter()
                    .any(|row| row["type"] == "headless.turn.completed")
            });
            let frames: Vec<Value> = std::fs::read_to_string(log)
                .expect("approval sent")
                .lines()
                .map(|line| serde_json::from_str(line).expect("approval shape"))
                .collect();
            assert_eq!(
                frames.len(),
                1,
                "a native turn's approval is never answered by CCCC"
            );
            assert_eq!(frames[0]["prompt_id"], "fixture-approval");
            assert_eq!(frames[0]["execution_generation"], 2);
            assert_eq!(
                frames[0]["choice"],
                if allow_once { "once" } else { "deny" }
            );
        }
    }

    #[test]
    fn hermes_recovers_an_unanswered_submission_without_replaying_it() {
        for (fault, confirmed) in [
            (None, true),
            (Some("v3_gateway_foreign_receipt"), false),
            (Some("v3_gateway_stale_receipt"), false),
        ] {
            let markers = ["v3_gateway_lose_response"]
                .into_iter()
                .chain(fault)
                .collect::<Vec<_>>();
            let fixture = Fixture::build(ActorRuntime::Hermes, RuntimeMode::Default, &markers);
            let event = fixture.send("LOSE_SUBMISSION_RESPONSE");
            fixture.wait(|| {
                fixture.outcome(&event).as_deref()
                    == Some(if confirmed { "accepted" } else { "ambiguous" })
            });
            if confirmed {
                fixture.wait(|| {
                    fixture
                        .journal()
                        .iter()
                        .any(|row| row["type"] == "headless.turn.completed")
                });
            } else {
                assert!(
                    fixture
                        .journal()
                        .iter()
                        .any(|row| row["type"] == "headless.control.failed"
                            && row["data"]["status"] == "unconfirmed")
                );
                assert!(
                    !fixture
                        .journal()
                        .iter()
                        .any(|row| row["type"] == "headless.turn.started")
                );
            }
            assert_eq!(
                std::fs::read_to_string(fixture.temp.path().join("v3_gateway_requests.jsonl"))
                    .expect("submitted prompt")
                    .lines()
                    .count(),
                1
            );
        }
    }

    /// A Hermes that stopped reading leaves the protocol loop blocked on its
    /// write; stop must still end within its deadlines and say the cancel was
    /// never confirmed.
    #[test]
    fn stopping_a_hermes_that_stopped_reading_is_bounded_and_unconfirmed() {
        let fixture = Fixture::with_markers(ActorRuntime::Hermes, &["v3_stall_stdin"]);
        let group = fixture.group.group_id.clone();
        // 480 KiB exceeds Darwin's 64 KiB pipe while leaving room for the ACP
        // JSON envelope below 1 MiB instead of relying on an oversized frame.
        let event = fixture.send(&"STALLED PROMPT ".repeat(32 * 1024));
        fixture.wait(|| fixture.outcome(&event).as_deref() == Some("claimed"));
        // The prompt write cannot finish; give it time to fill the pipe.
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(fixture.outcome(&event).as_deref(), Some("claimed"));
        // A prompt still being written is nothing a cancel could reach yet.
        assert_eq!(
            local_headless::structured_state(&group, "worker").expect("running")["working"],
            false
        );
        actor_delivery::shutdown_actor(&group, "worker");
        let started = Instant::now();
        local_headless::stop(&group, "worker").expect("stop a stalled Hermes");
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "stop is bounded"
        );
        let journal = fixture.journal();
        let stopped = journal
            .iter()
            .rfind(|item| item["type"] == "headless.session.stopped")
            .expect("stopped event");
        assert_eq!(stopped["data"]["interrupt"]["acp"], "unconfirmed");
    }

    #[test]
    fn stopping_an_idle_or_other_acp_session_records_no_interrupt() {
        for runtime in [ActorRuntime::Hermes, ActorRuntime::Kiro] {
            let fixture = Fixture::with_runtime(runtime);
            let group = fixture.group.group_id.clone();
            if runtime == ActorRuntime::Kiro {
                fixture.send("DELAY_RECEIPT");
                fixture.wait(|| {
                    std::fs::read_to_string(fixture.temp.path().join("v3_requests.jsonl"))
                        .unwrap_or_default()
                        .contains("DELAY_RECEIPT")
                });
                actor_delivery::shutdown_actor(&group, "worker");
            }
            local_headless::stop(&group, "worker").expect("stop");
            let requests = std::fs::read_to_string(fixture.temp.path().join("v3_requests.jsonl"))
                .unwrap_or_default();
            assert!(!requests.contains("session/cancel"), "{runtime:?}");
            let journal = fixture.journal();
            let stopped = journal
                .iter()
                .rfind(|item| item["type"] == "headless.session.stopped")
                .expect("stopped event");
            assert!(stopped["data"].get("interrupt").is_none(), "{runtime:?}");
        }
    }

    /// A Hermes terminal that stopped reading, with input already blocked in
    /// it, cannot hold up stop: the Ctrl+C gets a bounded time, is recorded as
    /// unconfirmed, and the terminal is closed anyway.
    #[test]
    fn stopping_hermes_is_bounded_when_its_terminal_stopped_reading() {
        let fixture = Fixture::build(ActorRuntime::Hermes, RuntimeMode::Default, &[]);
        let group = fixture.group.group_id.clone();
        assert!(
            cccc_runtime::status(&group, "worker")
                .expect("terminal")
                .running
        );
        fixture.wait(|| fixture.temp.path().join("v3_viewer_ready").exists());
        let filler = {
            let group = group.clone();
            std::thread::spawn(move || cccc_runtime::write(&group, "worker", &vec![b'x'; 1 << 20]))
        };
        // The terminal reads nothing: the queue fills and the filler keeps
        // holding the terminal's input.
        std::thread::sleep(Duration::from_millis(300));
        assert!(!filler.is_finished(), "input is blocked before stop");
        actor_delivery::shutdown_actor(&group, "worker");
        let (stopped_tx, stopped_rx) = std::sync::mpsc::channel();
        let stopping = group.clone();
        std::thread::spawn(move || {
            let _ = stopped_tx.send(local_headless::stop(&stopping, "worker"));
        });
        stopped_rx
            .recv_timeout(Duration::from_secs(8))
            .expect("stop is bounded")
            .expect("stop");
        assert!(
            cccc_runtime::status(&group, "worker").map_or(true, |status| !status.running),
            "stop closes the terminal"
        );
        let journal = fixture.journal();
        let stopped = journal
            .iter()
            .rfind(|item| item["type"] == "headless.session.stopped")
            .expect("stopped event");
        assert_eq!(
            stopped["data"]["interrupt"],
            serde_json::json!({"terminal":"unconfirmed"})
        );
    }

    /// A turn typed in Hermes's own terminal reaches this client only as
    /// session activity. Hermes cancels only this client's prompts, so stop
    /// leaves that turn to the terminal and records no ACP evidence for it.
    #[test]
    fn stopping_hermes_leaves_a_terminal_typed_turn_to_the_terminal() {
        let fixture = Fixture::with_markers(ActorRuntime::Hermes, &["v3_terminal_turns"]);
        let group = fixture.group.group_id.clone();
        std::fs::write(fixture.temp.path().join("v3_type_in_terminal"), "")
            .expect("type a turn in the terminal");
        fixture.wait(|| {
            fixture
                .journal()
                .iter()
                .any(|item| item["type"] == "headless.turn.started")
        });
        local_headless::stop(&group, "worker").expect("stop");
        let requests = std::fs::read_to_string(fixture.temp.path().join("v3_requests.jsonl"))
            .unwrap_or_default();
        assert!(!requests.contains("session/cancel"));
        let journal = fixture.journal();
        let stopped = journal
            .iter()
            .rfind(|item| item["type"] == "headless.session.stopped")
            .expect("stopped event");
        assert!(stopped["data"].get("interrupt").is_none());
    }

    #[test]
    fn instruction_change_before_first_delivery_is_retried_after_unconfirmed_admission() {
        let fixture = Fixture::new();
        std::fs::write(
            fixture.temp.path().join("AGENTS.md"),
            "updated instructions",
        )
        .expect("update instruction file");

        let uncertain = fixture.send("REJECT_BEFORE_RECEIPT");
        fixture.wait(|| fixture.outcome(&uncertain).as_deref() == Some("ambiguous"));
        let accepted = fixture.send("AFTER_UNCONFIRMED_ADMISSION");
        fixture.wait(|| fixture.outcome(&accepted).as_deref() == Some("accepted"));
        let later = fixture.send("AFTER_CONFIRMED_ADMISSION");
        fixture.wait(|| fixture.outcome(&later).as_deref() == Some("accepted"));

        let requests = std::fs::read_to_string(fixture.temp.path().join("v3_requests.jsonl"))
            .expect("fixture requests");
        let prompts = requests
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("request"))
            .filter(|request| request["method"] == "session/prompt")
            .filter_map(|request| {
                request["params"]["prompt"][0]["text"]
                    .as_str()
                    .map(str::to_owned)
            })
            .collect::<Vec<_>>();
        let prompt = |needle: &str| {
            prompts
                .iter()
                .find(|text| text.contains(needle))
                .unwrap_or_else(|| panic!("missing prompt: {needle}"))
        };
        assert!(prompt("REJECT_BEFORE_RECEIPT").contains("INSTRUCTION FILES CHANGED"));
        assert!(prompt("AFTER_UNCONFIRMED_ADMISSION").contains("INSTRUCTION FILES CHANGED"));
        assert!(!prompt("AFTER_CONFIRMED_ADMISSION").contains("INSTRUCTION FILES CHANGED"));
    }
}

#[cfg(target_os = "linux")]
mod launch_lifetime {
    use super::super::run_managed_launch;
    use cccc_runtime::OwnedProcessTree;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    const FIXTURE_ENV: &str = "CCCC_TEST_MANAGED_PARENT_DEATH";
    const FIXTURE_TEST: &str =
        "ops::local_headless::supervisor_managed_tests::launch_lifetime::parent_bound_child";

    #[test]
    fn parent_bound_child() {
        if std::env::var_os(FIXTURE_ENV).is_none() {
            return;
        }
        nix::sys::prctl::set_pdeathsig(nix::sys::signal::Signal::SIGTERM)
            .expect("bind fixture to its spawning thread, like Grok ACP");
        println!("\nCCCC_CHILD_READY");
        for line in std::io::stdin().lock().lines() {
            match line.expect("fixture input").as_str() {
                "ping" => println!("CCCC_CHILD_PONG"),
                "stop" => return,
                other => panic!("unexpected fixture input: {other}"),
            }
        }
    }

    struct Probe {
        child: Child,
        tree: OwnedProcessTree,
        lines: Receiver<String>,
    }

    impl Probe {
        fn spawn() -> std::io::Result<Self> {
            let (mut child, tree) = OwnedProcessTree::spawn(
                Command::new(std::env::current_exe()?)
                    .args(["--exact", FIXTURE_TEST, "--nocapture"])
                    .env(FIXTURE_ENV, "1")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped()),
            )?;
            let stdout = child.stdout.take().expect("fixture stdout");
            let (sender, lines) = mpsc::channel();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if sender.send(line).is_err() {
                        break;
                    }
                }
            });
            let probe = Self { child, tree, lines };
            probe.expect_line("CCCC_CHILD_READY");
            Ok(probe)
        }

        fn expect_line(&self, expected: &str) {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                let line = self
                    .lines
                    .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                    .expect("managed child must remain connected after the launch caller exits");
                if line == expected {
                    return;
                }
            }
        }

        fn send(&mut self, line: &str) {
            writeln!(self.child.stdin.as_mut().expect("fixture stdin"), "{line}")
                .expect("managed child must accept input after the launch caller exits");
        }
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            let _ = self.tree.terminate();
            let _ = self.child.wait();
        }
    }

    #[test]
    fn managed_process_survives_its_launch_caller_and_still_stops() {
        for inside_async_runtime in [false, true] {
            let mut probe = std::thread::spawn(move || {
                let launch = || {
                    run_managed_launch(async {
                        // Spawning after an await must also use a daemon-lifetime thread.
                        tokio::time::sleep(Duration::from_millis(1)).await;
                        Probe::spawn()
                    })
                    .expect("launch managed child")
                };
                if inside_async_runtime {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("caller runtime")
                        .block_on(async { launch() })
                } else {
                    launch()
                }
            })
            .join()
            .expect("launch caller exits");
            probe.send("ping");
            probe.expect_line("CCCC_CHILD_PONG");
            probe.send("stop");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(status) = probe
                    .tree
                    .try_wait(|| probe.child.try_wait())
                    .expect("poll stopped child")
                {
                    assert!(status.success(), "explicit stop must complete normally");
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "managed child failed to stop"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

#[test]
fn terminal_handoff_evidence_distinguishes_zero_byte_deferral_from_partial_write_uncertainty() {
    use super::BatchSubmission;
    use super::supervisor::{classify_terminal_handoff, reconcile_owner_submission};
    use cccc_runtime::{PtyHandoff, PtyHandoffReason, RuntimeError};
    use std::sync::atomic::{AtomicBool, Ordering};

    let io_err = || {
        PtyHandoffReason::Runtime(RuntimeError::Io(std::io::Error::from(
            std::io::ErrorKind::BrokenPipe,
        )))
    };

    // 1. Non-owner, >=1 byte written before I/O failure (cancelled stays false):
    //    must settle Unconfirmed with started=true and never trigger a second write.
    let started = AtomicBool::new(false);
    let mut attempts = 0;
    let mut final_outcome = BatchSubmission::Deferred;
    for _ in 0..3 {
        attempts += 1;
        final_outcome = classify_terminal_handoff(&started, || PtyHandoff::Uncertain(io_err()));
        if final_outcome != BatchSubmission::Deferred {
            break;
        }
    }
    assert_eq!(attempts, 1, "partial write must never auto-retry");
    assert_eq!(final_outcome, BatchSubmission::Unconfirmed);
    assert!(started.load(Ordering::Acquire));
    assert_eq!(
        reconcile_owner_submission(Some(final_outcome), started.load(Ordering::Acquire)),
        BatchSubmission::Unconfirmed
    );

    // 2. 0-byte NotWritten: resets started=false and stays Deferred on both non-owner
    //    and Unix owner reconciliation, allowing the next attempt to deliver once.
    let started = AtomicBool::new(false);
    let first = classify_terminal_handoff(&started, || PtyHandoff::NotWritten(io_err()));
    assert_eq!(first, BatchSubmission::Deferred);
    assert!(
        !started.load(Ordering::Acquire),
        "0-byte NotWritten must reset started so Unix owner does not misclassify it as Unconfirmed"
    );
    assert_eq!(
        reconcile_owner_submission(Some(first), started.load(Ordering::Acquire)),
        BatchSubmission::Deferred
    );

    let second = classify_terminal_handoff(&started, || PtyHandoff::Accepted);
    assert_eq!(
        second,
        BatchSubmission::Accepted(Some(
            cccc_contracts::event::DeliveryEvidence::TerminalWritten
        ))
    );
    assert!(started.load(Ordering::Acquire));
    assert_eq!(
        reconcile_owner_submission(Some(second), started.load(Ordering::Acquire)),
        BatchSubmission::Accepted(Some(
            cccc_contracts::event::DeliveryEvidence::TerminalWritten
        ))
    );

    let held = classify_terminal_handoff(&started, || {
        PtyHandoff::NotWritten(PtyHandoffReason::StartupInputPending)
    });
    assert_eq!(held, BatchSubmission::ViewerHeld);
    assert!(!started.load(Ordering::Acquire));
    #[cfg(unix)]
    assert_eq!(
        held.owner_result(false),
        serde_json::json!({"backend":"managed","outcome":"Deferred","started":false})
    );

    // 3. Conservative owner guard: Deferred paired with started=true still upgrades to Unconfirmed.
    assert_eq!(
        reconcile_owner_submission(Some(BatchSubmission::Deferred), true),
        BatchSubmission::Unconfirmed
    );
}

#[cfg(unix)]
#[test]
fn managed_terminal_submit_key_io_error_after_payload_is_unconfirmed_without_retry() {
    use super::BatchSubmission;
    use super::supervisor::{reconcile_owner_submission, submit_managed_terminal_input};
    use cccc_contracts::ActorSubmit;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir().expect("isolated pty fixture");
    let ready = temp.path().join("ready");
    let out = temp.path().join("out");
    let group_id = format!("g_partial_pty_{}", std::process::id());
    let mut actor = Actor::new("managed-viewer");
    actor.runtime = ActorRuntime::Custom;
    actor.submit = ActorSubmit::Enter;

    // 0-byte control: before any PTY exists, submission defers with started=false.
    let cancelled = AtomicBool::new(false);
    let started = AtomicBool::new(false);
    let absent = submit_managed_terminal_input(&group_id, &actor, "hello", &cancelled, &started);
    assert_eq!(absent, BatchSubmission::Deferred);
    assert!(!started.load(Ordering::Acquire));
    assert_eq!(
        reconcile_owner_submission(Some(absent), started.load(Ordering::Acquire)),
        BatchSubmission::Deferred
    );

    // Real PTY that reads the 5-byte payload then exits before the submit key is written,
    // forcing a post-payload I/O failure while cancelled stays false.
    let mut env = std::collections::BTreeMap::new();
    env.insert("READY".into(), ready.to_string_lossy().into_owned());
    env.insert("OUT".into(), out.to_string_lossy().into_owned());
    cccc_runtime::start(cccc_runtime::LaunchSpec {
        group_id: group_id.clone(),
        actor_id: actor.id.clone(),
        runner: RunnerKind::Pty,
        command: vec![
            "sh".into(),
            "-c".into(),
            "stty raw -echo; touch \"$READY\"; dd bs=1 count=5 of=\"$OUT\" 2>/dev/null; exit 0"
                .into(),
        ],
        cwd: temp.path().into(),
        env,
        cols: 80,
        rows: 24,
    })
    .expect("start real pty");
    struct Cleanup(String, String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = cccc_runtime::stop(&self.0, &self.1);
        }
    }
    let _cleanup = Cleanup(group_id.clone(), actor.id.clone());

    let deadline = Instant::now() + Duration::from_secs(3);
    while !ready.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(ready.exists(), "pty fixture did not become ready");

    // 0-byte pre-write rejection on a live PTY (empty trimmed input -> NotWritten):
    // started resets to false so owner reconciliation keeps Deferred.
    let pre_write = submit_managed_terminal_input(&group_id, &actor, "\r\n", &cancelled, &started);
    assert_eq!(pre_write, BatchSubmission::Deferred);
    assert!(!started.load(Ordering::Acquire));
    assert_eq!(
        reconcile_owner_submission(Some(pre_write), started.load(Ordering::Acquire)),
        BatchSubmission::Deferred
    );

    // Payload is written and received, then submit-key write fails after process exit.
    let outcome = submit_managed_terminal_input(&group_id, &actor, "hello", &cancelled, &started);
    assert!(!cancelled.load(Ordering::Acquire));
    assert_eq!(
        std::fs::read_to_string(&out).expect("payload reached pty"),
        "hello"
    );
    assert_eq!(
        outcome,
        BatchSubmission::Unconfirmed,
        "post-payload submit-key failure must not collapse into Deferred retry"
    );
    assert!(started.load(Ordering::Acquire));
}
#[cfg(unix)]
#[test]
fn managed_owner_acceptance_keeps_the_wire_outcome_and_optional_evidence() {
    use super::BatchSubmission;
    use cccc_contracts::event::DeliveryEvidence;
    use serde_json::json;

    let old = json!({"backend":"managed","outcome":"Accepted","started":true});
    assert_eq!(
        BatchSubmission::from_owner_result(&old),
        Some(BatchSubmission::Accepted(None))
    );
    for evidence in [
        DeliveryEvidence::TerminalWritten,
        DeliveryEvidence::ChannelAccepted,
    ] {
        let accepted = BatchSubmission::Accepted(Some(evidence));
        let result = accepted.owner_result(true);
        assert_eq!(result["outcome"], "Accepted");
        assert_eq!(result["delivery_evidence"], json!(evidence));
        assert_eq!(BatchSubmission::from_owner_result(&result), Some(accepted));
    }
}
