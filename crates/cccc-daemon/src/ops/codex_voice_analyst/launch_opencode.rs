use super::*;
use std::collections::{BTreeMap, HashMap};
use std::io;

impl AnalystSession {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn launch_opencode(
        runtime: ActorRuntime,
        home: &HomeLayout,
        binding: WorkspaceBinding,
        command: Vec<String>,
        mut env: BTreeMap<String, String>,
        requested_session_id: Option<String>,
        purpose: SessionPurpose,
        actor: Option<ManagedActorLaunch<'_>>,
    ) -> io::Result<Self> {
        let preferred =
            super::launch_command::preferred_dedicated_executable(actor, runtime, &command, &env);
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
        let generation = uuid::Uuid::new_v4().simple().to_string();
        let cccc =
            super::super::codex_mcp::configure_actor_cli(home, &mut env)?.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "CCCC executable is unavailable for OpenCode/Kilo MCP binding",
                )
            })?;
        let preferred = preferred.or_else(|| {
            super::launch_command::fallback_dedicated_executable(runtime, &command, &env, &cccc)
        });
        env.insert(
            "CCCC_HOME".into(),
            home.root().to_string_lossy().into_owned(),
        );
        let (group_id, actor_id, tool_profile) = actor
            .map_or(("", "user", Some("full")), |(group_id, actor_id)| {
                (group_id, actor_id, None)
            });
        let tool_profile = task_tool_profile(purpose, tool_profile);
        env.insert("CCCC_GROUP_ID".into(), group_id.into());
        env.insert("CCCC_ACTOR_ID".into(), actor_id.into());
        if let Some(profile) = tool_profile {
            env.insert("CCCC_MCP_TOOL_PROFILE".into(), profile.into());
        }
        let mut mcp_server = acp_mcp_server(home, &cccc, group_id, actor_id, tool_profile);
        add_mcp_session_identity(&mut mcp_server, &env, purpose, &generation);
        let session_command = command.clone();
        let mut prepared = opencode::prepare(&command, &env, runtime, preferred.as_deref())?;
        let resume_plan = if let Some((group_id, actor_id)) = actor {
            super::super::runtime_session::prepare_opencode_managed_session(
                runtime,
                home,
                group_id,
                actor_id,
                &binding.root,
                &session_command,
                &settings,
            )?
        } else {
            None
        };
        prepared.check_version(&binding.root, &env).await?;
        let resume_attempt = match (actor, resume_plan) {
            (Some((group, member)), Some(plan)) => Some(plan.begin(home, group, member)?),
            _ => None,
        };
        let verifying = resume_attempt
            .as_ref()
            .is_some_and(|attempt| attempt.change.is_some());
        prepared.verify_continuation = verifying;
        let resume_session_id = resume_attempt
            .as_ref()
            .map(|attempt| attempt.session_id.clone())
            .or(requested_session_id);
        let launched = opencode::launch(
            prepared,
            &binding.root,
            env,
            &generation,
            purpose,
            resume_session_id.as_deref(),
            mcp_server,
        )
        .await;
        let launched = super::super::runtime_session::resume_failure::finish_launch(
            home,
            actor,
            resume_attempt.as_ref(),
            launched,
        )?;
        if let Some((group_id, actor_id)) = actor
            && let Err(error) = super::super::runtime_session::record_opencode_managed_session(
                runtime,
                home,
                group_id,
                actor_id,
                &binding.root,
                &session_command,
                &settings,
                &launched.session_id,
                launched.resumed,
            )
        {
            let _ = launched.protocol.close().await;
            return super::super::runtime_session::resume_failure::finish_launch(
                home,
                actor,
                resume_attempt.as_ref(),
                Err(PendingManagedStartup::stop_after_failure(
                    &launched.process,
                    error,
                )),
            );
        }
        Ok(Self {
            #[cfg(test)]
            binding,
            generation,
            runtime,
            endpoint: String::new(),
            thread_id: launched.session_id,
            remote_tui_prefix: Vec::new(),
            environment: launched.environment,
            protocol: launched.protocol,
            process: Some(launched.process),
            auxiliary_processes: Vec::new(),
            native_tui_command: Some(launched.tui_command),
            cleanup_paths: Vec::new(),
            thread_resumed: launched.resumed,
            delegations: tokio::sync::Mutex::new(HashMap::new()),
        })
    }
}
