//! Manual server for the isolated browser walk. Only the provider HTTP boundary is
//! substituted here. The walk uses the regular call route, control socket and Group writes.
use super::*;
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use cccc_contracts::codex_voice::{VoiceApplicationContext, VoiceCallMode, VoiceProvider};
use serde::Deserialize;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicUsize;

struct ProviderFixture {
    home: HomeLayout,
    sessions: Arc<CodexVoiceSessions>,
    base_url: String,
    codex_starts: Arc<AtomicUsize>,
    grok_starts: Arc<AtomicUsize>,
}

#[derive(Deserialize)]
struct StartRequest {
    client_session_id: String,
    provider: Option<VoiceProvider>,
    offer_sdp: Option<String>,
    voice: String,
    application_context: VoiceApplicationContext,
}

async fn prepare(
    State(fixture): State<Arc<ProviderFixture>>,
    Json(request): Json<StartRequest>,
) -> StatusCode {
    if request.application_context.mode() != VoiceCallMode::Persona {
        return StatusCode::BAD_REQUEST;
    }
    let provider = request.provider.unwrap_or(VoiceProvider::Codex);
    let (auth_file, grok_executable) = match provider {
        VoiceProvider::Codex => ("fixture-codex-auth.json", None),
        VoiceProvider::Grok => (
            "fixture-grok-auth.json",
            Some(fixture.home.root().join("fixture-bin/grok")),
        ),
    };
    let config = RealtimeCallConfig {
        provider,
        grok_executable,
        auth_path: fixture.home.root().join(auth_file),
        base_url: fixture.base_url.clone(),
        voice: request.voice,
        preferences: Default::default(),
        application_context: Some(request.application_context),
    };
    match fixture
        .sessions
        .start_with_realtime(
            &fixture.home,
            &request.client_session_id,
            request.offer_sdp.as_deref().unwrap_or_default(),
            config,
        )
        .await
    {
        Ok(StartOutcome::Started(_)) => StatusCode::NO_CONTENT,
        Ok(StartOutcome::Busy(_)) => StatusCode::CONFLICT,
        Err(error) => panic!("isolated trial provider startup failed: {error:#}"),
    }
}

async fn observation(State(fixture): State<Arc<ProviderFixture>>) -> Json<Value> {
    let current = fixture.sessions.current().await;
    let lease = cccc_core::voice_recording_lease::current(&fixture.home).expect("recording lease");
    Json(json!({
        "generation":current.call.map(|call| call.generation),
        "analyst_running":current.analyst.is_some(),
        "codex_starts":fixture.codex_starts.load(Ordering::Relaxed),
        "grok_starts":fixture.grok_starts.load(Ordering::Relaxed),
        "lease_owner":lease["owner_id"],
        "lease_created_at":lease["created_at"],
    }))
}

#[tokio::test]
#[ignore = "requires the isolated voice member browser walk"]
async fn voice_member_trial_browser_fixture_when_enabled() {
    let isolated_home = std::env::var_os("CCCC_HOME").expect("isolated CCCC_HOME");
    let home = HomeLayout::from_path(isolated_home).expect("fixture home");
    assert!(
        home.root().starts_with("/tmp") && home.root().to_string_lossy().contains("cccc-isolated.")
    );
    let ready_file = std::env::var_os("CCCC_VOICE_MEMBER_TRIAL_READY").expect("fixture ready file");
    home.initialize().expect("fixture home");
    let grok = home.root().join("fixture-bin/grok");
    std::fs::create_dir_all(grok.parent().expect("fixture bin")).expect("fixture bin");
    std::fs::write(
        &grok,
        r#"#!/usr/bin/env python3
import json, sys
for line in sys.stdin:
    message = json.loads(line)
    assert message["method"] in ["initialize", "_x.ai/auth/getBearerToken"]
    result = {} if message["method"] == "initialize" else {"token": "fixture-oauth"}
    print(json.dumps({"jsonrpc":"2.0","id":message["id"],"result":result}), flush=True)
"#,
    )
    .expect("fixture CLI");
    std::fs::set_permissions(&grok, std::fs::Permissions::from_mode(0o700)).expect("fixture CLI");
    std::fs::write(
        home.root().join("fixture-codex-auth.json"),
        r#"{"tokens":{"access_token":"fixture","account_id":"fixture"}}"#,
    )
    .expect("fixture Codex credentials");
    std::fs::write(
        home.root().join("fixture-grok-auth.json"),
        r#"{"https://auth.x.ai::b1a00492-073a-47ea-816f-4c329264a828":{"auth_mode":"oidc","key":"fixture-oauth","user_id":"fixture-user"}}"#,
    )
    .expect("fixture Grok credentials");

    let codex_starts = Arc::new(AtomicUsize::new(0));
    let grok_starts = Arc::new(AtomicUsize::new(0));
    let codex_count = Arc::clone(&codex_starts);
    let grok_count = Arc::clone(&grok_starts);
    let provider = Router::new()
        .route(
            "/realtime/calls",
            post(move || async move {
                codex_count.fetch_add(1, Ordering::Relaxed);
                (StatusCode::CREATED, "trial-sdp-answer")
            }),
        )
        .route(
            "/v1/realtime/client_secrets",
            post(move || async move {
                grok_count.fetch_add(1, Ordering::Relaxed);
                Json(json!({"value":"fixture-ephemeral","expires_at":chrono::Utc::now().timestamp()+60}))
            }),
        );
    let provider_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("provider bind");
    let base_url = format!(
        "http://{}",
        provider_listener.local_addr().expect("provider address")
    );
    let provider_task = tokio::spawn(async move {
        axum::serve(provider_listener, provider)
            .await
            .expect("provider loopback server");
    });

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Web bind");
    let address = listener.local_addr().expect("Web address");
    let (shutdown, _) = tokio::sync::broadcast::channel(1);
    let (router, _, _, app) = crate::app_with_shutdown(
        home.clone(),
        shutdown,
        crate::WebMode::Normal,
        None,
        crate::LiveBinding {
            host: "127.0.0.1".into(),
            port: address.port(),
        },
        "voice-member-trial-fixture".into(),
    );
    let fixture = Arc::new(ProviderFixture {
        home,
        sessions: Arc::clone(&app.codex_voice),
        base_url,
        codex_starts,
        grok_starts,
    });
    let probe = Router::new()
        .route("/api/v1/codex_voice/fixture-prepare", post(prepare))
        .route("/api/v1/codex_voice/fixture-observation", get(observation))
        .with_state(fixture)
        .layer(axum::middleware::from_fn_with_state(
            app,
            crate::auth::authorize,
        ));
    std::fs::write(ready_file, address.port().to_string()).expect("write fixture Web port");
    axum::serve(listener, router.merge(probe))
        .await
        .expect("fixture Web server");
    provider_task.abort();
}
