use super::outbound_attachment::safe_filename;
use cccc_core::HomeLayout;
use image::{ImageFormat, ImageReader};
use serde_json::Value;
use std::io::Cursor;
use std::path::Path;

pub(super) const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
const MAX_WEBP_DECODE_ALLOCATION: u64 = 64 * 1024 * 1024;

pub(super) struct PreparedAttachment {
    pub(super) raw: Vec<u8>,
    pub(super) title: String,
    pub(super) mime: String,
    pub(super) is_image: bool,
}

pub(super) async fn prepare_attachment(
    home: &HomeLayout,
    group_id: &str,
    value: &Value,
) -> Result<PreparedAttachment, String> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "attachment path is missing".to_owned())?;
    let path =
        cccc_core::blobs::resolve(home, group_id, relative).map_err(|error| error.to_string())?;
    if path.metadata().map_err(|error| error.to_string())?.len() > MAX_ATTACHMENT_BYTES {
        return Err("attachment exceeds 10 MiB before read".into());
    }
    let raw = tokio::fs::read(&path)
        .await
        .map_err(|error| error.to_string())?;
    validate_loaded_size(&raw)?;
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .and_then(safe_filename)
        .or_else(|| path.file_name().and_then(|name| name.to_str()))
        .unwrap_or("file")
        .to_owned();
    let mime = value
        .get("mime_type")
        .and_then(Value::as_str)
        .filter(|mime| !mime.trim().is_empty())
        .or_else(|| mime_guess::from_path(&path).first_raw())
        .unwrap_or("application/octet-stream")
        .to_owned();
    let webp = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("image/webp")
        || Path::new(&title)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("webp"))
        || (raw.starts_with(b"RIFF") && raw.get(8..12) == Some(b"WEBP"));
    if webp {
        // Decoding/compressing images must not block the IM event loop.
        return tokio::task::spawn_blocking(move || webp_to_png(raw, title))
            .await
            .map_err(|_| "DingTalk WebP conversion did not complete".to_owned())?;
    }
    Ok(PreparedAttachment {
        raw,
        title,
        is_image: mime.starts_with("image/"),
        mime,
    })
}

fn webp_to_png(raw: Vec<u8>, title: String) -> Result<PreparedAttachment, String> {
    let mut reader = ImageReader::with_format(Cursor::new(raw), ImageFormat::WebP);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_WEBP_DECODE_ALLOCATION);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|error| format!("DingTalk WebP decode failed: {error}"))?;
    let mut output = Cursor::new(Vec::new());
    image
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|error| format!("DingTalk PNG encoding failed: {error}"))?;
    let raw = output.into_inner();
    // A small compressed WebP can become a larger PNG; keep the same upload cap.
    validate_loaded_size(&raw)?;
    Ok(PreparedAttachment {
        raw,
        title: Path::new(&title)
            .with_extension("png")
            .to_string_lossy()
            .into_owned(),
        mime: "image/png".into(),
        is_image: true,
    })
}

pub(super) fn validate_loaded_size(raw: &[u8]) -> Result<(), String> {
    (raw.len() as u64 <= MAX_ATTACHMENT_BYTES)
        .then_some(())
        .ok_or_else(|| "attachment exceeds 10 MiB after read".into())
}
