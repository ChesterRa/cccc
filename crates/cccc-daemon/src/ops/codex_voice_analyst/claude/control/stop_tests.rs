use super::{Endpoint, list};
use crate::ops::codex_voice_analyst::{AnalystSession, LaunchConfig};
use cccc_contracts::ActorRuntime;
use cccc_core::{HomeLayout, local_sessions::NativeHost};
use std::time::Duration;

/// Exercise the real CLI and its real background job, without an API request.
/// Moving the bound socket leaves its listener and the managed job alive.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_claude_empty_session_resumes_without_a_prompt_after_control_gap() {
    if std::env::var("CCCC_CLAUDE_EMPTY_LIVE").as_deref() != Ok("1") {
        return;
    }
    let temp = tempfile::tempdir().expect("tempdir");
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize home");
    let root = temp.path().join("project");
    std::fs::create_dir(&root).expect("project");
    let config_dir =
        crate::ops::codex_voice_analyst::tests::configure_isolated_claude_project(&temp);
    let mut config = LaunchConfig::new(&root);
    config.runtime = ActorRuntime::Claude;
    config.environment.extend([
        (
            "CLAUDE_CONFIG_DIR".into(),
            config_dir.to_string_lossy().into_owned(),
        ),
        ("ANTHROPIC_BASE_URL".into(), "http://127.0.0.1:9".into()),
        (
            "ANTHROPIC_AUTH_TOKEN".into(),
            "cccc-local-input-test".into(),
        ),
    ]);
    let mut session = AnalystSession::launch(&home, config)
        .await
        .expect("launch real background job");
    let endpoint = Endpoint::resolve(&config_dir).expect("resolve real endpoint");
    let before = list(&endpoint).await.expect("capture live jobs before gap");
    let job = before
        .iter()
        .find(|job| job["sessionId"].as_str() == Some(session.thread_id()))
        .expect("owned session is listed");
    let short = job["short"]
        .as_str()
        .expect("owned job identity")
        .to_owned();
    let host = job["pid"]
        .as_u64()
        .and_then(|pid| NativeHost::capture(u32::try_from(pid).ok()?).ok())
        .expect("owned job host");
    let marker = temp.path().join("owned-resource");
    std::fs::write(&marker, []).expect("owned resource");
    session.cleanup_paths.push(marker.clone());

    let socket = std::path::PathBuf::from(&endpoint.address);
    let hidden = socket.with_extension("hidden");
    std::fs::rename(&socket, &hidden).expect("hide bound endpoint");
    let started = std::time::Instant::now();
    let restore = async {
        // Longer than the former two-second absence confirmation window.
        tokio::time::sleep(Duration::from_secs(4)).await;
        std::fs::rename(&hidden, &socket).expect("restore same bound endpoint");
        started.elapsed()
    };
    let stop = async {
        let stopped = session.stop(session.generation()).await;
        (stopped, started.elapsed())
    };
    let ((stopped, waited), gap) = tokio::join!(stop, restore);
    let released = !marker.exists();
    let after = list(&endpoint).await;
    let running = tokio::time::timeout(Duration::from_secs(2), async {
        while !host.has_exited() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .is_err();
    eprintln!(
        "real endpoint-gap capture: gap_ms={}, waited_ms={}, stop_success={}, running={running}",
        gap.as_millis(),
        waited.as_millis(),
        stopped.is_ok(),
    );
    // Remove the actual job even when the checks below fail.
    let cleaned = session.stop(session.generation()).await;

    assert!(gap >= Duration::from_secs(4));
    assert!(waited >= gap, "a missing endpoint is no proof of a stop");
    stopped.expect("the returned service stops the job");
    let after = after.expect("capture live jobs after return");
    assert!(
        !after.iter().any(|job| job["short"] == short),
        "a stopped job leaves the service's list"
    );
    assert!(!running, "a stopped job leaves no process");
    assert!(released, "a confirmed stop cleans owned resources");
    cleaned.expect("stopping again is harmless");
}
