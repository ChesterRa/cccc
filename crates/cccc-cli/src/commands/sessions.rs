use super::common::{call, print};
use crate::args::SessionsAction;
use anyhow::{Context, Result, bail};
use cccc_client::DaemonClient;
use cccc_contracts::{DaemonRequest, local_session::LocalSessionRuntime};
use cccc_core::{
    HomeLayout,
    local_sessions::{self, NativeHost, NativeSession, RetireReason},
    monitor_records,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

mod extension;
mod node;
pub(crate) mod setup;

/// Claude Code merges Monitor events that arrive close together and drops them
/// past an output rate. This gap delivered 45 of 45 on 2.1.317; one second lost
/// half of them after the 18th.
const MONITOR_NOTICE_GAP: Duration = Duration::from_millis(2_100);

/// A native receiver passes again this soon, unless its last request for the next handoff came
/// back empty: then it waits `IDLE_RECEIVE_POLL`, so an idle session asks the daemon less often
/// while messages that arrive in a row are still taken one after another.
const RECEIVE_POLL: Duration = Duration::from_millis(200);
const IDLE_RECEIVE_POLL: Duration = Duration::from_millis(500);

pub async fn run(home: &HomeLayout, action: SessionsAction) -> Result<()> {
    let client = DaemonClient::new(home.clone());
    match action {
        SessionsAction::Node { action } => node::run(home, action).await,
        SessionsAction::Enable { runtime } => setup::enable(home, &runtime).await?.print(),
        SessionsAction::Disable { runtime } => setup::disable(home, &runtime).await?.print(),
        SessionsAction::List { include_offline } => print(
            call(
                &client,
                "local_session_list",
                json!({"include_offline":include_offline}),
            )
            .await?,
        ),
        SessionsAction::Create { sources, title } => print(
            call(
                &client,
                "local_session_conversation",
                json!({"source_ids":sources,"title":title}),
            )
            .await?,
        ),
        SessionsAction::Join { group, sources } => print(
            call(
                &client,
                "local_session_join",
                json!({"group_id":group,"source_ids":sources}),
            )
            .await?,
        ),
        SessionsAction::Leave { group, source_id } => print(
            call(
                &client,
                "local_session_leave",
                json!({"group_id":group,"source_id":source_id}),
            )
            .await?,
        ),
        SessionsAction::Recovery {
            group,
            actor,
            refresh,
        } => print(
            call(
                &client,
                if refresh {
                    "local_session_refresh"
                } else {
                    "local_session_recovery"
                },
                json!({"group_id":group,"actor_id":actor,"by":"user"}),
            )
            .await?,
        ),
        SessionsAction::Send {
            to,
            group,
            source_id,
            text,
        } => {
            let mut args = json!({"source_id":source_id,"text":text});
            if let Some(group) = group {
                args["group_id"] = json!(group);
            } else {
                args["source_ids"] = json!(to);
            }
            print(call(&client, "local_session_send", args).await?)
        }
        SessionsAction::Hook {
            runtime,
            host_pid,
            host_shell_pid,
            cccc_home,
            provider_home,
        } => {
            let home = cccc_home
                .map(HomeLayout::from_path)
                .transpose()?
                .unwrap_or_else(|| home.clone());
            hook(&home, &runtime, host_pid, host_shell_pid, provider_home).await
        }
        SessionsAction::Receive { host_pid } => receive(home, host_pid).await,
        SessionsAction::ExtensionBridge {
            runtime,
            host_pid,
            session_id,
            cwd,
            provider_home,
            backend_pid,
        } => {
            extension::bridge(
                home,
                &runtime,
                host_pid,
                &session_id,
                &cwd,
                &provider_home,
                backend_pid,
            )
            .await
        }
    }
}

/// A default display name such as `Codex_cccc_0632d7`. Underscores separate its
/// parts because directory names often contain hyphens; it has no spaces.
fn default_session_title(runtime: &str, cwd: &std::path::Path, suffix: &str) -> String {
    let directory = cwd.file_name().unwrap_or_default().to_string_lossy();
    let directory = directory.split_whitespace().collect::<Vec<_>>().join("-");
    [runtime, &directory, suffix]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

fn native_home(name: &str, folder: &str) -> Result<PathBuf> {
    if let Some(path) = std::env::var_os(name).filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    Ok(PathBuf::from(
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .context("User home is unavailable")?,
    )
    .join(folder))
}

fn native_host(
    runtime: &str,
    host_pid: Option<u32>,
    host_shell_pid: Option<u32>,
) -> Result<NativeHost> {
    if let Some(pid) = host_pid {
        return Ok(NativeHost::capture(pid)?);
    }
    if let Some(pid) = host_shell_pid {
        anyhow::ensure!(runtime == "codex", "Unexpected native shell wrapper");
        return codex_windows_host(pid);
    }
    if runtime == "codex" {
        // The POSIX hook uses exec, replacing the provider's hook shell.
        return Ok(NativeHost::parent(std::process::id())?);
    }
    let pid = std::env::var("CLAUDE_PID")
        .context("Claude did not supply its native CLAUDE_PID")?
        .parse::<u32>()
        .context("Invalid native CLAUDE_PID")?;
    let host = NativeHost::capture(pid)?;
    // Hooks/Monitor supply the authoritative PID. Check native ancestry rather
    // than trusting a shell's PPID or finding a process by executable name.
    let mut ancestor = NativeHost::parent(std::process::id())?;
    for _ in 0..16 {
        if ancestor == host {
            return Ok(host);
        }
        ancestor = NativeHost::parent(ancestor.pid)?;
    }
    bail!("The native Claude host is not a verified ancestor of this integration")
}

#[cfg(windows)]
fn codex_windows_host(shell_pid: u32) -> Result<NativeHost> {
    checked_codex_windows_host(
        shell_pid,
        cccc_windows_process::parent_pids::<3>,
        NativeHost::capture,
        cccc_windows_process::image_path,
    )
}

// Check all three parent links twice without taking two snapshots per link.
#[cfg(any(windows, test))]
fn checked_codex_windows_host(
    shell_pid: u32,
    parents: impl Fn(u32) -> std::io::Result<[u32; 3]>,
    capture: impl Fn(u32) -> std::io::Result<NativeHost>,
    image: impl Fn(u32) -> std::io::Result<PathBuf>,
) -> Result<NativeHost> {
    let child = capture(std::process::id())?;
    let links = parents(child.pid)?;
    let [bridge, shell, host] = links;
    anyhow::ensure!(bridge == shell_pid, "Native hook wrapper identity changed");
    let bridge = capture(bridge)?;
    let shell = capture(shell)?;
    let host = capture(host)?;
    for (child, parent) in [(&child, &bridge), (&bridge, &shell), (&shell, &host)] {
        anyhow::ensure!(
            parent.pid > 1
                && parent.pid != child.pid
                && parent.boot == child.boot
                && parent.started.parse::<u128>()? <= child.started.parse::<u128>()?,
            "Native parent identity changed"
        );
    }
    let image_name = |pid| -> Result<String> {
        Ok(image(pid)?
            .file_name()
            .context("Native shell executable unavailable")?
            .to_string_lossy()
            .to_ascii_lowercase())
    };
    anyhow::ensure!(
        image_name(bridge.pid)? == "powershell.exe",
        "Unexpected native hook bridge"
    );
    anyhow::ensure!(
        matches!(
            image_name(shell.pid)?.as_str(),
            "cmd.exe" | "powershell.exe" | "pwsh.exe" | "bash.exe" | "sh.exe" | "zsh.exe"
        ),
        "Native Codex hook shell could not be verified; no host was registered"
    );
    anyhow::ensure!(
        parents(child.pid)? == links,
        "Native parent identity changed"
    );
    for process in [&child, &bridge, &shell, &host] {
        anyhow::ensure!(
            capture(process.pid)? == *process,
            "Native parent identity changed"
        );
    }
    Ok(host)
}

#[cfg(not(windows))]
fn codex_windows_host(_shell_pid: u32) -> Result<NativeHost> {
    bail!("The native Windows hook bridge is unavailable on this platform")
}

// An npm shim can start the proxy but cannot carry a multiline queue command.
// Use the running Codex installation, which may differ from the first one on PATH.
#[cfg(any(windows, test))]
fn windows_codex_program(
    program: Option<PathBuf>,
    hook_host: Option<&NativeHost>,
    image_path: impl FnOnce(u32) -> std::io::Result<PathBuf>,
) -> Result<Option<PathBuf>> {
    let Some(host) = hook_host else {
        return Ok(program);
    };
    if !program
        .as_deref()
        .and_then(|p| p.file_name())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("codex.cmd") || name.eq_ignore_ascii_case("codex.bat")
        })
    {
        return Ok(program);
    }
    let image = image_path(host.pid).ok().filter(|path| {
        path.is_absolute()
            && path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("codex.exe"))
            && path.is_file()
    });
    anyhow::ensure!(host.alive(), "Native parent identity changed");
    Ok(image.or(program))
}

async fn hook(
    home: &HomeLayout,
    runtime: &str,
    host_pid: Option<u32>,
    host_shell_pid: Option<u32>,
    provider_home: Option<PathBuf>,
) -> Result<()> {
    if local_sessions::cccc_owned_environment() {
        return Ok(());
    }
    let runtime = match runtime {
        "codex" => LocalSessionRuntime::Codex,
        "claude" => LocalSessionRuntime::Claude,
        _ => bail!("Unsupported native runtime"),
    };
    if local_sessions::integration_disabled(home, runtime)? {
        return Ok(());
    }
    let mut input = String::new();
    tokio::io::stdin()
        .take(16 * 1024 * 1024)
        .read_to_string(&mut input)
        .await?;
    let event: Value = serde_json::from_str(&input)?;
    // Codex subagents share the parent's session_id. Their prompts must
    // neither replace the parent's registration nor probe on its behalf.
    if runtime == LocalSessionRuntime::Codex
        && event["agent_id"].as_str().is_some_and(|id| !id.is_empty())
    {
        return Ok(());
    }
    let native_id = event["session_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .context("Native hook did not supply session_id")?;
    let host = native_host(runtime.as_str(), host_pid, host_shell_pid)?;
    let identity = if runtime == LocalSessionRuntime::Codex {
        native_id.to_owned()
    } else {
        host.key()
    };
    let source_id = runtime.source_id(&identity);
    if event["hook_event_name"] == "SessionEnd" {
        local_sessions::retire(home, &source_id, native_id, &host, RetireReason::SessionEnd)?;
        return Ok(());
    }
    if !matches!(
        event["hook_event_name"].as_str(),
        Some("SessionStart" | "UserPromptSubmit")
    ) {
        return Ok(());
    }
    let cwd = event["cwd"]
        .as_str()
        .context("Native hook did not supply cwd")?
        .to_owned();
    let default_title = default_session_title(
        if runtime == LocalSessionRuntime::Codex {
            "Codex"
        } else {
            "Claude"
        },
        std::path::Path::new(&cwd),
        &if runtime == LocalSessionRuntime::Codex {
            native_id
                .get(native_id.len().saturating_sub(6)..)
                .unwrap_or(native_id)
                .to_owned()
        } else {
            host.pid.to_string()
        },
    );
    let title = event["session_title"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&default_title)
        .chars()
        .take(160)
        .collect();
    let (codex_home, codex_program) = if runtime == LocalSessionRuntime::Codex {
        let directory = std::path::absolute(
            provider_home
                .clone()
                .map(Ok)
                .unwrap_or_else(|| native_home("CODEX_HOME", ".codex"))?,
        )?;
        let program = cccc_runtime::resolve_executable_in_path(
            "codex",
            std::env::var("PATH").ok().as_deref(),
        );
        #[cfg(windows)]
        let program = windows_codex_program(
            program,
            host_shell_pid.map(|_| &host),
            cccc_windows_process::image_path,
        )?;
        (Some(directory), program)
    } else {
        (None, None)
    };
    // Commit the lifecycle before probing the shared server. A timed-out hook
    // must leave the session visible for an explicit receive check.
    let ready = codex_program.is_none().then_some(false);
    let compacted = event["hook_event_name"] == "SessionStart" && event["source"] == "compact";
    let session = NativeSession {
        source_id,
        runtime,
        native_session_id: native_id.into(),
        host,
        cwd,
        title,
        origin: None,
        revision: uuid::Uuid::new_v4().to_string(),
        context_epoch: 0,
        codex_home,
        codex_can_receive: false,
        codex_program,
        claude_config_dir: if runtime == LocalSessionRuntime::Claude {
            Some(std::path::absolute(provider_home.map(Ok).unwrap_or_else(
                || native_home("CLAUDE_CONFIG_DIR", ".claude"),
            )?)?)
        } else {
            None
        },
        pi_agent_dir: None,
        opencode_config_dir: None,
        opencode_server: None,
        retired: None,
    };
    let registered = if compacted {
        local_sessions::write_after_compact(home, session, ready)
    } else {
        local_sessions::write_with_codex_readiness(home, session, ready)
    };
    let session = match registered {
        Ok(session) => session,
        Err(_) if local_sessions::integration_disabled(home, runtime)? => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if let (Some(program), Some(directory)) = (&session.codex_program, &session.codex_home)
        && let Ok(info) = cccc_runtime::native_codex_session_info(
            program,
            directory,
            std::path::Path::new(&session.cwd),
            &session.native_session_id,
        )
        .await
    {
        local_sessions::complete_codex_hook(home, &session, info)?;
    }
    Ok(())
}

async fn request(client: &DaemonClient, op: &str, args: Value) -> Result<Value> {
    let response = client
        .call(&DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().unwrap_or_default(),
        })
        .await?;
    if let Some(error) = response.error {
        bail!("{}: {}", error.code, error.message)
    }
    Ok(Value::Object(response.result))
}

async fn receive(home: &HomeLayout, host_pid: Option<u32>) -> Result<()> {
    if local_sessions::cccc_owned_environment() {
        return Ok(());
    }
    let host = native_host("claude", host_pid, None)?;
    let source_id = format!("claude:{}", host.key());
    let connection_id = uuid::Uuid::new_v4().to_string();
    let client = DaemonClient::new(home.clone()).with_timeout(Duration::from_secs(2));
    let mut attached = false;
    let mut attached_revision = String::new();
    let mut heartbeat_at = tokio::time::Instant::now() - Duration::from_secs(5);
    let mut next_notice_at = tokio::time::Instant::now();
    let mut output = tokio::io::stdout();
    let mut stop = std::pin::pin!(stop_signal());
    let mut wait = RECEIVE_POLL;
    let result = async {
        loop {
            tokio::select! {
                ()=&mut stop=>break,
                ()=tokio::time::sleep(wait)=>{},
            }
            wait = RECEIVE_POLL;
            if !host.alive() {
                break;
            }
            // SessionEnd/SessionStart can temporarily retire lifecycle identity.
            // Waiting for the new native callback never starts a model turn.
            let current = match local_sessions::read(home, &source_id) {
                Ok(current) => current,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    attached = false;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            // A long-lived Claude Monitor survives /clear and /resume. A new
            // conversation revision must cross the true attachment boundary,
            // rather than only renewing its resource-owned heartbeat lease.
            if current.revision != attached_revision {
                attached = false;
            }
            if !attached || heartbeat_at.elapsed() >= Duration::from_secs(5) {
                let op = if attached {
                    "local_session_receiver_heartbeat"
                } else {
                    "local_session_receiver_attach"
                };
                match request(
                    &client,
                    op,
                    json!({"source_id":source_id,"connection_id":connection_id}),
                )
                .await
                {
                    Ok(_) => {
                        attached = true;
                        attached_revision.clone_from(&current.revision);
                        heartbeat_at = tokio::time::Instant::now();
                    }
                    Err(_) => {
                        // Plugin reload may start the replacement before the old
                        // Monitor detaches or its lease expires. Retrying this
                        // idempotent registration never repeats a native message.
                        attached = false;
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                }
            }
            if tokio::time::Instant::now() < next_notice_at {
                continue;
            }
            let next = match request(
                &client,
                "local_session_receiver_next",
                json!({"source_id":source_id,"connection_id":connection_id}),
            )
            .await
            {
                Ok(next) => next,
                Err(_) => {
                    attached = false;
                    continue;
                }
            };
            if next["handoff"].is_null() {
                wait = IDLE_RECEIVE_POLL;
                continue;
            }
            let handoff = &next["handoff"];
            // One notification per handoff: Monitor joins records written together
            // and keeps them in order.
            let mut records = String::new();
            for record in monitor_records::records(handoff["text"].as_str().unwrap_or_default()) {
                records.push_str(&record);
                records.push('\n');
            }
            output.write_all(records.as_bytes()).await?;
            output.flush().await?;
            next_notice_at = tokio::time::Instant::now() + MONITOR_NOTICE_GAP;
            // Never replay stdout if an ACK is lost. The daemon retains and settles
            // the existing delivery claim, then continues with later messages.
            let _ = request(
                &client,
                "local_session_receiver_ack",
                json!({"source_id":source_id,"connection_id":connection_id,
            "handoff_id":handoff["handoff_id"],"state":"accepted"}),
            )
            .await;
        }
        Ok(())
    }
    .await;
    let _ = request(
        &client,
        "local_session_receiver_detach",
        json!({"source_id":source_id,"connection_id":connection_id}),
    )
    .await;
    result
}

async fn stop_signal() {
    #[cfg(unix)]
    {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            tokio::select! {_=tokio::signal::ctrl_c()=>{},_=signal.recv()=>{}}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod tests {
    use super::{NativeHost, default_session_title, windows_codex_program};
    use std::path::Path;

    #[test]
    fn windows_hook_requires_two_matching_chains_and_the_same_live_processes() {
        use std::cell::Cell;
        let host = std::process::id() + 1;
        let shell = host + 1;
        let bridge = shell + 1;
        for change in ["none", "link", "pid", "newer", "wrapper", "bridge", "shell"] {
            let scans = Cell::new(0);
            let found = super::checked_codex_windows_host(
                if change == "wrapper" {
                    bridge + 1
                } else {
                    bridge
                },
                |_| {
                    scans.set(scans.get() + 1);
                    Ok(if scans.get() == 2 && change == "link" {
                        [bridge, shell, host + 3]
                    } else {
                        [bridge, shell, host]
                    })
                },
                |pid| {
                    let reused = change == "pid" && scans.get() == 2 && pid == shell;
                    let newer = change == "newer" && pid == host;
                    Ok(NativeHost {
                        pid,
                        boot: "test".into(),
                        started: (if reused || newer { "11" } else { "10" }).into(),
                    })
                },
                |pid| {
                    Ok(match pid {
                        p if p == bridge && change != "bridge" => "powershell.exe",
                        p if p == shell && change != "shell" => "pwsh.exe",
                        _ => "other.exe",
                    }
                    .into())
                },
            );
            if change == "none" {
                assert_eq!(found.expect("same host").pid, host);
                assert_eq!(scans.get(), 2);
            } else {
                assert!(found.is_err(), "{change}");
            }
        }
    }

    #[test]
    fn windows_codex_shim_uses_the_live_host_even_when_path_names_another_installation() {
        let temp = tempfile::tempdir().expect("fixture");
        let host = NativeHost::capture(std::process::id()).expect("host");
        let running = temp.path().join("另一份 Codex").join("CoDeX.ExE");
        std::fs::create_dir(temp.path().join("另一份 Codex")).expect("installation");
        std::fs::write(&running, b"running").expect("host image");
        let other = temp.path().join("codex.exe");
        std::fs::write(&other, b"other").expect("other installation");
        for name in ["codex.CMD", "Codex.bat"] {
            let shim = temp.path().join(name);
            let program = windows_codex_program(Some(shim), Some(&host), |pid| {
                assert_eq!(pid, host.pid);
                Ok(running.clone())
            })
            .expect("same host");
            assert_eq!(program.as_ref(), Some(&running));
        }
        for (program, automatic) in [
            (Some(other), true),
            (None, true),
            (Some(temp.path().join("codex.cmd")), false),
        ] {
            let chosen = windows_codex_program(program.clone(), automatic.then_some(&host), |_| {
                panic!("an explicit host or a non-batch launch must not inspect the image")
            });
            assert_eq!(chosen.expect("unchanged"), program);
        }
    }

    #[test]
    fn windows_codex_shim_requires_an_existing_image_and_the_same_host_identity() {
        let temp = tempfile::tempdir().expect("fixture");
        let mut host = NativeHost::capture(std::process::id()).expect("host");
        let shim = Some(temp.path().join("codex.cmd"));
        let other = temp.path().join("other.exe");
        std::fs::write(&other, b"other").expect("unrelated executable");
        let image = temp.path().join("codex.exe");
        for candidate in [
            Ok(other),
            Ok("codex.exe".into()),
            Ok(image.clone()),
            Err(std::io::ErrorKind::PermissionDenied.into()),
        ] {
            let chosen = windows_codex_program(shim.clone(), Some(&host), |_| candidate);
            assert_eq!(chosen.expect("keep shim"), shim);
        }
        std::fs::write(&image, b"replacement").expect("new image");
        host.started.push('0');
        assert!(windows_codex_program(shim.clone(), Some(&host), |_| Ok(image)).is_err());
        assert!(
            windows_codex_program(shim, Some(&host), |_| Err(
                std::io::ErrorKind::NotFound.into()
            ))
            .is_err()
        );
    }

    #[test]
    fn a_default_session_title_has_three_parts_and_no_spaces() {
        let title = |cwd, suffix| default_session_title("Codex", Path::new(cwd), suffix);
        assert_eq!(title("/work/cccc", "0632d7"), "Codex_cccc_0632d7");
        assert_eq!(title("/work/my-app", "0632d7"), "Codex_my-app_0632d7");
        assert_eq!(
            title("/work/my  new app", "0632d7"),
            "Codex_my-new-app_0632d7"
        );
        // The filesystem root has no directory name to show.
        assert_eq!(title("/", "0632d7"), "Codex_0632d7");
    }
}
