use crate::program_status::{
    Message, ProgramBlockedKind, ProgramState, ProgramStatusTracker, ReportState, parse_body,
};
use std::time::{Duration, SystemTime};

fn track(chunks: &[&[u8]]) -> ProgramStatusTracker {
    let mut tracker = ProgramStatusTracker::default();
    for chunk in chunks {
        tracker.process(chunk, SystemTime::UNIX_EPOCH);
    }
    tracker
}

fn state(chunks: &[&[u8]]) -> Option<ProgramState> {
    track(chunks).current().map(|status| status.state)
}

#[test]
fn reports_end_with_bel_or_st() {
    assert_eq!(
        state(&[b"text\x1b]7501;state=working:app=codex\x07more"]),
        Some(ProgramState::Working)
    );
    let status = track(&[b"\x1b]7501;state=idle:app=claude-code\x1b\\"])
        .current()
        .expect("status");
    assert_eq!(status.state, ProgramState::Idle);
    assert_eq!(status.app.as_deref(), Some("claude-code"));
    assert_eq!(status.reported_at, SystemTime::UNIX_EPOCH);
}

#[test]
fn the_latest_report_wins_and_carries_its_report_time() {
    let mut tracker = track(&[b"\x1b]7501;state=working\x07"]);
    let later = SystemTime::UNIX_EPOCH + Duration::from_secs(60);
    tracker.process(b"\x1b]7501;state=done\x1b\\", later);
    let status = tracker.current().expect("status");
    assert_eq!(status.state, ProgramState::Done);
    assert_eq!(status.reported_at, later);
}

#[test]
fn a_report_split_across_reads_is_assembled() {
    assert_eq!(
        state(&[b"\x1b", b"]75", b"01;state=wor", b"king\x1b", b"\\"]),
        Some(ProgramState::Working)
    );
}

#[test]
fn blocked_reports_keep_kind_progress_and_decoded_message() {
    // "Trust this folder?" in base64.
    let status = track(&[
        b"\x1b]7501;state=blocked:kind=permission:progress=040:app=antigravity:msg=VHJ1c3QgdGhpcyBmb2xkZXI/\x1b\\",
    ])
    .current()
    .expect("status");
    assert_eq!(status.state, ProgramState::Blocked);
    assert_eq!(status.kind, Some(ProgramBlockedKind::Permission));
    assert_eq!(status.progress, Some(40));
    assert_eq!(status.message.as_deref(), Some("Trust this folder?"));

    // Unpadded base64 decodes too ("Sign in required").
    let auth = track(&[b"\x1b]7501;state=blocked:kind=auth:msg=U2lnbiBpbiByZXF1aXJlZA\x07"])
        .current()
        .expect("status");
    assert_eq!(auth.kind, Some(ProgramBlockedKind::Auth));
    assert_eq!(auth.message.as_deref(), Some("Sign in required"));
}

#[test]
fn kind_and_progress_only_apply_to_their_states() {
    let status = track(&[b"\x1b]7501;state=idle:kind=auth:progress=50\x07"])
        .current()
        .expect("status");
    assert_eq!(status.kind, None);
    assert_eq!(status.progress, None);
    let over = track(&[b"\x1b]7501;state=working:progress=101\x07"])
        .current()
        .expect("status");
    assert_eq!(over.progress, None);
}

#[test]
fn malformed_reports_are_discarded() {
    let working: &[u8] = b"\x1b]7501;state=working\x07";
    for bad in [
        b"\x1b]7501;app=codex\x07".as_slice(),
        b"\x1b]7501;state=sleeping\x07",
        // Decoded control character (a newline).
        b"\x1b]7501;state=idle:msg=YQpi\x07",
        // Within the value grammar but not base64.
        b"\x1b]7501;state=idle:msg=YQ,b\x07",
        // Padding inside the text.
        b"\x1b]7501;state=idle:msg=YQ==YQ\x07",
        // An impossible base64 length.
        b"\x1b]7501;state=idle:msg=QUJDR\x07",
        b"\x1b]7501;state=idle:id=a//b\x07",
        // CAN aborts the sequence.
        b"\x1b]7501;state=idle\x18",
    ] {
        assert_eq!(
            state(&[working, bad]),
            Some(ProgramState::Working),
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
}

#[test]
fn a_sequence_over_the_cap_is_discarded_whole() {
    let mut oversize = b"\x1b]7501;state=idle:pad=".to_vec();
    oversize.extend(std::iter::repeat_n(b'a', 4096));
    oversize.push(0x07);
    assert_eq!(
        state(&[b"\x1b]7501;state=working\x07", &oversize]),
        Some(ProgramState::Working)
    );

    let mut at_cap = b"\x1b]7501;state=idle:pad=".to_vec();
    at_cap.extend(std::iter::repeat_n(b'a', 4087 - "state=idle:pad=".len()));
    at_cap.extend(b"\x1b\\");
    assert_eq!(at_cap.len(), 4096);
    assert_eq!(state(&[&at_cap]), Some(ProgramState::Idle));
}

#[test]
fn child_records_do_not_change_the_root_record() {
    assert_eq!(
        state(&[
            b"\x1b]7501;state=idle\x07",
            b"\x1b]7501;state=working:id=agents/reviewer\x07"
        ]),
        Some(ProgramState::Idle)
    );
}

#[test]
fn clear_prompt_start_and_full_reset_end_the_record() {
    let working: &[u8] = b"\x1b]7501;state=working\x07";
    assert_eq!(state(&[working, b"\x1b]7501;state=clear\x07"]), None);
    assert_eq!(state(&[working, b"$ \x1b]133;A\x07"]), None);
    assert_eq!(state(&[working, b"\x1b]133;A;cl=m\x1b\\"]), None);
    assert_eq!(state(&[working, b"\x1b", b"c"]), None);
    // Another semantic mark is not a new prompt.
    assert_eq!(
        state(&[working, b"\x1b]133;B\x07\x1b]133;AB\x07"]),
        Some(ProgramState::Working)
    );
}

#[test]
fn other_escape_sequences_and_queries_leave_the_record_alone() {
    assert_eq!(
        state(&[
            b"\x1b]7501;state=idle\x07",
            b"\x1b[31mred\x1b]0;title\x07\x1b]8;;https://x\x1b\\link\x1b]7501;?\x1b\\"
        ]),
        Some(ProgramState::Idle)
    );
}

#[test]
fn an_unterminated_osc_ends_at_the_next_escape_sequence() {
    // As in xterm, ESC that does not start ST ends the OSC.
    assert_eq!(
        state(&[b"\x1b]7501;state=working\x1b]7501;state=done\x07"]),
        Some(ProgramState::Done)
    );
}

#[test]
fn parser_matches_the_query_and_skips_malformed_pairs() {
    assert_eq!(parse_body(b" ? "), Some(Message::Query));
    let Some(Message::Report(report)) = parse_body(b"junk:state=done:BAD=x:app=co dex") else {
        panic!("report");
    };
    assert_eq!(report.state, ReportState::Set(ProgramState::Done));
    assert_eq!(report.app, None);
    assert_eq!(report.id, None);
}
