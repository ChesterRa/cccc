//! `cccc host-status`: memory, CPU and disk readings as the calling process
//! sees them, so an agent can check the limits it actually runs under.

use anyhow::Result;
use cccc_contracts::host_status::{HostEnvironment, HostStatus};
use cccc_host_stats::{observe_cpu, read_disk, read_resources};
use serde::Serialize;
use std::io::IsTerminal;
use std::path::Path;
use std::time::Duration;

/// The interval between the two CPU readings, as the daemon uses without a
/// recent baseline.
const CPU_WINDOW: Duration = Duration::from_millis(250);

/// The readings, with the directory whose file system the disk reading covers.
#[derive(Debug, Serialize)]
struct Report {
    #[serde(flatten)]
    status: HostStatus,
    /// The working directory passed to the disk reading. Null when it cannot
    /// be read or is not valid UTF-8; the disk reading still uses the path.
    disk_directory: Option<String>,
}

pub fn run(json: bool) -> Result<()> {
    let directory = std::env::current_dir().ok();
    let report = sample(directory.as_deref());
    // Agents read it through a pipe; a person at a terminal gets a summary.
    if json || !std::io::stdout().is_terminal() {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("{}", summary(&report));
    }
    Ok(())
}

fn sample(directory: Option<&Path>) -> Report {
    let first = observe_cpu();
    if first.counters.has_counters() {
        std::thread::sleep(CPU_WINDOW);
    }
    let last = observe_cpu();
    Report {
        status: cccc_host_stats::status(
            first,
            last,
            read_resources(),
            directory.and_then(read_disk),
        ),
        disk_directory: directory.and_then(Path::to_str).map(str::to_owned),
    }
}

fn summary(report: &Report) -> String {
    let status = &report.status;
    let unavailable = || "unavailable".to_owned();
    let memory = status.memory.map_or_else(unavailable, |memory| {
        format!(
            "{} of {}",
            bytes(memory.available_bytes),
            bytes(memory.total_bytes)
        )
    });
    let mut cpu = match (status.cpu.busy_percent, status.cpu.window_ms) {
        (Some(busy), Some(window)) => format!("{busy:.0}% over {window} ms"),
        _ => unavailable(),
    };
    if let Some(count) = status.cpu.logical_count {
        cpu.push_str(&format!(", {count} logical CPUs"));
    }
    let mut disk = status.disk.map_or_else(unavailable, |disk| {
        format!(
            "{} of {}",
            bytes(disk.available_bytes),
            bytes(disk.total_bytes)
        )
    });
    if let Some(directory) = &report.disk_directory {
        disk.push_str(&format!(" ({directory})"));
    }
    let mut lines = vec![
        format!("Memory available  {memory}"),
        format!("CPU busy          {cpu}"),
        format!("Disk available    {disk}"),
    ];
    if let Some(cgroup) = status.cgroup {
        lines.push(format!(
            "cgroup v2 limit   {}, about {} left",
            bytes(cgroup.limit_bytes),
            bytes(cgroup.headroom_estimate_bytes),
        ));
    }
    if status.environment == HostEnvironment::Wsl {
        lines.push("Environment       WSL; the readings are its Linux view".to_owned());
    }
    lines.join("\n")
}

fn bytes(value: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut amount = value as f64;
    let mut unit = 0;
    while amount >= 1024.0 && unit + 1 < UNITS.len() {
        amount /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value} B")
    } else {
        format!("{amount:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::host_status::{
        HostCgroupMemory, HostCgroupScope, HostCpu, HostDisk, HostMemory, HostMemoryBasis,
        HostPlatform,
    };

    #[test]
    fn json_carries_the_contract_fields_and_the_disk_directory() {
        let dir = tempfile::tempdir().expect("test directory");
        let report = serde_json::to_value(sample(Some(dir.path()))).expect("JSON");
        for key in [
            "sampled_at",
            "platform",
            "environment",
            "memory",
            "swap",
            "disk",
            "cgroup",
            "cpu",
            "load",
        ] {
            assert!(report.get(key).is_some(), "missing {key}: {report}");
        }
        assert_eq!(
            report["disk_directory"],
            dir.path().to_str().expect("UTF-8 path")
        );
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        assert!(
            report["disk"]["total_bytes"]
                .as_u64()
                .is_some_and(|total| total > 0)
        );
    }

    #[test]
    fn without_a_directory_only_the_disk_fields_are_null() {
        let report = serde_json::to_value(sample(None)).expect("JSON");
        assert!(report["disk"].is_null());
        assert!(report["disk_directory"].is_null());
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        assert!(
            report["memory"]["total_bytes"]
                .as_u64()
                .is_some_and(|total| total > 0)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_directory_that_is_not_utf8_is_still_read() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().expect("test directory");
        let odd = dir.path().join(std::ffi::OsStr::from_bytes(b"dir-\xff"));
        std::fs::create_dir(&odd).expect("non-UTF-8 directory");
        let report = serde_json::to_value(sample(Some(&odd))).expect("JSON");
        assert!(report["disk_directory"].is_null());
        assert!(
            report["disk"]["total_bytes"]
                .as_u64()
                .is_some_and(|total| total > 0)
        );
    }

    fn reading(cpu: HostCpu) -> HostStatus {
        HostStatus {
            sampled_at: "2026-12-07T00:00:00Z".into(),
            platform: HostPlatform::Linux,
            environment: HostEnvironment::Host,
            memory: None,
            swap: None,
            disk: None,
            cgroup: None,
            cpu,
            load: None,
        }
    }

    #[test]
    fn the_summary_names_each_reading_and_what_is_unavailable() {
        let empty = Report {
            status: reading(HostCpu {
                logical_count: None,
                busy_percent: None,
                window_ms: None,
            }),
            disk_directory: None,
        };
        assert_eq!(
            summary(&empty),
            "Memory available  unavailable\nCPU busy          unavailable\nDisk available    unavailable",
        );

        let mut full = reading(HostCpu {
            logical_count: Some(16),
            busy_percent: Some(23.4),
            window_ms: Some(251),
        });
        full.environment = HostEnvironment::Wsl;
        full.memory = Some(HostMemory {
            total_bytes: 32 << 30,
            available_bytes: 12 << 30,
            basis: HostMemoryBasis::LinuxMemAvailable,
        });
        full.disk = Some(HostDisk {
            total_bytes: 1 << 40,
            available_bytes: 99 << 30,
        });
        full.cgroup = Some(HostCgroupMemory {
            limit_bytes: 2 << 30,
            usage_bytes: 1 << 30,
            inactive_file_bytes: 0,
            headroom_estimate_bytes: 1 << 30,
            scope: HostCgroupScope::Process,
        });
        let full = Report {
            status: full,
            disk_directory: Some("/work/project".into()),
        };
        assert_eq!(
            summary(&full),
            "Memory available  12.0 GiB of 32.0 GiB\n\
             CPU busy          23% over 251 ms, 16 logical CPUs\n\
             Disk available    99.0 GiB of 1.0 TiB (/work/project)\n\
             cgroup v2 limit   2.0 GiB, about 1.0 GiB left\n\
             Environment       WSL; the readings are its Linux view",
        );
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(1536), "1.5 KiB");
    }
}
