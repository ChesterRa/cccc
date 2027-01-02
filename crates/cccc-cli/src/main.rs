#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
mod args;
mod commands;
mod confirm;
#[cfg(windows)]
mod console_encoding;
mod daemon_lifecycle;
mod daemon_takeover;
#[cfg(any(windows, test))]
mod detached_daemon_owner;
mod host_state;
mod periodic_update;
mod process_recovery;
mod shutdown;
mod systemd_kill_mode;
mod tui;
mod update_checker;
mod update_host;
mod web_endpoint;
mod web_host;
mod web_instance;
mod web_launch;
mod web_voice_recovery;

use anyhow::{Result, bail};
use args::{Cli, CommandKind, DaemonAction, HermesAction, RuntimeAction, WebModeArg};
use cccc_client::DaemonClient;
use cccc_core::{GroupStore, HomeLayout, active};
use cccc_daemon::{DetachedDaemon, StartOutcome};
use clap::Parser;
use commands::common::{call, print};
use serde_json::json;
use std::io::IsTerminal;

const PRODUCT_VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> Result<()> {
    #[cfg(windows)]
    {
        cccc_windows_console::keep_output_pipes();
        if let Some(result) =
            cccc_daemon::session_owner::windows_launch_entry(env!("CCCC_SOURCE_ID"))
        {
            return Ok(result?);
        }
        cccc_daemon::session_owner::await_admission()?;
    }
    // The process watchdog blocks terminal signals on its own thread, so it
    // runs before the async runtime starts any other thread.
    if let Some(result) = cccc_runtime::run_process_watchdog_from_args() {
        return Ok(result?);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let exit = runtime.block_on(run())?;
    web_host::finish_launch(runtime, exit)
}

async fn run() -> Result<web_host::LaunchExit> {
    cccc_core::build_info::initialize(env!("CCCC_SOURCE_ID"));
    // A daemon started by this process owns the device-session gateway.
    cccc_daemon::session_node_host::register(std::sync::Arc::new(cccc_session_node::Host));
    #[cfg(windows)]
    let _console_encoding = console_encoding::use_utf8();
    // rustls refuses to choose a crypto backend once the graph enables both of
    // them, and this one does: serenity pulls in `ring` beside the workspace's
    // `aws-lc-rs`. Without a provider every TLS handshake panics its own task,
    // which leaves a daemon alive but unable to reach any IM bridge. Install it
    // at the single entry point every subcommand shares -- `daemon run` and
    // `mcp` run from this same binary -- so no process reaches TLS without one.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let cli = Cli::parse();
    if cli.headless && cli.command.is_some() {
        bail!("--headless is a launch option; use cccc --headless without a subcommand");
    }
    // Answered before anything else, so checking a staged program never
    // touches a CCCC home.
    if matches!(&cli.command, Some(CommandKind::Update(args)) if args.self_check) {
        return update_host::print_self_check().map(done);
    }
    if matches!(
        &cli.command,
        Some(CommandKind::Runtime {
            action: RuntimeAction::AntigravityHook
        })
    ) {
        return run_antigravity_hook().map(done);
    }
    // The readings belong to the calling process. Resolving the CCCC home can
    // fail where they still work: without a user home, or with a relative
    // CCCC_HOME under a removed working directory.
    if let Some(CommandKind::HostStatus(args)) = &cli.command {
        return commands::host_status::run(args.json).map(done);
    }
    let home = HomeLayout::resolve()?;
    let client = DaemonClient::new(home.clone());
    let finished: Result<()> = match cli.command {
        None => {
            let terminal = web_host::use_terminal_interface(
                !cli.headless,
                std::io::stdin().is_terminal() && std::io::stdout().is_terminal(),
                cccc_web::WebMode::from_env(),
            );
            return web_host::launch(home, cli.host, cli.port, None, terminal).await;
        }
        Some(CommandKind::Web(args)) => {
            if args.reload {
                eprintln!(
                    "[cccc] --reload is accepted for compatibility; the standalone Rust server does not use a source reloader"
                );
            }
            if args.log_level != "info" {
                eprintln!(
                    "[cccc] --log-level is accepted for compatibility; configure Rust logging with RUST_LOG"
                );
            }
            let mode = if args.exhibit {
                Some(cccc_web::WebMode::Exhibit)
            } else {
                args.mode.map(|mode| match mode {
                    WebModeArg::Normal => cccc_web::WebMode::Normal,
                    WebModeArg::Exhibit => cccc_web::WebMode::Exhibit,
                })
            };
            return web_host::launch(home, cli.host, cli.port, mode, false).await;
        }
        Some(CommandKind::Mcp {
            local_session_runtime,
            local_session_host_pid,
        }) => {
            cccc_mcp::run_stdio_with_local_session(
                home,
                local_session_runtime.as_deref(),
                local_session_host_pid,
            )
            .await
        }
        Some(CommandKind::Version) => {
            println!("cccc {PRODUCT_VERSION}");
            Ok(())
        }
        Some(CommandKind::Home) => {
            println!("{}", home.root().display());
            Ok(())
        }
        Some(CommandKind::Attach { path, group_id }) => {
            // The daemon runs from its own runtime home, not this terminal's project.
            let path = std::path::absolute(path)?;
            print(
                commands::common::select_after_call(
                    &client,
                    &home,
                    "attach",
                    json!({"path":path.to_string_lossy(),"group_id":group_id,"by":"user"}),
                )
                .await?,
            )
        }
        Some(CommandKind::Group(args)) => commands::group::run(&client, &home, args).await,
        Some(CommandKind::Groups) => print(call(&client, "group_list", json!({})).await?),
        Some(CommandKind::Use { group_id }) => {
            select_active_group(&home, &group_id)?;
            show_group(&client, &group_id).await
        }
        Some(CommandKind::Active) => {
            let group_id = commands::common::default_group(&home)?
                .ok_or_else(|| anyhow::anyhow!("no active group"))?;
            show_group(&client, &group_id).await
        }
        Some(CommandKind::Actor(args)) => commands::actor::run(&client, &home, args).await,
        Some(CommandKind::Sessions(args)) => commands::sessions::run(&home, args.action).await,
        Some(CommandKind::Prompt(args)) => {
            commands::integrations::prompt(&client, &home, args).await
        }
        Some(CommandKind::Im(args)) => {
            let binding = web_launch::resolve(&home, cli.host.as_deref(), cli.port)?;
            let web_endpoint = web_endpoint::format(&binding.host, binding.port);
            commands::integrations::im(&client, &home, &web_endpoint, args).await
        }
        Some(CommandKind::Space(args)) => {
            let binding = web_launch::resolve(&home, cli.host.as_deref(), cli.port)?;
            let web_endpoint = web_endpoint::format(&binding.host, binding.port);
            commands::integrations::space(&client, &home, &web_endpoint, args).await
        }
        Some(CommandKind::Connect(args)) => {
            commands::messaging::connect(&client, &home, args).await
        }
        Some(CommandKind::Send(args)) => commands::messaging::send(&client, &home, args).await,
        Some(CommandKind::TrackedSend(args)) => {
            commands::messaging::tracked(&client, &home, args).await
        }
        Some(CommandKind::Reply(args)) => commands::messaging::reply(&client, &home, args).await,
        Some(CommandKind::Deliver(args)) => {
            commands::messaging::deliver(&client, &home, args).await
        }
        Some(CommandKind::CancelReply(args)) => {
            commands::messaging::cancel_reply(&client, &home, args).await
        }
        Some(CommandKind::Tail(args)) => commands::messaging::tail(&client, &home, args).await,
        Some(CommandKind::Inbox(args)) => commands::messaging::inbox(&client, &home, args).await,
        Some(CommandKind::InboxSummary(args)) => {
            commands::messaging::inbox_summary(&client, &home, args).await
        }
        Some(CommandKind::Ledger(args)) => commands::messaging::ledger(&client, &home, args).await,
        Some(CommandKind::Daemon { action }) => daemon(action, home, &client).await,
        Some(CommandKind::Runtime { action }) => runtime(&client, action).await,
        Some(CommandKind::Login) => commands::membership::login(&client).await,
        Some(CommandKind::Direct { action }) => commands::direct::run(&client, action).await,
        Some(CommandKind::Logout) => commands::membership::logout(&client).await,
        Some(CommandKind::Reach { action }) => commands::membership::reach(&client, action).await,
        Some(CommandKind::Status) => commands::status::run(&home, PRODUCT_VERSION).await,
        Some(CommandKind::Doctor(args)) => {
            commands::doctor::run(&home, PRODUCT_VERSION, args.all, args.json).await
        }
        Some(CommandKind::HostStatus(args)) => commands::host_status::run(args.json),
        Some(CommandKind::Setup(args)) => {
            // Setup owns synchronous provider commands and the explicit ACP login runtime.
            tokio::task::spawn_blocking(move || commands::setup::run(&home, args)).await?
        }
        Some(CommandKind::Update(args)) => {
            if args.installer_check {
                match cccc_daemon::session_owner::installer_check(&home).await {
                    // A silent success from an older Windows release proves nothing
                    // about live owners. Keep empty and Unix checks silent.
                    Ok(owners) if cfg!(windows) && !owners.is_empty() => {
                        println!("{}", serde_json::to_string(&owners)?);
                    }
                    Ok(_) => {}
                    Err(reason) => {
                        eprintln!("{reason}");
                        std::process::exit(1);
                    }
                }
                Ok(())
            } else if let Some(transaction) = args.resume {
                return update_host::resume(home, transaction).await;
            } else if let Some(transaction) = args.recover {
                update_host::recover(&home, &transaction).await
            } else {
                commands::update::run(&home, args).await
            }
        }
    };
    finished.map(done)
}

fn done((): ()) -> web_host::LaunchExit {
    web_host::LaunchExit::Done
}

async fn daemon(action: DaemonAction, home: HomeLayout, client: &DaemonClient) -> Result<()> {
    match action {
        DaemonAction::ProcessRecovery {
            owner,
            owner_id,
            action,
        } => process_recovery::run(home, client, owner, owner_id, action).await,
        DaemonAction::Run { update_resume } => match update_resume {
            Some(transaction) => {
                cccc_daemon::run_with_diagnostics_resuming(home, &transaction).await
            }
            None => {
                let _ = update_host::recover_local_before_start(&home)?;
                cccc_daemon::run_with_diagnostics(home).await
            }
        },
        DaemonAction::SessionOwner { owner_id } => {
            cccc_daemon::session_owner::run_with_browser_launcher(
                home,
                &owner_id,
                cccc_web::browser_launcher(),
            )
            .await
        }
        DaemonAction::Stop { keep_agents } => {
            let intent = if keep_agents {
                daemon_lifecycle::StopIntent::KeepAgents
            } else {
                daemon_lifecycle::StopIntent::StopAgents
            };
            let (mut response, receipt) =
                daemon_lifecycle::stop_for_user(client, &home, intent).await?;
            if response.ok {
                // A combined `cccc` process owns both Web and daemon. Do not
                // report process-wide shutdown while that executable is still
                // serving Web (or still locked against a Windows update).
                drop(
                    web_instance::wait_until_free(&home, daemon_lifecycle::DAEMON_SHUTDOWN_TIMEOUT)
                        .await?,
                );
                if let Some(line) = daemon_lifecycle::receipt_line(&home, intent, &receipt) {
                    cccc_runtime::diagnostic(format_args!("{line}"));
                }
                // Scripts read the same facts from stdout; an old daemon's reply is unchanged.
                match &receipt {
                    daemon_lifecycle::Receipt::NotSupported => {}
                    daemon_lifecycle::Receipt::Missing => {
                        response
                            .result
                            .insert("receipt".into(), serde_json::Value::Null);
                    }
                    daemon_lifecycle::Receipt::Confirmed(report)
                    | daemon_lifecycle::Receipt::WithoutDaemon(report) => {
                        response
                            .result
                            .insert("receipt".into(), serde_json::to_value(report)?);
                    }
                }
            }
            let left_group_terminals = matches!(
                &receipt,
                daemon_lifecycle::Receipt::Confirmed(report)
                | daemon_lifecycle::Receipt::WithoutDaemon(report)
                    if report.plain_stop_left_group_terminals()
            );
            print(response)?;
            // An earlier installer checks only the agent lists of this reply: a failed exit keeps
            // it from installing while a Group terminal this stop could not end may still run.
            if left_group_terminals {
                bail!(
                    "CCCC stopped, but it could not confirm that every Group terminal stopped; see the receipt above"
                );
            }
            Ok(())
        }
        DaemonAction::Status => {
            if daemon_lifecycle::ping(client).await {
                println!("CCCC daemon: running");
                Ok(())
            } else {
                bail!("CCCC daemon: not running")
            }
        }
        DaemonAction::WaitReady { timeout_secs } => {
            let deadline =
                tokio::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
            if daemon_lifecycle::wait_until_ready(client, deadline).await {
                println!("CCCC daemon: ready");
                Ok(())
            } else {
                bail!("CCCC daemon: not ready after {timeout_secs}s")
            }
        }
        DaemonAction::Start => {
            let _ = update_host::recover_local_before_start(&home)?;
            // Before anything that could stop, replace or adopt a daemon: while
            // an update holds this home, only its own relay may start one.
            cccc_core::attended_update::check_start(
                &home,
                None,
                &cccc_core::attended_update::BuildIdentity::current(),
            )?;
            daemon_lifecycle::replace_incompatible(&home, client).await?;
            if daemon_lifecycle::ping(client).await {
                println!("CCCC daemon: already running");
                return Ok(());
            }
            let executable = std::env::current_exe()?;
            match DetachedDaemon::new(executable, ["daemon", "run"])
                .start(&home)
                .await?
            {
                StartOutcome::AlreadyRunning => println!("CCCC daemon: already running"),
                StartOutcome::Started(pid) => {
                    println!("CCCC daemon: started pid={pid}");
                    if let Some(line) = daemon_lifecycle::retained_line(client, &home).await {
                        cccc_runtime::diagnostic(format_args!("{line}"));
                    }
                }
            }
            Ok(())
        }
    }
}

async fn show_group(client: &DaemonClient, group_id: &str) -> Result<()> {
    print(call(client, "group_show", json!({"group_id":group_id})).await?)
}

fn select_active_group(home: &HomeLayout, group_id: &str) -> Result<()> {
    GroupStore::new(home.clone())?
        .load(group_id)
        .map_err(|_| anyhow::anyhow!("group not found: {group_id}"))?;
    let selection = commands::common::terminal_selection(home)?;
    active::set(home, group_id)?;
    if let Some(selection) = selection {
        commands::common::record_selection(&selection, group_id)?;
    }
    Ok(())
}

async fn runtime(client: &DaemonClient, action: RuntimeAction) -> Result<()> {
    match action {
        RuntimeAction::List { all } => {
            let mut runtimes = cccc_runtime::detect_runtimes();
            if !all {
                runtimes.retain(|runtime| runtime.name != "custom");
            }
            println!("{}", serde_json::to_string_pretty(&runtimes)?);
        }
        RuntimeAction::Hermes { action } => {
            let (op, args) = match action {
                HermesAction::Status => ("runtime_hermes_status", json!({})),
                HermesAction::Prepare { cwd } => ("runtime_hermes_prepare", json!({"cwd":cwd})),
                HermesAction::McpTest => ("runtime_hermes_mcp_test", json!({})),
            };
            print(call(client, op, args).await?)?;
        }
        RuntimeAction::AntigravityHook => return run_antigravity_hook(),
    }
    Ok(())
}

fn run_antigravity_hook() -> Result<()> {
    use std::io::Read;
    let state_file = std::env::var_os(cccc_core::antigravity_hook::ENV_STATE_FILE);
    let launch_id = std::env::var(cccc_core::antigravity_hook::ENV_LAUNCH_ID).ok();
    let group_id = std::env::var("CCCC_GROUP_ID").ok();
    let actor_id = std::env::var("CCCC_ACTOR_ID").ok();
    if let (Some(state_file), Some(launch_id), Some(group_id), Some(actor_id)) =
        (state_file, launch_id, group_id, actor_id)
        && !state_file.is_empty()
    {
        let mut raw = Vec::new();
        let limit = (cccc_core::antigravity_hook::MAX_HOOK_STDIN_BYTES + 1) as u64;
        let read_ok = std::io::stdin().take(limit).read_to_end(&mut raw).is_ok();
        handle_antigravity_hook_input(
            std::path::Path::new(&state_file),
            &launch_id,
            &group_id,
            &actor_id,
            read_ok.then_some(raw.as_slice()),
        );
    }
    println!("{{}}");
    Ok(())
}

fn handle_antigravity_hook_input(
    state_file: &std::path::Path,
    launch_id: &str,
    group_id: &str,
    actor_id: &str,
    raw: Option<&[u8]>,
) {
    let Some(raw) = raw else {
        let _ = cccc_core::antigravity_hook::revoke_idle(
            state_file,
            launch_id,
            group_id,
            actor_id,
            "stdin_read_error",
        );
        return;
    };
    if raw.len() > cccc_core::antigravity_hook::MAX_HOOK_STDIN_BYTES {
        let _ = cccc_core::antigravity_hook::revoke_idle(
            state_file,
            launch_id,
            group_id,
            actor_id,
            "oversized_payload",
        );
        return;
    }
    match serde_json::from_slice::<serde_json::Value>(raw) {
        Ok(payload) => {
            let _ = cccc_core::antigravity_hook::apply_hook_payload(
                state_file, launch_id, group_id, actor_id, &payload,
            );
        }
        Err(_) => {
            let _ = cccc_core::antigravity_hook::revoke_idle(
                state_file,
                launch_id,
                group_id,
                actor_id,
                "invalid_payload",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{handle_antigravity_hook_input, select_active_group};
    use cccc_core::{GroupStore, HomeLayout, active, antigravity_hook};

    #[test]
    fn oversized_antigravity_hook_input_revokes_only_its_own_launch_idle_state() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let l1_file = antigravity_hook::state_file_path(&home, "g_cli", "peer", "L1");
        let l2_file = antigravity_hook::state_file_path(&home, "g_cli", "peer", "L2");
        antigravity_hook::record_launch(
            &home,
            "g_cli",
            "peer",
            "L1",
            Some(11),
            "2026-11-25T00:00:00Z",
        )
        .expect("bind L1");
        let idle_payload = serde_json::to_vec(
            &serde_json::json!({"hookEventName":"SessionStart","conversationId":"c1"}),
        )
        .expect("json");
        handle_antigravity_hook_input(&l1_file, "L1", "g_cli", "peer", Some(&idle_payload));
        assert_eq!(
            antigravity_hook::read_live_state(
                &home,
                "g_cli",
                "peer",
                Some(11),
                "2026-11-25T00:00:00Z"
            )
            .expect("L1 idle")
            .status,
            "idle"
        );

        let oversized = vec![b'x'; antigravity_hook::MAX_HOOK_STDIN_BYTES + 1];
        handle_antigravity_hook_input(&l1_file, "L1", "g_cli", "peer", Some(&oversized));
        assert!(
            antigravity_hook::read_live_state(
                &home,
                "g_cli",
                "peer",
                Some(11),
                "2026-11-25T00:00:00Z"
            )
            .is_none(),
            "oversized PreInvocation must revoke stale idle evidence"
        );

        // Launch L2 is isolated: another oversized event from L1 cannot revoke L2.
        antigravity_hook::record_launch(
            &home,
            "g_cli",
            "peer",
            "L2",
            Some(22),
            "2026-11-25T00:01:00Z",
        )
        .expect("bind L2");
        handle_antigravity_hook_input(&l2_file, "L2", "g_cli", "peer", Some(&idle_payload));
        handle_antigravity_hook_input(&l1_file, "L1", "g_cli", "peer", Some(&oversized));
        assert_eq!(
            antigravity_hook::read_live_state(
                &home,
                "g_cli",
                "peer",
                Some(22),
                "2026-11-25T00:01:00Z"
            )
            .expect("L2 remains idle")
            .status,
            "idle"
        );
    }

    #[test]
    fn top_level_use_selects_a_group_without_overloading_scope_selection() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("active", "")
            .expect("group");

        select_active_group(&home, &group.group_id).expect("select group");

        assert_eq!(
            active::get(&home).expect("active").as_deref(),
            Some(group.group_id.as_str())
        );
        assert!(select_active_group(&home, "g_missing").is_err());
    }
}

#[cfg(test)]
cccc_daemon::session_owner_test_entry!();
