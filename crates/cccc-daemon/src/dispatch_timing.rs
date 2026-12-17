//! Measure permit acquisition separately from time spent holding the permit.
//! The latter includes the handoff to a blocking worker, before the handler runs.

use crate::dispatch_concurrency::DispatchPermit;
use cccc_contracts::DaemonRequest;
use std::time::{Duration, Instant};

const SLOW: Duration = Duration::from_secs(1);

pub(crate) enum Work<'a> {
    Request(&'a DaemonRequest),
    Maintenance(&'static str, &'a str),
}

pub(crate) struct TimedPermit {
    permit: DispatchPermit,
    started: Instant,
    acquired: Instant,
}

impl DispatchPermit {
    pub(crate) fn timed(self, started: Instant) -> TimedPermit {
        TimedPermit {
            permit: self,
            started,
            acquired: Instant::now(),
        }
    }
}

impl TimedPermit {
    pub(crate) fn run<T>(self, work: Work<'_>, handler: impl FnOnce() -> T) -> T {
        let entered = Instant::now();
        let result = handler();
        let finished = Instant::now();
        let permit = match &self.permit {
            DispatchPermit::GroupRead { .. } => "group_read",
            DispatchPermit::GroupWrite { .. } => "group_write",
            DispatchPermit::PairWrite { .. } => "pair_write",
            DispatchPermit::GlobalRead { .. } => "global_read",
            DispatchPermit::GlobalWrite { .. } => "global_write",
            DispatchPermit::RemoteAccess { .. } => "remote_access",
            DispatchPermit::ResourceOwned => "resource_owned",
        };
        drop(self.permit);
        if finished.duration_since(self.started) >= SLOW {
            report(
                work,
                permit,
                self.acquired.duration_since(self.started),
                entered.duration_since(self.acquired),
                finished.duration_since(entered),
            );
        }
        result
    }
}

fn report(work: Work<'_>, permit: &str, wait: Duration, worker: Duration, handler: Duration) {
    // Do not copy arbitrary operation strings or request arguments into logs.
    let (op, group) = match work {
        Work::Request(request) => {
            let op = if crate::dispatch::resolve_operation(request).is_some() {
                request.op.as_str()
            } else {
                "unknown"
            };
            (
                op,
                request
                    .args
                    .get("group_id")
                    .and_then(|id| id.as_str())
                    .unwrap_or_default(),
            )
        }
        Work::Maintenance(op, group) => (op, group),
    };
    let group_id = if group.starts_with("g_")
        && group.len() <= 64
        && group
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        group
    } else {
        ""
    };
    let ms = |time: Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
    tracing::warn!(
        target: "cccc_daemon::slow_dispatch",
        diagnostic_action = "slow_dispatch", op, group_id, permit,
        permit_wait_ms = ms(wait), worker_wait_ms = ms(worker), handler_ms = ms(handler),
        "slow daemon dispatch"
    );
}
