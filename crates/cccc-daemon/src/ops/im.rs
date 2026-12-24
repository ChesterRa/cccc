use super::operation::{
    Operation,
    Policy::{Read, Write},
};
use cccc_contracts::{DaemonRequest, utc_now};
use cccc_core::im_state;
use cccc_core::{GroupStore, HomeLayout};
use serde_json::{Map, Value, json};
use std::fmt;
use std::io;

use crate::dispatch::{OpError, OpResult, object, required_arg};

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "im_status" => Operation::new(Read, status),
        "im_config" => Operation::new(Write, config),
        "im_set" => Operation::new(Write, set),
        "im_unset" => Operation::new(Write, unset),
        "im_start" => Operation::new(Write, |home, request| running(home, request, true)),
        "im_stop" => Operation::new(Write, |home, request| running(home, request, false)),
        "im_bind_chat" => Operation::new(Write, bind),
        "im_list_pending" => Operation::new(Read, |home, request| list(home, request, "pending")),
        "im_list_authorized" => {
            Operation::new(Read, |home, request| list(home, request, "authorized"))
        }
        "im_reject_pending" => Operation::new(Write, reject),
        "im_revoke_chat" => Operation::new(Write, revoke),
        _ => return None,
    })
}

fn status(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_im_arg(request, "group_id", "missing_group_id")?;
    object(status_payload(&group_id, &load(home, &group_id)?))
}

fn config(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_im_arg(request, "group_id", "missing_group_id")?;
    let value = load(home, &group_id)?;
    object(json!({"group_id":group_id,"im":im_state::public_config(&value["config"])}))
}

fn set(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_im_arg(request, "group_id", "missing_group_id")?;
    let platform = required_arg(request, "platform")?
        .trim()
        .to_ascii_lowercase();
    let mut config = im_state::canonicalize_config(&platform, &request.args)
        .ok_or_else(|| OpError::new("invalid_args", "unsupported IM platform"))?;
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let saved = im_state::update(&store, &group_id, |state| {
        // Materialize local changes only when this port owns the configuration.
        if platform == "mattermost" || web_owns_config(state.get("config")) {
            return Err(io::Error::other(WebOwnsConfig));
        }
        im_state::complete_config_update(
            &platform,
            &mut config,
            state.get("config").and_then(Value::as_object),
        )?;
        state["config"] = Value::Object(config.clone());
        state["enabled"] = Value::Bool(false);
        state["running"] = Value::Bool(false);
        state["updated_at"] = json!(utc_now());
        Ok(())
    });
    match saved {
        Ok(()) => object(json!({"group_id":group_id,"configured":true,"platform":platform})),
        Err(error)
            if error
                .get_ref()
                .is_some_and(|cause| cause.is::<WebOwnsConfig>()) =>
        {
            config.insert("group_id".into(), json!(group_id));
            let mut result = delegate_im_action(home, "set", &Value::Object(config), None)?;
            result.insert("group_id".into(), json!(group_id));
            Ok(result)
        }
        Err(error) => Err(map_state_error(error, &group_id)),
    }
}

#[derive(Debug)]
struct WebOwnsConfig;

impl fmt::Display for WebOwnsConfig {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("Web owns the IM configuration")
    }
}

impl std::error::Error for WebOwnsConfig {}

fn unset(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_im_arg(request, "group_id", "missing_group_id")?;
    let delegated = update(home, &group_id, |state| {
        if web_owns_config(state.get("config")) {
            return Ok(true);
        }
        state.clear();
        Ok(false)
    })?;
    if delegated {
        return delegate_im_action(home, "unset", &json!({"group_id":group_id}), None);
    }
    object(json!({"group_id":group_id,"configured":false}))
}

fn running(home: &HomeLayout, request: &DaemonRequest, running: bool) -> OpResult {
    let group_id = required_im_arg(request, "group_id", "missing_group_id")?;
    let current = load(home, &group_id)?;
    if running && !current.get("config").is_some_and(Value::is_object) {
        return Err(OpError::new("invalid_state", "IM bridge is not configured"));
    }
    delegate_im_action(
        home,
        if running { "start" } else { "stop" },
        &json!({"group_id":group_id}),
        Some((&group_id, &current)),
    )
}

/// An unanswered identity check alone does not mean Web stopped. Hold its
/// instance lock through the write, before any worker request has been sent.
fn record_offline(
    home: &HomeLayout,
    group_id: &str,
    previous: &Value,
    stopping: bool,
) -> Result<Option<&'static str>, OpError> {
    if !previous["config"].is_object() {
        return Ok(None);
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(home.daemon_dir().join("cccc-web.lock"))
        .map_err(OpError::io)?;
    if fs2::FileExt::try_lock_exclusive(&lock).is_err() {
        return Ok(None);
    }
    update(home, group_id, |state| {
        if state.get("config") != previous.get("config") {
            return Ok(None);
        }
        state.insert("running".into(), Value::Bool(false));
        state.insert("pid".into(), Value::Null);
        state.insert("adapter_available".into(), Value::Bool(false));
        state.insert("updated_at".into(), json!(utc_now()));
        // Only Web can change Mattermost's automatic startup setting.
        if stopping && !web_owns_config(state.get("config")) {
            state.insert("enabled".into(), Value::Bool(false));
            state.insert("last_error".into(), Value::Null);
            Ok(Some(
                "CCCC Web is not running. The bridge will not start automatically next time.",
            ))
        } else {
            Ok(Some(
                "CCCC Web is not running. Automatic startup is unchanged.",
            ))
        }
    })
}

fn web_owns_config(config: Option<&Value>) -> bool {
    config.and_then(|value| value["platform"].as_str()) == Some("mattermost")
}

fn delegate_im_action(
    home: &HomeLayout,
    action: &str,
    body: &Value,
    bridge: Option<(&str, &Value)>,
) -> OpResult {
    let Ok(binding) = crate::ops::validated_live_web_binding(home) else {
        let message = match bridge {
            Some((group_id, current)) => record_offline(home, group_id, current, action == "stop")?,
            None => None,
        };
        return Err(OpError::new(
            "adapter_unavailable",
            message.unwrap_or(
                "Could not verify CCCC Web. Check that it is running with this CCCC_HOME.",
            ),
        ));
    };
    let origin = binding.origin();
    let endpoint = format!("{origin}/api/im/{action}");
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none());
    if reqwest::Url::parse(&endpoint)
        .is_ok_and(|url| cccc_core::local_network::is_loopback_url(&url))
    {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(OpError::invalid)?;
    let mut request = client.post(endpoint).json(body);
    if let Some(bearer) = crate::ops::web_bearer(home, &origin).map_err(OpError::io)? {
        request = request.bearer_auth(bearer);
    }
    let response = match request.send() {
        Ok(response) => response,
        Err(error) if error.is_connect() => {
            return Err(OpError::new(
                "adapter_unavailable",
                format!(
                    "Could not connect to CCCC Web for IM {action}; check that CCCC is running"
                ),
            ));
        }
        Err(_) => return Err(unconfirmed(action)),
    };
    let status = response.status();
    let body = response.json::<Value>().map_err(|_| unconfirmed(action))?;
    if !status.is_success() || body.get("ok").and_then(Value::as_bool) != Some(true) {
        let message = body
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("Rust Web rejected the IM worker request");
        let code = if action == "set"
            && status == reqwest::StatusCode::BAD_REQUEST
            && body.pointer("/error/code").and_then(Value::as_str) == Some("invalid_request")
        {
            "invalid_args"
        } else {
            "adapter_unavailable"
        };
        return Err(OpError::new(code, message));
    }
    body.get("result")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| unconfirmed(action))
}

fn unconfirmed(action: &str) -> OpError {
    OpError::new(
        "adapter_unavailable",
        format!(
            "Could not confirm whether CCCC Web completed IM {action}. Check the bridge before trying again."
        ),
    )
}

fn status_payload(group_id: &str, value: &Value) -> Value {
    im_state::status_payload(group_id, value)
}
fn bind(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_im_arg(request, "group_id", "missing_group_id")?;
    let key = required_im_arg(request, "key", "missing_key")?;
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    let bound = im_state::update(&store, &group_id, |value| {
        let state = value
            .as_object_mut()
            .ok_or_else(|| io::Error::other("IM state is not an object"))?;
        let pending = array(state, "pending");
        let index = pending
            .iter()
            .position(|item| item["key"] == key)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid key"))?;
        let item = pending.remove(index);
        let chat_id = item["chat_id"].as_str().unwrap_or("").to_owned();
        let thread_value = item.get("thread_id").cloned().unwrap_or_else(|| json!(0));
        let thread_id = thread_id_value(&thread_value);
        let platform = item["platform"].as_str().unwrap_or("").to_owned();
        if chat_id.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "pending request has no chat_id",
            ));
        }

        let authorized = array(state, "authorized");
        authorized.retain(|item| !same_chat_target(item, &chat_id, &thread_id));
        authorized.push(json!({
            "chat_id":chat_id.clone(),
            "thread_id":thread_value.clone(),
            "platform":platform.clone(),
            "authorized_at":epoch_seconds(),
            "key_used":key
        }));

        let subscribers = array(state, "subscribers");
        if let Some(existing) = subscribers
            .iter_mut()
            .find(|item| same_chat_target(item, &chat_id, &thread_id))
        {
            existing["subscribed"] = Value::Bool(true);
            if existing["platform"].as_str().unwrap_or("").is_empty() {
                existing["platform"] = json!(platform.clone());
            }
        } else {
            subscribers.push(json!({
                "chat_id":chat_id.clone(),
                "thread_id":thread_value.clone(),
                "platform":platform.clone(),
                "subscribed":true,
                "verbose":false,
                "subscribed_at":utc_now(),
                "chat_title":""
            }));
        }
        Ok((chat_id, thread_value, platform))
    })
    .map_err(|error| {
        if error.kind() == io::ErrorKind::InvalidInput {
            OpError::new("invalid_key", "key not found or expired")
        } else if error.kind() == io::ErrorKind::NotFound {
            OpError::new("group_not_found", format!("group not found: {group_id}"))
        } else {
            OpError::io(error)
        }
    })?;
    object(json!({"chat_id":bound.0,"thread_id":bound.1,"platform":bound.2}))
}
fn list(home: &HomeLayout, request: &DaemonRequest, key: &str) -> OpResult {
    let group_id = required_im_arg(request, "group_id", "missing_group_id")?;
    let value = load(home, &group_id)?;
    object(json!({"group_id":group_id,key:value.get(key).cloned().unwrap_or_else(||json!([]))}))
}
fn reject(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_im_arg(request, "group_id", "missing_group_id")?;
    let key = required_im_arg(request, "key", "missing_key")?;
    let rejected = update(home, &group_id, |state| {
        let items = array(state, "pending");
        let before = items.len();
        items.retain(|item| item["key"] != key);
        Ok(items.len() != before)
    })?;
    object(json!({"group_id":group_id,"rejected":rejected}))
}
fn revoke(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let group_id = required_im_arg(request, "group_id", "missing_group_id")?;
    let chat_id = required_im_arg(request, "chat_id", "missing_chat_id")?;
    let thread_id = request
        .args
        .get("thread_id")
        .map(thread_id_value)
        .unwrap_or_default();
    let (revoked, unsubscribed) = update(home, &group_id, |state| {
        Ok(im_state::revoke_chat_target(
            state, &chat_id, &thread_id, array,
        ))
    })?;
    object(json!({"revoked":revoked,"unsubscribed":unsubscribed}))
}

fn same_chat_target(item: &Value, chat_id: &str, thread_id: &str) -> bool {
    im_state::same_chat_target(item, chat_id, thread_id)
}

fn thread_id_value(value: &Value) -> String {
    match value {
        Value::String(value) => im_state::normalize_thread_id_str(value),
        Value::Number(value) => im_state::normalize_thread_id_str(&value.to_string()),
        _ => String::new(),
    }
}

fn load(home: &HomeLayout, group_id: &str) -> Result<Value, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    im_state::load(&store, group_id).map_err(|error| map_state_error(error, group_id))
}
fn update<T>(
    home: &HomeLayout,
    group_id: &str,
    change: impl FnOnce(&mut Map<String, Value>) -> io::Result<T>,
) -> Result<T, OpError> {
    let store = GroupStore::new(home.clone()).map_err(OpError::io)?;
    im_state::update(&store, group_id, |value| {
        if !value.is_object() {
            *value = json!({});
        }
        change(value.as_object_mut().expect("IM state initialized"))
    })
    .map_err(|error| map_state_error(error, group_id))
}

fn required_im_arg(request: &DaemonRequest, name: &str, code: &str) -> Result<String, OpError> {
    request
        .args
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| OpError::new(code, format!("{name} is required")))
}

fn map_state_error(error: io::Error, group_id: &str) -> OpError {
    match error.kind() {
        io::ErrorKind::NotFound => {
            OpError::new("group_not_found", format!("group not found: {group_id}"))
        }
        io::ErrorKind::InvalidInput => OpError::invalid(error),
        _ => OpError::io(error),
    }
}

fn epoch_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |duration| duration.as_secs_f64())
}
fn array<'a>(state: &'a mut Map<String, Value>, key: &str) -> &'a mut Vec<Value> {
    let value = state.entry(key).or_insert_with(|| json!([]));
    if value.is_object() {
        let object = std::mem::take(value)
            .as_object()
            .cloned()
            .unwrap_or_default();
        *value = Value::Array(
            object
                .into_iter()
                .map(|(object_key, mut item)| {
                    let Some(fields) = item.as_object_mut() else {
                        return item;
                    };
                    if key == "pending" {
                        fields.entry("key").or_insert_with(|| json!(object_key));
                    } else {
                        let (chat_id, thread_id) = legacy_target_from_key(&object_key);
                        fields.entry("chat_id").or_insert_with(|| json!(chat_id));
                        fields.entry("thread_id").or_insert(thread_id);
                    }
                    item
                })
                .collect(),
        );
    } else if !value.is_array() {
        *value = json!([]);
    }
    value.as_array_mut().expect("array initialized")
}

fn legacy_target_from_key(key: &str) -> (String, Value) {
    key.rsplit_once(':')
        .filter(|(chat_id, thread_id)| !chat_id.is_empty() && !thread_id.is_empty())
        .map_or_else(
            || (key.to_owned(), json!(0)),
            |(chat_id, thread_id)| (chat_id.to_owned(), json!(thread_id)),
        )
}

#[cfg(test)]
mod tests {
    use super::{bind, load, map_state_error, revoke, running, set, status_payload, unset};
    use cccc_contracts::DaemonRequest;
    use cccc_core::{GroupStore, HomeLayout, im_state, settings};
    use serde_json::{Value, json};
    use std::io::{Read, Write};

    fn read_http_request(stream: &mut std::net::TcpStream) -> String {
        // Accepted sockets may inherit nonblocking mode on Windows; normalize it before reading the full HTTP request with a timeout.
        stream.set_nonblocking(false).expect("blocking request");
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(1)))
            .expect("request timeout");
        let mut bytes = [0_u8; 4096];
        let mut used = 0;
        loop {
            let count = stream.read(&mut bytes[used..]).expect("read request");
            assert!(count > 0, "incomplete or oversized fixture request");
            used += count;
            if let Some(end) = bytes[..used]
                .windows(4)
                .position(|part| part == b"\r\n\r\n")
            {
                let header = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                let length = header
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .unwrap_or("0")
                    .trim()
                    .parse::<usize>()
                    .expect("valid content length");
                if used >= end + 4 + length {
                    return String::from_utf8(bytes[..used].to_vec()).expect("request utf8");
                }
            }
        }
    }

    #[test]
    fn http_fixture_waits_for_delayed_headers_and_body() {
        for nonblocking in [false, true] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
            let address = listener.local_addr().expect("address");
            let mut client = std::net::TcpStream::connect(address).expect("connect");
            let (mut stream, _) = listener.accept().expect("accept queued connection");
            // Connect may finish before a nonblocking accept is ready. Exercise the
            // reader's socket-mode normalization without depending on handshake timing.
            stream.set_nonblocking(nonblocking).expect("mode");
            let reader = std::thread::spawn(move || read_http_request(&mut stream));
            // Connect first, then send the request in fragments; one read does not constitute a complete HTTP request.
            std::thread::sleep(std::time::Duration::from_millis(20));
            client
                .write_all(b"POST /api/im/stop HTTP/1.1\r\nContent-Length: 2\r\n\r\n")
                .expect("headers");
            std::thread::sleep(std::time::Duration::from_millis(20));
            client.write_all(b"{}").expect("body");
            assert_eq!(
                reader.join().expect("reader"),
                "POST /api/im/stop HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}"
            );
        }
    }

    #[test]
    fn binding_rejects_expired_pending_keys() {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("IM bind", "").expect("group");
        let now = chrono::Utc::now().timestamp() as f64;
        im_state::update(&store, &group.group_id, |value| {
            *value = json!({"pending":[
                {"key":"expired","chat_id":"old","created_at":0.0},
                {"key":"active","chat_id":"new","created_at":now}
            ]});
            Ok(())
        })
        .expect("state");

        let request = |key: &str| DaemonRequest {
            v: 1,
            op: "im_bind_chat".into(),
            args: json!({"group_id":group.group_id,"key":key})
                .as_object()
                .cloned()
                .expect("args"),
        };

        let error = bind(&home, &request("expired")).expect_err("expired key must fail");
        assert_eq!(error.code, "invalid_key");
        let state = im_state::load(&store, &group.group_id).expect("state");
        assert_eq!(state["pending"].as_array().expect("pending").len(), 1);
        let result = bind(&home, &request("active")).expect("active key binds");
        assert_eq!(result["chat_id"], "new");
    }

    #[test]
    fn binding_preserves_legacy_object_authorizations() {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("Legacy IM bind", "").expect("group");
        let now = chrono::Utc::now().timestamp() as f64;
        im_state::update(&store, &group.group_id, |value| {
            *value = json!({
                "authorized":{
                    "old-chat":{"platform":"telegram"}
                },
                "pending":{"active":{
                    "chat_id":"new-chat","thread_id":"1710000000.100",
                    "platform":"slack","created_at":now
                }}
            });
            Ok(())
        })
        .expect("state");
        let request = DaemonRequest {
            v: 1,
            op: "im_bind_chat".into(),
            args: json!({"group_id":group.group_id,"key":"active"})
                .as_object()
                .cloned()
                .expect("args"),
        };

        bind(&home, &request).expect("bind");

        let state = im_state::load(&store, &group.group_id).expect("state");
        let authorized = state["authorized"].as_array().expect("authorized");
        assert_eq!(authorized.len(), 2);
        assert!(authorized.iter().any(|item| item["chat_id"] == "old-chat"));
        assert!(authorized.iter().any(|item| {
            item["chat_id"] == "new-chat" && item["thread_id"] == "1710000000.100"
        }));
    }

    #[test]
    fn revoke_removes_both_authorization_and_subscription_state() {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("IM revoke", "").expect("group");
        im_state::update(&store, &group.group_id, |value| {
            *value = json!({
                "authorized":[{"chat_id":"chat-1","thread_id":0}],
                "subscribers":[{"chat_id":"chat-1","thread_id":0,"subscribed":true}]
            });
            Ok(())
        })
        .expect("state");
        let request = DaemonRequest {
            v: 1,
            op: "im_revoke_chat".into(),
            args: json!({"group_id":group.group_id,"chat_id":"chat-1"})
                .as_object()
                .cloned()
                .expect("args"),
        };

        let result = revoke(&home, &request).expect("revoke");

        assert_eq!(result["revoked"], true);
        let state = im_state::load(&store, &group.group_id).expect("state");
        assert!(
            state["authorized"]
                .as_array()
                .expect("authorized")
                .is_empty()
        );
        assert_eq!(state["subscribers"][0]["subscribed"], false);
    }

    #[test]
    fn revoke_preserves_other_legacy_object_subscriptions() {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("Legacy IM revoke", "").expect("group");
        im_state::update(&store, &group.group_id, |value| {
            *value = json!({
                "authorized":{
                    "chat-1":{"chat_id":"chat-1","thread_id":0},
                    "chat-2":{"chat_id":"chat-2","thread_id":0}
                },
                "subscribers":{
                    "chat-1":{"thread_id":0,"subscribed":true},
                    "chat-2":{"thread_id":0,"subscribed":true,"verbose":true}
                }
            });
            Ok(())
        })
        .expect("state");
        let request = DaemonRequest {
            v: 1,
            op: "im_revoke_chat".into(),
            args: json!({"group_id":group.group_id,"chat_id":"chat-1"})
                .as_object()
                .cloned()
                .expect("args"),
        };

        let result = revoke(&home, &request).expect("revoke");

        assert_eq!(result["revoked"], true);
        let state = im_state::load(&store, &group.group_id).expect("state");
        assert_eq!(state["authorized"].as_array().expect("authorized").len(), 1);
        assert_eq!(state["authorized"][0]["chat_id"], "chat-2");
        let subscribers = state["subscribers"].as_array().expect("subscribers");
        assert_eq!(subscribers.len(), 2);
        assert!(
            subscribers
                .iter()
                .any(|item| { item["chat_id"] == "chat-1" && item["subscribed"] == false })
        );
        assert!(
            subscribers
                .iter()
                .any(|item| { item["chat_id"] == "chat-2" && item["verbose"] == true })
        );
    }

    #[test]
    fn revoke_preserves_weixin_unsubscribe_tombstone() {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group = store.create("Weixin revoke", "").expect("group");
        im_state::update(&store, &group.group_id, |value| {
            *value = json!({"authorized":[{
                "chat_id":"wx-user","thread_id":0,"platform":"weixin",
                "subscribed":true,"authorization_source":"weixin_login"
            }]});
            Ok(())
        })
        .expect("state");
        let request = DaemonRequest {
            v: 1,
            op: "im_revoke_chat".into(),
            args: json!({"group_id":group.group_id,"chat_id":"wx-user"})
                .as_object()
                .cloned()
                .expect("args"),
        };

        let result = revoke(&home, &request).expect("revoke");

        assert_eq!(result["revoked"], true);
        let state = im_state::load(&store, &group.group_id).expect("state");
        assert_eq!(state["authorized"][0]["subscribed"], false);
        assert_eq!(status_payload(&group.group_id, &state)["subscribers"], 0);
    }

    #[test]
    fn daemon_config_uses_canonical_credentials_and_preserves_policy() {
        let raw = json!({
            "app_key_env":"FEISHU_APP_ID",
            "app_secret_env":"raw-secret"
        });
        let mut config = im_state::canonicalize_config("feishu", raw.as_object().expect("config"))
            .expect("platform");
        im_state::complete_config_update(
            "feishu",
            &mut config,
            json!({"files":{"enabled":false,"max_mb":7},"skip_pending_on_start":false}).as_object(),
        )
        .expect("accepted configuration");
        assert_eq!(config["feishu_app_id_env"], "FEISHU_APP_ID");
        assert_eq!(config["feishu_app_secret"], "raw-secret");
        assert_eq!(config["files"]["max_mb"], 7);
        assert!(config.get("skip_pending_on_start").is_none());
        assert!(!config.contains_key("app_key_env"));
    }

    #[test]
    fn mattermost_config_reports_site_errors_without_echoing_input() {
        for (raw, message) in [
            (
                json!({"bot_token":"test-token"}),
                "Mattermost site URL is invalid",
            ),
            (
                json!({"bot_token":"test-token","mattermost_url":"https://user:secret@mm.example.test"}),
                "Mattermost site URL is invalid",
            ),
            (
                json!({"mattermost_url":"https://mm.example.test"}),
                "missing credentials for mattermost",
            ),
        ] {
            let mut config =
                im_state::canonicalize_config("mattermost", raw.as_object().expect("object"))
                    .expect("platform");
            let error = im_state::complete_config_update("mattermost", &mut config, None)
                .map_err(|error| map_state_error(error, "group"))
                .expect_err("invalid");
            assert_eq!(error.code, "invalid_args");
            assert_eq!(error.message, message);
        }
    }

    #[test]
    fn group_and_im_ipc_responses_exclude_credentials_and_blank_save_keeps_them() {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        home.initialize().expect("initialize");
        let store = GroupStore::new(home.clone()).expect("store");
        let group_id = store.create("IM config", "").expect("group").group_id;
        store
            .mutate(&group_id, |group| {
                group.extra.insert(
                    "im".into(),
                    json!({"platform":"discord","token":"fixture-token"}),
                );
                group.extra.insert(
                    "im_bridge".into(),
                    json!({"config":{"platform":"discord","token":"legacy-fixture-token"}}),
                );
                Ok(())
            })
            .expect("seed group");
        let call = |op: &str, mut args: Value| {
            args["group_id"] = json!(group_id);
            args["by"] = json!("user");
            crate::dispatch::dispatch(
                &home,
                &DaemonRequest {
                    v: 1,
                    op: op.into(),
                    args: args.as_object().expect("arguments").clone(),
                },
            )
        };
        for (op, args) in [
            ("group_show", json!({})),
            ("group_update", json!({"title":"Updated"})),
        ] {
            let response = call(op, args);
            assert!(response.ok, "{op}: {:?}", response.error);
            let group = &response.result["group"];
            assert_eq!(group["group_id"], group_id);
            assert!(group.get("im").is_none());
            assert!(group.get("im_bridge").is_none());
        }

        let response = call("im_config", json!({}));
        assert!(response.ok);
        let config = &response.result["im"];
        assert_eq!(config["saved_secrets"], json!(["bot_token"]));
        assert!(config.get("token").is_none());
        assert!(config.get("bot_token").is_none());
        let blank = json!({"platform":"discord","bot_token":null});
        assert!(call("im_set", blank.clone()).ok);
        let state = im_state::load(&store, &group_id).expect("state");
        assert_eq!(state["config"]["bot_token"], "fixture-token");
        assert!(call("im_unset", json!({})).ok);
        let rejected = call("im_set", blank);
        assert_eq!(rejected.error.expect("invalid input").code, "invalid_args");
        assert!(im_state::load(&store, &group_id).expect("state")["config"].is_null());
    }

    #[test]
    fn bridge_actions_delegate_to_the_verified_web_worker() {
        for action in ["start", "stop"] {
            let (_temp, home, group_id, request) = bridge_request("telegram", action);
            let start = action == "start";
            let server = mock_management_web(&home, move |_| {
                Some(json!({"ok":true,"result":{"running":start}}))
            });
            let result = running(&home, &request, start).expect("delegated");
            assert_eq!(result["running"], start);
            let sent = server.join().expect("server");
            assert!(sent.starts_with(&format!("POST /api/im/{action} HTTP/1.1")));
            assert!(sent.contains(&format!("\"group_id\":\"{group_id}\"")));
        }
    }

    fn mock_management_web(
        home: &HomeLayout,
        respond: impl FnOnce(&str) -> Option<Value> + Send + 'static,
    ) -> std::thread::JoinHandle<String> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("address").port();
        cccc_core::fs::write_secret_json(
            &home.daemon_dir().join("web_runtime.json"),
            &json!({"pid":std::process::id(),"host":"127.0.0.1","port":port,
                "runtime_id":"im-test","runtime_proof_key":"im-test-key"}),
        )
        .expect("record test Web");
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
            loop {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let request = read_http_request(&mut stream);
                        if let Some(challenge) = request
                            .split_whitespace()
                            .nth(1)
                            .and_then(|path| path.strip_prefix("/api/v1/ready?challenge="))
                        {
                            let proof =
                                cccc_core::web_runtime_proof::sign("im-test-key", challenge)
                                    .expect("proof");
                            let body = json!({"ok":true,"result":{"web":"ready","runtime_id":"im-test","proof":proof}}).to_string();
                            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).expect("ready");
                            continue;
                        }
                        let Some(reply) = respond(&request) else {
                            return request;
                        };
                        let body = reply.to_string();
                        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).expect("response");
                        return request;
                    }
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(error) => panic!("expected delegated management request: {error}"),
                }
            }
        })
    }

    // The saved address can now belong to another application.
    fn unrelated_listener(home: &HomeLayout) -> std::net::TcpListener {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        listener.set_nonblocking(true).expect("nonblocking");
        let mut global = settings::load(home).expect("settings");
        global.remote_access = json!({"web_host":"127.0.0.1","web_port":listener.local_addr().expect("address").port()})
            .as_object().cloned().expect("remote access");
        settings::save(home, &global).expect("settings");
        listener
    }

    fn assert_no_request(listener: &std::net::TcpListener) {
        assert_eq!(
            listener.accept().expect_err("no connection").kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn mattermost_config_changes_delegate_complete_payload_without_local_state_writes() {
        for (from, target, leave_blank) in [
            ("telegram", "mattermost", false),
            ("mattermost", "mattermost", false),
            ("mattermost", "mattermost", true),
            ("mattermost", "slack", false),
            ("mattermost", "unset", false),
        ] {
            let temp = tempfile::tempdir().expect("temp");
            let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
            home.initialize().expect("home");
            let store = GroupStore::new(home.clone()).expect("store");
            let group_id = store.create("IM delegation", "").expect("group").group_id;
            im_state::update(&store, &group_id, |value| {
                *value = json!({"config":{"platform":from,"bot_token_env":"OLD_TOKEN","mattermost_url":"https://old.example.test"},"enabled":true,"running":true,"adapter_available":true,"pid":42,"last_error":"unchanged"});
                Ok(())
            }).expect("state");
            let before = im_state::load(&store, &group_id).expect("before");
            let expected_id = group_id.clone();
            let server = mock_management_web(&home, move |request| {
                let action = if target == "unset" { "unset" } else { "set" };
                let first_line = request.lines().next().unwrap_or_default();
                assert!(
                    request.starts_with(&format!("POST /api/im/{action} HTTP/1.1")),
                    "{from} -> {target}: {first_line}"
                );
                let payload: Value =
                    serde_json::from_str(request.split_once("\r\n\r\n").expect("body").1)
                        .expect("json");
                assert_eq!(payload["group_id"], expected_id);
                assert!(payload.get("by").is_none());
                if target != "unset" {
                    assert_eq!(payload["platform"], target);
                    assert_eq!(payload["files"]["enabled"], false);
                    if leave_blank {
                        assert!(payload.get("bot_token_env").is_none());
                        assert!(payload.get("bot_token").is_none());
                        assert_eq!(payload["mattermost_url"], "https://old.example.test");
                    } else {
                        assert_eq!(payload["bot_token_env"], "NEW_TOKEN");
                    }
                    if target == "mattermost" && !leave_blank {
                        assert_eq!(payload["mattermost_url"], "https://new.example.test/chat");
                    } else if target == "slack" {
                        assert_eq!(payload["app_token_env"], "APP_TOKEN");
                    }
                }
                Some(
                    json!({"ok":true,"result":{"group_id":expected_id,"configured":target != "unset","platform":target}}),
                )
            });
            let mut args = json!({"group_id":group_id,"by":"user","platform":target,"bot_token_env":"NEW_TOKEN","app_token_env":"APP_TOKEN","mattermost_url":"https://new.example.test/chat/","files":{"enabled":false,"max_mb":3}});
            if leave_blank {
                args["bot_token_env"] = Value::Null;
                args["mattermost_url"] = json!("https://old.example.test/");
            }
            let request = DaemonRequest {
                v: 1,
                op: "im_set".into(),
                args: args.as_object().cloned().expect("args"),
            };
            let result = if target == "unset" {
                unset(&home, &request)
            } else {
                set(&home, &request)
            }
            .expect("delegate");
            server.join().expect("server");
            assert_eq!(result["group_id"], group_id);
            assert_eq!(result["configured"], target != "unset");
            // The mock Web server only acknowledges the request; the daemon must not independently change config or runtime state.
            assert_eq!(im_state::load(&store, &group_id).expect("after"), before);
        }
    }

    #[test]
    fn rejected_bridge_actions_do_not_change_the_saved_state() {
        for platform in ["telegram", "mattermost"] {
            for action in ["start", "stop", "set", "unset"] {
                if platform == "telegram" && matches!(action, "set" | "unset") {
                    continue;
                }
                let (_temp, home, group_id, request) = bridge_request(platform, action);
                let before = load(&home, &group_id).expect("before");
                let server = mock_management_web(&home, |_| {
                    Some(json!({"ok":false,"error":{"code":"fixture","message":"Web rejected"}}))
                });
                let error = match action {
                    "set" => set(&home, &request),
                    "unset" => unset(&home, &request),
                    _ => running(&home, &request, action == "start"),
                }
                .expect_err("rejected");
                assert_eq!(error.code, "adapter_unavailable");
                assert_eq!(error.message, "Web rejected");
                let sent = server.join().expect("server");
                assert!(sent.starts_with(&format!("POST /api/im/{action} ")));
                assert_eq!(load(&home, &group_id).expect("after"), before);
            }
        }
    }

    fn bridge_request(
        platform: &str,
        action: &str,
    ) -> (tempfile::TempDir, HomeLayout, String, DaemonRequest) {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let group_id = store.create("IM failure", "").expect("group").group_id;
        let active = action != "start";
        let config = json!({"platform":platform,"bot_token_env":"TOKEN","mattermost_url":"https://mm.example.test"});
        im_state::update(&store,&group_id, |value| {
            *value = json!({"config":config,"enabled":active,"running":active,"adapter_available":active,
                "pid":active.then_some(42),"last_error":"prior"});
            Ok(())
        }).expect("initial bridge");
        let mut args = config.as_object().expect("config").clone();
        args.insert("group_id".into(), json!(group_id));
        args.insert("bot_token_env".into(), json!("NEW_TOKEN"));
        let request = DaemonRequest {
            v: 1,
            op: format!("im_{action}"),
            args,
        };
        (temp, home, group_id, request)
    }

    #[test]
    fn worker_errors_do_not_overwrite_a_web_commit() {
        for (from, to) in [
            ("mattermost", "mattermost"),
            ("mattermost", "telegram"),
            ("telegram", "mattermost"),
            ("telegram", "telegram"),
        ] {
            for action in ["start", "stop"] {
                let (_temp, home, group_id, request) = bridge_request(from, action);
                let server_home = home.clone();
                let server_group = group_id.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                let server = mock_management_web(&home, move |_| {
                    let store = GroupStore::new(server_home).expect("store");
                    im_state::update(&store, &server_group, |state| {
                        state["config"]["platform"] = json!(to);
                        state["config"]["bot_token_env"] = json!("OTHER");
                        state["enabled"] = json!(action == "start");
                        state["running"] = json!(false);
                        state["pid"] = Value::Null;
                        state["last_error"] = if action == "start" {
                            json!("adapter failed")
                        } else {
                            Value::Null
                        };
                        Ok(())
                    })
                    .expect("Web commit");
                    tx.send(im_state::load(&store, &server_group).expect("committed"))
                        .expect("send snapshot");
                    // Startup failed in Web. Stop succeeded, but its reply never arrived.
                    (action == "start")
                        .then(|| json!({"ok":false,"error":{"message":"Web rejected"}}))
                });
                let error = running(&home, &request, action == "start").expect_err("no success");
                assert_eq!(error.code, "adapter_unavailable");
                if action == "stop" {
                    assert!(error.message.contains("Could not confirm"));
                }
                server.join().expect("server");
                assert_eq!(
                    load(&home, &group_id).expect("after"),
                    rx.recv().expect("snapshot")
                );
            }
        }
    }

    #[test]
    fn offline_actions_reconcile_runtime_only_when_the_web_is_stopped() {
        for (platform, action, enabled, web_running) in [
            ("telegram", "start", false, false),
            ("telegram", "start", true, false),
            ("telegram", "stop", true, false),
            ("telegram", "start", false, true),
            ("telegram", "stop", true, true),
            ("mattermost", "start", false, false),
            ("mattermost", "stop", true, false),
        ] {
            let (_temp, home, group_id, request) = bridge_request(platform, action);
            let unrelated = unrelated_listener(&home);
            let store = GroupStore::new(home.clone()).expect("store");
            im_state::update(&store, &group_id, |state| {
                state["enabled"] = json!(enabled);
                state["running"] = json!(true);
                state["adapter_available"] = json!(true);
                state["pid"] = json!(42);
                Ok(())
            })
            .expect("stale state");
            let lock =
                std::fs::File::create(home.daemon_dir().join("cccc-web.lock")).expect("lock");
            if web_running {
                fs2::FileExt::try_lock_exclusive(&lock).expect("Web owns its lock");
            }
            let before = load(&home, &group_id).expect("before");
            let error = running(&home, &request, action == "start").expect_err("no verified Web");
            assert_eq!(error.code, "adapter_unavailable");
            assert_no_request(&unrelated);
            let after = load(&home, &group_id).expect("after");
            if web_running {
                assert!(error.message.contains("verify"));
                assert_eq!(after, before);
                continue;
            }
            assert_eq!(after["config"], before["config"]);
            assert_eq!(after["running"], false);
            assert_eq!(after["adapter_available"], false);
            assert!(after["pid"].is_null());
            if action == "stop" && platform == "telegram" {
                assert!(error.message.contains("will not start automatically"));
                assert_eq!(after["enabled"], false);
                assert!(after["last_error"].is_null());
            } else {
                assert!(error.message.contains("unchanged"));
                assert_eq!(after["enabled"], enabled);
                assert_eq!(after["last_error"], "prior");
            }
        }
    }

    #[test]
    fn offline_stop_leaves_a_replacement_bridge_alone() {
        let (_temp, home, group_id, _) = bridge_request("telegram", "stop");
        let before = load(&home, &group_id).expect("before");
        let store = GroupStore::new(home.clone()).expect("store");
        im_state::update(&store, &group_id, |state| {
            state["config"]["bot_token_env"] = json!("REPLACEMENT");
            Ok(())
        })
        .expect("replace bridge");
        let replacement = load(&home, &group_id).expect("replacement");
        assert!(
            super::record_offline(&home, &group_id, &before, true)
                .expect("check")
                .is_none()
        );
        assert_eq!(load(&home, &group_id).expect("after"), replacement);
    }

    #[test]
    fn mattermost_set_and_unset_fail_closed_without_web_but_legacy_config_stays_local() {
        for platform in ["mattermost", "telegram"] {
            let temp = tempfile::tempdir().expect("temp");
            let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
            home.initialize().expect("home");
            let store = GroupStore::new(home.clone()).expect("store");
            let group_id = store.create("IM no Web", "").expect("group").group_id;
            let unrelated = unrelated_listener(&home);
            im_state::update(&store, &group_id, |value| { *value = json!({"config":{"platform":platform,"bot_token_env":"OLD","mattermost_url":"https://old.example.test"},"running":true}); Ok(()) }).expect("state");
            let before = im_state::load(&store, &group_id).expect("before");
            let request = DaemonRequest { v:1, op:"im_set".into(), args:json!({"group_id":group_id,"platform":platform,"bot_token_env":"NEW","mattermost_url":"https://new.example.test"}).as_object().cloned().expect("args") };
            let saved = set(&home, &request);
            if platform == "mattermost" {
                assert_eq!(saved.expect_err("no Web").code, "adapter_unavailable");
                assert_eq!(
                    im_state::load(&store, &group_id).expect("after save"),
                    before
                );
                assert_eq!(
                    unset(&home, &request).expect_err("no Web").code,
                    "adapter_unavailable"
                );
                assert_eq!(
                    im_state::load(&store, &group_id).expect("after unset"),
                    before
                );
            } else {
                assert_eq!(saved.expect("local save")["configured"], true);
                assert_eq!(
                    im_state::load(&store, &group_id).expect("saved")["config"]["bot_token_env"],
                    "NEW"
                );
                assert_eq!(
                    unset(&home, &request).expect("local unset")["configured"],
                    false
                );
                assert!(im_state::load(&store, &group_id).expect("cleared")["config"].is_null());
            }
            assert_no_request(&unrelated);
        }
    }

    #[test]
    fn mattermost_platform_with_spaces_is_still_web_owned() {
        let temp = tempfile::tempdir().expect("temp");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let store = GroupStore::new(home.clone()).expect("store");
        let group_id = store
            .create("Switch to Mattermost", "")
            .expect("group")
            .group_id;
        im_state::update(&store, &group_id, |state| {
            state["config"] = json!({"platform":"telegram","bot_token":"fixture-token"});
            Ok(())
        })
        .expect("configure Telegram");
        let before = store.load(&group_id).expect("group before save");
        let unrelated = unrelated_listener(&home);
        let request = DaemonRequest {
            v: 1,
            op: "im_set".into(),
            args: json!({"group_id":group_id,"platform":" MATTERMOST ","bot_token":"fixture-other-token","mattermost_url":"https://mm.example.test"})
                .as_object().expect("request").clone(),
        };
        let error = set(&home, &request).expect_err("Mattermost requires the Web writer");
        assert_eq!(error.code, "adapter_unavailable");
        assert_no_request(&unrelated);
        assert_eq!(store.load(&group_id).expect("group after save"), before);
    }
}
