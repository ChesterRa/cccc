//! The session owner's local endpoint. The operating system, not a value in
//! a request, tells the owner which user and process is on the other side.

use super::transport::Address;
use std::io;
use std::path::Path;
use std::time::Duration;

#[cfg(unix)]
pub(super) use unix::*;
#[cfg(windows)]
pub(super) use windows::*;

#[cfg(unix)]
mod unix {
    use super::{Address, Duration, Path, io};
    use cccc_core::unix_socket_path::SocketPath;
    use std::os::unix::fs::PermissionsExt;

    pub(in crate::session_owner) type Stream = tokio::net::UnixStream;
    pub(in crate::session_owner) type ClientStream = tokio::net::UnixStream;
    pub(in crate::session_owner) type BlockingStream = std::os::unix::net::UnixStream;

    pub(in crate::session_owner) struct Listener(tokio::net::UnixListener);

    impl Listener {
        /// The caller holds the owner lock, so a remaining socket file belongs
        /// to an owner that has ended.
        pub(in crate::session_owner) fn bind(socket: &Path) -> io::Result<Self> {
            match std::fs::remove_file(socket) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            let listener = {
                let short = SocketPath::new(socket)?;
                tokio::net::UnixListener::bind(&short.path)?
            };
            std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
            Ok(Self(listener))
        }

        pub(in crate::session_owner) async fn accept(&mut self) -> io::Result<Stream> {
            self.0.accept().await.map(|(stream, _)| stream)
        }
    }

    pub(in crate::session_owner) async fn connect(address: &Address) -> io::Result<ClientStream> {
        let short = SocketPath::new(&address.socket)?;
        ClientStream::connect(&short.path).await
    }

    pub(in crate::session_owner) fn connect_blocking(
        address: &Address,
        timeout: Duration,
    ) -> io::Result<BlockingStream> {
        let path = SocketPath::new(&address.socket)?;
        let socket = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)?;
        // A suspended owner can fill its accept queue even after those
        // clients timed out and closed. Bound connect before the first I/O.
        socket.set_nonblocking(true)?;
        socket.connect(&socket2::SockAddr::unix(&path.path)?)?;
        socket.set_nonblocking(false)?;
        let stream = BlockingStream::from(socket);
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        Ok(stream)
    }

    pub(in crate::session_owner) fn peer_pid(stream: &Stream) -> io::Result<u32> {
        stream
            .peer_cred()?
            .pid()
            .and_then(|pid| u32::try_from(pid).ok())
            .ok_or_else(|| io::Error::other("native MCP peer PID is unavailable"))
    }

    pub(in crate::session_owner) fn same_user(stream: &Stream) -> io::Result<bool> {
        #[cfg(target_os = "linux")]
        {
            // peer_cred uses the OS socket identity, not a caller-provided uid.
            let uid = std::fs::metadata("/proc/self")?;
            use std::os::unix::fs::MetadataExt;
            Ok(stream.peer_cred()?.uid() == uid.uid())
        }
        #[cfg(target_os = "macos")]
        {
            Ok(stream.peer_cred()?.uid() == nix::unistd::geteuid().as_raw())
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = stream;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "session owner peer credentials are unavailable on this platform",
            ))
        }
    }

    /// Pass bytes both ways until both sides have ended.
    pub(in crate::session_owner) async fn relay<S>(
        client: &mut S,
        mut owner: ClientStream,
    ) -> io::Result<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        tokio::io::copy_bidirectional(client, &mut owner)
            .await
            .map(|_| ())
    }
}

/// A named pipe. The owner's directory still holds its address and lock; only
/// the name of the endpoint lives in the machine-wide pipe namespace.
#[cfg(windows)]
mod windows {
    use super::{Address, Duration, Path, io};
    use cccc_windows_process::pipe;
    use tokio::net::windows::named_pipe::{NamedPipeClient, NamedPipeServer};

    pub(in crate::session_owner) type Stream = NamedPipeServer;
    pub(in crate::session_owner) type ClientStream = NamedPipeClient;
    pub(in crate::session_owner) type BlockingStream = pipe::BlockingClient;

    /// Every connection uses its own pipe instance, so one always waits for
    /// the next client.
    pub(in crate::session_owner) struct Listener {
        name: String,
        waiting: NamedPipeServer,
    }

    impl Listener {
        pub(in crate::session_owner) fn bind(socket: &Path) -> io::Result<Self> {
            let name = name(socket)?;
            Ok(Self {
                waiting: pipe::serve(&name, true)?,
                name,
            })
        }

        pub(in crate::session_owner) async fn accept(&mut self) -> io::Result<Stream> {
            loop {
                match self.waiting.connect().await {
                    Ok(()) => break,
                    Err(error) if pipe::client_left(&error) => self.waiting.disconnect()?,
                    Err(error) => return Err(error),
                }
            }
            // On failure the connected instance stays here, and the next call
            // returns it.
            let next = pipe::serve(&self.name, false)?;
            Ok(std::mem::replace(&mut self.waiting, next))
        }
    }

    /// The owner ID names the directory of the endpoint and is unique.
    fn name(socket: &Path) -> io::Result<String> {
        socket
            .parent()
            .and_then(Path::file_name)
            .and_then(|id| id.to_str())
            .filter(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(|id| format!(r"\\.\pipe\cccc-session-owner-{id}"))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid session owner id"))
    }

    pub(in crate::session_owner) async fn connect(address: &Address) -> io::Result<ClientStream> {
        pipe::connect(&name(&address.socket)?, address.pid).await
    }

    pub(in crate::session_owner) fn connect_blocking(
        address: &Address,
        timeout: Duration,
    ) -> io::Result<BlockingStream> {
        pipe::BlockingClient::connect(&name(&address.socket)?, address.pid, timeout)
    }

    pub(in crate::session_owner) fn peer_pid(stream: &Stream) -> io::Result<u32> {
        pipe::client_pid(stream)
    }

    pub(in crate::session_owner) fn same_user(stream: &Stream) -> io::Result<bool> {
        Ok(pipe::User::of_process(peer_pid(stream)?)? == pipe::User::current()?)
    }

    /// A pipe cannot close one direction, so the end of either side ends the
    /// connection, as a terminal attachment does already. Bytes still being
    /// passed the other way are dropped.
    pub(in crate::session_owner) async fn relay<S>(
        client: &mut S,
        owner: ClientStream,
    ) -> io::Result<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let (mut from_client, mut to_client) = tokio::io::split(client);
        let (mut from_owner, mut to_owner) = tokio::io::split(owner);
        tokio::select! {
            sent = tokio::io::copy(&mut from_client, &mut to_owner) => sent,
            received = tokio::io::copy(&mut from_owner, &mut to_client) => received,
        }
        .map(|_| ())
    }
}
