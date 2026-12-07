//! Input that is ready in the same poll as a terminal resize reaches the interface.
//!
//! The terminal input and the resize signal are registered edge-triggered, so
//! readiness that one poll reports and the reader leaves unhandled is not
//! reported again until more input arrives: a key pressed as the window changed
//! size waited for the next key. The child here makes the resize signal and
//! then the input ready before it reads anything, so one poll reports both, in
//! the order that lost the input.

use super::Fixture;
use super::terminal::Terminal;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::Write;
use std::time::{Duration, Instant};

const CASE: &str = "CCCC_TEST_INPUT_BATCH_CASE";
const PENDING: &str = "CCCC_TEST_INPUT_BATCH_BYTES";
const RESIZED: (u16, u16) = (90, 30);
const PASTE_CHARS: usize = 1500;

#[test]
fn input_ready_with_a_resize_is_delivered() {
    if let Ok(case) = std::env::var(CASE) {
        return child(&case);
    }
    // A paste longer than one read of the terminal also has to be read to its end.
    let paste = [
        b"\x1b[200~".as_slice(),
        &[b'p'; PASTE_CHARS],
        b"\x1b[201~".as_slice(),
    ]
    .concat();
    let resize = format!("resize {}x{}", RESIZED.0, RESIZED.1);
    let mut missed = Vec::new();
    for (case, input, expected) in [
        ("key", b"x".to_vec(), "key x".to_owned()),
        ("paste", paste, format!("paste {PASTE_CHARS}")),
    ] {
        let events = run_child(case, &input);
        eprintln!("{case}: {events}");
        if !events.contains(&resize) || !events.contains(&expected) {
            missed.push(format!(
                "{case}: expected {resize} and {expected}, read {events:?}"
            ));
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("; "));
}

/// Starts this test as the child in a new terminal, resizes the terminal and
/// sends `input`, and returns the events the child read.
fn run_child(case: &str, input: &[u8]) -> String {
    let fixture = Fixture::new();
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("OS terminal");
    let mut command = CommandBuilder::new(std::env::current_exe().expect("test executable"));
    command.args([
        "--exact",
        "input_batch::input_ready_with_a_resize_is_delivered",
        "--nocapture",
    ]);
    command.env_clear();
    for (key, value) in fixture.env() {
        command.env(key, value);
    }
    command.env(CASE, case);
    command.env(PENDING, input.len().to_string());
    command.cwd(fixture.root.path());
    let mut terminal =
        Terminal::start(pair, command, fixture.home.clone(), fixture.files.on_exit());
    terminal.until("input probe ready");
    terminal.resize(PtySize {
        rows: RESIZED.1,
        cols: RESIZED.0,
        pixel_width: 0,
        pixel_height: 0,
    });
    terminal.until("input probe resize queued");
    terminal.send(input);
    terminal.until("input probe events:");
    terminal.finish();
    let text = terminal.text();
    text.lines()
        .find_map(|line| {
            line.split_once("input probe events:")
                .map(|(_, events)| events)
        })
        .expect("the child reported its events")
        .trim()
        .to_owned()
}

fn child(case: &str) {
    use crossterm::event::{self, Event, KeyCode};
    use crossterm::terminal;

    let pending: u64 = std::env::var(PENDING)
        .expect("expected input length")
        .parse()
        .expect("input length");
    terminal::enable_raw_mode().expect("raw input");
    // The first poll creates the event source, which installs its resize handler.
    let _ = event::poll(Duration::ZERO).expect("first poll");
    say("input probe ready");
    let deadline = Instant::now() + Duration::from_secs(10);
    while terminal::size().expect("terminal size") != RESIZED {
        assert!(
            Instant::now() < deadline,
            "{case}: the terminal was not resized"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // The terminal signals the resize to whichever thread it picks. Raising it
    // here runs the event source's handler before this returns, so the resize
    // is queued before the parent sends the input.
    nix::sys::signal::raise(nix::sys::signal::Signal::SIGWINCH).expect("resize signal");
    say("input probe resize queued");
    let stdin = std::io::stdin();
    loop {
        let queued = rustix::io::ioctl_fionread(&stdin).expect("queued input");
        if queued >= pending {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{case}: {queued} of {pending} bytes queued"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut events = Vec::new();
    while event::poll(Duration::from_millis(500)).expect("poll") {
        events.push(match event::read().expect("read") {
            Event::Resize(cols, rows) => format!("resize {cols}x{rows}"),
            Event::Key(key) => match key.code {
                KeyCode::Char(c) => format!("key {c}"),
                code => format!("key {code:?}"),
            },
            Event::Paste(text) => format!("paste {}", text.len()),
            other => format!("{other:?}"),
        });
    }
    terminal::disable_raw_mode().expect("restore input");
    say(&format!("input probe events: {}", events.join(", ")));
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    write!(out, "{line}\r\n").expect("child output");
    out.flush().expect("flush child output");
}
