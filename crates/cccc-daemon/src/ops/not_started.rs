//! Evidence that one member's own process certainly never came up. It is set
//! only where the failure is raised, so a Group start can leave that member out
//! and keep the others. An error without it says nothing about the process, and
//! no error code, `io::ErrorKind` or message text may stand in for it.
use super::codex_voice_analyst::ProgramProblem;
use crate::dispatch::OpError;
use crate::session_owner::runtime as cccc_runtime;
use ::cccc_runtime::CommandError;
use cccc_contracts::{FailedActor, NotStarted};
use std::io;

#[derive(Debug)]
struct Evidence {
    reason: NotStarted,
    message: String,
}

impl std::fmt::Display for Evidence {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Evidence {}

/// An error that keeps this evidence with its message and kind.
pub(crate) fn error(reason: NotStarted, kind: io::ErrorKind, message: String) -> io::Error {
    io::Error::new(kind, Evidence { reason, message })
}

pub(crate) fn from_io(error: &io::Error) -> Option<NotStarted> {
    let cause = error.get_ref()?;
    if let Some(evidence) = cause.downcast_ref::<Evidence>() {
        return Some(evidence.reason);
    }
    // Keep the typed version pair intact for Chet, including across its owner.
    if let Some(ProgramProblem::ClaudeOutdated { .. }) = cause.downcast_ref::<ProgramProblem>() {
        return Some(NotStarted::Outdated);
    }
    cccc_runtime::not_started(error)
}

/// Only for the --version check before a managed launch. The check itself
/// can run (and even time out) without starting the member.
pub(crate) fn version_probe(failure: io::Error) -> io::Error {
    if from_io(&failure).is_some() {
        failure
    } else {
        error(NotStarted::Process, failure.kind(), failure.to_string())
    }
}

/// For the terminal that is itself the member.
pub(crate) fn from_runtime(error: &cccc_runtime::RuntimeError) -> Option<NotStarted> {
    match error {
        cccc_runtime::RuntimeError::Io(error) => {
            let uncreated = error
                .get_ref()
                .is_some_and(|cause| cause.is::<::cccc_runtime::ProcessNotStarted>());
            from_io(error).or(uncreated.then_some(NotStarted::Process))
        }
        _ => None,
    }
}

/// Where a launch creates the member's first process, and only there: a helper
/// that never started says nothing about a member process already running.
/// `found` is whether the program exists, and `explain` turns the system's
/// error into the one to report.
pub(crate) fn first_process(
    error: CommandError,
    found: bool,
    explain: impl FnOnce(io::Error) -> io::Error,
) -> io::Error {
    let uncreated = error.program_not_started();
    let explained = explain(error.into_io_error());
    if !uncreated {
        return explained;
    }
    let reason = if found {
        NotStarted::Process
    } else {
        NotStarted::Command
    };
    self::error(reason, explained.kind(), explained.to_string())
}

/// Nobody in the Group started or was running before.
pub(crate) fn nobody_started(failed: &[FailedActor]) -> OpError {
    let mut error = OpError::new("actors_not_started", FailedActor::describe(failed));
    error
        .details
        .insert("failed_actors".into(), serde_json::json!(failed));
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_error_proves_nothing_whatever_its_kind_or_words() {
        for error in [
            io::Error::from(io::ErrorKind::NotFound),
            io::Error::other("its command was not found"),
        ] {
            assert_eq!(from_io(&error), None);
        }
        let error = super::error(
            NotStarted::Command,
            io::ErrorKind::NotFound,
            "no codex".into(),
        );
        assert_eq!(from_io(&error), Some(NotStarted::Command));
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(error.to_string(), "no codex");
    }

    #[test]
    fn a_timeout_is_evidence_only_at_the_version_probe() {
        let timeout = io::Error::new(io::ErrorKind::TimedOut, "version query timed out");
        assert_eq!(from_io(&timeout), None);
        let refusal = version_probe(timeout);
        assert_eq!(from_io(&refusal), Some(NotStarted::Process));
        assert_eq!(refusal.kind(), io::ErrorKind::TimedOut);
        assert_eq!(refusal.to_string(), "version query timed out");
    }

    #[test]
    fn only_the_program_the_system_refused_counts() {
        let refused = || {
            let mut command = ::cccc_runtime::background_command("/nonexistent/cli");
            ::cccc_runtime::OwnedProcessTree::spawn_with_start_evidence(&mut command)
                .expect_err("nothing to run")
        };
        // The same failure of a helper beside a running member.
        assert_eq!(from_io(&refused().into_io_error()), None);
        for (found, reason) in [(true, NotStarted::Process), (false, NotStarted::Command)] {
            let error = first_process(refused(), found, |error| {
                io::Error::new(error.kind(), "Install the CLI")
            });
            assert_eq!(from_io(&error), Some(reason));
            assert_eq!(error.kind(), io::ErrorKind::NotFound);
            assert_eq!(error.to_string(), "Install the CLI");
        }
        let lost = CommandError::Started(io::ErrorKind::NotFound.into());
        assert_eq!(from_io(&first_process(lost, false, |error| error)), None);
    }
}
