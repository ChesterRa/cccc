use std::ffi::CStr;
use std::mem::{MaybeUninit, size_of};
use std::ptr;

use cccc_contracts::host_status::HostMemoryBasis;

use super::*;

pub const PLATFORM: HostPlatform = HostPlatform::MacOs;

unsafe extern "C" {
    fn host_page_size(host: libc::host_t, size: *mut libc::vm_size_t) -> libc::kern_return_t;
    fn mach_port_deallocate(
        task: libc::mach_port_t,
        name: libc::mach_port_t,
    ) -> libc::kern_return_t;
}

struct HostPort(libc::host_t);

impl HostPort {
    #[allow(deprecated)]
    fn open() -> Option<Self> {
        // SAFETY: This has no inputs and returns a send right for the current task.
        let host = unsafe { libc::mach_host_self() };
        if host == 0 {
            return None;
        }
        Some(Self(host))
    }
}

impl Drop for HostPort {
    #[allow(deprecated)]
    fn drop(&mut self) {
        // SAFETY: open acquired one send right in the current task. Drop releases it once.
        unsafe { mach_port_deallocate(libc::mach_task_self(), self.0) };
    }
}

pub fn read_cpu() -> CpuReading {
    // SAFETY: Darwin exposes hw.logicalcpu as an int.
    let logical_count = unsafe { sysctl::<libc::c_int>(c"hw.logicalcpu") }
        .and_then(|count| u32::try_from(count).ok())
        .filter(|count| *count > 0);
    let counters = HostPort::open().and_then(|host| {
        let mut info = libc::host_cpu_load_info { cpu_ticks: [0; 4] };
        let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
        // SAFETY: The live send right and writable buffer match HOST_CPU_LOAD_INFO and count.
        let result = unsafe {
            libc::host_statistics(
                host.0,
                libc::HOST_CPU_LOAD_INFO,
                (&raw mut info).cast(),
                &mut count,
            )
        };
        let ticks = info.cpu_ticks.map(u64::from);
        (result == libc::KERN_SUCCESS && count == libc::HOST_CPU_LOAD_INFO_COUNT).then_some(
            CpuCounters {
                total: ticks.iter().sum(),
                idle: ticks[libc::CPU_STATE_IDLE as usize],
            },
        )
    });
    CpuReading {
        logical_count,
        counters,
    }
}

pub fn read_resources() -> Resources {
    let mut load = [0.0; 3];
    // SAFETY: load has storage for all three doubles.
    let count = unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    Resources {
        memory: read_memory(),
        swap: read_swap(),
        load: (count == 3).then(|| load_averages(load)).flatten(),
        ..Resources::default()
    }
}

fn read_memory() -> Option<HostMemory> {
    // SAFETY: Darwin exposes hw.memsize as a uint64_t.
    let total_bytes = unsafe { sysctl::<u64>(c"hw.memsize") }?;
    let host = HostPort::open()?;
    let mut page_size: libc::vm_size_t = 0;
    // SAFETY: host owns a send right and page_size is a writable vm_size_t.
    if unsafe { host_page_size(host.0, &mut page_size) } != libc::KERN_SUCCESS || page_size == 0 {
        return None;
    }
    let mut info = MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: The allocated buffer and word count match HOST_VM_INFO64.
    let result = unsafe {
        libc::host_statistics64(
            host.0,
            libc::HOST_VM_INFO64,
            info.as_mut_ptr().cast(),
            &mut count,
        )
    };
    if result != libc::KERN_SUCCESS || count < 3 {
        return None;
    }
    // SAFETY: The returned prefix includes free_count and inactive_count. The rest was zeroed,
    // and the struct consists only of integer fields.
    let info = unsafe { info.assume_init() };
    // free_count already includes speculative pages.
    let available_bytes = (u64::from(info.free_count) + u64::from(info.inactive_count))
        .checked_mul(page_size as u64)?;
    (total_bytes > 0 && available_bytes <= total_bytes).then_some(HostMemory {
        total_bytes,
        available_bytes,
        basis: HostMemoryBasis::MacosFreeInactive,
    })
}

fn read_swap() -> Option<HostSwap> {
    // SAFETY: Darwin exposes vm.swapusage as an xsw_usage.
    let info = unsafe { sysctl::<libc::xsw_usage>(c"vm.swapusage") }?;
    (info.xsu_used <= info.xsu_total).then_some(HostSwap {
        total_bytes: info.xsu_total,
        used_bytes: info.xsu_used,
    })
}

/// The caller selects the Darwin type corresponding to name.
unsafe fn sysctl<T>(name: &CStr) -> Option<T> {
    let mut value = MaybeUninit::<T>::uninit();
    let mut size = size_of::<T>();
    // SAFETY: name is nul-terminated and value has the writable capacity in size.
    let result = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    // SAFETY: A successful read of the entire expected native type initialized value.
    (result == 0 && size == size_of::<T>()).then(|| unsafe { value.assume_init() })
}
