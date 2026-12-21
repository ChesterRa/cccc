use super::*;
use base64::Engine;
use cccc_contracts::ActorRuntime;
use chromiumoxide::cdp::browser_protocol::fetch::{
    EnableParams, EventRequestPaused, FulfillRequestParams,
};
use futures_util::StreamExt;
use std::path::Path;

#[cfg(target_os = "linux")]
#[tokio::test]
async fn preview_and_saved_alignment_preserve_attachment_only_drafts() {
    if crate::system_browser_path().is_none() || !Path::new("/usr/bin/Xvfb").is_file() {
        return;
    }
    let Some(_chrome) = crate::browser_surface::chrome_test_guard().await else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
    let groups = GroupStore::new(home.clone()).expect("groups");
    let mut group = groups.create("draft", "").expect("group");
    let mut actor = cccc_contracts::Actor::new("a");
    actor.runtime = ActorRuntime::WebModel;
    actor.enabled = false;
    cccc_core::actors::add(&mut group, actor).expect("actor");
    groups.save(&group).expect("save");
    let generation = &group.actors[0].generation;
    let gid = &group.group_id;
    use cccc_core::web_model_connectors as bindings;
    let connector = bindings::configure(&home).expect("configure");
    let id = connector["connector"]["connector_id"].as_str().expect("id");
    let pair = bindings::begin_pairing(&home, id, gid, "a", generation, false).expect("begin");
    bindings::accept_pairing(&home, id, pair["code"].as_str().expect("code"), "fixture")
        .expect("accept");
    bindings::confirm_pairing(
        &home,
        id,
        gid,
        "a",
        generation,
        pair["pairing_id"].as_str().expect("pair"),
        "https://chatgpt.com/c/saved",
    )
    .expect("confirm");
    let shutdown = tokio::sync::broadcast::channel(1).0;
    let (_, _, _, state) = crate::app_with_shutdown(
        home.clone(),
        shutdown,
        crate::WebMode::Normal,
        None,
        crate::LiveBinding {
            host: "127.0.0.1".into(),
            port: 0,
        },
        "draft-fixture".into(),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listen");
    let local = format!("http://{}/", listener.local_addr().expect("address"));
    let server = tokio::spawn(async move {
        axum::serve(listener, Router::new().fallback(|| async { "fixture" })).await
    });
    let key = key(gid, "a");
    state
        .browser_surfaces
        .ensure_open_shared_actor(
            &key,
            &super::super::web_model_shared_browser::profile(&state, "chatgpt_web"),
            &local,
            (800, 600),
            &crate::browser_surface::actor_identity(&group.actors[0]),
            "",
        )
        .await
        .expect("open");
    let page = state
        .browser_surfaces
        .sessions
        .lock()
        .await
        .get(&key)
        .expect("session")
        .page
        .clone();
    // Shared Actor open exposes the window before navigation finishes. Wait for
    // this local fixture before installing interception for the next navigation.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if page
                .evaluate("location.protocol === 'http:' && document.readyState === 'complete'")
                .await
                .ok()
                .and_then(|r| r.into_value::<bool>().ok())
                == Some(true)
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("fixture navigation complete");
    let mut events = page
        .event_listener::<EventRequestPaused>()
        .await
        .expect("events");
    page.execute(EnableParams::default())
        .await
        .expect("intercept");
    let responder = page.clone();
    let intercept = tokio::spawn(async move {
        while let Some(e) = events.next().await {
            let mut response = FulfillRequestParams::new(e.request_id.clone(), 200);
            response.body = Some(base64::engine::general_purpose::STANDARD.encode(
                "<!doctype html><form><textarea id=prompt-textarea></textarea><input type=file><button type=submit>Send</button></form>"
            ).into());
            if responder.execute(response).await.is_err() {
                break;
            }
        }
    });
    page.goto("https://chatgpt.com/c/draft")
        .await
        .expect("offline conversation");
    page.evaluate("() => { const d = new DataTransfer(); d.items.add(new File(['draft'], 'unsent.txt')); document.querySelector('input').files = d.files; }").await.expect("select file");
    let inspected = state
        .browser_surfaces
        .prompt_readiness(&key)
        .await
        .expect("readiness");
    assert_eq!(inspected["composer_chars"], 0);
    assert_eq!(inspected["running"], false);
    // This page is not the saved chat, and its box holds a file. Choosing a
    // conversation is refused while the draft is there, so health names it first.
    let health =
        payload(&state, gid, "a", true).await.expect("health").0["result"]["health_snapshot"]
            .clone();
    assert_eq!(health["target"]["state"], "unavailable");
    assert_eq!(health["next_action"]["recommended"], "clear_composer");
    ensure_open_for_actor(&state, gid, "a", 800, 600)
        .await
        .expect("open viewer");
    let aligned_url = page.url().await.expect("url");
    let preview = bind_current(State(state.clone()), Json(json!({"group_id":gid,"actor_id":"a","conversation_url":"https://chatgpt.com/c/another"}))).await;
    let final_url = page.url().await.expect("url");
    let files = page
        .evaluate("document.querySelector('input').files.length")
        .await
        .expect("files")
        .into_value::<u64>()
        .expect("count");
    // A hidden legacy editor precedes the live thread. Its attachment
    // preview is a sibling of the inner composer wrapper in the live form.
    page.evaluate(r#"() => {
        document.body.innerHTML = `<main><form hidden><textarea id=prompt-textarea></textarea></form>
            <form data-thread-find-composer data-composer-placement="bottom">
              <div class=attachment-preview>draft.pdf</div>
              <div class=composer-inner data-composer-body><div class=ProseMirror data-composer-markdown
                role=textbox contenteditable=true style="height:36px"></div></div>
            </form></main>`;
    }"#).await.expect("two forms");
    let destination =
        json!({"group_id":gid,"actor_id":"a","conversation_url":"https://chatgpt.com/c/another"});
    for (change, ready, chars, attachment, running) in [
        ("void 0", true, 0, true, false),
        (
            "document.querySelector('.ProseMirror').setAttribute('aria-disabled', 'true')",
            false,
            0,
            true,
            false,
        ),
        (
            "document.querySelector('.ProseMirror').removeAttribute('aria-disabled'); document.querySelector('form').hidden=false",
            false,
            0,
            true,
            false,
        ),
        (
            "document.querySelector('.attachment-preview').remove(); document.body.insertAdjacentHTML('beforeend', '<button>Stop</button>')",
            false,
            0,
            false,
            true,
        ),
        (
            "document.querySelector('button').remove(); document.querySelector('.ProseMirror').textContent='keep'",
            false,
            4,
            false,
            false,
        ),
        (
            "document.querySelector('form').hidden=true; document.querySelector('.ProseMirror').setAttribute('aria-readonly', 'true')",
            false,
            4,
            false,
            false,
        ),
    ] {
        page.evaluate(change).await.expect("set draft");
        let check = state
            .browser_surfaces
            .prompt_readiness(&key)
            .await
            .expect("inspect drafts");
        assert_eq!(check["ready"], ready);
        assert_eq!(check["composer_chars"], chars);
        assert_eq!(check["composer_has_attachments"], attachment);
        assert_eq!(check["running"], running);
        assert!(
            bind_current(State(state.clone()), Json(destination.clone()))
                .await
                .is_err()
        );
        assert_eq!(
            page.url().await.expect("preserve conversation"),
            aligned_url
        );
    }
    assert_eq!(
        page.evaluate("document.querySelector('.ProseMirror').textContent")
            .await
            .expect("read draft")
            .into_value::<String>()
            .expect("text"),
        "keep"
    );
    // An explicit preview can leave an empty page even though it can't send.
    page.evaluate("document.querySelector('form').hidden=false; document.querySelector('.ProseMirror').removeAttribute('aria-readonly'); document.querySelector('.ProseMirror').textContent=''")
        .await
        .expect("clear");
    let _ = bind_current(State(state.clone()), Json(destination))
        .await
        .expect("empty preview");
    assert_eq!(
        page.url().await.expect("preview").as_deref(),
        Some("https://chatgpt.com/c/another")
    );
    state
        .browser_surfaces
        .shutdown_all()
        .await
        .expect("cleanup");
    intercept.abort();
    server.abort();
    assert_eq!(
        aligned_url.as_deref(),
        Some("https://chatgpt.com/c/draft"),
        "viewer alignment must preserve an upload"
    );
    assert!(
        preview.is_err(),
        "preview must reject an attachment-only draft"
    );
    assert_eq!(final_url, aligned_url);
    assert_eq!(files, 1, "selected file must survive both actions");
}
