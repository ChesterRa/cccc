use cccc_core::HomeLayout;
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShutdownMode {
    Stop,
    PreserveAgents,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentIdentity {
    pub group_id: String,
    pub actor_id: String,
    pub actor_created_at: String,
    pub generation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_id: Option<String>,
}

/// A Group terminal's shell as a session owner holds it: its Group, the shell's
/// generation and the owner. It carries no environment value or terminal content.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GroupTerminalIdentity {
    pub group_id: String,
    pub generation: String,
    pub owner_id: String,
}

/// The Group terminals the live session owners hold, as a check found them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupTerminalObservations {
    pub running: Vec<GroupTerminalIdentity>,
    pub unconfirmed: Vec<GroupTerminalIdentity>,
}

/// The receipt this build writes. Version 2 adds the Group terminal lists: with Group
/// terminals held by session owners, empty agent lists no longer mean that nothing the
/// daemon ran is left, so a reader that knows only version 1 must not read this one.
pub const SHUTDOWN_REPORT_VERSION: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShutdownReport {
    pub v: u32,
    pub daemon_pid: u32,
    pub request_id: String,
    pub mode: ShutdownMode,
    pub confirmed_stopped: Vec<AgentIdentity>,
    pub retained: Vec<AgentIdentity>,
    pub unconfirmed: Vec<AgentIdentity>,
    // Separate top-level names, not nested agent-style lists: the installer script checks
    // `"retained":[]` and `"unconfirmed":[]` as text, which an empty agent list would satisfy.
    // A version 1 receipt has none: its daemon ended its terminals itself.
    #[serde(default)]
    pub stopped_group_terminals: Vec<GroupTerminalIdentity>,
    #[serde(default)]
    pub retained_group_terminals: Vec<GroupTerminalIdentity>,
    #[serde(default)]
    pub unconfirmed_group_terminals: Vec<GroupTerminalIdentity>,
}

impl ShutdownReport {
    /// An empty receipt of this build's version, for one exit.
    pub fn new(daemon_pid: u32, request_id: String, mode: ShutdownMode) -> Self {
        Self {
            v: SHUTDOWN_REPORT_VERSION,
            daemon_pid,
            request_id,
            mode,
            confirmed_stopped: Vec::new(),
            retained: Vec::new(),
            unconfirmed: Vec::new(),
            stopped_group_terminals: Vec::new(),
            retained_group_terminals: Vec::new(),
            unconfirmed_group_terminals: Vec::new(),
        }
    }

    /// Agents and Group terminals this exit could not confirm, together: every verdict on
    /// whether a stop finished counts both.
    pub fn unconfirmed_count(&self) -> usize {
        self.unconfirmed.len() + self.unconfirmed_group_terminals.len()
    }

    /// Whether a plain stop left a Group terminal it could not confirm stopped, or kept one.
    /// An earlier installer reads only the agent lists, so the stop command fails for this.
    pub fn plain_stop_left_group_terminals(&self) -> bool {
        self.mode == ShutdownMode::Stop
            && !(self.unconfirmed_group_terminals.is_empty()
                && self.retained_group_terminals.is_empty())
    }

    fn lists_group_terminals(&self) -> bool {
        !(self.stopped_group_terminals.is_empty()
            && self.retained_group_terminals.is_empty()
            && self.unconfirmed_group_terminals.is_empty())
    }

    /// The receipt as written: version 1 while it lists no Group terminal, which means the
    /// same in both versions and stays readable by earlier builds; version 2 otherwise.
    fn as_written(&self) -> Self {
        let mut written = self.clone();
        written.v = if self.lists_group_terminals() {
            SHUTDOWN_REPORT_VERSION
        } else {
            1
        };
        written
    }

    /// This receipt for a program that reads only version 1, when that hides nothing it must
    /// act on: the Group terminals the stop ended are left out, as such a program never shows
    /// them. `None` while a Group terminal is kept or unconfirmed.
    pub fn for_version_1_reader(&self) -> Option<Self> {
        if !(self.retained_group_terminals.is_empty()
            && self.unconfirmed_group_terminals.is_empty())
        {
            return None;
        }
        let mut report = self.clone();
        report.v = 1;
        report.stopped_group_terminals.clear();
        Some(report)
    }
}

/// Whether a program declaring these session owner contracts reads version 2 receipts: both
/// arrived with owner-held Group terminals, in contract 2. Only that declaration counts.
pub fn reads_group_terminal_receipts(owner_contracts: &[u32]) -> bool {
    owner_contracts.contains(&2)
}

/// Read only the matching daemon's final result. An absent or stale receipt
/// is not evidence that a stop or maintenance request completed.
pub fn read_shutdown_report(
    home: &HomeLayout,
    expected_daemon_pid: u32,
    request_id: Option<&str>,
) -> io::Result<Option<ShutdownReport>> {
    let Some(result) = read_receipt(home)? else {
        return Ok(None);
    };
    Ok((result.daemon_pid == expected_daemon_pid
        && request_id.is_none_or(|request| request == result.request_id))
    .then_some(result))
}

const GROUP_TERMINAL_LISTS: [&str; 3] = [
    "stopped_group_terminals",
    "retained_group_terminals",
    "unconfirmed_group_terminals",
];

/// The receipt on disk, or `None` when there is none or none this build can trust.
fn read_receipt(home: &HomeLayout) -> io::Result<Option<ShutdownReport>> {
    match cccc_core::fs::read_json(&home.daemon_dir().join("shutdown-result.json")) {
        Ok(value) => decode_shutdown_report(value),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// A stop receipt this build can trust, wherever it was stored: version 1, or version 2 with
/// all its Group terminal lists. Only version 1 predates them, so only there does a missing
/// list mean none, and a version 1 receipt that lists a Group terminal is not one. Any other
/// version, or a version 2 receipt without a list, is `None`.
pub fn decode_shutdown_report(value: serde_json::Value) -> io::Result<Option<ShutdownReport>> {
    let complete = match value.get("v").and_then(serde_json::Value::as_u64) {
        Some(1) => true,
        Some(version) if version == u64::from(SHUTDOWN_REPORT_VERSION) => GROUP_TERMINAL_LISTS
            .iter()
            .all(|list| value.get(list).is_some_and(serde_json::Value::is_array)),
        _ => false,
    };
    if !complete {
        return Ok(None);
    }
    let report: ShutdownReport = serde_json::from_value(value)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok((report.v != 1 || !report.lists_group_terminals()).then_some(report))
}

pub(crate) fn write_shutdown_report(home: &HomeLayout, report: &ShutdownReport) -> io::Result<()> {
    cccc_core::fs::write_json(
        &home.daemon_dir().join("shutdown-result.json"),
        &report.as_written(),
    )
}

/// Remove the previous exit's receipt. Call with the exclusive home lock.
pub(crate) fn clear_shutdown_report(home: &HomeLayout) -> io::Result<()> {
    match std::fs::remove_file(home.daemon_dir().join("shutdown-result.json")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Whether the last daemon exit kept its agents for a later daemon. Every
/// daemon start and offline stop removes the receipt first, so with the home
/// lock held the one left on disk belongs to the last exit.
#[cfg(unix)]
pub(super) fn last_exit_kept_agents(home: &HomeLayout) -> io::Result<bool> {
    Ok(read_receipt(home)?.is_some_and(|report| report.mode == ShutdownMode::PreserveAgents))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_previous_exit_is_not_a_receipt_for_this_request() {
        let directory = tempfile::tempdir().expect("isolated test directory");
        let home =
            HomeLayout::from_path(directory.path().to_path_buf()).expect("resolve isolated home");
        let report = ShutdownReport::new(123, "request-one".into(), ShutdownMode::PreserveAgents);
        write_shutdown_report(&home, &report).expect("write shutdown receipt");
        // It lists no Group terminal, so it is stored as version 1.
        assert_eq!(
            read_shutdown_report(&home, 123, Some("request-one")).expect("read shutdown receipt"),
            Some(report.as_written())
        );
        assert!(
            read_shutdown_report(&home, 124, None)
                .expect("read shutdown receipt")
                .is_none()
        );
        assert!(
            read_shutdown_report(&home, 123, Some("request-two"))
                .expect("read shutdown receipt")
                .is_none()
        );
    }

    #[test]
    fn a_version_1_receipt_reads_with_no_group_terminals_and_an_unknown_one_is_not_read() {
        let directory = tempfile::tempdir().expect("isolated test directory");
        let home =
            HomeLayout::from_path(directory.path().to_path_buf()).expect("resolve isolated home");
        let path = home.daemon_dir().join("shutdown-result.json");
        std::fs::create_dir_all(home.daemon_dir()).expect("daemon directory");
        let version_1 = serde_json::json!({
            "v": 1, "daemon_pid": 7, "request_id": "r", "mode": "preserve_agents",
            "confirmed_stopped": [], "retained": [], "unconfirmed": []
        });
        std::fs::write(&path, version_1.to_string()).expect("write version 1 receipt");
        let read = read_shutdown_report(&home, 7, Some("r"))
            .expect("read version 1 receipt")
            .expect("a version 1 receipt still counts");
        assert!(
            read.retained_group_terminals.is_empty() && read.unconfirmed_group_terminals.is_empty()
        );
        #[cfg(unix)]
        assert!(last_exit_kept_agents(&home).expect("read last exit"));
        // A version 1 receipt cannot list a Group terminal; one that does is not a receipt.
        let mut listing = version_1.clone();
        listing["stopped_group_terminals"] =
            serde_json::json!([{"group_id": "g", "generation": "s", "owner_id": "o"}]);
        std::fs::write(&path, listing.to_string()).expect("write v1 with a terminal");
        assert!(
            read_shutdown_report(&home, 7, Some("r"))
                .expect("read")
                .is_none()
        );
        // A version 2 receipt must carry its Group terminal lists: missing is not empty.
        let mut incomplete = version_1.clone();
        incomplete["v"] = 2.into();
        incomplete["stopped_group_terminals"] = serde_json::json!([]);
        incomplete["retained_group_terminals"] = serde_json::json!([]);
        std::fs::write(&path, incomplete.to_string()).expect("write incomplete receipt");
        assert!(
            read_shutdown_report(&home, 7, Some("r"))
                .expect("read")
                .is_none()
        );
        #[cfg(unix)]
        assert!(!last_exit_kept_agents(&home).expect("read last exit"));
        incomplete["unconfirmed_group_terminals"] = serde_json::json!([]);
        std::fs::write(&path, incomplete.to_string()).expect("write complete receipt");
        assert!(
            read_shutdown_report(&home, 7, Some("r"))
                .expect("read")
                .is_some()
        );
        let mut unknown = version_1;
        unknown["v"] = 3.into();
        std::fs::write(&path, unknown.to_string()).expect("write unknown receipt");
        assert!(
            read_shutdown_report(&home, 7, Some("r"))
                .expect("read")
                .is_none()
        );
    }

    #[test]
    fn group_terminals_are_written_under_their_own_names_and_count_in_verdicts() {
        let terminal = GroupTerminalIdentity {
            group_id: "g".into(),
            generation: "gen-1".into(),
            owner_id: "owner".into(),
        };
        let mut report = ShutdownReport::new(1, "r".into(), ShutdownMode::Stop);
        report.unconfirmed_group_terminals.push(terminal.clone());
        let text = serde_json::to_string(&report).expect("serialize receipt");
        // The installer script's text checks for empty agent lists must not pass on these.
        assert!(text.contains(r#""retained":[]"#) && text.contains(r#""unconfirmed":[]"#));
        assert!(text.contains(r#""unconfirmed_group_terminals":[{"#));
        assert!(text.contains(r#""v":2"#));
        assert_eq!(report.unconfirmed_count(), 1);
        assert!(report.plain_stop_left_group_terminals());
        report.unconfirmed_group_terminals.clear();
        report.retained_group_terminals.push(terminal);
        assert!(report.plain_stop_left_group_terminals());
        report.mode = ShutdownMode::PreserveAgents;
        assert!(!report.plain_stop_left_group_terminals());
    }

    #[test]
    fn a_receipt_without_group_terminals_is_written_as_version_1() {
        let temp = tempfile::tempdir().expect("temp dir");
        let home = HomeLayout::from_path(temp.path().to_path_buf()).expect("home");
        std::fs::create_dir_all(home.daemon_dir()).expect("daemon dir");
        let written = |report: &ShutdownReport| {
            write_shutdown_report(&home, report).expect("write receipt");
            let value: serde_json::Value =
                cccc_core::fs::read_json(&home.daemon_dir().join("shutdown-result.json"))
                    .expect("read receipt");
            (
                value["v"].clone(),
                read_shutdown_report(&home, 7, None).expect("read"),
            )
        };
        // Agents only: the same in both versions, so an earlier build can read it.
        let mut report = ShutdownReport::new(7, "r".into(), ShutdownMode::Stop);
        let (version, read) = written(&report);
        assert_eq!(version, 1);
        assert!(read.is_some());
        // Any Group terminal listed makes it version 2.
        report.stopped_group_terminals.push(GroupTerminalIdentity {
            group_id: "g".into(),
            generation: "gen-1".into(),
            owner_id: "owner".into(),
        });
        let (version, read) = written(&report);
        assert_eq!(version, 2);
        assert_eq!(read.expect("read v2").stopped_group_terminals.len(), 1);
    }

    #[test]
    fn a_version_1_reader_gets_only_what_it_can_act_on() {
        let terminal = GroupTerminalIdentity {
            group_id: "g".into(),
            generation: "gen-1".into(),
            owner_id: "owner".into(),
        };
        let mut report = ShutdownReport::new(7, "r".into(), ShutdownMode::Stop);
        report.stopped_group_terminals.push(terminal.clone());
        let earlier = report
            .for_version_1_reader()
            .expect("stopped terminals only");
        assert_eq!(earlier.v, 1);
        assert!(earlier.stopped_group_terminals.is_empty());
        // A kept or unconfirmed terminal is never hidden from it.
        report.unconfirmed_group_terminals.push(terminal.clone());
        assert!(report.for_version_1_reader().is_none());
        report.unconfirmed_group_terminals.clear();
        report.retained_group_terminals.push(terminal);
        assert!(report.for_version_1_reader().is_none());
        assert!(reads_group_terminal_receipts(&[1, 2]));
        assert!(!reads_group_terminal_receipts(&[1]));
        assert!(!reads_group_terminal_receipts(&[]));
    }
}
