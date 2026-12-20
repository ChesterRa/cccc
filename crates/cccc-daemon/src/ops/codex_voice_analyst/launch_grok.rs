use super::*;
use crate::ops::runtime_session::{GrokLaunch, GrokWorkspaceKey, grok_provider_cwd};
use std::collections::{BTreeMap, HashMap};
use std::io;

pub(super) struct GrokResume<'a> {
    pub(super) session_id: &'a str,
    pub(super) workspace_path: Option<&'a Value>,
}

impl AnalystSession {
    pub(super) async fn launch_grok(
        home: &HomeLayout,
        binding: WorkspaceBinding,
        command: Vec<String>,
        mut env: BTreeMap<String, String>,
        requested_resume: Option<GrokResume<'_>>,
        purpose: SessionPurpose,
        actor: Option<ManagedActorLaunch<'_>>,
    ) -> io::Result<Self> {
        let generation = uuid::Uuid::new_v4().simple().to_string();
        let private_values = actor.as_ref().map_or_else(
            || nonempty_environment_values(&env),
            |actor| actor.diagnostic_values.to_vec(),
        );
        let preferred = super::launch_command::preferred_dedicated_executable(
            actor,
            ActorRuntime::Grok,
            &command,
            &env,
        );
        let settings = actor
            .map(|a| {
                super::super::runtime_session::adapter::effective(
                    ActorRuntime::Grok,
                    &env,
                    a.member_environment,
                )
            })
            .unwrap_or_default();
        let actor = actor.map(|actor| actor.ids);
        let cccc =
            super::super::codex_mcp::configure_actor_cli(home, &mut env)?.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "CCCC executable is unavailable for Grok MCP binding",
                )
            })?;
        let preferred = preferred.or_else(|| {
            super::launch_command::fallback_dedicated_executable(
                ActorRuntime::Grok,
                &command,
                &env,
                &cccc,
            )
        });
        env.insert(
            "CCCC_HOME".into(),
            home.root().to_string_lossy().into_owned(),
        );
        if let Some(runtime_dir) = home.runtime_dir() {
            env.insert(
                "CCCC_RUNTIME_DIR".into(),
                runtime_dir.to_string_lossy().into_owned(),
            );
        }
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
        let session_command = command.clone();
        let mut prepared = grok::prepare(home, &command, &env, &generation, preferred.as_deref())?;
        cccc_core::runtime_mcp::ensure_grok(&binding.root, &env, &cccc, &prepared.executable)?;
        let tracked = actor.filter(|(group, member)| {
            super::super::runtime_session::actor_resume_enabled(group, member)
        });
        let resume_attempt = if let Some((group_id, actor_id)) = tracked {
            GrokLaunch {
                home,
                group_id,
                actor_id,
                cwd: &binding.root,
                command: &session_command,
                environment: &env,
                executable: &prepared.executable,
            }
            .managed_resume(&settings)?
        } else {
            None
        };
        prepared.verify_model = resume_attempt
            .as_ref()
            .is_some_and(|r| r.attempt.change.is_some());
        let resume_session_id = resume_attempt
            .as_ref()
            .map(|resume| resume.attempt.session_id.as_str())
            .or(requested_resume.as_ref().map(|resume| resume.session_id));
        let provider_cwd = match resume_attempt.as_ref() {
            Some(resume) => resume.provider_cwd,
            None => grok_provider_cwd(
                &binding.root,
                match requested_resume {
                    Some(resume) => GrokWorkspaceKey::Resume(resume.workspace_path),
                    None => GrokWorkspaceKey::New,
                },
            )?,
        };
        let mut launch_environment = env.clone();
        if purpose == SessionPurpose::Actor {
            launch_environment.insert(
                cccc_contracts::group_terminal::MEMBER_INSTANCE_ENV.into(),
                generation.clone(),
            );
        }
        let launched = grok::launch(
            prepared,
            provider_cwd,
            &launch_environment,
            &private_values,
            &generation,
            purpose,
            resume_session_id,
        )
        .await;
        let launched = super::super::runtime_session::resume_failure::finish_launch(
            home,
            actor,
            resume_attempt.as_ref().map(|resume| &resume.attempt),
            launched,
        )?;
        if let Some((group_id, actor_id)) = tracked
            && let Err(error) = super::super::runtime_session::record_grok_managed_session(
                home,
                group_id,
                actor_id,
                &binding.root,
                provider_cwd,
                &session_command,
                &settings,
                &launched.session_id,
                launched.resumed,
            )
        {
            launched.protocol.close().await;
            let mut failure = PendingManagedStartup::stop_after_failure(&launched.process, error);
            for process in &launched.auxiliary_processes {
                failure = PendingManagedStartup::stop_after_failure(process, failure);
            }
            for path in &launched.cleanup_paths {
                let _ = std::fs::remove_file(path);
            }
            return super::super::runtime_session::resume_failure::finish_launch(
                home,
                actor,
                resume_attempt.as_ref().map(|resume| &resume.attempt),
                Err(failure),
            );
        }
        Ok(Self {
            #[cfg(test)]
            binding,
            generation,
            runtime: cccc_contracts::ActorRuntime::Grok,
            endpoint: String::new(),
            thread_id: launched.session_id,
            remote_tui_prefix: Vec::new(),
            environment: env,
            protocol: ManagedProtocol::Acp(launched.protocol),
            process: Some(launched.process),
            auxiliary_processes: launched.auxiliary_processes,
            // Grok Build 2.0.15 rejects a TUI opening a session that ACP owns.
            native_tui_command: None,
            cleanup_paths: launched.cleanup_paths,
            thread_resumed: launched.resumed,
            delegations: tokio::sync::Mutex::new(HashMap::new()),
        })
    }
}
