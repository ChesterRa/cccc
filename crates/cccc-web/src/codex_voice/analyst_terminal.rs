use super::*;
use anyhow::{Result, anyhow};
use cccc_contracts::ActorRuntime;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const TERMINAL_SUBMIT_DELAY: Duration = Duration::from_millis(1_500);
const TERMINAL_REPEAT_SUBMIT_DELAY: Duration = Duration::from_millis(200);

impl AnalystRuntime {
    pub(crate) async fn attach_terminal(
        &self,
        mode: cccc_runtime::TerminalAttachMode,
        takeover: bool,
        since: Option<u64>,
        prefer_snapshot: bool,
        initial_size: Option<(u16, u16)>,
    ) -> Result<cccc_runtime::TerminalAttachment> {
        self.ensure_terminal(initial_size).await?;
        let (scope_id, session_id) = self.terminal_runtime_key();
        match (prefer_snapshot, initial_size) {
            (true, Some((cols, rows))) => cccc_runtime::attach_with_snapshot_and_size(
                &scope_id,
                &session_id,
                mode,
                takeover,
                since,
                cols,
                rows,
            ),
            (true, None) => {
                cccc_runtime::attach_with_snapshot(&scope_id, &session_id, mode, takeover, since)
            }
            (false, Some((cols, rows))) => cccc_runtime::attach_with_size(
                &scope_id,
                &session_id,
                mode,
                takeover,
                since,
                cols,
                rows,
            ),
            (false, None) => cccc_runtime::attach(&scope_id, &session_id, mode, takeover, since),
        }
        .map_err(Into::into)
    }

    pub(crate) async fn submit_native_voice_input(&self, text: &str) -> Result<bool> {
        self.submit_native_voice_input_interruptible(text, Arc::new(AtomicBool::new(false)))
            .await
    }

    pub(super) async fn submit_native_voice_input_interruptible(
        &self,
        text: &str,
        cancelled: Arc<AtomicBool>,
    ) -> Result<bool> {
        if cancelled.load(Ordering::Acquire) {
            return Ok(false);
        }
        self.ensure_terminal(None).await?;
        let (scope_id, session_id) = self.terminal_runtime_key();
        let runtime = self.launch_runtime.runtime;
        let text = text.to_owned();
        tokio::task::spawn_blocking(move || {
            if !cccc_runtime::wait_for_input_ready(
                &scope_id,
                &session_id,
                std::time::Duration::from_secs(15),
                &cancelled,
            )? {
                return Err(anyhow!(
                    "Voice Analyst terminal input is not ready; no input was written"
                ));
            }
            let (payload, submits) = prepared_native_input(runtime, &text, true)?;
            cccc_runtime::submit_sequence_interruptible(
                &scope_id,
                &session_id,
                payload.as_bytes(),
                submits,
                TERMINAL_SUBMIT_DELAY,
                TERMINAL_REPEAT_SUBMIT_DELAY,
                &cancelled,
            )
            .map_err(Into::into)
        })
        .await
        .map_err(|error| anyhow!("Voice Analyst native input task failed: {error}"))?
    }

    async fn ensure_terminal(&self, initial_size: Option<(u16, u16)>) -> Result<()> {
        if !self.analyst.tui_ready() {
            anyhow::bail!(
                "This managed Runtime has no native terminal; use its structured session view"
            );
        }
        let _gate = self.terminal_gate.lock().await;
        if self.terminal_retired.load(Ordering::Acquire) {
            anyhow::bail!("Voice Analyst terminal is closing");
        }
        let (scope_id, session_id) = self.terminal_runtime_key();
        if cccc_runtime::status(&scope_id, &session_id)
            .map(|status| status.running)
            .unwrap_or(false)
        {
            return Ok(());
        }
        self.require_current_profile()?;
        let command = self.analyst.tui_command();
        let root = self.workdir.clone();
        let env = self.analyst.tui_environment();
        let (cols, rows) = initial_size.unwrap_or((120, 32));
        tokio::task::spawn_blocking(move || {
            cccc_runtime::start(cccc_runtime::LaunchSpec {
                group_id: scope_id,
                actor_id: session_id,
                runner: cccc_contracts::RunnerKind::Pty,
                command,
                cwd: root,
                env,
                cols,
                rows,
            })
        })
        .await
        .map_err(|error| anyhow!("Voice Analyst terminal task failed: {error}"))??;
        Ok(())
    }

    pub(crate) fn terminal_writable(&self, attachment_id: u64) -> Result<bool> {
        if !self.terminal_accepting_input() {
            return Ok(false);
        }
        let (scope_id, session_id) = self.terminal_runtime_key();
        cccc_runtime::attachment_writable(&scope_id, &session_id, attachment_id).map_err(Into::into)
    }

    pub(crate) fn terminal_accepting_input(&self) -> bool {
        !self.terminal_retired.load(Ordering::Acquire)
    }

    pub(crate) fn resize_terminal(&self, attachment_id: u64, cols: u16, rows: u16) -> Result<bool> {
        let (scope_id, session_id) = self.terminal_runtime_key();
        cccc_runtime::resize_from_attachment(&scope_id, &session_id, attachment_id, cols, rows)
            .map_err(Into::into)
    }

    #[cfg(test)]
    pub(super) fn stop_terminal(&self) {
        let (scope_id, session_id) = self.terminal_runtime_key();
        match cccc_runtime::stop(&scope_id, &session_id) {
            Ok(_) | Err(cccc_runtime::RuntimeError::NotFound(_, _)) => {}
            Err(error) => tracing::warn!(%error, "failed to stop Voice Analyst terminal"),
        }
    }

    /// Prevent a previously obtained Analyst handle from starting a terminal
    /// after its owner has begun shutdown. Keep a failed stop registered so a
    /// later recovery attempt can retry it.
    async fn retire_terminal(&self, interrupt: bool) -> Result<()> {
        let _gate = self.terminal_gate.lock().await;
        self.terminal_retired.store(true, Ordering::Release);
        let (scope_id, session_id) = self.terminal_runtime_key();
        tokio::task::spawn_blocking(move || {
            let status = match cccc_runtime::status(&scope_id, &session_id) {
                Ok(status) => status,
                Err(cccc_runtime::RuntimeError::NotFound(_, _)) => return Ok(()),
                Err(error) => return Err(error),
            };
            if interrupt
                && status.running
                && !cccc_daemon::experimental_codex_voice::request_hermes_terminal_interrupt(
                    &status,
                )
            {
                tracing::warn!("Hermes Chet's terminal interrupt could not be confirmed");
            }
            cccc_runtime::stop_if_started_at(&scope_id, &session_id, &status.started_at)?;
            Ok(())
        })
        .await
        .map_err(|error| anyhow!("Voice Analyst terminal cleanup task failed: {error}"))??;
        Ok(())
    }

    /// Retire both parts of the exact owner, even when one fails. An explicit
    /// Hermes stop or replacement also requests interruption of terminal work.
    pub(super) async fn retire_parts(
        &self,
        interrupt_terminal: bool,
        stop_analyst: impl Future<Output = Result<()>>,
    ) -> (Result<()>, Result<()>) {
        if interrupt_terminal && self.launch_runtime.runtime == ActorRuntime::Hermes {
            self.terminal_retired.store(true, Ordering::Release);
            // Cancel CCCC's admission before asking Hermes to interrupt the
            // terminal's work. The terminal remains available for that request.
            let analyst = stop_analyst.await;
            (self.retire_terminal(true).await, analyst)
        } else {
            (self.retire_terminal(false).await, stop_analyst.await)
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

fn prepared_native_input(
    runtime: ActorRuntime,
    text: &str,
    bracketed_paste: bool,
) -> Result<(String, &'static [&'static [u8]])> {
    let raw = text.trim_end_matches(['\r', '\n']);
    if raw.is_empty() {
        return Err(anyhow!("Voice Analyst native input is empty"));
    }
    let payload = if raw.contains(['\r', '\n']) && bracketed_paste {
        format!("\u{1b}[200~{raw}\u{1b}[201~")
    } else if raw.contains(['\r', '\n']) {
        return Err(anyhow!(
            "Voice Analyst terminal has not enabled safe multiline paste"
        ));
    } else {
        raw.to_owned()
    };
    let submits: &'static [&'static [u8]] = if runtime == ActorRuntime::Codex {
        &[b"\r", b"\r"]
    } else {
        &[b"\r"]
    };
    Ok((payload, submits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_voice_input_uses_the_same_runtime_submit_conventions_as_actors() {
        let (codex, submits) =
            prepared_native_input(ActorRuntime::Codex, "one line", false).expect("Codex input");
        assert_eq!(codex, "one line");
        assert_eq!(submits, &[&b"\r"[..], &b"\r"[..]]);
        assert!(prepared_native_input(ActorRuntime::Codex, "one\ntwo", false).is_err());

        let (claude, submits) =
            prepared_native_input(ActorRuntime::Claude, "one\ntwo", true).expect("Claude input");
        assert_eq!(claude, "\u{1b}[200~one\ntwo\u{1b}[201~");
        assert_eq!(submits, &[&b"\r"[..]]);
    }
}
