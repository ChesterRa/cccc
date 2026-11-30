//! OSC 7501 Program Status Protocol: a program in the terminal reports its own
//! state (idle, working, done, blocked, error) as an escape sequence in its
//! output. This module parses those reports and keeps the latest root record of
//! one PTY launch. It never infers state from any other output.
//!
//! Wire grammar ported from Orca (MIT, Copyright (c) 2026 Lovecast Inc.),
//! `src/shared/program-status/{protocol,osc-scanner}.ts`; specification:
//! <https://www.superlogical.com/rex/docs/build/program-status>.

use base64::Engine as _;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// The bytes a supporting terminal answers to the `OSC 7501 ; ?` query. The
/// explicit lists let a later-revision program see which values this terminal
/// accepts.
pub(crate) const QUERY_REPLY: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

const OSC_PREFIX: &[u8] = b"7501;";
const PROMPT_START: &[u8] = b"133;A";
/// The whole sequence is capped at 4096 bytes; `ESC ] 7501 ;` and `ESC \`
/// take 9 of them.
const MAX_BODY_BYTES: usize = 4087;
/// Longest OSC payload (between `ESC ]` and its terminator) worth buffering.
const MAX_PAYLOAD_BYTES: usize = OSC_PREFIX.len() + MAX_BODY_BYTES;
const MAX_KEY_BYTES: usize = 16;
const MAX_APP_BYTES: usize = 32;
const MAX_MSG_ENCODED: usize = 2732;
const MAX_MSG_DECODED: usize = 2048;
const MAX_TITLE_ENCODED: usize = 256;
const MAX_TITLE_DECODED: usize = 192;
const MAX_ID_LENGTH: usize = 128;
const MAX_ID_DEPTH: usize = 8;
const MAX_ID_SEGMENT: usize = 32;

/// What a program last reported about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

/// Why a blocked program waits for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramBlockedKind {
    Permission,
    Question,
    Auth,
}

/// The latest root record a program reported in the current PTY launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramStatus {
    pub state: ProgramState,
    /// Only for `blocked`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ProgramBlockedKind>,
    /// 0-100, only for `working` and `blocked`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Decoded single-line message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Wall-clock time CCCC read the report.
    pub reported_at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReportState {
    Set(ProgramState),
    Clear,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    /// `None` addresses the root record.
    pub(crate) id: Option<String>,
    pub(crate) state: ReportState,
    pub(crate) kind: Option<ProgramBlockedKind>,
    pub(crate) progress: Option<u8>,
    pub(crate) app: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Message {
    Query,
    Report(Report),
}

/// True when an OSC payload (between `ESC ]` and its terminator) is the
/// capability query `7501;?`.
pub(crate) fn is_query_payload(payload: &[u8]) -> bool {
    payload
        .strip_prefix(OSC_PREFIX)
        .is_some_and(|body| body.trim_ascii() == b"?")
}

fn is_value_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b',' | b'+' | b'/' | b'=' | b'-')
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'+' | b'-')
}

fn valid_id(id: &str) -> bool {
    if id.len() > MAX_ID_LENGTH {
        return false;
    }
    let segments = id.split('/').collect::<Vec<_>>();
    segments.len() <= MAX_ID_DEPTH
        && segments.iter().all(|segment| {
            (1..=MAX_ID_SEGMENT).contains(&segment.len()) && segment.bytes().all(is_name_byte)
        })
}

/// Decoded single-line text, or `None` when the whole report must be dropped.
fn decode_text(encoded: &str, max_decoded: usize) -> Option<String> {
    let unpadded = encoded.trim_end_matches('=');
    if encoded.len() - unpadded.len() > 2
        || !unpadded
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
        || unpadded.len() % 4 == 1
    {
        return None;
    }
    let engine = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_padding_mode(DecodePaddingMode::RequireNone)
            .with_decode_allow_trailing_bits(true),
    );
    let bytes = engine.decode(unpadded).ok()?;
    if bytes.len() > max_decoded {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    (!text
        .chars()
        .any(|ch| ch <= '\u{1f}' || ('\u{7f}'..='\u{9f}').contains(&ch)))
    .then_some(text)
}

fn parse_state(value: &str) -> Option<ReportState> {
    Some(match value {
        "idle" => ReportState::Set(ProgramState::Idle),
        "working" => ReportState::Set(ProgramState::Working),
        "done" => ReportState::Set(ProgramState::Done),
        "blocked" => ReportState::Set(ProgramState::Blocked),
        "error" => ReportState::Set(ProgramState::Error),
        "clear" => ReportState::Clear,
        _ => return None,
    })
}

fn parse_kind(value: &str) -> Option<ProgramBlockedKind> {
    Some(match value {
        "permission" => ProgramBlockedKind::Permission,
        "question" => ProgramBlockedKind::Question,
        "auth" => ProgramBlockedKind::Auth,
        _ => return None,
    })
}

fn parse_progress(value: &str) -> Option<u8> {
    let digits = value.trim_start_matches('0');
    let digits = if digits.is_empty() && !value.is_empty() {
        "0"
    } else {
        digits
    };
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u8>().ok().filter(|value| *value <= 100)
}

/// Parse the body between `OSC 7501 ;` and its terminator. `None` means the
/// sequence is ignored (no state, malformed id, a broken limit).
pub(crate) fn parse_body(body: &[u8]) -> Option<Message> {
    if body.len() > MAX_BODY_BYTES {
        return None;
    }
    let body = std::str::from_utf8(body).ok()?;
    if body.trim() == "?" {
        return Some(Message::Query);
    }
    let mut state = None;
    let mut id = None;
    let mut kind = None;
    let mut progress = None;
    let mut app = None;
    let mut title = None;
    let mut message = None;
    for pair in body.split(':') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        // A broken cap voids the whole report, even if a valid duplicate follows.
        if key.len() > MAX_KEY_BYTES
            || (key == "app" && value.len() > MAX_APP_BYTES)
            || (key == "msg" && value.len() > MAX_MSG_ENCODED)
            || (key == "title" && value.len() > MAX_TITLE_ENCODED)
            || (key == "id" && !valid_id(value))
        {
            return None;
        }
        // Malformed pairs are skipped; the rest of the report still applies.
        if key.is_empty()
            || !key.bytes().all(|byte| byte.is_ascii_lowercase())
            || !value.bytes().all(is_value_byte)
        {
            continue;
        }
        match key {
            "msg" => message = Some(decode_text(value, MAX_MSG_DECODED)?),
            "title" => title = Some(decode_text(value, MAX_TITLE_DECODED)?),
            "state" => state = Some(value),
            "id" => id = Some(value),
            "kind" => kind = Some(value),
            "progress" => progress = Some(value),
            "app" => app = Some(value),
            _ => {}
        }
    }
    let state = parse_state(state?)?;
    let live = matches!(
        state,
        ReportState::Set(ProgramState::Working | ProgramState::Blocked)
    );
    Some(Message::Report(Report {
        id: id.map(str::to_owned),
        kind: (state == ReportState::Set(ProgramState::Blocked))
            .then(|| kind.and_then(parse_kind))
            .flatten(),
        progress: live.then(|| progress.and_then(parse_progress)).flatten(),
        app: app
            .filter(|app| !app.is_empty() && app.bytes().all(is_name_byte))
            .map(str::to_owned),
        title: title.filter(|text| !text.is_empty()),
        message: message.filter(|text| !text.is_empty()),
        state,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StreamEvent {
    Message(Message),
    /// A new shell prompt (`OSC 133 ; A`) or a full reset (`ESC c`): the
    /// program that reported has ended.
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanState {
    Ground,
    Escape,
    Osc,
    OscEscape,
    Discard,
    DiscardEscape,
}

/// Stateful scanner over one PTY output stream. Sequences may be split across
/// reads. It only observes; it never alters the stream.
#[derive(Debug)]
pub(crate) struct Scanner {
    state: ScanState,
    payload: Vec<u8>,
}

impl Default for Scanner {
    fn default() -> Self {
        Self {
            state: ScanState::Ground,
            payload: Vec::new(),
        }
    }
}

fn may_become_relevant(payload: &[u8]) -> bool {
    [OSC_PREFIX, b"133;".as_slice()]
        .iter()
        .any(|marker| marker.starts_with(payload) || payload.starts_with(marker))
}

impl Scanner {
    pub(crate) fn process(&mut self, data: &[u8]) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        let mut index = 0;
        while index < data.len() {
            if self.state == ScanState::Ground {
                match data[index..].iter().position(|byte| *byte == 0x1b) {
                    Some(offset) => index += offset,
                    None => break,
                }
            }
            self.advance(data[index], &mut events);
            index += 1;
        }
        events
    }

    fn advance(&mut self, byte: u8, events: &mut Vec<StreamEvent>) {
        match self.state {
            ScanState::Ground => {
                if byte == 0x1b {
                    self.state = ScanState::Escape;
                }
            }
            ScanState::Escape => match byte {
                b']' => {
                    self.payload.clear();
                    self.state = ScanState::Osc;
                }
                b'c' => {
                    events.push(StreamEvent::Reset);
                    self.state = ScanState::Ground;
                }
                0x1b => {}
                _ => self.state = ScanState::Ground,
            },
            ScanState::Osc => match byte {
                0x07 => self.finish(events),
                0x1b => self.state = ScanState::OscEscape,
                // CAN and SUB abort the sequence.
                0x18 | 0x1a => self.reset(),
                _ => {
                    if self.payload.len() >= MAX_PAYLOAD_BYTES {
                        self.payload.clear();
                        self.state = ScanState::Discard;
                        return;
                    }
                    self.payload.push(byte);
                    if self.payload.len() <= OSC_PREFIX.len() && !may_become_relevant(&self.payload)
                    {
                        self.payload.clear();
                        self.state = ScanState::Discard;
                    }
                }
            },
            ScanState::OscEscape => {
                // As in xterm, an ESC that does not start ST still ends the
                // sequence, and then begins the next one.
                self.finish(events);
                if byte != b'\\' {
                    self.state = ScanState::Escape;
                    self.advance(byte, events);
                }
            }
            ScanState::Discard => match byte {
                0x07 | 0x18 | 0x1a => self.reset(),
                0x1b => self.state = ScanState::DiscardEscape,
                _ => {}
            },
            ScanState::DiscardEscape => {
                if byte == b'\\' {
                    self.reset();
                } else {
                    self.state = ScanState::Escape;
                    self.advance(byte, events);
                }
            }
        }
    }

    fn finish(&mut self, events: &mut Vec<StreamEvent>) {
        let payload = std::mem::take(&mut self.payload);
        self.state = ScanState::Ground;
        if let Some(body) = payload.strip_prefix(OSC_PREFIX) {
            if let Some(message) = parse_body(body) {
                events.push(StreamEvent::Message(message));
            }
        } else if payload
            .strip_prefix(PROMPT_START)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(b";"))
        {
            events.push(StreamEvent::Reset);
        }
    }

    fn reset(&mut self) {
        self.payload.clear();
        self.state = ScanState::Ground;
    }
}

/// The root record of one PTY launch, updated from its output.
#[derive(Debug, Default)]
pub(crate) struct ProgramStatusTracker {
    scanner: Scanner,
    current: Option<ProgramStatus>,
}

impl ProgramStatusTracker {
    pub(crate) fn process(&mut self, data: &[u8], now: SystemTime) {
        for event in self.scanner.process(data) {
            match event {
                StreamEvent::Reset => self.current = None,
                StreamEvent::Message(Message::Query) => {}
                // Child records do not describe the program itself.
                StreamEvent::Message(Message::Report(report)) if report.id.is_some() => {}
                StreamEvent::Message(Message::Report(report)) => {
                    self.current = match report.state {
                        ReportState::Clear => None,
                        ReportState::Set(state) => Some(ProgramStatus {
                            state,
                            kind: report.kind,
                            progress: report.progress,
                            app: report.app,
                            title: report.title,
                            message: report.message,
                            reported_at: now,
                        }),
                    };
                }
            }
        }
    }

    pub(crate) fn current(&self) -> Option<ProgramStatus> {
        self.current.clone()
    }

    pub(crate) fn clear(&mut self) {
        self.current = None;
    }
}
