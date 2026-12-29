use super::*;
use crate::ops::runtime_session::decision::Change;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::Arc;
use std::time::Duration;

impl AnalystSession {
    pub(super) async fn launch_prepared(
        binding: WorkspaceBinding,
        remote_tui_prefix: Vec<String>,
        command: Vec<String>,
        env: BTreeMap<String, String>,
        resume_thread_id: Option<String>,
        expected: Option<Change>,
        purpose: SessionPurpose,
    ) -> io::Result<Self> {
        Self::launch_prepared_with_cancel(
            binding,
            remote_tui_prefix,
            command,
            env,
            resume_thread_id,
            expected,
            purpose,
            None,
        )
        .await
    }

    /// `expected` is the model or reasoning change the resumed thread must
    /// report before the launch succeeds.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn launch_prepared_with_cancel(
        binding: WorkspaceBinding,
        remote_tui_prefix: Vec<String>,
        mut command: Vec<String>,
        env: BTreeMap<String, String>,
        resume_thread_id: Option<String>,
        expected: Option<Change>,
        purpose: SessionPurpose,
        mut cancellation: Option<tokio::sync::watch::Receiver<bool>>,
    ) -> io::Result<Self> {
        let generation = uuid::Uuid::new_v4().simple().to_string();
        if purpose == SessionPurpose::Actor {
            super::super::codex_mcp::set_app_server_mcp_env(
                &mut command,
                cccc_contracts::group_terminal::MEMBER_INSTANCE_ENV,
                &generation,
            );
        }
        let sandbox = super::launch_limits::sandbox_of(&command);
        let (process, lines) = lifecycle_timing::run_sync("codex.spawn", || {
            process::spawn_app_server(&command, &binding.root, &env)
        })?;
        let process = Arc::new(process);
        let work = async {
            let endpoint =
                lifecycle_timing::run("codex.endpoint", process::wait_for_endpoint(lines)).await?;
            Self::connect(ConnectConfig {
                binding,
                generation,
                endpoint,
                remote_tui_prefix,
                environment: env,
                sandbox,
                resume_thread_id,
                expected,
                process: Some(Arc::clone(&process)),
                delegations: HashMap::new(),
                purpose,
            })
            .await
        };
        tokio::pin!(work);
        let result = if let Some(cancel) = cancellation.as_mut() {
            if *cancel.borrow() {
                Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "managed startup cancelled",
                ))
            } else {
                tokio::select! {
                    result = &mut work => result,
                    _ = cancel.wait_for(|value| *value) => Err(io::Error::new(io::ErrorKind::Interrupted, "managed startup cancelled")),
                }
            }
        } else {
            work.await
        };
        match result {
            Err(startup) => Err(PendingManagedStartup::stop_after_failure(&process, startup)),
            result => result,
        }
    }

    pub(super) async fn connect(config: ConnectConfig) -> io::Result<Self> {
        let ConnectConfig {
            binding,
            generation,
            endpoint,
            remote_tui_prefix,
            environment,
            sandbox,
            resume_thread_id,
            expected,
            process,
            delegations,
            purpose,
        } = config;
        process::validate_loopback_endpoint(&endpoint)?;
        let socket =
            lifecycle_timing::run("codex.connect", protocol::connect_with_retry(&endpoint)).await?;
        let protocol = ProtocolClient::new(
            socket,
            generation.clone(),
            process.as_ref().map(Arc::downgrade),
        );
        protocol
            .request(
                "initialize",
                json!({
                    "clientInfo":{"name":match purpose {
                        SessionPurpose::VoiceAnalyst => "cccc-voice-analyst",
                        SessionPurpose::Actor => "cccc-actor",
                        SessionPurpose::VoiceSecretary => "cccc-voice-secretary",
                    },"version":env!("CARGO_PKG_VERSION")},
                    "capabilities":{"experimentalApi":true}
                }),
                Duration::from_secs(10),
            )
            .await?;
        let mut params = json!({
            "cwd": binding.root,
            "approvalPolicy":"never",
            "sandbox":sandbox.unwrap_or("danger-full-access"),
        });
        match purpose {
            SessionPurpose::VoiceAnalyst => {
                params["developerInstructions"] = json!(super::launch::ANALYST_INSTRUCTIONS);
            }
            SessionPurpose::Actor => {
                params["personality"] = json!("pragmatic");
                // An explicit value replaces Codex's developer instructions. Resolve
                // project settings in the same workspace as thread/start or resume.
                // This second copy is optional: the first delivery still carries the rules.
                if let Ok(effective) = protocol
                    .request(
                        "config/read",
                        json!({"includeLayers":false,"cwd":binding.root}),
                        Duration::from_secs(2),
                    )
                    .await
                    && let Some(instructions) = actor_developer_instructions(&effective)
                {
                    params["developerInstructions"] = Value::String(instructions);
                }
            }
            SessionPurpose::VoiceSecretary => {
                params
                    .as_object_mut()
                    .expect("thread params")
                    .remove("sandbox");
                params["permissions"] = super::launch_secretary::profile_params(&environment)?;
                params["developerInstructions"] = json!(super::launch_secretary::INSTRUCTIONS);
                params["baseInstructions"] = json!(
                    "You are a task-bound document and research agent. Follow the host developer instructions and use only the tools available in this task."
                );
                // Config maps merge with the user's config. Replacing mcp_servers
                // alone does not remove inherited servers, so disable every
                // server except this task's uniquely named host endpoint.
                let effective = protocol
                    .request(
                        "config/read",
                        json!({"includeLayers":false}),
                        Duration::from_secs(10),
                    )
                    .await?;
                for feature in [
                    "apps",
                    "plugins",
                    "browser_use",
                    "browser_use_external",
                    "hooks",
                    "multi_agent",
                ] {
                    if effective["config"]["features"][feature] == true {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "Codex host policy did not disable non-secretary capabilities",
                        ));
                    }
                }
                let own = environment
                    .get(super::launch_secretary::PROFILE_ENV)
                    .expect("validated permission identity");
                let servers = effective["config"]["mcp_servers"]
                    .as_object()
                    .ok_or_else(|| {
                        io::Error::other("Codex did not expose its effective MCP configuration")
                    })?;
                if !servers.contains_key(own) {
                    return Err(io::Error::other("Task MCP endpoint is missing"));
                }
                let mut overrides = serde_json::Map::new();
                for name in servers.keys().filter(|name| *name != own) {
                    overrides.insert(format!("mcp_servers.{name}.enabled"), json!(false));
                }
                let skills = protocol
                    .request(
                        "skills/list",
                        json!({"cwds":[binding.root]}),
                        Duration::from_secs(10),
                    )
                    .await?;
                let mut disabled = Vec::new();
                for entry in skills["data"]
                    .as_array()
                    .ok_or_else(|| io::Error::other("Codex did not expose its effective skills"))?
                {
                    for skill in entry["skills"]
                        .as_array()
                        .ok_or_else(|| io::Error::other("Codex skills response is incomplete"))?
                    {
                        let path = skill["path"]
                            .as_str()
                            .ok_or_else(|| io::Error::other("Codex skill path is missing"))?;
                        disabled.push(json!({"path":path,"enabled":false}));
                    }
                }
                overrides.insert("skills.config".into(), json!(disabled));
                params["config"] = json!(overrides);
            }
        }
        // app-server does not apply a `-m`/`--model` given before `app-server`:
        // a thread opens on the model its config.toml names unless the request
        // names one. Ask for the model the command declares, new or resumed.
        let model = super::launch_command::model_from_arguments(&remote_tui_prefix);
        if !model.is_empty() {
            params["model"] = json!(model);
        }
        let requested_thread_id = resume_thread_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let (started, thread_resumed) = if let Some(thread_id) = requested_thread_id {
            let mut resume_params = params.clone();
            resume_params["threadId"] = json!(thread_id);
            // Like the model, a reasoning effort given before `app-server`
            // does not reach a resumed thread unless the request names it.
            if purpose == SessionPurpose::Actor {
                let effort = crate::ops::runtime_session::codex_reasoning_effort(
                    remote_tui_prefix.get(1..).unwrap_or_default(),
                );
                if !effort.is_empty() {
                    resume_params["config"]["model_reasoning_effort"] = json!(effort);
                }
            }
            // Only the thread id is used. Full history arrives as one websocket
            // frame that outgrows its size limit on long threads, and the
            // disconnect then repeats on every reconnect.
            resume_params["excludeTurns"] = json!(true);
            match protocol
                .request("thread/resume", resume_params, Duration::from_secs(20))
                .await
            {
                Ok(started) => (started, true),
                Err(error) => return Err(error),
            }
        } else {
            // Stock Codex TUI can resume legacy history, which lets Web attach to this thread.
            params["historyMode"] = json!("legacy");
            (
                protocol
                    .request("thread/start", params, Duration::from_secs(20))
                    .await?,
                false,
            )
        };
        // Deliver nothing to a conversation that may have more access than its
        // member's command says.
        if let Some(sandbox) = sandbox
            && started["sandbox"]["type"] != super::launch_limits::reported_sandbox(sandbox)
        {
            return Err(super::UnkeptLimit::error(
                super::UnkeptLimit::UNCONFIRMED,
                sandbox,
            ));
        }
        if purpose == SessionPurpose::VoiceSecretary
            && (started["activePermissionProfile"]["id"].as_str()
                != environment
                    .get(super::launch_secretary::PROFILE_ENV)
                    .map(String::as_str)
                || started["sandbox"]["type"] != "workspaceWrite"
                || started["sandbox"]["networkAccess"] != false
                || !confirms_secretary_root(&started["runtimeWorkspaceRoots"], &binding.root))
        {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "This Codex version did not confirm the secretary permission profile. Update Codex before using the global secretary.",
            ));
        }
        let thread_id = started
            .get("thread")
            .and_then(|thread| thread.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| io::Error::other("Codex app-server returned an empty thread id"))?
            .to_owned();
        if thread_resumed && requested_thread_id.is_some_and(|requested| requested != thread_id) {
            return Err(io::Error::other(
                "Codex app-server resumed a different thread",
            ));
        }
        // A changed model or reasoning effort must be reported back before
        // anything is delivered; the caller records the failure otherwise.
        if let (Some(change), Some(requested), true) =
            (expected.as_ref(), requested_thread_id, thread_resumed)
        {
            crate::ops::runtime_session::confirm_codex_resume(change, requested, &started)?;
        }
        if !thread_resumed {
            // thread/start reserves an id/path but does not persist an empty
            // rollout. Native TUI resume needs that rollout, even on the same
            // app-server. Naming the new thread materializes it without a model
            // turn or synthetic conversation item; never rename resumed history.
            let name = match purpose {
                SessionPurpose::Actor => "CCCC Actor",
                SessionPurpose::VoiceAnalyst => "CCCC Voice Analyst",
                SessionPurpose::VoiceSecretary => "CCCC Voice Secretary",
            };
            protocol
                .request(
                    "thread/name/set",
                    json!({"threadId":thread_id,"name":name}),
                    Duration::from_secs(20),
                )
                .await?;
            let persisted = protocol
                .request(
                    "thread/read",
                    json!({"threadId":thread_id,"includeTurns":true}),
                    Duration::from_secs(20),
                )
                .await?;
            if persisted["thread"]["id"].as_str() != Some(thread_id.as_str())
                || !persisted["thread"]["turns"].is_array()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Codex did not expose the new thread's durable history for terminal resume",
                ));
            }
        }
        Ok(Self {
            #[cfg(test)]
            binding,
            generation,
            endpoint,
            thread_id,
            remote_tui_prefix,
            environment,
            protocol: ManagedProtocol::Codex(protocol),
            process,
            auxiliary_processes: Vec::new(),
            native_tui_command: None,
            cleanup_paths: Vec::new(),
            runtime: cccc_contracts::ActorRuntime::Codex,
            thread_resumed,
            delegations: tokio::sync::Mutex::new(delegations),
        })
    }

    #[cfg(test)]
    pub(crate) async fn connect_for_test(
        binding: WorkspaceBinding,
        generation: String,
        endpoint: String,
        codex_executable: PathBuf,
    ) -> io::Result<Self> {
        Self::connect(ConnectConfig {
            binding,
            generation,
            endpoint,
            remote_tui_prefix: vec![codex_executable.to_string_lossy().into_owned()],
            environment: BTreeMap::new(),
            sandbox: None,
            resume_thread_id: None,
            expected: None,
            process: None,
            delegations: HashMap::new(),
            purpose: SessionPurpose::VoiceAnalyst,
        })
        .await
    }
}

fn actor_developer_instructions(effective: &Value) -> Option<String> {
    // Codex reports an unset value as null. A missing field is not evidence
    // that there is nothing to preserve.
    let prior = match effective.pointer("/config/developer_instructions")? {
        Value::Null => "",
        Value::String(text) => text.as_str(),
        _ => return None,
    };
    let rules = cccc_core::system_prompt::standing_rules();
    Some(if prior.is_empty() {
        rules
    } else {
        format!("{prior}\n\n{rules}")
    })
}

/// The secretary's permission profile names exactly one workspace root: the
/// bound directory, in whatever spelling Codex reports it.
fn confirms_secretary_root(roots: &Value, root: &std::path::Path) -> bool {
    matches!(
        roots.as_array().map(Vec::as_slice),
        Some([Value::String(reported)]) if super::launch::names_workspace(reported, root)
    )
}

#[cfg(test)]
mod secretary_root_tests {
    use super::confirms_secretary_root;
    use serde_json::{Value, json};

    #[test]
    fn the_root_is_one_reported_path_naming_the_bound_directory() {
        let temp = tempfile::tempdir().expect("tempdir");
        let work = temp.path().join("work");
        let other = temp.path().join("other");
        std::fs::create_dir(&work).expect("work directory");
        std::fs::create_dir(&other).expect("other directory");
        let root = work.canonicalize().expect("canonical root");
        // The canonical path and another spelling of it name the directory.
        assert!(confirms_secretary_root(&json!([root]), &root));
        assert!(confirms_secretary_root(
            &json!([other.join("..").join("work")]),
            &root
        ));
        // Another or a missing directory, any other number of roots, or a
        // non-string does not.
        assert!(!confirms_secretary_root(&json!([other]), &root));
        assert!(!confirms_secretary_root(
            &json!([temp.path().join("missing")]),
            &root
        ));
        assert!(!confirms_secretary_root(&json!([root, root]), &root));
        assert!(!confirms_secretary_root(&json!([]), &root));
        assert!(!confirms_secretary_root(&json!([1]), &root));
        assert!(!confirms_secretary_root(&Value::Null, &root));
    }

    #[test]
    fn a_relative_root_does_not_name_the_bound_directory() {
        // From the daemon's own directory `.` resolves to the root, but a
        // relative path does not say which workspace Codex means.
        let here = std::env::current_dir()
            .and_then(|here| here.canonicalize())
            .expect("canonical current directory");
        assert!(!confirms_secretary_root(&json!(["."]), &here));
    }

    /// Codex on Windows reports the workspace without the verbatim prefix that
    /// `fs::canonicalize` adds: `\\?\C:\…` as `C:\…`, and `\\?\UNC\server\…`
    /// as `\\server\…`.
    #[cfg(windows)]
    #[test]
    fn windows_accepts_the_root_without_its_verbatim_prefix() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().canonicalize().expect("canonical root");
        let spelled = root.to_str().expect("UTF-8 path");
        let plain = match spelled.strip_prefix(r"\\?\UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => spelled
                .strip_prefix(r"\\?\")
                .expect("verbatim root")
                .to_owned(),
        };
        assert!(confirms_secretary_root(&json!([plain]), &root));
    }
}
