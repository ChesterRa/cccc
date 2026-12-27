use super::super::runtime_session::{adapter, decision::Change, pi, resume_failure};
use super::*;
use crate::ops::not_started;
use cccc_contracts::NotStarted;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

impl AnalystSession {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn launch_pi(
        home: &HomeLayout,
        binding: WorkspaceBinding,
        command: Vec<String>,
        mut environment: BTreeMap<String, String>,
        resume: Option<String>,
        purpose: SessionPurpose,
        actor: Option<ManagedActorLaunch<'_>>,
    ) -> io::Result<Self> {
        let identity_command = if command.is_empty() {
            vec!["pi".into()]
        } else {
            command
        };
        let preferred = super::launch_command::preferred_dedicated_executable(
            actor,
            ActorRuntime::Pi,
            &identity_command,
            &environment,
        );
        let settings = actor
            .map(|a| {
                super::super::runtime_session::adapter::effective(
                    ActorRuntime::Pi,
                    &environment,
                    a.member_environment,
                )
            })
            .unwrap_or_default();
        let actor = actor.map(|actor| actor.ids);
        let mut command = prepare_command(&identity_command)?;
        if purpose == SessionPurpose::VoiceSecretary
            && command.iter().any(|arg| arg == "--exclude-tools")
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Secretary tool authority is owned by CCCC; remove --exclude-tools from the Pi command",
            ));
        }
        let parts = adapter::parts(
            ActorRuntime::Pi,
            &binding.root,
            &identity_command,
            &settings,
        );
        let slot = actor
            .map(|(g, a)| pi::launch_slot(home, g, a))
            .transpose()?;
        let stored = slot
            .as_ref()
            .and_then(|s| s.document.as_ref())
            .filter(|_| super::super::runtime_session::resume_enabled());
        let change = stored
            .map(|doc| {
                adapter::controlled(
                    ActorRuntime::Pi,
                    &binding.root,
                    &identity_command,
                    &environment,
                    &parts,
                    doc,
                    false,
                )
            })
            .transpose()?
            .flatten();
        let (identity, launch_parts) = super::super::runtime_session::pi::launch(
            &binding.root,
            &identity_command,
            &environment,
        )?;
        let cccc = super::super::codex_mcp::configure_actor_cli(home, &mut environment)?;
        #[cfg(test)]
        let cccc = cccc.or_else(|| environment.remove("PI_FIXTURE_CLI").map(PathBuf::from));
        let cccc = cccc.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "CCCC executable is unavailable for Pi MCP binding",
            )
        })?;
        let preferred = preferred.or_else(|| {
            super::launch_command::fallback_dedicated_executable(
                ActorRuntime::Pi,
                &identity_command,
                &environment,
                &cccc,
            )
        });
        let (group, actor_id, profile) =
            actor.map_or(("", "user", Some("full")), |(g, a)| (g, a, None));
        let mut mcp = acp_mcp_server(
            home,
            &cccc,
            group,
            actor_id,
            task_tool_profile(purpose, profile),
        );
        let generation = uuid::Uuid::new_v4().simple().to_string();
        add_mcp_session_identity(&mut mcp, &environment, purpose, &generation);
        let env = mcp["env"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| Some((item["name"].as_str()?.to_owned(), item["value"].clone())))
            .collect::<serde_json::Map<String, Value>>();
        let server =
            json!({"command":mcp["command"],"args":mcp["args"],"env":env,"exposure":"direct"});
        validate_mcp_configuration(&binding.root, &environment, &server)?;
        environment.insert("PI_SKIP_VERSION_CHECK".into(), "1".into());
        environment.insert("PI_TELEMETRY".into(), "0".into());
        if let Some(program) = preferred {
            command[0] = program.to_string_lossy().into_owned();
        } else {
            command = cccc_runtime::resolve_command_executable(&command, &environment);
        }
        let mut version = cccc_runtime::background_command(&command[0]);
        version
            .arg("--version")
            .current_dir(&binding.root)
            .envs(&environment);
        let output = cccc_runtime::capture_command_with_start_evidence(
            &mut version,
            None,
            Duration::from_secs(10),
            4096,
        )
        .await
        .map_err(|failure| {
            // A running --version command is still only a probe. Keep a
            // refused supervisor or a missing executable distinct.
            match failure {
                cccc_runtime::CommandError::Started(error) => not_started::version_probe(error),
                other => not_started::first_process(other, Path::new(&command[0]).is_file(), |e| e),
            }
        })?;
        require_supported_version(
            (output.status.success() && !output.stdout_truncated).then_some(&output.stdout),
            (!output.stderr_truncated).then_some(&output.stderr),
        )?;
        let sessions = if let Some((g, a)) = actor {
            let receipt = super::super::runtime_session::pi::receipt_path(home, g, a)?;
            super::super::runtime_session::pi::session_directory(&receipt, a)
        } else if purpose == SessionPurpose::VoiceSecretary {
            binding.root.join("pi-sessions")
        } else {
            home.daemon_dir().join("pi-analyst").join("sessions")
        };
        std::fs::create_dir_all(&sessions)?;
        let sessions = std::fs::canonicalize(sessions)?;
        let attempt = if let (Some(doc), Some(slot)) = (stored, slot.as_ref()) {
            let id = doc
                .get("provider_session_id")
                .and_then(Value::as_str)
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
            Some(resume_failure::begin_file(&slot.path, id, change.as_ref())?)
        } else {
            None
        };
        let restored = if let Some(doc) = stored {
            resume_failure::finish_launch(
                home,
                actor,
                attempt.as_ref(),
                pi::from_value(&Value::Object(doc.clone()), &sessions),
            )?
        } else if let Some(id) = resume {
            Some(super::super::runtime_session::pi::Resume {
                file: Some(super::super::runtime_session::pi::locate(&sessions, &id)?),
                id,
                attempted: true,
            })
        } else {
            None
        };
        let resumed = restored.as_ref().is_some_and(|session| session.attempted);
        let id = restored.as_ref().map_or_else(
            || uuid::Uuid::new_v4().to_string(),
            |session| session.id.clone(),
        );
        command.extend([
            "--mode".into(),
            "rpc".into(),
            "--session-dir".into(),
            sessions.to_string_lossy().into_owned(),
        ]);
        if let Some(file) = restored.as_ref().and_then(|session| session.file.as_ref()) {
            command.extend(["--session".into(), file.to_string_lossy().into_owned()]);
        } else {
            command.extend(["--session-id".into(), id.clone()]);
        }
        // Explicit extensions are session-only. Discovered extensions cannot introduce
        // an unowned RPC turn or replace CCCC task authority during startup.
        command.extend(["--no-extensions".into(), "-e".into(), "builtin:mcp".into()]);
        if purpose == SessionPurpose::VoiceSecretary {
            command.extend([
                "--no-context-files".into(),
                "--no-skills".into(),
                "--no-prompt-templates".into(),
                "--tools".into(),
                "read,bash,edit,write,grep,find,ls,mcp__cccc__*".into(),
            ]);
        }
        let owned = home.daemon_dir().join("pi-managed").join(&generation);
        std::fs::create_dir_all(&owned)?;
        let extension = owned.join("cccc.mjs");
        let mut cleanup_paths = vec![extension.clone()];
        let prepared = (|| -> io::Result<()> {
            write_private(
                &extension,
                format!(
                    "export default function(pi) {{ pi.registerMcpServer(\"cccc\", {}); }}\n",
                    serde_json::to_string(&server).map_err(io::Error::other)?
                )
                .as_bytes(),
            )?;
            command.extend(["-e".into(), extension.to_string_lossy().into_owned()]);
            let instructions = match purpose {
                SessionPurpose::VoiceSecretary => Some(launch_secretary::INSTRUCTIONS),
                SessionPurpose::VoiceAnalyst => Some(launch::ANALYST_INSTRUCTIONS),
                SessionPurpose::Actor => None,
            };
            if let Some(instructions) = instructions {
                let file = owned.join("instructions.md");
                write_private(&file, instructions.as_bytes())?;
                cleanup_paths.push(file.clone());
                command.extend([
                    "--append-system-prompt".into(),
                    file.to_string_lossy().into_owned(),
                ]);
            }
            Ok(())
        })();
        if let Err(error) = prepared {
            let _ = std::fs::remove_dir_all(&owned);
            return Err(error);
        }
        let (owner, stdin, stdout) = match process::spawn_member(
            &command,
            &binding.root,
            &environment,
            ActorRuntime::Pi,
            |e| e,
        ) {
            Ok(value) => value,
            Err(error) => {
                let _ = std::fs::remove_dir_all(&owned);
                return Err(error);
            }
        };
        let owner = Arc::new(owner);
        let protocol = PiRpcClient::new(stdin, stdout, generation.clone(), id.clone(), purpose);
        let mut protocol = match protocol {
            Ok(protocol) => protocol,
            Err(error) => {
                return resume_failure::finish_launch(
                    home,
                    actor,
                    attempt.as_ref(),
                    startup_failure(&owner, &owned, error),
                );
            }
        };
        let declared = super::launch_command::model_from_arguments(&identity_command);
        let initialized = async {
            let state = protocol
                .request("get_state", json!({}), Duration::from_secs(15))
                .await?;
            if state["isStreaming"] != false
                || state["isCompacting"] != false
                || state["pendingMessageCount"] != 0
            {
                return Err(io::Error::other(
                    "Pi did not initialize as an idle controlled session",
                ));
            }
            let file = state["sessionFile"]
                .as_str()
                .map(PathBuf::from)
                .ok_or_else(|| io::Error::other("Pi omitted its persistent session path"))?;
            super::super::runtime_session::pi::validate_path(&file, &sessions)?;
            if restored
                .as_ref()
                .and_then(|r| r.file.as_ref())
                .is_some_and(|p| p != &file)
                || (restored.is_some() && state["sessionId"] != id)
            {
                return Err(io::Error::other("Pi returned a different session file"));
            }
            let provider = state["model"]["provider"]
                .as_str()
                .filter(|p| !p.is_empty());
            if let Some(change) = change.as_ref() {
                confirm_pi(change, &id, &state, &identity_command)?;
                if let Some(previous) = stored.and_then(|doc| doc.get("provider_digest"))
                    && Some(previous)
                        != provider
                            .map(|p| json!(crate::ops::runtime_session::decision::digest(&p)))
                            .as_ref()
                {
                    return Err(crate::ops::runtime_session::decision::Conflict::Address.into_io());
                }
            }
            if purpose != SessionPurpose::VoiceSecretary {
                let receipt = if let (Some((g, a)), Some(slot)) = (actor, slot.as_ref()) {
                    let mut document = pi::document(
                        &identity,
                        launch_parts.as_ref(),
                        &id,
                        &file,
                        resumed,
                        &declared,
                    );
                    parts.insert_into(&mut document);
                    if let Some(provider) = provider {
                        document.insert(
                            "provider_digest".into(),
                            json!(crate::ops::runtime_session::decision::digest(&provider)),
                        );
                    }
                    slot.save(home, g, a, document, true)?;
                    super::super::runtime_session::native_acp::PromptReceipt::actor(
                        slot.path.clone(),
                        id.clone(),
                        resumed,
                    )
                } else {
                    super::super::runtime_session::native_acp::PromptReceipt::voice(
                        home,
                        id.clone(),
                        resumed,
                    )
                };
                protocol.set_prompt_receipt(receipt, actor.is_some() && restored.is_none());
            }
            Ok::<(), io::Error>(())
        }
        .await;
        if let Err(error) = initialized {
            protocol.close().await;
            return resume_failure::finish_launch(
                home,
                actor,
                attempt.as_ref(),
                startup_failure(&owner, &owned, error),
            );
        }
        Ok(Self {
            #[cfg(test)]
            binding,
            generation,
            runtime: ActorRuntime::Pi,
            endpoint: String::new(),
            thread_id: id,
            remote_tui_prefix: Vec::new(),
            environment,
            protocol: ManagedProtocol::Pi(protocol),
            process: Some(owner),
            auxiliary_processes: Vec::new(),
            native_tui_command: None,
            cleanup_paths: {
                cleanup_paths.push(owned);
                cleanup_paths
            },
            thread_resumed: resumed,
            delegations: tokio::sync::Mutex::new(HashMap::new()),
        })
    }
}

fn confirm_pi(grant: &Change, expected: &str, state: &Value, command: &[String]) -> io::Result<()> {
    let provider = state["model"]["provider"].as_str().unwrap_or_default();
    let name = state["model"]["id"].as_str().unwrap_or_default();
    let configured = command
        .windows(2)
        .find(|v| v[0] == "--provider")
        .map(|v| v[1].as_str())
        .or_else(|| command.iter().find_map(|v| v.strip_prefix("--provider=")));
    if provider.is_empty() || name.is_empty() || configured.is_some_and(|p| p != provider) {
        return Err(io::Error::other(
            "Pi did not confirm its selected provider and model",
        ));
    }
    let id = state["sessionId"].as_str().unwrap_or_default();
    let effort = state["thinkingLevel"]
        .as_str()
        .filter(|_| grant.original_effort != grant.target_effort);
    if grant.target_model.is_empty() && grant.original_model.is_empty() {
        return grant.confirm(expected, id, "", effort);
    }
    if grant.target_model == name {
        return grant.confirm(expected, id, name, effort);
    }
    let qualified = format!("{provider}/{name}");
    if id == expected && grant.target_model != qualified {
        // Pi accepts partial names. Do not disclose the profile's actual
        // model or any of the provider's response in a shared diagnostic.
        return Err(io::Error::other(
            "Pi selected a different model. Use the exact model ID listed by Pi and check --provider.",
        ));
    }
    grant.confirm(expected, id, &qualified, effort)
}

fn startup_failure(
    owner: &Arc<ChildOwner>,
    owned: &Path,
    startup: io::Error,
) -> io::Result<AnalystSession> {
    match owner.stop() {
        Ok(()) => {
            let _ = std::fs::remove_dir_all(owned);
            Err(startup)
        }
        Err(cleanup) => Err(io::Error::other(StartupCleanupFailure {
            owner: PendingManagedStartup(Arc::clone(owner)),
            startup,
            cleanup,
        })),
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn require_supported_version(stdout: Option<&[u8]>, stderr: Option<&[u8]>) -> io::Result<()> {
    const MINIMUM: (u64, u64, u64) = (1, 1, 0);
    let version = stdout.and_then(|bytes| {
        let text = std::str::from_utf8(bytes).ok()?.trim();
        if text.is_empty() {
            // Legacy Pi 0.73.1 prints just its version to stderr. That can
            // explain a refusal, but must never admit a launcher.
            let line = std::str::from_utf8(stderr?).ok()?.trim();
            return launch_command::version_number(line).filter(|v| *v < MINIMUM);
        }
        launch_command::version_number(text.strip_prefix("pi ").unwrap_or(text))
    });
    let reason = match version {
        Some(version) if version >= MINIMUM => return Ok(()),
        Some(_) => NotStarted::Outdated,
        None => NotStarted::Process,
    };
    Err(not_started::error(
        reason,
        io::ErrorKind::Unsupported,
        "Pi requires official @earendil-works/pi-coding-agent 1.1.0 or newer; the legacy @mariozechner package is unsupported".into(),
    ))
}

fn prepare_command(configured: &[String]) -> io::Result<Vec<String>> {
    let Some(program) = configured.first() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Pi command is empty",
        ));
    };
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let valid = name == "pi"
        || cfg!(windows)
            && matches!(
                name.to_ascii_lowercase().as_str(),
                "pi.exe" | "pi.cmd" | "pi.bat"
            );
    if !valid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Managed Pi requires the native pi executable, without a wrapper",
        ));
    }
    let mut normalized = vec![program.clone()];
    let mut index = 1;
    while index < configured.len() {
        let arg = &configured[index];
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(flag, value)| (flag, Some(value)));
        if matches!(
            flag,
            "--provider"
                | "--model"
                | "--thinking"
                | "--models"
                | "--tools"
                | "--exclude-tools"
                | "--system-prompt"
                | "--append-system-prompt"
                | "-t"
        ) {
            if let Some(value) = inline {
                if value.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Pi option is missing its value",
                    ));
                }
            } else {
                index += 1;
                if configured
                    .get(index)
                    .is_none_or(|value| value.is_empty() || value.starts_with('-'))
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Pi option is missing its value",
                    ));
                }
            }
        } else if !matches!(
            flag,
            "--offline"
                | "--no-approve"
                | "--approve"
                | "--no-context-files"
                | "--no-skills"
                | "--no-prompt-templates"
                | "--no-themes"
        ) || inline.is_some()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Pi profile contains an unsupported argument; session, RPC transport and extensions are owned by CCCC",
            ));
        }
        if let Some(value) = inline {
            normalized.extend([flag.to_owned(), value.to_owned()]);
        } else {
            normalized.push(arg.clone());
            if matches!(
                flag,
                "--provider"
                    | "--model"
                    | "--thinking"
                    | "--models"
                    | "--tools"
                    | "--exclude-tools"
                    | "--system-prompt"
                    | "--append-system-prompt"
                    | "-t"
            ) {
                normalized.push(configured[index].clone());
            }
        }
        index += 1;
    }
    Ok(normalized)
}

fn validate_mcp_configuration(
    cwd: &Path,
    environment: &BTreeMap<String, String>,
    expected: &Value,
) -> io::Result<()> {
    let home_key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = environment
        .get(home_key)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os(home_key).map(PathBuf::from))
        .ok_or_else(|| {
            io::Error::other("Pi provider home is unavailable; set PI_CODING_AGENT_DIR explicitly")
        });
    let agent = if let Some(value) = environment
        .get("PI_CODING_AGENT_DIR")
        .cloned()
        .or_else(|| std::env::var("PI_CODING_AGENT_DIR").ok())
        .filter(|value| !value.is_empty())
    {
        if value == "~" {
            home?
        } else if let Some(rest) = value
            .strip_prefix("~/")
            .or_else(|| value.strip_prefix("~\\"))
        {
            home?.join(rest)
        } else {
            PathBuf::from(value)
        }
    } else {
        home?.join(".pi").join("agent")
    };
    let agent = if agent.is_absolute() {
        agent
    } else {
        cwd.join(agent)
    };
    for file in [agent.join("mcp.json"), cwd.join(".pi").join("mcp.json")] {
        let bytes = match std::fs::read(file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return Err(io::Error::other("Pi MCP configuration is unreadable")),
        };
        let config: Value = serde_json::from_slice(&bytes)
            .map_err(|_| io::Error::other("Pi MCP configuration is invalid"))?;
        if config["mcpServers"].as_object().is_some_and(|servers| {
            servers.keys().any(|name| {
                // Pi validates [A-Za-z0-9_-] names, replaces '-' with '_',
                // then joins server and tool with '__'. Trailing '_' and
                // nested '__' namespaces would pass the CCCC tool allowlist.
                name != "cccc"
                    && format!("mcp__{}__", name.replace('-', "_")).starts_with("mcp__cccc__")
            })
        }) {
            return Err(io::Error::other(
                "An existing Pi MCP server conflicts with CCCC's reserved tool namespace; rename that server before managed startup",
            ));
        }
        if let Some(server) = config["mcpServers"].get("cccc")
            && server != expected
        {
            return Err(io::Error::other(
                "An existing Pi cccc MCP entry overrides the managed task binding; remove that conflicting entry or make its command, scope and direct exposure match",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn continuation_rejects_a_fuzzy_match_or_a_different_pi_provider() {
        let grant = Change {
            original_model: "a".into(),
            target_model: "b".into(),
            original_effort: String::new(),
            target_effort: String::new(),
        };
        let command = vec![
            "pi".to_owned(),
            "--provider".into(),
            "fixture".into(),
            "--model".into(),
            "b".into(),
        ];
        for (session, provider, model, ok) in [
            ("saved", "fixture", "b", true),
            ("saved", "other", "b", false),
            ("saved", "fixture", "beta", false),
            ("copy", "fixture", "b", false),
        ] {
            let result = confirm_pi(
                &grant,
                "saved",
                &json!({"sessionId":session,"model":{"provider":provider,"id":model}}),
                &command,
            );
            assert_eq!(result.is_ok(), ok);
            if model == "beta" {
                assert_eq!(
                    result
                        .expect_err("a fuzzy selection does not confirm the requested model")
                        .to_string(),
                    "Pi selected a different model. Use the exact model ID listed by Pi and check --provider."
                );
            }
        }
    }

    #[test]
    fn pi_native_version_and_command_admission_are_explicit() {
        require_supported_version(Some(b"1.1.0\n"), None).expect("minimum");
        require_supported_version(Some(b"pi v1.2.3\n"), Some(b"0.73.1")).expect("supported");
        for (output, reason) in [
            (Some(b"0.73.1".as_slice()), NotStarted::Outdated),
            (Some(b"1.0.99"), NotStarted::Outdated),
            (Some(b"garbage 1.1.0"), NotStarted::Process),
            (Some(b"1.0.0-beta"), NotStarted::Process),
            (Some(b"vv1.0.0"), NotStarted::Process),
            (None, NotStarted::Process),
        ] {
            let error = require_supported_version(output, None).expect_err("not supported");
            assert_eq!(not_started::from_io(&error), Some(reason));
        }
        for (out, err, reason) in [
            (
                Some(b" \n".as_slice()),
                b"0.73.1\n".as_slice(),
                NotStarted::Outdated,
            ),
            (None, b"0.73.1", NotStarted::Process),
            (Some(b"unknown"), b"0.73.1", NotStarted::Process),
            (Some(b""), b"warning\n0.73.1", NotStarted::Process),
            (Some(b""), b"1.1.0", NotStarted::Process),
        ] {
            let error = require_supported_version(out, Some(err)).expect_err("stderr never admits");
            assert_eq!(not_started::from_io(&error), Some(reason));
        }
        assert!(
            prepare_command(&[
                "pi".into(),
                "--provider".into(),
                "fixture".into(),
                "--model=fixture".into()
            ])
            .is_ok()
        );
        for arg in [
            "--mode=rpc",
            "--session-id=x",
            "--api-key=secret",
            "--extension=x",
            "prompt",
        ] {
            assert!(prepare_command(&["pi".into(), arg.into()]).is_err());
        }
        assert!(prepare_command(&["node".into(), "pi.js".into()]).is_err());
    }
    #[test]
    fn pi_conflicting_mcp_entry_is_rejected_without_rewriting() {
        let tmp = tempfile::tempdir().expect("create isolated Pi MCP configuration home");
        let agent = tmp.path().join("agent");
        std::fs::create_dir(&agent).expect("create Pi agent configuration directory");
        let file = agent.join("mcp.json");
        let bytes =
            br#"{"mcpServers":{"cccc":{"command":"wrong"},"extra":{"command":"unchanged"}}}"#;
        std::fs::write(&file, bytes).expect("write conflicting MCP fixture");
        let env = BTreeMap::from([(
            "PI_CODING_AGENT_DIR".into(),
            agent.to_string_lossy().into_owned(),
        )]);
        assert!(
            validate_mcp_configuration(
                tmp.path(),
                &env,
                &json!({"command":"cccc","exposure":"direct"})
            )
            .is_err()
        );
        assert_eq!(
            std::fs::read(file).expect("read unchanged conflicting MCP fixture"),
            bytes
        );
    }
    #[test]
    fn pi_mcp_names_cannot_alias_the_owned_cccc_tool_prefix() {
        let tmp = tempfile::tempdir().expect("create isolated namespace fixture home");
        let agent = tmp.path().join("agent");
        std::fs::create_dir(&agent).expect("create namespace fixture configuration directory");
        let file = agent.join("mcp.json");
        let env = BTreeMap::from([(
            "PI_CODING_AGENT_DIR".into(),
            agent.to_string_lossy().into_owned(),
        )]);
        for name in ["cccc__extra", "cccc--extra", "cccc_", "cccc-"] {
            let bytes = serde_json::to_vec(
                &json!({"mcpServers":{name:{"command":"fixture","exposure":"direct"}}}),
            )
            .expect("encode reserved MCP namespace fixture");
            std::fs::write(&file, &bytes).expect("write reserved MCP namespace fixture");
            let error = validate_mcp_configuration(
                tmp.path(),
                &env,
                &json!({"command":"cccc","exposure":"direct"}),
            )
            .expect_err("reserved MCP namespace must be rejected");
            assert!(error.to_string().contains("reserved tool namespace"));
            assert_eq!(
                std::fs::read(&file).expect("read unchanged reserved MCP fixture"),
                bytes
            );
        }
        for name in ["extra", "cccc_extra", "other-cccc"] {
            std::fs::write(
                &file,
                serde_json::to_vec(
                    &json!({"mcpServers":{name:{"command":"fixture","exposure":"direct"}}}),
                )
                .expect("encode nonconflicting MCP namespace fixture"),
            )
            .expect("write nonconflicting MCP namespace fixture");
            assert!(
                validate_mcp_configuration(
                    tmp.path(),
                    &env,
                    &json!({"command":"cccc","exposure":"direct"})
                )
                .is_ok()
            );
        }
    }
}
