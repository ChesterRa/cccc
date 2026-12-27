//! Preflight detection for Linux systemd `KillMode` before `--keep-agents` shutdown.
//!
//! Even a successful daemon exit can cause systemd to stop the whole unit,
//! including the agents and Group terminals the user asked to keep.

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServiceScope {
    System,
    User,
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct SystemdService {
    scope: ServiceScope,
    unit: String,
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KillMode {
    ControlGroup,
    Mixed,
    Process,
    None,
}

#[cfg(any(target_os = "linux", test))]
impl KillMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::ControlGroup => "control-group",
            Self::Mixed => "mixed",
            Self::Process => "process",
            Self::None => "none",
        }
    }

    fn kills_kept_agents(self) -> bool {
        matches!(self, Self::ControlGroup | Self::Mixed)
    }
}

/// Return a user-facing refusal message if `daemon_pid` is positively detected
/// as the main process of a Linux systemd service whose `KillMode` would kill
/// kept agents on exit. A daemon that was only started from inside another
/// service does not end that service, so it is not refused.
/// Returns `None` on non-Linux platforms, non-service cgroups, safe `KillMode`
/// values (`process` / `none`), or whenever detection is inconclusive.
#[cfg(target_os = "linux")]
pub(crate) async fn keep_agents_refusal(daemon_pid: u32) -> Option<String> {
    let cgroup_text = std::fs::read_to_string(format!("/proc/{daemon_pid}/cgroup")).ok()?;
    let service = parse_cgroup_service(&cgroup_text)?;
    let kill_mode = query_unit_kill_mode(&service, daemon_pid).await?;
    kill_mode
        .kills_kept_agents()
        .then(|| format_refusal(&service, kill_mode))
}

#[cfg(not(target_os = "linux"))]
pub(crate) async fn keep_agents_refusal(_daemon_pid: u32) -> Option<String> {
    None
}

#[cfg(target_os = "linux")]
async fn query_unit_kill_mode(service: &SystemdService, daemon_pid: u32) -> Option<KillMode> {
    use std::time::Duration;

    const SYSTEMCTL_TIMEOUT: Duration = Duration::from_secs(2);
    const SYSTEMCTL_OUTPUT_LIMIT: usize = 1024;

    let mut command = cccc_runtime::background_command("systemctl");
    if service.scope == ServiceScope::User {
        command.arg("--user");
    }
    command
        .arg("show")
        .arg("--property=MainPID,KillMode,ExitType,RemainAfterExit,SendSIGKILL")
        .arg("--")
        .arg(&service.unit);

    let output = cccc_runtime::capture_command(
        &mut command,
        None,
        SYSTEMCTL_TIMEOUT,
        SYSTEMCTL_OUTPUT_LIMIT,
    )
    .await
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    main_process_kill_mode(&stdout, daemon_pid)
}

/// The kill mode that applies when the daemon exits cleanly as the main process.
#[cfg(any(target_os = "linux", test))]
fn main_process_kill_mode(properties: &str, daemon_pid: u32) -> Option<KillMode> {
    let property = |name: &str| {
        properties
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
    };
    if property("MainPID")?.trim().parse::<u32>().ok()? != daemon_pid {
        return None;
    }
    let mode = parse_kill_mode(property("KillMode")?)?;
    // The unit can stay active after its main process exits.
    if property("ExitType") == Some("cgroup") || property("RemainAfterExit") == Some("yes") {
        return None;
    }
    // In mixed mode only the final signal targets the other processes.
    // In control-group mode they already receive the initial stop signal.
    if mode == KillMode::Mixed && property("SendSIGKILL") == Some("no") {
        return None;
    }
    Some(mode)
}

#[cfg(any(target_os = "linux", test))]
fn parse_cgroup_service(cgroup_text: &str) -> Option<SystemdService> {
    let mut v1_systemd_path = None;
    for line in cgroup_text.lines() {
        let mut parts = line.splitn(3, ':');
        let hierarchy = parts.next()?;
        let controllers = parts.next()?;
        let path = parts.next()?;
        if hierarchy == "0" && controllers.is_empty() {
            if let Some(service) = service_from_cgroup_path(path) {
                return Some(service);
            }
        } else if controllers.split(',').any(|c| c == "name=systemd") {
            v1_systemd_path = Some(path);
        }
    }
    v1_systemd_path.and_then(service_from_cgroup_path)
}

#[cfg(any(target_os = "linux", test))]
const USER_MANAGER_PREFIX: &str = "user@";

#[cfg(any(target_os = "linux", test))]
const SERVICE_SUFFIX: &str = ".service";

#[cfg(any(target_os = "linux", test))]
fn service_from_cgroup_path(path: &str) -> Option<SystemdService> {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if let Some(user_mgr_idx) = segments
        .iter()
        .position(|seg| seg.starts_with(USER_MANAGER_PREFIX) && seg.ends_with(SERVICE_SUFFIX))
    {
        let unit = segments[user_mgr_idx + 1..]
            .iter()
            .rev()
            .find(|seg| seg.ends_with(SERVICE_SUFFIX))?;
        return Some(SystemdService {
            scope: ServiceScope::User,
            unit: (*unit).to_string(),
        });
    }
    let unit = segments
        .iter()
        .rev()
        .find(|seg| seg.ends_with(SERVICE_SUFFIX))?;
    Some(SystemdService {
        scope: ServiceScope::System,
        unit: (*unit).to_string(),
    })
}

#[cfg(any(target_os = "linux", test))]
fn parse_kill_mode(raw: &str) -> Option<KillMode> {
    match raw.trim() {
        "control-group" => Some(KillMode::ControlGroup),
        "mixed" => Some(KillMode::Mixed),
        "process" => Some(KillMode::Process),
        "none" => Some(KillMode::None),
        _ => None,
    }
}

#[cfg(any(target_os = "linux", test))]
fn format_refusal(service: &SystemdService, kill_mode: KillMode) -> String {
    let scope = match service.scope {
        ServiceScope::System => "systemd service",
        ServiceScope::User => "systemd user service",
    };
    format!(
        "The CCCC daemon is the main process of {scope} \"{}\" with KillMode={}. \
         Stopping it could end the agents and Group terminals you asked to keep, so nothing was stopped. \
         For updates, see how to use \"cccc update\" with CCCC Web running: \
         https://chesterra.github.io/cccc/guide/operations#systemd-keep-agents",
        service.unit,
        kill_mode.as_str()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_cgroup(uid: u32, tail: &str) -> String {
        format!(
            "0::/user.slice/user-{uid}.slice/{USER_MANAGER_PREFIX}{uid}{SERVICE_SUFFIX}/{tail}\n"
        )
    }

    #[test]
    fn parses_cgroup_v2_system_and_user_services() {
        assert_eq!(
            parse_cgroup_service("0::/system.slice/cccc.service\n"),
            Some(SystemdService {
                scope: ServiceScope::System,
                unit: "cccc.service".into(),
            })
        );
        let user_service = user_cgroup(1000, "app.slice/cccc.service");
        assert_eq!(
            parse_cgroup_service(&user_service),
            Some(SystemdService {
                scope: ServiceScope::User,
                unit: "cccc.service".into(),
            })
        );
        assert_eq!(
            parse_cgroup_service("0::/system.slice/custom.slice/cccc-daemon.service\n"),
            Some(SystemdService {
                scope: ServiceScope::System,
                unit: "cccc-daemon.service".into(),
            })
        );
    }

    #[test]
    fn ignores_non_service_scopes_and_bare_user_manager() {
        assert_eq!(
            parse_cgroup_service("0::/user.slice/user-1000.slice/session-2.scope\n"),
            None
        );
        let bare_user_mgr = user_cgroup(1000, "init.scope");
        assert_eq!(parse_cgroup_service(&bare_user_mgr), None);
        assert_eq!(parse_cgroup_service("0::/\n"), None);
    }

    #[test]
    fn parses_cgroup_v1_name_systemd() {
        let v1 =
            "12:memory:/system.slice/cccc.service\n1:name=systemd:/system.slice/cccc.service\n";
        assert_eq!(
            parse_cgroup_service(v1),
            Some(SystemdService {
                scope: ServiceScope::System,
                unit: "cccc.service".into(),
            })
        );
    }

    #[test]
    fn only_the_main_process_of_a_service_is_refused() {
        let unit = "KillMode=mixed\nMainPID=41\n";
        assert_eq!(main_process_kill_mode(unit, 41), Some(KillMode::Mixed));
        assert_eq!(main_process_kill_mode(unit, 42), None);
        assert_eq!(main_process_kill_mode("KillMode=mixed\n", 41), None);
        assert_eq!(main_process_kill_mode("MainPID=41\n", 41), None);
    }

    #[test]
    fn keeps_running_units_and_distinguishes_the_initial_signal_from_the_final_one() {
        for mode in ["mixed", "control-group"] {
            let unit = format!("MainPID=41\nKillMode={mode}\n");
            for property in ["ExitType=cgroup", "RemainAfterExit=yes"] {
                assert_eq!(
                    main_process_kill_mode(&format!("{unit}{property}\n"), 41),
                    None
                );
            }
            let defaults = format!("{unit}ExitType=main\nRemainAfterExit=no\nSendSIGKILL=yes\n");
            assert_eq!(main_process_kill_mode(&defaults, 41), parse_kill_mode(mode));
            // Older systemd versions do not expose ExitType.
            let no_final_signal = format!("{unit}RemainAfterExit=no\nSendSIGKILL=no\n");
            assert_eq!(
                main_process_kill_mode(&no_final_signal, 41),
                (mode == "control-group").then_some(KillMode::ControlGroup)
            );
        }
    }

    #[test]
    fn classifies_kill_mode_values_and_formats_refusal() {
        assert_eq!(
            parse_kill_mode("control-group\n"),
            Some(KillMode::ControlGroup)
        );
        assert_eq!(parse_kill_mode("mixed\n"), Some(KillMode::Mixed));
        assert_eq!(parse_kill_mode("process\n"), Some(KillMode::Process));
        assert_eq!(parse_kill_mode("none\n"), Some(KillMode::None));
        assert_eq!(parse_kill_mode(""), None);
        assert_eq!(parse_kill_mode("unknown\n"), None);

        assert!(KillMode::ControlGroup.kills_kept_agents());
        assert!(KillMode::Mixed.kills_kept_agents());
        assert!(!KillMode::Process.kills_kept_agents());
        assert!(!KillMode::None.kills_kept_agents());

        let msg = format_refusal(
            &SystemdService {
                scope: ServiceScope::User,
                unit: "cccc.service".into(),
            },
            KillMode::Mixed,
        );
        assert_eq!(
            msg,
            "The CCCC daemon is the main process of systemd user service \"cccc.service\" with KillMode=mixed. \
             Stopping it could end the agents and Group terminals you asked to keep, so nothing was stopped. \
             For updates, see how to use \"cccc update\" with CCCC Web running: \
             https://chesterra.github.io/cccc/guide/operations#systemd-keep-agents"
        );
    }
}
