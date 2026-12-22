//! Local session ownership, independent of the collaboration daemon's lifetime.
//!
//! This private protocol is versioned separately from the public daemon IPC.
//! It executes admitted member operations; routing and delivery settlement stay
//! in the daemon.

mod admission;
mod backend;
pub mod browser;
mod browser_backend;
pub(crate) mod browser_operations;
pub mod chet;
mod chet_routing;
pub(crate) use chet_routing::{drain_chet, route_chet};
mod client;
#[cfg(windows)]
pub(crate) use client::no_owner_entry;
#[cfg(all(test, unix))]
mod confirmation_tests;
#[cfg(all(test, unix))]
mod contract_tests;
mod controller;
mod endpoint;
mod facade;
mod group_terminals;
mod installer;
mod mcp;
mod preservation;
mod projection;
mod protocol;
pub(crate) mod receipt;
mod recovery;
mod remote;
pub(crate) mod runtime;
mod shutdown;
#[cfg(all(test, unix))]
mod startup_input_tests;
#[cfg(all(test, unix, debug_assertions))]
mod test_entry;
mod transport;

#[doc(hidden)]
pub use cccc_runtime::process_watchdog_test_entry;
pub(crate) use controller::{
    group_terminal_groups, perform_group_terminal, read_group_terminal, start_group_terminal,
};
pub(crate) use facade::*;
pub use preservation::AgentObservations;
pub(crate) use protocol::{GroupTerminalAction, GroupTerminalRead, GroupTerminalRef};
pub use receipt::{
    AgentIdentity, GroupTerminalIdentity, GroupTerminalObservations, SHUTDOWN_REPORT_VERSION,
    ShutdownMode, ShutdownReport, decode_shutdown_report, read_shutdown_report,
    reads_group_terminal_receipts,
};

/// The independent holder and its native recovery must be enabled together.
/// Executable relay support alone does not establish holder preservation.
pub const fn platform_supported() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos", windows))
}

/// Read current holder and saved remote-work facts without starting or
/// acquiring resources. The deadline covers the complete observation.
pub async fn observations(
    home: &cccc_core::HomeLayout,
    budget: std::time::Duration,
) -> std::io::Result<AgentObservations> {
    preservation::observations(home, budget).await
}

pub async fn preservation_check(
    home: &cccc_core::HomeLayout,
    candidate: &cccc_core::update_capabilities::UpdateCapabilities,
) -> cccc_core::update_capabilities::KeepDecision {
    preservation::check(home, candidate).await
}
pub use shutdown::started_with_kept_work;
pub(crate) use shutdown::{
    StartupRetained, begin_shutdown, maintenance_selected, prepare_shutdown, select_shutdown,
    selected_shutdown, shutdown_request, startup_retained,
};

/// The private owner protocols this binary implements. This is a compiled
/// declaration, not evidence that an owner is running or preservation is ready.
pub fn ownership_contracts() -> &'static [u32] {
    if platform_supported() {
        return protocol::ACCEPTED_CONTRACTS;
    }
    &[]
}
/// The foreground host owns this in-process daemon and intends an ordinary
/// stop. Select that before a queued IPC request or an abort can lose intent.
pub fn begin_owned_stop(home: &cccc_core::HomeLayout) {
    shutdown::begin_shutdown(home);
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum RecoveryAction {
    List,
    Retry { id: String, version: String },
    Accept { id: String, version: String },
}

/// Offline review uses the same home and owner locks as daemon startup.
pub fn recover(
    home: &cccc_core::HomeLayout,
    owner_id: &str,
    action: RecoveryAction,
) -> anyhow::Result<serde_json::Value> {
    if platform_supported() {
        return recovery::recover(home, owner_id, action);
    }
    {
        let _ = (home, owner_id, action);
        anyhow::bail!("session-owner recovery is not implemented on this platform")
    }
}

fn owner_backend() -> &'static std::sync::OnceLock<std::sync::Arc<backend::Backend>> {
    static OWNER: std::sync::OnceLock<std::sync::Arc<backend::Backend>> =
        std::sync::OnceLock::new();
    &OWNER
}

fn install_backend(backend: std::sync::Arc<backend::Backend>) -> std::io::Result<()> {
    owner_backend()
        .set(backend)
        .map_err(|_| std::io::Error::other("session owner entry already initialized"))
}

pub(crate) fn is_owner() -> bool {
    owner_backend().get().is_some()
}

/// The Claude launcher calls before it can create or adopt an independent job.
pub(crate) fn protect_detached_work(group: &str, actor: &str) -> std::io::Result<()> {
    if let Some(backend) = owner_backend().get() {
        return backend.protect_detached_work(group, actor);
    }
    let _ = (group, actor);
    Ok(())
}

/// Call only with proof of no launch, a native prelaunch refusal, or the
/// existing native Stop/rollback's authoritative job-removal confirmation.
pub(crate) fn confirm_detached_work_stopped(group: &str, actor: &str) -> std::io::Result<()> {
    if let Some(backend) = owner_backend().get() {
        return backend.clear_detached_work(&(group.into(), actor.into()));
    }
    let _ = (group, actor);
    Ok(())
}

/// Keep a reader's exit observation in its owner. The daemon reconciles it
/// through its existing Group-maintenance path; the owner never writes that
/// collaboration event itself.
pub(crate) fn retain_provider_exit(group: &str, actor: &str, generation: &str) -> bool {
    if let Some(backend) = owner_backend().get() {
        backend.record_provider_exit(group, actor, generation);
        return true;
    }
    let _ = (group, actor, generation);
    false
}

/// The spawning controller's environment for this member, captured per Start.
/// This is live owner state, never logged or persisted in discovery metadata.
pub(crate) fn launch_environment(
    group: &str,
    actor: &str,
) -> Option<std::collections::BTreeMap<String, String>> {
    owner_backend().get()?.environment(group, actor)
}

/// The spawning controller's resume setting sent with this member's Start.
pub(crate) fn launch_resume(group: &str, actor: &str) -> Option<bool> {
    owner_backend().get()?.resume_setting(group, actor)
}

/// Only the actual owner publishes a binding; controllers cannot synthesize
/// one for an older owner. Its stable locator belongs in the main MCP entry.
/// The tool process cannot report to an owner on Windows yet, so none is named there.
pub(crate) fn mcp_binding_file(group: &str, actor: &str) -> Option<std::path::PathBuf> {
    if cfg!(windows) {
        return None;
    }
    owner_backend().get()?.mcp_binding_file(group, actor)
}

/// Stop retained member owners without starting the collaboration daemon or any
/// provider. The same home lock excludes a concurrent controller startup.
/// None means no live holder was found. A holder can have only a browser.
pub async fn stop_without_daemon(
    home: cccc_core::HomeLayout,
) -> anyhow::Result<Option<ShutdownReport>> {
    if platform_supported() {
        return tokio::task::spawn_blocking(move || controller::stop_offline(&home)).await?;
    }
    {
        let _ = home;
        anyhow::bail!("independent session ownership is not implemented on this platform")
    }
}

/// Whether an installer may replace the program while no daemon runs: either
/// no session owner runs, or the last daemon exit kept its agents and every
/// owner answers now. Err carries the reason and the next step. The check
/// creates or changes no file under CCCC_HOME and holds no lock afterwards.
pub async fn installer_check(
    home: &cccc_core::HomeLayout,
) -> Result<Vec<installer::CheckedOwner>, String> {
    installer::check(home).await
}

/// Internal process entry. The launcher must not preassign a process group:
/// this process establishes a new session before creating any member resource.
pub async fn run(home: cccc_core::HomeLayout, owner_id: &str) -> anyhow::Result<()> {
    run_owner(home, owner_id, None).await
}

/// Supply the executable's browser launcher to the independent holder itself.
/// Browser processes and their profile leases never belong to the daemon port.
pub async fn run_with_browser_launcher(
    home: cccc_core::HomeLayout,
    owner_id: &str,
    launcher: std::sync::Arc<dyn browser::BrowserLauncher>,
) -> anyhow::Result<()> {
    run_owner(home, owner_id, Some(launcher)).await
}

async fn run_owner(
    home: cccc_core::HomeLayout,
    owner_id: &str,
    launcher: Option<std::sync::Arc<dyn browser::BrowserLauncher>>,
) -> anyhow::Result<()> {
    if platform_supported() {
        return transport::run(home, owner_id, launcher).await;
    }
    {
        let _ = (home, owner_id, launcher);
        anyhow::bail!("independent session ownership is not implemented on this platform")
    }
}

/// Executable entry for development test harnesses. Release binaries contain
/// neither this helper nor the alternate child-launch path.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn run_test_child() {
    run_test_child_impl(None);
}

#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn run_test_child_with_browser_launcher(
    launcher: std::sync::Arc<dyn browser::BrowserLauncher>,
) {
    run_test_child_impl(Some(launcher));
}

#[cfg(debug_assertions)]
fn run_test_child_impl(launcher: Option<std::sync::Arc<dyn browser::BrowserLauncher>>) {
    let Ok(owner) = std::env::var("CCCC_TEST_SESSION_OWNER_CHILD") else {
        return;
    };
    let home = cccc_core::HomeLayout::resolve().expect("isolated owner home");
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("owner test executor")
        .block_on(run_owner(home, &owner, launcher))
        .expect("owner child");
}

/// Declare the internal executable entry in a Rust integration-test harness.
/// This includes the watchdog entry; do not also declare it in the same module.
#[doc(hidden)]
#[macro_export]
macro_rules! session_owner_test_entry {
    ($launcher:expr) => {
        $crate::session_owner::process_watchdog_test_entry!();
        #[cfg(all(unix, debug_assertions))]
        #[test]
        #[ignore = "internal session-owner subprocess entry"]
        fn __cccc_session_owner_child() {
            $crate::session_owner::run_test_child_with_browser_launcher($launcher);
        }
    };
    () => {
        $crate::session_owner::process_watchdog_test_entry!();
        #[cfg(all(unix, debug_assertions))]
        #[test]
        #[ignore = "internal session-owner subprocess entry"]
        fn __cccc_session_owner_child() {
            $crate::session_owner::run_test_child();
        }
    };
}

/// A command that only waits, for test members on every platform.
#[cfg(test)]
pub(crate) fn idle_command(seconds: u32) -> Vec<String> {
    let seconds = if cfg!(windows) { seconds + 1 } else { seconds }.to_string();
    let words: &[&str] = if cfg!(windows) {
        &["ping", "-n", &seconds, "127.0.0.1"]
    } else {
        &["sleep", &seconds]
    };
    words.iter().map(|word| (*word).to_owned()).collect()
}

#[cfg(windows)]
#[doc(hidden)]
pub fn windows_launch_entry(source: &'static str) -> Option<std::io::Result<()>> {
    crate::process_tree::windows::entry(
        || cccc_core::build_info::initialize(source),
        client::start_from_launcher,
    )
}
#[cfg(windows)]
#[doc(hidden)]
pub use crate::process_tree::windows::await_admission;
