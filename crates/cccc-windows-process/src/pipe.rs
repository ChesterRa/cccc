//! Private named pipes between processes of one Windows user.
//!
//! Pipe names are shared by the whole machine, so the operating system has to
//! answer who is on the other side: the access list admits only this user, the
//! first instance claims the name, and either side can ask for the process at
//! the other end of its own connection.

use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, ERROR_SEM_TIMEOUT, GENERIC_READ, GENERIC_WRITE,
    INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetLengthSid, GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    WaitForSingleObject,
};

/// The binary SID of one user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User(Vec<u8>);

impl User {
    pub fn current() -> io::Result<Self> {
        Self::of_process(std::process::id())
    }

    pub fn of_process(pid: u32) -> io::Result<Self> {
        // SAFETY: scalar arguments; a non-null result is a new owned handle.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: checked non-null and owned by nobody else.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        let mut token = null_mut();
        // SAFETY: the process handle is retained; `token` is writable.
        if unsafe { OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a successful call returned a new owned handle.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut size = 0u32;
        // SAFETY: a zero-length query only reports the required size.
        unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size) };
        if (size as usize) < size_of::<TOKEN_USER>() {
            return Err(io::Error::last_os_error());
        }
        // TOKEN_USER starts with a pointer: u64 storage keeps it aligned.
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer holds at least `size` writable, aligned bytes.
        if unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call filled a TOKEN_USER whose SID lies in this buffer,
        // which outlives both uses below.
        let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
        // SAFETY: `sid` is the valid SID described above.
        Ok(unsafe { Self::from_sid(sid) })
    }

    /// # Safety
    /// `sid` must point to a valid SID for the duration of the call.
    pub(crate) unsafe fn from_sid(sid: PSID) -> Self {
        // SAFETY: the caller passes a valid SID, which occupies `length` bytes.
        unsafe {
            let length = GetLengthSid(sid) as usize;
            Self(std::slice::from_raw_parts(sid.cast::<u8>(), length).to_vec())
        }
    }

    pub(crate) fn text(&self) -> io::Result<String> {
        let mut text = null_mut();
        // SAFETY: the vector holds a complete SID; `text` is writable.
        if unsafe { ConvertSidToStringSidW(self.0.as_ptr() as *mut c_void, &mut text) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut length = 0;
        // SAFETY: the call returned a NUL-terminated string.
        while unsafe { *text.add(length) } != 0 {
            length += 1;
        }
        // SAFETY: `length` units precede the terminator.
        let value = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
        // SAFETY: the string was allocated for this caller with LocalAlloc.
        unsafe { LocalFree(text.cast()) };
        Ok(value)
    }
}

/// A security descriptor from its text form.
pub(crate) struct Private(pub(crate) PSECURITY_DESCRIPTOR);

impl Private {
    pub(crate) fn new(rules: &str) -> io::Result<Self> {
        let rules = wide(rules);
        let mut descriptor = null_mut();
        // SAFETY: NUL-terminated rules and a writable output pointer.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rules.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        // SAFETY: allocated by the conversion above and freed only here.
        unsafe { LocalFree(self.0) };
    }
}

/// Create one server instance. The first claims the name: it fails if another
/// process already serves it.
pub fn serve(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    // Full access for this user, and nothing for anyone else.
    let private = Private::new(&format!("D:P(A;;GA;;;{})", User::current()?.text()?))?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: private.0,
        bInheritHandle: 0,
    };
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true);
    // SAFETY: the attributes and their descriptor are valid during the call.
    unsafe {
        options.create_with_security_attributes_raw(name, (&raw mut attributes).cast::<c_void>())
    }
}

/// The client left before the server accepted its connection.
pub fn client_left(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_NO_DATA as i32)
}

pub fn client_pid(pipe: &impl AsRawHandle) -> io::Result<u32> {
    let mut pid = 0;
    // SAFETY: the borrowed pipe keeps its handle open; `pid` is writable.
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

/// Another process could serve the name while no owner runs. Check before the
/// first byte leaves this process.
fn require_server(pipe: RawHandle, expected: u32) -> io::Result<()> {
    let mut pid = 0;
    // SAFETY: the caller keeps this pipe handle open; `pid` is writable.
    if unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if pid != expected || User::of_process(pid)? != User::current()? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the pipe is served by another process",
        ));
    }
    Ok(())
}

/// One instance listens at a time, so a short wait is ordinary. The caller
/// bounds the whole attempt.
pub async fn connect(name: &str, server: u32) -> io::Result<NamedPipeClient> {
    loop {
        match ClientOptions::new()
            .security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
            .open(name)
        {
            Ok(pipe) => {
                require_server(pipe.as_raw_handle(), server)?;
                return Ok(pipe);
            }
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

/// A connected client whose connect, reads and writes each end by a deadline.
pub struct BlockingClient {
    pipe: OwnedHandle,
    done: OwnedHandle,
    timeout: Duration,
}

impl BlockingClient {
    pub fn connect(name: &str, server: u32, timeout: Duration) -> io::Result<Self> {
        let wide_name = wide(name);
        let deadline = Instant::now() + timeout;
        let pipe = loop {
            // SAFETY: NUL-terminated name; the remaining arguments are scalars
            // or null, which the call accepts.
            let handle = unsafe {
                CreateFileW(
                    wide_name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                // SAFETY: a new handle that nothing else owns.
                break unsafe { OwnedHandle::from_raw_handle(handle) };
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_PIPE_BUSY as i32) {
                return Err(error);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(busy());
            }
            // A zero argument would mean the server's default wait.
            // SAFETY: NUL-terminated name and a scalar.
            if unsafe { WaitNamedPipeW(wide_name.as_ptr(), milliseconds(left).max(1)) } == 0 {
                let error = io::Error::last_os_error();
                match error.raw_os_error().map(|code| code as u32) {
                    Some(ERROR_SEM_TIMEOUT) => return Err(busy()),
                    Some(ERROR_FILE_NOT_FOUND) => return Err(error),
                    _ => std::thread::sleep(left.min(Duration::from_millis(10))),
                }
            }
        };
        require_server(pipe.as_raw_handle(), server)?;
        // SAFETY: default security, manual reset, initially unset, no name.
        let done = unsafe { CreateEventW(null(), 1, 0, null()) };
        if done.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            pipe,
            // SAFETY: a new handle that nothing else owns.
            done: unsafe { OwnedHandle::from_raw_handle(done) },
            timeout,
        })
    }

    /// `None` keeps the current limit: an owner that never answers must not
    /// hold its caller.
    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        if let Some(timeout) = timeout {
            self.timeout = timeout;
        }
        Ok(())
    }

    /// Run one overlapped operation. The kernel may write to `overlapped` and
    /// the operation's buffer until it completes, so a timeout cancels it and
    /// then still waits for that completion before either is released.
    fn finish(&self, start: impl FnOnce(RawHandle, *mut OVERLAPPED) -> i32) -> io::Result<usize> {
        let pipe = self.pipe.as_raw_handle();
        let mut overlapped = OVERLAPPED {
            hEvent: self.done.as_raw_handle(),
            ..OVERLAPPED::default()
        };
        let overlapped: *mut OVERLAPPED = &mut overlapped;
        let mut timed_out = false;
        if start(pipe, overlapped) == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
            // SAFETY: the event handle is retained by `self`.
            timed_out = unsafe {
                WaitForSingleObject(self.done.as_raw_handle(), milliseconds(self.timeout))
            } != WAIT_OBJECT_0;
            if timed_out {
                // SAFETY: the operation belongs to this live handle. Failure
                // means that it already completed.
                unsafe { CancelIoEx(pipe, overlapped) };
            }
        }
        let mut size = 0;
        // SAFETY: waits for this operation, whose storage is still alive.
        if unsafe { GetOverlappedResult(pipe, overlapped, &mut size, 1) } == 0 {
            let error = io::Error::last_os_error();
            if timed_out && error.raw_os_error() == Some(ERROR_OPERATION_ABORTED as i32) {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "the named pipe did not respond in time",
                ));
            }
            return Err(error);
        }
        Ok(size as usize)
    }
}

impl Read for BlockingClient {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        let target = buffer.as_mut_ptr();
        // SAFETY: `finish` returns only after the operation completed, so the
        // buffer outlives it.
        match self.finish(|pipe, overlapped| unsafe {
            ReadFile(pipe, target, length, null_mut(), overlapped)
        }) {
            Err(error) if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => Ok(0),
            result => result,
        }
    }
}

impl Write for BlockingClient {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        let source = buffer.as_ptr();
        // SAFETY: as for `read`.
        self.finish(|pipe, overlapped| unsafe {
            WriteFile(pipe, source, length, null_mut(), overlapped)
        })
    }

    /// Written bytes are already in the pipe; only a reply shows receipt.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn busy() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "every instance of the named pipe is busy",
    )
}

/// INFINITE is u32::MAX; stay below it.
fn milliseconds(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis())
        .unwrap_or(u32::MAX)
        .min(u32::MAX - 1)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
