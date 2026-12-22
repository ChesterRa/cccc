//! Directories that only this user and Windows itself can open.
use crate::pipe::{Private, User};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetSecurityInfo};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    GetVolumeInformationByHandleW, READ_CONTROL, WRITE_DAC,
};
use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;

/// Create the directory, or restrict an existing one, for this user alone. A
/// custom `CCCC_HOME` can lie where every user may write. A link is refused
/// rather than followed. A volume without access lists cannot restrict anyone.
pub fn private_directory(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)?;
    let directory = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL | WRITE_DAC)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if !directory.metadata()?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a private directory cannot be a link",
        ));
    }
    let mut flags = 0;
    // SAFETY: an open handle and one writable output; all others are unused.
    if unsafe {
        GetVolumeInformationByHandleW(
            directory.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if flags & FILE_PERSISTENT_ACLS == 0 {
        return Ok(());
    }
    let user = User::current()?.text()?;
    let private = Private::new(&format!("D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)"))?;
    let (mut present, mut defaulted) = (0, 0);
    let mut list = null_mut();
    // SAFETY: a valid descriptor and three writable outputs.
    if unsafe { GetSecurityDescriptorDacl(private.0, &mut present, &mut list, &mut defaulted) } == 0
        || present == 0
        || list.is_null()
    {
        return Err(io::Error::other("no private access list"));
    }
    // SAFETY: the handle has WRITE_DAC; the list lies in `private`, which
    // outlives the call; the owner, group and audit list stay unchanged.
    match unsafe {
        SetSecurityInfo(
            directory.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            list,
            null(),
        )
    } {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}
