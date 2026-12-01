use super::*;
use image::{ExtendedColorType, ImageEncoder, ImageFormat};

fn webp_fixture() -> (Vec<u8>, Vec<u8>) {
    let pixels = vec![255, 0, 0, 255, 0, 255, 0, 128];
    let mut bytes = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
        .encode(&pixels, 2, 1, ExtendedColorType::Rgba8)
        .expect("encode synthetic WebP");
    (bytes, pixels)
}

#[tokio::test]
async fn webp_attachment_is_sent_as_a_real_png_without_changing_the_source_blob() {
    let (_temp, sender, mut requests, mut uploads) = test_sender(ServerMode::Success).await;
    let (webp, pixels) = webp_fixture();
    let blob = cccc_core::blobs::store(&sender.home, &sender.group_id, &webp).expect("blob");
    let report = sender
        .send_attachments(
            &[target("2", "cid-group", "")],
            &[json!({"path":blob.path,"title":"overview.webp","mime_type":"image/webp"})],
        )
        .await;

    assert_eq!(report.delivered_targets, 1);
    assert!(report.failures.is_empty());
    // Only the external media boundary is fake; preparation and HTTP send are real.
    let upload = uploads.recv().await.expect("media upload");
    assert_eq!(upload.file_type, "image");
    assert_eq!(upload.filename, "overview.png");
    assert_eq!(upload.mime, "image/png");
    assert!(upload.raw.starts_with(b"\x89PNG\r\n\x1a\n"));
    let decoded = image::load_from_memory_with_format(&upload.raw, ImageFormat::Png)
        .expect("valid PNG")
        .into_rgba8();
    assert_eq!(decoded.dimensions(), (2, 1));
    assert_eq!(decoded.into_raw(), pixels);
    let (_, _, payload) = requests.recv().await.expect("OpenAPI send");
    assert_eq!(payload["msgKey"], "sampleImageMsg");
    assert_eq!(payload["msgParam"], r#"{"photoURL":"@media"}"#);
    let original = cccc_core::blobs::resolve(&sender.home, &sender.group_id, &blob.path)
        .expect("original blob");
    assert_eq!(std::fs::read(original).expect("read source"), webp);
}

#[tokio::test]
async fn invalid_webp_fails_before_upload_or_message_send() {
    let (_temp, sender, mut requests, mut uploads) = test_sender(ServerMode::Success).await;
    let blob = cccc_core::blobs::store(
        &sender.home,
        &sender.group_id,
        b"RIFF\x06\x00\x00\x00WEBPxx",
    )
    .expect("blob");
    let report = sender
        .send_attachments(
            &[target("2", "cid-group", "")],
            &[json!({"path":blob.path,"title":"broken.webp","mime_type":"image/webp"})],
        )
        .await;

    assert_eq!(report.delivered_targets, 0);
    assert!(report.failed_chat_ids.contains("cid-group"));
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].stage, "prepare");
    assert!(report.failures[0].error.contains("WebP decode failed"));
    assert!(uploads.try_recv().is_err());
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn non_webp_with_webp_filename_keeps_its_original_bytes() {
    let (_temp, sender, _requests, mut uploads) = test_sender(ServerMode::Success).await;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[255, 0, 0, 255], 1, 1, ExtendedColorType::Rgba8)
        .expect("encode synthetic PNG");
    let blob = cccc_core::blobs::store(&sender.home, &sender.group_id, &png).expect("blob");
    let report = sender
        .send_attachments(
            &[target("2", "cid-group", "")],
            &[json!({"path":blob.path,"title":"overview.webp","mime_type":"image/png"})],
        )
        .await;

    assert_eq!(report.delivered_targets, 1);
    assert!(report.failures.is_empty());
    let upload = uploads.recv().await.expect("media upload");
    assert_eq!(upload.raw, png);
    assert_eq!(upload.filename, "overview.webp");
    assert_eq!(upload.mime, "image/png");
}
