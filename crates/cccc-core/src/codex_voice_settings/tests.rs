use super::*;
use cccc_contracts::{ActorRuntime, AgentRuntimeSettings};
use serde_json::json;

#[test]
fn rejects_invalid_runtime_inputs() {
    assert!(
        normalize(AgentRuntimeSettings {
            command: vec!["codex".into(), "".into()],
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        normalize(AgentRuntimeSettings {
            profile_id: "bad/profile".into(),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        patched_private_environment(
            &BTreeMap::new(),
            BTreeMap::from([("CCCC_HOME".into(), "other".into())]),
            &[],
        )
        .is_err()
    );
    assert!(
        validate_private_environment(&BTreeMap::from([(
            "CODEX_HOME".into(),
            "relative/codex".into()
        )]))
        .is_err()
    );
    assert!(
        patched_private_environment(
            &BTreeMap::new(),
            BTreeMap::from([("CODEX_HOME".into(), "relative/codex".into())]),
            &[],
        )
        .is_err()
    );
}

#[test]
fn normalizes_the_shared_runtime_command() {
    let normalized = normalize(AgentRuntimeSettings {
        command: vec![" codex ".into(), " --search ".into()],
        ..Default::default()
    })
    .expect("normalized command");
    assert_eq!(normalized.command, ["codex", "--search"]);
}

#[test]
fn pi_launch_identity_includes_command_and_private_provider_root() {
    let baseline = ResolvedAgentRuntime {
        runtime: ActorRuntime::Pi,
        runtime_mode: cccc_contracts::RuntimeMode::Default,
        command: vec!["pi".into()],
        environment: BTreeMap::from([("PI_CODING_AGENT_DIR".into(), "/tmp/pi-a".into())]),
    };
    let mut changed = baseline.clone();
    changed.command.extend(["--model".into(), "other".into()]);
    assert!(runtime_identity_changed(&baseline, &changed));
    changed = baseline.clone();
    changed
        .environment
        .insert("PI_CODING_AGENT_DIR".into(), "/tmp/pi-b".into());
    assert!(runtime_identity_changed(&baseline, &changed));
    assert!(
        validate_private_environment(&BTreeMap::from([(
            "PI_CODING_AGENT_DIR".into(),
            "relative/pi".into()
        )]))
        .is_err()
    );
}

#[test]
fn new_precise_runtimes_share_voice_admission_without_changing_native_defaults() {
    use cccc_contracts::RuntimeMode;
    assert!(supports_structured_runtime(
        ActorRuntime::Pi,
        RuntimeMode::Default
    ));
    assert!(!supports_structured_runtime(
        ActorRuntime::Pi,
        RuntimeMode::Acp
    ));
    for runtime in [
        ActorRuntime::Auggie,
        ActorRuntime::Kimi,
        ActorRuntime::Kiro,
        ActorRuntime::Droid,
    ] {
        assert!(supports_structured_runtime(runtime, RuntimeMode::Acp));
        assert!(!supports_structured_runtime(runtime, RuntimeMode::Default));
    }
    for mode in [RuntimeMode::Default, RuntimeMode::Acp] {
        assert!(supports_structured_runtime(ActorRuntime::Hermes, mode));
    }
}

#[test]
fn qoder_and_vibe_use_explicit_acp_in_chet_and_only_qoder_is_available_to_the_secretary() {
    use cccc_contracts::RuntimeMode;

    for runtime in [ActorRuntime::Qoder, ActorRuntime::Vibe] {
        assert!(!supports_structured_runtime(runtime, RuntimeMode::Default));
        assert!(supports_structured_runtime(runtime, RuntimeMode::Acp));
        assert!(!crate::voice_secretary_settings::supports_runtime(
            runtime,
            RuntimeMode::Default
        ));
    }
    assert!(crate::voice_secretary_settings::supports_runtime(
        ActorRuntime::Qoder,
        RuntimeMode::Acp
    ));
    assert!(!crate::voice_secretary_settings::supports_runtime(
        ActorRuntime::Vibe,
        RuntimeMode::Acp
    ));
}

#[test]
fn vibe_storage_selectors_change_chet_resume_identity() {
    let baseline = ResolvedAgentRuntime {
        runtime: ActorRuntime::Vibe,
        runtime_mode: cccc_contracts::RuntimeMode::Acp,
        command: vec!["vibe-acp".into()],
        environment: BTreeMap::new(),
    };
    for (name, value) in [
        ("VIBE_HOME", "/tmp/vibe-profile"),
        (
            "VIBE_SESSION_LOGGING__SAVE_DIR",
            "/tmp/vibe-alternate-sessions",
        ),
        (
            "VIBE_SESSION_LOGGING",
            r#"{"save_dir":"/tmp/other-sessions"}"#,
        ),
    ] {
        let mut changed = baseline.clone();
        changed.environment.insert(name.into(), value.into());
        assert!(runtime_identity_changed(&baseline, &changed), "{name}");
    }
}

#[test]
fn runtime_identity_tracks_provider_storage_roots_and_runtime_but_not_model_credentials() {
    let baseline = ResolvedAgentRuntime {
        runtime: ActorRuntime::Codex,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: vec!["codex".into()],
        environment: BTreeMap::from([
            ("CODEX_HOME".into(), "/tmp/codex-a".into()),
            ("PROVIDER_API_KEY".into(), "first".into()),
        ]),
    };
    let mut provider_change = baseline.clone();
    provider_change.command = vec!["codex".into(), "--model".into(), "other".into()];
    provider_change
        .environment
        .insert("PROVIDER_API_KEY".into(), "second".into());
    assert_eq!(
        baseline.identity_fingerprint(),
        provider_change.identity_fingerprint()
    );

    let mut identity_change = baseline.clone();
    identity_change
        .environment
        .insert("CODEX_HOME".into(), "/tmp/codex-b".into());
    assert_ne!(
        baseline.identity_fingerprint(),
        identity_change.identity_fingerprint()
    );
    assert!(runtime_identity_changed(&baseline, &identity_change));

    let mut grok = baseline.clone();
    grok.runtime = ActorRuntime::Grok;
    grok.command = vec!["grok".into()];
    assert!(runtime_identity_changed(&baseline, &grok));

    let opencode_a = ResolvedAgentRuntime {
        runtime: ActorRuntime::Opencode,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: vec!["opencode".into()],
        environment: BTreeMap::from([("XDG_DATA_HOME".into(), "/tmp/opencode-a".into())]),
    };
    let mut opencode_b = opencode_a.clone();
    opencode_b
        .environment
        .insert("XDG_DATA_HOME".into(), "/tmp/opencode-b".into());
    assert_ne!(
        opencode_a.identity_fingerprint(),
        opencode_b.identity_fingerprint()
    );
    opencode_b.environment.insert(
        "OPENCODE_CONFIG_CONTENT".into(),
        r#"{"provider":{"token":"rotated-secret"}}"#.into(),
    );
    opencode_b
        .environment
        .insert("XDG_DATA_HOME".into(), "/tmp/opencode-a".into());
    assert_eq!(
        opencode_a.identity_fingerprint(),
        opencode_b.identity_fingerprint(),
        "inline config may contain credentials and must not be hashed into receipts"
    );

    opencode_b
        .environment
        .insert("OPENCODE_DB".into(), "alternate.db".into());
    assert_ne!(
        opencode_a.identity_fingerprint(),
        opencode_b.identity_fingerprint(),
        "the OpenCode database selects the durable session store"
    );
}

#[test]
fn kilo_identity_tracks_its_own_storage_not_transient_server_credentials() {
    let baseline = ResolvedAgentRuntime {
        runtime: ActorRuntime::Kilo,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: vec!["kilo".into()],
        environment: BTreeMap::from([("KILO_DB".into(), "/tmp/kilo-a.db".into())]),
    };
    let mut changed = baseline.clone();
    changed
        .environment
        .insert("KILO_SERVER_PASSWORD".into(), "new-session-secret".into());
    assert_eq!(
        baseline.identity_fingerprint(),
        changed.identity_fingerprint()
    );
    changed
        .environment
        .insert("KILO_DB".into(), "/tmp/kilo-b.db".into());
    assert!(runtime_identity_changed(&baseline, &changed));
    assert!(
        normalize(AgentRuntimeSettings {
            runtime: ActorRuntime::Kilo,
            ..Default::default()
        })
        .is_ok()
    );
    assert!(
        validate_private_environment(&BTreeMap::from([("KILO_DB".into(), "relative.db".into())]))
            .is_err()
    );
}

#[test]
fn claude_identity_tracks_every_launch_setting_that_agent_view_persists() {
    let baseline = ResolvedAgentRuntime {
        runtime: ActorRuntime::Claude,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: vec!["claude".into(), "--model".into(), "sonnet".into()],
        environment: BTreeMap::from([
            ("CLAUDE_CONFIG_DIR".into(), "/tmp/claude-a".into()),
            ("ANTHROPIC_API_KEY".into(), "first".into()),
        ]),
    };

    let mut changed_command = baseline.clone();
    changed_command.command[2] = "opus".into();
    assert_ne!(
        baseline.identity_fingerprint(),
        changed_command.identity_fingerprint(),
        "an exact Agent View resume cannot reapply changed CLI flags"
    );

    let mut changed_environment = baseline.clone();
    changed_environment
        .environment
        .insert("ANTHROPIC_API_KEY".into(), "second".into());
    assert_ne!(
        baseline.identity_fingerprint(),
        changed_environment.identity_fingerprint(),
        "an exact Agent View resume cannot reapply changed provider environment"
    );
}

#[test]
fn claude_path_aware_identity_tracks_all_local_launch_inputs() {
    let temp = tempfile::tempdir().expect("tempdir");
    for (name, contents) in [
        ("settings.json", "{}"),
        ("prompt.txt", "first prompt"),
        ("mcp-a.json", "{}"),
        ("mcp-b.json", "{}"),
    ] {
        std::fs::write(temp.path().join(name), contents).expect("launch input");
    }
    let runtime = ResolvedAgentRuntime {
        runtime: ActorRuntime::Claude,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: vec![
            "claude".into(),
            "--settings=settings.json".into(),
            "--system-prompt-file".into(),
            "prompt.txt".into(),
            "--mcp-config".into(),
            "mcp-a.json".into(),
            "mcp-b.json".into(),
            "--file".into(),
            "file_abc:download.txt".into(),
        ],
        environment: BTreeMap::new(),
    };
    let baseline = runtime
        .identity_fingerprint_at(temp.path())
        .expect("baseline identity");

    std::fs::write(temp.path().join("mcp-b.json"), r#"{"changed":true}"#)
        .expect("updated MCP config");
    assert_ne!(
        baseline,
        runtime
            .identity_fingerprint_at(temp.path())
            .expect("changed identity"),
        "every local MCP config must participate in the resume identity"
    );
}

#[test]
fn codex_identity_keeps_the_legacy_receipt_format() {
    let runtime = ResolvedAgentRuntime {
        runtime: ActorRuntime::Codex,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: vec!["codex".into()],
        environment: BTreeMap::from([
            ("CODEX_HOME".into(), "/identity/codex".into()),
            ("HOME".into(), "/identity/home".into()),
            ("USERPROFILE".into(), "C:\\identity\\home".into()),
        ]),
    };
    let legacy_effective = [
        ("CODEX_HOME", Some("/identity/codex".to_owned())),
        ("HOME", Some("/identity/home".to_owned())),
        ("USERPROFILE", Some("C:\\identity\\home".to_owned())),
    ];
    let legacy = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&legacy_effective).expect("legacy identity"))
    );
    assert_eq!(runtime.identity_fingerprint(), legacy);
}

#[test]
fn grok_voice_and_member_modes_keep_the_existing_conversation_identity() {
    let runtime = ResolvedAgentRuntime {
        runtime: ActorRuntime::Grok,
        runtime_mode: cccc_contracts::RuntimeMode::Default,
        command: vec!["grok".into()],
        environment: BTreeMap::from([
            ("GROK_HOME".into(), "/identity/grok".into()),
            ("HOME".into(), "/identity/home".into()),
            ("USERPROFILE".into(), "C:\\identity\\home".into()),
        ]),
    };
    let stored_identity = serde_json::json!([
        "grok",
        [
            ["GROK_HOME", "/identity/grok"],
            ["HOME", "/identity/home"],
            ["USERPROFILE", "C:\\identity\\home"]
        ],
    ]);
    let legacy = format!("{:x}", Sha256::digest(stored_identity.to_string()));
    assert_eq!(runtime.identity_fingerprint(), legacy);
    assert_eq!(
        ResolvedAgentRuntime {
            runtime_mode: cccc_contracts::RuntimeMode::Acp,
            ..runtime
        }
        .identity_fingerprint(),
        legacy,
    );
}

#[test]
fn stores_private_environment_outside_settings_yaml() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let values = BTreeMap::from([("OPENAI_API_KEY".into(), "secret".into())]);
    replace_private_environment(&home, &values).expect("save secrets");
    assert_eq!(private_environment(&home).expect("load secrets"), values);
    assert!(!home.root().join("settings.yaml").exists());
}

#[test]
fn creates_stable_neutral_workdir() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let first = workdir(&home).expect("workdir");
    let second = workdir(&home).expect("same workdir");
    assert_eq!(first, second);
    assert!(first.ends_with("state/codex_voice/analyst-workdir"));
}

#[test]
fn resolves_the_same_runtime_profile_shape_used_by_actors() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let profile = ProfileStore::new(home.clone()).expect("profiles");
    profile
        .upsert(
            json!({
                "id":"voice-codex",
                "name":"Voice Codex",
                "runtime":"codex",
                "runner":"pty",
                "command":["codex","--profile","voice"],
                "submit":"enter"
            })
            .as_object()
            .expect("profile")
            .clone(),
            None,
        )
        .expect("save profile");
    profile
        .replace_secrets(
            "voice-codex",
            BTreeMap::from([(
                "CODEX_HOME".into(),
                temp.path().join("codex").to_string_lossy().into_owned(),
            )]),
        )
        .expect("profile secrets");
    let resolved = resolve(
        &home,
        &AgentRuntimeSettings {
            profile_id: "voice-codex".into(),
            ..Default::default()
        },
        &BTreeMap::new(),
    )
    .expect("resolved profile");
    assert_eq!(resolved.runtime, ActorRuntime::Codex);
    assert_eq!(resolved.command, ["codex", "--profile", "voice"]);
    assert!(resolved.environment.contains_key("CODEX_HOME"));
}

#[test]
fn rejects_a_profile_until_its_runtime_has_a_voice_adapter() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    ProfileStore::new(home.clone())
        .expect("profiles")
        .upsert(
            json!({
                "id":"cline",
                "runtime":"cline",
                "runner":"pty",
                "command":["cline"],
                "submit":"enter"
            })
            .as_object()
            .expect("profile")
            .clone(),
            None,
        )
        .expect("save profile");
    let error = resolve(
        &home,
        &AgentRuntimeSettings {
            profile_id: "cline".into(),
            ..Default::default()
        },
        &BTreeMap::new(),
    )
    .expect_err("unsupported runtime");
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
}

#[test]
fn antigravity_profiles_admit_only_acp_and_add_no_data_directory() {
    let temp = tempfile::tempdir().expect("fixture");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let profiles = ProfileStore::new(home.clone()).expect("profiles");
    let save = |mode: &str| {
        profiles.upsert(
            json!({"id":"agy","runtime":"antigravity","runtime_mode":mode,"command":["agy","--model=fixture"],"runner":"pty"})
                .as_object().expect("profile").clone(),
            None,
        ).expect("save profile");
    };
    let settings = AgentRuntimeSettings {
        profile_id: "agy".into(),
        ..Default::default()
    };
    save("default");
    assert!(resolve(&home, &settings, &BTreeMap::new()).is_err());
    save("acp");
    let reopened = ProfileStore::new(home.clone()).expect("reopen saved profiles");
    let persisted = reopened.get("agy").expect("read profile").expect("profile");
    assert_eq!(persisted["runtime_mode"], "acp");
    assert_eq!(persisted["runner"], "headless");
    let profile = reopened
        .runtime_ref("agy", "global", "")
        .expect("resolve profile")
        .expect("profile");
    assert_eq!(profile.runner, cccc_contracts::RunnerKind::Headless);
    let resolved = resolve(&home, &settings, &BTreeMap::new()).expect("ACP Analyst");
    assert_eq!(resolved.runtime_mode, cccc_contracts::RuntimeMode::Acp);
    assert_eq!(resolved.command, ["agy", "--model=fixture"]);
    // agy uses its default data directory, shared with the user's own agy; CCCC adds no
    // directory of its own to the environment.
    assert!(!resolved.environment.contains_key("GEMINI_HOME"));
    assert!(
        !home.root().join("state/antigravity-acp").exists(),
        "settings reads never install or log in"
    );
}

#[test]
fn native_acp_voice_profiles_resolve_mode_and_preserve_private_configuration() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    let profiles = ProfileStore::new(home.clone()).expect("profiles");
    for runtime in [ActorRuntime::Copilot, ActorRuntime::Devin] {
        for mode in ["default", "acp"] {
            profiles
                .upsert(
                    json!({"id":"native-acp","runtime":runtime,"runtime_mode":mode})
                        .as_object()
                        .expect("profile")
                        .clone(),
                    None,
                )
                .expect("save");
            let settings = AgentRuntimeSettings {
                profile_id: "native-acp".into(),
                ..Default::default()
            };
            let resolved = resolve(&home, &settings, &BTreeMap::new());
            if mode == "default" {
                assert!(resolved.is_err());
            } else {
                let resolved = resolved.expect("ACP profile");
                assert_eq!(resolved.runtime, runtime);
                assert_eq!(resolved.runtime_mode, cccc_contracts::RuntimeMode::Acp);
                assert!(
                    resolved.environment.is_empty(),
                    "no synthetic provider home or shared config writes"
                );
            }
        }
    }
}

fn probe_launch(runtime: ActorRuntime, command: &[&str]) -> ResolvedAgentRuntime {
    ResolvedAgentRuntime {
        runtime,
        runtime_mode: cccc_contracts::RuntimeMode::default(),
        command: command.iter().map(|part| (*part).to_owned()).collect(),
        // Every provider selector is set, so the process environment is not read.
        environment: [
            ("CCCC_CLI", "/probe/cccc"),
            ("HOME", "/probe/home"),
            ("PATH", "/probe/bin:/usr/bin"),
            ("PI_CODING_AGENT_DIR", "/probe/pi"),
            ("PROBE_SETTING", "same"),
            ("USERPROFILE", "/probe/profile"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect(),
    }
}

/// Saved conversations are matched by these fingerprints, so splitting one
/// into parts must not move it. The expected values were encoded outside this
/// code, from the format in use before the split.
#[test]
fn splitting_a_launch_fingerprint_keeps_what_saved_receipts_are_matched_by() {
    let cwd = tempfile::tempdir().expect("tempdir");
    let claude = probe_launch(ActorRuntime::Claude, &["claude", "--model", "sonnet"]);
    const CLAUDE: &str = "a2a3b3725b5684ed419c7d060dd8e9202f70da928537f06e210991b79b3fca40";
    assert_eq!(
        claude.identity_fingerprint_at(cwd.path()).expect("Claude"),
        CLAUDE
    );
    assert_eq!(
        claude.launch_identity_at(cwd.path()).expect("Claude").0,
        CLAUDE
    );
    let pi = probe_launch(ActorRuntime::Pi, &["pi"]);
    const PI: &str = "f255f339b404ec154e0f739af6014190388d4439a7c101e9a614f43f48c4c0dc";
    assert_eq!(pi.identity_fingerprint(), PI);
    assert_eq!(pi.launch_identity_at(cwd.path()).expect("Pi").0, PI);

    // A launch file adds its flag, its resolved path and the hash of its content.
    std::fs::write(cwd.path().join("settings.json"), "{}").expect("launch file");
    let file = cwd
        .path()
        .join("settings.json")
        .canonicalize()
        .expect("resolved launch file");
    let saved_format = format!(
        r#"[{{"runtime":"claude","command":["claude","--settings","settings.json"],"environment":{{"CCCC_CLI":"/probe/cccc","HOME":"/probe/home","PATH":"/probe/bin:/usr/bin","PI_CODING_AGENT_DIR":"/probe/pi","PROBE_SETTING":"same","USERPROFILE":"/probe/profile"}}}},[["--settings",{},"44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"]]]"#,
        serde_json::to_string(&file.to_string_lossy()).expect("path as JSON")
    );
    assert_eq!(
        probe_launch(
            ActorRuntime::Claude,
            &["claude", "--settings", "settings.json"]
        )
        .identity_fingerprint_at(cwd.path())
        .expect("Claude with a launch file"),
        format!("{:x}", Sha256::digest(saved_format))
    );
}

#[test]
fn launch_parts_tell_which_part_of_a_launch_changed() {
    let cwd = tempfile::tempdir().expect("tempdir");
    std::fs::write(cwd.path().join("settings.json"), "{}").expect("launch file");
    let split = |launch: &ResolvedAgentRuntime| {
        let (fingerprint, parts) = launch.launch_identity_at(cwd.path()).expect("identity");
        (fingerprint, parts.expect("parts"))
    };
    // The parts that differ from `base`, whose fingerprint must differ as well.
    let changed = |base: &ResolvedAgentRuntime, launch: &ResolvedAgentRuntime| {
        let ((fingerprint, base), (changed_fingerprint, changed)) = (split(base), split(launch));
        assert_ne!(fingerprint, changed_fingerprint);
        assert_eq!((base.v, changed.v), (1, 1));
        [
            ("path", base.path != changed.path),
            ("cccc_cli", base.cccc_cli != changed.cccc_cli),
            ("rest", base.rest != changed.rest),
        ]
        .into_iter()
        .filter_map(|(part, differs)| differs.then_some(part))
        .collect::<Vec<_>>()
    };
    let with = |base: &ResolvedAgentRuntime, key: &str, value: Option<&str>| {
        let mut launch = base.clone();
        match value {
            Some(value) => launch.environment.insert(key.into(), value.into()),
            None => launch.environment.remove(key),
        };
        launch
    };

    let claude = probe_launch(
        ActorRuntime::Claude,
        &["claude", "--settings", "settings.json"],
    );
    for base in [&claude, &probe_launch(ActorRuntime::Pi, &["pi"])] {
        assert_eq!(
            changed(base, &with(base, "PATH", Some("/other/bin:/usr/bin"))),
            ["path"]
        );
        assert_eq!(
            changed(base, &with(base, "CCCC_CLI", Some("/other/cccc"))),
            ["cccc_cli"]
        );
        assert_eq!(
            changed(base, &with(base, "PROBE_SETTING", Some("other"))),
            ["rest"]
        );
        // An unset value is not an empty one.
        assert_eq!(changed(base, &with(base, "PATH", None)), ["path"]);
        assert_eq!(
            changed(&with(base, "PATH", None), &with(base, "PATH", Some(""))),
            ["path"]
        );
        assert_eq!(
            changed(
                &with(base, "CCCC_CLI", None),
                &with(base, "CCCC_CLI", Some(""))
            ),
            ["cccc_cli"]
        );
        let mut command = base.clone();
        command.command.push("--verbose".into());
        assert_eq!(changed(base, &command), ["rest"]);
    }
    assert_eq!(
        changed(
            &probe_launch(ActorRuntime::Pi, &["pi"]),
            &with(
                &probe_launch(ActorRuntime::Pi, &["pi"]),
                "PI_CODING_AGENT_DIR",
                Some("/other/pi")
            )
        ),
        ["rest"]
    );

    // The content of a Claude launch file belongs to the rest.
    let (before, before_parts) = split(&claude);
    std::fs::write(cwd.path().join("settings.json"), r#"{"changed":true}"#).expect("launch file");
    let (after, after_parts) = split(&claude);
    assert_ne!(before, after);
    assert_ne!(before_parts.rest, after_parts.rest);
    assert_eq!(
        (&before_parts.path, &before_parts.cccc_cli),
        (&after_parts.path, &after_parts.cccc_cli)
    );

    // A fingerprint that does not cover the launch PATH has no parts.
    assert_eq!(
        probe_launch(ActorRuntime::Codex, &["codex"])
            .launch_identity_at(cwd.path())
            .expect("Codex")
            .1,
        None
    );
}
