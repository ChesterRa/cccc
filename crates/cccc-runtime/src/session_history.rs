use crate::RuntimeError;
use crate::output::{HistoryPage, OutputBuffer};
use crate::terminal_program_status::TerminalProgramObservation;
use crate::terminal_snapshot::TerminalStateMirror;
use crate::transcript_archive::{HistoryConfig, TranscriptArchive};
use cccc_contracts::group_terminal::GroupTerminalScreen;
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::watch;

mod subscription;
pub(crate) use subscription::{HistorySubscription, InitialHistory, OutputState};

struct SessionHistoryState {
    output: OutputBuffer,
    archive: Option<TranscriptArchive>,
    archive_writable: bool,
    accepting_output: bool,
    terminal: TerminalStateMirror,
    displayed: Option<DisplayedOutput>,
    last_output: Option<(Instant, SystemTime)>,
    startup_mirror_warning: bool,
}

struct DisplayedOutput {
    text: OutputBuffer,
    previous_rows: Vec<String>,
    last_gap: u64,
}

pub(crate) struct GroupTerminalOutput {
    pub(crate) screen: Option<GroupTerminalScreen>,
    pub(crate) page: HistoryPage,
    pub(crate) last_output_at: Option<Instant>,
}

/// When a live terminal session's process last wrote output. This is an
/// observation only: output neither proves nor disproves that the process is
/// working.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OutputObservation {
    /// Wall-clock time of the last output, for display.
    pub last_output_at: SystemTime,
    /// Time since the last output, measured on the monotonic clock.
    pub quiet_for: Duration,
}

#[derive(Clone)]
pub(crate) struct SessionHistory {
    state: Arc<Mutex<SessionHistoryState>>,
    changes: watch::Sender<OutputState>,
}

pub(crate) struct HistoryPush {
    pub(crate) terminal_responses: Vec<Vec<u8>>,
    pub(crate) archive_error: Option<RuntimeError>,
}

impl SessionHistory {
    pub(crate) fn enable_displayed_output(&self) -> Result<(), RuntimeError> {
        self.state
            .lock()
            .map_err(|_| RuntimeError::Poisoned)?
            .displayed = Some(DisplayedOutput {
            text: OutputBuffer::with_capacity_at(256 * 1024, 0),
            previous_rows: Vec::new(),
            last_gap: 0,
        });
        Ok(())
    }

    pub(crate) fn displayed_cursor(&self) -> Result<u64, RuntimeError> {
        let state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        Ok(state
            .displayed
            .as_ref()
            .map_or(0, |output| output.text.end_cursor()))
    }

    pub(crate) fn group_terminal_output(
        &self,
        after: u64,
        limit: usize,
    ) -> Result<GroupTerminalOutput, RuntimeError> {
        let state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        let displayed = state
            .displayed
            .as_ref()
            .ok_or(RuntimeError::GroupTerminalChanged)?;
        let mut page = displayed.text.page_since(after, limit);
        page.cursor_expired |= after < displayed.last_gap;
        Ok(GroupTerminalOutput {
            screen: state.terminal.visible_screen(),
            page,
            last_output_at: state.last_output.map(|(at, _)| at),
        })
    }

    pub(crate) fn output_changes(&self) -> watch::Receiver<OutputState> {
        self.changes.subscribe()
    }

    pub(crate) fn group_terminal_input_modes(&self) -> Result<(bool, bool), RuntimeError> {
        let state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        Ok((
            state.output.bracketed_paste_enabled(),
            state.terminal.application_cursor_keys(),
        ))
    }

    #[cfg(test)]
    pub(crate) fn new(config: Option<HistoryConfig>) -> Result<Self, RuntimeError> {
        Self::new_at(config, 0)
    }

    #[cfg(test)]
    pub(crate) fn new_at(
        config: Option<HistoryConfig>,
        cursor_floor: u64,
    ) -> Result<Self, RuntimeError> {
        Self::new_at_with_size(config, cursor_floor, 80, 24)
    }

    pub(crate) fn new_at_with_size(
        config: Option<HistoryConfig>,
        cursor_floor: u64,
        cols: u16,
        rows: u16,
    ) -> Result<Self, RuntimeError> {
        let capacity = config
            .as_ref()
            .map_or(crate::output::DEFAULT_CAPACITY, |value| value.hot_bytes);
        let archive = match config.filter(|value| value.persist) {
            Some(config) => match TranscriptArchive::create_at(config, cursor_floor) {
                Ok(archive) => Some(archive),
                Err(error) => {
                    crate::diagnostic(format_args!(
                        "CCCC terminal transcript archive unavailable; using memory only: {error}"
                    ));
                    None
                }
            },
            None => None,
        };
        let cursor = archive
            .as_ref()
            .map_or(cursor_floor, TranscriptArchive::end_cursor);
        let archive_writable = archive.is_some();
        let (changes, _) = watch::channel(OutputState {
            end_cursor: cursor,
            closed: false,
            program_status: TerminalProgramObservation::default(),
        });
        Ok(Self {
            state: Arc::new(Mutex::new(SessionHistoryState {
                output: OutputBuffer::with_capacity_at(capacity, cursor),
                archive,
                archive_writable,
                accepting_output: true,
                terminal: TerminalStateMirror::new(cols, rows),
                displayed: None,
                last_output: None,
                startup_mirror_warning: false,
            })),
            changes,
        })
    }

    pub(crate) fn end_cursor(&self) -> Result<u64, RuntimeError> {
        self.state
            .lock()
            .map_err(|_| RuntimeError::Poisoned)
            .map(|state| state.output.end_cursor())
    }

    #[cfg(test)]
    pub(crate) fn push(&self, data: &[u8]) -> Result<(), RuntimeError> {
        let outcome = self.push_with_terminal_responses(data)?;
        match outcome.archive_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub(crate) fn push_with_terminal_responses(
        &self,
        data: &[u8],
    ) -> Result<HistoryPush, RuntimeError> {
        let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        if !state.accepting_output {
            return Ok(HistoryPush {
                terminal_responses: Vec::new(),
                archive_error: None,
            });
        }
        if !data.is_empty() {
            state.last_output = Some((Instant::now(), SystemTime::now()));
        }
        let responses = {
            let SessionHistoryState {
                terminal,
                displayed,
                ..
            } = &mut *state;
            if let Some(displayed) = displayed {
                let (responses, text, gap) =
                    terminal.process_displayed(data, &mut displayed.previous_rows);
                if !text.is_empty() || gap {
                    displayed.text.push(text.as_bytes());
                    displayed.text.push(b"\n");
                }
                if gap {
                    displayed.last_gap = displayed.text.end_cursor();
                }
                responses
            } else {
                terminal.process(data)
            }
        };
        state.output.push(data);
        let end_cursor = state.output.end_cursor();
        let result = if state.archive_writable {
            match state.archive.as_mut() {
                Some(archive) => archive.append(data),
                None => Ok(()),
            }
        } else {
            Ok(())
        };
        if result.is_err() {
            state.archive_writable = false;
        }
        self.changes.send_modify(|output| {
            output.end_cursor = end_cursor;
            output
                .program_status
                .update(state.terminal.program_report());
        });
        Ok(HistoryPush {
            terminal_responses: responses,
            archive_error: result.err(),
        })
    }

    pub(crate) fn page(
        &self,
        before: Option<u64>,
        limit: usize,
    ) -> Result<HistoryPage, RuntimeError> {
        let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        if state.archive_writable
            && let Some(archive) = state.archive.as_mut()
        {
            return archive.page(before, limit);
        }
        Ok(state.output.page(before, limit))
    }

    pub(crate) fn page_since(&self, after: u64, limit: usize) -> Result<HistoryPage, RuntimeError> {
        let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        if state.archive_writable
            && let Some(archive) = state.archive.as_mut()
        {
            return archive.page_since(after, limit);
        }
        Ok(state.output.page_since(after, limit))
    }

    pub(crate) fn retained_page(&self) -> Result<HistoryPage, RuntimeError> {
        self.state
            .lock()
            .map_err(|_| RuntimeError::Poisoned)
            .map(|state| state.output.retained_page())
    }

    pub(crate) fn retained_tail_page(&self, limit: usize) -> Result<HistoryPage, RuntimeError> {
        self.state
            .lock()
            .map_err(|_| RuntimeError::Poisoned)
            .map(|state| state.output.retained_tail_page(limit))
    }

    pub(crate) fn active_page_since(
        &self,
        after: u64,
        limit: usize,
    ) -> Result<HistoryPage, RuntimeError> {
        self.state
            .lock()
            .map_err(|_| RuntimeError::Poisoned)
            .map(|state| state.output.page_since(after, limit))
    }

    pub(crate) fn active_replay_page(
        &self,
        after: u64,
        end_cursor: Option<u64>,
        limit: usize,
    ) -> Result<(HistoryPage, u64), RuntimeError> {
        self.state
            .lock()
            .map_err(|_| RuntimeError::Poisoned)
            .map(|state| {
                let complete_end = state.output.retained_page().end_cursor;
                let replay_end = end_cursor.map_or(complete_end, |cursor| cursor.min(complete_end));
                (
                    state.output.page_since_until(after, replay_end, limit),
                    replay_end,
                )
            })
    }

    pub(crate) fn trim_retained(&self, limit: usize) -> Result<(), RuntimeError> {
        self.state
            .lock()
            .map_err(|_| RuntimeError::Poisoned)?
            .output
            .trim_to(limit);
        Ok(())
    }

    pub(crate) fn retained_bytes(&self) -> Result<usize, RuntimeError> {
        self.state
            .lock()
            .map_err(|_| RuntimeError::Poisoned)
            .map(|state| state.output.retained_bytes())
    }

    pub(crate) fn clear(&self) -> Result<(), RuntimeError> {
        let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        state.output.clear();
        state.terminal.clear();
        state.archive_writable = false;
        let result = match state.archive.as_mut() {
            Some(archive) => archive.clear(),
            None => Ok(()),
        };
        if result.is_ok() {
            state.archive_writable = state.archive.is_some();
        }
        result
    }

    pub(crate) fn flush(&self) -> Result<(), RuntimeError> {
        let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        if !state.archive_writable {
            return Ok(());
        }
        let result = match state.archive.as_mut() {
            Some(archive) => archive.flush(),
            None => Ok(()),
        };
        if result.is_err() {
            state.archive_writable = false;
        }
        result
    }

    pub(crate) fn seal_output(&self) -> Result<(), RuntimeError> {
        let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        state.accepting_output = false;
        self.changes.send_modify(|output| {
            output.end_cursor = state.output.end_cursor();
            output.closed = true;
            output.program_status.update(None);
        });
        Ok(())
    }

    pub(crate) fn codex_input_ready(&self) -> Result<bool, RuntimeError> {
        let state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        Ok(state.accepting_output && state.terminal.codex_input_ready())
    }

    pub(crate) fn observe_program_status(&self) -> TerminalProgramObservation {
        self.changes.borrow().program_status
    }

    /// When the process last wrote to its terminal, or `None` before its first
    /// output in this session or while transcript access is busy.
    pub(crate) fn last_output(&self) -> Result<Option<OutputObservation>, RuntimeError> {
        // Transcript writes and compaction hold this lock during disk I/O.
        // Optional status observations must not wait behind that work.
        let state = match self.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(_)) => return Err(RuntimeError::Poisoned),
        };
        Ok(state.last_output.map(|(at, wall)| OutputObservation {
            last_output_at: wall,
            quiet_for: at.elapsed(),
        }))
    }

    pub(crate) fn bracketed_paste_enabled(&self) -> Result<bool, RuntimeError> {
        self.state
            .lock()
            .map_err(|_| RuntimeError::Poisoned)
            .map(|state| state.output.bracketed_paste_enabled())
    }

    pub(crate) fn kilo_composer_ready(&self) -> Result<bool, RuntimeError> {
        match self.state.try_lock() {
            Ok(state) => {
                Ok(state.output.bracketed_paste_enabled() && state.terminal.kilo_composer_ready())
            }
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Poisoned(_)) => Err(RuntimeError::Poisoned),
        }
    }

    pub(crate) fn startup_input_ready(
        &self,
        runtime: cccc_contracts::ActorRuntime,
    ) -> Result<bool, RuntimeError> {
        let mut state = match self.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::WouldBlock) => return Ok(false),
            Err(TryLockError::Poisoned(_)) => return Err(RuntimeError::Poisoned),
        };
        match state.terminal.visible_text() {
            Some(rows) => Ok(crate::startup_input::ready(runtime, &rows)),
            None => {
                if !state.startup_mirror_warning {
                    state.startup_mirror_warning = true;
                    crate::diagnostic(format_args!(
                        "CCCC startup input held: terminal text mirror unavailable ({runtime:?}); inspect its startup UI before releasing input"
                    ));
                }
                Ok(false)
            }
        }
    }

    pub(crate) fn antigravity_onboarding_screen_clear(&self) -> Result<bool, RuntimeError> {
        let mut state = match self.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::WouldBlock) => return Ok(false),
            Err(TryLockError::Poisoned(_)) => return Err(RuntimeError::Poisoned),
        };
        match state.terminal.visible_text() {
            Some(rows) => Ok(crate::startup_input::antigravity_screen_ready(&rows)),
            None => {
                if !state.startup_mirror_warning {
                    state.startup_mirror_warning = true;
                    crate::diagnostic(format_args!(
                        "CCCC startup input held: terminal text mirror unavailable (Antigravity); inspect its startup UI before releasing input"
                    ));
                }
                Ok(false)
            }
        }
    }
}

#[cfg(test)]
mod observation_tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_capability_query_does_not_disable_live_startup_input_recognition() {
        let history = SessionHistory::new(None).expect("history");
        history
            .push("\x1bP+q544e\x1b\\\x1b[2J\x1b[H──────────\r\n❯\r\n──────────".as_bytes())
            .expect("query and input");
        {
            let state = history.state.lock().expect("state");
            assert!(
                state.terminal.snapshot(1).is_none(),
                "unsupported query disables faithful replay"
            );
        }
        assert!(
            history
                .startup_input_ready(cccc_contracts::ActorRuntime::Copilot)
                .expect("live recognition")
        );
    }

    #[test]
    fn busy_transcript_does_not_block_output_observations() {
        let history = SessionHistory::new(None).expect("history");
        history.push(b"observed").expect("output");
        let before = history.last_output().expect("read").expect("observation");
        let writer_history = history.clone();
        let (locked, ready) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let writer = std::thread::spawn(move || {
            let _io = writer_history.state.lock().expect("transcript writer");
            locked.send(()).expect("ready");
            // Bound a regression's wait without leaving a blocked test thread.
            let _ = released.recv_timeout(Duration::from_secs(2));
        });
        ready.recv().expect("writer holds the transcript lock");
        let unavailable = history.last_output();
        let _ = release.send(());
        writer.join().expect("writer exits");
        assert!(
            unavailable.expect("observation query").is_none(),
            "optional observations must not wait for transcript I/O"
        );
        let after = history.last_output().expect("read").expect("observation");
        assert_eq!(after.last_output_at, before.last_output_at);
        assert!(after.quiet_for >= before.quiet_for);
    }
}
