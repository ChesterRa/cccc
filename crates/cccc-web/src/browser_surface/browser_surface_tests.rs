use super::*;
use base64::Engine;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

macro_rules! require_chrome {
    () => {
        if !chrome_available() {
            return;
        }
        let Some(_chrome_guard) = chrome_test_guard().await else {
            return;
        };
    };
}

#[cfg(target_os = "linux")]
async fn wait_for_fixture_document(page: &Page) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if page
                .evaluate("location.protocol === 'http:' && ['interactive', 'complete'].includes(document.readyState)")
                .await
                .ok()
                .and_then(|r| r.into_value::<bool>().ok()) == Some(true)
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("fixture document ready");
}

#[test]
fn extracts_google_account_route_from_completion_url() {
    assert_eq!(
        authuser_from_url("https://notebooklm.google.com/?authuser=2"),
        2
    );
    assert_eq!(
        authuser_from_url("https://notebooklm.google.com/u/3/notebook/x"),
        3
    );
    assert_eq!(authuser_from_url("https://notebooklm.google.com/"), 0);
}

#[tokio::test]
async fn composer_readiness_waits_for_login_and_interactive_verification() {
    require_chrome!();
    let (url, server) = local_page(
        r#"<!doctype html><button data-testid="login-button">Log in</button><textarea id="prompt-textarea">User draft</textarea>"#,
    )
    .await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let key = "readiness";
    manager
        .open(key, &temp.path().join("profile"), &url, 800, 600)
        .await
        .expect("open");
    let page = manager
        .sessions
        .lock()
        .await
        .get(key)
        .expect("session")
        .page
        .clone();
    let guest = manager.prompt_readiness(key).await.expect("guest state");
    assert_eq!(guest["ready"], false);
    assert_eq!(guest["login_required"], true);
    assert_eq!(guest["verification_required"], false);

    // Background JavaScript detection also runs on ordinary provider pages.
    page.evaluate(
        r#"document.querySelector('button').hidden = true;
        const background = document.createElement('script');
        background.type = 'application/json';
        background.src = '/cdn-cgi/challenge-platform/h/g/jsd/r/normal';
        document.head.append(background);"#,
    )
    .await
    .expect("sign in");
    assert_eq!(
        manager.prompt_readiness(key).await.expect("signed in")["ready"],
        true
    );
    page.evaluate(
        r#"const challenge = document.createElement('script');
        challenge.id = 'challenge'; challenge.type = 'application/json';
        challenge.src = '/cdn-cgi/challenge-platform/h/g/orchestrate/chl_page/v1';
        document.head.append(challenge);"#,
    )
    .await
    .expect("verification page");
    let challenge = manager
        .prompt_readiness(key)
        .await
        .expect("challenge state");
    assert_eq!(challenge["ready"], false);
    assert_eq!(challenge["verification_required"], true);
    page.evaluate("document.querySelector('#challenge').remove()")
        .await
        .expect("verification complete");
    assert_eq!(
        manager.prompt_readiness(key).await.expect("recovered")["ready"],
        true
    );
    let draft: String = page
        .evaluate("document.querySelector('textarea').value")
        .await
        .expect("draft")
        .into_value()
        .expect("text");
    assert_eq!(draft, "User draft");
    manager.close(key).await.expect("close");
    server.abort();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn interactive_system_browser_keeps_native_mode_and_reuses_its_session() {
    require_chrome!();
    if !std::path::Path::new("/usr/bin/Xvfb").is_file() {
        return;
    }
    let (url, server) = local_page("<textarea id='prompt-textarea'></textarea>").await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let profile = temp.path().join("profile");
    let opened = manager
        .ensure_open_shared_system("interactive", &profile, &url, 800, 600)
        .await
        .expect("system browser");
    let page = manager
        .sessions
        .lock()
        .await
        .get("interactive")
        .expect("session")
        .page
        .clone();
    wait_for_fixture_document(&page).await;
    let automated: bool = page
        .evaluate("navigator.webdriver")
        .await
        .expect("browser mode")
        .into_value()
        .expect("mode");
    assert!(
        !automated,
        "interactive system browser must not enable Chrome automation mode"
    );
    assert!(
        opened["metadata"]["cdp_port"]
            .as_u64()
            .is_some_and(|port| port > 0)
    );
    page.evaluate(
        "window.reuseMarker = true; document.querySelector('textarea').value = 'Keep draft'",
    )
    .await
    .expect("interact");
    let reused = manager
        .ensure_open_shared_system("interactive", &profile, &url, 800, 600)
        .await
        .expect("reuse");
    assert_eq!(opened["metadata"]["pid"], reused["metadata"]["pid"]);
    let kept: bool = page.evaluate("window.reuseMarker === true && document.querySelector('textarea').value === 'Keep draft'").await.expect("read state").into_value().expect("state");
    assert!(
        kept,
        "reopening the surface must preserve the page and draft"
    );
    manager.close("interactive").await.expect("close");
    manager.shutdown_all().await.expect("shared owner cleanup");
    server.abort();
}

#[tokio::test]
async fn launches_chromium_and_captures_nonempty_frame() {
    require_chrome!();
    let (url, server) = local_page(
        "<!doctype html><html><body style='background:#fff'><h1>CCCC browser frame</h1><input autofocus></body></html>",
    )
    .await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let state = manager
        .open(
            "g_test::slot-1",
            &temp.path().join("profile"),
            &url,
            1120,
            760,
        )
        .await
        .expect("open");
    assert_eq!(state["state"], "ready");
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    let frame = manager.frame("g_test::slot-1").await.expect("frame");
    let image = base64::engine::general_purpose::STANDARD
        .decode(frame["data_base64"].as_str().expect("base64"))
        .expect("jpeg");
    assert!(image.len() > 1_000);
    assert_eq!(&image[..2], &[0xff, 0xd8]);
    assert_eq!(frame["width"], 1120);
    assert_eq!(frame["height"], 760);
    assert!(manager.close("g_test::slot-1").await.expect("close"));
    server.abort();
}

#[tokio::test]
async fn open_completes_after_dom_content_loaded_without_waiting_for_subresources() {
    require_chrome!();
    let (url, server) = page_with_stalled_subresource().await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();

    let state = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        manager.open(
            "dom-content-loaded",
            &temp.path().join("profile"),
            &url,
            800,
            600,
        ),
    )
    .await
    .expect("open must not wait for the stalled image")
    .expect("open browser");

    assert_eq!(state["state"], "ready");
    let page = manager
        .sessions
        .lock()
        .await
        .get("dom-content-loaded")
        .expect("browser session")
        .page
        .clone();
    let heading: String = page
        .evaluate("document.querySelector('h1')?.textContent || ''")
        .await
        .expect("evaluate destination document")
        .into_value()
        .expect("heading text");
    assert_eq!(heading, "DOMContentLoaded");
    assert!(manager.close("dom-content-loaded").await.expect("close"));
    server.abort();
}

#[tokio::test]
async fn concurrent_ensure_open_reuses_one_profile_owner() {
    require_chrome!();
    let (url, server) = local_page("CCCC concurrent browser").await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let profile = temp.path().join("profile");

    let (first, second) = tokio::join!(
        manager.ensure_open("web-model::g_test::actor", &profile, &url, 800, 600),
        manager.ensure_open("web-model::g_test::actor", &profile, &url, 800, 600),
    );
    let first = first.expect("first open");
    let second = second.expect("second open");

    assert_eq!(first["started_at"], second["started_at"]);
    assert_eq!(manager.sessions.lock().await.len(), 1);
    assert!(
        manager
            .close("web-model::g_test::actor")
            .await
            .expect("close")
    );
    server.abort();
}

#[tokio::test]
async fn reopens_same_profile_after_process_exit() {
    require_chrome!();
    let (url, server) = local_page("CCCC reopen browser").await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let profile = temp.path().join("profile");

    manager
        .open("restartable", &profile, &url, 800, 600)
        .await
        .expect("first open");
    manager
        .open("restartable", &profile, &url, 800, 600)
        .await
        .expect("second open");

    assert!(manager.close("restartable").await.expect("close"));
    server.abort();
}

#[tokio::test]
async fn info_reaps_a_finished_browser_handler_instead_of_reporting_active() {
    require_chrome!();
    let (url, server) = local_page("CCCC browser exit status").await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let key = "browser-exit-status";

    manager
        .open(key, &temp.path().join("profile"), &url, 800, 600)
        .await
        .expect("open");
    manager
        .sessions
        .lock()
        .await
        .get_mut(key)
        .expect("session")
        .owner
        .read()
        .await
        .handler
        .abort();
    tokio::task::yield_now().await;

    let status = manager.info(key).await;

    assert_eq!(status["active"], false);
    assert_eq!(status["state"], "failed");
    assert_eq!(status["error"]["code"], "browser_surface_process_exited");
    assert!(manager.sessions.lock().await.get(key).is_none());
    server.abort();
}

#[tokio::test]
async fn close_releases_key_for_a_different_profile() {
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let first_profile = temp.path().join("profile-1");
    let second_profile = temp.path().join("profile-2");

    manager
        .register_profile("space-provider::notebooklm", &first_profile)
        .await
        .expect("register first profile");
    assert!(
        !manager
            .close("space-provider::notebooklm")
            .await
            .expect("close inactive registration")
    );
    manager
        .register_profile("space-provider::notebooklm", &second_profile)
        .await
        .expect("register replacement profile");

    assert_eq!(
        manager
            .key_profiles
            .lock()
            .await
            .get("space-provider::notebooklm"),
        Some(&second_profile)
    );
}

#[tokio::test]
async fn inactive_stale_profile_is_replaced_for_the_same_key() {
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let first_profile = temp.path().join("profile-1");
    let second_profile = temp.path().join("profile-2");

    manager
        .register_profile("space-provider::notebooklm", &first_profile)
        .await
        .expect("register stale profile");
    manager
        .register_profile("space-provider::notebooklm", &second_profile)
        .await
        .expect("replace inactive stale profile");

    assert_eq!(
        manager
            .key_profiles
            .lock()
            .await
            .get("space-provider::notebooklm"),
        Some(&second_profile)
    );
}

#[tokio::test]
async fn failed_open_releases_profile_registration() {
    require_chrome!();
    let (url, server) = local_page("CCCC failed open cleanup").await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let profile = temp.path().join("profile");
    let invalid_storage = json!({"cookies":"not-an-array"});

    manager
        .open_seeded(
            "failed-open",
            &profile,
            &url,
            800,
            600,
            Some(&invalid_storage),
        )
        .await
        .expect_err("invalid cookies should fail initialization");

    assert!(
        !manager
            .key_profiles
            .lock()
            .await
            .contains_key("failed-open")
    );
    server.abort();
}

#[tokio::test]
async fn open_and_close_share_one_profile_lifecycle_boundary() {
    require_chrome!();
    let (url, server) = local_page("CCCC open close race").await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let profile = temp.path().join("profile");

    manager
        .open("race", &profile, &url, 800, 600)
        .await
        .expect("initial open");
    let (opened, closed) = tokio::join!(
        manager.open("race", &profile, &url, 800, 600),
        manager.close("race"),
    );

    opened.expect("racing open");
    closed.expect("racing close");
    let _ = manager.close("race").await;
    server.abort();
}

#[tokio::test]
async fn shutdown_closes_all_browser_processes() {
    require_chrome!();
    let (url, server) = local_page("CCCC shutdown browser").await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let profile = temp.path().join("profile");

    manager
        .open("shutdown-test", &profile, &url, 800, 600)
        .await
        .expect("open");

    assert_eq!(manager.shutdown_all().await.expect("shutdown"), 1);
    assert!(manager.sessions.lock().await.is_empty());
    assert!(
        manager
            .open("shutdown-test", &profile, &url, 800, 600)
            .await
            .expect_err("open after shutdown must fail")
            .to_string()
            .contains("shutting down")
    );
    server.abort();
}

pub(super) async fn local_page(body: &'static str) -> (String, JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        // Chromium can preconnect without sending a request. Serve connections
        // independently so an idle socket cannot block another browser's page.
        // Dropping the server also aborts its connection tasks.
        let mut connections = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else { return };
                    connections.spawn(async move {
                        let mut request = [0_u8; 2048];
                        if !matches!(stream.read(&mut request).await, Ok(size) if size > 0) {
                            return;
                        }
                        let _ = stream
                            .write_all(
                                format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                    body.len()
                                )
                                .as_bytes(),
                            )
                            .await;
                    });
                }
                _ = connections.join_next(), if !connections.is_empty() => {}
            }
        }
    });
    (format!("http://{address}"), server)
}

async fn page_with_stalled_subresource() -> (String, JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut request = [0_u8; 2048];
                let Ok(read) = stream.read(&mut request).await else {
                    return;
                };
                if String::from_utf8_lossy(&request[..read]).starts_with("GET /never ") {
                    futures_util::future::pending::<()>().await;
                    return;
                }
                let body = "<!doctype html><html><body><h1>DOMContentLoaded</h1><img src='/never'></body></html>";
                let _ = stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
            });
        }
    });
    (format!("http://{address}"), server)
}

#[tokio::test]
async fn navigation_accepts_a_committed_document_when_evaluation_is_interrupted() {
    use chromiumoxide::cdp::browser_protocol::page::EventDomContentEventFired;
    use chromiumoxide::error::CdpError;
    use futures_util::StreamExt;

    require_chrome!();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listen");
    let url = format!("http://{}/", listener.local_addr().expect("address"));
    let app = axum::Router::new().route(
        "/",
        axum::routing::get(|| async {
            (
                [("cross-origin-opener-policy", "same-origin")],
                axum::response::Html("<!doctype html><title>Committed document</title>"),
            )
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let temp = tempfile::tempdir().expect("tempdir");
    let mut owner = BrowserOwner::launch(
        temp.path(),
        800,
        600,
        BrowserMode::Headless,
        false,
        None,
        None,
    )
    .await
    .expect("launch Chrome");
    let page = owner
        .browser
        .new_page("about:blank")
        .await
        .expect("blank tab");
    let mut dom_content_loaded = page
        .event_listener::<EventDomContentEventFired>()
        .await
        .expect("listen before navigation");
    let encoded_url = serde_json::to_string(&url).expect("encode URL");
    // Keep Runtime.evaluate pending while COOP forces a different renderer.
    let evaluation = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        page.evaluate(format!(
            "window.location.assign({encoded_url}); new Promise(() => {{}})"
        )),
    )
    .await;
    let result = async {
        let Ok(Err(CdpError::Chrome(error))) = evaluation else {
            anyhow::bail!("expected an evaluation interrupted by navigation: {evaluation:?}");
        };
        anyhow::ensure!(
            error.code == -32000 && error.message == "Inspected target navigated or closed",
            "unexpected Chrome error: {error}"
        );
        navigation::complete_navigation_start(&page, &url, Err(CdpError::Chrome(error.clone())))
            .await?;
        tokio::time::timeout(std::time::Duration::from_secs(5), dom_content_loaded.next())
            .await
            .context("wait for DOMContentLoaded after renderer switch")?
            .context("browser closed before DOMContentLoaded")?;
        let wrong_url = format!("{url}other");
        let wrong_document =
            navigation::complete_navigation_start(&page, &wrong_url, Err(CdpError::Chrome(error)))
                .await;
        anyhow::ensure!(wrong_document.is_err(), "accepted an unrelated document");
        Ok::<(), anyhow::Error>(())
    }
    .await;
    owner.stop().await.expect("stop Chrome");
    server.abort();
    result.expect("accept the committed navigation");
}

#[tokio::test]
async fn restores_seeded_cookie_and_detects_real_auth_tokens() {
    require_chrome!();
    let (url, server) = local_page(
        "<!doctype html><script>globalThis.WIZ_global_data={SNlM0e:'csrf',FdrFJe:'session'}</script>",
    )
    .await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    let seed = json!({"cookies":[{
        "name":"SID", "value":"present", "url":url, "path":"/",
        "secure":false, "httpOnly":false
    }]});
    manager
        .open_seeded(
            "notebooklm-test",
            &temp.path().join("profile"),
            &url,
            800,
            600,
            Some(&seed),
        )
        .await
        .expect("open seeded browser");
    let page = manager
        .sessions
        .lock()
        .await
        .get("notebooklm-test")
        .expect("browser session")
        .page
        .clone();
    let cookie: String = page
        .evaluate("document.cookie")
        .await
        .expect("evaluate cookie")
        .into_value()
        .expect("cookie string");
    assert!(cookie.contains("SID=present"));
    assert!(
        manager
            .notebooklm_auth_ready("notebooklm-test")
            .await
            .expect("auth probe")
    );
    assert!(manager.close("notebooklm-test").await.expect("close"));
    server.abort();
}

#[tokio::test]
async fn special_key_command_applies_native_input_behavior() {
    require_chrome!();
    let (url, server) = local_page(
        "<!doctype html><input id='email' autofocus value='waterbang@'><script>email.setSelectionRange(email.value.length,email.value.length)</script>",
    )
    .await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    manager
        .open(
            "keyboard-test",
            &temp.path().join("profile"),
            &url,
            800,
            600,
        )
        .await
        .expect("open browser");
    manager
        .sessions
        .lock()
        .await
        .get("keyboard-test")
        .expect("browser session")
        .page
        .evaluate("document.querySelector('#email').focus()")
        .await
        .expect("focus input");
    manager
        .command("keyboard-test", &json!({"t":"key","key":"Backspace"}))
        .await
        .expect("press backspace");
    let page = manager
        .sessions
        .lock()
        .await
        .get("keyboard-test")
        .expect("browser session")
        .page
        .clone();
    let value: String = page
        .evaluate("document.querySelector('#email').value")
        .await
        .expect("read input")
        .into_value()
        .expect("input value");
    assert_eq!(value, "waterbang");
    assert!(manager.close("keyboard-test").await.expect("close"));
    server.abort();
}

#[tokio::test]
async fn click_command_preserves_the_requested_mouse_button() {
    require_chrome!();
    let (url, server) = local_page(
        "<!doctype html><style>html,body{margin:0}#target{width:300px;height:300px}</style><div id='target'>target</div><script>target.addEventListener('contextmenu',event=>{event.preventDefault();document.body.dataset.button=String(event.button)})</script>",
    )
    .await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    manager
        .open(
            "mouse-button-test",
            &temp.path().join("profile"),
            &url,
            800,
            600,
        )
        .await
        .expect("open browser");

    manager
        .command(
            "mouse-button-test",
            &json!({"t":"click","x":100,"y":100,"button":"right"}),
        )
        .await
        .expect("right click");
    let page = manager
        .sessions
        .lock()
        .await
        .get("mouse-button-test")
        .expect("browser session")
        .page
        .clone();
    let button: String = page
        .evaluate("document.body.dataset.button || ''")
        .await
        .expect("read context-menu button")
        .into_value()
        .expect("button value");

    assert_eq!(button, "2");
    assert!(manager.close("mouse-button-test").await.expect("close"));
    server.abort();
}

#[tokio::test]
async fn core_interaction_commands_complete_a_real_page_journey() {
    require_chrome!();
    let (url, server) = local_page(
        "<!doctype html><style>html,body{margin:0}#input{position:absolute;left:20px;top:20px;width:240px;height:50px}</style><input id='input'><script>sessionStorage.loads=String(Number(sessionStorage.loads||0)+1)</script>",
    )
    .await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    manager
        .open(
            "navigate-test",
            &temp.path().join("profile"),
            &url,
            800,
            600,
        )
        .await
        .expect("open browser");
    let page = manager
        .sessions
        .lock()
        .await
        .get("navigate-test")
        .expect("browser session")
        .page
        .clone();
    let start_url = page
        .url()
        .await
        .expect("read start URL")
        .expect("start URL");

    manager
        .command(
            "navigate-test",
            &json!({"t":"click","x":100,"y":45,"button":"left"}),
        )
        .await
        .expect("focus input");
    manager
        .command("navigate-test", &json!({"t":"text","text":"hello"}))
        .await
        .expect("insert text");
    manager
        .command("navigate-test", &json!({"t":"key","key":"Backspace"}))
        .await
        .expect("press key");
    let value: String = page
        .evaluate("document.querySelector('#input').value")
        .await
        .expect("read input")
        .into_value()
        .expect("input value");
    assert_eq!(value, "hell");

    manager
        .command(
            "navigate-test",
            &json!({"t":"resize","width":960,"height":720}),
        )
        .await
        .expect("resize");
    let viewport: Value = page
        .evaluate("({width:window.innerWidth,height:window.innerHeight})")
        .await
        .expect("read viewport")
        .into_value()
        .expect("viewport");
    assert_eq!(viewport, json!({"width":960,"height":720}));

    let target = format!("{url}/next");

    manager
        .command("navigate-test", &json!({"t":"navigate","url":target}))
        .await
        .expect("navigate");
    let observed = page
        .url()
        .await
        .expect("read browser URL")
        .expect("browser URL");

    assert_eq!(observed, target);
    assert_eq!(manager.info("navigate-test").await["url"], target);
    manager
        .command("navigate-test", &json!({"t":"refresh"}))
        .await
        .expect("refresh");
    let loads: String = page
        .evaluate("sessionStorage.loads")
        .await
        .expect("read load count")
        .into_value()
        .expect("load count");
    assert_eq!(loads, "3");

    manager
        .command("navigate-test", &json!({"t":"back"}))
        .await
        .expect("back");
    assert_eq!(
        page.url().await.expect("read back URL"),
        Some(start_url.clone())
    );
    assert_eq!(manager.info("navigate-test").await["url"], start_url);
    assert!(manager.close("navigate-test").await.expect("close"));
    server.abort();
}

#[tokio::test]
async fn scroll_command_targets_the_nested_container_under_the_pointer() {
    require_chrome!();
    let (url, server) = local_page(
        "<!doctype html><style>html,body{margin:0;height:100%;overflow:hidden}#scroller{width:400px;height:300px;overflow:auto}#content{height:2000px}</style><div id='scroller'><div id='content'>scroll target</div></div>",
    )
    .await;
    let temp = tempfile::tempdir().expect("tempdir");
    let manager = BrowserSurfaces::default();
    manager
        .open("scroll-test", &temp.path().join("profile"), &url, 800, 600)
        .await
        .expect("open browser");

    manager
        .command(
            "scroll-test",
            &json!({"t":"scroll","x":200,"y":150,"dx":0,"dy":240}),
        )
        .await
        .expect("dispatch wheel");
    let page = manager
        .sessions
        .lock()
        .await
        .get("scroll-test")
        .expect("browser session")
        .page
        .clone();
    // The wheel is applied asynchronously after dispatch; a loaded runner can take
    // well over a fixed delay, so wait for the position instead of sleeping.
    let mut scroll_top = 0.0;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        scroll_top = page
            .evaluate("document.querySelector('#scroller').scrollTop")
            .await
            .expect("read nested scroll position")
            .into_value()
            .expect("numeric scroll position");
        if scroll_top >= 200.0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    assert!(
        scroll_top >= 200.0,
        "nested container did not scroll: {scroll_top}"
    );
    assert!(manager.close("scroll-test").await.expect("close"));
    server.abort();
}

fn chrome_available() -> bool {
    [
        "/opt/homebrew/bin/chromium",
        "/usr/bin/chromium",
        "/usr/bin/google-chrome",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    ]
    .iter()
    .any(|path| std::path::Path::new(path).is_file())
}

#[test]
fn classifies_only_group_owned_browser_sessions() {
    assert_eq!(session_group_id("g_one::presentation"), Some("g_one"));
    assert_eq!(session_group_id("web-model::g_two::actor"), Some("g_two"));
    assert_eq!(session_group_id("space-provider::notebooklm"), None);
    assert_eq!(
        session_actor("web-model::g_two::actor"),
        Some(("g_two", "actor"))
    );
    assert_eq!(session_actor("g_one::presentation"), None);
}

mod kept_contract;
mod local_page_tests;
mod resource_cleanup;

mod page_enumeration;

#[cfg(target_os = "linux")]
mod shared_owner;

#[cfg(target_os = "linux")]
mod held_owner;
