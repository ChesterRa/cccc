//! Owned system metrics from the OS view of the current process.
#![deny(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

use cccc_contracts::host_status::{
    HostCgroupMemory, HostDisk, HostEnvironment, HostLoad, HostMemory, HostPlatform, HostSwap,
};
#[cfg(not(windows))]
use std::path::Path;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;
#[cfg(windows)]
use windows as platform;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod platform {
    use super::*;

    pub const PLATFORM: HostPlatform = HostPlatform::Unsupported;

    pub fn read_cpu() -> CpuReading {
        CpuReading::default()
    }

    pub fn read_resources() -> Resources {
        Resources::default()
    }
}

pub const PLATFORM: HostPlatform = platform::PLATFORM;
pub use platform::{read_cpu, read_resources};

#[cfg(unix)]
pub fn read_disk(directory: &Path) -> Option<HostDisk> {
    let stat = nix::sys::statvfs::statvfs(directory).ok()?;
    let unit = u128::from(stat.fragment_size());
    if unit == 0 {
        return None;
    }
    let total_bytes = u64::try_from(unit * u128::from(stat.blocks())).ok()?;
    let available_bytes = u64::try_from(unit * u128::from(stat.blocks_available())).ok()?;
    disk_space(total_bytes, available_bytes)
}

#[cfg(windows)]
pub use windows::read_disk;

#[cfg(not(any(unix, windows)))]
pub fn read_disk(_directory: &Path) -> Option<HostDisk> {
    None
}

#[cfg(any(unix, windows))]
fn disk_space(total_bytes: u64, available_bytes: u64) -> Option<HostDisk> {
    (available_bytes <= total_bytes).then_some(HostDisk {
        total_bytes,
        available_bytes,
    })
}

#[derive(Debug, Default)]
pub struct Resources {
    pub environment: HostEnvironment,
    pub memory: Option<HostMemory>,
    pub swap: Option<HostSwap>,
    pub cgroup: Option<HostCgroupMemory>,
    pub load: Option<HostLoad>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CpuReading {
    pub logical_count: Option<u32>,
    counters: Option<CpuCounters>,
}

#[derive(Debug, Clone, Copy)]
struct CpuCounters {
    total: u64,
    idle: u64,
}

impl CpuReading {
    pub fn has_counters(self) -> bool {
        self.counters.is_some()
    }

    pub fn busy_since(self, previous: Self) -> Option<f64> {
        if self.logical_count != previous.logical_count {
            return None;
        }
        let end = self.counters?;
        let start = previous.counters?;
        let total = end.total.checked_sub(start.total)?;
        let idle = end.idle.checked_sub(start.idle)?;
        let busy = total.checked_sub(idle)?;
        (total > 0).then(|| 100.0 * busy as f64 / total as f64)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn load_averages([one, five, fifteen]: [f64; 3]) -> Option<HostLoad> {
    [one, five, fifteen]
        .into_iter()
        .all(|value| value.is_finite() && value >= 0.0)
        .then_some(HostLoad { one, five, fifteen })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_percentage_uses_deltas_and_rejects_invalid_intervals() {
        let sample = |total, idle| CpuReading {
            logical_count: Some(2),
            counters: Some(CpuCounters { total, idle }),
        };
        let start = sample(4_000, 2_000);
        assert_eq!(sample(4_400, 2_300).busy_since(start), Some(25.0));
        assert_eq!(sample(4_400, 2_400).busy_since(start), Some(0.0));
        assert_eq!(start.busy_since(start), None);
        assert_eq!(sample(4_400, 2_401).busy_since(start), None);
        assert_eq!(sample(3_999, 2_000).busy_since(start), None);
        assert_eq!(sample(4_400, 1_999).busy_since(start), None);
        assert_eq!(CpuReading::default().busy_since(start), None);
        assert_eq!(
            CpuReading {
                logical_count: Some(4),
                ..sample(4_400, 2_300)
            }
            .busy_since(start),
            None,
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn reads_native_memory_and_logical_cpu_count() {
        let resources = read_resources();
        let memory = resources.memory.expect("native physical memory reading");
        assert!(memory.total_bytes > 0 && memory.available_bytes <= memory.total_bytes);
        let cpu = read_cpu();
        assert!(cpu.logical_count.is_some_and(|count| count > 0));
        match PLATFORM {
            HostPlatform::Linux | HostPlatform::MacOs => {
                assert!(cpu.has_counters());
                assert!(resources.load.is_some());
            }
            HostPlatform::Windows => {
                if cpu.logical_count.is_some_and(|count| count <= 64) {
                    assert!(cpu.has_counters());
                }
                assert!(resources.load.is_none() && resources.swap.is_none());
            }
            HostPlatform::Unsupported => unreachable!(),
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn reads_disk_space_from_an_existing_directory() {
        let dir = tempfile::tempdir().expect("test directory");
        let disk = read_disk(dir.path()).expect("file system reading");
        assert!(disk.total_bytes > 0 && disk.available_bytes <= disk.total_bytes);
        assert!(read_disk(&dir.path().join("missing")).is_none());
        assert_eq!(
            disk_space(1024, 0),
            Some(HostDisk {
                total_bytes: 1024,
                available_bytes: 0,
            }),
        );
    }
}
