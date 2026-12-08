pub(super) const PASTE_START: &[u8] = b"\x1b[200~";
pub(super) const PASTE_END: &[u8] = b"\x1b[201~";

/// Observations on the Group terminal's PTY, not an assertion about its editor.
#[derive(Clone, Copy, Default)]
pub(crate) struct InputObservation {
    pub(super) foreground: Option<u32>,
    pub(super) shell: bool,
    pub(super) hidden_input: Option<bool>,
    pub(super) unread: bool,
}

impl InputObservation {
    #[cfg(unix)]
    pub(crate) fn sample(
        master: &dyn portable_pty::MasterPty,
        shell_pid: Option<u32>,
        query_unread: bool,
    ) -> Self {
        use nix::libc;
        let foreground = master
            .process_group_leader()
            .and_then(|pid| u32::try_from(pid).ok())
            .filter(|pid| *pid != 0);
        let mut state = Self {
            foreground,
            shell: foreground.is_some() && foreground == shell_pid,
            ..Self::default()
        };
        let Some(attributes) = master.get_termios() else {
            return state;
        };
        let flags = attributes.local_flags.bits();
        let echo = flags & libc::ECHO != 0;
        let canonical = flags & libc::ICANON != 0;
        state.hidden_input = if !echo && canonical {
            Some(true)
        } else if echo {
            Some(false)
        } else {
            None
        };
        #[cfg(target_os = "linux")]
        if query_unread
            && shell_pid.is_some()
            && foreground.is_some()
            && !state.shell
            && !canonical
            && !echo
        {
            state.unread = unread_slave_input(master);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = query_unread;
        state
    }
}

#[cfg(target_os = "linux")]
fn unread_slave_input(master: &dyn portable_pty::MasterPty) -> bool {
    use rustix::pty::{OpenptFlags, ioctl_tiocgptpeer};

    let Some(master) = master.as_raw_fd() else {
        return false;
    };
    let Ok(master) = filedescriptor::FileDescriptor::dup(&master) else {
        return false;
    };
    let flags = OpenptFlags::NOCTTY
        | OpenptFlags::CLOEXEC
        | OpenptFlags::from_bits_retain(nix::libc::O_NONBLOCK as u32);
    ioctl_tiocgptpeer(&master, flags)
        .and_then(rustix::io::ioctl_fionread)
        .is_ok_and(|waiting| waiting > 0)
}

pub(super) fn paste_body(data: &[u8]) -> Option<&[u8]> {
    data.strip_prefix(PASTE_START)?.strip_suffix(PASTE_END)
}

pub(super) fn printable_input(data: &[u8]) -> bool {
    if let Some(body) = paste_body(data) {
        return std::str::from_utf8(body).is_ok_and(|text| {
            !text.is_empty()
                && text
                    .chars()
                    .all(|ch| !ch.is_control() || matches!(ch, '\t' | '\r' | '\n'))
        });
    }
    std::str::from_utf8(data)
        .is_ok_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

pub(crate) fn terminal_report(data: &[u8]) -> bool {
    if matches!(data, b"\x1b[I" | b"\x1b[O") {
        return true;
    }
    let Some(fields) = data.strip_prefix(b"\x1b[<") else {
        return false;
    };
    let Some((&terminator, fields)) = fields.split_last() else {
        return false;
    };
    matches!(terminator, b'M' | b'm')
        && fields.split(|&byte| byte == b';').count() == 3
        && fields
            .iter()
            .all(|byte| byte.is_ascii_digit() || *byte == b';')
}
