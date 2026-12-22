//! Only the fixed session-owner launcher is started before the daemon enters
//! its permanent Job. No actor, extension or user command ever runs here.
use cccc_core::HomeLayout;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;
use uuid::Uuid;

const ENTRY: &str = "--session-owner-launcher";
const JOB: &str = "CCCC_OWNER_LAUNCHER_JOB";
const ADMIT: &str = "CCCC_OWNER_AWAIT_LAUNCH";
const WEB_JOB: &str = "CCCC_WEB_DAEMON_JOB";
const NO_WINDOW: u32 = 0x0800_0000;
const INDEPENDENT: u32 = 0x0100_0000;
static LAUNCHER: OnceLock<Launcher> = OnceLock::new();

/// What describes this machine and user. The owner starts browsers with it;
/// each member gets its own snapshot from the daemon instead.
pub(crate) const SYSTEM_ENVIRONMENT: [&str; 24] = [
    "SystemRoot",
    "SystemDrive",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "PATH",
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "COMPUTERNAME",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PUBLIC",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
    "TEMP",
    "TMP",
];

struct Launcher {
    home: PathBuf,
    queue: mpsc::SyncSender<(Uuid, mpsc::Sender<u32>)>,
    // The launcher itself must die with this daemon. No other process
    // inherits the handle. The independent owner has its own strict Job.
    job: Mutex<Option<std::os::windows::io::OwnedHandle>>,
}

fn offline() -> io::Error {
    io::Error::other(
        "The process that starts new agents is no longer running. Restart CCCC, then try again.",
    )
}

pub(super) fn prepare(home: &HomeLayout) -> io::Result<()> {
    if LAUNCHER.get().is_some() {
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    if !exe
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("cccc.exe"))
    {
        // Embedders without the CLI entry cannot start new owners.
        return Ok(());
    }
    let id = Uuid::new_v4().as_u128();
    let mut command = cccc_runtime::background_command(exe);
    command
        .arg(ENTRY)
        .env_clear()
        .env("CCCC_HOME", home.root())
        .env(JOB, format!("{id:032x}"))
        .current_dir(home.root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // The daemon log then says why an owner did not start.
        .stderr(Stdio::inherit());
    for key in SYSTEM_ENVIRONMENT.iter().chain(&["HOME", WEB_JOB]) {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    // Until it gets a UUID over this private pipe the child can only wait
    // for input. EOF also retires it if the daemon dies before assignment.
    let mut child = command.spawn()?;
    let job = cccc_windows_process::web_job::supervise(id, &child)?;
    let mut input = child.stdin.take().ok_or_else(offline)?;
    let mut output = child.stdout.take().ok_or_else(offline)?;
    let (queue, requests) = mpsc::sync_channel::<(Uuid, mpsc::Sender<u32>)>(1);
    std::thread::Builder::new()
        .name("session-owner-launch".into())
        .spawn(move || {
            for (id, reply) in requests {
                let mut pid = [0; 4];
                if input.write_all(id.as_bytes()).is_err() || output.read_exact(&mut pid).is_err() {
                    break;
                }
                if reply.send(u32::from_le_bytes(pid)).is_err() {
                    break;
                }
            }
            drop(input);
            let _ = child.wait();
        })?;
    LAUNCHER
        .set(Launcher {
            home: home.root().to_owned(),
            queue,
            job: Mutex::new(Some(job)),
        })
        .map_err(|_| io::Error::other("duplicate session owner launcher"))
}

/// The caller holds the home lock and serializes owner construction.
pub(crate) fn request(home: &HomeLayout, owner: &str) -> io::Result<u32> {
    let Some(launcher) = LAUNCHER.get() else {
        return Err(crate::session_owner::no_owner_entry(
            &std::env::current_exe()?,
        ));
    };
    if launcher.home != home.root() {
        return Err(offline());
    }
    let mut job = launcher.job.lock().map_err(|_| offline())?;
    if job.is_none() {
        return Err(offline());
    }
    let id = Uuid::parse_str(owner).map_err(io::Error::other)?;
    let (tx, rx) = mpsc::channel();
    launcher.queue.try_send((id, tx)).map_err(|_| offline())?;
    match rx.recv_timeout(Duration::from_secs(18)) {
        Ok(0) => Err(io::Error::other(
            "The process that keeps agents running could not start. See the daemon log for the reason, then try again.",
        )),
        Ok(pid) => Ok(pid),
        Err(_) => {
            job.take();
            Err(offline())
        }
    }
}

fn job_id(key: &str) -> io::Result<Option<u128>> {
    std::env::var_os(key)
        .map(|id| u128::from_str_radix(&id.to_string_lossy(), 16))
        .transpose()
        .map_err(io::Error::other)
}

/// Run before the CLI creates an async runtime. Anonymous pipes carry only a
/// 16-byte owner UUID and a 4-byte PID. The executable and home are fixed.
pub fn entry(
    initialize: impl FnOnce(),
    start: impl Fn(&HomeLayout, &str) -> io::Result<u32>,
) -> Option<io::Result<()>> {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new(ENTRY)) {
        return None;
    }
    Some((|| {
        job_id(JOB)?.ok_or_else(offline)?;
        initialize();
        let home = HomeLayout::resolve().map_err(io::Error::other)?;
        let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
        let mut bytes = [0; 16];
        while input.read_exact(&mut bytes).is_ok() {
            let id = Uuid::from_bytes(bytes);
            if id.is_nil() {
                return Err(io::Error::other("invalid owner id"));
            }
            let pid = start(&home, &id.simple().to_string()).unwrap_or_else(|error| {
                cccc_runtime::diagnostic(format_args!(
                    "[cccc] session owner did not start: {error}"
                ));
                0
            });
            output.write_all(&pid.to_le_bytes())?;
            output.flush()?;
        }
        Ok(())
    })())
}

/// A new owner may not initialize until the launcher checks both Jobs. If
/// the launcher dies mid-check, EOF makes the child exit, even before Tokio.
pub fn await_admission() -> io::Result<()> {
    if std::env::var_os(ADMIT).is_some()
        && std::env::args_os()
            .skip(1)
            .take(2)
            .eq(["daemon", "session-owner"])
    {
        let mut gate = [0];
        io::stdin().read_exact(&mut gate)?;
        if gate != [1] {
            return Err(offline());
        }
    }
    Ok(())
}

pub(crate) fn spawn_session_owner(command: &mut Command) -> io::Result<Child> {
    use std::os::windows::process::CommandExt;
    let id = job_id(JOB)?.ok_or_else(offline)?;
    let web = job_id(WEB_JOB)?;
    let mut child = command
        .env(ADMIT, "1")
        .stdin(Stdio::piped())
        .creation_flags(NO_WINDOW | INDEPENDENT)
        .spawn()?;
    let mut admit = || -> io::Result<()> {
        if !cccc_windows_process::web_job::separated_from(id, &child)? {
            return Err(io::Error::other("the launcher is outside its own Job"));
        }
        // A daemon started by an agent of another CCCC can inherit that one's ID.
        if let Some(web) = web {
            cccc_windows_process::web_job::separated_from(web, &child)?;
        }
        child.stdin.take().ok_or_else(offline)?.write_all(&[1])
    };
    if let Err(error) = admit() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok(child)
}
