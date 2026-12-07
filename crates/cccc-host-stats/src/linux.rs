use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};

use cccc_contracts::host_status::{HostCgroupScope, HostMemoryBasis};

use super::*;

pub const PLATFORM: HostPlatform = HostPlatform::Linux;

pub fn read_cpu() -> CpuReading {
    fs::read_to_string("/proc/stat")
        .map(|stat| cpu_from_stat(&stat))
        .unwrap_or_default()
}

pub fn read_resources() -> Resources {
    let environment = fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .filter(|release| release.to_ascii_lowercase().contains("microsoft"))
        .map_or(HostEnvironment::Host, |_| HostEnvironment::Wsl);
    let (memory, swap) = fs::read_to_string("/proc/meminfo")
        .map(|meminfo| memory_from_meminfo(&meminfo))
        .unwrap_or_default();
    Resources {
        environment,
        memory,
        swap,
        cgroup: read_cgroup(),
        load: fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|load| load_from_proc(&load)),
    }
}

fn cpu_from_stat(stat: &str) -> CpuReading {
    let mut lines = stat.lines();
    let counters = lines.next().and_then(|line| {
        let mut fields = line.split_ascii_whitespace();
        if fields.next()? != "cpu" {
            return None;
        }
        // Linux counts guest time in user and nice. Use the first eight fields.
        let mut times = [0u64; 8];
        for time in &mut times {
            *time = fields.next()?.parse().ok()?;
        }
        Some(CpuCounters {
            total: times.into_iter().try_fold(0, u64::checked_add)?,
            idle: times[3].checked_add(times[4])?,
        })
    });
    let logical_count = u32::try_from(
        lines
            .take_while(|line| line.starts_with("cpu"))
            .filter(|line| {
                line.split_ascii_whitespace()
                    .next()
                    .and_then(|name| name.strip_prefix("cpu"))
                    .is_some_and(|suffix| suffix.parse::<u32>().is_ok())
            })
            .count(),
    )
    .ok()
    .filter(|count| *count > 0);
    CpuReading {
        logical_count,
        counters,
    }
}

fn memory_from_meminfo(meminfo: &str) -> (Option<HostMemory>, Option<HostSwap>) {
    let bytes = |name| {
        meminfo.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            if key != name {
                return None;
            }
            let mut fields = value.split_ascii_whitespace();
            let count = fields.next()?.parse::<u64>().ok()?;
            if fields.next()? != "kB" {
                return None;
            }
            count.checked_mul(1024)
        })
    };
    let memory = bytes("MemTotal")
        .zip(bytes("MemAvailable"))
        .filter(|(total, available)| *total > 0 && available <= total)
        .map(|(total_bytes, available_bytes)| HostMemory {
            total_bytes,
            available_bytes,
            basis: HostMemoryBasis::LinuxMemAvailable,
        });
    let swap = bytes("SwapTotal")
        .zip(bytes("SwapFree"))
        .and_then(|(total_bytes, free)| {
            Some(HostSwap {
                total_bytes,
                used_bytes: total_bytes.checked_sub(free)?,
            })
        });
    (memory, swap)
}

fn load_from_proc(load: &str) -> Option<HostLoad> {
    let mut fields = load.split_ascii_whitespace();
    load_averages([
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
    ])
}

fn read_cgroup() -> Option<HostCgroupMemory> {
    let membership = fs::read_to_string("/proc/self/cgroup").ok()?;
    let mounts = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let (mount, leaf) = cgroup_directory(&membership, &mounts)?;
    limiting_memory(&mount, &leaf)
}

fn is_absolute_clean(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|part| part == Component::ParentDir)
}

fn unescape_mount_path(path: &str) -> Option<PathBuf> {
    let mut input = path.as_bytes();
    let mut decoded = Vec::with_capacity(input.len());
    while let Some((&byte, tail)) = input.split_first() {
        if byte == b'\\' {
            decoded.push(match tail.get(..3)? {
                b"040" => b' ',
                b"011" => b'\t',
                b"012" => b'\n',
                b"134" => b'\\',
                _ => return None,
            });
            input = &tail[3..];
        } else {
            decoded.push(byte);
            input = tail;
        }
    }
    let path = PathBuf::from(OsString::from_vec(decoded));
    is_absolute_clean(&path).then_some(path)
}

fn cgroup_directory(membership: &str, mounts: &str) -> Option<(PathBuf, PathBuf)> {
    let group = Path::new(
        membership
            .lines()
            .find_map(|line| line.strip_prefix("0::"))?,
    );
    if !is_absolute_clean(group) {
        return None;
    }
    mounts
        .lines()
        .filter_map(|line| {
            let (mount_info, filesystem) = line.split_once(" - ")?;
            if filesystem.split_ascii_whitespace().next()? != "cgroup2" {
                return None;
            }
            let mut fields = mount_info.split_ascii_whitespace().skip(3);
            let root = unescape_mount_path(fields.next()?)?;
            let mount = unescape_mount_path(fields.next()?)?;
            let leaf = mount.join(group.strip_prefix(&root).ok()?);
            Some((root.components().count(), mount, leaf))
        })
        .min_by_key(|(depth, _, _)| *depth)
        .map(|(_, mount, leaf)| (mount, leaf))
}

fn limiting_memory(mount: &Path, leaf: &Path) -> Option<HostCgroupMemory> {
    let mut limiting: Option<HostCgroupMemory> = None;
    for directory in leaf.ancestors().take_while(|dir| dir.starts_with(mount)) {
        let limit = match fs::read_to_string(directory.join("memory.max")) {
            Ok(limit) => limit,
            // The root and cgroups without the memory controller have no local limit file.
            Err(error)
                if error.kind() == ErrorKind::NotFound
                    && directory.join("cgroup.controllers").is_file() =>
            {
                continue;
            }
            Err(_) => return None,
        };
        if limit.trim() == "max" {
            continue;
        }
        let limit_bytes = limit.trim().parse::<u64>().ok()?;
        let usage_bytes = fs::read_to_string(directory.join("memory.current"))
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()?;
        let stat = fs::read_to_string(directory.join("memory.stat")).ok()?;
        let inactive_file_bytes = stat.lines().find_map(|line| {
            let (key, value) = line.split_once(' ')?;
            if key != "inactive_file" {
                return None;
            }
            value.trim().parse::<u64>().ok()
        })?;
        let headroom_estimate_bytes =
            limit_bytes.saturating_sub(usage_bytes.saturating_sub(inactive_file_bytes));
        if limiting.is_none_or(|current| headroom_estimate_bytes < current.headroom_estimate_bytes)
        {
            limiting = Some(HostCgroupMemory {
                limit_bytes,
                usage_bytes,
                inactive_file_bytes,
                headroom_estimate_bytes,
                scope: if directory == leaf {
                    HostCgroupScope::Process
                } else {
                    HostCgroupScope::Ancestor
                },
            });
        }
    }
    limiting
}

#[cfg(test)]
mod tests;
