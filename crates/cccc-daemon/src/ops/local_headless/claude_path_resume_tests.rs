//! PATH changes keep a stopped conversation, but never adopt or stop a live one.
use super::*;

const LIVE_SHORT: &str = "fedcba98";

impl Fixture {
    fn change_path(&mut self) -> String {
        let extra = self._temp.path().join("new-bin");
        std::fs::create_dir(&extra).expect("new search directory");
        let path = format!("{}:{}", extra.display(), self.actor.env["PATH"]);
        self.actor.env.insert("PATH".into(), path);
        self.group.actors[0] = self.actor.clone();
        GroupStore::new(self.home.clone())
            .expect("store")
            .save(&self.group)
            .expect("updated actor");
        extra.to_string_lossy().into_owned()
    }

    fn publish_live_at_launch(&self, busy: bool) {
        cccc_core::fs::write_json(
            &self.config.join("publish_saved_live.json"),
            &json!({
                "receipt_path": self.receipt_path(),
                "settings_path": self.settings,
                "state": {
                "sessionId": SAVED, "daemonShort": LIVE_SHORT,
                "cwd": self.group.scopes[0].url,
                "tempo": if busy { "working" } else { "idle" },
                "inFlight": {"tasks": usize::from(busy), "queued": 0},
                "intent": "original work", "outcome": null,
                },
            }),
        )
        .expect("job to appear after prepare");
    }

    fn launch_arguments(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.config.join("argv.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("launch argv"))
            .collect()
    }

    fn assert_old_job_untouched(&self) {
        assert!(
            self.config.join("saved_live").exists(),
            "old worker still lives"
        );
        let requests = std::fs::read_to_string(self.config.join("control_requests.jsonl"))
            .expect("control operations");
        for line in requests.lines() {
            let request: Value = serde_json::from_str(line).expect("control request");
            assert!(
                request["short"] != LIVE_SHORT || request["op"] == "list",
                "old job received {request}"
            );
        }
    }
}

#[test]
fn changed_path_cold_resume_uses_the_saved_id_and_new_settings_without_a_notice() {
    if isolated(
        "path_only::changed_path_cold_resume_uses_the_saved_id_and_new_settings_without_a_notice",
    ) {
        return;
    }
    let mut f = Fixture::new("healthy");
    let extra = f.change_path();
    let started = f.lifecycle("actor_start");
    assert!(started.ok, "{:?}", started.error);
    assert_eq!(f.launch_arguments(), [vec!["--bg", "--resume", SAVED]]);
    let receipt = f.receipt();
    assert_eq!(receipt["provider_session_id"], SAVED);
    assert_eq!(receipt["captured_from"], "claude_agent_view_resume");
    assert!(receipt.get("replaced").is_none());
    let files = std::fs::read_dir(f.home.daemon_dir().join("claude-managed"))
        .expect("private settings")
        .map(|entry| entry.expect("settings file").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 1);
    let settings: Value = cccc_core::fs::read_json(&files[0]).expect("prepared settings");
    let context: Value = serde_json::from_str(
        std::fs::read_to_string(f.config.join("launch_contexts"))
            .expect("launch context")
            .lines()
            .next()
            .expect("one launch"),
    )
    .expect("context JSON");
    assert!(
        settings["env"]["PATH"]
            .as_str()
            .expect("settings PATH")
            .contains(&extra)
    );
    assert_eq!(settings["env"]["PATH"], context["path"]);
    let store = GroupStore::new(f.home.clone()).expect("store");
    let events =
        ledger::read_all(&store.ledger_path(&f.group.group_id).expect("ledger")).expect("events");
    assert!(
        !events.iter().any(|event| {
            event.kind == "system.notify"
                && event
                    .data
                    .get("context")
                    .is_some_and(|context| context["kind"] == "runtime_session_replaced")
        }),
        "resuming did not replace a conversation"
    );
    f.assert_no_private_output(&started);
}

#[test]
fn changed_path_pauses_instead_of_adopting_or_stopping_a_live_job() {
    if isolated("path_only::changed_path_pauses_instead_of_adopting_or_stopping_a_live_job") {
        return;
    }
    for busy in [false, true] {
        let mut f = Fixture::new("healthy");
        f.change_path();
        f.publish_live_at_launch(busy);
        // The job still has the previous PATH and may have work of its own.
        // Neither adopt nor stop it, and do not start a new conversation.
        let started = f.lifecycle("actor_start");
        assert!(!started.ok, "busy={busy}");
        assert_eq!(
            started.error.as_ref().expect("paused start").code,
            "claude_resume_failed"
        );
        assert_eq!(f.launches(), 0, "busy={busy}");
        let receipt = f.receipt();
        assert_eq!(receipt["provider_session_id"], SAVED);
        assert_eq!(receipt["status"], "resume_failed");
        assert_eq!(receipt["failure_count"], 1);
        assert!(receipt.get("replaced").is_none());
        f.assert_old_job_untouched();
        f.assert_no_private_output(&started);
        let stopped = f.lifecycle("actor_stop");
        assert!(stopped.ok, "{:?}", stopped.error);
        f.assert_old_job_untouched();
        // Once that job has ended, an explicit start resumes the same
        // conversation with the new PATH. The fixture modelled the live job
        // as a second record for the session; it leaves with the job.
        std::fs::remove_file(f.config.join("saved_live")).expect("the live job ends");
        std::fs::remove_dir_all(f.config.join("jobs").join(LIVE_SHORT))
            .expect("its job record goes with it");
        let retried = f.lifecycle("actor_start");
        assert!(retried.ok, "{:?}", retried.error);
        assert_eq!(f.launch_arguments(), [vec!["--bg", "--resume", SAVED]]);
        let receipt = f.receipt();
        assert_eq!(receipt["provider_session_id"], SAVED);
        assert_eq!(receipt["status"], "usable");
        assert!(receipt.get("replaced").is_none());
        assert!(f.lifecycle("actor_stop").ok);
    }
}

#[test]
fn a_path_change_does_not_hide_control_errors_or_copied_and_missing_history() {
    if isolated(
        "path_only::a_path_change_does_not_hide_control_errors_or_copied_and_missing_history",
    ) {
        return;
    }
    for mode in ["control_error", "copied", "missing_history"] {
        let mut f = Fixture::new(mode);
        f.change_path();
        if mode == "control_error" {
            std::fs::write(f.config.join("deny_control"), "deny").expect("control refusal");
        }
        let started = f.lifecycle("actor_start");
        assert!(!started.ok, "{mode} should fail");
        let receipt = f.receipt();
        assert_eq!(receipt["provider_session_id"], SAVED, "{mode}");
        assert_eq!(receipt["status"], "resume_failed", "{mode}");
        assert_eq!(receipt["failure_count"], 1, "{mode}");
        let arguments = f.launch_arguments();
        if mode == "control_error" {
            assert!(
                arguments.is_empty(),
                "a failed lookup must not launch fresh"
            );
        } else {
            assert_eq!(arguments, [vec!["--bg", "--resume", SAVED]]);
        }
        assert!(receipt.get("replaced").is_none(), "{mode}");
    }
}

#[test]
fn a_missing_job_requires_history_and_a_complete_relaunch_of_the_saved_session() {
    if isolated(
        "path_only::a_missing_job_requires_history_and_a_complete_relaunch_of_the_saved_session",
    ) {
        return;
    }
    for (mode, should_resume) in [("explicit_model", true), ("missing_history", false)] {
        let f = Fixture::new(mode);
        std::fs::remove_dir_all(f.config.join("jobs/abcdef12")).expect("remove only fixture job");
        let started = f.lifecycle("actor_start");
        assert_eq!(started.ok, should_resume, "{:?}", started.error);
        assert_eq!(f.receipt()["provider_session_id"], SAVED);
        f.assert_no_private_output(&started);
        if !should_resume {
            assert_eq!(f.launches(), 0);
            assert_eq!(f.receipt()["status"], "resume_failed");
            continue;
        }
        let launches = f.launch_arguments();
        assert_eq!(launches.len(), 1);
        let args = &launches[0];
        assert!(args.windows(2).any(|args| args == ["--model", "sonnet"]));
        assert!(args.windows(2).any(|args| args == ["--resume", SAVED]));
        for required in [
            "--name",
            "--settings",
            "--mcp-config",
            "--dangerously-skip-permissions",
        ] {
            assert!(args.iter().any(|arg| arg == required), "missing {required}");
        }
        let context: Value = serde_json::from_str(
            std::fs::read_to_string(f.config.join("launch_contexts"))
                .expect("contexts")
                .trim(),
        )
        .expect("context JSON");
        f.assert_private_settings(&context);
        assert_eq!(f.receipt()["captured_from"], "claude_agent_view_resume");
    }
}

#[test]
fn an_unbound_live_claude_job_is_neither_adopted_nor_killed() {
    if isolated("path_only::an_unbound_live_claude_job_is_neither_adopted_nor_killed") {
        return;
    }
    let f = Fixture::new("healthy");
    std::fs::remove_dir_all(f.config.join("jobs/abcdef12")).expect("remove original job");
    f.publish_live_at_launch(false);
    let started = f.lifecycle("actor_start");
    assert!(!started.ok);
    f.assert_old_job_untouched();
    assert_eq!(f.launches(), 0);
    assert_eq!(f.receipt()["status"], "resume_failed");
    assert_eq!(f.receipt()["provider_session_id"], SAVED);
    f.assert_no_private_output(&started);
}

#[test]
fn claude_short_model_flag_cannot_interrupt_a_running_member() {
    if isolated("path_only::claude_short_model_flag_cannot_interrupt_a_running_member") {
        return;
    }
    let mut f = Fixture::new("healthy");
    assert!(f.lifecycle("actor_start").ok);
    let before = f.receipt();
    f.group.actors[0]
        .command
        .extend(["-m".into(), "sonnet".into()]);
    GroupStore::new(f.home.clone())
        .expect("store")
        .save(&f.group)
        .expect("updated command");
    let rejected = f.lifecycle("actor_restart");
    assert!(!rejected.ok);
    assert!(
        rejected
            .error
            .expect("rejection")
            .message
            .contains("Use --model instead.")
    );
    assert_eq!(f.receipt(), before);
    assert_eq!(f.launches(), 1);
    assert!(f.config.join("active").is_file());
    assert!(f.lifecycle("actor_stop").ok);
}

#[test]
fn a_dead_control_host_still_allows_a_verified_cold_resume() {
    if isolated("path_only::a_dead_control_host_still_allows_a_verified_cold_resume") {
        return;
    }
    let f = Fixture::new("healthy");
    std::fs::write(f.config.join("host_dead_once"), "").expect("dead host reply");
    let response = f.lifecycle("actor_start");
    assert!(response.ok, "{:?}", response.error);
    assert!(!f.config.join("host_dead_once").exists());
    assert_eq!(f.launch_arguments(), [vec!["--bg", "--resume", SAVED]]);
    assert_eq!(f.receipt()["provider_session_id"], SAVED);
}
