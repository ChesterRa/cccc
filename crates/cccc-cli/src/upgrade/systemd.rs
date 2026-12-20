use std::fs;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

const SYSTEMCTL_TIMEOUT: Duration = Duration::from_secs(15);
const DETACHED_UNIT_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const SYSTEMCTL_OUTPUT_LIMIT: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemdUnitInfo {
    pub unit: String,
    pub active_state: String,
    pub main_pid: u32,
    pub n_restarts: u32,
    pub restart_policy: String,
    pub kill_mode: String,
    pub control_group: String,
    #[serde(default)]
    pub user: String,
}

impl SystemdUnitInfo {
    #[must_use]
    pub fn is_restart_always_control_group(&self) -> bool {
        self.restart_policy == "always" && self.kill_mode == "control-group"
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemdJob {
    pub id: String,
    pub unit: String,
    pub job_type: String,
    pub state: String,
}

/// A transient service unit that runs one detached command outside the
/// caller's cgroup (used when the upgrade caller lives inside the daemon's
/// own unit cgroup and would be killed by `KillMode=control-group`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetachedUnitSpec {
    pub name: String,
    pub user_manager: bool,
    pub run_as_user: Option<String>,
    pub env: Vec<(String, String)>,
    pub argv: Vec<String>,
}

/// Systemd inspection and recovery interface for native upgrades.
///
/// Intentionally does NOT expose a `stop_unit` method: preserved agents may
/// still be inside the unit cgroup after a keep-agents shutdown, so a
/// `systemctl stop` under `KillMode=control-group` would kill them.
pub trait SystemdControl: Send + Sync {
    fn detect_unit(&self, daemon_pid: u32) -> Option<String>;
    fn inspect_unit(&self, unit: &str) -> Result<SystemdUnitInfo>;
    fn caller_in_unit(&self, unit: &str) -> bool;
    fn list_jobs(&self) -> Result<Vec<SystemdJob>>;
    fn cancel_job(&self, job_id: &str) -> Result<()>;
    fn start_unit(&self, unit: &str) -> Result<()>;
    fn run_detached_unit(&self, spec: &DetachedUnitSpec) -> Result<()>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemctlClient;

impl SystemctlClient {
    fn run_systemctl(args: &[&str]) -> Result<String> {
        let mut command = cccc_runtime::background_command("systemctl");
        command.args(args);
        let output = cccc_runtime::capture_command_blocking(
            &mut command,
            None,
            SYSTEMCTL_TIMEOUT,
            SYSTEMCTL_OUTPUT_LIMIT,
        )
        .with_context(|| format!("failed to execute `systemctl {}`", args.join(" ")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!(
                "`systemctl {}` failed (status {}): {}",
                args.join(" "),
                output.status,
                stderr.trim()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

impl SystemdControl for SystemctlClient {
    fn detect_unit(&self, daemon_pid: u32) -> Option<String> {
        let content = fs::read_to_string(format!("/proc/{daemon_pid}/cgroup")).ok()?;
        parse_service_unit_from_cgroup(&content)
    }

    fn inspect_unit(&self, unit: &str) -> Result<SystemdUnitInfo> {
        let stdout = Self::run_systemctl(&[
            "show",
            unit,
            "--no-pager",
            "--property=ActiveState,MainPID,NRestarts,Restart,KillMode,ControlGroup,User",
        ])?;
        Ok(parse_unit_properties(unit, &stdout))
    }

    fn caller_in_unit(&self, unit: &str) -> bool {
        let Ok(content) = fs::read_to_string("/proc/self/cgroup") else {
            return false;
        };
        cgroup_contains_unit(&content, unit)
    }

    fn list_jobs(&self) -> Result<Vec<SystemdJob>> {
        let stdout = Self::run_systemctl(&["list-jobs", "--no-legend", "--plain"])?;
        Ok(parse_list_jobs(&stdout))
    }

    fn cancel_job(&self, job_id: &str) -> Result<()> {
        let _ = Self::run_systemctl(&["cancel", job_id])?;
        Ok(())
    }

    fn start_unit(&self, unit: &str) -> Result<()> {
        let _ = Self::run_systemctl(&["start", unit])?;
        Ok(())
    }

    fn run_detached_unit(&self, spec: &DetachedUnitSpec) -> Result<()> {
        let manager = if spec.user_manager {
            "--user"
        } else {
            "--system"
        };
        let mut args: Vec<String> = vec![
            "run".to_owned(),
            manager.to_owned(),
            "--wait".to_owned(),
            "--collect".to_owned(),
            "--quiet".to_owned(),
            format!("--unit={}", spec.name),
            "--property=RuntimeMaxSec=20min".to_owned(),
        ];
        if let Some(user) = &spec.run_as_user {
            args.push(format!("--property=User={user}"));
        }
        for (key, value) in &spec.env {
            args.push(format!("--setenv={key}={value}"));
        }
        args.extend(spec.argv.iter().cloned());
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut command = cccc_runtime::background_command("systemd-run");
        command.args(&arg_refs);
        let output = cccc_runtime::capture_command_blocking(
            &mut command,
            None,
            DETACHED_UNIT_TIMEOUT,
            SYSTEMCTL_OUTPUT_LIMIT,
        )
        .with_context(|| format!("failed to execute `systemd-run {}`", args.join(" ")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!(
                "`systemd-run {}` failed (status {}): {}",
                args.join(" "),
                output.status,
                stderr.trim()
            );
        }
        Ok(())
    }
}

/// Systemd surface for hosts without systemd (or test fixtures that must not
/// touch the host's real units): no unit is ever detected, so every code path
/// degrades to the direct-daemon behaviour.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopSystemd;

impl SystemdControl for NoopSystemd {
    fn detect_unit(&self, _daemon_pid: u32) -> Option<String> {
        None
    }

    fn inspect_unit(&self, _unit: &str) -> Result<SystemdUnitInfo> {
        bail!("systemd is not in use on this host")
    }

    fn caller_in_unit(&self, _unit: &str) -> bool {
        false
    }

    fn list_jobs(&self) -> Result<Vec<SystemdJob>> {
        Ok(Vec::new())
    }

    fn cancel_job(&self, _job_id: &str) -> Result<()> {
        Ok(())
    }

    fn start_unit(&self, _unit: &str) -> Result<()> {
        bail!("systemd is not in use on this host")
    }

    fn run_detached_unit(&self, _spec: &DetachedUnitSpec) -> Result<()> {
        bail!("systemd is not in use on this host")
    }
}

/// Cancels queued `stop`/`restart`-family jobs targeting `unit`.
/// Only jobs still `waiting` are cancelled: a job already `running` belongs
/// to an operation in flight (possibly an operator's) and is left alone —
/// post-swap health checks still cover a lost race. Returns cancelled IDs.
pub fn cancel_queued_stop_or_restart_jobs(systemd: &dyn SystemdControl, unit: &str) -> Vec<String> {
    let Ok(jobs) = systemd.list_jobs() else {
        return Vec::new();
    };
    let mut cancelled = Vec::new();
    for job in jobs {
        if job.unit == unit
            && job.state != "running"
            && matches!(
                job.job_type.as_str(),
                "stop" | "restart" | "reload-or-restart" | "try-restart"
            )
            && systemd.cancel_job(&job.id).is_ok()
        {
            cancelled.push(job.id);
        }
    }
    cancelled
}

/// Extracts the first `*.service` unit name from Linux `/proc/<pid>/cgroup` text.
#[must_use]
pub fn parse_service_unit_from_cgroup(cgroup_content: &str) -> Option<String> {
    for line in cgroup_content.lines() {
        let Some(path) = line.rsplit(':').next() else {
            continue;
        };
        for segment in path.split('/').rev() {
            if segment.ends_with(".service") && !segment.is_empty() {
                return Some(segment.to_owned());
            }
        }
    }
    None
}

/// Checks whether a `/proc/<pid>/cgroup` document contains `/<unit>` as a
/// cgroup path segment.
#[must_use]
pub fn cgroup_contains_unit(cgroup_content: &str, unit: &str) -> bool {
    if unit.is_empty() {
        return false;
    }
    for line in cgroup_content.lines() {
        let Some(path) = line.rsplit(':').next() else {
            continue;
        };
        if path.split('/').any(|segment| segment == unit) {
            return true;
        }
    }
    false
}

#[must_use]
pub fn parse_unit_properties(unit: &str, stdout: &str) -> SystemdUnitInfo {
    let mut info = SystemdUnitInfo {
        unit: unit.to_owned(),
        active_state: String::new(),
        main_pid: 0,
        n_restarts: 0,
        restart_policy: String::new(),
        kill_mode: String::new(),
        control_group: String::new(),
        user: String::new(),
    };
    for line in stdout.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "ActiveState" => info.active_state = value.trim().to_owned(),
            "MainPID" => info.main_pid = value.trim().parse().unwrap_or(0),
            "NRestarts" => info.n_restarts = value.trim().parse().unwrap_or(0),
            "Restart" => info.restart_policy = value.trim().to_owned(),
            "KillMode" => info.kill_mode = value.trim().to_owned(),
            "ControlGroup" => info.control_group = value.trim().to_owned(),
            "User" => info.user = value.trim().to_owned(),
            _ => {}
        }
    }
    info
}

#[must_use]
pub fn parse_list_jobs(stdout: &str) -> Vec<SystemdJob> {
    let mut jobs = Vec::new();
    for line in stdout.lines() {
        let mut parts = line.split_whitespace();
        let (Some(id), Some(unit), Some(job_type), Some(state)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        jobs.push(SystemdJob {
            id: id.to_owned(),
            unit: unit.to_owned(),
            job_type: job_type.to_owned(),
            state: state.to_owned(),
        });
    }
    jobs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_service_unit_and_caller_membership_from_cgroup() {
        let cgroup = "0::/system.slice/cccc-daemon.service\n";
        assert_eq!(
            parse_service_unit_from_cgroup(cgroup).as_deref(),
            Some("cccc-daemon.service")
        );
        assert!(cgroup_contains_unit(cgroup, "cccc-daemon.service"));
        assert!(!cgroup_contains_unit(cgroup, "other.service"));

        let nested =
            "0::/user.slice/user-1000.slice/user\u{40}1000.service/app.slice/cccc.service/agent\n";
        assert_eq!(
            parse_service_unit_from_cgroup(nested).as_deref(),
            Some("cccc.service")
        );
        assert!(cgroup_contains_unit(nested, "cccc.service"));
    }

    #[test]
    fn parses_unit_properties_and_list_jobs() {
        let props = "\
ActiveState=active
MainPID=4242
NRestarts=0
Restart=always
KillMode=control-group
ControlGroup=/system.slice/cccc.service
User=cccc
";
        let info = parse_unit_properties("cccc.service", props);
        assert_eq!(info.active_state, "active");
        assert_eq!(info.main_pid, 4242);
        assert_eq!(info.n_restarts, 0);
        assert!(info.is_restart_always_control_group());
        assert_eq!(info.user, "cccc");

        let jobs_out = "\
101 cccc.service stop waiting
102 cccc.service restart running
103 other.service stop waiting
";
        let jobs = parse_list_jobs(jobs_out);
        assert_eq!(jobs.len(), 3);
        assert_eq!(jobs[0].id, "101");
        assert_eq!(jobs[0].job_type, "stop");
        assert_eq!(jobs[1].id, "102");
        assert_eq!(jobs[1].job_type, "restart");
    }
}
