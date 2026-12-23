use super::inbound_attachments::{AttachmentSpec, download_response, ensure_size};
use cccc_core::HomeLayout;
use reqwest::Url;
use serde_json::Value;
#[cfg(test)]
use serde_json::json;

pub(super) fn has_files(event: &Value) -> bool {
    event
        .get("files")
        .and_then(Value::as_array)
        .is_some_and(|files| !files.is_empty())
}

pub(super) fn message_id(event: &Value) -> String {
    ["client_msg_id", "event_ts", "ts"]
        .into_iter()
        .find_map(|key| {
            event
                .get(key)
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_default()
        .to_owned()
}

pub(super) async fn materialize_files(
    home: &HomeLayout,
    group_id: &str,
    http: &reqwest::Client,
    bot_token: &str,
    event: &Value,
) -> Vec<Value> {
    let Some(files) = event.get("files").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut attachments = Vec::with_capacity(files.len());
    for file in files {
        match materialize_file(home, group_id, http, bot_token, file).await {
            Ok(attachment) => attachments.push(attachment),
            Err(error) => {
                let file_id = file.get("id").and_then(Value::as_str).unwrap_or("");
                tracing::warn!(%error, %file_id, "failed to download Slack attachment");
            }
        }
    }
    attachments
}

async fn materialize_file(
    home: &HomeLayout,
    group_id: &str,
    http: &reqwest::Client,
    bot_token: &str,
    file: &Value,
) -> Result<Value, String> {
    let url = hosted_url(file)?;
    download_file(home, group_id, http, bot_token, file, url).await
}

/// The download URL of a file that Slack hosts. A file added by an app, such as one on a cloud
/// drive, names a URL on any host, which must not receive the bot token:
/// https://docs.slack.dev/messaging/working-with-files/#download
fn hosted_url(file: &Value) -> Result<Url, String> {
    let url = ["url_private_download", "url_private"]
        .into_iter()
        .filter_map(|name| file.get(name).and_then(Value::as_str))
        .find(|value| !value.trim().is_empty())
        .ok_or_else(|| "Slack attachment has no private download URL".to_owned())?;
    let url = Url::parse(url).map_err(|error| error.to_string())?;
    if file.get("is_external").and_then(Value::as_bool) == Some(true)
        || file.get("mode").and_then(Value::as_str) == Some("external")
        || url.scheme() != "https"
        || url.host_str() != Some("files.slack.com")
        || url.port().is_some()
    {
        return Err("Slack does not host this attachment".into());
    }
    Ok(url)
}

async fn download_file(
    home: &HomeLayout,
    group_id: &str,
    http: &reqwest::Client,
    bot_token: &str,
    file: &Value,
    url: Url,
) -> Result<Value, String> {
    let advertised_size = file.get("size").and_then(Value::as_u64);
    ensure_size(advertised_size)?;
    // The client drops the token when a redirect leaves this host.
    let response = http
        .get(url)
        .bearer_auth(bot_token)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    let mime_type = file
        .get("mimetype")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("application/octet-stream");
    let title = file
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("file");
    let spec = AttachmentSpec::new(
        if mime_type.starts_with("image/") {
            "image"
        } else {
            "file"
        },
        title,
        mime_type,
    )
    .with_source_id(file.get("id").and_then(Value::as_str).unwrap_or_default());
    download_response(home, group_id, response, advertised_size, spec).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, http::HeaderMap, routing::get};

    #[tokio::test]
    async fn downloads_authenticated_slack_image_into_group_blob() {
        async fn download(headers: HeaderMap) -> ([(&'static str, &'static str); 1], Vec<u8>) {
            assert_eq!(
                headers
                    .get("authorization")
                    .and_then(|value| value.to_str().ok()),
                Some("Bearer token")
            );
            ([("content-type", "image/png")], b"png-bytes".to_vec())
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let url = format!("http://{}/file", listener.local_addr().expect("address"));
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/file", get(download)))
                .await
                .expect("server");
        });
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = cccc_core::GroupStore::new(home.clone())
            .expect("store")
            .create("slack", "")
            .expect("group");
        let file = json!({"id":"F1","name":"image.png","mimetype":"image/png","size":9});

        let attachment = download_file(
            &home,
            &group.group_id,
            &reqwest::Client::new(),
            "token",
            &file,
            Url::parse(&url).expect("URL"),
        )
        .await
        .expect("attachment");

        assert_eq!(attachment["kind"], "image");
        assert_eq!(attachment["title"], "image.png");
        let path = attachment["path"].as_str().expect("path");
        assert_eq!(
            std::fs::read(cccc_core::blobs::resolve(&home, &group.group_id, path).expect("blob"))
                .expect("read"),
            b"png-bytes"
        );
        server.abort();
    }

    #[tokio::test]
    async fn rejects_an_advertised_oversize_attachment_without_downloading() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let size = super::super::inbound_attachments::MAX_ATTACHMENT_BYTES + 1;
        let file = json!({"id":"F1","name":"large.bin","size":size});
        let url = Url::parse("http://127.0.0.1:1/unreachable").expect("URL");
        let http = reqwest::Client::new();
        let error = download_file(&home, "g_test", &http, "token", &file, url).await;
        assert!(error.expect_err("oversize").contains("exceeds 10 MiB"));
    }

    #[tokio::test]
    async fn never_contacts_a_host_outside_slack() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let url = format!("http://{}/file", listener.local_addr().expect("address"));
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let event = json!({"files":[
            {"id":"F1","name":"a.png","url_private":url},
            {"id":"F2","name":"b.png","mode":"external","is_external":true,"url_private":url},
        ]});
        let http = reqwest::Client::new();
        let stored = tokio::select! {
            stored = materialize_files(&home, "g_test", &http, "token", &event) => stored,
            _ = listener.accept() => panic!("the bot token left Slack"),
        };
        assert!(stored.is_empty());
    }

    #[test]
    fn accepts_only_files_hosted_by_slack() {
        // https://docs.slack.dev/messaging/working-with-files/#download
        let hosted = "https://files.slack.com/files-pri/T0123ABCD4E-F012AB3CDE4/download/hello.txt";
        let file = |url: &str| json!({"mode":"snippet","is_external":false,"url_private":url});
        assert_eq!(hosted_url(&file(hosted)).expect("hosted").as_str(), hosted);
        for url in [
            "http://files.slack.com/a",
            "https://files.slack.com.example.com/a",
            "https://files.slack.com@example.com/a",
            "https://files.slack.com:8443/a",
            "https://example.com/files.slack.com/a",
            "files.slack.com/a",
        ] {
            assert!(hosted_url(&file(url)).is_err(), "{url}");
        }
        for (name, value) in [("is_external", json!(true)), ("mode", json!("external"))] {
            let mut remote = file(hosted);
            remote[name] = value;
            assert!(hosted_url(&remote).is_err(), "{name}");
        }
    }

    #[test]
    fn extracts_stable_message_identity_and_file_presence() {
        let event = json!({"client_msg_id":"C1","event_ts":"E1","files":[{}]});
        assert_eq!(message_id(&event), "C1");
        assert!(has_files(&event));
    }
}
