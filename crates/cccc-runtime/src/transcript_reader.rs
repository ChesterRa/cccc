use crate::RuntimeError;
use crate::output::{HistoryPage, complete_utf8_prefix_len, cursor_preserving_text};
use crate::transcript_files::{HEADER_BYTES, latest_path, transcript_bounds};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

struct TranscriptSegment {
    path: PathBuf,
    start: u64,
    end: u64,
    is_latest: bool,
    modified: Option<std::time::SystemTime>,
}

pub fn read_latest_page(
    actor_dir: &Path,
    before: Option<u64>,
    limit: usize,
) -> Result<HistoryPage, RuntimeError> {
    let segments = segments(actor_dir)?;
    let (retained_start, retained_end) = retained_bounds(&segments)?;
    let requested = before.unwrap_or(retained_end);
    if requested < retained_start {
        return Ok(HistoryPage {
            data: String::new(),
            start_cursor: retained_start,
            end_cursor: retained_start,
            has_more: false,
            cursor_expired: true,
        });
    }
    let wanted_end = requested.min(retained_end);
    let wanted_start = wanted_end
        .saturating_sub(limit.max(1) as u64)
        .max(retained_start);
    let (page_start, page_end, bytes) = read_span(&segments, wanted_start, wanted_end)?;
    Ok(HistoryPage {
        data: cursor_preserving_text(&bytes),
        start_cursor: page_start,
        end_cursor: page_end,
        has_more: page_start > retained_start,
        cursor_expired: page_start > wanted_start,
    })
}

pub fn read_latest_since(
    actor_dir: &Path,
    after: u64,
    limit: usize,
) -> Result<HistoryPage, RuntimeError> {
    let segments = segments(actor_dir)?;
    let (retained_start, retained_end) = retained_bounds(&segments)?;
    let clamped_after = after.clamp(retained_start, retained_end);
    let wanted_start = next_available_cursor(&segments, clamped_after).unwrap_or(retained_end);
    let candidate_end = wanted_start
        .saturating_add(limit.max(1) as u64)
        .min(retained_end);
    let lookahead_end = candidate_end.saturating_add(3).min(retained_end);
    let (page_start, available_end, bytes) =
        read_contiguous_span(&segments, wanted_start, lookahead_end)?;
    let candidate_len = candidate_end.min(available_end).saturating_sub(page_start) as usize;
    let mut requested_len = candidate_len.min(bytes.len());
    while requested_len < bytes.len() && bytes[requested_len] & 0b1100_0000 == 0b1000_0000 {
        requested_len += 1;
    }
    let complete_len = complete_utf8_prefix_len(&bytes[..requested_len]);
    let page_end = page_start.saturating_add(complete_len as u64);
    Ok(HistoryPage {
        data: cursor_preserving_text(&bytes[..complete_len]),
        start_cursor: page_start,
        end_cursor: page_end,
        has_more: page_end < retained_end,
        cursor_expired: after < retained_start || page_start > clamped_after,
    })
}

fn segments(actor_dir: &Path) -> Result<Vec<TranscriptSegment>, RuntimeError> {
    let latest = latest_path(actor_dir)?;
    transcript_bounds(&latest)?;
    let mut segments = Vec::new();
    for entry in fs::read_dir(actor_dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "pty") {
            continue;
        }
        match transcript_bounds(&path) {
            Ok((start, end)) => segments.push(TranscriptSegment {
                modified: path.metadata().and_then(|value| value.modified()).ok(),
                is_latest: path == latest,
                path,
                start,
                end,
            }),
            Err(error) if path == latest => return Err(error.into()),
            Err(_) => {}
        }
    }
    segments.sort_by(|left, right| {
        (left.start, left.is_latest, left.modified, &left.path).cmp(&(
            right.start,
            right.is_latest,
            right.modified,
            &right.path,
        ))
    });
    let mut distinct = Vec::<TranscriptSegment>::with_capacity(segments.len());
    for segment in segments {
        if let Some(previous) = distinct.last_mut()
            && previous.start == segment.start
        {
            *previous = segment;
            continue;
        }
        distinct.push(segment);
    }
    let mut segments = distinct;
    for index in 0..segments.len().saturating_sub(1) {
        segments[index].end = segments[index].end.min(segments[index + 1].start);
    }
    if segments.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no terminal transcripts found",
        )
        .into());
    }
    Ok(segments)
}

fn retained_bounds(segments: &[TranscriptSegment]) -> Result<(u64, u64), RuntimeError> {
    let start = segments
        .iter()
        .map(|segment| segment.start)
        .min()
        .ok_or_else(|| std::io::Error::other("no terminal transcript bounds"))?;
    let end = segments
        .iter()
        .map(|segment| segment.end)
        .max()
        .ok_or_else(|| std::io::Error::other("no terminal transcript bounds"))?;
    Ok((start, end))
}

fn next_available_cursor(segments: &[TranscriptSegment], cursor: u64) -> Option<u64> {
    segments
        .iter()
        .find(|segment| segment.start < segment.end && segment.end > cursor)
        .map(|segment| cursor.max(segment.start))
}

fn read_span(
    segments: &[TranscriptSegment],
    wanted_start: u64,
    wanted_end: u64,
) -> Result<(u64, u64, Vec<u8>), RuntimeError> {
    let mut page_start = wanted_start;
    let mut cursor = wanted_start;
    let mut bytes = Vec::new();
    for segment in segments {
        if segment.end <= cursor || segment.start >= wanted_end {
            continue;
        }
        if segment.start > cursor {
            bytes.clear();
            cursor = segment.start;
            page_start = cursor;
        }
        let end = segment.end.min(wanted_end);
        if cursor < end {
            read_range_into(segment, cursor, end, &mut bytes)?;
            cursor = end;
        }
        if cursor >= wanted_end {
            break;
        }
    }
    Ok((page_start, cursor, bytes))
}

fn read_contiguous_span(
    segments: &[TranscriptSegment],
    wanted_start: u64,
    wanted_end: u64,
) -> Result<(u64, u64, Vec<u8>), RuntimeError> {
    let mut cursor = wanted_start;
    let mut bytes = Vec::new();
    for segment in segments {
        if segment.end <= cursor || segment.start >= wanted_end {
            continue;
        }
        if segment.start > cursor {
            break;
        }
        let end = segment.end.min(wanted_end);
        if cursor < end {
            read_range_into(segment, cursor, end, &mut bytes)?;
            cursor = end;
        }
        if cursor >= wanted_end {
            break;
        }
    }
    Ok((wanted_start, cursor, bytes))
}

fn read_range_into(
    segment: &TranscriptSegment,
    start: u64,
    end: u64,
    out: &mut Vec<u8>,
) -> Result<(), RuntimeError> {
    let len = usize::try_from(end.saturating_sub(start))
        .map_err(|_| std::io::Error::other("transcript read span exceeds memory limits"))?;
    if len == 0 {
        return Ok(());
    }
    let mut file = File::open(&segment.path)?;
    file.seek(SeekFrom::Start(
        HEADER_BYTES.saturating_add(start.saturating_sub(segment.start)),
    ))?;
    let base = out.len();
    let new_len = base
        .checked_add(len)
        .ok_or_else(|| std::io::Error::other("transcript read span exceeds memory limits"))?;
    out.resize(new_len, 0);
    if let Err(error) = file.read_exact(&mut out[base..]) {
        out.truncate(base);
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{read_latest_page, read_latest_since};
    use crate::transcript_files::MAGIC;
    use std::io::Write;
    use std::path::Path;

    fn write_segment(path: &Path, start: u64, data: &[u8]) {
        let mut file = std::fs::File::create(path).expect("create segment");
        file.write_all(MAGIC).expect("write magic");
        file.write_all(&start.to_le_bytes()).expect("write start");
        file.write_all(data).expect("write data");
    }

    #[test]
    fn read_latest_since_advances_across_segment_gaps_without_stalling() {
        let temp = tempfile::tempdir().expect("tempdir");
        write_segment(&temp.path().join("first.pty"), 0, b"first");
        write_segment(&temp.path().join("second.pty"), 50, b"second");
        std::fs::write(temp.path().join("latest"), b"second.pty").expect("write latest");

        let first = read_latest_since(temp.path(), 0, 10).expect("first page");
        assert_eq!(first.data, "first");
        assert_eq!(first.start_cursor, 0);
        assert_eq!(first.end_cursor, 5);
        assert!(first.has_more);
        assert!(!first.cursor_expired);

        let second = read_latest_since(temp.path(), first.end_cursor, 10).expect("second page");
        assert_eq!(second.data, "second");
        assert_eq!(second.start_cursor, 50);
        assert_eq!(second.end_cursor, 56);
        assert!(!second.has_more);
        assert!(second.cursor_expired);

        let bounded = read_latest_since(temp.path(), 0, 100).expect("bounded page");
        assert_eq!(bounded.data, "first");
        assert_eq!(bounded.start_cursor, 0);
        assert_eq!(bounded.end_cursor, 5);
        assert!(bounded.has_more);
        assert!(!bounded.cursor_expired);
    }

    #[test]
    fn read_latest_since_skips_empty_gap_segments_and_preserves_utf8_boundaries() {
        let temp = tempfile::tempdir().expect("tempdir");
        write_segment(&temp.path().join("first.pty"), 0, b"first");
        write_segment(&temp.path().join("empty.pty"), 20, b"");
        write_segment(&temp.path().join("second.pty"), 50, "你好".as_bytes());
        std::fs::write(temp.path().join("latest"), b"second.pty").expect("write latest");

        let first = read_latest_since(temp.path(), 5, 1).expect("first utf8 page");
        assert_eq!(first.data, "你");
        assert_eq!(first.start_cursor, 50);
        assert_eq!(first.end_cursor, 53);
        assert!(first.has_more);
        assert!(first.cursor_expired);

        let second = read_latest_since(temp.path(), first.end_cursor, 1).expect("second utf8 page");
        assert_eq!(second.data, "好");
        assert_eq!(second.start_cursor, 53);
        assert_eq!(second.end_cursor, 56);
        assert!(!second.has_more);
        assert!(!second.cursor_expired);
    }

    #[test]
    fn read_latest_page_with_large_segment_gap_does_not_over_allocate() {
        let temp = tempfile::tempdir().expect("tempdir");
        write_segment(&temp.path().join("first.pty"), 0, b"first");
        write_segment(&temp.path().join("second.pty"), 10_000_000_000, b"second");
        std::fs::write(temp.path().join("latest"), b"second.pty").expect("write latest");

        let page = read_latest_page(temp.path(), None, usize::MAX).expect("large gap page");
        assert_eq!(page.data, "second");
        assert_eq!(page.start_cursor, 10_000_000_000);
        assert_eq!(page.end_cursor, 10_000_000_006);
        assert!(page.has_more);
        assert!(page.cursor_expired);
    }
}
