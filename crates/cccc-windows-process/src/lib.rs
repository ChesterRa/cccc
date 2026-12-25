#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![deny(unsafe_code)]

#[cfg(windows)]
#[allow(unsafe_code)]
mod identity;
#[cfg(windows)]
pub use identity::{
    OPEN_REPARSE_POINT, creation_time, file_identity, image_path, parent_pid, parent_pids,
    running_image,
};

#[cfg(windows)]
#[allow(unsafe_code)]
mod logon;
#[cfg(windows)]
pub use logon::Logon;

#[cfg(windows)]
#[allow(unsafe_code)]
pub mod pipe;

#[cfg(windows)]
#[allow(unsafe_code)]
mod private_directory;
#[cfg(windows)]
pub use private_directory::private_directory;

#[cfg(windows)]
#[allow(unsafe_code)]
pub mod web_job;

#[cfg(windows)]
#[allow(unsafe_code)]
mod suspended;
#[cfg(windows)]
pub use suspended::{SuspendedChild, spawn_suspended, spawn_suspended_with_creation_observer};

#[cfg(all(test, windows))]
#[allow(unsafe_code)]
mod pipe_tests;
#[cfg(all(test, windows))]
mod tests;
