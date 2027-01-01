use cccc_core::{HomeLayout, blobs::BlobUpload};
use futures_util::{Stream, StreamExt};
use serde_json::{Value, json};
use std::fmt::Display;
use std::path::Path;
use tokio::io::AsyncReadExt;

pub(super) const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;

/// A download error can include private URLs. Only fixed descriptions and
/// positions in the original message may be sent back to the chat.
#[derive(Debug)]
pub(super) enum DownloadError {
    TooLarge(u64, &'static str),
    Local(String),
    Http(u16),
    Failed(&'static str),
    External,
}

impl From<String> for DownloadError {
    fn from(error: String) -> Self {
        Self::Local(error)
    }
}

impl From<reqwest::Error> for DownloadError {
    fn from(error: reqwest::Error) -> Self {
        if let Some(status) = error.status() {
            Self::Http(status.as_u16())
        } else if error.is_timeout() {
            Self::Failed("timeout")
        } else {
            Self::Failed("HTTP request")
        }
    }
}

impl Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(limit, stage) => write!(f, "attachment exceeds {limit} MiB {stage}"),
            Self::Local(error) => f.write_str(error),
            Self::Failed(stage) => f.write_str(stage),
            Self::Http(code) => write!(f, "HTTP {code}"),
            Self::External => f.write_str("file hosted outside Slack"),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct ReceivedFiles {
    pub files: Vec<Value>,
    missing: Vec<(usize, DownloadError)>,
    // Links already in the text still count towards file positions on Slack.
    pub linked: usize,
}

impl From<Vec<Value>> for ReceivedFiles {
    fn from(files: Vec<Value>) -> Self {
        Self {
            files,
            ..Self::default()
        }
    }
}

impl ReceivedFiles {
    fn total(&self) -> usize {
        self.files.len() + self.missing.len() + self.linked
    }

    pub(super) fn record(&mut self, file: Result<Value, DownloadError>) {
        match file {
            Ok(file) => self.files.push(file),
            Err(error) => {
                let position = self.total() + 1;
                // Preserve the original local diagnostic for Mattermost only.
                let cause = match error {
                    DownloadError::Local(_) => DownloadError::Failed("read or storage"),
                    other => other,
                };
                tracing::warn!(position, %cause, "could not receive IM attachment");
                self.missing.push((position, cause));
            }
        }
    }

    pub(super) fn append_markers(&self, text: &mut String) {
        for (position, error) in &self.missing {
            text.push_str("\n[attachment");
            if self.total() > 1 {
                text.push_str(&format!(" {position} of {}", self.total()));
            }
            text.push_str(" not received");
            match error {
                DownloadError::TooLarge(limit, _) => text.push_str(&format!(": over {limit} MiB")),
                DownloadError::External => text.push_str(": hosted outside Slack"),
                _ => {}
            }
            text.push(']');
        }
    }

    pub(super) fn notice(&self, directed: bool) -> Option<String> {
        let ((last, _), rest) = self.missing.split_last()?;
        let subject = if self.total() == 1 {
            "the attachment".to_owned()
        } else if rest.is_empty() {
            format!("attachment {last} of {}", self.total())
        } else {
            let positions = rest
                .iter()
                .map(|(index, _)| index.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            format!("attachments {positions} and {last} of {}", self.total())
        };
        let mut body = format!("CCCC could not receive {subject}.");
        // Every file in a message uses the same bridge limit.
        if let Some(limit) = self.missing.iter().find_map(|(_, cause)| match cause {
            DownloadError::TooLarge(n, _) => Some(n),
            _ => None,
        }) {
            body.push_str(&format!(" The limit is {limit} MiB per file."));
        }
        if self.missing.iter().any(|(_, cause)| {
            matches!(
                cause,
                DownloadError::Failed(_) | DownloadError::Http(_) | DownloadError::Local(_)
            )
        }) {
            body.push_str(" Try sending it again, or check that the bot may read files.");
        }
        if self
            .missing
            .iter()
            .any(|(_, cause)| matches!(cause, DownloadError::External))
        {
            if self.total() == 1 {
                body.clear();
            } else {
                body.push(' ');
            }
            body.push_str("CCCC can't download files hosted outside Slack. To send the file itself, upload it to Slack.");
        }
        if directed {
            body.push_str(" When you resend, use /send with the same name and a short note.");
        }
        Some(body)
    }
}

/// Do not stall the next event or retry a message because the notice was lost.
pub(super) async fn notify<T, E>(platform: &str, send: impl Future<Output = Result<T, E>>) {
    match tokio::time::timeout(std::time::Duration::from_secs(5), send).await {
        Ok(Ok(_)) => {}
        Ok(Err(_)) => tracing::warn!(platform, "failed to send attachment notice"),
        Err(_) => tracing::warn!(platform, "attachment notice timed out"),
    }
}

pub(super) fn ensure_size(size: Option<u64>) -> Result<(), DownloadError> {
    validate_size(size, "before download")
}

#[derive(Debug, Clone)]
pub(super) struct AttachmentSpec {
    pub kind: String,
    pub title: String,
    pub mime_type: String,
    pub source_id: Option<String>,
}

impl AttachmentSpec {
    pub(super) fn new(
        kind: impl Into<String>,
        title: impl Into<String>,
        mime_type: impl Into<String>,
    ) -> Self {
        let title = title.into();
        let supplied_mime = mime_type.into();
        let mime_type = if supplied_mime.trim().is_empty() {
            mime_guess::from_path(&title)
                .first_or_octet_stream()
                .to_string()
        } else {
            supplied_mime
        };
        Self {
            kind: kind.into(),
            title,
            mime_type,
            source_id: None,
        }
    }

    pub(super) fn with_source_id(mut self, source_id: impl Into<String>) -> Self {
        self.source_id = Some(source_id.into());
        self
    }
}

pub(super) async fn download_response(
    home: &HomeLayout,
    group_id: &str,
    response: reqwest::Response,
    advertised_size: Option<u64>,
    spec: AttachmentSpec,
) -> Result<Value, DownloadError> {
    validate_size(advertised_size, "before download")?;
    let response = response.error_for_status()?;
    validate_size(response.content_length(), "before read")?;
    store_stream(home, group_id, response.bytes_stream(), spec).await
}

pub(super) async fn store_stream<S, B, E>(
    home: &HomeLayout,
    group_id: &str,
    stream: S,
    spec: AttachmentSpec,
) -> Result<Value, DownloadError>
where
    S: Stream<Item = Result<B, E>> + Unpin,
    B: AsRef<[u8]>,
    E: Display,
{
    Ok(finish_upload(
        stage_stream(home, group_id, stream).await?,
        spec,
    )?)
}

pub(super) async fn stage_stream<S, B, E>(
    home: &HomeLayout,
    group_id: &str,
    mut stream: S,
) -> Result<BlobUpload, DownloadError>
where
    S: Stream<Item = Result<B, E>> + Unpin,
    B: AsRef<[u8]>,
    E: Display,
{
    let mut upload = BlobUpload::new(home, group_id).map_err(|error| error.to_string())?;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| error.to_string())?;
        let chunk = chunk.as_ref();
        validate_size(
            Some(upload.bytes() as u64 + chunk.len() as u64),
            "while downloading",
        )?;
        upload
            .write_chunk(chunk)
            .map_err(|error| error.to_string())?;
    }
    Ok(upload)
}

#[cfg(test)]
pub(super) fn store_bytes(
    home: &HomeLayout,
    group_id: &str,
    bytes: &[u8],
    spec: AttachmentSpec,
) -> Result<Value, String> {
    validate_size(Some(bytes.len() as u64), "after download").map_err(|error| error.to_string())?;
    let mut upload = BlobUpload::new(home, group_id).map_err(|error| error.to_string())?;
    upload
        .write_chunk(bytes)
        .map_err(|error| error.to_string())?;
    finish_upload(upload, spec)
}

pub(super) async fn store_file(
    home: &HomeLayout,
    group_id: &str,
    path: &Path,
    advertised_size: Option<u64>,
    spec: AttachmentSpec,
) -> Result<Value, DownloadError> {
    validate_size(advertised_size, "before download")?;
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|error| error.to_string())?;
    validate_size(
        file.metadata().await.ok().map(|metadata| metadata.len()),
        "before read",
    )?;
    let mut upload = BlobUpload::new(home, group_id).map_err(|error| error.to_string())?;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .await
            .map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        validate_size(Some(upload.bytes() as u64 + read as u64), "while reading")?;
        upload
            .write_chunk(&buffer[..read])
            .map_err(|error| error.to_string())?;
    }
    Ok(finish_upload(upload, spec)?)
}

fn validate_size(size: Option<u64>, stage: &'static str) -> Result<(), DownloadError> {
    if size.is_some_and(|size| size > MAX_ATTACHMENT_BYTES) {
        Err(DownloadError::TooLarge(
            MAX_ATTACHMENT_BYTES / (1024 * 1024),
            stage,
        ))
    } else {
        Ok(())
    }
}

pub(super) fn finish_upload(upload: BlobUpload, spec: AttachmentSpec) -> Result<Value, String> {
    let mime_type = cccc_core::attachment_mime::attachment_mime_type(
        &spec.title,
        upload.head(),
        Some(&spec.mime_type),
    );
    let blob = upload.finish().map_err(|error| error.to_string())?;
    let mut attachment = json!({
        "kind": spec.kind,
        "path": blob.path,
        "title": spec.title,
        "mime_type": mime_type,
        "bytes": blob.bytes,
        "sha256": blob.sha256,
    });
    if let Some(source_id) = spec.source_id.filter(|value| !value.trim().is_empty()) {
        attachment["source_media_id"] = json!(source_id);
    }
    Ok(attachment)
}

#[cfg(test)]
mod tests {
    // Non-ASCII filenames verify parity between native byte and stream storage.
    use super::*;

    #[test]
    fn attachment_notices_use_the_bridge_limit_and_original_positions() {
        let mut files = ReceivedFiles::default();
        files.record(Ok(json!({"title":"a"})));
        assert!(files.notice(false).is_none());
        files.record(Err(DownloadError::TooLarge(50, "while downloading")));
        files.record(Ok(json!({"title":"c"})));
        assert_eq!(
            files.notice(false).as_deref(),
            Some("CCCC could not receive attachment 2 of 3. The limit is 50 MiB per file.")
        );
        let mut text = String::from("look");
        files.append_markers(&mut text);
        assert_eq!(text, "look\n[attachment 2 of 3 not received: over 50 MiB]");
        files.record(Err(DownloadError::Http(403)));
        files.record(Err(DownloadError::Local("private".into())));
        assert_eq!(
            files.notice(false).as_deref(),
            Some(
                "CCCC could not receive attachments 2, 4 and 5 of 5. The limit is 50 MiB per file. Try sending it again, or check that the bot may read files."
            )
        );
        assert_eq!(files.missing[1].1.to_string(), "HTTP 403");
        assert_eq!(files.missing[2].1.to_string(), "read or storage");
    }

    #[tokio::test]
    async fn store_stream_preserves_existing_attachment_contract() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("Home");
        let store = cccc_core::GroupStore::new(home.clone()).expect("GroupStore");
        let group = store.create("attachments", "").expect("Group").group_id;
        for source in ["remote-1", " "] {
            let spec = AttachmentSpec::new("file", "材料.txt", "").with_source_id(source);
            let expected = store_bytes(&home, &group, b"firstsecond", spec.clone())
                .expect("native byte storage");
            let stream = futures_util::stream::iter([
                Ok::<_, &str>(b"first".as_slice()),
                Ok(b"second".as_slice()),
            ]);
            let actual = store_stream(&home, &group, stream, spec)
                .await
                .expect("existing stream storage entry point");
            assert_eq!(
                actual, expected,
                "metadata, digest and source ID must match native storage"
            );
            let path =
                cccc_core::blobs::resolve(&home, &group, actual["path"].as_str().expect("path"))
                    .expect("Blob path");
            assert_eq!(std::fs::read(path).expect("content"), b"firstsecond");
        }
        assert_eq!(
            std::fs::read_dir(
                store
                    .state_dir(&group)
                    .expect("state directory")
                    .join("blobs")
            )
            .expect("Blob directory")
            .count(),
            1,
            "deduplicate identical content and leave no temporary files"
        );
    }

    #[tokio::test]
    async fn store_stream_cleans_partial_upload_on_read_and_size_errors() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("Home");
        let store = cccc_core::GroupStore::new(home.clone()).expect("GroupStore");
        let group = store.create("attachments", "").expect("Group").group_id;
        for oversize in [false, true] {
            let last = if oversize {
                Ok(vec![0; MAX_ATTACHMENT_BYTES as usize])
            } else {
                Err("read failure")
            };
            let stream = futures_util::stream::iter([Ok(vec![1]), last]);
            let error = store_stream(
                &home,
                &group,
                stream,
                AttachmentSpec::new("file", "a.bin", ""),
            )
            .await
            .expect_err("existing error contract");
            assert_eq!(
                error.to_string(),
                if oversize {
                    "attachment exceeds 10 MiB while downloading"
                } else {
                    "read failure"
                }
            );
            assert_eq!(
                std::fs::read_dir(
                    store
                        .state_dir(&group)
                        .expect("state directory")
                        .join("blobs")
                )
                .expect("Blob directory")
                .count(),
                0,
                "partial temporary content must be removed"
            );
        }
    }

    #[test]
    fn typescript_sources_from_chat_apps_are_text() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = cccc_core::GroupStore::new(home.clone())
            .expect("store")
            .create("attachments", "")
            .expect("group");
        let attachment = store_bytes(
            &home,
            &group.group_id,
            b"export const ready = true;\n",
            AttachmentSpec::new("file", "worker.mts", "video/mp2t"),
        )
        .expect("attachment");

        assert_eq!(attachment["mime_type"], "text/plain");
    }

    #[test]
    fn stores_standard_attachment_and_infers_mime_type() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = cccc_core::GroupStore::new(home.clone())
            .expect("store")
            .create("attachments", "")
            .expect("group");
        let attachment = store_bytes(
            &home,
            &group.group_id,
            b"png",
            AttachmentSpec::new("image", "photo.png", "").with_source_id("remote-1"),
        )
        .expect("attachment");

        assert_eq!(attachment["kind"], "image");
        assert_eq!(attachment["mime_type"], "image/png");
        assert_eq!(attachment["bytes"], 3);
        assert_eq!(attachment["source_media_id"], "remote-1");
    }

    #[test]
    fn rejects_oversize_bytes_before_blob_commit() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = cccc_core::GroupStore::new(home.clone())
            .expect("store")
            .create("attachments", "")
            .expect("group");
        let error = store_bytes(
            &home,
            &group.group_id,
            &vec![0; MAX_ATTACHMENT_BYTES as usize + 1],
            AttachmentSpec::new("file", "large.bin", "application/octet-stream"),
        )
        .expect_err("oversize");
        assert!(error.contains("exceeds 10 MiB"));
    }
}
