/// Splits a message without dropping or changing any character.
///
/// `max_chars` counts Unicode scalar values, not UTF-8 bytes. A caller can also limit the lines
/// in one chunk. A full chunk ends after its last line break, or else its last space, but not
/// in its first half (in bytes), so that chunks do not become needlessly short.
pub(super) fn split_message(text: &str, max_chars: usize, max_lines: Option<usize>) -> Vec<String> {
    let pieces = text.split_inclusive(|_| true);
    split_pieces(pieces, max_chars, max_lines)
}

/// Like `split_message`, for text already divided into pieces that must stay whole.
pub(super) fn split_pieces(
    pieces: impl Iterator<Item = impl AsRef<str>>,
    max_chars: usize,
    max_lines: Option<usize>,
) -> Vec<String> {
    let max_lines = max_lines.filter(|limit| *limit > 0);
    let mut chunks = Vec::new();
    let mut chunk = String::new();
    let (mut chars, mut lines) = (0, 1);
    // Where the chunk's last line and last word start.
    let (mut line, mut word) = (0, 0);

    for piece in pieces {
        let piece = piece.as_ref();
        let length = piece.chars().count();
        let new_line = piece == "\n";
        while !chunk.is_empty()
            && (chars + length > max_chars
                || new_line && max_lines.is_some_and(|limit| lines >= limit))
        {
            let end = [line, word]
                .into_iter()
                .find(|start| !new_line && *start > chunk.len() / 2)
                .unwrap_or(chunk.len());
            let rest = chunk.split_off(end);
            chunks.push(std::mem::replace(&mut chunk, rest));
            (chars, lines) = (chunk.chars().count(), 1);
            (line, word) = (0, word.saturating_sub(end));
        }
        chunk.push_str(piece);
        chars += length;
        if new_line {
            lines += 1;
            line = chunk.len();
        }
        if piece.chars().all(char::is_whitespace) {
            word = chunk.len();
        }
    }
    if !chunk.is_empty() {
        chunks.push(chunk);
    }
    chunks
}

pub(super) fn fits_message(text: &str, max_chars: usize, max_lines: Option<usize>) -> bool {
    text.chars().count() <= max_chars
        && max_lines.is_none_or(|limit| text.split('\n').count() <= limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_is_unicode_safe_and_lossless() {
        let text = "你好🙂abcdef";
        let chunks = split_message(text, 3, None);
        assert_eq!(chunks, ["你好🙂", "abc", "def"]);
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn a_full_chunk_ends_at_a_line_break_or_else_a_space() {
        for (text, chunks) in [
            ("one two\nthree four", ["one two\n", "three four"]),
            ("look here https://a.b/c", ["look here ", "https://a.b/c"]),
            ("a\nabcdefghijklmnop", ["a\nabcdefghijk", "lmnop"]),
            ("abcdefghijklm\nnop", ["abcdefghijklm", "\nnop"]),
        ] {
            assert_eq!(split_message(text, 13, None), chunks);
        }
        let text = "第一行 https://example.org/a 完\n第二行没有空格也很长很长\n".repeat(50);
        for limit in 1..60 {
            let chunks = split_message(&text, limit, Some(3));
            assert!(
                chunks
                    .iter()
                    .all(|chunk| fits_message(chunk, limit, Some(3)))
            );
            assert_eq!(chunks.concat(), text);
        }
    }

    #[test]
    fn split_enforces_line_limit_without_losing_newlines() {
        let text = "one\ntwo\nthree\nfour";
        let chunks = split_message(text, 100, Some(2));
        assert!(chunks.iter().all(|chunk| chunk.split('\n').count() <= 2));
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn trailing_newline_counts_as_an_additional_logical_line() {
        let text = "one\ntwo\n";
        assert!(!fits_message(text, 100, Some(2)));
        let chunks = split_message(text, 100, Some(2));
        assert!(chunks.iter().all(|chunk| chunk.split('\n').count() <= 2));
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn fit_check_counts_characters_instead_of_utf8_bytes() {
        assert!(fits_message("你好🙂", 3, None));
        assert!(!fits_message("你好🙂", 2, None));
    }
}
