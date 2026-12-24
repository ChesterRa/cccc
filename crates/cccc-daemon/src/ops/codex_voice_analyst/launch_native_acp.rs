use super::super::runtime_session::{self, adapter, resume_failure};
use super::*;

impl AnalystSession {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn launch_native_acp(
        home: &HomeLayout,
        binding: WorkspaceBinding,
        runtime: ActorRuntime,
        command: Vec<String>,
        mut env: BTreeMap<String, String>,
        resume: Option<String>,
        purpose: SessionPurpose,
        actor: Option<ManagedActorLaunch<'_>>,
        viewer: bool,
    ) -> io::Result<Self> {
        let options = native_acp::options(runtime, &command)?;
        let mut launch_command = options.command.clone();
        cccc_runtime::inherit_acp_login_environment(runtime, &mut env);
        let admission = nonempty_environment_values(&env);
        let private_values = match &actor {
            Some(actor) => acp::PrivateValues::SeparateAdmission {
                diagnostics: actor.diagnostic_values.to_vec(),
                admission,
            },
            None => acp::PrivateValues::DiagnosticsAndAdmission(admission),
        };
        let preferred = actor
            .as_ref()
            .and_then(|actor| actor.preferred_executable.map(Path::to_path_buf))
            .or_else(|| {
                cccc_runtime::resolve_launch_executable(
                    runtime,
                    &launch_command[0],
                    &env,
                    &binding.root,
                )
            });
        let settings = actor
            .map(|a| {
                super::super::runtime_session::adapter::effective(
                    runtime,
                    &env,
                    a.member_environment,
                )
            })
            .unwrap_or_default();
        let actor = actor.map(|actor| actor.ids);
        if runtime == ActorRuntime::Auggie {
            env.insert("AUGMENT_DISABLE_AUTO_UPDATE".into(), "1".into());
        }
        let identity_command = if command.is_empty() {
            cccc_runtime::default_command_for(runtime, cccc_contracts::RuntimeMode::Acp)
        } else {
            command.clone()
        };
        let (identity, launch_parts) = super::super::runtime_session::native_acp::launch(
            &binding.root,
            &identity_command,
            &env,
        );
        let receipt_path = actor
            .map(|(g, a)| runtime_session::native_acp::receipt_path(home, g, a, runtime))
            .transpose()?;
        let current = adapter::parts(runtime, &binding.root, &identity_command, &settings);
        let mut change = None;
        let resume = if let Some(path) = receipt_path.as_ref() {
            if runtime_session::resume_enabled()
                && let Some((doc, id)) = runtime_session::native_acp::read_attempted(path)?
            {
                change = adapter::controlled(
                    runtime,
                    &binding.root,
                    &identity_command,
                    &env,
                    &current,
                    &doc,
                    runtime == ActorRuntime::Kimi && command.is_empty(),
                )?;
                Some(id)
            } else {
                None
            }
        } else {
            resume
        };
        let cccc = super::super::codex_mcp::configure_actor_cli(home, &mut env)?;
        #[cfg(test)]
        let cccc = cccc.or_else(|| env.remove("ACP_FIXTURE_CLI").map(PathBuf::from));
        let cccc = cccc.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "CCCC executable is unavailable for ACP MCP binding",
            )
        })?;
        // Use the same selected program for ancillary calls and the ACP spawn.
        // This also resolves Windows shims before handing them to Command.
        if let Some(executable) = preferred.or_else(|| {
            super::super::codex_mcp::resolve_launch_fallback(
                runtime,
                &launch_command[0],
                &env,
                &binding.root,
                Some(&cccc),
            )
        }) {
            launch_command[0] = executable.to_string_lossy().into_owned();
        }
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
        add_mcp_session_identity(&mut mcp, &env, purpose, &generation);
        if runtime == ActorRuntime::Omp {
            super::super::runtime_mcp::omp::configure(
                home,
                &binding.root,
                &mut launch_command,
                &mut env,
                false,
            )?;
            if let Some(id) = cccc_core::build_info::source_id()
                && let Some(values) = mcp["env"].as_array_mut()
            {
                values.push(serde_json::json!({"name":"CCCC_MCP_BUILD","value":id}));
            }
        }
        let gateway_editor = (runtime == ActorRuntime::Hermes && viewer).then(|| {
            // Hermes hashes the descriptor its ACP adapter serializes. Its
            // schema includes a null `_meta` at both levels when absent.
            mcp["_meta"] = Value::Null;
            if let Some(values) = mcp["env"].as_array_mut() {
                for entry in values {
                    entry["_meta"] = Value::Null;
                }
            }
            serde_json::json!({"mcp_servers":[mcp.clone()]})
        });
        if runtime == ActorRuntime::Qoder && purpose == SessionPurpose::VoiceSecretary {
            // Per-session task tools are the only MCP servers for this worker.
            launch_command.push("--strict-mcp-config".into());
        }
        if runtime == ActorRuntime::Copilot {
            if purpose == SessionPurpose::VoiceSecretary {
                let mut catalog = cccc_runtime::background_tokio_command(&launch_command[0]);
                catalog
                    .args(["--no-auto-update", "mcp", "list", "--json"])
                    .current_dir(&binding.root)
                    .envs(&env)
                    .kill_on_drop(true);
                let output =
                    tokio::time::timeout(std::time::Duration::from_secs(10), catalog.output())
                        .await
                        .map_err(|_| {
                            io::Error::new(
                                io::ErrorKind::TimedOut,
                                "Copilot MCP catalog inspection timed out",
                            )
                        })??;
                if !output.status.success() {
                    return Err(io::Error::other(
                        "Copilot MCP catalog inspection failed; no secretary prompt was sent",
                    ));
                }
                let catalog: Value = serde_json::from_slice(&output.stdout)
                    .map_err(|_| io::Error::other("Copilot returned an invalid MCP catalog"))?;
                restrict_secretary_copilot_mcp(&mut launch_command, &catalog)?;
            }
            // Process-local stdio MCP injection: the official ACP session
            // mcpServers surface currently accepts remote servers only.
            let env = mcp["env"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    Some((entry["name"].as_str()?.to_owned(), entry["value"].clone()))
                })
                .collect::<serde_json::Map<String, Value>>();
            // This configuration contains only the CCCC-scoped transport
            // identity, no provider credentials and no global config writes.
            launch_command.extend(super::super::runtime_mcp::copilot_mcp_args(&cccc, env));
        }
        let gateway_private_values = gateway_editor
            .as_ref()
            .map(|_| private_values.diagnostics().to_vec());
        let attempt = if let (Some(path), Some(id)) = (receipt_path.as_ref(), resume.as_deref()) {
            Some(resume_failure::begin_file(path, id, change.as_ref())?)
        } else {
            None
        };
        let (process, stdin, stdout) = process::spawn_member(
            &launch_command,
            &binding.root,
            &env,
            runtime,
            |error| {
                let missing = error.kind() == io::ErrorKind::NotFound;
                if runtime == ActorRuntime::Vibe && missing {
                    io::Error::new(
                        error.kind(),
                        format!(
                            "Install stable Mistral Vibe {} or newer on the CCCC host and put vibe-acp on its PATH",
                            cccc_runtime::VIBE_ACP_VERSION
                        ),
                    )
                } else if runtime == ActorRuntime::Qoder && missing {
                    io::Error::new(
                        error.kind(),
                        format!(
                            "Install stable Qoder CLI {} or newer on the CCCC host and put qoder or qodercli on its PATH",
                            cccc_runtime::QODER_ACP_VERSION
                        ),
                    )
                } else {
                    error
                }
            },
        )?;
        let protocol = AcpClient::new_with_private_values(
            stdin,
            stdout,
            generation.clone(),
            native_acp::name(runtime),
            if options.unrestricted {
                acp::PermissionPolicy::AllowOnce
            } else {
                acp::PermissionPolicy::Interactive
            },
            acp::PromptCompletion::ResponseWithActivityReceipt,
            private_values,
        )?;
        let initialized = native_acp::initialize(
            &protocol,
            runtime,
            &binding.root,
            resume.as_deref(),
            mcp,
            &options,
            change.as_ref(),
        )
        .await;
        let (id, resumed) = match initialized {
            Ok(result) => result,
            Err(error) => {
                protocol.close().await;
                let error =
                    native_acp::setup_required(error, &launch_command, &options.command[0], &env);
                if native_acp::hermes_setup(&error).is_some()
                    || AcpAuthenticationRequired::from_io(&error).is_some()
                {
                    process.stop()?;
                    resume_failure::cancel_file_attempt(attempt.as_ref())?;
                    return Err(error);
                }
                if attempt.is_some() {
                    let error =
                        PendingManagedStartup::stop_after_failure(&Arc::new(process), error);
                    return resume_failure::acp_load_error(home, actor, attempt.as_ref(), error);
                }
                process.stop()?;
                return Err(io::Error::new(
                    error.kind(),
                    format!(
                        "{} ACP initialization failed; check native CLI login and launch options. Attempted sessions are never replaced automatically: {error}",
                        native_acp::name(runtime)
                    ),
                ));
            }
        };
        let selection = Some((
            if viewer {
                RuntimeMode::Default
            } else {
                RuntimeMode::Acp
            },
            &current,
        ));
        let receipt = if purpose != SessionPurpose::VoiceSecretary {
            let receipt = if let Some(path) = receipt_path.as_ref() {
                super::super::runtime_session::native_acp::PromptReceipt::actor(
                    path.clone(),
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
            Some(receipt)
        } else {
            None
        };
        let native_tui_command =
            viewer.then(|| native_acp::hermes_viewer(&options, &launch_command[0], &id));
        let (protocol, process) = if let Some(editor) = gateway_editor {
            let gateway = hermes_gateway::HermesGateway::attach(
                hermes_gateway::Launch {
                    executable: launch_command[0].clone(),
                    profile: options.profile,
                    workspace: binding.root.clone(),
                    environment: env.clone(),
                    editor,
                    allow_once: options.unrestricted,
                    private_values: gateway_private_values.unwrap_or_default(),
                },
                id.clone(),
                generation.clone(),
                purpose,
                receipt.expect("a shared Hermes session records its receipt"),
            )
            .await;
            protocol.close().await;
            // The temporary ACP process still belongs to this launch until
            // its stop is confirmed, even if Gateway has already attached.
            if let Err(cleanup) = process.stop() {
                let startup = match gateway {
                    Ok(gateway) => {
                        gateway.close().await;
                        io::Error::other("Hermes could not finish its ACP handoff")
                    }
                    Err(error) => error,
                };
                return resume_failure::finish_launch(
                    home,
                    actor,
                    attempt.as_ref(),
                    Err(io::Error::other(StartupCleanupFailure {
                        owner: PendingManagedStartup(Arc::new(process)),
                        startup,
                        cleanup,
                    })),
                );
            }
            let gateway = resume_failure::finish_launch(
                home,
                actor,
                attempt.as_ref(),
                gateway.map_err(|error| {
                    if purpose == SessionPurpose::VoiceAnalyst {
                        io::Error::other(crate::ops::hermes_runtime::HermesLaunchFailure::Gateway)
                    } else {
                        error
                    }
                }),
            )?;
            (ManagedProtocol::Hermes(gateway), None)
        } else {
            if let Some(receipt) = receipt {
                protocol.set_prompt_receipt(receipt);
            }
            (ManagedProtocol::Acp(protocol), Some(Arc::new(process)))
        };
        if let Some(path) = receipt_path.as_ref()
            && let Err(error) = super::super::runtime_session::native_acp::record(
                path,
                &identity,
                &launch_parts,
                &id,
                resumed,
                selection,
            )
        {
            let _ = protocol.close().await;
            return resume_failure::finish_launch(
                home,
                actor,
                attempt.as_ref(),
                Err(match &process {
                    Some(owner) => PendingManagedStartup::stop_after_failure(owner, error),
                    None => error,
                }),
            );
        }
        Ok(Self {
            #[cfg(test)]
            binding,
            generation,
            runtime,
            endpoint: String::new(),
            thread_id: id,
            remote_tui_prefix: Vec::new(),
            environment: env,
            protocol,
            process,
            auxiliary_processes: Vec::new(),
            native_tui_command,
            cleanup_paths: Vec::new(),
            thread_resumed: resumed,
            delegations: tokio::sync::Mutex::new(HashMap::new()),
        })
    }
}

fn restrict_secretary_copilot_mcp(command: &mut Vec<String>, catalog: &Value) -> io::Result<()> {
    let servers = catalog["mcpServers"]
        .as_object()
        .ok_or_else(|| io::Error::other("Copilot returned an unsupported MCP catalog"))?;
    for name in servers.keys().filter(|name| name.as_str() != "cccc") {
        command.extend(["--disable-mcp-server".into(), name.clone()]);
    }
    if !command.iter().any(|arg| arg == "--disable-builtin-mcps") {
        command.push("--disable-builtin-mcps".into());
    }
    command.extend(["--enable-mcp-server".into(), "cccc".into()]);
    if !command.iter().any(|arg| arg == "--no-custom-instructions") {
        command.push("--no-custom-instructions".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn secretary_disables_inherited_copilot_servers_without_changing_yolo() {
        let mut command = vec!["copilot".into(), "--allow-all".into(), "--acp".into()];
        restrict_secretary_copilot_mcp(
            &mut command,
            &json!({"mcpServers":{"cccc":{},"user-extra":{},"plugin-extra":{}}}),
        )
        .expect("restrict catalog");
        assert!(command.iter().any(|arg| arg == "--allow-all"));
        assert!(
            command
                .windows(2)
                .any(|args| args == ["--disable-mcp-server", "user-extra"])
        );
        assert!(
            command
                .windows(2)
                .any(|args| args == ["--disable-mcp-server", "plugin-extra"])
        );
        assert!(
            !command
                .windows(2)
                .any(|args| args == ["--disable-mcp-server", "cccc"])
        );
        assert!(restrict_secretary_copilot_mcp(&mut command, &json!({})).is_err());
    }
}
