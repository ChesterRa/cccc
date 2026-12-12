use super::*;
use anyhow::{Result, ensure};
use cccc_contracts::ActorRuntime;
use cccc_daemon::session_owner::chet::terminal::Command;
use serde::de::DeserializeOwned;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

impl AnalystRuntime {
    pub(crate) async fn terminal_action<T: DeserializeOwned>(&self, command: Command) -> Result<T> {
        ensure!(
            !self.terminal_retired.load(Ordering::Acquire)
                || matches!(
                    command,
                    Command::Detach { .. } | Command::CancelNative { .. }
                ),
            "Chet terminal is closing"
        );
        let command = serde_json::to_value(command)?;
        let reply = if self.analyst.is_managed() {
            self.analyst.terminal_command(command).await?
        } else {
            self.terminal
                .execute(
                    &self.analyst,
                    &self.workdir,
                    self.launch_runtime.runtime,
                    command,
                )
                .await?
        };
        Ok(serde_json::from_value(reply)?)
    }

    #[cfg(all(test, unix))]
    pub(crate) async fn attach_terminal(
        &self,
        mode: cccc_runtime::TerminalAttachMode,
        takeover: bool,
        since: Option<u64>,
        prefer_snapshot: bool,
        initial_size: Option<(u16, u16)>,
    ) -> Result<cccc_runtime::TerminalAttachment> {
        self.terminal
            .attach_local(
                &self.analyst,
                &self.workdir,
                cccc_daemon::session_owner::chet::terminal::Attach {
                    control: mode == cccc_runtime::TerminalAttachMode::Control,
                    takeover,
                    since,
                    snapshot: prefer_snapshot,
                    size: initial_size,
                    allow_start: !self.restart_required(),
                },
            )
            .await
    }

    pub(crate) async fn submit_native_voice_input(
        &self,
        delegation_id: &str,
        text: &str,
    ) -> Result<bool> {
        self.submit_native_voice_input_interruptible(
            delegation_id,
            text,
            Arc::new(AtomicBool::new(false)),
        )
        .await
    }

    pub(super) async fn submit_native_voice_input_interruptible(
        &self,
        delegation_id: &str,
        text: &str,
        cancelled: Arc<AtomicBool>,
    ) -> Result<bool> {
        if cancelled.load(Ordering::Acquire) {
            return Ok(false);
        }
        if !self.analyst.is_managed() {
            self.terminal
                .reserve_pending(&self.analyst, self.terminal.epoch(), delegation_id, text)
                .await?;
        }
        let id = self
            .terminal_action(Command::PrepareNative {
                delegation_id: delegation_id.to_owned(),
                allow_start: !self.restart_required(),
            })
            .await?;
        let cancel = Command::CancelNative {
            delegation_id: delegation_id.to_owned(),
            id,
        };
        if cancelled.load(Ordering::Acquire) {
            self.terminal_action::<()>(cancel).await?;
            return Ok(false);
        }
        // Keep waiting for the original outcome after signalling cancellation.
        // The PTY may already have received part or all of the input.
        let submission = self.terminal_action(Command::SubmitNative {
            delegation_id: delegation_id.to_owned(),
            id,
            text: text.to_owned(),
        });
        tokio::pin!(submission);
        tokio::select! {
            result = &mut submission => result,
            () = async {
                while !cancelled.load(Ordering::Acquire) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            } => {
                self.terminal_action::<()>(cancel).await?;
                submission.await
            }
        }
    }

    #[cfg(test)]
    pub(super) fn stop_terminal(&self) {
        let (scope_id, session_id) = self.terminal_runtime_key();
        match cccc_runtime::stop(&scope_id, &session_id) {
            Ok(_) | Err(cccc_runtime::RuntimeError::NotFound(_, _)) => {}
            Err(error) => tracing::warn!(%error, "failed to stop Voice Analyst terminal"),
        }
    }

    pub(super) async fn retire_parts(
        &self,
        interrupt_terminal: bool,
        stop_analyst: impl Future<Output = Result<()>>,
    ) -> (Result<()>, Result<()>) {
        self.terminal_retired.store(true, Ordering::Release);
        let interrupt = interrupt_terminal && self.launch_runtime.runtime == ActorRuntime::Hermes;
        if self.analyst.is_managed() {
            // The holder owns both halves and reports a single retirement result.
            self.analyst.set_terminal_interrupt(interrupt);
            return (Ok(()), stop_analyst.await);
        }
        self.terminal.detach_all();
        if interrupt {
            // Stop admission before asking Hermes to interrupt its terminal turn.
            let analyst = stop_analyst.await;
            (self.terminal.stop(&self.analyst, true).await, analyst)
        } else {
            (
                self.terminal.stop(&self.analyst, false).await,
                stop_analyst.await,
            )
        }
    }

    /// Stop both owned parts before allowing a replacement. Even if one part
    /// fails, attempt the other; a failed owner stays in manager state.
    pub(super) async fn retire_for_replacement(&self, interrupt_terminal: bool) -> Result<()> {
        let (terminal, analyst) = self
            .retire_parts(interrupt_terminal, self.analyst.shutdown())
            .await;
        terminal?;
        analyst?;
        Ok(())
    }

    #[cfg(test)]
    fn terminal_runtime_key(&self) -> (String, String) {
        (
            "codex-voice-terminal".into(),
            self.analyst.generation().to_owned(),
        )
    }
}

#[cfg(all(test, unix))]
mod retirement_tests {
    use super::*;
    use crate::codex_voice::acp_regression_tests::{cold_fixture_with_source, isolated_child};
    use std::collections::BTreeMap;

    #[tokio::test]
    async fn explicit_chet_retirement_interrupts_the_hermes_terminal() {
        if isolated_child(
            "codex_voice::analyst_terminal::retirement_tests::explicit_chet_retirement_interrupts_the_hermes_terminal",
        ) {
            return;
        }

        for action in ["quit", "new_session", "settings", "shutdown"] {
            let (temp, home, sessions, settings, _) = cold_fixture_with_source(include_str!(
                "../../../cccc-daemon/src/ops/codex_voice_analyst/tests/native_acp_fixture.py"
            ));
            let sessions = Arc::new(sessions);
            // The existing fake ACP owner supplies the background lifecycle.
            // Register a stand-in for its separately hosted Hermes terminal.
            let mut runtime = persistence::launch_analyst(&home).await.expect("Analyst");
            runtime.launch_runtime.runtime = ActorRuntime::Hermes;
            let (scope_id, generation) = runtime.terminal_runtime_key();
            sessions.state.lock().await.analyst = Some(Arc::new(runtime));

            let ready = temp.path().join("terminal-ready");
            let input = temp.path().join("terminal-input");
            cccc_runtime::start(cccc_runtime::LaunchSpec {
                group_id: scope_id.clone(),
                actor_id: generation.clone(),
                runner: cccc_contracts::RunnerKind::Pty,
                command: vec![
                    "python3".into(),
                    "-c".into(),
                    "import os, pathlib, sys, tty\n\
                     tty.setraw(0)\n\
                     pathlib.Path(sys.argv[1]).touch()\n\
                     pathlib.Path(sys.argv[2]).write_bytes(os.read(0, 1))"
                        .into(),
                    ready.to_string_lossy().into_owned(),
                    input.to_string_lossy().into_owned(),
                ],
                cwd: temp.path().to_owned(),
                env: Default::default(),
                cols: 80,
                rows: 24,
            })
            .expect("start terminal fixture");
            tokio::time::timeout(Duration::from_secs(3), async {
                while !ready.is_file() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("terminal did not reach its raw input");

            match action {
                "quit" => {
                    sessions.stop_chet(&home).await.expect("Quit");
                }
                "new_session" => {
                    let next = sessions
                        .reset_analyst(&home, &generation)
                        .await
                        .expect("New session");
                    assert_ne!(next.generation, generation);
                }
                "settings" => {
                    let next = sessions
                        .apply_analyst_settings(
                            &home,
                            settings,
                            BTreeMap::from([("FIXTURE_LAYOUT".into(), "alternate".into())]),
                            Vec::new(),
                            false,
                            false,
                        )
                        .await
                        .expect("settings replacement");
                    assert!(next.restarted);
                    assert_ne!(next.analyst.expect("replacement").generation, generation);
                }
                "shutdown" => sessions.shutdown().await.expect("Web shutdown"),
                _ => unreachable!(),
            }
            assert!(
                cccc_runtime::status(&scope_id, &generation).is_err(),
                "{action} must retire the old terminal"
            );
            if action == "shutdown" {
                assert!(!input.exists(), "ordinary shutdown must not send Ctrl+C");
            } else {
                assert_eq!(
                    std::fs::read(&input).expect("interrupt sent to the old terminal"),
                    b"\x03",
                    "{action}"
                );
            }
            if matches!(action, "new_session" | "settings") {
                sessions.shutdown().await.expect("stop the replacement");
            }
        }
    }
}
