use super::inbound_attachments::{AttachmentSpec, DownloadError, ReceivedFiles, download_response};
use cccc_core::HomeLayout;
use lark_channel::lark_openapi::{OpenApiClient, ReqwestOpenApiTransport};
use lark_channel::{ResourceDescriptor, ResourceType};
use serde_json::Value;

// The message resource API cannot download stickers. Retrying will not help.
fn file_resources(resources: &[ResourceDescriptor]) -> impl Iterator<Item = &ResourceDescriptor> {
    resources
        .iter()
        .filter(|resource| !matches!(resource.resource_type, ResourceType::Sticker))
}

pub(super) async fn materialize_resources(
    home: &HomeLayout,
    group_id: &str,
    http: &reqwest::Client,
    openapi: &OpenApiClient<ReqwestOpenApiTransport>,
    base_url: &str,
    resources: &[ResourceDescriptor],
) -> ReceivedFiles {
    let mut result = ReceivedFiles::default();
    let mut resources = file_resources(resources).peekable();
    if resources.peek().is_none() {
        return result;
    }
    let token = openapi.tenant_access_token().await;
    for resource in resources {
        let item = match &token {
            Ok(token) => {
                materialize_resource(home, group_id, http, base_url, token, resource).await
            }
            Err(_) => Err(DownloadError::Failed("Feishu authorization")),
        };
        result.record(item);
    }
    result
}

async fn materialize_resource(
    home: &HomeLayout,
    group_id: &str,
    http: &reqwest::Client,
    base_url: &str,
    token: &str,
    resource: &ResourceDescriptor,
) -> Result<Value, DownloadError> {
    let (url, spec) = resource_request(base_url, resource)
        .map_err(|_| DownloadError::Failed("Feishu resource metadata"))?;
    let response = http.get(url).bearer_auth(token).send().await?;
    download_response(home, group_id, response, None, spec).await
}

fn resource_request(
    base_url: &str,
    resource: &ResourceDescriptor,
) -> Result<(reqwest::Url, AttachmentSpec), String> {
    let message_id = required_id(Some(resource.message_id.as_str()), "message_id")?;
    let (key, spec) = match resource.resource_type {
        ResourceType::Image => {
            let key = required_id(resource.image_key.as_deref(), "image_key")?;
            (
                key,
                AttachmentSpec::new("image", "image.png", "image/png").with_source_id(key),
            )
        }
        ResourceType::File | ResourceType::Audio | ResourceType::Media => {
            let key = required_id(resource.file_key.as_deref(), "file_key")?;
            let title =
                resource
                    .file_name
                    .clone()
                    .unwrap_or_else(|| match resource.resource_type {
                        ResourceType::Audio => "audio.opus".into(),
                        ResourceType::Media => "video.mp4".into(),
                        _ => "file".into(),
                    });
            let mime_type = match resource.resource_type {
                ResourceType::Audio => "audio/opus",
                ResourceType::Media => "video/mp4",
                _ => "",
            };
            (
                key,
                AttachmentSpec::new("file", title, mime_type).with_source_id(key),
            )
        }
        ResourceType::Sticker | ResourceType::Folder | ResourceType::Unknown => {
            return Err(format!(
                "unsupported Feishu resource type: {:?}",
                resource.resource_type
            ));
        }
    };
    let mut url = reqwest::Url::parse(base_url).map_err(|error| error.to_string())?;
    url.path_segments_mut()
        .map_err(|()| "Feishu base URL cannot be a base".to_owned())?
        .clear()
        .extend([
            "open-apis",
            "im",
            "v1",
            "messages",
            message_id,
            "resources",
            key,
        ]);
    let resource_type = if matches!(resource.resource_type, ResourceType::Image) {
        "image"
    } else {
        "file"
    };
    url.query_pairs_mut().append_pair("type", resource_type);
    Ok((url, spec))
}

fn required_id<'a>(value: Option<&'a str>, name: &str) -> Result<&'a str, String> {
    let value = value
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("Feishu attachment has no {name}"))?;
    if matches!(value, "." | "..") || value.contains('/') || value.contains('\\') {
        return Err(format!("invalid Feishu {name}"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stickers_are_neither_downloaded_nor_counted_as_missing_files() {
        let item = |resource_type| ResourceDescriptor {
            message_id: "om_1".into(),
            resource_type,
            file_key: Some("key".into()),
            image_key: None,
            file_name: None,
            duration_ms: None,
        };
        let resources = [item(ResourceType::Sticker), item(ResourceType::File)];
        assert_eq!(file_resources(&resources[..1]).count(), 0);
        let files: Vec<_> = file_resources(&resources).collect();
        assert_eq!(files.len(), 1);
        assert!(matches!(files[0].resource_type, ResourceType::File));
    }

    #[test]
    fn builds_message_resource_download_request() {
        let resource = ResourceDescriptor {
            message_id: "om_1".into(),
            resource_type: ResourceType::File,
            file_key: Some("file_1".into()),
            image_key: None,
            file_name: Some("report.pdf".into()),
            duration_ms: None,
        };
        let (url, spec) = resource_request("https://open.feishu.cn", &resource).expect("request");
        assert_eq!(
            url.as_str(),
            "https://open.feishu.cn/open-apis/im/v1/messages/om_1/resources/file_1?type=file"
        );
        assert_eq!(spec.title, "report.pdf");
        assert_eq!(spec.mime_type, "application/pdf");
    }

    #[test]
    fn builds_image_download_request() {
        let resource = ResourceDescriptor {
            message_id: "om_1".into(),
            resource_type: ResourceType::Image,
            file_key: None,
            image_key: Some("img_1".into()),
            file_name: None,
            duration_ms: None,
        };
        let (url, spec) =
            resource_request("https://open.larksuite.com", &resource).expect("request");
        assert_eq!(
            url.as_str(),
            "https://open.larksuite.com/open-apis/im/v1/messages/om_1/resources/img_1?type=image"
        );
        assert_eq!(spec.kind, "image");
    }

    #[test]
    fn rejects_invalid_message_and_resource_ids() {
        for bad in [
            "",
            "   ",
            ".",
            "..",
            "om_1/extra",
            "om_1\\extra",
            "../other",
        ] {
            let bad_message = ResourceDescriptor {
                message_id: bad.into(),
                resource_type: ResourceType::File,
                file_key: Some("file_1".into()),
                image_key: None,
                file_name: None,
                duration_ms: None,
            };
            assert!(
                resource_request("https://open.feishu.cn", &bad_message).is_err(),
                "message_id={bad:?}"
            );

            let bad_key = ResourceDescriptor {
                message_id: "om_1".into(),
                resource_type: ResourceType::Image,
                file_key: None,
                image_key: Some(bad.into()),
                file_name: None,
                duration_ms: None,
            };
            assert!(
                resource_request("https://open.feishu.cn", &bad_key).is_err(),
                "image_key={bad:?}"
            );
        }
    }
}
