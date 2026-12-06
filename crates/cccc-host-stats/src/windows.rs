use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use cccc_contracts::host_status::HostMemoryBasis;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetActiveProcessorGroupCount, GetSystemTimes,
};

use super::*;

pub const PLATFORM: HostPlatform = HostPlatform::Windows;

pub fn read_disk(directory: &Path) -> Option<HostDisk> {
    let mut directory: Vec<u16> = directory.as_os_str().encode_wide().collect();
    if directory.is_empty() || directory.contains(&0) {
        return None;
    }
    // UNC directory names require a trailing backslash.
    if directory.last() != Some(&u16::from(b'\\')) {
        directory.push(u16::from(b'\\'));
    }
    directory.push(0);
    let mut available = 0;
    let mut total = 0;
    // SAFETY: The UTF-16 directory is null-terminated and both output slots are writable.
    // The final output for free bytes across all callers is optional.
    let result = unsafe {
        GetDiskFreeSpaceExW(
            directory.as_ptr(),
            &mut available,
            &mut total,
            ptr::null_mut(),
        )
    };
    if result == 0 {
        return None;
    }
    disk_space(total, available)
}

pub fn read_cpu() -> CpuReading {
    // SAFETY: The special group identifier requests the system count and takes no pointers.
    let logical_count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    CpuReading {
        logical_count: (logical_count > 0).then_some(logical_count),
        counters: read_times(),
    }
}

fn read_times() -> Option<CpuCounters> {
    // SAFETY: This takes no pointers and has no side effects on processor grouping.
    if unsafe { GetActiveProcessorGroupCount() } != 1 {
        // GetSystemTimes reports only the calling thread's primary group on larger systems.
        return None;
    }
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: Each argument points to a separate writable FILETIME.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    Some(CpuCounters {
        // Windows includes idle time in kernel time.
        total: ticks(kernel).checked_add(ticks(user))?,
        idle: ticks(idle),
    })
}

pub fn read_resources() -> Resources {
    let mut info = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: dwLength specifies the size of the writable MEMORYSTATUSEX.
    let result = unsafe { GlobalMemoryStatusEx(&mut info) };
    Resources {
        memory: (result != 0 && info.ullTotalPhys > 0 && info.ullAvailPhys <= info.ullTotalPhys)
            .then_some(HostMemory {
                total_bytes: info.ullTotalPhys,
                available_bytes: info.ullAvailPhys,
                basis: HostMemoryBasis::WindowsAvailablePhysical,
            }),
        // The page-file fields describe commit capacity. There is no swap reading here.
        ..Resources::default()
    }
}
