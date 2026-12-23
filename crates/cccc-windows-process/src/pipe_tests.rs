use super::pipe::{BlockingClient, User, client_left, client_pid, connect, serve};
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn name() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!(
        r"\\.\pipe\cccc-pipe-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn handles() -> u32 {
    let mut count = 0;
    // SAFETY: the pseudo handle is always valid; `count` is writable.
    let read = unsafe {
        windows_sys::Win32::System::Threading::GetProcessHandleCount(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            &mut count,
        )
    };
    assert_ne!(read, 0, "count handles");
    count
}

/// Starts at once, before anyone waits for it.
fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = T> {
    let task = tokio::task::spawn_blocking(work);
    async move { task.await.expect("blocking client") }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_clients_exchange_frames_and_each_side_is_identified() {
    let name = name();
    let server = serve(&name, true).expect("claim the name");
    let client_name = name.clone();
    let client = blocking(move || {
        BlockingClient::connect(&client_name, std::process::id(), Duration::from_secs(5))
    });
    let (connected, client) = tokio::join!(server.connect(), client);
    connected.expect("accept");
    let mut client = client.expect("connect");
    let mut server = server;
    assert_eq!(
        client_pid(&server).expect("client process"),
        std::process::id()
    );
    assert_eq!(
        User::of_process(client_pid(&server).expect("client process")).expect("its user"),
        User::current().expect("this user")
    );
    let sent = blocking(move || client.write_all(b"question\n").map(|()| client));
    let mut frame = [0; 9];
    server.read_exact(&mut frame).await.expect("read the frame");
    assert_eq!(&frame, b"question\n");
    let mut client = sent.await.expect("write the frame");
    server.write_all(b"answer\n").await.expect("reply");
    let answer = blocking(move || {
        let mut answer = [0; 7];
        client.read_exact(&mut answer).map(|()| answer)
    });
    assert_eq!(&answer.await.expect("read the reply"), b"answer\n");

    let next = serve(&name, false).expect("another instance");
    let (accepted, stream) = tokio::join!(next.connect(), connect(&name, std::process::id()));
    accepted.expect("accept the asynchronous client");
    drop(stream.expect("asynchronous client"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_owner_cannot_claim_the_same_name() {
    let name = name();
    let _first = serve(&name, true).expect("claim the name");
    assert!(serve(&name, true).is_err(), "the name is taken");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_reply_arrives_although_the_server_closes_at_once() {
    let name = name();
    for size in [20usize, 60_000, 900_000] {
        let server = serve(&name, true).expect("claim the name");
        let client_name = name.clone();
        let reader = blocking(move || {
            let mut client =
                BlockingClient::connect(&client_name, std::process::id(), Duration::from_secs(5))?;
            std::thread::sleep(Duration::from_millis(300));
            let mut all = Vec::new();
            client.read_to_end(&mut all).map(|_| all)
        });
        let writer = async {
            server.connect().await.expect("accept");
            let mut server = server;
            server.write_all(&vec![b'x'; size]).await.expect("reply");
            server.flush().await.expect("flush");
            drop(server);
        };
        let ((), read) = tokio::join!(writer, reader);
        assert_eq!(
            read.expect("read to the end").len(),
            size,
            "reply of {size} bytes"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_or_stuck_owner_ends_at_the_deadline_without_leaks() {
    let name = name();
    let limit = Duration::from_millis(200);
    let mut before = 0;
    for round in 0..60 {
        let server = serve(&name, true).expect("claim the name");
        let client_name = name.clone();
        let client = blocking(move || {
            let mut client =
                BlockingClient::connect(&client_name, std::process::id(), limit).expect("connect");
            let started = Instant::now();
            let error = if round % 2 == 0 {
                let mut byte = [0; 1];
                client.read(&mut byte).expect_err("nobody answers")
            } else {
                // Far more than the pipe buffers, and nobody reads it.
                client
                    .write_all(&vec![b'x'; 4_000_000])
                    .expect_err("nobody reads")
            };
            assert_eq!(error.kind(), ErrorKind::WouldBlock);
            assert!(started.elapsed() < Duration::from_secs(3), "bounded");
        });
        let (accepted, ()) = tokio::join!(server.connect(), client);
        accepted.expect("accept");
        drop(server);
        if round == 9 {
            before = handles();
        }
    }
    let after = handles();
    assert!(after <= before + 8, "handles grew from {before} to {after}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_owner_that_stops_accepting_is_busy_and_a_missing_one_is_not_found() {
    let name = name();
    let _server = serve(&name, true).expect("claim the name");
    let client_name = name.clone();
    blocking(move || {
        let limit = Duration::from_millis(300);
        let _waiting = BlockingClient::connect(&client_name, std::process::id(), limit)
            .expect("the one instance");
        let started = Instant::now();
        let error = BlockingClient::connect(&client_name, std::process::id(), limit)
            .err()
            .expect("no free instance");
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
        assert!(started.elapsed() < Duration::from_secs(3), "bounded");
        let missing =
            BlockingClient::connect(&(client_name + "-missing"), std::process::id(), limit)
                .err()
                .expect("no such owner");
        assert_eq!(missing.kind(), ErrorKind::NotFound);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_leaves_before_accept_does_not_block_the_next_one() {
    let name = name();
    let server = serve(&name, true).expect("claim the name");
    let client_name = name.clone();
    blocking(move || {
        drop(
            BlockingClient::connect(&client_name, std::process::id(), Duration::from_secs(5))
                .expect("connect"),
        );
    })
    .await;
    if let Err(error) = server.connect().await {
        assert!(client_left(&error), "unexpected accept failure: {error}");
        server.disconnect().expect("reuse the instance");
        let (accepted, client) = tokio::join!(server.connect(), connect(&name, std::process::id()));
        accepted.expect("accept the next client");
        drop(client.expect("next client"));
    }
}

#[test]
fn a_link_is_opened_itself_and_files_keep_their_identity() {
    let directory = tempfile::tempdir().expect("private directory");
    let path = directory.path().join("owner.lock");
    std::fs::write(&path, b"").expect("create");
    let identity = |path: &std::path::Path| {
        super::file_identity(&std::fs::File::open(path).expect("open")).expect("identity")
    };
    let first = identity(&path);
    assert_eq!(first, identity(&path));
    let held = std::fs::File::open(&path).expect("keep the first file");
    std::fs::rename(&path, directory.path().join("moved")).expect("move it away");
    std::fs::write(&path, b"").expect("replace it");
    assert_ne!(first, identity(&path));
    drop(held);
}

#[test]
fn a_running_logon_session_is_alive_and_an_unknown_one_has_ended() {
    let sessions = super::Logon::of_this_user().expect("sessions of this user");
    eprintln!("sessions of this user: {}", sessions.len());
    for session in &sessions {
        assert!(!session.ended());
        // The ID was reused after a restart.
        assert!(
            super::Logon {
                time: session.time - 1,
                ..*session
            }
            .ended()
        );
    }
    assert!(
        super::Logon {
            id: 0x7fff_ffff_ffff_fff0,
            time: 1
        }
        .ended()
    );
}

#[test]
fn a_private_directory_admits_only_this_user_and_windows() {
    let parent = tempfile::tempdir().expect("private directory");
    let path = parent.path().join("nested").join("owner");
    super::private_directory(&path).expect("create it");
    let user = User::current().expect("this user").text().expect("its SID");
    // Windows writes some accounts, such as the built-in administrator, by an
    // alias instead of their SID, so it words the expected rules as well.
    let expected = access_text(
        super::pipe::Private::new(&format!("D:PAI(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)"))
            .expect("expected rules")
            .0,
    );
    assert_eq!(access_list(&path), expected);
    std::fs::write(path.join("address.json"), b"{}").expect("write inside it");
    // A directory left open to others is restricted again.
    std::fs::create_dir(parent.path().join("open")).expect("an ordinary directory");
    super::private_directory(&parent.path().join("open")).expect("restrict it");
    assert_eq!(access_list(&parent.path().join("open")), expected);
    super::private_directory(&path).expect("restricting twice is harmless");
    assert_eq!(
        std::fs::read(path.join("address.json")).expect("readable"),
        b"{}"
    );
    assert!(super::private_directory(&path.join("address.json")).is_err());
}

fn access_list(path: &std::path::Path) -> String {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    let name = path
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let mut descriptor = null_mut();
    // SAFETY: a terminated name and a writable output; the allocation is read
    // before it is freed once.
    unsafe {
        assert_eq!(
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor,
            ),
            0
        );
        let value = access_text(descriptor);
        LocalFree(descriptor);
        value
    }
}

/// The access rules of a valid descriptor, as Windows words them.
fn access_text(descriptor: windows_sys::Win32::Security::PSECURITY_DESCRIPTOR) -> String {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    let (mut text, mut length) = (std::ptr::null_mut(), 0);
    // SAFETY: a valid descriptor and writable outputs; the text is read before
    // it is freed once.
    unsafe {
        assert_ne!(
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                &mut length,
            ),
            0
        );
        let value = String::from_utf16_lossy(std::slice::from_raw_parts(text, length as usize));
        LocalFree(text.cast());
        value.trim_end_matches('\0').to_owned()
    }
}
