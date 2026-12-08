//! Daemon-owned user terminals, separate from member PTYs.

use std::path::PathBuf;

use cccc_contracts::{RunnerKind, group_terminal::GroupTerminalStatus};

use crate::registry::with_session;
use crate::session::{PtyEnvironment, Session};
use crate::{LaunchSpec, RuntimeError, TerminalAttachMode, TerminalAttachment, manager};

pub const SCOPE: &str = "group-terminal";

pub fn start(
    group_id: &str,
    generation: String,
    home: PathBuf,
    cwd: PathBuf,
    size: (u16, u16),
) -> Result<GroupTerminalStatus, RuntimeError> {
    let spec = LaunchSpec {
        group_id: SCOPE.into(),
        actor_id: group_id.into(),
        runner: RunnerKind::Pty,
        command: shell_command()?,
        cwd,
        env: Default::default(),
        cols: size.0,
        rows: size.1,
    };
    match manager::start_inner_environment(
        spec,
        None,
        PtyEnvironment::GroupTerminal { home, generation },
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
    let generation = with_session(SCOPE, group_id, |session| {
        if session.status().running {
            Ok(session.group_terminal_generation().map(str::to_owned))
        } else {
            Ok(None)
        }
    });
    let generation = match generation {
        Ok(generation) => generation,
        Err(RuntimeError::NotFound(..)) => None,
        Err(error) => return Err(error),
    };
    Ok(GroupTerminalStatus {
        group_id: group_id.into(),
        running: generation.is_some(),
        generation,
    })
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
            ]);
            manager::start_inner_environment(
                launch,
                None,
                PtyEnvironment::GroupTerminal {
                    home: home_path.clone(),
                    generation: generation.into(),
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
