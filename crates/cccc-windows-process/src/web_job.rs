//! The Web launcher owns the daemon's outer Job. The daemon can open it
//! briefly for a membership check without inheriting its controlling handle.
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Child;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, OpenJobObjectW, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

fn name(id: u128) -> Vec<u16> {
    format!(r"Local\cccc-web-{id:032x}")
        .encode_utf16()
        .chain([0])
        .collect()
}

pub fn supervise(id: u128, daemon: &Child) -> io::Result<OwnedHandle> {
    let name = name(id);
    // SAFETY: no inherited handle; the terminated name lives through the call.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), name.as_ptr()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: read the result of CreateJobObjectW before another system call.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // SAFETY: CreateJobObjectW succeeded and transfers exactly one handle.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    if existed {
        return Err(io::Error::other("Web Job already exists"));
    }
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    // SAFETY: the owned job and suspended child's process handle are live;
    // the information class, buffer and size all match.
    unsafe {
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(job.as_raw_handle(), daemon.as_raw_handle()) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(job)
}

/// Whether this process belongs to the named Job and `owner` does not. False
/// when this process is outside it: the ID is then left over from another CCCC.
pub fn separated_from(id: u128, owner: &Child) -> io::Result<bool> {
    const JOB_OBJECT_QUERY: u32 = 4;
    let name = name(id);
    // SAFETY: read-only request, non-inherited handle, terminated wide string.
    let raw = unsafe { OpenJobObjectW(JOB_OBJECT_QUERY, 0, name.as_ptr()) };
    if raw.is_null() {
        let error = io::Error::last_os_error();
        return if error.kind() == io::ErrorKind::NotFound {
            Ok(false)
        } else {
            Err(error)
        };
    }
    // SAFETY: non-null owned handle returned by OpenJobObjectW.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let (mut parent_in, mut child_in) = (0, 0);
    // SAFETY: both processes and job are live and both outputs writable.
    unsafe {
        if IsProcessInJob(GetCurrentProcess(), job.as_raw_handle(), &mut parent_in) == 0
            || IsProcessInJob(owner.as_raw_handle(), job.as_raw_handle(), &mut child_in) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    if parent_in == 0 {
        return Ok(false);
    }
    if child_in != 0 {
        return Err(io::Error::other("the session owner did not leave the Job"));
    }
    Ok(true)
}
