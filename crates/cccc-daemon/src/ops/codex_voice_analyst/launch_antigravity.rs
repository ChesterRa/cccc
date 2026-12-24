use super::super::runtime_session::{adapter, antigravity as receipts, resume_failure};
use super::*;

impl AnalystSession {
    pub(super) async fn launch_antigravity(
        home: &HomeLayout,
        binding: WorkspaceBinding,
        command: Vec<String>,
        mut env: BTreeMap<String, String>,
        resume: Option<String>,
        purpose: SessionPurpose,
        actor: Option<ManagedActorLaunch<'_>>,
    ) -> io::Result<Self> {
        let options = antigravity::options(&command)?;
        let private_values = actor.as_ref().map_or_else(
            || nonempty_environment_values(&env),
            |actor| actor.diagnostic_values.to_vec(),
        );
        // Empty is the persisted use-default sentinel; options() has checked the program.
        let program = command.first().cloned().unwrap_or_else(|| {
            cccc_runtime::default_command(ActorRuntime::Antigravity)
                .into_iter()
                .next()
                .unwrap_or_else(|| "agy".into())
        });
        let mut launch_command =
            crate::antigravity_acp_setup::launch(&program, options.unrestricted);
        let settings = actor
            .map(|a| {
                super::super::runtime_session::adapter::effective(
                    ActorRuntime::Antigravity,
                    &env,
                    a.member_environment,
                )
            })
            .unwrap_or_default();
        let current = adapter::parts(
            ActorRuntime::Antigravity,
            &binding.root,
            &command,
            &settings,
        );
        let data_dir = crate::antigravity_acp_setup::data_dir(&binding.root, &env);
        let resolve = |env: &BTreeMap<String, String>| {
            cccc_runtime::resolve_launch_executable(
                ActorRuntime::Antigravity,
                &program,
                env,
                &binding.root,
            )
        };
        let preferred = actor
            .as_ref()
            .and_then(|actor| actor.preferred_executable.map(Path::to_path_buf))
            .or_else(|| resolve(&env));
        let actor = actor.map(|actor| actor.ids);
        let cccc = super::super::codex_mcp::configure_actor_cli(home, &mut env)?;
        #[cfg(test)]
        let cccc = cccc.or_else(|| env.remove("AGY_FIXTURE_CLI").map(std::path::PathBuf::from));
        let cccc = cccc.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "CCCC executable is unavailable for Antigravity MCP binding",
            )
        })?;
        if let Some(executable) = preferred.or_else(|| {
            super::super::codex_mcp::resolve_launch_fallback(
                ActorRuntime::Antigravity,
                &program,
                &env,
                &binding.root,
                Some(&cccc),
            )
        }) {
            launch_command[0] = executable.to_string_lossy().into_owned();
        }
        let (group_id, actor_id, profile) = actor
            .map_or(("", "user", Some("full")), |(group, actor)| {
                (group, actor, None)
            });
        let mut mcp = acp_mcp_server(
            home,
            &cccc,
            group_id,
            actor_id,
            task_tool_profile(purpose, profile),
        );
        let generation = uuid::Uuid::new_v4().simple().to_string();
        add_mcp_session_identity(&mut mcp, &env, purpose, &generation);
        let resume = if let Some((group, actor)) = actor {
            receipts::check(
                home,
                group,
                actor,
                &binding.root,
                &command,
                &data_dir,
                &current,
            )?
        } else {
            resume
        };
        let attempt = if let (Some((g, a)), Some(id)) = (actor, resume.as_deref()) {
            Some(resume_failure::begin_file(
                &receipts::receipt_path(home, g, a)?,
                id,
                None,
            )?)
        } else {
            None
        };
        let (process, stdin, stdout) = process::spawn_member(
            &launch_command,
            &binding.root,
            &env,
            ActorRuntime::Antigravity,
            crate::antigravity_acp_setup::explain_spawn_error,
        )?;
        let protocol = AcpClient::new_with_private_values(
            stdin,
            stdout,
            generation.clone(),
            "antigravity",
            antigravity::permission_policy(&options),
            acp::PromptCompletion::ResponseWithActivityReceipt,
            acp::PrivateValues::DiagnosticsOnly(private_values),
        )?;
        let (id, resumed) = match antigravity::initialize(
            &protocol,
            &binding.root,
            resume.as_deref(),
            mcp,
            &options,
        )
        .await
        {
            Ok(result) => result,
            Err(error) => {
                protocol.close().await;
                let error = PendingManagedStartup::stop_after_failure(&Arc::new(process), error);
                if AcpAuthenticationRequired::from_io(&error).is_some() {
                    resume_failure::cancel_file_attempt(attempt.as_ref())?;
                    return Err(error);
                }
                return resume_failure::acp_load_error(home, actor, attempt.as_ref(), error);
            }
        };
        if let Some((group, actor)) = actor {
            // Resume persistence is required; a failed write rolls launch back.
            if let Err(error) = receipts::record_launch(
                home,
                group,
                actor,
                &binding.root,
                &command,
                &data_dir,
                (&id, resumed),
                Some(&current),
            ) {
                protocol.close().await;
                let error = PendingManagedStartup::stop_after_failure(&Arc::new(process), error);
                return resume_failure::finish_launch(
                    home,
                    Some((group, actor)),
                    attempt.as_ref(),
                    Err(error),
                );
            }
        }
        Ok(Self {
            #[cfg(test)]
            binding,
            generation,
            runtime: ActorRuntime::Antigravity,
            endpoint: String::new(),
            thread_id: id,
            remote_tui_prefix: Vec::new(),
            environment: env,
            protocol: ManagedProtocol::Acp(protocol),
            process: Some(Arc::new(process)),
            auxiliary_processes: Vec::new(),
            native_tui_command: None,
            cleanup_paths: Vec::new(),
            thread_resumed: resumed,
            delegations: tokio::sync::Mutex::new(HashMap::new()),
        })
    }
}
