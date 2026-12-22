#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![deny(unsafe_code)]

#[cfg(windows)]
#[allow(unsafe_code)]
mod sys {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};
    use windows_sys::Win32::System::Console::{
        GetConsoleCP, GetConsoleOutputCP, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        SetConsoleCP, SetConsoleOutputCP,
    };

    pub fn input_code_page() -> Option<u32> {
        // SAFETY: GetConsoleCP has no pointer arguments. Zero means that the
        // process has no console or the Win32 call failed.
        let value = unsafe { GetConsoleCP() };
        (value != 0).then_some(value)
    }

    pub fn output_code_page() -> Option<u32> {
        // SAFETY: GetConsoleOutputCP has no pointer arguments. Zero means that
        // the process has no console or the Win32 call failed.
        let value = unsafe { GetConsoleOutputCP() };
        (value != 0).then_some(value)
    }

    pub fn set_input_code_page(value: u32) -> bool {
        // SAFETY: SetConsoleCP accepts a numeric code-page identifier and does
        // not dereference caller-provided memory.
        unsafe { SetConsoleCP(value) != 0 }
    }

    pub fn set_output_code_page(value: u32) -> bool {
        // SAFETY: SetConsoleOutputCP accepts a numeric code-page identifier and
        // does not dereference caller-provided memory.
        unsafe { SetConsoleOutputCP(value) != 0 }
    }

    pub fn keep_output_pipes() {
        for kind in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: these calls take this process's own standard handle,
            // which may be missing or invalid, and change only its inherit
            // flag. If Windows refuses, the command still works as before.
            unsafe {
                let handle = GetStdHandle(kind);
                if GetFileType(handle) == FILE_TYPE_PIPE {
                    let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
                }
            }
        }
    }
}

#[cfg(windows)]
pub use sys::{input_code_page, output_code_page, set_input_code_page, set_output_code_page};

/// Windows hands every inheritable handle to a new process, even one started
/// with other output. A background process would then hold the caller's pipe
/// open after this command ended, and the caller would keep reading. Call this
/// before the first thread. Programs that are given this output on purpose get
/// a copy of their own.
#[cfg(windows)]
pub use sys::keep_output_pipes;
