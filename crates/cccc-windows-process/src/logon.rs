//! The logon sessions of this user. Windows keeps a session for as long as any
//! token refers to it, so an ended session proves its processes are gone. A
//! normal shutdown with Fast Startup ends the sessions but not the boot.
use crate::pipe::User;
use std::io;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{LUID, NTSTATUS, STATUS_ACCESS_DENIED, STATUS_SUCCESS};
use windows_sys::Win32::Security::Authentication::Identity::{
    LsaEnumerateLogonSessions, LsaFreeReturnBuffer, LsaGetLogonSessionData,
    SECURITY_LOGON_SESSION_DATA,
};

const STATUS_NO_SUCH_LOGON_SESSION: NTSTATUS = 0xC000_005F_u32 as NTSTATUS;

/// The ID repeats after a restart; the logon time tells two sessions apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Logon {
    pub id: u64,
    pub time: u64,
}

impl Logon {
    /// Every session of this user. One user can hold several at once, such as
    /// an elevated and an ordinary one, and a program can serve all of them.
    pub fn of_this_user() -> io::Result<Vec<Self>> {
        let user = User::current()?;
        let (mut count, mut list) = (0u32, null_mut::<LUID>());
        // SAFETY: two writable outputs.
        check(unsafe { LsaEnumerateLogonSessions(&mut count, &mut list) })?;
        // SAFETY: a successful call returned `count` entries, copied and then
        // freed exactly once.
        let ids = unsafe {
            let ids = if list.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(list, count as usize).to_vec()
            };
            LsaFreeReturnBuffer(list.cast());
            ids
        };
        let mut sessions = Vec::new();
        for luid in ids {
            let id = (u64::from(luid.HighPart as u32) << 32) | u64::from(luid.LowPart);
            if let State::Alive { time, owner } = state(id)?
                && owner == user
            {
                sessions.push(Self { id, time });
            }
        }
        if sessions.is_empty() {
            return Err(io::Error::other("no logon session of this user"));
        }
        Ok(sessions)
    }

    /// False also when Windows will not say.
    pub fn ended(self) -> bool {
        match state(self.id) {
            Ok(State::Gone) => true,
            Ok(State::Alive { time, .. }) => time != self.time,
            Ok(State::OtherUser) | Err(_) => false,
        }
    }
}

enum State {
    Alive {
        time: u64,
        owner: User,
    },
    Gone,
    /// Windows answers only for a user's own sessions and to administrators.
    OtherUser,
}

fn state(id: u64) -> io::Result<State> {
    let luid = LUID {
        LowPart: id as u32,
        HighPart: (id >> 32) as i32,
    };
    let mut data: *mut SECURITY_LOGON_SESSION_DATA = null_mut();
    // SAFETY: a valid LUID and a writable output pointer.
    match unsafe { LsaGetLogonSessionData(&luid, &mut data) } {
        STATUS_NO_SUCH_LOGON_SESSION => return Ok(State::Gone),
        STATUS_ACCESS_DENIED => return Ok(State::OtherUser),
        status => check(status)?,
    }
    if data.is_null() {
        return Err(io::Error::other("empty logon session data"));
    }
    // SAFETY: a successful call returned one allocated structure. Its SID lies
    // inside it, is copied here, and the allocation is freed exactly once.
    unsafe {
        let time = (*data).LogonTime as u64;
        let sid = (*data).Sid;
        let owner = (!sid.is_null()).then(|| User::from_sid(sid));
        LsaFreeReturnBuffer(data.cast());
        Ok(owner.map_or(State::OtherUser, |owner| State::Alive { time, owner }))
    }
}

fn check(status: NTSTATUS) -> io::Result<()> {
    if status == STATUS_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "logon session query: {status:#x}"
        )))
    }
}
