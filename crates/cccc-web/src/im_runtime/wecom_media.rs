use super::inbound_attachments::DownloadError;
use super::wecom_client::{
    UPLOAD_MEDIA_CHUNK, UPLOAD_MEDIA_FINISH, UPLOAD_MEDIA_INIT, WecomClient,
};
use aes::Aes256;
use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::NoPadding};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use md5::{Digest, Md5};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};
use std::time::Duration;

const CHUNK_SIZE: usize = 512 * 1024;
const MAX_CHUNKS: usize = 100;
const MAX_DOWNLOAD_BYTES: usize = 50 * 1024 * 1024;
const MEDIA_TIMEOUT: Duration = Duration::from_secs(60);

pub(super) struct DownloadedMedia {
    pub bytes: Vec<u8>,
    pub filename: String,
}

impl WecomClient {
    pub(super) async fn upload_media(
        &self,
        bytes: &[u8],
        media_type: &str,
        filename: &str,
    ) -> Result<String, String> {
        if bytes.is_empty() {
            return Err("WeCom media payload is empty".into());
        }
        let total_chunks = bytes.len().div_ceil(CHUNK_SIZE);
        if total_chunks > MAX_CHUNKS {
            return Err(format!(
                "WeCom media exceeds the {} MiB upload limit",
                CHUNK_SIZE * MAX_CHUNKS / 1024 / 1024
            ));
        }
        let filename = safe_filename(filename);
        let md5 = format!("{:x}", Md5::digest(bytes));
        let init = self
            .send_command(
                UPLOAD_MEDIA_INIT,
                None,
                json!({
                    "type":media_type,
                    "filename":filename,
                    "total_size":bytes.len(),
                    "total_chunks":total_chunks,
                    "md5":md5
                }),
                MEDIA_TIMEOUT,
            )
            .await?;
        let upload_id = init
            .pointer("/body/upload_id")
            .and_then(Value::as_str)
            .ok_or_else(|| "WeCom media upload init returned no upload_id".to_owned())?;

        for (chunk_index, chunk) in bytes.chunks(CHUNK_SIZE).enumerate() {
            let body = json!({
                "upload_id":upload_id,
                "chunk_index":chunk_index,
                "base64_data":STANDARD.encode(chunk)
            });
            let mut last_error = String::new();
            for attempt in 0..=2 {
                match self
                    .send_command(UPLOAD_MEDIA_CHUNK, None, body.clone(), MEDIA_TIMEOUT)
                    .await
                {
                    Ok(_) => {
                        last_error.clear();
                        break;
                    }
                    Err(error) => {
                        last_error = error;
                        if attempt < 2 {
                            tokio::time::sleep(Duration::from_millis(500 * (attempt + 1))).await;
                        }
                    }
                }
            }
            if !last_error.is_empty() {
                return Err(format!(
                    "WeCom media chunk {chunk_index} failed after retries: {last_error}"
                ));
            }
        }

        let finish = self
            .send_command(
                UPLOAD_MEDIA_FINISH,
                None,
                json!({"upload_id":upload_id}),
                MEDIA_TIMEOUT,
            )
            .await?;
        finish
            .pointer("/body/media_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "WeCom media upload finish returned no media_id".to_owned())
    }
}

pub(super) async fn download_file(
    url: &str,
    aes_key: Option<&str>,
) -> Result<DownloadedMedia, DownloadError> {
    download_file_with_limit(url, aes_key, MAX_DOWNLOAD_BYTES).await
}

async fn download_file_with_limit(
    url: &str,
    aes_key: Option<&str>,
    max_bytes: usize,
) -> Result<DownloadedMedia, DownloadError> {
    let parsed =
        reqwest::Url::parse(url).map_err(|_| DownloadError::Failed("invalid WeCom media URL"))?;
    if parsed.scheme() != "https" && !cfg!(test) {
        return Err(DownloadError::Failed(
            "WeCom media download URL must use HTTPS",
        ));
    }
    let mut response = reqwest::Client::new()
        .get(parsed.clone())
        .timeout(MEDIA_TIMEOUT)
        .send()
        .await?
        .error_for_status()?;
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes as u64)
    {
        return Err(DownloadError::TooLarge(
            (MAX_DOWNLOAD_BYTES / (1024 * 1024)) as u64,
            "while downloading",
        ));
    }
    let header_filename = response
        .headers()
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|value| value.to_str().ok())
        .and_then(content_disposition_filename);
    let mut raw = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > max_bytes.saturating_sub(raw.len()) {
            return Err(DownloadError::TooLarge(
                (MAX_DOWNLOAD_BYTES / (1024 * 1024)) as u64,
                "while downloading",
            ));
        }
        raw.extend_from_slice(&chunk);
    }
    let bytes = match aes_key.map(str::trim).filter(|value| !value.is_empty()) {
        Some(key) => {
            decrypt_media(&raw, key).map_err(|_| DownloadError::Failed("WeCom media decryption"))?
        }
        None => raw,
    };
    let filename = header_filename
        .or_else(|| {
            parsed
                .path_segments()
                .and_then(|mut segments| segments.next_back())
                .map(|value| percent_decode_str(value).decode_utf8_lossy().into_owned())
                .filter(|value| !value.is_empty())
        })
        .unwrap_or_else(|| "file".into());
    Ok(DownloadedMedia {
        bytes,
        filename: safe_filename(&filename),
    })
}

pub(super) fn decrypt_media(encrypted: &[u8], aes_key: &str) -> Result<Vec<u8>, String> {
    if encrypted.is_empty() {
        return Err("WeCom encrypted media is empty".into());
    }
    let key = decode_aes_key(aes_key)?;
    let iv = &key[..16];
    let mut buffer = encrypted.to_vec();
    let decrypted = cbc::Decryptor::<Aes256>::new_from_slices(&key, iv)
        .map_err(|error| format!("invalid WeCom AES key: {error}"))?
        .decrypt_padded_mut::<NoPadding>(&mut buffer)
        .map_err(|error| format!("WeCom media decrypt failed: {error}"))?;
    let padding = usize::from(*decrypted.last().ok_or("WeCom decrypted media is empty")?);
    if padding == 0
        || padding > 32
        || padding > decrypted.len()
        || decrypted[decrypted.len() - padding..]
            .iter()
            .any(|byte| usize::from(*byte) != padding)
    {
        return Err("invalid WeCom media PKCS#7 padding".into());
    }
    Ok(decrypted[..decrypted.len() - padding].to_vec())
}

fn decode_aes_key(value: &str) -> Result<Vec<u8>, String> {
    let value = value.trim();
    if value.len() == 32 {
        return Ok(value.as_bytes().to_vec());
    }
    let padded = match value.len() % 4 {
        0 => value.to_owned(),
        remainder => format!("{value}{}", "=".repeat(4 - remainder)),
    };
    let decoded = STANDARD
        .decode(padded)
        .map_err(|error| format!("invalid WeCom media AES key: {error}"))?;
    if decoded.len() != 32 {
        return Err(format!(
            "invalid WeCom media AES key length: {}",
            decoded.len()
        ));
    }
    Ok(decoded)
}

fn safe_filename(value: &str) -> String {
    let value = value.trim().replace(['/', '\\'], "_");
    if value.is_empty() {
        "file".into()
    } else {
        value.chars().take(120).collect()
    }
}

fn content_disposition_filename(value: &str) -> Option<String> {
    let mut fallback = None;
    for part in value.split(';').skip(1) {
        let Some((key, raw_value)) = part.trim().split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let trimmed = raw_value.trim().trim_matches('"');
        if key == "filename*" {
            let encoded = trimmed.split_once("''").map_or(trimmed, |(_, rest)| rest);
            let decoded = percent_decode_str(encoded).decode_utf8_lossy().into_owned();
            if !decoded.trim().is_empty() {
                return Some(decoded);
            }
        } else if key == "filename" && fallback.is_none() {
            let decoded = percent_decode_str(trimmed).decode_utf8_lossy().into_owned();
            if !decoded.trim().is_empty() {
                fallback = Some(decoded);
            }
        }
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::{BlockEncryptMut, block_padding::NoPadding};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn decrypts_wecom_media_with_32_byte_pkcs7_padding() {
        let key = b"12345678901234567890123456789012";
        let plain = b"plain attachment bytes";
        let padding = 32 - plain.len() % 32;
        let mut padded = plain.to_vec();
        padded.extend(std::iter::repeat_n(padding as u8, padding));
        let mut encrypted = padded.clone();
        let length = encrypted.len();
        cbc::Encryptor::<Aes256>::new_from_slices(key, &key[..16])
            .expect("cipher")
            .encrypt_padded_mut::<NoPadding>(&mut encrypted, length)
            .expect("encrypt");
        assert_eq!(
            decrypt_media(&encrypted, std::str::from_utf8(key).expect("key")).expect("decrypt"),
            plain
        );
    }

    #[test]
    fn extracts_content_disposition_filenames() {
        assert_eq!(
            content_disposition_filename("attachment; filename*=UTF-8''report%20final.pdf"),
            Some("report final.pdf".into())
        );
    }

    #[tokio::test]
    async fn downloads_media_and_uses_content_disposition_filename() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).await.expect("request");
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Disposition: attachment; filename*=UTF-8''photo%20one.png\r\n\r\nimage",
                )
                .await
                .expect("response");
        });
        let media = download_file(&format!("http://{address}/opaque"), None)
            .await
            .expect("download");
        assert_eq!(media.bytes, b"image");
        assert_eq!(media.filename, "photo one.png");
        server.await.expect("server");
    }

    #[test]
    fn strips_quotes_and_prefers_extended_content_disposition_filename() {
        assert_eq!(
            content_disposition_filename("attachment; filename=\"report.pdf\""),
            Some("report.pdf".into())
        );
        assert_eq!(
            content_disposition_filename(
                "attachment; filename=\"fallback.pdf\"; filename*=UTF-8''final%20report.pdf"
            ),
            Some("final report.pdf".into())
        );
        assert_eq!(
            content_disposition_filename("attachment; filename=\"\""),
            None
        );
    }

    #[tokio::test]
    async fn rejects_oversized_chunked_download_while_streaming() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).await;
            let _ = stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n",
                )
                .await;
            // The response stays open, so a client that reads to the end
            // before checking its limit would still be waiting here.
            let _ = released.await;
            let _ = stream.write_all(b"0\r\n\r\n").await;
        });
        let error = tokio::time::timeout(
            Duration::from_secs(10),
            download_file_with_limit(&format!("http://{address}/stream"), None, 8),
        )
        .await
        .expect("the limit applies before the response ends")
        .err()
        .expect("oversized stream must fail");
        assert!(matches!(error, DownloadError::TooLarge(50, _)));
        let _ = release.send(());
        server.await.expect("server");
    }

    #[tokio::test]
    async fn accepts_a_chunked_download_that_reaches_the_limit_exactly() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let address = listener.local_addr().expect("address");
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).await;
            let _ = stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n5\r\ndefgh\r\n0\r\n\r\n",
                )
                .await;
        });
        let media = download_file_with_limit(&format!("http://{address}/stream"), None, 8)
            .await
            .expect("a body at the limit is accepted");
        assert_eq!(media.bytes, b"abcdefgh");
        server.await.expect("server");
    }
}
