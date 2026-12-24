#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
mod api;
mod auth;
mod browser_surface;
mod chet_group_input;
mod codex_voice;
#[cfg(test)]
mod connect_browser_fixture;
mod connect_frames;
mod im_runtime;
mod ledger_event_hub;
mod local_browser_auth;
mod network;
mod notebooklm_auth;
mod readonly;
mod request_origin;
mod routes;
mod security_headers;
mod shutdown;
mod update_hook;
mod web_banner;
mod web_listener;
mod web_push;
mod web_runtime_state;

use anyhow::Result;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use cccc_client::DaemonClient;
use cccc_core::HomeLayout;
use cccc_core::access_tokens::AccessTokenStore;
use rust_embed::RustEmbed;
use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::broadcast;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};
use tower_http::trace::TraceLayer;

pub use readonly::WebMode;
pub use update_hook::{
    AutomaticUpdateAction, AutomaticUpdateStatus, KeepPreview, KeepRefusal, LastUpdate, LocalBuild,
    LocalCandidate, ReleaseNotice, UpdateAgent, UpdateAgents, UpdateCheck, UpdateCheckHook,
    UpdateCheckScope, UpdateChecker, UpdateGroupTerminal, UpdateGroupTerminals, UpdateHook,
    UpdateHost, UpdateMode, UpdatePreparation, UpdateRejection, UpdateRequest, UpdateServices,
    UpdateSource, UpdateStatus,
};
pub use web_banner::print as print_listening_banner;

/// Return the system browser executable used by projected browser sessions.
pub fn system_browser_path() -> Option<std::path::PathBuf> {
    browser_surface::system_browser_path()
}

const GRACEFUL_SHUTDOWN_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);
const COMPONENT_SHUTDOWN_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(500);
// Analyst protocol shutdown first requests TERM and allows two seconds before KILL.
const VOICE_SHUTDOWN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeOutcome {
    Stopped(SocketAddr),
    RestartRequested,
    /// The host's update hook accepted an update; the host finishes it.
    UpdateRequested,
}

/// Called once the listener is bound, before it answers. An error ends the Web.
pub type ListeningCallback = Arc<dyn Fn(SocketAddr) -> Result<()> + Send + Sync>;

/// Recovery provided only by a Web host holding the corresponding instance
/// lock. A standalone library app has no authority to reconcile another host.
#[derive(Clone)]
pub struct VoiceProcessRecovery {
    pub reconcile: Arc<dyn Fn() -> std::io::Result<()> + Send + Sync>,
    pub review: Arc<VoiceProcessReview>,
    /// None means the daemon holds its lock and must be asked through IPC.
    pub review_daemon_offline: Arc<DaemonProcessReview>,
    /// Unix hosts use the daemon's process ledger; Windows uses Job ownership.
    pub check_daemon_guard: bool,
}

pub type VoiceProcessReview = dyn Fn(
        VoiceRecoveryRequest,
    ) -> Result<serde_json::Value, cccc_runtime::process_recovery::RecoveryError>
    + Send
    + Sync;

pub type DaemonProcessReview = dyn Fn(
        VoiceRecoveryRequest,
    ) -> Result<Option<serde_json::Value>, cccc_runtime::process_recovery::RecoveryError>
    + Send
    + Sync;

#[derive(Clone)]
pub enum VoiceRecoveryRequest {
    List,
    Retry { id: String, version: String },
    Accept { id: String, version: String },
}

#[derive(Clone)]
pub(crate) struct LiveBinding {
    host: String,
    port: u16,
}

impl LiveBinding {
    fn from_env() -> Self {
        Self {
            host: std::env::var("CCCC_WEB_EFFECTIVE_HOST")
                .or_else(|_| std::env::var("CCCC_WEB_HOST"))
                .unwrap_or_else(|_| "127.0.0.1".into()),
            port: std::env::var("CCCC_WEB_EFFECTIVE_PORT")
                .or_else(|_| std::env::var("CCCC_WEB_PORT"))
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(8848),
        }
    }
}

#[derive(Clone, Copy)]
enum RestartBehavior {
    Disabled,
    ExitProcess,
    ReturnToSupervisor,
}

#[derive(RustEmbed)]
#[folder = "$CCCC_WEB_DIST_DIR/"]
struct WebAssets;

mod web_assets;
pub use web_assets::{WebAssetsInfo, web_assets_info};

/// The browser launch a session owner runs, so that a browser it holds starts
/// exactly as one this Web would start itself.
pub fn browser_launcher() -> Arc<dyn cccc_daemon::session_owner::browser::BrowserLauncher> {
    Arc::new(browser_surface::held::Launcher)
}

#[derive(Clone)]
pub(crate) struct AppState {
    connect_frames: Arc<connect_frames::ConnectFrames>,
    connect_http: Result<connect_frames::HttpClients, String>,
    client: DaemonClient,
    home: HomeLayout,
    browser_surfaces: Arc<browser_surface::BrowserSurfaces>,
    codex_voice: Arc<codex_voice::CodexVoiceSessions>,
    notebooklm_auth: Arc<notebooklm_auth::AuthFlowManager>,
    ledger_events: ledger_event_hub::LedgerEventHub,
    im_workers: Arc<im_runtime::ImWorkerRegistry>,
    shutdown: broadcast::Sender<()>,
    restart: Option<Arc<RestartHandle>>,
    live_binding: LiveBinding,
    runtime_id: String,
    runtime_proof_key: String,
    /// Shared with commands on this computer through this home's private runtime record.
    runtime_client_key: String,
    web_mode: WebMode,
    exhibit_allow_terminal: bool,
    /// Wakes the Web Push notifier when a browser subscribes.
    push: Arc<web_push::Runtime>,
}

/// The host's own interface starts an attended update through this, with the
/// same handoff as the Web's route. It belongs to one serve: once that Web has
/// closed, starting an update through it gives the update up.
#[derive(Clone)]
pub struct UpdateTrigger {
    restart: Arc<RestartHandle>,
    voice: Arc<codex_voice::CodexVoiceSessions>,
}

impl UpdateTrigger {
    /// Resolves once the host has prepared the update and this Web has closed
    /// for it, with the transaction; or with why nothing was carried out.
    pub async fn start(&self, request: UpdateRequest) -> Result<String, UpdateRejection> {
        routes::update::hand_over(&self.restart, &self.voice, request, || Ok(()))
            .await
            .map_err(|error| UpdateRejection {
                code: error.code().to_owned(),
                message: error.message().to_owned(),
            })
    }
}

/// Receives the [`UpdateTrigger`] of each serve.
pub type TriggerCallback = Arc<dyn Fn(UpdateTrigger) + Send + Sync>;

pub(crate) struct RestartHandle {
    requested: AtomicBool,
    update_requested: AtomicBool,
    update: UpdateServices,
    shutdown: broadcast::Sender<()>,
}

impl RestartHandle {
    fn new(shutdown: broadcast::Sender<()>, update: UpdateServices) -> Self {
        Self {
            requested: AtomicBool::new(false),
            update_requested: AtomicBool::new(false),
            update,
            shutdown,
        }
    }

    pub(crate) fn request(&self) -> Result<(), broadcast::error::SendError<()>> {
        self.requested.store(true, Ordering::Release);
        self.shutdown.send(()).map(|_| ())
    }

    fn requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    /// The supervising host's update hook, when it can replace itself.
    pub(crate) fn update_hook(&self) -> Option<UpdateHook> {
        self.update.host.clone()
    }

    /// The supervising host's update check, when a CCCC host serves this Web.
    pub(crate) fn update_checker(&self) -> Option<UpdateCheckHook> {
        self.update.checker.clone()
    }

    /// Close this Web so the host can finish an update its hook accepted.
    pub(crate) fn request_update(&self) -> Result<(), broadcast::error::SendError<()>> {
        self.update_requested.store(true, Ordering::Release);
        if let Err(error) = self.shutdown.send(()) {
            // Not handed over: the host must see an ordinary stop and undo
            // the prepared update.
            self.update_requested.store(false, Ordering::Release);
            return Err(error);
        }
        Ok(())
    }

    fn update_requested(&self) -> bool {
        self.update_requested.load(Ordering::Acquire)
    }
}

pub fn app(home: HomeLayout) -> Router {
    app_with_mode(home, WebMode::from_env())
}

pub fn app_with_mode(home: HomeLayout, web_mode: WebMode) -> Router {
    let (shutdown, _) = broadcast::channel(1);
    app_with_shutdown(
        home,
        shutdown,
        web_mode,
        None,
        LiveBinding::from_env(),
        new_web_runtime_id(),
    )
    .0
}

#[cfg(test)]
pub(crate) fn test_state(home: HomeLayout) -> AppState {
    let (shutdown, _) = broadcast::channel(1);
    app_with_shutdown(
        home,
        shutdown,
        WebMode::Normal,
        None,
        LiveBinding::from_env(),
        new_web_runtime_id(),
    )
    .3
}

fn new_web_runtime_id() -> String {
    format!("web_{}", uuid::Uuid::new_v4().simple())
}

fn new_web_runtime_key() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn app_with_shutdown(
    home: HomeLayout,
    shutdown: broadcast::Sender<()>,
    web_mode: WebMode,
    restart: Option<Arc<RestartHandle>>,
    live_binding: LiveBinding,
    runtime_id: String,
) -> (
    Router,
    Arc<im_runtime::ImWorkerRegistry>,
    Arc<browser_surface::BrowserSurfaces>,
    AppState,
) {
    let (app, im_workers, browser_surfaces, state, _) = app_with_shutdown_and_recovery(
        home,
        shutdown,
        web_mode,
        restart,
        live_binding,
        runtime_id,
        None,
    );
    (app, im_workers, browser_surfaces, state)
}

fn app_with_shutdown_and_recovery(
    home: HomeLayout,
    shutdown: broadcast::Sender<()>,
    web_mode: WebMode,
    restart: Option<Arc<RestartHandle>>,
    live_binding: LiveBinding,
    runtime_id: String,
    process_recovery: Option<VoiceProcessRecovery>,
) -> (
    Router,
    Arc<im_runtime::ImWorkerRegistry>,
    Arc<browser_surface::BrowserSurfaces>,
    AppState,
    Option<tokio::task::JoinHandle<()>>,
) {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let ledger_events = ledger_event_hub::LedgerEventHub::new(home.clone());
    let im_workers = Arc::new(im_runtime::ImWorkerRegistry::new(ledger_events.clone()));
    im_workers.restore_enabled(
        home.clone(),
        DaemonClient::new(home.clone()).without_voice_origin(),
    );
    // Only a private Web on Windows remembers member window positions; elsewhere the browser
    // places new windows. Linux browser surfaces project a tab from a private virtual display.
    let browser_surfaces = Arc::new(if cfg!(target_os = "windows") && !web_mode.is_read_only() {
        browser_surface::BrowserSurfaces::with_window_placements(home.root())
    } else {
        browser_surface::BrowserSurfaces::default()
    });
    let codex_voice = Arc::new(if process_recovery.is_some() {
        codex_voice::CodexVoiceSessions::with_process_recovery(process_recovery)
    } else {
        codex_voice::CodexVoiceSessions::new()
    });
    let notebooklm_auth = Arc::new(notebooklm_auth::AuthFlowManager::default());
    spawn_notebooklm_auth_shutdown(
        Arc::clone(&notebooklm_auth),
        Arc::clone(&browser_surfaces),
        shutdown.subscribe(),
    );
    let voice_shutdown = spawn_codex_voice_shutdown(Arc::clone(&codex_voice), shutdown.subscribe());
    spawn_group_resource_reaper(
        home.clone(),
        Arc::clone(&im_workers),
        Arc::clone(&browser_surfaces),
        shutdown.subscribe(),
    );
    let push = Arc::new(web_push::Runtime::default());
    // An exhibit's viewers are spectators: it neither subscribes nor sends.
    if !web_mode.is_read_only() {
        web_push::spawn(
            home.clone(),
            ledger_events.clone(),
            Arc::clone(&push),
            shutdown.subscribe(),
        );
    }
    let state = AppState {
        connect_frames: Arc::new(connect_frames::ConnectFrames::default()),
        connect_http: connect_frames::HttpClients::new().map_err(|error| error.to_string()),
        client: DaemonClient::new(home.clone()).without_voice_origin(),
        home,
        browser_surfaces: Arc::clone(&browser_surfaces),
        codex_voice,
        notebooklm_auth,
        ledger_events,
        im_workers: Arc::clone(&im_workers),
        shutdown,
        restart,
        live_binding,
        runtime_id,
        runtime_proof_key: new_web_runtime_key(),
        runtime_client_key: new_web_runtime_key(),
        web_mode,
        exhibit_allow_terminal: readonly::exhibit_allow_terminal_from_env(),
        push,
    };
    let app = router_for_state(state.clone());
    (app, im_workers, browser_surfaces, state, voice_shutdown)
}

fn router_for_state(state: AppState) -> Router {
    let mut app = routes::router()
        .merge(web_push::routes())
        .fallback(static_asset)
        .layer(CompressionLayer::new())
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &Request<Body>| {
                tracing::info_span!(
                    "http_request",
                    method = %request.method(),
                    path = %request.uri().path()
                )
            }),
        )
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            readonly::guard,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth::authorize,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            security_headers::apply,
        ));
    if let Some(cors) = configured_cors_layer() {
        app = app.layer(cors);
    }
    let relay_routes = cccc_session_node::relay_routes(
        state.home.clone(),
        state.web_mode.is_read_only(),
        state.shutdown.clone(),
    );
    // Device relay authentication is performed by iroh, independent of Web principals.
    app.with_state(state).merge(relay_routes)
}

fn spawn_codex_voice_shutdown(
    sessions: Arc<codex_voice::CodexVoiceSessions>,
    mut shutdown: broadcast::Receiver<()>,
) -> Option<tokio::task::JoinHandle<()>> {
    let runtime = tokio::runtime::Handle::try_current().ok()?;
    Some(runtime.spawn(async move {
        let _ = shutdown.recv().await;
        if let Err(error) = sessions.shutdown().await {
            tracing::warn!(%error, "Codex Voice shutdown failed");
            cccc_runtime::diagnostic(format_args!(
                "[cccc] Voice cleanup failed; check the Web logs"
            ));
        }
    }))
}

async fn await_codex_voice_shutdown(
    task: Option<tokio::task::JoinHandle<()>>,
    timeout: std::time::Duration,
) {
    let Some(task) = task else { return };
    match tokio::time::timeout(timeout, task).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::warn!(%error, "Codex Voice shutdown worker failed");
            cccc_runtime::diagnostic(format_args!(
                "[cccc] Voice cleanup worker failed; cleanup was not confirmed"
            ));
        }
        Err(_) => cccc_runtime::diagnostic(format_args!(
            "[cccc] Voice cleanup timed out; completion was not confirmed"
        )),
    }
}

fn spawn_notebooklm_auth_shutdown(
    auth: Arc<notebooklm_auth::AuthFlowManager>,
    browsers: Arc<browser_surface::BrowserSurfaces>,
    mut shutdown: broadcast::Receiver<()>,
) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    runtime.spawn(async move {
        let _ = shutdown.recv().await;
        auth.shutdown(&browsers).await;
    });
}

fn spawn_group_resource_reaper(
    home: HomeLayout,
    im_workers: Arc<im_runtime::ImWorkerRegistry>,
    browser_surfaces: Arc<browser_surface::BrowserSurfaces>,
    mut shutdown: broadcast::Receiver<()>,
) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    runtime.spawn(async move {
        let mut last_window_observation = tokio::time::Instant::now();
        let mut window_job: Option<tokio::task::JoinHandle<()>> = None;
        loop {
            tokio::select! {
                _ = shutdown.recv() => {
                    if let Some(job) = window_job {
                        job.abort();
                    }
                    return;
                },
                () = tokio::time::sleep(std::time::Duration::from_secs(2)) => {}
            }
            let Ok(store) = cccc_core::GroupStore::new(home.clone()) else {
                continue;
            };
            let Ok(groups) = store.list() else {
                continue;
            };
            let active_groups = groups
                .iter()
                .map(|group| group.group_id.clone())
                .collect::<HashSet<_>>();
            let stopped = im_workers.stop_missing(&active_groups).await;
            let closed_groups = browser_surfaces
                .close_missing_groups(&active_groups)
                .await
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "failed to close stale browser surfaces");
                    0
                });
            let closed_actors = browser_surfaces
                .close_missing_actors(&store)
                .await
                .unwrap_or_else(|error| {
                    tracing::warn!(%error,"failed to close stale actor browser surfaces");
                    0
                });
            let closed = closed_groups + closed_actors;
            if stopped > 0 || closed > 0 {
                tracing::info!(stopped, closed, "cleaned resources for deleted groups");
            }
            if browser_surfaces.records_window_placements()
                && last_window_observation.elapsed() >= std::time::Duration::from_secs(6)
                && window_job.as_ref().is_none_or(|job| job.is_finished())
            {
                // Slow placement I/O cannot delay resource cleanup or queue another sample.
                let surfaces = Arc::clone(&browser_surfaces);
                window_job = Some(tokio::spawn(async move {
                    surfaces.observe_window_placements(&active_groups).await;
                }));
                last_window_observation = tokio::time::Instant::now();
            }
        }
    });
}

async fn static_asset(method: axum::http::Method, uri: Uri) -> Response {
    if uri.path().starts_with("/api/") || uri.path().starts_with("/mcp/") {
        return (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"ok":false,"error":{"code":"not_found","message":"API route not found","details":{}}}))).into_response();
    }
    if !matches!(method, axum::http::Method::GET | axum::http::Method::HEAD) {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
        )
            .into_response();
    }
    let requested = uri.path().trim_start_matches('/');
    let path = requested.strip_prefix("ui/").unwrap_or(requested);
    let path = if path.is_empty() || path == "ui" {
        "index.html"
    } else {
        path
    };
    // The push worker's scope holds no pages, so nothing there falls back
    // to the app: a missing worker must not be answered with index.html.
    let asset = WebAssets::get(path).map(|asset| (asset, path)).or_else(|| {
        (!path.starts_with("push/")
            && !path
                .rsplit('/')
                .next()
                .is_some_and(|name| name.contains('.')))
        .then(|| WebAssets::get("index.html").map(|asset| (asset, "index.html")))
        .flatten()
    });
    let Some((asset, served_path)) = asset else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = mime_guess::from_path(served_path).first_or_octet_stream();
    (
        [
            (header::CONTENT_TYPE, mime.as_ref()),
            (
                header::CACHE_CONTROL,
                if path.starts_with("assets/") {
                    "public, max-age=31536000, immutable"
                } else {
                    "no-cache"
                },
            ),
        ],
        Body::from(asset.data.into_owned()),
    )
        .into_response()
}

pub async fn serve(home: HomeLayout, host: &str, port: u16) -> Result<SocketAddr> {
    serve_until(home, host, port, std::future::pending()).await
}

pub async fn serve_until<F>(
    home: HomeLayout,
    host: &str,
    port: u16,
    shutdown: F,
) -> Result<SocketAddr>
where
    F: Future<Output = ()> + Send + 'static,
{
    serve_until_mode(home, host, port, WebMode::from_env(), shutdown).await
}

pub async fn serve_until_mode<F>(
    home: HomeLayout,
    host: &str,
    port: u16,
    web_mode: WebMode,
    shutdown: F,
) -> Result<SocketAddr>
where
    F: Future<Output = ()> + Send + 'static,
{
    let restart_behavior = if environment_flag("CCCC_WEB_SUPERVISED") {
        RestartBehavior::ExitProcess
    } else {
        RestartBehavior::Disabled
    };
    match serve_until_mode_with_restart(
        home,
        host,
        port,
        web_mode,
        shutdown,
        restart_behavior,
        None,
        None,
        UpdateServices::default(),
    )
    .await?
    {
        ServeOutcome::Stopped(address) => Ok(address),
        ServeOutcome::RestartRequested => unreachable!("process restart exits before returning"),
        ServeOutcome::UpdateRequested => unreachable!("only a supervising host offers updates"),
    }
}

pub async fn serve_until_mode_supervised<F>(
    home: HomeLayout,
    host: &str,
    port: u16,
    web_mode: WebMode,
    shutdown: F,
    on_listening: Option<ListeningCallback>,
) -> Result<ServeOutcome>
where
    F: Future<Output = ()> + Send + 'static,
{
    serve_until_mode_with_restart(
        home,
        host,
        port,
        web_mode,
        shutdown,
        RestartBehavior::ReturnToSupervisor,
        on_listening,
        None,
        UpdateServices::default(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn serve_until_mode_supervised_with_voice_recovery<F>(
    home: HomeLayout,
    host: &str,
    port: u16,
    web_mode: WebMode,
    shutdown: F,
    on_listening: Option<ListeningCallback>,
    process_recovery: VoiceProcessRecovery,
    update: UpdateServices,
) -> Result<ServeOutcome>
where
    F: Future<Output = ()> + Send + 'static,
{
    serve_until_mode_with_restart(
        home,
        host,
        port,
        web_mode,
        shutdown,
        RestartBehavior::ReturnToSupervisor,
        on_listening,
        Some(process_recovery),
        update,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn serve_until_mode_with_restart<F>(
    home: HomeLayout,
    host: &str,
    port: u16,
    web_mode: WebMode,
    shutdown: F,
    restart_behavior: RestartBehavior,
    on_listening: Option<ListeningCallback>,
    process_recovery: Option<VoiceProcessRecovery>,
    update: UpdateServices,
) -> Result<ServeOutcome>
where
    F: Future<Output = ()> + Send + 'static,
{
    home.initialize()?;
    if let Some(path) = cccc_core::web_bootstrap::ensure_web_bootstrap_token(&home)? {
        tracing::warn!(
            path = %path.display(),
            "Remote Web access remains locked until the first administrator token is created with the local bootstrap code; direct localhost access stays passwordless"
        );
    }
    let listener = web_listener::bind_web_listener(host, port).await?;
    let address = listener.local_addr()?;
    ensure_listener_auth(&home, address)?;
    let runtime_id = new_web_runtime_id();
    let runtime_home = home.clone();
    if let Some(on_listening) = on_listening {
        on_listening(address)?;
    } else {
        web_banner::print(host, address.port());
    }
    tracing::info!(%address, "CCCC Rust Web listening");
    let (web_shutdown, _) = broadcast::channel(1);
    let update_checker = update.checker.clone();
    let restart = (!matches!(restart_behavior, RestartBehavior::Disabled))
        .then(|| Arc::new(RestartHandle::new(web_shutdown.clone(), update)));
    let mut restart_rx = web_shutdown.subscribe();
    let (shutdown_started, mut shutdown_started_rx) = tokio::sync::oneshot::channel();
    let (app, im_workers, browser_surfaces, app_state, voice_shutdown) =
        app_with_shutdown_and_recovery(
            home,
            web_shutdown.clone(),
            web_mode,
            restart.clone(),
            LiveBinding {
                host: host.to_owned(),
                port: address.port(),
            },
            runtime_id,
            process_recovery,
        );
    // Where session owners run, they keep the shared browsers of Web model
    // members, so those members keep running across Web restarts too.
    if cccc_daemon::session_owner::platform_supported() && !web_mode.is_read_only() {
        browser_surfaces.hold_shared_browsers(app_state.client.clone());
    }
    if let Err(error) = web_runtime_state::write(
        &app_state.home,
        host,
        address.port(),
        web_mode.as_str(),
        !matches!(restart_behavior, RestartBehavior::Disabled),
        &web_runtime_state::RuntimeIdentity {
            id: app_state.runtime_id.clone(),
            proof_key: app_state.runtime_proof_key.clone(),
            client_key: app_state.runtime_client_key.clone(),
        },
    ) {
        tracing::warn!(%error, "failed to record live Web binding");
    }
    // The host's own interface starts updates through the same handoff as the
    // Web's route, and only while this Web serves.
    if let Some(restart) = &restart
        && let Some(on_trigger) = &restart.update.on_trigger
        && restart.update_hook().is_some()
    {
        on_trigger(UpdateTrigger {
            restart: Arc::clone(restart),
            voice: Arc::clone(&app_state.codex_voice),
        });
    }
    routes::spawn_web_model_supervisor(app_state.clone());
    routes::spawn_grok_webhooks(app_state.clone());
    // An exhibit never installs voice models; the full Web clears what installs left behind.
    if !web_mode.is_read_only() {
        routes::spawn_voice_model_cleanup(app_state.home.clone());
    }
    if !web_mode.is_read_only() {
        app_state
            .codex_voice
            .attach_held_chet(&app_state.home)
            .await;
        chet_group_input::spawn(app_state.clone());
    }
    routes::spawn_dots_events(app_state);
    if let Some(checker) = &update_checker {
        checker.set_serving(true);
    }
    // Also notify shutdown subscribers if the server fails before its graceful
    // shutdown future fires.
    let shutdown_after_server = web_shutdown.clone();
    let checker_at_shutdown = update_checker.clone();
    let server = async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = shutdown => {},
                _ = shutdown_signal() => {},
                _ = restart_rx.recv() => {},
            }
            if let Some(checker) = &checker_at_shutdown {
                checker.set_serving(false);
            }
            let _ = web_shutdown.send(());
            let _ = shutdown_started.send(());
        })
        .await
    };
    tokio::pin!(server);
    let (server_result, shutdown_was_sent) = tokio::select! {
        biased;
        result = &mut server => (result, shutdown_started_rx.try_recv().is_ok()),
        started = &mut shutdown_started_rx => {
            let result = match tokio::time::timeout(GRACEFUL_SHUTDOWN_TIMEOUT, &mut server).await {
                Ok(result) => result,
                Err(_) => {
                    tracing::warn!("Web graceful shutdown timed out; closing active connections");
                    Ok(())
                }
            };
            (result, started.is_ok())
        }
    };
    if !shutdown_was_sent {
        if let Some(checker) = &update_checker {
            checker.set_serving(false);
        }
        let _ = shutdown_after_server.send(());
    }
    let other_shutdown = async {
        if tokio::time::timeout(COMPONENT_SHUTDOWN_TIMEOUT, im_workers.shutdown())
            .await
            .is_err()
        {
            tracing::warn!("Web component shutdown timed out; cancelling remaining IM workers");
        }
        shutdown::browser_surfaces(&browser_surfaces).await;
    };
    tokio::join!(
        await_codex_voice_shutdown(voice_shutdown, VOICE_SHUTDOWN_TIMEOUT),
        other_shutdown,
    );
    if let Err(error) = web_runtime_state::clear_if_owner(&runtime_home) {
        tracing::warn!(%error, "failed to clear live Web binding");
    }
    server_result?;
    if matches!(restart_behavior, RestartBehavior::ReturnToSupervisor)
        && restart
            .as_ref()
            .is_some_and(|handle| handle.update_requested())
    {
        return Ok(ServeOutcome::UpdateRequested);
    }
    if restart.as_ref().is_some_and(|handle| handle.requested()) {
        match restart_behavior {
            RestartBehavior::ExitProcess => std::process::exit(75),
            RestartBehavior::ReturnToSupervisor => return Ok(ServeOutcome::RestartRequested),
            RestartBehavior::Disabled => {}
        }
    }
    Ok(ServeOutcome::Stopped(address))
}

fn environment_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

fn configured_cors_layer() -> Option<CorsLayer> {
    if environment_flag("CCCC_WEB_ALLOW_ANY_ORIGIN") {
        return Some(
            CorsLayer::new()
                .allow_origin(AllowOrigin::any())
                .allow_methods(AllowMethods::mirror_request())
                .allow_headers(AllowHeaders::mirror_request()),
        );
    }
    let origins = std::env::var("CCCC_WEB_CORS_ORIGINS")
        .ok()?
        .split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty() && *origin != "*")
        .filter_map(|origin| origin.parse().ok())
        .collect::<Vec<_>>();
    (!origins.is_empty()).then(|| {
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_methods(AllowMethods::mirror_request())
            .allow_headers(AllowHeaders::mirror_request())
            .allow_credentials(true)
    })
}

fn ensure_listener_auth(home: &HomeLayout, address: SocketAddr) -> Result<()> {
    let explicitly_allowed = environment_flag("CCCC_WEB_ALLOW_UNAUTHENTICATED");
    if !address.ip().is_loopback()
        && !explicitly_allowed
        && !AccessTokenStore::new(home.clone())?
            .list()?
            .iter()
            .any(|token| token.is_admin)
    {
        anyhow::bail!(
            "refusing non-loopback Web listener without an administrator access token; use CCCC_WEB_ALLOW_UNAUTHENTICATED=1 only behind a trusted local network boundary"
        );
    }
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let terminate = signal(SignalKind::terminate());
        if let Ok(mut terminate) = terminate {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = terminate.recv() => {},
            }
        } else {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
#[path = "lib_static_asset_tests.rs"]
mod static_asset_tests;

#[cfg(test)]
#[path = "lib_lifecycle_tests.rs"]
mod lifecycle_tests;

#[cfg(test)]
cccc_daemon::session_owner_test_entry!(crate::browser_launcher());
