//! Resource readings from the operating system visible to the reading process.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostStatus {
    pub sampled_at: String,
    pub platform: HostPlatform,
    pub environment: HostEnvironment,
    pub memory: Option<HostMemory>,
    pub swap: Option<HostSwap>,
    pub disk: Option<HostDisk>,
    pub cgroup: Option<HostCgroupMemory>,
    pub cpu: HostCpu,
    pub load: Option<HostLoad>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostPlatform {
    Linux,
    #[serde(rename = "macos")]
    MacOs,
    Windows,
    Unsupported,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostEnvironment {
    #[default]
    Host,
    Wsl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostMemory {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub basis: HostMemoryBasis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostMemoryBasis {
    LinuxMemAvailable,
    MacosFreeInactive,
    WindowsAvailablePhysical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostSwap {
    pub total_bytes: u64,
    pub used_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDisk {
    pub total_bytes: u64,
    pub available_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostCgroupMemory {
    pub limit_bytes: u64,
    pub usage_bytes: u64,
    pub inactive_file_bytes: u64,
    pub headroom_estimate_bytes: u64,
    pub scope: HostCgroupScope,
}

/// Which cgroup level a limit belongs to, relative to the reading process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostCgroupScope {
    /// The reading process's own cgroup.
    Process,
    /// A cgroup above it.
    Ancestor,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HostCpu {
    pub logical_count: Option<u32>,
    pub busy_percent: Option<f64>,
    pub window_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HostLoad {
    pub one: f64,
    pub five: f64,
    pub fifteen: f64,
}
