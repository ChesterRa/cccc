use std::fmt::Write as _;
use std::io::Write as _;

use anyhow::Result;
use cccc_core::HomeLayout;
use cccc_core::settings::AutoUpgradeSettings;
use cccc_core::upgrade::{DEFAULT_UPGRADE_REPO, UpgradePaths};

use crate::args::UpgradeArgs;
use crate::upgrade::engine::{
    LiveDaemonOps, UpgradeEngine, UpgradeMode, UpgradeOutcome, UpgradeRequest,
};
use crate::upgrade::release::HttpReleaseFetcher;
use crate::upgrade::systemd::SystemctlClient;

pub const ENV_UPGRADE_API_BASE_URL: &str = "CCCC_UPGRADE_API_BASE_URL";
pub const ENV_UPGRADE_NO_SYSTEMD: &str = "CCCC_UPGRADE_NO_SYSTEMD";

#[must_use]
pub fn resolve_mode(args: &UpgradeArgs) -> UpgradeMode {
    if args.apply {
        UpgradeMode::Apply
    } else if args.dry_run {
        UpgradeMode::DryRun
    } else {
        UpgradeMode::Check
    }
}

#[must_use]
pub fn build_request(args: &UpgradeArgs, settings: &AutoUpgradeSettings) -> UpgradeRequest {
    let repo = args
        .repo
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            let configured = settings.repo.trim();
            (!configured.is_empty()).then_some(configured)
        })
        .unwrap_or(DEFAULT_UPGRADE_REPO)
        .to_owned();

    let channel = {
        let configured = settings.channel.trim();
        if configured.is_empty() {
            "stable".to_owned()
        } else {
            configured.to_owned()
        }
    };

    let requested_tag = args
        .version
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            settings
                .pin_tag
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
        })
        .map(str::to_owned);

    UpgradeRequest {
        mode: resolve_mode(args),
        repo,
        channel,
        requested_tag,
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        force_same_version: false,
    }
}

pub fn build_http_fetcher() -> Result<HttpReleaseFetcher> {
    if let Ok(base_url) = std::env::var(ENV_UPGRADE_API_BASE_URL) {
        let trimmed = base_url.trim();
        if !trimmed.is_empty() {
            return HttpReleaseFetcher::with_api_base(trimmed);
        }
    }
    HttpReleaseFetcher::new()
}

#[must_use]
pub fn format_human_outcome(outcome: &UpgradeOutcome) -> String {
    let mut out = String::new();
    let _ = writeln!(
        &mut out,
        "Status: {} (mode: {}, exit: {})",
        outcome.status, outcome.mode, outcome.exit_code
    );
    let _ = writeln!(&mut out, "Current version: {}", outcome.from_version);
    if let Some(target) = &outcome.target_version {
        let _ = writeln!(&mut out, "Target version: {target}");
    }
    if let Some(asset) = &outcome.asset_name {
        let _ = writeln!(&mut out, "Asset: {asset}");
    }
    if let Some(sha) = &outcome.asset_sha256 {
        let _ = writeln!(&mut out, "SHA-256: {sha}");
    }
    match (outcome.pre_pid, outcome.post_pid) {
        (Some(pre), Some(post)) if pre != post => {
            let _ = writeln!(&mut out, "Daemon PID: {pre} -> {post}");
        }
        (Some(pre), _) => {
            let _ = writeln!(&mut out, "Daemon PID: {pre}");
        }
        (None, Some(post)) => {
            let _ = writeln!(&mut out, "Daemon PID: {post}");
        }
        (None, None) => {}
    }
    if let Some(unit) = &outcome.systemd_unit {
        let _ = writeln!(&mut out, "Systemd unit: {unit}");
    }
    if !outcome.preserved_agents.is_empty() {
        let _ = writeln!(
            &mut out,
            "Preserved agents ({}): {}",
            outcome.preserved_agents.len(),
            outcome.preserved_agents.join(", ")
        );
    }
    if !outcome.cancelled_jobs.is_empty() {
        let _ = writeln!(
            &mut out,
            "Cancelled systemd jobs: {}",
            outcome.cancelled_jobs.join(", ")
        );
    }
    let _ = writeln!(&mut out, "Reason: {}", outcome.message);

    if outcome.mode == "dry_run" && outcome.status == "dry_run" {
        let _ = writeln!(&mut out, "Planned apply steps:");
        let _ = writeln!(
            &mut out,
            "  1. Back up current binary with fsync and SHA-256 readback"
        );
        let _ = writeln!(
            &mut out,
            "  2. Stop daemon via keep-agents (preserving running agents)"
        );
        let _ = writeln!(
            &mut out,
            "  3. Atomically swap verified binary in place with fsync"
        );
        let _ = writeln!(
            &mut out,
            "  4. Restart daemon only (never invoking systemctl stop)"
        );
        let _ = writeln!(
            &mut out,
            "  5. Verify post-swap health and automatically roll back on failure"
        );
    }

    if outcome.status == "held" {
        let _ = writeln!(
            &mut out,
            "Hold active: inspect $CCCC_HOME/upgrade/ (hold, recovery-hold.json, rollback-latch.json) before retrying."
        );
    } else if outcome.status == "rolled_back" {
        let _ = writeln!(
            &mut out,
            "Rollback latch set: inspect $CCCC_HOME/upgrade/last.json and rollback-latch.json before retrying."
        );
    }

    out.trim_end().to_owned()
}

pub async fn run(home: &HomeLayout, args: UpgradeArgs) -> Result<i32> {
    let settings = cccc_core::settings::load(home)?;
    let req = build_request(&args, &settings.auto_upgrade);
    let json_output = args.json;
    let paths = UpgradePaths::from_home(home);
    let home_owned = home.clone();
    let handle = tokio::runtime::Handle::current();

    let outcome = tokio::task::spawn_blocking(move || -> Result<UpgradeOutcome> {
        let fetcher = build_http_fetcher()?;
        let daemon = LiveDaemonOps::new(home_owned, handle);
        let systemctl = SystemctlClient;
        let noop = crate::upgrade::systemd::NoopSystemd;
        let no_systemd = std::env::var(ENV_UPGRADE_NO_SYSTEMD)
            .map(|value| matches!(value.trim(), "1" | "true" | "yes"))
            .unwrap_or(false);
        let systemd: &dyn crate::upgrade::systemd::SystemdControl =
            if no_systemd { &noop } else { &systemctl };
        let engine = UpgradeEngine::new(paths, &fetcher, &daemon, systemd);
        Ok(engine.run(&req))
    })
    .await??;

    // When invoked as a detached transient unit (updater inside the daemon's
    // own cgroup), record the outcome where the parent process expects it.
    if let Ok(path) = std::env::var("CCCC_UPGRADE_OUTCOME_FILE") {
        let trimmed = path.trim();
        if !trimmed.is_empty()
            && let Ok(text) = serde_json::to_string(&outcome)
        {
            let _ = std::fs::write(trimmed, text);
        }
    }

    if json_output {
        println!("{}", serde_json::to_string_pretty(&outcome)?);
    } else {
        println!("{}", format_human_outcome(&outcome));
    }
    let _ = std::io::stdout().flush();
    Ok(outcome.exit_code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upgrade::engine::{EXIT_DEFERRED_OR_HELD, EXIT_OK, EXIT_ROLLED_BACK};

    fn empty_args() -> UpgradeArgs {
        UpgradeArgs {
            check: false,
            apply: false,
            dry_run: false,
            json: false,
            version: None,
            repo: None,
        }
    }

    #[test]
    fn resolve_mode_defaults_to_safe_check() {
        assert_eq!(resolve_mode(&empty_args()), UpgradeMode::Check);

        let mut check_args = empty_args();
        check_args.check = true;
        assert_eq!(resolve_mode(&check_args), UpgradeMode::Check);

        let mut dry_args = empty_args();
        dry_args.dry_run = true;
        assert_eq!(resolve_mode(&dry_args), UpgradeMode::DryRun);

        let mut apply_args = empty_args();
        apply_args.apply = true;
        assert_eq!(resolve_mode(&apply_args), UpgradeMode::Apply);
    }

    #[test]
    fn build_request_prefers_cli_overrides_over_settings() {
        let settings = AutoUpgradeSettings {
            enabled: true,
            channel: "rc".to_owned(),
            pin_tag: Some("v0.4.78".to_owned()),
            repo: "example/configured".to_owned(),
            ..AutoUpgradeSettings::default()
        };

        let req_default = build_request(&empty_args(), &settings);
        assert_eq!(req_default.mode, UpgradeMode::Check);
        assert_eq!(req_default.repo, "example/configured");
        assert_eq!(req_default.channel, "rc");
        assert_eq!(req_default.requested_tag.as_deref(), Some("v0.4.78"));

        let mut args = empty_args();
        args.apply = true;
        args.version = Some("v0.4.79".to_owned());
        args.repo = Some("other/repo".to_owned());
        let req_override = build_request(&args, &settings);
        assert_eq!(req_override.mode, UpgradeMode::Apply);
        assert_eq!(req_override.repo, "other/repo");
        assert_eq!(req_override.requested_tag.as_deref(), Some("v0.4.79"));
    }

    #[test]
    fn human_formatter_includes_planned_steps_and_hold_or_rollback_hints() {
        let dry_outcome = UpgradeOutcome {
            exit_code: EXIT_OK,
            attempt_id: "att-1".to_owned(),
            mode: "dry_run".to_owned(),
            status: "dry_run".to_owned(),
            from_version: "0.4.78".to_owned(),
            target_version: Some("0.4.79".to_owned()),
            asset_name: Some("cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz".to_owned()),
            asset_sha256: Some("abc123".to_owned()),
            pre_pid: Some(1234),
            post_pid: None,
            preserved_agents: vec!["g_1/peer".to_owned()],
            systemd_unit: Some("cccc.service".to_owned()),
            cancelled_jobs: Vec::new(),
            message: "dry-run verified 0.4.79".to_owned(),
        };
        let dry_text = format_human_outcome(&dry_outcome);
        assert!(dry_text.contains("Planned apply steps:"));
        assert!(dry_text.contains("Target version: 0.4.79"));
        assert!(dry_text.contains("Systemd unit: cccc.service"));
        assert!(dry_text.contains("Preserved agents (1): g_1/peer"));

        let held_outcome = UpgradeOutcome {
            exit_code: EXIT_DEFERRED_OR_HELD,
            status: "held".to_owned(),
            mode: "apply".to_owned(),
            message: "operator hold active".to_owned(),
            ..dry_outcome.clone()
        };
        assert!(format_human_outcome(&held_outcome).contains("Hold active:"));

        let rolled_back_outcome = UpgradeOutcome {
            exit_code: EXIT_ROLLED_BACK,
            status: "rolled_back".to_owned(),
            mode: "apply".to_owned(),
            post_pid: Some(5678),
            cancelled_jobs: vec!["42".to_owned()],
            message: "rolled back after health failure".to_owned(),
            ..dry_outcome
        };
        let rb_text = format_human_outcome(&rolled_back_outcome);
        assert!(rb_text.contains("Rollback latch set:"));
        assert!(rb_text.contains("Daemon PID: 1234 -> 5678"));
        assert!(rb_text.contains("Cancelled systemd jobs: 42"));
    }
}
