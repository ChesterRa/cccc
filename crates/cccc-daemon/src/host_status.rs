use std::path::PathBuf;
use std::time::{Duration, Instant};

use cccc_contracts::DaemonRequest;
use cccc_contracts::host_status::{HostCpu, HostStatus};
use cccc_core::HomeLayout;
use cccc_host_stats::{CpuReading, PLATFORM, read_cpu, read_disk, read_resources};
use tokio::sync::Mutex;

use crate::dispatch::{OpError, OpResult, object};

const CPU_WINDOW: Duration = Duration::from_millis(250);
const MAX_BASELINE_AGE: Duration = Duration::from_secs(30);
const CACHE_LIFETIME: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct HostStatusSampler {
    snapshot: Mutex<Option<CachedSnapshot>>,
}

struct CachedSnapshot {
    data_root: PathBuf,
    completed: Instant,
    cpu: CpuObservation,
    status: HostStatus,
}

#[derive(Clone, Copy)]
struct CpuObservation {
    read_at: Instant,
    counters: CpuReading,
}

impl HostStatusSampler {
    pub(crate) async fn get(&self, home: &HomeLayout, request: &DaemonRequest) -> OpResult {
        if !request.args.is_empty() {
            return Err(OpError::new(
                "invalid_args",
                "host_status takes no arguments",
            ));
        }
        // Only readers of this snapshot wait on its sample window.
        let mut snapshot = self.snapshot.lock().await;
        let previous = snapshot
            .as_ref()
            .filter(|current| current.data_root.as_path() == home.root());
        if let Some(current) = previous
            && current.completed.elapsed() < CACHE_LIFETIME
        {
            return object(&current.status);
        }
        let baseline = previous
            .map(|current| current.cpu)
            .filter(|cpu| cpu.counters.has_counters() && cpu.read_at.elapsed() <= MAX_BASELINE_AGE);
        let current = sample(baseline, home.root().to_owned())
            .await
            .map_err(|_| OpError::new("host_status_unavailable", "Host sampling task failed"))?;
        let result = object(&current.status);
        *snapshot = Some(current);
        result
    }
}

fn observe_cpu() -> CpuObservation {
    let counters = read_cpu();
    CpuObservation {
        read_at: Instant::now(),
        counters,
    }
}

async fn sample(
    baseline: Option<CpuObservation>,
    data_root: PathBuf,
) -> Result<CachedSnapshot, tokio::task::JoinError> {
    let first = match baseline {
        Some(baseline) => baseline,
        None => {
            let first = tokio::task::spawn_blocking(observe_cpu).await?;
            if first.counters.has_counters() {
                tokio::time::sleep(CPU_WINDOW).await;
            }
            first
        }
    };
    let (last, resources, disk, data_root) = tokio::task::spawn_blocking(move || {
        (
            observe_cpu(),
            read_resources(),
            read_disk(&data_root),
            data_root,
        )
    })
    .await?;
    let busy_percent = last.counters.busy_since(first.counters);
    let window_ms =
        busy_percent.map(|_| last.read_at.duration_since(first.read_at).as_millis() as u64);
    let status = HostStatus {
        sampled_at: cccc_contracts::utc_now(),
        platform: PLATFORM,
        environment: resources.environment,
        memory: resources.memory,
        swap: resources.swap,
        disk,
        cgroup: resources.cgroup,
        cpu: HostCpu {
            logical_count: last.counters.logical_count,
            busy_percent,
            window_ms,
        },
        load: resources.load,
    };
    Ok(CachedSnapshot {
        data_root,
        completed: Instant::now(),
        cpu: last,
        status,
    })
}
