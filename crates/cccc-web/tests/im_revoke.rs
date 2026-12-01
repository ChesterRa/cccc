mod auth_support;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use cccc_core::access_tokens::AccessTokenStore;
use cccc_core::{GroupStore, HomeLayout, im_state};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

#[tokio::test]
async fn revoked_legacy_chat_stays_revoked_after_refresh() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let store = GroupStore::new(home.clone()).expect("store");
    let group = store.create("legacy IM", "").expect("group");
    std::fs::write(
        store
            .state_dir(&group.group_id)
            .expect("state dir")
            .join("im_authorized_chats.json"),
        r#"{"chat-1":{"chat_id":"chat-1","thread_id":0,"platform":"wecom"}}"#,
    )
    .expect("legacy auth");
    std::fs::write(
        store
            .state_dir(&group.group_id)
            .expect("state dir")
            .join("im_subscribers.json"),
        r#"{"chat-1":{"thread_id":0,"platform":"wecom","subscribed":true}}"#,
    )
    .expect("legacy subscriber");
    let token = AccessTokenStore::new(home.clone())
        .expect("tokens")
        .create("admin", Vec::new(), true, None)
        .expect("admin token");
    let app = auth_support::authenticated_app(home);

    let imported = request(
        app.clone(),
        Request::get(format!("/api/im/authorized?group_id={}", group.group_id)),
        &token.token,
        None,
    )
    .await;
    assert_eq!(imported["result"]["authorized"][0]["chat_id"], "chat-1");

    let revoked = request(
        app.clone(),
        Request::post(format!(
            "/api/im/revoke?group_id={}&chat_id=chat-1&thread_id=0",
            group.group_id
        )),
        &token.token,
        None,
    )
    .await;
    assert_eq!(revoked["result"]["revoked"], true);
    assert_eq!(revoked["result"]["unsubscribed"], true);

    let refreshed = request(
        app,
        Request::get(format!("/api/im/authorized?group_id={}", group.group_id)),
        &token.token,
        None,
    )
    .await;
    assert_eq!(refreshed["result"]["authorized"], serde_json::json!([]));
    let state = cccc_core::im_state::load(&store, &group.group_id).expect("canonical IM state");
    assert_eq!(state["authorized"], serde_json::json!([]));
    assert_eq!(state["subscribers"][0]["subscribed"], false);
    assert!(
        store
            .state_dir(&group.group_id)
            .expect("state dir")
            .join("im_authorized_chats.json")
            .is_file(),
        "the canonical authorization file remains present so an empty set cannot be revived"
    );
}

#[tokio::test]
async fn web_im_management_updates_policy_and_pauses_a_chat_without_changing_its_relay() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let store = GroupStore::new(home.clone()).expect("store");
    let group_id = store.create("IM settings", "").expect("group").group_id;
    let thread = "1710000000.100";
    im_state::update(&store, &group_id, |state| {
        let chat = json!({
            "chat_id":"chat-1","thread_id":thread,"platform":"slack","relay":"to_user_only"
        });
        *state = json!({
            "config":{"platform":"slack","bot_token_env":"TEST_BOT","app_token_env":"TEST_APP"},
            "authorized":[chat],"subscribers":[chat]
        });
        Ok(())
    })
    .expect("test bridge");
    let before = im_state::load(&store, &group_id).expect("bridge state");
    let tokens = AccessTokenStore::new(home.clone()).expect("tokens");
    let token = auth_support::TEST_ADMIN_TOKEN;
    let other_group = store.create("other", "").expect("other group").group_id;
    let scoped = tokens
        .create("other user", vec![other_group], false, None)
        .expect("scoped token");
    let app = auth_support::authenticated_app(home);
    let setting = "/api/im/chat-management";
    let status = format!("/api/im/status?group_id={group_id}");
    let authorized = format!("/api/im/authorized?group_id={group_id}");

    let initial = request(app.clone(), Request::get(&status), token, None).await;
    assert_eq!(initial["result"]["allow_chat_management"], true);
    let disabled = json!({"group_id":group_id,"allowed":false});
    let forbidden = send_request(
        app.clone(),
        Request::post(setting),
        &scoped.token,
        Some(&disabled),
    )
    .await;
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
    let invalid = send_request(
        app.clone(),
        Request::post(setting),
        token,
        Some(&json!({"group_id":group_id,"allowed":"false"})),
    )
    .await;
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);
    assert!(im_state::chat_management_allowed(
        &im_state::load(&store, &group_id).expect("unchanged state")
    ));

    let locked = request(app.clone(), Request::post(setting), token, Some(&disabled)).await;
    assert_eq!(locked["result"]["allow_chat_management"], false);
    let saved = im_state::load(&store, &group_id).expect("saved state");
    assert_eq!(
        saved["config"], before["config"],
        "provider snapshot changed"
    );
    let group = store.load(&group_id).expect("group document");
    assert_eq!(group.extra["im"]["allow_chat_management"], false);
    assert!(
        group
            .extra
            .get("im_bridge")
            .is_none_or(|state| state.get("allow_chat_management").is_none())
    );

    for paused in [true, false] {
        let row = request(
            app.clone(),
            Request::post(format!(
                "/api/im/pause?group_id={group_id}&chat_id=chat-1&thread_id={thread}&paused={paused}"
            )),
            token,
            None,
        )
        .await;
        assert_eq!(row["result"]["paused"], paused);
        let listed = request(app.clone(), Request::get(&authorized), token, None).await;
        assert_eq!(listed["result"]["authorized"][0]["paused"], paused);
        let saved = im_state::load(&store, &group_id).expect("paused state");
        for key in ["authorized", "subscribers"] {
            assert_eq!(saved[key][0]["paused"], paused);
            assert_eq!(saved[key][0]["relay"], "to_user_only");
        }
    }

    request(
        app.clone(),
        Request::post("/api/im/set"),
        token,
        Some(&json!({
            "group_id":group_id,"platform":"slack","bot_token_env":"NEW_TEST_BOT",
            "app_token_env":"TEST_APP"
        })),
    )
    .await;
    let reconfigured = request(app, Request::get(&status), token, None).await;
    assert_eq!(reconfigured["result"]["allow_chat_management"], false);
}

#[tokio::test]
async fn im_config_redacts_saved_values_and_scoped_saves_keep_host_references_at_their_site() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let store = GroupStore::new(home.clone()).expect("store");
    let group_id = store.create("IM credentials", "").expect("group").group_id;
    let tokens = AccessTokenStore::new(home.clone()).expect("tokens");
    let scoped = tokens
        .create("scoped", vec![group_id.clone()], false, None)
        .expect("group token");
    let admin = tokens
        .create("admin", Vec::new(), true, None)
        .expect("admin token");
    let site = "https://mm.example.test/team";
    im_state::update(&store, &group_id, |state| {
        *state = json!({"config":{"platform":"mattermost","mattermost_url":site,"bot_token":"fixture-token"}});
        Ok(())
    }).expect("stored configuration");
    let app = cccc_web::app(home.clone());
    for app in [
        app.clone(),
        cccc_web::app_with_mode(home, cccc_web::WebMode::Exhibit),
    ] {
        let view = request(
            app,
            Request::get(format!("/api/im/config?group_id={group_id}")),
            &scoped.token,
            None,
        )
        .await;
        assert_eq!(view["result"]["im"]["saved_secrets"], json!(["bot_token"]));
        assert_eq!(view["result"]["im"]["mattermost_url"], site);
        assert!(view["result"]["im"].get("bot_token").is_none());
    }

    let blank = json!({"group_id":group_id,"platform":"mattermost","mattermost_url":site,"bot_token_env":""});
    let save = |token: String, body: Value| {
        let app = app.clone();
        async move {
            send_request(app, Request::post("/api/im/set"), &token, Some(&body))
                .await
                .status()
        }
    };
    assert_eq!(
        save(scoped.token.clone(), blank.clone()).await,
        StatusCode::OK
    );
    let mut changed_site = blank.clone();
    changed_site["mattermost_url"] = json!("https://mm.example.test/another-team");
    assert_eq!(
        save(scoped.token.clone(), changed_site.clone()).await,
        StatusCode::BAD_REQUEST
    );
    let config = im_state::load(&store, &group_id).expect("configuration")["config"].clone();
    assert_eq!(config["mattermost_url"], site);
    assert_eq!(config["bot_token"], "fixture-token");

    let mut reference = blank;
    reference["bot_token_env"] = json!("MM_FIXTURE_ENV");
    assert_eq!(
        save(scoped.token.clone(), reference.clone()).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(save(admin.token, reference.clone()).await, StatusCode::OK);
    assert_eq!(save(scoped.token.clone(), reference).await, StatusCode::OK);
    changed_site["bot_token_env"] = json!("MM_FIXTURE_ENV");
    assert_eq!(
        save(scoped.token, changed_site).await,
        StatusCode::FORBIDDEN
    );
    let config = im_state::load(&store, &group_id).expect("configuration")["config"].clone();
    assert_eq!(config["mattermost_url"], site);
    assert_eq!(config["bot_token_env"], "MM_FIXTURE_ENV");
    assert!(config.get("bot_token").is_none());
}

async fn send_request(
    app: axum::Router,
    request: axum::http::request::Builder,
    token: &str,
    body: Option<&Value>,
) -> axum::response::Response {
    let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
    app.oneshot(
        request
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .expect("request"),
    )
    .await
    .expect("response")
}

async fn request(
    app: axum::Router,
    request: axum::http::request::Builder,
    token: &str,
    body: Option<&Value>,
) -> Value {
    let response = send_request(app, request, token, body).await;
    assert!(
        response.status().is_success(),
        "status: {}",
        response.status()
    );
    let body = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    serde_json::from_slice(&body).expect("json")
}
