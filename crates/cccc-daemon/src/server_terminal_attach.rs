use anyhow::{Result, anyhow};
use cccc_contracts::{DaemonRequest, DaemonResponse, RunnerKind, group_terminal};
use cccc_core::{GroupStore, HomeLayout};
use cccc_runtime::{TerminalAttachMode, TerminalAttachment, TerminalInput};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::watch;

const OUTPUT_PAGE_BYTES: usize = 64 * 1024;
const INPUT_WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const OUTPUT_WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub(crate) async fn handle<S>(
    mut stream: BufReader<S>,
    home: HomeLayout,
    request: DaemonRequest,
    shutdown: watch::Receiver<bool>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if request.op == group_terminal::ATTACH_OP && crate::ops::group_terminal::uses_owner(&home) {
        return crate::session_owner::runtime::proxy_group_terminal(
            &mut stream,
            &home,
            &request,
            shutdown,
        )
        .await;
    }
    if request.op == "term_attach"
        && crate::session_owner::runtime::proxy_attachment(&mut stream, &request, shutdown.clone())
            .await?
    {
        return Ok(());
    }
    handle_guarded(stream, home, request, shutdown, None).await
}

pub(crate) type AdmissionGuard = std::sync::Arc<dyn Fn() -> bool + Send + Sync>;

pub(crate) async fn handle_guarded<S>(
    mut stream: BufReader<S>,
    home: HomeLayout,
    request: DaemonRequest,
    shutdown: watch::Receiver<bool>,
    guard: Option<AdmissionGuard>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let prepare_guard = guard.clone();
    let size_updates = request.op == "term_attach";
    let group_input = request.op == group_terminal::ATTACH_OP;
    let group_terminal_generation = group_input
        .then(|| crate::dispatch::string_arg(&request, "generation"))
        .flatten();
    let attachment = match tokio::task::spawn_blocking(move || {
        if prepare_guard.as_ref().is_some_and(|guard| !guard()) {
            return Err(DaemonResponse::failure(
                "stale_epoch",
                "terminal controller was replaced",
            ));
        }
        let attachment = prepare(&home, &request)?;
        if prepare_guard.as_ref().is_some_and(|guard| !guard()) {
            return Err(DaemonResponse::failure(
                "stale_epoch",
                "terminal controller was replaced",
            ));
        }
        Ok(attachment)
    })
    .await?
    {
        Ok(attachment) => attachment,
        Err(response) => {
            write_response(stream.get_mut(), &response).await?;
            return Ok(());
        }
    };
    send_attachment(
        stream,
        attachment,
        shutdown,
        guard,
        size_updates,
        group_terminal_generation,
    )
    .await
}

pub(crate) async fn send_attachment<S>(
    mut stream: BufReader<S>,
    mut attachment: TerminalAttachment,
    mut shutdown: watch::Receiver<bool>,
    guard: Option<AdmissionGuard>,
    size_updates: bool,
    group_terminal_generation: Option<String>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let group_input = group_terminal_generation.is_some();
    let mut response = attach_response(&attachment, size_updates);
    if let Some(generation) = group_terminal_generation {
        response.result.remove("actor_id");
        response
            .result
            .insert("group_id".into(), json!(attachment.actor_id()));
        response
            .result
            .insert("generation".into(), json!(generation));
    }
    write_response(stream.get_mut(), &response).await?;

    let input = attachment.input();
    let (read, write) = tokio::io::split(stream);
    tokio::select! {
        result = pump_output(write, &mut attachment, OUTPUT_WRITE_TIMEOUT) => result,
        result = pump_input_guarded(read, input, INPUT_WRITE_TIMEOUT, guard, group_input) => result,
        changed = shutdown.changed() => {
            changed.ok();
            Ok(())
        }
    }
}

fn prepare(
    home: &HomeLayout,
    request: &DaemonRequest,
) -> Result<TerminalAttachment, DaemonResponse> {
    if request.op == cccc_contracts::group_terminal::ATTACH_OP {
        let (group, generation) = crate::ops::group_terminal::attach_target(home, request)
            .map_err(|error| DaemonResponse::failure(error.code, error.message))?;
        return crate::ops::group_terminal::attach_local(&group, &generation, request)
            .map_err(|error| DaemonResponse::failure(error.code, error.message));
    }
    if request.op == "voice_secretary_terminal_attach" {
        return crate::ops::voice_secretary::terminal::attach(home, request)
            .map_err(|error| DaemonResponse::failure(error.code, error.message));
    }
    let group_id = non_blank(request, "group_id")
        .ok_or_else(|| DaemonResponse::failure("missing_group_id", "missing group_id"))?;
    let actor_id = non_blank(request, "actor_id")
        .ok_or_else(|| DaemonResponse::failure("missing_actor_id", "missing actor_id"))?;
    let store = GroupStore::new(home.clone())
        .map_err(|error| DaemonResponse::failure("daemon_error", error.to_string()))?;
    let group = store.load(&group_id).map_err(|_| {
        DaemonResponse::failure("group_not_found", format!("group not found: {group_id}"))
    })?;
    let actor = cccc_core::actors::find(&group, &actor_id).ok_or_else(|| {
        DaemonResponse::failure("actor_not_found", format!("actor not found: {actor_id}"))
    })?;
    let runtime_headless = crate::ops::local_headless::structured_state(&group_id, &actor_id)
        .is_some_and(|owner| owner["running"] == true && owner["runner"] == "headless");
    if (runtime_headless
        || actor.runner == RunnerKind::Headless
        || crate::ops::actor_runtime::is_structured(actor))
        && !crate::ops::actor_runtime::has_primary_pty(&group_id, &actor_id)
        && !crate::ops::local_headless::has_managed_pty(&group_id, actor)
    {
        let mut response = DaemonResponse::failure(
            "not_pty_actor",
            "terminal attach is only available for PTY actors",
        );
        if let Some(error) = response.error.as_mut() {
            error.details.insert("runner".into(), json!(actor.runner));
            error
                .details
                .insert("runner_effective".into(), json!("headless"));
        }
        return Err(response);
    }

    let mode = if non_blank(request, "mode").is_some_and(|mode| mode.eq_ignore_ascii_case("viewer"))
    {
        TerminalAttachMode::Viewer
    } else {
        TerminalAttachMode::Control
    };
    if mode == TerminalAttachMode::Control {
        crate::ops::local_headless::ensure_viewer(&group_id, &actor_id)
            .map_err(|error| DaemonResponse::failure("runtime_error", error.to_string()))?;
    }
    let takeover = mode == TerminalAttachMode::Control
        && request
            .args
            .get("takeover")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let since = request.args.get("since").and_then(|value| match value {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    });
    // The runtime applies this size while holding the same session lock used
    // to register the writer and capture its initial output.
    let initial_size = (mode == TerminalAttachMode::Control && takeover)
        .then(|| requested_size(request))
        .flatten();
    let snapshot_requested = non_blank(request, "bootstrap").as_deref() == Some("snapshot_v1");
    let attached = match (snapshot_requested, initial_size) {
        (true, Some((cols, rows))) => cccc_runtime::attach_with_snapshot_and_size(
            &group_id, &actor_id, mode, takeover, since, cols, rows,
        ),
        (true, None) => {
            cccc_runtime::attach_with_snapshot(&group_id, &actor_id, mode, takeover, since)
        }
        (false, Some((cols, rows))) => {
            cccc_runtime::attach_with_size(&group_id, &actor_id, mode, takeover, since, cols, rows)
        }
        (false, None) => cccc_runtime::attach(&group_id, &actor_id, mode, takeover, since),
    };
    attached.map_err(runtime_error)
}

fn runtime_error(error: cccc_runtime::RuntimeError) -> DaemonResponse {
    match error {
        cccc_runtime::RuntimeError::NotFound(_, _)
        | cccc_runtime::RuntimeError::NotRunning(_, _) => {
            DaemonResponse::failure("actor_not_running", "actor is not running")
        }
        other => DaemonResponse::failure("runtime_error", other.to_string()),
    }
}

fn attach_response(attachment: &TerminalAttachment, size_updates: bool) -> DaemonResponse {
    let mut result = json!({
        "group_id": attachment.group_id(),
        "actor_id": attachment.actor_id(),
        "attachment_id": attachment.attachment_id(),
        "terminal_mode": attachment.mode().as_str(),
        "terminal_writable": attachment.terminal_writable(),
        "writer_replaced": attachment.writer_replaced(),
        "terminal_response_owner": "server_v1",
        "replay_cursor": attachment.replay_cursor(),
        "replay_end_cursor": attachment.replay_end_cursor(),
    });
    if size_updates {
        result["terminal_size_updates"] = json!(true);
    }
    let mut initial = json!({
        "kind": attachment.initial_output_kind().as_str(),
        "bytes": attachment.initial_output_bytes(),
        "cursor": attachment.replay_end_cursor(),
    });
    if let Some((cols, rows)) = attachment.snapshot_size() {
        initial["cols"] = json!(cols);
        initial["rows"] = json!(rows);
    }
    result["initial_output"] = initial;
    DaemonResponse::success(result.as_object().cloned().unwrap_or_default())
}

async fn write_bounded<W>(
    write: &mut W,
    data: &[u8],
    timeout: std::time::Duration,
    stalled_message: &'static str,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    tokio::time::timeout(timeout, async {
        write.write_all(data).await?;
        write.flush().await
    })
    .await
    .map_err(|_| anyhow::Error::msg(stalled_message))??;
    Ok(())
}

pub(crate) async fn write_response<W>(write: &mut W, response: &DaemonResponse) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    write_response_with_timeout(write, response, OUTPUT_WRITE_TIMEOUT).await
}

async fn write_response_with_timeout<W>(
    write: &mut W,
    response: &DaemonResponse,
    write_timeout: std::time::Duration,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    let mut payload = serde_json::to_vec(response)?;
    payload.push(b'\n');
    write_bounded(
        write,
        &payload,
        write_timeout,
        "terminal attach client stopped reading response",
    )
    .await
}

async fn pump_output<W>(
    mut write: W,
    attachment: &mut TerminalAttachment,
    write_timeout: std::time::Duration,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    let initial = attachment.take_initial_output();
    if !initial.data.is_empty() {
        write_bounded(
            &mut write,
            &initial.data,
            write_timeout,
            "terminal attach client stopped reading output",
        )
        .await?;
    }
    while let Some(output) = attachment.next_output(OUTPUT_PAGE_BYTES).await? {
        write_bounded(
            &mut write,
            &output.data,
            write_timeout,
            "terminal attach client stopped reading output",
        )
        .await?;
    }
    Ok(())
}

async fn pump_input_guarded<R>(
    mut read: R,
    input: TerminalInput,
    write_timeout: std::time::Duration,
    guard: Option<AdmissionGuard>,
    group_input: bool,
) -> Result<()>
where
    R: AsyncRead + Unpin,
{
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let data = if group_input {
            let Some(payload) = read_group_terminal_input(&mut read).await? else {
                return Ok(());
            };
            payload
        } else {
            let count = read.read(&mut buffer).await?;
            if count == 0 {
                return Ok(());
            }
            buffer[..count].to_vec()
        };
        let writer = input.clone();
        let guard = guard.clone();
        // A stalled write prevents reading EOF from a disconnected client.
        // End this attachment after a bounded input wait; dropping its writer
        // ownership also cancels the Linux PTY task. Do not replay partial input.
        tokio::time::timeout(
            write_timeout,
            tokio::task::spawn_blocking(move || {
                let current = || guard.as_ref().is_none_or(|guard| guard());
                if !current() {
                    return Err(cccc_runtime::RuntimeError::Io(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "terminal controller was replaced",
                    )));
                }
                writer.write_guarded(&data, current)
            }),
        )
        .await
        .map_err(|_| anyhow!("terminal input stalled"))?
        .map_err(|error| anyhow!("terminal input task failed: {error}"))??;
    }
}

async fn read_group_terminal_input<R: AsyncRead + Unpin>(read: &mut R) -> Result<Option<Vec<u8>>> {
    let mut prefix = [0_u8; 4];
    if read.read(&mut prefix[..1]).await? == 0 {
        return Ok(None);
    }
    read.read_exact(&mut prefix[1..]).await?;
    let length = u32::from_be_bytes(prefix) as usize;
    if length > group_terminal::MAX_INPUT_FRAME_BYTES {
        return Err(anyhow!("Group terminal input frame is too large"));
    }
    let mut payload = vec![0; length];
    read.read_exact(&mut payload).await?;
    Ok(Some(payload))
}

fn non_blank(request: &DaemonRequest, name: &str) -> Option<String> {
    request
        .args
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn requested_size(request: &DaemonRequest) -> Option<(u16, u16)> {
    let dimension = |name: &str, minimum: u64| {
        request
            .args
            .get(name)
            .and_then(Value::as_u64)
            .filter(|value| (minimum..=4096).contains(value))
            .and_then(|value| u16::try_from(value).ok())
    };
    Some((dimension("cols", 10)?, dimension("rows", 2)?))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn disconnected_backpressured_input_has_a_bounded_attachment_lifetime() {
        let temp = tempfile::tempdir().expect("tempdir");
        let group = "g_terminal_input_deadline";
        let actor = "peer";
        cccc_runtime::start(cccc_runtime::LaunchSpec {
            group_id: group.into(),
            actor_id: actor.into(),
            runner: RunnerKind::Pty,
            command: vec![
                "sh".into(),
                "-c".into(),
                "stty raw -echo; touch ready; sleep 30".into(),
            ],
            cwd: temp.path().into(),
            env: Default::default(),
            cols: 80,
            rows: 24,
        })
        .expect("terminal");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !temp.path().join("ready").exists() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let attachment =
            cccc_runtime::attach(group, actor, TerminalAttachMode::Control, false, None)
                .expect("attachment");
        let id = attachment.attachment_id();
        let (mut client, server) = tokio::io::duplex(64 * 1024);
        client
            .write_all(&vec![b'x'; 64 * 1024])
            .await
            .expect("buffer input");
        drop(client);
        let result = tokio::time::timeout(
            Duration::from_secs(1),
            pump_input_guarded(
                server,
                attachment.input(),
                Duration::from_millis(50),
                None,
                false,
            ),
        )
        .await;
        // The outer stream select drops this owner on the pump's error.
        drop(attachment);
        let released = !cccc_runtime::attachment_writable(group, actor, id).expect("ownership");
        cccc_runtime::stop(group, actor).expect("cleanup");
        assert!(released);
        assert_eq!(
            result
                .expect("bounded input pump")
                .expect_err("stalled input")
                .to_string(),
            "terminal input stalled"
        );
    }

    #[tokio::test]
    async fn group_terminal_input_keeps_message_boundaries() {
        let first = vec![b'p'; 20_000];
        let second = b"\x1b[D";
        let (mut writer, mut reader) = tokio::io::duplex(1024);
        let send = async {
            writer
                .write_u32(first.len() as u32)
                .await
                .expect("first frame prefix");
            writer
                .write_all(&first)
                .await
                .expect("first frame contents");
            writer
                .write_u32(second.len() as u32)
                .await
                .expect("second frame prefix");
            writer
                .write_all(second)
                .await
                .expect("second frame contents");
            writer.shutdown().await.expect("close input stream");
        };
        let receive = async {
            assert_eq!(
                read_group_terminal_input(&mut reader)
                    .await
                    .expect("read first frame"),
                Some(first.clone())
            );
            assert_eq!(
                read_group_terminal_input(&mut reader)
                    .await
                    .expect("read second frame")
                    .as_deref(),
                Some(second.as_slice())
            );
            assert!(
                read_group_terminal_input(&mut reader)
                    .await
                    .expect("read input EOF")
                    .is_none()
            );
        };
        tokio::join!(send, receive);
    }

    #[tokio::test]
    async fn group_terminal_input_rejects_incomplete_or_oversized_frames() {
        for input in [vec![0, 0], vec![0, 0, 0, 3, b'a']] {
            assert!(
                read_group_terminal_input(&mut input.as_slice())
                    .await
                    .is_err()
            );
        }
        let prefix = ((group_terminal::MAX_INPUT_FRAME_BYTES + 1) as u32).to_be_bytes();
        assert!(
            read_group_terminal_input(&mut prefix.as_slice())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn write_response_times_out_when_client_stops_reading() {
        let (client, mut server) = tokio::io::duplex(8);
        let response = DaemonResponse::failure("actor_not_running", "actor is not running");
        let result = tokio::time::timeout(
            Duration::from_secs(1),
            write_response_with_timeout(&mut server, &response, Duration::from_millis(50)),
        )
        .await;
        drop(client);
        assert_eq!(
            result
                .expect("bounded response write")
                .expect_err("stalled response write")
                .to_string(),
            "terminal attach client stopped reading response"
        );
    }

    #[tokio::test]
    async fn stalled_output_client_releases_control_attachment_ownership() {
        let temp = tempfile::tempdir().expect("tempdir");
        let group = "g_terminal_output_deadline";
        let actor = "peer";
        cccc_runtime::start(cccc_runtime::LaunchSpec {
            group_id: group.into(),
            actor_id: actor.into(),
            runner: RunnerKind::Pty,
            command: vec![
                "sh".into(),
                "-c".into(),
                "stty raw -echo; touch ready; echo xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx; sleep 30"
                    .into(),
            ],
            cwd: temp.path().into(),
            env: Default::default(),
            cols: 80,
            rows: 24,
        })
        .expect("terminal");
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while !temp.path().join("ready").exists() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let mut attachment =
            cccc_runtime::attach(group, actor, TerminalAttachMode::Control, false, None)
                .expect("attachment");
        let id = attachment.attachment_id();
        let (client, server) = tokio::io::duplex(16);
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            pump_output(server, &mut attachment, Duration::from_millis(50)),
        )
        .await;
        // The outer stream select drops this owner on the pump's error.
        drop(attachment);
        let released = !cccc_runtime::attachment_writable(group, actor, id).expect("ownership");
        cccc_runtime::stop(group, actor).expect("cleanup");
        drop(client);
        assert!(released);
        assert_eq!(
            result
                .expect("bounded output pump")
                .expect_err("stalled output")
                .to_string(),
            "terminal attach client stopped reading output"
        );
    }
}
