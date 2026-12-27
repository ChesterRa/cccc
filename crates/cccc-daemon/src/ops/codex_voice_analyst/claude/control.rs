use serde_json::{Value, json};
#[cfg(unix)]
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const PROTOCOL_VERSION: u64 = 1;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// A `reply` must never be sent twice: that would deliver the prompt twice. A
/// late answer is therefore awaited on the same connection, in widening
/// windows (20 seconds in all), before the request counts as failed.
const REPLY_ANSWER_WINDOWS: [Duration; 3] = [
    REQUEST_TIMEOUT,
    Duration::from_secs(5),
    Duration::from_secs(10),
];
const MAX_FRAME_BYTES: usize = 512 * 1024;

#[cfg(all(test, unix))]
mod stop_tests;

#[cfg(unix)]
pub(super) type PlatformStream = tokio::net::UnixStream;
#[cfg(windows)]
pub(super) type PlatformStream = tokio::net::windows::named_pipe::NamedPipeClient;

#[derive(Debug, Clone)]
pub(super) struct Endpoint {
    address: String,
    key_path: PathBuf,
}

impl Endpoint {
    pub(super) fn resolve(config_dir: &Path) -> io::Result<Self> {
        let config_dir = config_dir.canonicalize()?;
        let key_path = config_dir.join("daemon/control.key");
        #[cfg(unix)]
        let address = {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let config_metadata = std::fs::metadata(&config_dir)?;
            let digest = format!(
                "{:x}",
                Sha256::digest(config_dir.to_string_lossy().as_bytes())
            );
            let directory = Path::new("/tmp")
                .join(format!("cc-daemon-{}", config_metadata.uid()))
                .join(&digest[..8]);
            let metadata = std::fs::metadata(&directory).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "Claude Agent View control directory is unavailable at {}: {error}",
                        directory.display()
                    ),
                )
            })?;
            if !metadata.is_dir()
                || metadata.uid() != config_metadata.uid()
                || metadata.permissions().mode() & 0o077 != 0
            {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Claude Agent View control directory failed ownership or permission validation",
                ));
            }
            directory
                .join("control.sock")
                .to_string_lossy()
                .into_owned()
        };
        #[cfg(windows)]
        let address = {
            let nonce_path = config_dir.join("daemon/pipe.key");
            let nonce = read_small_secret(&nonce_path, 16)?;
            if nonce.len() != 16 || !nonce.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Claude Agent View pipe nonce is invalid",
                ));
            }
            format!(r"\\.\pipe\cc-daemon-{}-control", nonce.to_ascii_lowercase())
        };
        Ok(Self { address, key_path })
    }

    fn auth(&self) -> io::Result<String> {
        let key = read_small_secret(&self.key_path, 128)?;
        if key.len() != 32 || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude Agent View control key is invalid",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let metadata = std::fs::symlink_metadata(&self.key_path)?;
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Claude Agent View control key must be a regular file",
                ));
            }
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Claude Agent View control key is accessible by another user",
                ));
            }
        }
        Ok(key)
    }

    pub(super) fn validate_credentials(&self) -> io::Result<()> {
        self.auth().map(drop)
    }

    /// Check once after the offline job report. A busy pipe, a timeout or
    /// denied access cannot prove that the service stayed away.
    pub(super) async fn still_absent(&self) -> bool {
        #[cfg(unix)]
        let connection = connect(self).await;
        // The normal Windows connection retries a missing pipe for five
        // seconds. This final observation must fit the existing stop deadline.
        #[cfg(windows)]
        let connection = tokio::net::windows::named_pipe::ClientOptions::new().open(&self.address);
        connection.is_err_and(|error| {
            matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            )
        })
    }

    /// Whether process IDs in the service's answers mean the same here. A
    /// container can share its control directory and still number processes
    /// on its own.
    #[cfg(target_os = "linux")]
    pub(super) async fn shares_pid_namespace(&self) -> bool {
        let Ok(stream) = connect(self).await else {
            return false;
        };
        let namespace = |process: &str| std::fs::read_link(format!("/proc/{process}/ns/pid")).ok();
        let service = stream
            .peer_cred()
            .ok()
            .and_then(|peer| peer.pid())
            .and_then(|pid| namespace(&pid.to_string()));
        service.is_some() && service == namespace("self")
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) async fn shares_pid_namespace(&self) -> bool {
        connect(self).await.is_ok()
    }
}

pub(super) async fn reply(endpoint: &Endpoint, short: &str, text: &str) -> io::Result<()> {
    let response = request_within(
        endpoint,
        json!({
            "proto":PROTOCOL_VERSION,
            "op":"reply",
            "short":short,
            "text":text,
            "auth":endpoint.auth()?,
        }),
        &REPLY_ANSWER_WINDOWS,
    )
    .await?;
    require_ok(response, "reply")
}

pub(super) async fn kill(endpoint: &Endpoint, short: &str) -> io::Result<()> {
    let response = request(
        endpoint,
        json!({"proto":PROTOCOL_VERSION,"op":"kill","short":short,"signal":"SIGTERM"}),
    )
    .await?;
    if response.get("code").and_then(Value::as_str) == Some("ENOJOB") {
        return Ok(());
    }
    require_ok(response, "kill")
}

pub(super) async fn list(endpoint: &Endpoint) -> io::Result<Vec<Value>> {
    let response = request(endpoint, json!({"proto":PROTOCOL_VERSION,"op":"list"})).await?;
    if response.get("ok").and_then(Value::as_bool) != Some(true)
        || response.get("op").and_then(Value::as_str) != Some("list")
    {
        return Err(response_error(&response, "list"));
    }
    response
        .get("jobs")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude Agent View list omitted jobs",
            )
        })
}

pub(super) async fn interrupt(endpoint: &Endpoint, short: &str) -> io::Result<()> {
    let mut stream = connect(endpoint).await?;
    // Claude Code (checked on 2.1.317) refuses an attach whose `caps` lack
    // `terminal` or `mux` as a malformed request; null means "none". The
    // refused attach would then deliver no interrupt at all.
    write_frame(
        &mut stream,
        &json!({
            "proto":PROTOCOL_VERSION,
            "op":"attach",
            "short":short,
            "auth":endpoint.auth()?,
            "cols":120,
            "rows":40,
            "attachId":format!("cccc-cancel-{}", uuid::Uuid::new_v4().simple()),
            "caps":{"terminal":null,"mux":null,"ssh":false,"colorLevel":0},
        }),
    )
    .await?;
    let response = tokio::time::timeout(REQUEST_TIMEOUT, read_frame(&mut stream))
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "Claude Agent View attach timed out",
            )
        })??;
    require_ok(response, "attach")?;
    stream.write_all(&[0x1b]).await?;
    stream.flush().await?;
    tokio::time::sleep(Duration::from_millis(30)).await;
    Ok(())
}

async fn request(endpoint: &Endpoint, value: Value) -> io::Result<Value> {
    request_within(endpoint, value, &[REQUEST_TIMEOUT]).await
}

/// Writes the frame once, then keeps the same read pending through each
/// window. The read is never restarted, so a partly received answer is kept.
async fn request_within(
    endpoint: &Endpoint,
    value: Value,
    windows: &[Duration],
) -> io::Result<Value> {
    let mut stream = connect(endpoint).await?;
    write_frame(&mut stream, &value).await?;
    let mut response = std::pin::pin!(read_frame(&mut stream));
    for (index, window) in windows.iter().enumerate() {
        if let Ok(response) = tokio::time::timeout(*window, &mut response).await {
            return response;
        }
        if let Some(next) = windows.get(index + 1) {
            tracing::warn!(
                operation = value["op"].as_str().unwrap_or("request"),
                waited_ms = windows[..=index].iter().sum::<Duration>().as_millis() as u64,
                next_wait_ms = next.as_millis() as u64,
                "Claude Agent View is slow to answer; still waiting on the same connection"
            );
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "Claude Agent View request timed out",
    ))
}

#[cfg(unix)]
async fn connect(endpoint: &Endpoint) -> io::Result<PlatformStream> {
    tokio::time::timeout(
        CONNECT_TIMEOUT,
        tokio::net::UnixStream::connect(&endpoint.address),
    )
    .await
    .map_err(|_| {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "Claude Agent View control connection timed out",
        )
    })?
}

#[cfg(windows)]
async fn connect(endpoint: &Endpoint) -> io::Result<PlatformStream> {
    let deadline = tokio::time::Instant::now() + CONNECT_TIMEOUT;
    loop {
        match tokio::net::windows::named_pipe::ClientOptions::new().open(&endpoint.address) {
            Ok(stream) => return Ok(stream),
            Err(error) if tokio::time::Instant::now() < deadline => {
                if !matches!(error.raw_os_error(), Some(2) | Some(231)) {
                    return Err(error);
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

async fn write_frame(stream: &mut (impl AsyncWrite + Unpin), value: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    bytes.push(b'\n');
    stream.write_all(&bytes).await?;
    stream.flush().await
}

async fn read_frame(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Value> {
    let mut bytes = Vec::new();
    loop {
        let byte = stream.read_u8().await?;
        if byte == b'\n' {
            break;
        }
        bytes.push(byte);
        if bytes.len() > MAX_FRAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Claude Agent View control frame exceeded its limit",
            ));
        }
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn require_ok(response: Value, operation: &str) -> io::Result<()> {
    if response.get("ok").and_then(Value::as_bool) == Some(true)
        && response.get("op").and_then(Value::as_str) == Some(operation)
    {
        return Ok(());
    }
    Err(response_error(&response, operation))
}

fn response_error(response: &Value, operation: &str) -> io::Error {
    let code = response
        .get("code")
        .and_then(Value::as_str)
        .unwrap_or("EUNKNOWN");
    let message = response
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("unrecognized control response");
    let kind = match code {
        "ENOREPLY" | "ERESPAWNING" | "ESTARTING" => io::ErrorKind::WouldBlock,
        "ENOJOB" | "EHOSTDEAD" => io::ErrorKind::ConnectionAborted,
        "EAUTH" => io::ErrorKind::PermissionDenied,
        "EPROTO" => io::ErrorKind::Unsupported,
        "ETIMEOUT" => io::ErrorKind::TimedOut,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(
        kind,
        format!("Claude Agent View {operation} failed ({code}): {message}"),
    )
}

fn read_small_secret(path: &Path, max_bytes: u64) -> io::Result<String> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "refusing invalid Claude Agent View credential file: {}",
                path.display()
            ),
        ));
    }
    Ok(std::fs::read_to_string(path)?.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_busy_is_retryable_but_protocol_drift_is_not() {
        assert_eq!(
            response_error(&json!({"code":"ENOREPLY","error":"busy"}), "reply").kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            response_error(&json!({"code":"EPROTO","error":"changed"}), "reply").kind(),
            io::ErrorKind::Unsupported
        );
    }

    /// The attach frame carries every caps field Claude Code requires, and the
    /// single ESC is written only after an accepted answer: a refused attach
    /// returns an error and leaves nothing behind its frame.
    #[cfg(unix)]
    #[tokio::test]
    async fn interrupt_sends_required_attach_caps_and_escapes_only_when_accepted() {
        use std::os::unix::fs::PermissionsExt;
        use tokio::io::{AsyncBufReadExt, BufReader};

        let temp = tempfile::tempdir().expect("tempdir");
        let key_path = temp.path().join("control.key");
        std::fs::write(&key_path, "0123456789abcdef0123456789abcdef\n").expect("key");
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))
            .expect("permissions");
        for (answer, accepted) in [
            (r#"{"ok":true,"op":"attach"}"#, true),
            (
                r#"{"ok":false,"code":"EUNKNOWN","error":"malformed request"}"#,
                false,
            ),
        ] {
            let address = temp.path().join(format!("control-{accepted}.sock"));
            let listener = tokio::net::UnixListener::bind(&address).expect("bind");
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.expect("accept");
                let mut stream = BufReader::new(stream);
                let mut frame = String::new();
                stream.read_line(&mut frame).await.expect("attach frame");
                stream
                    .get_mut()
                    .write_all(format!("{answer}\n").as_bytes())
                    .await
                    .expect("answer");
                let mut after_frame = Vec::new();
                stream
                    .read_to_end(&mut after_frame)
                    .await
                    .expect("bytes after the frame");
                (
                    serde_json::from_str::<Value>(&frame).expect("frame JSON"),
                    after_frame,
                )
            });
            let endpoint = Endpoint {
                address: address.to_string_lossy().into_owned(),
                key_path: key_path.clone(),
            };

            let result = interrupt(&endpoint, "abcdef12").await;
            let (frame, after_frame) = server.await.expect("server");

            assert_eq!(frame["op"], "attach");
            assert_eq!(
                frame["caps"],
                json!({"terminal":null,"mux":null,"ssh":false,"colorLevel":0})
            );
            assert_eq!(result.is_ok(), accepted, "{result:?}");
            let expected: &[u8] = if accepted { &[0x1b] } else { &[] };
            assert_eq!(after_frame, expected);
        }
    }

    #[cfg(unix)]
    #[test]
    fn credential_validation_rejects_a_group_readable_key() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("tempdir");
        let key_path = temp.path().join("control.key");
        std::fs::write(&key_path, "0123456789abcdef0123456789abcdef\n").expect("key");
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o640))
            .expect("permissions");
        let endpoint = Endpoint {
            address: String::new(),
            key_path,
        };

        assert_eq!(
            endpoint
                .validate_credentials()
                .expect_err("insecure key")
                .kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
