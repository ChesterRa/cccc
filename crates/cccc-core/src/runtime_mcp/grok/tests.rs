use super::*;
use serde_json::json;

const CURRENT: &str = "[mcp_servers.cccc]\ncommand='${CCCC_CLI:-cccc}'\nargs=['mcp']\n";
const UNRELATED: &str =
    "# user preferences\n[ui]\nscreen_mode='minimal'\n[mcp_servers.other]\ncommand='other-tool'\n";
const REFERENCES: &str = r#"
[mcp_servers.cccc.env]
CCCC_HOME = "${CCCC_HOME:-}"
CCCC_ACTOR_ID = "${CCCC_ACTOR_ID:-}"
CCCC_GROUP_ID = "${CCCC_GROUP_ID:-$CCCC_GROUP_ID}"
CCCC_MCP_TOOL_PROFILE = "${CCCC_MCP_TOOL_PROFILE:-}"
CCCC_VOICE_ORIGIN = "${CCCC_VOICE_ORIGIN:-}"
CCCC_GROUP_TERMINAL_CHET_INSTANCE = "${CCCC_GROUP_TERMINAL_CHET_INSTANCE:-}"
CCCC_SECRETARY_TASK_TOKEN_FILE = "${CCCC_SECRETARY_TASK_TOKEN_FILE:-}"
"#;

fn report(path: &Path, target: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({"mcpServers":[{
        "name":"cccc","transport":"stdio","target":target,
        "source":{"type":"configToml","path":path}
    }]}))
    .expect("report")
}

fn native_report(args: &[&str], path: &Path, target: &str) -> Vec<u8> {
    match args {
        ["inspect", "--json"] => report(path, target),
        ["mcp", "list", "--json"] => {
            let mut entry = effective_entry();
            entry["command"] = json!(target);
            if let Some(values) = Registry::load(path)
                .expect("registry")
                .entry()
                .and_then(registered_environment)
            {
                entry["env"] = json!(values.into_iter().collect::<BTreeMap<_, _>>());
            }
            serde_json::to_vec(&json!([entry])).expect("effective report")
        }
        _ => panic!("unexpected native command: {args:?}"),
    }
}

#[test]
fn creates_only_native_registration_then_reads_it_without_rewriting() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    std::fs::write(&config, UNRELATED).expect("config");
    let cli = Path::new("/current/cccc");
    let mut initial = None;
    for _ in 0..2 {
        let path = ensure_entry(&config, cli, &BTreeMap::new(), |args| {
            if Registry::load(&config)?.entry().is_some() {
                Ok(native_report(args, &config, "/current/cccc"))
            } else {
                Ok(serde_json::to_vec(&json!({"mcpServers":[{
                    "name":"cccc","target":"legacy-python",
                    "source":{"type":"claudeJson","path":"untouched-claude.json"}
                }]}))
                .expect("report"))
            }
        })
        .expect("configured");
        assert_eq!(path, config);
        let applies = std::fs::read_to_string(&config).expect("config");
        assert!(applies.starts_with(UNRELATED));
        if let Some(initial) = &initial {
            assert_eq!(&applies, initial);
        }
        initial = Some(applies);
    }
}

#[test]
fn shared_registration_uses_each_instances_executable_without_pinning_identity() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    let raw = format!("{CURRENT}{REFERENCES}");
    std::fs::write(&config, &raw).expect("config");
    for cli in ["/instance-a/cccc", "/instance-b/cccc"] {
        ensure_entry(&config, Path::new(cli), &BTreeMap::new(), |args| {
            Ok(native_report(args, &config, cli))
        })
        .expect("same global configuration serves both instances");
    }
    assert_eq!(std::fs::read_to_string(config).expect("config"), raw);
}

#[test]
fn complete_registration_needs_no_write_access() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    let raw = format!("{CURRENT}{REFERENCES}");
    std::fs::write(&config, &raw).expect("provisioned configuration");
    std::fs::create_dir(config.with_extension("cccc.lock")).expect("prevent opening a lock file");
    let cli = Path::new("/current/cccc");
    ensure_entry(&config, cli, &BTreeMap::new(), |args| {
        Ok(native_report(args, &config, "/current/cccc"))
    })
    .expect("a complete registry can be checked read-only");
    assert_eq!(
        std::fs::read_to_string(config).expect("unchanged config"),
        raw
    );
}

#[cfg(unix)]
#[test]
fn concurrent_upgrades_reuse_the_same_file_and_preserve_existing_settings() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let temp = tempfile::tempdir().expect("tempdir");
    let target = temp.path().join("settings.toml");
    let link = temp.path().join("config.toml");
    let custom = "startup_timeout_sec = 17 # keep timeout\nenv = { EXTRA = 'kept', CCCC_HOME = '${CCCC_HOME:-}' } # keep env\n";
    std::fs::write(&target, format!("{UNRELATED}\n{CURRENT}{custom}")).expect("old registry");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).expect("mode");
    symlink(&target, &link).expect("config link");
    let cli = Path::new("/current/cccc");
    std::thread::scope(|scope| {
        for path in [&target, &link] {
            let target = &target;
            scope.spawn(move || {
                let ready = ensure_entry(path, cli, &BTreeMap::new(), |args| {
                    Ok(native_report(args, target, "/current/cccc"))
                })
                .expect("concurrent registration");
                assert_eq!(&ready, target);
            });
        }
    });
    assert!(link.is_symlink());
    let registry = Registry::load(&link).expect("upgraded registry");
    let raw = registry.raw.as_deref().expect("preserved document");
    assert!(raw.starts_with(UNRELATED));
    assert!(raw.contains("startup_timeout_sec = 17 # keep timeout"));
    assert!(raw.contains("EXTRA = 'kept'"));
    assert!(raw.contains("CCCC_HOME = '${CCCC_HOME:-}'"));
    assert!(raw.contains("# keep env"));
    assert_eq!(
        registry
            .entry()
            .and_then(registered_environment)
            .map(|values| values.len()),
        Some(7)
    );
    assert_eq!(
        std::fs::metadata(&target)
            .expect("target")
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
}

#[test]
fn unowned_registration_is_preserved() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    let original = format!("{CURRENT}env={{CCCC_ACTOR_ID='unowned'}}\n");
    std::fs::write(&config, &original).expect("unowned registry");
    ensure_entry(
        &config,
        Path::new("/current/cccc"),
        &BTreeMap::new(),
        |args| {
            assert_eq!(args, ["inspect", "--json"]);
            Ok(report(&config, "/current/cccc"))
        },
    )
    .expect_err("must refuse to replace a custom entry");
    assert_eq!(
        std::fs::read_to_string(&config).expect("unchanged config"),
        original
    );
}

#[test]
fn malformed_configuration_never_reaches_the_native_writer_or_error_output() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    for raw in [
        "private-fixture-token =",
        "mcp_servers=3",
        "[mcp_servers]\ncccc=42",
    ] {
        std::fs::write(&config, raw).expect("config");
        let error = ensure_entry(
            &config,
            Path::new("/current/cccc"),
            &BTreeMap::new(),
            |_| panic!("malformed input must not reach native configuration commands"),
        )
        .expect_err("invalid config");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(!error.to_string().contains("private-fixture-token"));
        assert_eq!(
            std::fs::read_to_string(&config).expect("unchanged config"),
            raw
        );
    }
}

#[test]
fn accepts_matching_project_entry_but_never_repairs_a_conflicting_project() {
    let temp = tempfile::tempdir().expect("tempdir");
    let user = temp.path().join("user.toml");
    let project = temp.path().join("project.toml");
    std::fs::write(&user, UNRELATED).expect("user config");
    std::fs::write(&project, format!("{CURRENT}{REFERENCES}")).expect("project config");
    let inspect = |args: &[&str]| Ok(native_report(args, &project, "/current/cccc"));
    assert_eq!(
        ensure_entry(&user, Path::new("/current/cccc"), &BTreeMap::new(), inspect)
            .expect("project entry"),
        project
    );
    for stale in [
        CURRENT,
        "[mcp_servers.cccc]\ncommand='/old/python/cccc'\nargs=['mcp']\n",
    ] {
        std::fs::write(&project, stale).expect("stale project");
        let error = ensure_entry(&user, Path::new("/current/cccc"), &BTreeMap::new(), inspect)
            .expect_err("scope conflict");
        assert!(error.to_string().contains("project MCP entry"));
        assert_eq!(std::fs::read_to_string(&project).expect("project"), stale);
        assert_eq!(std::fs::read_to_string(&user).expect("user"), UNRELATED);
    }
}

#[test]
fn refuses_unavailable_configured_entry_without_repeatedly_rewriting_it() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    std::fs::write(&config, CURRENT).expect("config");
    let error = ensure_entry(
        &config,
        Path::new("/current/cccc"),
        &BTreeMap::new(),
        |args| {
            assert_eq!(args, ["inspect", "--json"]);
            Ok(br#"{"mcpServers":[]}"#.to_vec())
        },
    )
    .expect_err("hidden by policy or project");
    assert!(error.to_string().contains("disabled servers"));
    assert_eq!(std::fs::read_to_string(config).expect("config"), CURRENT);
}

#[test]
fn validates_native_inspection_and_post_write_visibility() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    let error = ensure_entry(
        &config,
        Path::new("/current/cccc"),
        &BTreeMap::new(),
        |_| Ok(b"{}".to_vec()),
    )
    .expect_err("invalid report is not an empty catalog");
    assert!(
        error
            .to_string()
            .contains("invalid MCP configuration report")
    );
    assert!(!config.exists());
    let error = ensure_entry(
        &config,
        Path::new("/current/cccc"),
        &BTreeMap::new(),
        |args| {
            assert_eq!(args, ["inspect", "--json"]);
            Ok(br#"{"mcpServers":[]}"#.to_vec())
        },
    )
    .expect_err("writing the config does not establish effective configuration");
    assert!(
        Registry::load(&config)
            .expect("created registry")
            .entry()
            .is_some()
    );
    assert!(error.to_string().contains("did not expose"));
}

#[test]
fn rejects_saved_identity_and_fixed_installations_as_ready_registrations() {
    let is_managed = |raw: &str| {
        let registry = Registry {
            raw: None,
            document: raw.parse().expect("TOML"),
        };
        registry.entry().and_then(registered_environment).is_some()
    };
    assert!(is_managed(CURRENT));
    assert!(is_managed(&format!("{CURRENT}{REFERENCES}")));
    for extra in [
        "env={CCCC_HOME='/old'}",
        "env={CCCC_MCP_TOOL_PROFILE='full'}",
        "env={Path='/old'}",
        "enabled=false",
        "url='https://example.test/mcp'",
    ] {
        assert!(!is_managed(&format!("{CURRENT}{extra}\n")), "{extra}");
    }
    assert!(!is_managed(&CURRENT.replace(MCP_COMMAND, "/fixed/cccc")));
    assert!(is_managed(&format!("{CURRENT}env={{EXTRA='kept'}}")));
}

#[test]
fn honors_explicit_and_relative_grok_home() {
    let env = BTreeMap::from([("GROK_HOME".into(), "provider-home".into())]);
    assert_eq!(
        config_path(Path::new("/workspace"), &env).expect("config"),
        Path::new("/workspace/provider-home/config.toml")
    );
}

fn effective_entry() -> Value {
    json!({"name":"cccc","command":"/current/cccc","args":["mcp"],"enabled":true,"scope":"user"})
}

#[test]
fn rejects_effective_argument_and_identity_overrides_without_rewriting_configuration() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    for (field, value) in [
        ("args", json!(["--help"])),
        ("env", json!({"CCCC_ACTOR_ID":"private-fixture-value"})),
        ("env", json!({"CCCC_HOME":"/other-instance"})),
        ("env", json!({"CCCC_MCP_TOOL_PROFILE":"full"})),
        ("env", json!({"CCCC_VOICE_ORIGIN":"other-call"})),
        ("env", json!({"PATH":"/old-cli"})),
        ("command", json!("/other/cccc")),
        ("enabled", json!(false)),
    ] {
        std::fs::write(&config, CURRENT).expect("base config");
        let mut effective = effective_entry();
        effective[field] = value;
        let error = ensure_entry(
            &config,
            Path::new("/current/cccc"),
            &BTreeMap::new(),
            |args| match args {
                ["inspect", "--json"] => Ok(report(&config, "/current/cccc")),
                ["mcp", "list", "--json"] => {
                    Ok(serde_json::to_vec(&json!([effective])).expect("effective report"))
                }
                _ => panic!("effective overrides must not trigger a config rewrite"),
            },
        )
        .expect_err("effective entry contradicts the ready base table");
        assert!(error.to_string().contains("effective MCP"));
        assert!(!error.to_string().contains("private-fixture-value"));
        assert_eq!(
            std::fs::read_to_string(&config).expect("preserved config"),
            CURRENT
        );
    }
}

#[test]
fn expanded_group_reference_distinguishes_unset_global_and_named_group() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    let raw = format!("{CURRENT}{REFERENCES}");
    std::fs::write(&config, &raw).expect("config");
    let cli = Path::new("/current/cccc");
    for (inherited, actual, passes) in [
        (None, "$CCCC_GROUP_ID", true),
        (Some(""), "", true),
        (Some("fixture-group"), "fixture-group", true),
        (Some(""), "$CCCC_GROUP_ID", false),
        (Some("fixture-group"), "", false),
    ] {
        let environment = inherited
            .into_iter()
            .map(|v| ("CCCC_GROUP_ID".into(), v.into()))
            .collect();
        let result = ensure_entry(&config, cli, &environment, |args| {
            if args == ["inspect", "--json"] {
                return Ok(report(&config, "/current/cccc"));
            }
            assert_eq!(args, ["mcp", "list", "--json"]);
            let mut entry = effective_entry();
            entry["env"] = json!(MCP_ENVIRONMENT.into_iter().collect::<BTreeMap<_, _>>());
            entry["env"]["CCCC_GROUP_ID"] = json!(actual);
            Ok(serde_json::to_vec(&json!([entry])).expect("JSON report"))
        });
        assert_eq!(result.is_ok(), passes);
    }
    assert_eq!(std::fs::read_to_string(config).expect("config"), raw);
}

#[test]
fn secretary_grant_file_must_resolve_to_the_launchs_own_and_the_grant_is_never_referenced() {
    let keys = MCP_ENVIRONMENT.map(|(key, _)| key);
    assert!(keys.contains(&"CCCC_SECRETARY_TASK_TOKEN_FILE"));
    assert!(!keys.contains(&"CCCC_SECRETARY_TASK_TOKEN"));
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    let raw = format!("{CURRENT}{REFERENCES}");
    std::fs::write(&config, &raw).expect("config");
    let grant = "/fixture-home/voice-secretary/session-grant";
    for (inherited, actual, passes) in [
        (None, "", true),
        (Some(grant), grant, true),
        (Some(grant), "", false),
        (None, grant, false),
    ] {
        let environment = inherited
            .into_iter()
            .map(|v| ("CCCC_SECRETARY_TASK_TOKEN_FILE".into(), v.into()))
            .collect();
        let result = ensure_entry(&config, Path::new("/current/cccc"), &environment, |args| {
            if args == ["inspect", "--json"] {
                return Ok(report(&config, "/current/cccc"));
            }
            assert_eq!(args, ["mcp", "list", "--json"]);
            let mut entry = effective_entry();
            entry["env"] = json!(MCP_ENVIRONMENT.into_iter().collect::<BTreeMap<_, _>>());
            entry["env"]["CCCC_SECRETARY_TASK_TOKEN_FILE"] = json!(actual);
            Ok(serde_json::to_vec(&json!([entry])).expect("JSON report"))
        });
        assert_eq!(
            result.is_ok(),
            passes,
            "{inherited:?} resolved as {actual:?}"
        );
    }
    assert_eq!(std::fs::read_to_string(config).expect("config"), raw);
}

#[test]
fn accepts_native_resolution_of_inactive_overrides_and_unrelated_environment() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    let raw = format!(
        "{CURRENT}{REFERENCES}\n[[version_overrides]]\nminimum_version='99.0.0'\n[version_overrides.mcp_servers.cccc]\nargs=['--help']\n"
    );
    std::fs::write(&config, &raw).expect("future override");
    let mut env = MCP_ENVIRONMENT.into_iter().collect::<BTreeMap<_, _>>();
    env.insert("UNRELATED", "preserved");
    let mut effective = effective_entry();
    effective["env"] = json!(env);
    let mut resolved = false;
    ensure_entry(
        &config,
        Path::new("/current/cccc"),
        &BTreeMap::new(),
        |args| match args {
            ["inspect", "--json"] => Ok(report(&config, "/current/cccc")),
            ["mcp", "list", "--json"] => {
                resolved = true;
                Ok(serde_json::to_vec(&json!([effective])).expect("effective report"))
            }
            _ => panic!("compatible configuration must not be rewritten"),
        },
    )
    .expect("native resolution is authoritative");
    assert!(resolved, "base table alone is insufficient");
    assert_eq!(
        std::fs::read_to_string(config).expect("preserved config"),
        raw
    );
}

#[test]
fn rejects_policy_denial_from_either_native_report_without_echoing_it() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    std::fs::write(&config, CURRENT).expect("config");
    for discovery_blocked in [true, false] {
        let mut inspected: Value =
            serde_json::from_slice(&report(&config, "/current/cccc")).expect("inspect report");
        let mut effective = effective_entry();
        if discovery_blocked {
            inspected["mcpServers"][0]["disabledReason"] = json!("private-fixture-value");
        } else {
            effective["blocked_reason"] = json!("private-fixture-value");
        }
        let error = ensure_entry(
            &config,
            Path::new("/current/cccc"),
            &BTreeMap::new(),
            |args| match args {
                ["inspect", "--json"] => {
                    Ok(serde_json::to_vec(&inspected).expect("inspect report"))
                }
                ["mcp", "list", "--json"] => {
                    assert!(
                        !discovery_blocked,
                        "discovery denial should stop immediately"
                    );
                    Ok(serde_json::to_vec(&json!([effective])).expect("effective report"))
                }
                _ => panic!("native policy must not trigger a config rewrite"),
            },
        )
        .expect_err("native policy blocks the registered server");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(!error.to_string().contains("private-fixture-value"));
    }
    assert_eq!(
        std::fs::read_to_string(config).expect("preserved config"),
        CURRENT
    );
}

#[test]
fn refuses_missing_or_invalid_effective_reports() {
    let temp = tempfile::tempdir().expect("tempdir");
    let config = temp.path().join("config.toml");
    std::fs::write(&config, CURRENT).expect("config");
    for effective in [
        json!({}),
        json!([]),
        json!([{"name":"other"}]),
        json!([{"name":"cccc"}]),
    ] {
        ensure_entry(
            &config,
            Path::new("/current/cccc"),
            &BTreeMap::new(),
            |args| match args {
                ["inspect", "--json"] => Ok(report(&config, "/current/cccc")),
                ["mcp", "list", "--json"] => Ok(serde_json::to_vec(&effective).expect("report")),
                _ => panic!("invalid report must not trigger a config rewrite"),
            },
        )
        .expect_err("discovery alone does not establish readiness");
    }
}
