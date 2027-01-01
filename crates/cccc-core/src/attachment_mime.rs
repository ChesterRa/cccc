//! The content type CCCC records for a message attachment.
//!
//! A file name alone can mislead. `.ts`, `.mts` and `.cts` are TypeScript
//! sources far more often than MPEG transport streams, yet the usual tables,
//! and browsers, call them video, so the page offered a player for source
//! code. For those names the first bytes decide.

use std::path::Path;

/// How many leading bytes [`attachment_mime_type`] needs to decide.
pub const SNIFF_BYTES: usize = 512;

/// MPEG transport stream packet and sync byte. Camera `.mts` files (M2TS)
/// put a 4-byte timestamp before each packet.
const TS_PACKET: usize = 188;
const M2TS_PACKET: usize = 192;
const TS_SYNC: u8 = 0x47;

/// The content type to record for a file named `file_name` whose content
/// starts with `head`. `declared` is the type a browser sent with an upload;
/// for other names it is kept as sent, and without it the name decides.
pub fn attachment_mime_type(file_name: &str, head: &[u8], declared: Option<&str>) -> String {
    if has_typescript_name(file_name) {
        let sniffed = if looks_like_text(head) {
            "text/plain"
        } else if is_transport_stream(head) {
            "video/mp2t"
        } else {
            "application/octet-stream"
        };
        return sniffed.to_owned();
    }
    match declared.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => value.to_owned(),
        None => mime_guess::from_path(file_name)
            .first_or_octet_stream()
            .essence_str()
            .to_owned(),
    }
}

fn has_typescript_name(file_name: &str) -> bool {
    Path::new(file_name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["ts", "mts", "cts"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// UTF-8 without NUL bytes. A character cut off by the end of the sample
/// still counts as text.
fn looks_like_text(head: &[u8]) -> bool {
    if head.contains(&0) {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        Err(error) => error.error_len().is_none(),
    }
}

/// Three packets in a row start with the sync byte.
fn is_transport_stream(head: &[u8]) -> bool {
    let packets = |offset: usize, stride: usize| {
        (0..3).all(|index| head.get(offset + index * stride) == Some(&TS_SYNC))
    };
    packets(0, TS_PACKET) || packets(4, M2TS_PACKET)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transport_stream(offset: usize, stride: usize) -> Vec<u8> {
        let mut bytes = vec![0_u8; offset + 3 * stride];
        for index in 0..3 {
            bytes[offset + index * stride] = TS_SYNC;
        }
        bytes
    }

    #[test]
    fn typescript_sources_are_text() {
        let source = b"export const total = (items: number[]) => items.length;\n";
        for name in ["app.ts", "worker.mts", "config.cts", "types.d.ts", "APP.TS"] {
            assert_eq!(
                attachment_mime_type(name, source, None),
                "text/plain",
                "{name}"
            );
        }
        // What browsers send for these names does not win over the content.
        assert_eq!(
            attachment_mime_type("worker.mts", source, Some("video/mp2t")),
            "text/plain"
        );
        assert_eq!(
            attachment_mime_type("app.ts", source, Some("text/vnd.trolltech.linguist")),
            "text/plain"
        );
        assert_eq!(attachment_mime_type("empty.ts", b"", None), "text/plain");
    }

    #[test]
    fn a_character_cut_at_the_end_of_the_sample_is_still_text() {
        // 512 = 170 three-byte characters and two bytes of the next one.
        let mut head = "合计".repeat(200).into_bytes();
        head.truncate(SNIFF_BYTES);
        assert!(std::str::from_utf8(&head).is_err());
        assert_eq!(attachment_mime_type("sum.ts", &head, None), "text/plain");
    }

    #[test]
    fn transport_streams_stay_video() {
        assert_eq!(
            attachment_mime_type("capture.ts", &transport_stream(0, TS_PACKET), None),
            "video/mp2t"
        );
        assert_eq!(
            attachment_mime_type("camera.MTS", &transport_stream(4, M2TS_PACKET), None),
            "video/mp2t"
        );
    }

    #[test]
    fn other_binary_content_is_a_download() {
        let mut binary = vec![0_u8; 64];
        binary[0] = TS_SYNC;
        assert_eq!(
            attachment_mime_type("blob.ts", &binary, None),
            "application/octet-stream"
        );
    }

    #[test]
    fn other_names_keep_the_declared_type_or_the_name_table() {
        assert_eq!(
            attachment_mime_type("notes.txt", b"hi", Some("text/plain;charset=utf-8")),
            "text/plain;charset=utf-8"
        );
        assert_eq!(
            attachment_mime_type("frame.png", b"\x89PNG", None),
            "image/png"
        );
        assert_eq!(attachment_mime_type("clip.mp4", b"", None), "video/mp4");
        assert_eq!(
            attachment_mime_type("archive", b"", Some("  ")),
            "application/octet-stream"
        );
    }
}
