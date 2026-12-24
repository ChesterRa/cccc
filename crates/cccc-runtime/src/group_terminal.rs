//! Group workspace terminals, separate from member PTYs.

use std::ffi::OsString;
use std::path::PathBuf;

use cccc_contracts::{
    RunnerKind,
    group_terminal::{GroupTerminalCollaborationStatus, GroupTerminalInvitee, GroupTerminalStatus},
};
use serde::{Deserialize, Serialize};

use crate::registry::with_session;
use crate::session::{PtyEnvironment, Session};
use crate::{LaunchSpec, RuntimeError, TerminalAttachMode, TerminalAttachment, manager};

mod agent;
mod collaboration;
mod input;
pub use agent::{
    GroupTerminalInput, GroupTerminalRead, read, read_guarded, receipt, release_lock, request_lock,
    write, write_guarded,
};
pub(crate) use collaboration::Collaboration;
pub use collaboration::{GroupTerminalAgent, GroupTerminalAuthority, GroupTerminalControl};
pub(crate) use input::{InputObservation, terminal_report};

pub const SCOPE: &str = "group-terminal";

#[derive(Serialize, Deserialize)]
pub struct GroupTerminalLaunch {
    command: Vec<String>,
    cwd: PathBuf,
    size: (u16, u16),
    environment: Vec<(OsString, OsString)>,
}

impl GroupTerminalLaunch {
    pub fn prepare(cwd: PathBuf, size: (u16, u16)) -> Result<Self, RuntimeError> {
        Ok(Self {
            command: shell_command()?,
            cwd,
            size,
            environment: group_environment(),
        })
    }
}

fn group_environment() -> Vec<(OsString, OsString)> {
    std::env::vars_os()
        .filter(|(name, _)| {
            !name
                .as_encoded_bytes()
                .get(..5)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"CCCC_"))
        })
        .collect()
}

pub fn start(
    group_id: &str,
    generation: String,
    home: PathBuf,
    cwd: PathBuf,
    size: (u16, u16),
) -> Result<GroupTerminalStatus, RuntimeError> {
    start_prepared(
        group_id,
        generation,
        home,
        GroupTerminalLaunch::prepare(cwd, size)?,
    )
}

pub fn start_prepared(
    group_id: &str,
    generation: String,
    home: PathBuf,
    launch: GroupTerminalLaunch,
) -> Result<GroupTerminalStatus, RuntimeError> {
    let spec = LaunchSpec {
        group_id: SCOPE.into(),
        actor_id: group_id.into(),
        runner: RunnerKind::Pty,
        command: launch.command,
        cwd: launch.cwd,
        env: Default::default(),
        cols: launch.size.0,
        rows: launch.size.1,
    };
    match manager::start_inner_environment(
        spec,
        None,
        PtyEnvironment::GroupTerminal {
            home,
            generation,
            variables: launch.environment,
        },
        None,
    ) {
        Ok(_) | Err(RuntimeError::AlreadyRunning(..)) => status(group_id),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn shell_command() -> Result<Vec<String>, RuntimeError> {
    let mut command = portable_pty::CommandBuilder::new_default_prog();
    // Resolve the account's login shell even when the daemon has a SHELL override.
    command.env_remove("SHELL");
    let shell = command.get_shell();
    if !std::path::Path::new(&shell).is_absolute() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the account's login shell path is not absolute",
        )
        .into());
    }
    Ok(vec![shell, "-l".into()])
}

#[cfg(windows)]
fn shell_command() -> Result<Vec<String>, RuntimeError> {
    let shell = crate::resolve_executable_in_path("pwsh.exe", None)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            let system_root = std::env::var_os("SystemRoot")?;
            let shell = PathBuf::from(system_root)
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe");
            shell.is_file().then_some(shell)
        })
        .ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "PowerShell was not found")
        })?;
    let shell = shell.into_os_string().into_string().map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "PowerShell path is not UTF-8",
        )
    })?;
    Ok(vec![shell, "-NoLogo".into()])
}

pub fn status(group_id: &str) -> Result<GroupTerminalStatus, RuntimeError> {
    let active = with_session(SCOPE, group_id, |session| {
        if session.status().running
            && let Some(generation) = session.group_terminal_generation()
            && let Some(collaboration) = session.group_terminal_collaboration()
        {
            return Ok(Some(running(group_id, generation, collaboration.status()?)));
        }
        Ok(None)
    });
    match active {
        Ok(Some(status)) => Ok(status),
        Ok(None) | Err(RuntimeError::NotFound(..)) => Ok(GroupTerminalStatus {
            group_id: group_id.into(),
            running: false,
            generation: None,
            collaboration: None,
        }),
        Err(error) => Err(error),
    }
}

fn running(
    group_id: &str,
    generation: &str,
    collaboration: GroupTerminalCollaborationStatus,
) -> GroupTerminalStatus {
    GroupTerminalStatus {
        group_id: group_id.into(),
        running: true,
        generation: Some(generation.into()),
        collaboration: Some(collaboration),
    }
}

pub fn control(
    group_id: &str,
    generation: &str,
    control: GroupTerminalControl,
) -> Result<GroupTerminalStatus, RuntimeError> {
    with_generation(group_id, generation, |session| {
        let cursor = session.history_handle().displayed_cursor()?;
        let collaboration = session
            .group_terminal_collaboration()
            .ok_or(RuntimeError::GroupTerminalChanged)?;
        Ok(running(
            group_id,
            generation,
            collaboration.control(control, cursor)?,
        ))
    })
}

/// End the previous controller's input and collaboration on a kept shell.
pub fn revoke_controller(group_id: &str, generation: &str) -> Result<(), RuntimeError> {
    with_generation(group_id, generation, |session| {
        session.revoke_terminal_attachments()?;
        session
            .group_terminal_collaboration()
            .ok_or(RuntimeError::GroupTerminalChanged)?
            .control(GroupTerminalControl::End, 0)?;
        Ok(())
    })
}

/// Check whether the shared input lane can accept a writer after takeover.
pub fn input_idle(group_id: &str, generation: &str) -> Result<bool, RuntimeError> {
    with_generation(group_id, generation, |session| {
        let gate = session.input_gate();
        match gate.try_lock() {
            Ok(_) => Ok(true),
            Err(std::sync::TryLockError::WouldBlock) => Ok(false),
            Err(std::sync::TryLockError::Poisoned(_)) => Err(RuntimeError::Poisoned),
        }
    })
}

pub fn revoke_agent(agent: &GroupTerminalAgent) {
    let Ok(registry) = crate::registry::sessions().read() else {
        return;
    };
    let sessions: Vec<_> = registry
        .iter()
        .filter(|((scope, _), _)| scope == SCOPE)
        .map(|(_, session)| session.clone())
        .collect();
    drop(registry);
    for session in sessions {
        if let Ok(session) = session.lock()
            && let Some(collaboration) = session.group_terminal_collaboration()
        {
            collaboration.revoke(agent);
        }
    }
}

pub fn current_agent(group_id: &str) -> Option<GroupTerminalAgent> {
    with_session(SCOPE, group_id, |session| {
        let Some(collaboration) = session.group_terminal_collaboration() else {
            return Ok(None);
        };
        Ok(collaboration.state()?.invited.clone())
    })
    .ok()
    .flatten()
}

pub fn revoke_member(group_id: &str, actor_id: &str) {
    let _ = with_session(SCOPE, group_id, |session| {
        if let Some(collaboration) = session.group_terminal_collaboration() {
            collaboration.revoke_if(|agent| {
                matches!(&agent.invitee,
                    GroupTerminalInvitee::Member { actor_id: invited } if invited == actor_id
                )
            });
        }
        Ok(())
    });
}

pub fn revoke_invitation(group_id: &str, agent: &GroupTerminalAgent) {
    let _ = with_session(SCOPE, group_id, |session| {
        if let Some(collaboration) = session.group_terminal_collaboration() {
            collaboration.revoke(agent);
        }
        Ok(())
    });
}

pub fn invited_groups(agent: &GroupTerminalAgent) -> Vec<String> {
    let Ok(registry) = crate::registry::sessions().read() else {
        return Vec::new();
    };
    let sessions: Vec<_> = registry
        .iter()
        .filter(|((scope, _), _)| scope == SCOPE)
        .map(|((_, group), session)| (group.clone(), session.clone()))
        .collect();
    drop(registry);
    let mut invited: Vec<_> = sessions
        .into_iter()
        .filter_map(|(group, session)| {
            let mut session = session.lock().ok()?;
            if !session.status().running {
                return None;
            }
            let state = session.group_terminal_collaboration()?.state().ok()?;
            (!state.closed && state.invited.as_ref() == Some(agent)).then_some(group)
        })
        .collect();
    invited.sort_unstable();
    invited
}

pub fn stop(group_id: &str, generation: &str) -> Result<GroupTerminalStatus, RuntimeError> {
    let stopped = manager::stop_registered(SCOPE, group_id, |session| {
        session.group_terminal_generation() == Some(generation)
    })?;
    let status = status(group_id)?;
    if stopped.is_none() && status.running {
        return Err(RuntimeError::GroupTerminalChanged);
    }
    Ok(status)
}

/// Used by Group retirement, where the current instance must be closed.
pub fn retire(group_id: &str) -> Result<(), RuntimeError> {
    manager::stop_registered(SCOPE, group_id, |_| true)?;
    Ok(())
}

pub fn attach(
    group_id: &str,
    generation: &str,
    mode: TerminalAttachMode,
    takeover: bool,
    since: Option<u64>,
    snapshot: bool,
    size: Option<(u16, u16)>,
) -> Result<TerminalAttachment, RuntimeError> {
    with_generation(group_id, generation, |session| {
        session.attach(mode, takeover, since, snapshot, size)
    })
}

pub fn attachment_writable(
    group_id: &str,
    generation: &str,
    attachment_id: u64,
) -> Result<bool, RuntimeError> {
    with_generation(group_id, generation, |session| {
        session.attachment_writable(attachment_id)
    })
}

pub fn attachment_status(
    group_id: &str,
    generation: &str,
    attachment_id: u64,
) -> Result<(bool, GroupTerminalCollaborationStatus), RuntimeError> {
    with_generation(group_id, generation, |session| {
        let writable = session.attachment_writable(attachment_id)?;
        let collaboration = session
            .group_terminal_collaboration()
            .ok_or(RuntimeError::GroupTerminalChanged)?;
        Ok((writable, collaboration.status()?))
    })
}

pub fn resize(
    group_id: &str,
    generation: &str,
    attachment_id: u64,
    cols: u16,
    rows: u16,
) -> Result<bool, RuntimeError> {
    with_generation(group_id, generation, |session| {
        session.resize_from_attachment(attachment_id, cols, rows)
    })
}

fn with_generation<T>(
    group_id: &str,
    generation: &str,
    operation: impl FnOnce(&mut Session) -> Result<T, RuntimeError>,
) -> Result<T, RuntimeError> {
    with_session(SCOPE, group_id, |session| {
        if session.group_terminal_generation() != Some(generation) {
            return Err(RuntimeError::GroupTerminalChanged);
        }
        if !session.status().running {
            return Err(RuntimeError::NotRunning(SCOPE.into(), group_id.into()));
        }
        operation(session)
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_support::{spec, test_guard};
    use std::time::Duration;

    fn wait_for_output(
        runtime: &tokio::runtime::Runtime,
        attachment: &mut TerminalAttachment,
        mut output: Vec<u8>,
        marker: &[u8],
    ) {
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(3), async {
                while !output.windows(marker.len()).any(|bytes| bytes == marker) {
                    let page = attachment
                        .next_output(4096)
                        .await
                        .expect("read fixture output")
                        .expect("fixture still running");
                    output.extend(page.data);
                }
            })
            .await
            .expect("fixture output marker");
        });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn collaboration_uses_the_same_pty_and_invalidates_reads_after_user_input() {
        use cccc_contracts::group_terminal::{GroupTerminalRejection, GroupTerminalWriteResult};

        struct Fixture;
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = stop("g_terminal_collaboration", "fixture");
            }
        }

        let _guard = test_guard();
        let workspace = tempfile::tempdir().expect("workspace");
        let group = "g_terminal_collaboration";
        let mut launch = spec(&workspace, SCOPE, group, "");
        launch.runner = RunnerKind::Pty;
        launch.command = vec![
            "/bin/bash".into(),
            "--noprofile".into(),
            "--norc".into(),
            "-i".into(),
        ];
        manager::start_inner_environment(
            launch,
            None,
            PtyEnvironment::GroupTerminal {
                home: workspace.path().into(),
                generation: "fixture".into(),
                variables: group_environment(),
            },
            None,
        )
        .expect("start Bash");
        let _fixture = Fixture;
        let mut terminal = attach(
            group,
            "fixture",
            TerminalAttachMode::Control,
            false,
            None,
            false,
            None,
        )
        .expect("human attachment");
        let human = terminal.input();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("output runtime");
        let initial = terminal.take_replay().data;
        assert!(
            human
                .write(b"printf 'TTY_%s\\n' 'READY'\r")
                .expect("start test prompt")
        );
        wait_for_output(&runtime, &mut terminal, initial, b"TTY_READY");
        let agent = GroupTerminalAgent {
            invitee: GroupTerminalInvitee::Member {
                actor_id: "fixture-agent".into(),
            },
            instance: "agent-launch".into(),
            authority: None,
        };
        let read_as = |token: &str| read(group, &agent, None, Duration::ZERO, 4096, token.into());
        let run_as = |command: &str, token: &str, id: &str| {
            write(
                group,
                &agent,
                GroupTerminalInput::Run(command.into()),
                token.into(),
                id.into(),
            )
            .expect("write result")
        };
        assert!(matches!(
            read_as("private"),
            Err(RuntimeError::GroupTerminalNotInvited)
        ));
        control(
            group,
            "fixture",
            GroupTerminalControl::Invite(agent.clone()),
        )
        .expect("invite");
        let state = serde_json::to_value(read_as("first").expect("first read"))
            .expect("encode initial screen");
        assert_eq!(state["version"], "first");
        assert_eq!(state["foreground"], "shell");

        assert!(human.write(b"unfinished").expect("type a partial line"));
        let stale = run_as("false", "first", "stale");
        assert_eq!(stale.reason, Some(GroupTerminalRejection::InputChanged));
        let state = serde_json::to_value(read_as("second").expect("read partial line"))
            .expect("encode partial line");
        assert_eq!(state["input_line"], "typed");
        let busy = run_as("false", "second", "busy");
        assert_eq!(busy.reason, Some(GroupTerminalRejection::InputPending));
        assert_eq!(
            receipt(group, &agent, "busy").expect("refusal receipt"),
            Some(busy)
        );
        // A new read after editing must not let the guest submit the
        // unfinished command on the user's behalf.
        for (edit, version) in [(b"\x1b[D".as_slice(), "left"), (b"\x7f", "backspace")] {
            assert!(human.write(edit).expect("edit a partial line"));
            read_as(version).expect("read the edited line");
            assert_eq!(
                run_as("pwd", version, version).reason,
                Some(GroupTerminalRejection::InputPending)
            );
        }
        assert!(human.write(b"\x03").expect("clear the user's own line"));
        assert!(
            human
                .write(b"pending\x1b[D")
                .expect("type and edit in one frame")
        );
        read_as("mixed").expect("read the mixed input");
        let blocked = write(
            group,
            &agent,
            GroupTerminalInput::Keys(vec!["Z".into()]),
            "mixed".into(),
            "mixed-keys".into(),
        )
        .expect("try to insert a key");
        assert_eq!(blocked.result, GroupTerminalWriteResult::NotWritten);
        assert_eq!(blocked.reason, Some(GroupTerminalRejection::InputPending));
        assert_eq!(
            receipt(group, &agent, "mixed-keys").expect("read the refusal"),
            Some(blocked)
        );
        assert!(human.write(b"\x03").expect("clear the edited line"));
        let state = serde_json::to_value(read_as("third").expect("read again"))
            .expect("encode cleared line");
        assert_eq!(state["input_line"], "unknown");
        assert_eq!(state["version"], "third");

        let command = r#"printf '%s%s\n' 'agent-' 'output'"#;
        let sent = run_as(command, "third", "single-write");
        assert_eq!(sent.result, GroupTerminalWriteResult::Written);
        let gate = with_session(SCOPE, group, |session| Ok(session.input_gate()))
            .expect("fixture input gate");
        let input_in_progress = gate.lock().expect("hold the input gate");
        assert_eq!(run_as(command, "third", "single-write"), sent);
        drop(input_in_progress);
        assert_eq!(
            run_as("false", "third", "single-write").reason,
            Some(GroupTerminalRejection::RequestIdReused)
        );
        wait_for_output(&runtime, &mut terminal, Vec::new(), b"agent-output");
        let state = serde_json::to_value(read_as("fourth").expect("agent sees its output"))
            .expect("encode agent output");
        assert!(
            state["screen"]["rows"]
                .as_array()
                .expect("screen rows")
                .iter()
                .any(|line| line == "agent-output")
        );
        assert_eq!(
            status(group)
                .expect("terminal status")
                .collaboration
                .expect("live collaboration")
                .recent_writes
                .len(),
            1
        );

        let lock = request_lock(group, &agent, "step".into(), "one step".into(), 1)
            .expect("request exclusive step")
            .expect("pending exclusive step");
        assert!(!lock.held);
        let decision = GroupTerminalControl::DecideLock {
            request_id: "step".into(),
            approve: true,
        };
        control(group, "fixture", decision).expect("approve lock");
        assert!(
            !human
                .write(b"blocked")
                .expect("gate respects exclusive step")
        );
        assert!(
            attachment_writable(group, "fixture", terminal.attachment_id())
                .expect("attachment status")
        );
        control(group, "fixture", GroupTerminalControl::Pause(true)).expect("pause");
        let held = gate.lock().expect("hold the input gate while paused");
        let (done, result) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let refused = run_as("false", "fourth", "while-paused");
                let read = serde_json::to_value(read_as("paused").expect("paused read"))
                    .expect("encode paused screen");
                done.send((refused, read)).expect("return paused outcomes");
            });
            let (refused, read) = result
                .recv_timeout(Duration::from_secs(1))
                .expect("paused calls should finish while the writer holds the gate");
            assert_eq!(refused.reason, Some(GroupTerminalRejection::Paused));
            assert_eq!(
                receipt(group, &agent, "while-paused").expect("paused receipt"),
                Some(refused)
            );
            assert!(read["version"].is_null());
        });
        drop(held);
        assert!(
            human
                .write(b"visible again")
                .expect("pause releases exclusive step")
        );
        assert_eq!(
            receipt(group, &agent, "single-write").expect("original receipt"),
            Some(sent)
        );
        revoke_member(group, "fixture-agent");
        assert!(matches!(
            read_as("ended"),
            Err(RuntimeError::GroupTerminalNotInvited)
        ));
        assert!(
            status(group)
                .expect("terminal status after revocation")
                .collaboration
                .expect("status of opened terminal")
                .invited
                .is_none()
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn closing_group_terminal_hangs_up_bash_jobs_and_leaves_nohup_alive() {
        use nix::unistd::{Pid as NixPid, getpgid, getsid};
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
        use std::os::fd::OwnedFd;
        use std::time::Instant;

        struct Job(OwnedFd);
        impl Drop for Job {
            fn drop(&mut self) {
                let _ = pidfd_send_signal(&self.0, Signal::KILL);
            }
        }

        let _guard = test_guard();
        let temp = tempfile::tempdir().expect("temporary workspace");
        let group = "g_group_terminal_bash_jobs";
        let mut launch = spec(&temp, SCOPE, group, "");
        launch.runner = RunnerKind::Pty;
        launch.command = vec![
            "/bin/bash".into(),
            "--noprofile".into(),
            "--norc".into(),
            "-ic".into(),
            r#"sleep 20 &
                normal=$!
                nohup sleep 20 >/dev/null 2>&1 &
                kept=$!
                printf '%s %s\n' "$normal" "$kept" > jobs.part
                mv jobs.part jobs
                wait"#
                .into(),
        ];
        let started = manager::start_inner_environment(
            launch,
            None,
            PtyEnvironment::GroupTerminal {
                home: temp.path().into(),
                generation: "fixture".into(),
                variables: group_environment(),
            },
            None,
        )
        .expect("start isolated Bash");
        let leader = NixPid::from_raw(started.pid.expect("shell PID") as i32);
        let deadline = Instant::now() + Duration::from_secs(3);
        let jobs = loop {
            if let Ok(jobs) = std::fs::read_to_string(temp.path().join("jobs")) {
                break jobs;
            }
            assert!(Instant::now() < deadline, "Bash did not start both jobs");
            std::thread::sleep(Duration::from_millis(10));
        };
        let own_job = |pid: &str| {
            let pid: i32 = pid.parse().expect("fixture job PID");
            let shell_job = NixPid::from_raw(pid);
            assert_eq!(getsid(Some(shell_job)).expect("job session"), leader);
            assert_ne!(getpgid(Some(shell_job)).expect("job process group"), leader);
            Job(pidfd_open(
                Pid::from_raw(pid).expect("positive job PID"),
                PidfdFlags::empty(),
            )
            .expect("fixture job handle"))
        };
        let mut pids = jobs.split_ascii_whitespace();
        let normal = own_job(pids.next().expect("ordinary job"));
        let nohup_pid = pids.next().expect("nohup job");
        let kept = own_job(nohup_pid);
        loop {
            let status = std::fs::read_to_string(format!("/proc/{nohup_pid}/status"))
                .expect("own nohup status");
            let ignored_hangup = status.lines().any(|line| {
                line.strip_prefix("SigIgn:")
                    .and_then(|bits| u64::from_str_radix(bits.trim(), 16).ok())
                    .is_some_and(|bits| bits & 1 != 0)
            });
            if ignored_hangup {
                break;
            }
            assert!(Instant::now() < deadline, "nohup did not start");
            std::thread::sleep(Duration::from_millis(10));
        }

        assert!(!stop(group, "fixture").expect("close terminal").running);
        let mut ordinary = [PollFd::new(&normal.0, PollFlags::IN)];
        let mut preserved = [PollFd::new(&kept.0, PollFlags::IN)];
        assert_eq!(
            poll(
                &mut ordinary,
                Some(&Timespec {
                    tv_sec: 2,
                    tv_nsec: 0
                })
            )
            .expect("ordinary exit"),
            1
        );
        assert_eq!(
            poll(
                &mut preserved,
                Some(&Timespec {
                    tv_sec: 0,
                    tv_nsec: 0
                })
            )
            .expect("nohup still alive"),
            0
        );
    }

    #[test]
    fn group_terminal_keeps_its_shell_across_reattach_and_fences_a_replacement() {
        let _guard = test_guard();
        let workspace = tempfile::tempdir().expect("workspace");
        let home = tempfile::tempdir().expect("daemon home");
        let home_path = home.path().canonicalize().expect("canonical home");
        let workspace_path = workspace
            .path()
            .canonicalize()
            .expect("canonical workspace");
        let group = "g_group_terminal_session";
        let start_fixture = |generation: &str| {
            let mut launch = spec(
                &workspace,
                SCOPE,
                group,
                r#"test "$CCCC_HOME" = "$1" && test "$PWD" = "$2" &&
                    test "$CCCC_CLI_TERMINAL" = "$3:$1" &&
                    test -z "${CCCC_ACTOR_ID+x}${CCCC_GROUP_ID+x}${CCCC_RUNNER+x}${CCCC_TEST_ONLY+x}" || exit 42
                    printf 'fixture ready\n'
                    IFS= read -r line
                    printf 'received [%s]\n' "$line"
                    exec sleep 30"#,
            );
            launch.runner = RunnerKind::Pty;
            launch
                .env
                .insert("CCCC_TEST_ONLY".into(), "fixture-only".into());
            launch.command.extend([
                "fixture".into(),
                home_path.to_str().expect("UTF-8 fixture home").into(),
                workspace_path
                    .to_str()
                    .expect("UTF-8 fixture workspace")
                    .into(),
                format!("{group}:{generation}"),
            ]);
            manager::start_inner_environment(
                launch,
                None,
                PtyEnvironment::GroupTerminal {
                    home: home_path.clone(),
                    generation: generation.into(),
                    variables: group_environment(),
                },
                None,
            )
            .expect("start fixture PTY");
        };

        assert!(!status(group).expect("before start").running);
        start_fixture("first");
        let mut first = attach(
            group,
            "first",
            TerminalAttachMode::Control,
            false,
            None,
            false,
            None,
        )
        .expect("first attachment");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("output runtime");
        let replay = first.take_replay().data;
        wait_for_output(&runtime, &mut first, replay, b"fixture ready");

        let mut reattached = attach(
            group,
            "first",
            TerminalAttachMode::Control,
            true,
            None,
            false,
            None,
        )
        .expect("reattach to the same shell");
        assert_ne!(first.attachment_id(), reattached.attachment_id());
        assert!(!attachment_writable(group, "first", first.attachment_id()).expect("first status"));
        assert!(
            attachment_writable(group, "first", reattached.attachment_id()).expect("new status")
        );
        let replay = reattached.take_replay().data;
        assert!(replay.starts_with(b"fixture ready"));
        let old_input = reattached.input();
        assert!(old_input.write(b"same shell\n").expect("new writer input"));
        wait_for_output(
            &runtime,
            &mut reattached,
            Vec::new(),
            b"received [same shell]",
        );

        assert!(!stop(group, "first").expect("stop first").running);
        assert!(!stop(group, "first").expect("stop again").running);
        assert!(
            crate::registry::completed_history(SCOPE, group)
                .expect("completed history")
                .is_none()
        );
        start_fixture("replacement");
        assert!(matches!(
            attach(
                group,
                "first",
                TerminalAttachMode::Control,
                true,
                None,
                false,
                None
            ),
            Err(RuntimeError::GroupTerminalChanged)
        ));
        assert!(matches!(
            stop(group, "first"),
            Err(RuntimeError::GroupTerminalChanged)
        ));
        assert!(!old_input.write(b"stale").expect("old writer rejected"));
        assert_eq!(
            status(group)
                .expect("replacement status")
                .generation
                .as_deref(),
            Some("replacement")
        );
        retire(group).expect("retire Group terminal");
        assert!(!status(group).expect("after retire").running);
    }
}
