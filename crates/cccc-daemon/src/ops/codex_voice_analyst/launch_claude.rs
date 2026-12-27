use super::*;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::io;

impl AnalystSession {
    /// `host` is the start environment the caller captured; without one, a
    /// member's launch record or this process supplies it.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn launch_claude(
        home: &HomeLayout,
        binding: WorkspaceBinding,
        command: Vec<String>,
        mut environment: BTreeMap<String, String>,
        host: Option<BTreeMap<String, String>>,
        requested_session_id: Option<String>,
        purpose: SessionPurpose,
        actor: Option<ManagedActorLaunch<'_>>,
    ) -> io::Result<Self> {
        let preferred = super::launch_command::preferred_dedicated_executable(
            actor,
            ActorRuntime::Claude,
            &command,
            &environment,
        );
        let actor = actor.map(|actor| actor.ids);
        let generation = uuid::Uuid::new_v4().simple().to_string();
        let cccc = super::super::codex_mcp::configure_actor_cli(home, &mut environment)?
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "CCCC executable is unavailable for Claude MCP binding",
                )
            })?;
        let preferred = preferred.or_else(|| {
            super::launch_command::fallback_dedicated_executable(
                ActorRuntime::Claude,
                &command,
                &environment,
                &cccc,
            )
        });
        environment.insert(
            "CCCC_HOME".into(),
            home.root().to_string_lossy().into_owned(),
        );
        let (group_id, actor_id, tool_profile, settings_key) = actor.map_or_else(
            || ("", "user", Some("full"), "voice-analyst".to_owned()),
            |(group_id, actor_id)| {
                (
                    group_id,
                    actor_id,
                    None,
                    format!("actor:{group_id}:{actor_id}"),
                )
            },
        );
        let tool_profile = task_tool_profile(purpose, tool_profile);
        let settings_key = if purpose == SessionPurpose::VoiceSecretary {
            format!("voice-secretary:{generation}")
        } else {
            settings_key
        };
        environment.insert("CCCC_GROUP_ID".into(), group_id.into());
        environment.insert("CCCC_ACTOR_ID".into(), actor_id.into());
        if let Some(tool_profile) = tool_profile {
            environment.insert("CCCC_MCP_TOOL_PROFILE".into(), tool_profile.into());
        }
        let mut mcp_environment = serde_json::Map::from_iter([
            (
                "CCCC_HOME".into(),
                json!(home.root().to_string_lossy().into_owned()),
            ),
            ("CCCC_GROUP_ID".into(), json!(group_id)),
            ("CCCC_ACTOR_ID".into(), json!(actor_id)),
        ]);
        if let Some((group, actor)) = actor
            && let Some(file) = crate::session_owner::mcp_binding_file(group, actor)
        {
            mcp_environment.insert(
                cccc_core::owned_mcp::BINDING_FILE_ENV.into(),
                json!(file.to_string_lossy()),
            );
        }
        if purpose == SessionPurpose::Actor {
            mcp_environment.insert(
                cccc_contracts::group_terminal::MEMBER_INSTANCE_ENV.into(),
                json!(generation),
            );
        }
        if let Some(tool_profile) = tool_profile {
            mcp_environment.insert("CCCC_MCP_TOOL_PROFILE".into(), json!(tool_profile));
        }
        if purpose == SessionPurpose::VoiceSecretary
            && let Some(path) = environment.get("CCCC_SECRETARY_TASK_TOKEN_FILE")
        {
            mcp_environment.insert("CCCC_SECRETARY_TASK_TOKEN_FILE".into(), json!(path));
        }
        if actor.is_none()
            && let Some(origin) = environment.get(cccc_core::voice_notifications::ORIGIN_ENV)
        {
            mcp_environment.insert(
                cccc_core::voice_notifications::ORIGIN_ENV.into(),
                json!(origin),
            );
        }
        if purpose == SessionPurpose::VoiceAnalyst
            && let Some(instance) =
                environment.get(cccc_contracts::group_terminal::CHET_INSTANCE_ENV)
        {
            mcp_environment.insert(
                cccc_contracts::group_terminal::CHET_INSTANCE_ENV.into(),
                json!(instance),
            );
        }
        let mcp_server = json!({
            "command":cccc,
            "args":["mcp"],
            "env":mcp_environment,
        });
        let session_command = command.clone();
        let inherited = host.or_else(|| {
            actor.and_then(|(group, actor)| crate::session_owner::launch_environment(group, actor))
        });
        let config_dir = actor
            .map(|_| claude::config_dir(&environment, inherited.as_ref()))
            .transpose()?;
        // What a member's record compares; the launch adds only CCCC's own options.
        let record =
            config_dir
                .as_deref()
                .map(|config_dir| super::super::runtime_session::ClaudeLaunch {
                    cwd: &binding.root,
                    command: &session_command,
                    environment: &environment,
                    config_dir,
                });
        let resume_plan = match (actor, &record) {
            (Some((group_id, actor_id)), Some(launch)) => {
                super::super::runtime_session::prepare_claude_managed_session(
                    home, group_id, actor_id, launch,
                )?
            }
            _ => None,
        };
        let prepared = if let Some(inherited) = inherited.as_ref() {
            claude::prepare_with_host(
                home,
                &command,
                &environment,
                &binding.root,
                &settings_key,
                purpose,
                mcp_server,
                inherited,
                preferred.as_deref(),
            )
        } else {
            claude::prepare(
                home,
                &command,
                &environment,
                &binding.root,
                &settings_key,
                purpose,
                mcp_server,
                preferred.as_deref(),
            )
        };
        // A launcher refusal precedes even an attempted resume. Keep the
        // normal cleanup path, including for a temporary secretary.
        let version = match &prepared {
            Ok(launch) => launch.check_version(&binding.root).await,
            Err(_) => Ok(()),
        };
        let resume_attempt = match (actor, resume_plan) {
            (Some((group, member)), Some(plan)) if version.is_ok() => {
                Some(plan.begin(home, group, member)?)
            }
            _ => None,
        };
        let resume_session_id = resume_attempt
            .as_ref()
            .map(|attempt| attempt.session_id.as_str())
            .or(requested_session_id.as_deref());
        let rebuild = resume_attempt
            .as_ref()
            .and_then(|attempt| attempt.rebuild.as_ref())
            .map(|rebuild| claude::Rebuild {
                models: &rebuild.models,
                cccc_moved: rebuild.cccc_moved,
            });
        let result = match version.and(prepared) {
            Ok(prepared) => {
                if let Some((group_id, actor_id)) = actor {
                    crate::session_owner::protect_detached_work(group_id, actor_id)?;
                }
                // Transcript validation holds a large future. Keep it off the
                // managed worker's stack, including unoptimized native builds.
                Box::pin(claude::launch(
                    prepared,
                    &binding.root,
                    &generation,
                    purpose,
                    resume_session_id,
                    resume_attempt
                        .as_ref()
                        .is_some_and(|attempt| attempt.cold_only),
                    rebuild.as_ref(),
                ))
                .await
            }
            Err(error) => Err(claude::LaunchFailure {
                error,
                resume_selected: resume_session_id.is_some(),
                job_absence_confirmed: true,
            }),
        };
        let mut launched = match result {
            Ok(launched) => launched,
            Err(failure) => {
                if failure.job_absence_confirmed
                    && let Some((group_id, actor_id)) = actor
                {
                    crate::session_owner::confirm_detached_work_stopped(group_id, actor_id)?;
                }
                let error = failure.error;
                if purpose == SessionPurpose::VoiceSecretary
                    && claude::cleanup_secretary_owner(home, &binding.root)
                        .await
                        .is_ok()
                {
                    claude::remove_secretary_settings(home, &settings_key)?;
                }
                if let Some((group_id, actor_id)) = actor
                    && failure.resume_selected
                    && let Some(attempt) = resume_attempt.as_ref()
                    && let Some((diagnostic, blocked)) = claude::resume_diagnostic(&error)
                {
                    let limited = super::super::runtime_session::record_claude_resume_failure(
                        home, group_id, actor_id, attempt, diagnostic, blocked,
                    )?;
                    return Err(if blocked || limited.is_some() {
                        io::Error::other(super::super::runtime_session::ClaudeResumeBlocked(
                            limited.unwrap_or_else(|| diagnostic.into()),
                        ))
                    } else {
                        io::Error::new(error.kind(), diagnostic)
                    });
                }
                return Err(error);
            }
        };
        if purpose == SessionPurpose::VoiceSecretary {
            let settings = claude::settings_path(home, &settings_key);
            launched.cleanup_paths.extend([
                claude::instructions_path(&settings),
                settings,
                claude::secretary_owner_path(&binding.root)?,
            ]);
        }
        // A resumed job's saved options, model included, were verified
        // against these arguments before the session opened. Without its
        // record, the next start could not tell this conversation apart.
        if let (Some((group_id, actor_id)), Some(launch)) = (actor, record.as_ref())
            && let Err(error) = super::super::runtime_session::record_claude_managed_session(
                home,
                group_id,
                actor_id,
                launch,
                &launched.session_id,
                launched.resumed,
            )
        {
            launched.protocol.close().await?;
            crate::session_owner::confirm_detached_work_stopped(group_id, actor_id)?;
            return Err(error);
        }
        Ok(Self {
            #[cfg(test)]
            binding,
            generation,
            runtime: cccc_contracts::ActorRuntime::Claude,
            endpoint: String::new(),
            thread_id: launched.session_id,
            remote_tui_prefix: Vec::new(),
            environment: launched.environment,
            protocol: ManagedProtocol::Claude(launched.protocol),
            process: None,
            auxiliary_processes: Vec::new(),
            native_tui_command: Some(launched.tui_command),
            cleanup_paths: launched.cleanup_paths,
            thread_resumed: launched.resumed,
            delegations: tokio::sync::Mutex::new(HashMap::new()),
        })
    }
}
