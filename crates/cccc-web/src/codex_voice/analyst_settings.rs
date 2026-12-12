use super::*;
use anyhow::{Context, Result, bail};
use cccc_contracts::AgentRuntimeSettings;
use std::collections::BTreeMap;

enum AnalystChange {
    Save {
        settings: AgentRuntimeSettings,
        environment_set: BTreeMap<String, String>,
        environment_unset: Vec<String>,
        environment_clear: bool,
    },
    Restart {
        generation: String,
    },
}

pub(super) async fn preflight(
    home: &HomeLayout,
    runtime: &ResolvedAgentRuntime,
    running: bool,
) -> Result<()> {
    if runtime.runtime != cccc_contracts::ActorRuntime::Hermes {
        return Ok(());
    }
    let cwd = cccc_core::codex_voice_settings::workdir(home)?;
    let runtime = runtime.clone();
    tokio::task::spawn_blocking(move || {
        cccc_daemon::experimental_codex_voice::check_hermes_profile(
            &runtime.command,
            &cwd,
            &runtime.environment,
        )
    })
    .await?
    .context(if running {
        start_error::PreviousRuntime::Unchanged
    } else {
        start_error::PreviousRuntime::None
    })
}

impl CodexVoiceSessions {
    pub(crate) async fn restart_analyst(
        &self,
        home: &HomeLayout,
        generation: String,
        discard_current_work: bool,
    ) -> Result<AnalystSettingsOutcome> {
        self.change_analyst(
            home,
            AnalystChange::Restart { generation },
            discard_current_work,
        )
        .await
    }

    pub(crate) async fn apply_analyst_settings(
        &self,
        home: &HomeLayout,
        settings: AgentRuntimeSettings,
        environment_set: BTreeMap<String, String>,
        environment_unset: Vec<String>,
        environment_clear: bool,
        discard_current_work: bool,
    ) -> Result<AnalystSettingsOutcome> {
        let settings = cccc_core::codex_voice_settings::normalize(settings)
            .context("validate Chet's Runtime settings")?;
        self.change_analyst(
            home,
            AnalystChange::Save {
                settings,
                environment_set,
                environment_unset,
                environment_clear,
            },
            discard_current_work,
        )
        .await
    }

    async fn change_analyst(
        &self,
        home: &HomeLayout,
        change: AnalystChange,
        discard_current_work: bool,
    ) -> Result<AnalystSettingsOutcome> {
        self.ensure_open()?;
        let sessions = self.clone();
        let home = home.clone();
        // Once admitted, finish the change even if the browser disconnects.
        tokio::spawn(async move {
            sessions
                .apply_analyst_settings_transaction(&home, change, discard_current_work)
                .await
        })
        .await
        .context("Chet settings worker failed")?
    }

    async fn apply_analyst_settings_transaction(
        &self,
        home: &HomeLayout,
        change: AnalystChange,
        discard_current_work: bool,
    ) -> Result<AnalystSettingsOutcome> {
        let _registration = self.cleanup_gate.lock().await;
        // Serialize the read/compare/write/restart transaction. Reading the two files before this
        // lock would let concurrent administrators restore or overwrite one another's settings.
        let mut state = self.state.lock().await;
        self.ensure_open()?;
        if state.analyst.is_some() {
            chet_lifecycle::require_chet_enabled(home)?;
        }
        let previous_settings = cccc_core::codex_voice_settings::load(home)?;
        let previous_environment = cccc_core::codex_voice_settings::private_environment(home)?;
        let restart = matches!(change, AnalystChange::Restart { .. });
        let (settings, environment) = match change {
            AnalystChange::Restart { generation } => {
                if state
                    .analyst
                    .as_ref()
                    .is_none_or(|current| current.analyst.generation() != generation)
                {
                    return Err(start_error::GenerationChanged.into());
                }
                (previous_settings.clone(), previous_environment.clone())
            }
            AnalystChange::Save {
                settings,
                environment_clear,
                environment_set,
                environment_unset,
            } => {
                if settings.uses_profile()
                    && (environment_clear
                        || !environment_set.is_empty()
                        || !environment_unset.is_empty())
                {
                    bail!("Runtime Profile environment is managed in Settings > Runtime Profiles");
                }
                let environment_base = if environment_clear {
                    BTreeMap::new()
                } else {
                    previous_environment.clone()
                };
                let environment = cccc_core::codex_voice_settings::patched_private_environment(
                    &environment_base,
                    environment_set,
                    &environment_unset,
                )?;
                (settings, environment)
            }
        };
        let _binding = (settings.uses_profile() || previous_settings.uses_profile())
            .then(|| cccc_core::profiles::try_chet_binding_lock(home))
            .transpose()?;
        let same_configuration =
            settings == previous_settings && environment == previous_environment;
        let runtime = cccc_core::codex_voice_settings::resolve(home, &settings, &environment);
        if !restart
            && same_configuration
            && runtime
                .as_ref()
                .err()
                .and_then(cccc_contracts::RetiredRuntime::from_io)
                .is_some()
        {
            return Ok(AnalystSettingsOutcome {
                analyst: state.analyst.as_ref().map(|analyst| analyst.info()),
                restarted: false,
                started_new_session: false,
                discarded_work: false,
            });
        }
        let candidate_runtime = runtime.context("resolve Chet's Runtime configuration")?;
        let analyst_matches = state
            .analyst
            .as_ref()
            .is_none_or(|analyst| analyst.matches_launch(candidate_runtime.fingerprint()));
        if !restart && same_configuration && analyst_matches {
            return Ok(AnalystSettingsOutcome {
                analyst: state.analyst.as_ref().map(|analyst| analyst.info()),
                restarted: false,
                started_new_session: false,
                discarded_work: false,
            });
        }

        let previous = state.analyst.clone();
        validate_replacement(state.active.is_some(), false, discard_current_work)?;
        preflight(home, &candidate_runtime, previous.is_some()).await?;
        self.ensure_open()?;
        if settings.uses_profile()
            && candidate_runtime
                != cccc_core::codex_voice_settings::resolve_existing(home, &settings, &environment)?
        {
            return Err(chet_lifecycle::ChetAdmissionGate::RestartRequired.into());
        }
        // Native terminal turns can start while the external profile check
        // is running. Get the current consent requirement after that wait.
        let analyst_busy = if let Some(previous) = previous.as_ref() {
            previous.analyst.is_busy_for_replacement().await
        } else {
            false
        };
        validate_replacement(state.active.is_some(), analyst_busy, discard_current_work)?;
        if analyst_busy {
            tracing::info!(
                generation = %previous.as_ref().expect("busy Analyst exists").analyst.generation(),
                "discarding unfinished Voice Analyst work before applying confirmed settings"
            );
        }

        if !same_configuration {
            save_configuration(
                home,
                &settings,
                &environment,
                &previous_settings,
                &previous_environment,
            )?;
        }
        let rollback = || -> Result<()> {
            if !same_configuration {
                restore_configuration(home, &previous_settings, &previous_environment)?;
            }
            Ok(())
        };
        let Some(previous) = previous else {
            state.fresh_start = None;
            // While Chet is stopped, clear any prior start problem whenever the
            // saved configuration changes, except keep `claude_workspace_untrusted`
            // until Chet leaves Claude (unrelated Claude tweaks do not resolve trust).
            let mut slot = self
                .chet_start_problem
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let keep_untrusted = candidate_runtime.runtime == cccc_contracts::ActorRuntime::Claude
                && slot
                    .as_ref()
                    .and_then(|problem| problem.get("code"))
                    .and_then(serde_json::Value::as_str)
                    == Some("claude_workspace_untrusted");
            if !keep_untrusted {
                slot.take();
            }
            return Ok(AnalystSettingsOutcome {
                analyst: None,
                restarted: false,
                started_new_session: false,
                discarded_work: false,
            });
        };
        // Linked Profiles can change while Chet is running. The old session ID belongs to the
        // launch configuration that originally opened it, including its provider storage root.
        let previous_runtime = previous.launch_runtime();

        let materialized = (previous.analyst.tui_ready() || previous.analyst.structured_only())
            && previous.analyst.resumable();
        let launch_known = previous.matches_launch(previous_runtime.fingerprint());
        let identity_changed = !launch_known
            || cccc_core::codex_voice_settings::runtime_identity_changed(
                &previous_runtime,
                &candidate_runtime,
            );
        let previous_resume = materialized.then(|| previous.resume_target());
        let resume = if identity_changed {
            None
        } else {
            previous_resume.clone()
        };
        let resumed = resume.is_some();
        self.chet_admission_epoch.fetch_add(1, Ordering::AcqRel);
        if self
            .retire_chet_owner(home, &mut state, true)
            .await
            .is_err()
        {
            let pending = self.replacement_recovery_pending();
            if rollback().is_err() {
                cccc_runtime::diagnostic(format_args!(
                    "[cccc] Voice settings rollback failed; verify the saved configuration"
                ));
            }
            return Err(pending.into());
        }
        let workdir = previous.workdir.clone();
        let warning = if identity_changed && materialized {
            "analyst_configuration_started_new_session".to_owned()
        } else {
            String::new()
        };
        let candidate = persistence::launch_exact(
            self.daemon_owned.load(Ordering::Acquire),
            home,
            workdir.clone(),
            candidate_runtime,
            resume,
            if resumed { "ready" } else { "waiting" },
            warning,
        )
        .await;
        let candidate_error = match candidate {
            Ok(owner) => {
                let replacement = Arc::new(owner);
                self.set_chet_owner(&mut state, Some(Arc::clone(&replacement)));
                replacement
                    .start_monitor(home.clone(), Arc::clone(&self.chet_history_write_failed));
                match persistence::persist_analyst(home, &replacement, resumed) {
                    Ok(()) => {
                        return Ok(AnalystSettingsOutcome {
                            analyst: Some(replacement.info()),
                            restarted: true,
                            started_new_session: identity_changed && materialized,
                            discarded_work: analyst_busy,
                        });
                    }
                    Err(error) => {
                        if replacement.retire_for_replacement(false).await.is_err() {
                            let pending = self.replacement_recovery_pending();
                            if rollback().is_err() {
                                tracing::warn!("Could not restore Chet's previous settings");
                            }
                            return Err(pending.into());
                        }
                        self.set_chet_owner(&mut state, None);
                        error.context("persist replacement Chet session receipt")
                    }
                }
            }
            Err(error) => error,
        };
        rollback()?;
        // The reference may still be the same while its command or private
        // environment has changed. Never relaunch with revoked credentials.
        if !launch_known || previous.restart_required() || restart {
            return Err(candidate_error.context(start_error::PreviousRuntime::Stopped));
        }
        let restored = match persistence::launch_exact(
            self.daemon_owned.load(Ordering::Acquire),
            home,
            workdir,
            previous_runtime,
            previous_resume,
            if materialized { "ready" } else { "waiting" },
            "analyst_configuration_rollback".into(),
        )
        .await
        {
            Ok(restored) => Arc::new(restored),
            Err(restore_error) => {
                let reason = start_error::authentication_refused(&candidate_error);
                if reason.is_some() && reason == start_error::authentication_refused(&restore_error)
                {
                    return Err(candidate_error.context(start_error::PreviousRuntimeStopped));
                }
                return Err(candidate_error.context(start_error::PreviousRuntime::Stopped));
            }
        };
        self.set_chet_owner(&mut state, Some(Arc::clone(&restored)));
        restored.start_monitor(home.clone(), Arc::clone(&self.chet_history_write_failed));
        if persistence::persist_analyst(home, &restored, materialized).is_err() {
            if restored.retire_for_replacement(false).await.is_err() {
                return Err(self.replacement_recovery_pending().into());
            }
            self.set_chet_owner(&mut state, None);
            return Err(candidate_error.context(start_error::PreviousRuntime::Stopped));
        }
        Err(candidate_error.context(start_error::PreviousRuntime::Restored))
    }
}

fn save_configuration(
    home: &HomeLayout,
    settings: &AgentRuntimeSettings,
    environment: &BTreeMap<String, String>,
    previous_settings: &AgentRuntimeSettings,
    previous_environment: &BTreeMap<String, String>,
) -> Result<()> {
    cccc_core::codex_voice_settings::save(home, settings)?;
    if let Err(error) =
        cccc_core::codex_voice_settings::replace_private_environment(home, environment)
    {
        cccc_core::codex_voice_settings::save(home, previous_settings).with_context(|| {
            format!("restore settings after private environment update failed: {error}")
        })?;
        cccc_core::codex_voice_settings::replace_private_environment(home, previous_environment)?;
        return Err(error.into());
    }
    Ok(())
}

fn restore_configuration(
    home: &HomeLayout,
    settings: &AgentRuntimeSettings,
    environment: &BTreeMap<String, String>,
) -> Result<()> {
    cccc_core::codex_voice_settings::save(home, settings)?;
    cccc_core::codex_voice_settings::replace_private_environment(home, environment)?;
    Ok(())
}

fn validate_replacement(
    call_active: bool,
    analyst_busy: bool,
    discard_current_work: bool,
) -> Result<()> {
    if call_active {
        bail!("Stop the active voice call before applying Chet settings");
    }
    if analyst_busy && !discard_current_work {
        bail!("Wait for or cancel Chet's current work before applying settings");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::ChetSubmitError;
    use super::{CodexVoiceSessions, validate_replacement};
    use cccc_contracts::{ActorRuntime, AgentRuntimeSettings};
    use cccc_core::HomeLayout;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn replacement_requires_separate_call_and_work_consent_boundaries() {
        assert!(validate_replacement(false, false, false).is_ok());
        assert!(validate_replacement(false, true, false).is_err());
        assert!(validate_replacement(false, true, true).is_ok());
        assert!(validate_replacement(true, false, true).is_err());
    }

    #[tokio::test]
    async fn a_saved_cursor_setting_can_be_echoed_or_replaced_but_never_reselected() {
        let temp = tempfile::tempdir().expect("fixture");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("initialize");
        let cursor = AgentRuntimeSettings {
            runtime: ActorRuntime::Cursor,
            runtime_mode: cccc_contracts::RuntimeMode::Acp,
            command: vec!["old-cursor-command".into()],
            ..Default::default()
        };
        cccc_core::codex_voice_settings::save(&home, &cursor).expect("legacy settings");
        let sessions = CodexVoiceSessions::default();
        let apply = |settings| {
            sessions.apply_analyst_settings(&home, settings, BTreeMap::new(), vec![], false, false)
        };
        let echoed = apply(cursor.clone()).await.expect("echo legacy settings");
        assert!(!echoed.restarted);
        assert!(echoed.analyst.is_none());
        assert!(matches!(
            sessions.prepare_chet_for_group_input(&home).await,
            Err(ChetSubmitError::NotStarted)
        ));
        assert_eq!(
            sessions.chet_status().await["start_problem"],
            json!({"code":"runtime_retired"})
        );
        let new = AgentRuntimeSettings {
            runtime: ActorRuntime::Grok,
            ..Default::default()
        };
        apply(new.clone()).await.expect("choose an active Runtime");
        let refused = apply(cursor).await;
        assert!(
            refused
                .as_ref()
                .err()
                .and_then(super::super::start_error::retired_runtime)
                .is_some()
        );
        assert_eq!(
            cccc_core::codex_voice_settings::load(&home).expect("settings"),
            new
        );
    }

    #[tokio::test]
    async fn changing_settings_while_stopped_clears_stale_start_problem() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("initialize");
        let claude = AgentRuntimeSettings {
            runtime: ActorRuntime::Claude,
            ..Default::default()
        };
        cccc_core::codex_voice_settings::save(&home, &claude).expect("save initial claude");

        let sessions = CodexVoiceSessions::default();
        *sessions
            .chet_start_problem
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(json!({
            "code": "claude_workspace_untrusted",
            "workspace": "/tmp/fixture-untrusted",
        }));
        assert_eq!(
            sessions.chet_status().await["start_problem"]["code"],
            "claude_workspace_untrusted"
        );

        // Saving identical settings keeps the existing startup problem.
        sessions
            .apply_analyst_settings(&home, claude.clone(), BTreeMap::new(), vec![], false, false)
            .await
            .expect("unchanged settings");
        assert_eq!(
            sessions.chet_status().await["start_problem"]["code"],
            "claude_workspace_untrusted"
        );

        // Editing unrelated Claude fields (--model / generic env) keeps the workspace trust problem.
        let claude_tweaked = AgentRuntimeSettings {
            command: vec!["claude".into(), "--model".into(), "sonnet".into()],
            ..claude
        };
        sessions
            .apply_analyst_settings(
                &home,
                claude_tweaked,
                BTreeMap::from([("UNRELATED_FLAG".into(), "1".into())]),
                vec![],
                false,
                false,
            )
            .await
            .expect("unrelated claude settings update");
        assert_eq!(
            sessions.chet_status().await["start_problem"]["code"],
            "claude_workspace_untrusted"
        );

        // Switching away from Claude while Chet is stopped clears the stale problem immediately.
        let codex = AgentRuntimeSettings {
            runtime: ActorRuntime::Codex,
            ..Default::default()
        };
        sessions
            .apply_analyst_settings(&home, codex.clone(), BTreeMap::new(), vec![], false, false)
            .await
            .expect("switch runtime");
        assert!(sessions.chet_status().await["start_problem"].is_null());

        // For non-trust problems (e.g. start_failed / start_timeout / hermes_setup_required),
        // any meaningful settings change while stopped clears the warning immediately.
        *sessions
            .chet_start_problem
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(json!({"code": "start_failed"}));
        let codex_tweaked = AgentRuntimeSettings {
            command: vec!["codex".into(), "--model".into(), "o3".into()],
            ..codex
        };
        sessions
            .apply_analyst_settings(&home, codex_tweaked, BTreeMap::new(), vec![], false, false)
            .await
            .expect("update codex settings");
        assert!(sessions.chet_status().await["start_problem"].is_null());
    }
}
