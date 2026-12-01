use super::outbound_attachment::safe_filename;
use cccc_core::HomeLayout;
use image::{ColorType, DynamicImage, ImageFormat, ImageReader};
use serde_json::Value;
use std::io::{self, Cursor, Write};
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
    if raw.starts_with(b"RIFF") && raw.get(8..12) == Some(b"WEBP") {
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
    Ok(PreparedAttachment {
        raw: encode_png(&image, MAX_ATTACHMENT_BYTES as usize)?,
        title: Path::new(&title)
            .with_extension("png")
            .to_string_lossy()
            .into_owned(),
        mime: "image/png".into(),
        is_image: true,
    })
}

fn encode_png(image: &DynamicImage, limit: usize) -> Result<Vec<u8>, String> {
    let color = match image.color() {
        ColorType::Rgb8 => png::ColorType::Rgb,
        ColorType::Rgba8 => png::ColorType::Rgba,
        _ => return Err("DingTalk WebP decoder returned an unsupported color type".into()),
    };
    let mut output = PngOutput {
        bytes: Vec::new(),
        limit,
        exceeded: false,
    };
    let mut encoder = png::Encoder::new(&mut output, image.width(), image.height());
    encoder.set_color(color);
    // Stream chunks to the capped writer so we stop compressing as soon as the
    // converted attachment exceeds the upload limit.
    let result = (|| -> Result<(), png::EncodingError> {
        let mut writer = encoder.write_header()?;
        let mut stream = writer.stream_writer()?;
        stream.write_all(image.as_bytes())?;
        stream.finish()?;
        writer.finish()
    })();
    match result {
        Ok(()) => Ok(output.bytes),
        Err(_) if output.exceeded => Err("converted DingTalk PNG exceeds 10 MiB".into()),
        Err(error) => Err(format!("DingTalk PNG encoding failed: {error}")),
    }
}

struct PngOutput {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}

impl Write for PngOutput {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        if chunk.len() > self.limit - self.bytes.len() {
            self.exceeded = true;
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(chunk);
        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn validate_loaded_size(raw: &[u8]) -> Result<(), String> {
    (raw.len() as u64 <= MAX_ATTACHMENT_BYTES)
        .then_some(())
        .ok_or_else(|| "attachment exceeds 10 MiB after read".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_output_stops_at_the_upload_limit() {
        let image = DynamicImage::new_rgba8(16, 16);
        let complete = encode_png(&image, MAX_ATTACHMENT_BYTES as usize).expect("encode PNG");
        assert_eq!(
            encode_png(&image, complete.len()).expect("accept PNG at the limit"),
            complete
        );
        assert_eq!(
            encode_png(&image, complete.len() - 1).expect_err("PNG exceeds the limit by one byte"),
            "converted DingTalk PNG exceeds 10 MiB"
        );
    }

    #[test]
    fn png_output_reports_the_limit_when_a_chunk_overflows() {
        let mut noise = 1_u32;
        let pixels = image::RgbaImage::from_fn(256, 256, |_, _| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgba(noise.to_le_bytes())
        });
        assert_eq!(
            encode_png(&DynamicImage::ImageRgba8(pixels), 4 * 1024)
                .expect_err("PNG exceeds the limit during compression"),
            "converted DingTalk PNG exceeds 10 MiB"
        );
    }
}
