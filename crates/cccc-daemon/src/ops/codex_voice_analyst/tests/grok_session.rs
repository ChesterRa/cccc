use super::super::{
    AcpClient, AnalystSession, ManagedProtocol, SessionPurpose, WorkspaceBinding,
    acp::{PermissionPolicy, PromptCompletion},
    grok, process,
};
use crate::ops::codex_voice_lifecycle::{
    AnalystLifecycle, AnalystLifecycleEvent, VoiceDelegationAdmission,
};
use cccc_contracts::ActorRuntime;
use cccc_core::HomeLayout;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

#[path = "grok_socket_fixture.rs"]
mod socket_fixture;

const FAKE_SESSION_ID: &str = "01a0623c-19b3-7ec3-b777-95e24279ec67";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejected_actor_grok_resume_never_creates_a_replacement_session() {
    let temp = socket_fixture::tempdir();
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let executable = temp.path().join("grok");
    std::fs::write(&executable, r#"#!/usr/bin/env python3
import json, signal, sys
from pathlib import Path
if 'leader' in sys.argv:
    while True: signal.pause()
for line in sys.stdin:
    r=json.loads(line)
    with open(Path.cwd()/'requests.jsonl','a') as f: f.write(json.dumps(r)+'\n')
    if r['method']=='session/load':
        reply={'error':{'code':-32602,'message':'saved session unavailable'}}
    else:
        reply={'result':{'protocolVersion':1,'agentCapabilities':{'loadSession':True},'sessionId':'unwanted-new-session'}}
    print(json.dumps({'jsonrpc':'2.0','id':r['id'],**reply}),flush=True)
"#).expect("fixture");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).expect("mode");
    let prepared = grok::prepare(
        &home,
        &[executable.to_string_lossy().into_owned()],
        &BTreeMap::new(),
        "resume-rejected",
        None,
    )
    .expect("prepare");
    let result = grok::launch(
        prepared,
        temp.path(),
        &BTreeMap::new(),
        &[],
        "resume-rejected",
        SessionPurpose::Actor,
        Some(FAKE_SESSION_ID),
    )
    .await;
    assert!(result.is_err());
    let requests: Vec<Value> = std::fs::read_to_string(temp.path().join("requests.jsonl"))
        .expect("requests")
        .lines()
        .map(|line| serde_json::from_str(line).expect("JSON"))
        .collect();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["method"], "initialize");
    assert_eq!(requests[1]["method"], "session/load");
    assert_eq!(requests[1]["params"]["sessionId"], FAKE_SESSION_ID);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn grok_sign_in_refusal_of_a_new_session_is_typed_and_cleans_up_its_processes() {
    use super::super::AcpAuthenticationRequired;

    // The leader really listens on its socket and the ACP client waits for it, so the
    // cleanup checks below look at a socket and processes that existed.
    let temp = socket_fixture::tempdir();
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let executable = temp.path().join("grok");
    std::fs::write(
        &executable,
        r#"#!/usr/bin/env python3
import json, os, signal, socket, sys, time
from pathlib import Path
path = sys.argv[sys.argv.index('--leader-socket') + 1]
if 'leader' in sys.argv:
    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    server.bind(path)
    server.listen(1)
    # Published whole, so the client below never acts before this evidence exists.
    (Path.cwd()/'leader.json.tmp').write_text(json.dumps({'pid': os.getpid(), 'socket': path}))
    os.replace(Path.cwd()/'leader.json.tmp', Path.cwd()/'leader.json')
    while True: signal.pause()
while not (Path.cwd()/'leader.json').exists():
    time.sleep(0.01)
for line in sys.stdin:
    r = json.loads(line)
    if r['method'] == 'initialize':
        reply = {'result': {'protocolVersion': 1, 'agentCapabilities': {'loadSession': True}}}
    else:
        (Path.cwd()/'acp.json').write_text(json.dumps({'pid': os.getpid(), 'refused': r['method']}))
        # Grok Build 2.0.13, signed out, answers session setup this way.
        reply = {'error': {'code': -32000, 'message': 'Authentication required',
                           'data': 'no auth method id provided'}}
    print(json.dumps({'jsonrpc': '2.0', 'id': r['id'], **reply}), flush=True)
"#,
    )
    .expect("fixture");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).expect("mode");
    for (resume, expected, method) in [
        (
            None,
            Some(AcpAuthenticationRequired::GrokSignIn),
            "session/new",
        ),
        // A refused load stays with Grok's resume handling.
        (Some(FAKE_SESSION_ID), None, "session/load"),
    ] {
        for evidence in ["leader.json", "acp.json"] {
            let _ = std::fs::remove_file(temp.path().join(evidence));
        }
        let prepared = grok::prepare(
            &home,
            &[executable.to_string_lossy().into_owned()],
            &BTreeMap::new(),
            "sign-in-refused",
            None,
        )
        .expect("prepare");
        let Err(error) = grok::launch(
            prepared,
            temp.path(),
            &BTreeMap::new(),
            &[],
            "sign-in-refused",
            SessionPurpose::Actor,
            resume,
        )
        .await
        else {
            panic!("a refused session setup must not launch");
        };
        assert_eq!(
            AcpAuthenticationRequired::from_io(&error),
            expected,
            "{resume:?}"
        );
        if expected.is_some() {
            assert!(error.to_string().contains("grok login"), "{error}");
        }
        let read = |name: &str| -> Value {
            serde_json::from_str(
                &std::fs::read_to_string(temp.path().join(name)).expect("fixture evidence"),
            )
            .expect("evidence JSON")
        };
        let leader = read("leader.json");
        let acp = read("acp.json");
        assert_eq!(acp["refused"], method);
        assert!(!Path::new(leader["socket"].as_str().expect("socket path")).exists());
        for pid in [&leader["pid"], &acp["pid"]] {
            let pid = i32::try_from(pid.as_i64().expect("pid")).expect("pid range");
            assert_eq!(
                nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None),
                Err(nix::errno::Errno::ESRCH),
                "{pid} still running"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn grok_launch_applies_explicit_model_and_effort_after_new_and_resume() {
    let temp = socket_fixture::tempdir();
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let executable = temp.path().join("grok");
    std::fs::write(&executable, r#"#!/usr/bin/env python3
import json, signal, sys
from pathlib import Path
if 'leader' in sys.argv:
    while True: signal.pause()
for line in sys.stdin:
    r=json.loads(line); p=r.get('params', {}); method=r['method']
    with open(Path.cwd()/'requests.jsonl','a') as f: f.write(json.dumps(r)+'\n')
    if method == 'initialize': result={'protocolVersion':1,'agentCapabilities':{'loadSession':True}}
    elif method in ['session/new','session/load']: result={'sessionId':'fixture-session'}
    elif method == 'session/set_config_option' and p['value'] == 'unavailable':
        print(json.dumps({'jsonrpc':'2.0','id':r['id'],'error':{'code':-32602,'message':'Unavailable model'}}),flush=True)
        continue
    else: result={}
    print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#).expect("fixture");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).expect("mode");
    for resume in [None, Some("fixture-session")] {
        let command = vec![
            executable.to_string_lossy().into_owned(),
            "--model=grok-4.7-build-fast".into(),
            "--reasoning-effort".into(),
            "medium".into(),
        ];
        let launched = launch(
            &home,
            temp.path(),
            &command,
            &BTreeMap::new(),
            resume,
            "profile",
        )
        .await
        .expect("launch");
        stop(launched).await;
        let requests =
            std::fs::read_to_string(temp.path().join("requests.jsonl")).expect("requests");
        let changes: Vec<Value> = requests
            .lines()
            .map(|s| serde_json::from_str::<Value>(s).expect("json"))
            .filter(|r| r["method"] == "session/set_config_option")
            .collect();
        assert_eq!(changes.len(), 2);
        assert_eq!(
            changes[0]["params"],
            json!({"sessionId":"fixture-session","configId":"model","value":"grok-4.7-build-fast"})
        );
        assert_eq!(
            changes[1]["params"],
            json!({"sessionId":"fixture-session","configId":"reasoning_effort","value":"medium"})
        );
        std::fs::remove_file(temp.path().join("requests.jsonl")).expect("clear fixture requests");
    }
    let command = vec![executable.to_string_lossy().into_owned()];
    let launched = launch(
        &home,
        temp.path(),
        &command,
        &BTreeMap::new(),
        Some("fixture-session"),
        "unchanged",
    )
    .await
    .expect("unconfigured launch");
    stop(launched).await;
    let requests = std::fs::read_to_string(temp.path().join("requests.jsonl")).expect("requests");
    assert!(!requests.contains("session/set_config_option"));
    let command = vec![
        executable.to_string_lossy().into_owned(),
        "-m".into(),
        "unavailable".into(),
    ];
    assert!(
        launch(
            &home,
            temp.path(),
            &command,
            &BTreeMap::new(),
            None,
            "rejected"
        )
        .await
        .is_err()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn grok_live_echo_admits_long_turns_before_the_completion_rpc() {
    let temp = socket_fixture::tempdir();
    let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
    home.initialize().expect("initialize");
    let executable = temp.path().join("grok");
    // Grok 1.0.34 persists user input but only emits its live echo to clients
    // advertising x.ai/userMessageEcho. More than 512 chunks before the RPC
    // completes reproduced the old pre-admission buffer disconnect.
    std::fs::write(&executable, r#"#!/usr/bin/env python3
import json, signal, sys
if 'leader' in sys.argv:
    while True: signal.pause()
def emit(value): print(json.dumps(value), flush=True)
def update(kind, text):
    emit({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':'echo-session','update':{'sessionUpdate':kind,'content':{'type':'text','text':text}}}})
echo = False
prompt_id = None
for line in sys.stdin:
    r = json.loads(line); method = r['method']; params = r.get('params', {})
    if method == 'initialize':
        echo = params.get('clientCapabilities', {}).get('_meta', {}).get('x.ai/userMessageEcho') is True
        result = {'protocolVersion':1,'agentCapabilities':{'loadSession':True}}
    elif method in ['session/new', 'session/load']:
        echo = echo and params.get('_meta', {}).get('clientUserMessageEcho') is True
        result = {'sessionId':'echo-session'}
    elif method == 'session/prompt':
        prompt_id = r['id']
        if echo: update('user_message_chunk', params['prompt'][0]['text'])
        for _ in range(600): update('agent_message_chunk', 'partial ')
        continue
    elif method == 'fixture/finish':
        emit({'jsonrpc':'2.0','id':prompt_id,'result':{'stopReason':'end_turn'}})
        result = {}
    else: result = {}
    emit({'jsonrpc':'2.0','id':r['id'],'result':result})
"#).expect("fixture");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))
        .expect("executable");
    for resume in [None, Some("echo-session")] {
        let launched = launch(
            &home,
            temp.path(),
            &[executable.to_string_lossy().into_owned()],
            &BTreeMap::new(),
            resume,
            "live-echo",
        )
        .await
        .expect("launch");
        let mut events = launched.protocol.subscribe();
        let turn = tokio::time::timeout(
            Duration::from_secs(3),
            launched
                .protocol
                .start_prompt("echo-session", "voice-long", "日本語の依頼"),
        )
        .await
        .expect("admission must not wait for completion")
        .expect("accepted");
        assert_eq!(
            next_method(&mut events, "turn/started").await.message["params"]["turn"]["id"],
            turn
        );
        for _ in 0..600 {
            assert_eq!(
                next_method(&mut events, "item/agentMessage/delta")
                    .await
                    .message["params"]["delta"],
                "partial "
            );
        }
        launched
            .protocol
            .request("fixture/finish", json!({}), Duration::from_secs(2))
            .await
            .expect("transport still alive");
        assert_eq!(
            next_method(&mut events, "turn/completed").await.message["params"]["turn"]["status"],
            "completed"
        );
        stop(launched).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn grok_adapter_keeps_one_session_across_acp_tui_and_resume() {
    let temp = socket_fixture::tempdir();
    let home = HomeLayout::from_path(temp.path().join("cccc-home")).expect("home");
    home.initialize().expect("initialize");
    let workspace = temp.path().join("workspace");
    std::fs::create_dir(&workspace).expect("workspace");
    let executable = fake_grok(temp.path());
    let command = vec![
        executable.to_string_lossy().into_owned(),
        "--model".into(),
        "grok-test".into(),
    ];
    let environment = BTreeMap::new();

    let first = launch(
        &home,
        &workspace,
        &command,
        &environment,
        None,
        "generation-1",
    )
    .await
    .expect("fresh Grok session");
    assert_eq!(first.session_id, FAKE_SESSION_ID);
    assert!(!first.resumed);
    assert!(
        first
            .tui_command
            .windows(2)
            .any(|parts| parts == ["--resume", FAKE_SESSION_ID])
    );

    let mut events = first.protocol.subscribe();
    let turn_id = first
        .protocol
        .start_prompt(FAKE_SESSION_ID, "delegation-1", "probe")
        .await
        .expect("accepted prompt");
    let started = next_method(&mut events, "turn/started").await;
    assert_eq!(
        started.requested_delegation_id.as_deref(),
        Some("delegation-1")
    );
    assert_eq!(started.message["params"]["turn"]["id"], turn_id);
    let delta = next_method(&mut events, "item/agentMessage/delta").await;
    assert_eq!(delta.message["params"]["delta"], "fake result");
    let completed = next_method(&mut events, "turn/completed").await;
    assert_eq!(completed.message["params"]["turn"]["id"], turn_id);
    assert_eq!(completed.message["params"]["turn"]["status"], "completed");
    stop(first).await;

    let resumed = launch(
        &home,
        &workspace,
        &command,
        &environment,
        Some(FAKE_SESSION_ID),
        "generation-2",
    )
    .await
    .expect("resumed Grok session");
    assert_eq!(resumed.session_id, FAKE_SESSION_ID);
    assert!(resumed.resumed);
    stop(resumed).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn external_tui_activity_blocks_delivery_until_it_is_idle() {
    let temp = socket_fixture::tempdir();
    let home = HomeLayout::from_path(temp.path().join("cccc-home")).expect("home");
    home.initialize().expect("initialize");
    let workspace = temp.path().join("workspace");
    std::fs::create_dir(&workspace).expect("workspace");
    let executable = fake_grok(temp.path());
    let launched = launch(
        &home,
        &workspace,
        &[executable.to_string_lossy().into_owned()],
        &BTreeMap::new(),
        None,
        "generation-tui",
    )
    .await
    .expect("managed session");
    let analyst = analyst_from_grok(launched, &workspace, "generation-tui");
    let mut events = analyst.subscribe();
    let lifecycle = match &analyst.protocol {
        ManagedProtocol::Acp(protocol) => protocol.lifecycle_control(),
        ManagedProtocol::Codex(_)
        | ManagedProtocol::Claude(_)
        | ManagedProtocol::Pi(_)
        | ManagedProtocol::OpenCode(_) => {
            panic!("expected ACP protocol")
        }
    };

    lifecycle
        .status(FAKE_SESSION_ID, true)
        .await
        .expect("external busy");
    let started = next_method(&mut events, "turn/started").await;
    let external_turn = started.message["params"]["turn"]["id"]
        .as_str()
        .expect("external turn id")
        .to_owned();
    assert!(external_turn.starts_with("acp-tui-"));
    assert!(started.requested_delegation_id.is_none());

    let error = analyst
        .start_turn("generation-tui", "queued-delivery", "must wait")
        .await
        .expect_err("delivery must not overlap native TUI work");
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);

    lifecycle
        .status(FAKE_SESSION_ID, false)
        .await
        .expect("external idle");
    let completed = next_method(&mut events, "turn/completed").await;
    assert_eq!(completed.message["params"]["turn"]["id"], external_turn);

    let turn_id = analyst
        .start_turn("generation-tui", "queued-delivery", "must wait")
        .await
        .expect("same delivery accepted after TUI settles")
        .turn_id;
    assert_eq!(
        next_method(&mut events, "turn/started").await.message["params"]["turn"]["id"],
        turn_id
    );
    assert_eq!(
        next_method(&mut events, "turn/completed").await.message["params"]["turn"]["id"],
        turn_id
    );
    analyst.stop("generation-tui").await.expect("stop analyst");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn busy_runtime_accepts_voice_input_for_its_native_steer_or_queue_policy() {
    let temp = socket_fixture::tempdir();
    let home = HomeLayout::from_path(temp.path().join("cccc-home")).expect("home");
    home.initialize().expect("initialize");
    let workspace = temp.path().join("workspace");
    std::fs::create_dir(&workspace).expect("workspace");
    let executable = fake_grok(temp.path());
    let launched = launch(
        &home,
        &workspace,
        &[executable.to_string_lossy().into_owned()],
        &BTreeMap::new(),
        None,
        "generation-voice-busy",
    )
    .await
    .expect("managed session");
    let session = Arc::new(analyst_from_grok(
        launched,
        &workspace,
        "generation-voice-busy",
    ));
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    let control = match &session.protocol {
        ManagedProtocol::Acp(protocol) => protocol.lifecycle_control(),
        ManagedProtocol::Codex(_)
        | ManagedProtocol::Claude(_)
        | ManagedProtocol::Pi(_)
        | ManagedProtocol::OpenCode(_) => {
            panic!("expected ACP protocol")
        }
    };

    control
        .status(FAKE_SESSION_ID, true)
        .await
        .expect("external busy");
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .expect("started event timeout")
            .expect("started event"),
        AnalystLifecycleEvent::Started {
            origin: crate::ops::codex_voice_lifecycle::AnalystTurnOrigin::Terminal,
            ..
        }
    ));

    let admission = tokio::time::timeout(
        Duration::from_millis(250),
        lifecycle.admit_voice("voice-during-terminal", "do not hide this input"),
    )
    .await
    .expect("busy delegation admission must not wait")
    .expect("native input registration");
    assert_eq!(
        admission,
        VoiceDelegationAdmission::NativeInput {
            delegation_id: "voice-during-terminal".into(),
            text: "do not hide this input".into(),
        }
    );
    assert!(
        control
            .user_text(FAKE_SESSION_ID, "do not hide this input")
            .await
            .expect("authoritative native input echo")
    );
    assert!(matches!(
        events.recv().await.expect("association event"),
        AnalystLifecycleEvent::Associated {
            origin: crate::ops::codex_voice_lifecycle::AnalystTurnOrigin::Voice,
            ..
        }
    ));

    control
        .status(FAKE_SESSION_ID, false)
        .await
        .expect("external idle");
    session
        .stop(session.generation())
        .await
        .expect("stop session");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provider_busy_before_prompt_admission_remains_retryable() {
    let temp = socket_fixture::tempdir();
    let home = HomeLayout::from_path(temp.path().join("cccc-home")).expect("home");
    home.initialize().expect("initialize");
    let workspace = temp.path().join("workspace");
    std::fs::create_dir(&workspace).expect("workspace");
    let executable = fake_grok_busy_once(temp.path());
    let launched = launch(
        &home,
        &workspace,
        &[executable.to_string_lossy().into_owned()],
        &BTreeMap::new(),
        None,
        "generation-busy-race",
    )
    .await
    .expect("managed session");
    let mut events = launched.protocol.subscribe();

    let error = launched
        .protocol
        .start_prompt(FAKE_SESSION_ID, "delivery-1", "retry me")
        .await
        .expect_err("provider-side busy rejection");
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert!(
        events.try_recv().is_err(),
        "a rejected prompt was not admitted"
    );

    let turn_id = launched
        .protocol
        .start_prompt(FAKE_SESSION_ID, "delivery-1", "retry me")
        .await
        .expect("same delivery is accepted after the provider becomes idle");
    let started = next_method(&mut events, "turn/started").await;
    assert_eq!(started.message["params"]["turn"]["id"], turn_id);
    assert_eq!(
        started.requested_delegation_id.as_deref(),
        Some("delivery-1")
    );
    assert_eq!(
        next_method(&mut events, "turn/completed").await.message["params"]["turn"]["id"],
        turn_id
    );
    stop(launched).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn voice_admission_falls_back_to_the_native_runtime_after_a_busy_race() {
    let temp = socket_fixture::tempdir();
    let home = HomeLayout::from_path(temp.path().join("cccc-home")).expect("home");
    home.initialize().expect("initialize");
    let workspace = temp.path().join("workspace");
    std::fs::create_dir(&workspace).expect("workspace");
    let executable = fake_grok_busy_once(temp.path());
    let launched = launch(
        &home,
        &workspace,
        &[executable.to_string_lossy().into_owned()],
        &BTreeMap::new(),
        None,
        "generation-voice-busy-race",
    )
    .await
    .expect("managed session");
    let session = Arc::new(analyst_from_grok(
        launched,
        &workspace,
        "generation-voice-busy-race",
    ));
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();
    let control = match &session.protocol {
        ManagedProtocol::Acp(protocol) => protocol.lifecycle_control(),
        ManagedProtocol::Codex(_)
        | ManagedProtocol::Claude(_)
        | ManagedProtocol::Pi(_)
        | ManagedProtocol::OpenCode(_) => {
            panic!("expected ACP protocol")
        }
    };

    assert_eq!(
        lifecycle
            .admit_voice("voice-busy-race", "preserve this follow-up")
            .await
            .expect("native fallback admission"),
        VoiceDelegationAdmission::NativeInput {
            delegation_id: "voice-busy-race".into(),
            text: "preserve this follow-up".into(),
        }
    );
    assert!(
        control
            .user_text(FAKE_SESSION_ID, "preserve this follow-up")
            .await
            .expect("authoritative native input echo")
    );
    assert!(matches!(
        events.recv().await.expect("Voice turn start"),
        AnalystLifecycleEvent::Started {
            ref receipt,
            origin: crate::ops::codex_voice_lifecycle::AnalystTurnOrigin::Voice,
        } if receipt.delegation_id == "voice-busy-race"
    ));

    control
        .status(FAKE_SESSION_ID, false)
        .await
        .expect("external idle");
    session
        .stop(session.generation())
        .await
        .expect("stop session");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prompt_without_a_user_echo_replays_buffered_output_after_acceptance() {
    let temp = tempfile::tempdir().expect("tempdir");
    let executable = fake_acp_without_user_echo(temp.path(), false);
    let (protocol, process) =
        launch_fake_acp(temp.path(), &executable, PromptCompletion::Response).await;
    let session = Arc::new(fake_analyst_session(protocol, process, temp.path()));
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();

    let admission = lifecycle
        .admit_voice("delivery-no-echo", "owned prompt")
        .await
        .expect("prompt accepted without a user echo");
    let VoiceDelegationAdmission::Turn(turn) = admission else {
        panic!("idle Runtime must accept the controlled prompt")
    };
    let result = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let AnalystLifecycleEvent::Completed {
                turn_id,
                status,
                result,
                ..
            } = events.recv().await.expect("lifecycle event")
                && turn_id == turn.turn_id
            {
                break (status, result);
            }
        }
    })
    .await
    .expect("completed lifecycle result");
    assert_eq!(result, ("completed".into(), "buffered result".into()));

    session
        .stop(session.generation())
        .await
        .expect("stop fake Analyst");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn response_fenced_provider_cannot_silently_complete_before_its_result() {
    let temp = tempfile::tempdir().expect("tempdir");
    let executable = fake_acp_without_user_echo(temp.path(), true);
    let (protocol, process) =
        launch_fake_acp(temp.path(), &executable, PromptCompletion::Response).await;
    let session = Arc::new(fake_analyst_session(protocol, process, temp.path()));
    let lifecycle = AnalystLifecycle::start(Arc::clone(&session));
    let mut events = lifecycle.subscribe();

    let admission = lifecycle
        .admit_voice("delivery-late-result", "owned prompt")
        .await
        .expect("prompt response accepted");
    let VoiceDelegationAdmission::Turn(turn) = admission else {
        panic!("idle Runtime must accept the controlled prompt")
    };
    let result = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let AnalystLifecycleEvent::Completed {
                turn_id,
                status,
                result,
                ..
            } = events.recv().await.expect("lifecycle event")
                && turn_id == turn.turn_id
            {
                break (status, result);
            }
        }
    })
    .await
    .expect("completed lifecycle result");
    assert_eq!(result, ("failed".into(), String::new()));
    assert!(
        tokio::time::timeout(Duration::from_millis(250), events.recv())
            .await
            .is_err(),
        "post-completion output must not be attached to the finished turn"
    );

    session
        .stop(session.generation())
        .await
        .expect("stop fake Analyst");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provider_specific_bounded_drain_can_preserve_immediately_late_output() {
    let temp = tempfile::tempdir().expect("tempdir");
    let executable = fake_acp_without_user_echo(temp.path(), true);
    let (protocol, process) = launch_fake_acp(
        temp.path(),
        &executable,
        PromptCompletion::BoundedPostResponseDrain,
    )
    .await;
    let mut events = protocol.subscribe();

    let turn_id = protocol
        .start_prompt(FAKE_SESSION_ID, "delivery-late-output", "owned prompt")
        .await
        .expect("prompt response accepted");
    assert_eq!(
        next_method(&mut events, "turn/started").await.message["params"]["turn"]["id"],
        turn_id
    );
    assert_eq!(
        next_method(&mut events, "item/agentMessage/delta")
            .await
            .message["params"]["delta"],
        "late result"
    );
    assert_eq!(
        next_method(&mut events, "turn/completed").await.message["params"]["turn"]["id"],
        turn_id
    );

    protocol.close().await;
    process.stop().expect("stop fake ACP");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lifecycle_control_updates_the_managed_acp_model() {
    let temp = tempfile::tempdir().expect("tempdir");
    let (executable, observed_request) = fake_acp_config_option(temp.path());
    let (protocol, process) =
        launch_fake_acp(temp.path(), &executable, PromptCompletion::Response).await;

    protocol
        .lifecycle_control()
        .set_config_option(FAKE_SESSION_ID, "model", "anthropic/claude-sonnet-4/high")
        .await
        .expect("update managed ACP model");

    let request: Value = serde_json::from_str(
        &std::fs::read_to_string(observed_request).expect("recorded config request"),
    )
    .expect("config request JSON");
    assert_eq!(request["method"], "session/set_config_option");
    assert_eq!(request["params"]["sessionId"], FAKE_SESSION_ID);
    assert_eq!(request["params"]["configId"], "model");
    assert_eq!(request["params"]["value"], "anthropic/claude-sonnet-4/high");

    protocol.close().await;
    process.stop().expect("stop fake ACP");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cccc_cancel_intent_normalizes_an_end_turn_response() {
    let temp = tempfile::tempdir().expect("tempdir");
    let executable = fake_acp_cancel_as_end_turn(temp.path());
    let (protocol, process) =
        launch_fake_acp(temp.path(), &executable, PromptCompletion::Response).await;
    let mut events = protocol.subscribe();
    let lifecycle = protocol.lifecycle_control();

    let admission = async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        lifecycle
            .user_text(FAKE_SESSION_ID, "cancel me")
            .await
            .expect("authoritative backend user message")
    };
    let (turn_id, native_input) = tokio::join!(
        protocol.start_prompt(FAKE_SESSION_ID, "delivery-cancel", "cancel me"),
        admission,
    );
    assert!(!native_input);
    let turn_id = turn_id.expect("prompt admitted from backend user message");
    assert_eq!(
        next_method(&mut events, "turn/started").await.message["params"]["turn"]["id"],
        turn_id
    );
    protocol
        .cancel(FAKE_SESSION_ID)
        .await
        .expect("cancel request");
    let completed = next_method(&mut events, "turn/completed").await;
    assert_eq!(completed.message["params"]["turn"]["id"], turn_id);
    assert_eq!(completed.message["params"]["turn"]["status"], "cancelled");

    protocol.close().await;
    process.stop().expect("stop fake ACP");
}

async fn launch_fake_acp(
    root: &Path,
    executable: &Path,
    prompt_completion: PromptCompletion,
) -> (AcpClient, process::ChildOwner) {
    // These fixtures are shell source, not Runtime executables. Reading them
    // via sh avoids ETXTBSY when another concurrently spawned test process
    // briefly inherits a just-written fixture descriptor before exec.
    let command = ["/bin/sh".into(), executable.to_string_lossy().into_owned()];
    let (process, stdin, stdout) =
        process::spawn_piped(&command, root, &BTreeMap::new(), "fake-acp").expect("spawn fake ACP");
    let protocol = AcpClient::new(
        stdin,
        stdout,
        "generation-fake-acp".into(),
        "opencode",
        PermissionPolicy::Reject,
        prompt_completion,
    )
    .expect("fake ACP client");
    protocol
        .request("initialize", json!({}), Duration::from_secs(2))
        .await
        .expect("initialize fake ACP");
    protocol
        .request("session/new", json!({}), Duration::from_secs(2))
        .await
        .expect("create fake ACP session");
    (protocol, process)
}

fn fake_analyst_session(
    protocol: AcpClient,
    process: process::ChildOwner,
    root: &Path,
) -> AnalystSession {
    AnalystSession {
        binding: WorkspaceBinding {
            root: root.canonicalize().expect("fake Analyst root"),
        },
        generation: "generation-fake-acp".into(),
        runtime: ActorRuntime::Opencode,
        endpoint: String::new(),
        thread_id: FAKE_SESSION_ID.into(),
        remote_tui_prefix: Vec::new(),
        environment: BTreeMap::new(),
        protocol: ManagedProtocol::Acp(protocol),
        process: Some(Arc::new(process)),
        auxiliary_processes: Vec::new(),
        native_tui_command: None,
        cleanup_paths: Vec::new(),
        thread_resumed: false,
        delegations: tokio::sync::Mutex::new(HashMap::new()),
    }
}

fn analyst_from_grok(
    launched: grok::LaunchedGrok,
    workspace: &Path,
    generation: &str,
) -> AnalystSession {
    AnalystSession {
        binding: WorkspaceBinding {
            root: workspace.canonicalize().expect("workspace root"),
        },
        generation: generation.into(),
        runtime: ActorRuntime::Grok,
        endpoint: String::new(),
        thread_id: launched.session_id,
        remote_tui_prefix: Vec::new(),
        environment: BTreeMap::new(),
        protocol: ManagedProtocol::Acp(launched.protocol),
        process: Some(launched.process),
        auxiliary_processes: launched.auxiliary_processes,
        native_tui_command: Some(launched.tui_command),
        cleanup_paths: launched.cleanup_paths,
        thread_resumed: launched.resumed,
        delegations: tokio::sync::Mutex::new(HashMap::new()),
    }
}

async fn launch(
    home: &HomeLayout,
    workspace: &Path,
    command: &[String],
    environment: &BTreeMap<String, String>,
    resume: Option<&str>,
    generation: &str,
) -> io::Result<grok::LaunchedGrok> {
    let prepared = grok::prepare(home, command, environment, generation, None)?;
    grok::launch(
        prepared,
        workspace,
        environment,
        &[],
        generation,
        SessionPurpose::VoiceAnalyst,
        resume,
    )
    .await
}

async fn next_method(
    events: &mut tokio::sync::broadcast::Receiver<super::super::AnalystEvent>,
    method: &str,
) -> super::super::AnalystEvent {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
            .await
            .expect("event timeout")
            .expect("event stream");
        if event.message.get("method").and_then(Value::as_str) == Some(method) {
            return event;
        }
    }
}

async fn stop(launched: grok::LaunchedGrok) {
    launched.protocol.close().await;
    launched.process.stop().expect("stop ACP");
    for process in launched.auxiliary_processes {
        process.stop().expect("stop leader");
    }
    for path in launched.cleanup_paths {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => panic!("remove socket: {error}"),
        }
    }
}

fn fake_grok(root: &Path) -> PathBuf {
    let path = root.join("grok");
    std::fs::write(
        &path,
        format!(
            r#"#!/bin/sh
case " $* " in
  *" leader "*)
    trap 'exit 0' TERM INT
    while :; do sleep 1; done
    ;;
esac
while IFS= read -r line; do
  rpc_id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1,"agentCapabilities":{{"loadSession":true}}}}}}'
      ;;
    *'"method":"session/new"'*)
      case "$line" in *'"mcpServers":[]'*) ;; *) exit 9 ;; esac
      printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"{FAKE_SESSION_ID}"}}}}'
      ;;
    *'"method":"session/load"'*)
      case "$line" in *'"mcpServers":[]'*) ;; *) exit 9 ;; esac
      printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"{FAKE_SESSION_ID}"}}}}'
      ;;
    *'"method":"session/set_config_option"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":'"$rpc_id"',"result":{{}}}}'
      ;;
    *'"method":"session/prompt"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{FAKE_SESSION_ID}","update":{{"sessionUpdate":"user_message_chunk","content":{{"type":"text","text":"probe"}}}}}}}}'
      printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{FAKE_SESSION_ID}","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"fake result"}}}}}}}}'
      printf '%s\n' '{{"jsonrpc":"2.0","method":"_x.ai/session_notification","params":{{"sessionId":"{FAKE_SESSION_ID}","update":{{"sessionUpdate":"turn_completed","stopReason":"end_turn"}}}}}}'
      printf '%s\n' '{{"jsonrpc":"2.0","id":'"$rpc_id"',"result":{{"stopReason":"end_turn"}}}}'
      ;;
  esac
done
"#
        ),
    )
    .expect("fake grok");
    let mut permissions = path.metadata().expect("metadata").permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(&path, permissions).expect("executable");
    path
}

fn fake_grok_busy_once(root: &Path) -> PathBuf {
    let directory = root.join("busy-once");
    std::fs::create_dir(&directory).expect("fake Grok directory");
    let path = directory.join("grok");
    std::fs::write(
        &path,
        format!(
            r#"#!/bin/sh
case " $* " in
  *" leader "*)
    trap 'exit 0' TERM INT
    while :; do sleep 1; done
    ;;
esac
prompt_count=0
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1,"agentCapabilities":{{"loadSession":true}}}}}}'
      ;;
    *'"method":"session/new"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"{FAKE_SESSION_ID}"}}}}'
      ;;
    *'"method":"session/prompt"'*)
      prompt_count=$((prompt_count + 1))
      if [ "$prompt_count" -eq 1 ]; then
        printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{FAKE_SESSION_ID}","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"foreign result"}}}}}}}}'
        printf '%s\n' '{{"jsonrpc":"2.0","id":3,"error":{{"code":-32603,"message":"session is busy"}}}}'
      else
        printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{FAKE_SESSION_ID}","update":{{"sessionUpdate":"user_message_chunk","content":{{"type":"text","text":"retry me"}}}}}}}}'
        printf '%s\n' '{{"jsonrpc":"2.0","id":4,"result":{{"stopReason":"end_turn"}}}}'
      fi
      ;;
  esac
done
"#
        ),
    )
    .expect("fake busy Grok");
    let mut permissions = path.metadata().expect("metadata").permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(&path, permissions).expect("executable");
    path
}

fn fake_acp_without_user_echo(root: &Path, response_before_output: bool) -> PathBuf {
    let directory = root.join(if response_before_output {
        "response-before-output"
    } else {
        "output-before-response"
    });
    std::fs::create_dir(&directory).expect("fake ACP directory");
    let path = directory.join("fake-acp");
    let prompt = if response_before_output {
        format!(
            r#"printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"end_turn"}}}}'
sleep 0.05
printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{FAKE_SESSION_ID}","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"late result"}}}}}}}}'"#
        )
    } else {
        format!(
            r#"printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{FAKE_SESSION_ID}","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"buffered result"}}}}}}}}'
printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"end_turn"}}}}'"#
        )
    };
    std::fs::write(
        &path,
        format!(
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1}}}}'
      ;;
    *'"method":"session/new"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"{FAKE_SESSION_ID}"}}}}'
      ;;
    *'"method":"session/prompt"'*)
      {prompt}
      ;;
  esac
done
"#
        ),
    )
    .expect("fake ACP script");
    let mut permissions = path.metadata().expect("metadata").permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(&path, permissions).expect("executable");
    path
}

fn fake_acp_cancel_as_end_turn(root: &Path) -> PathBuf {
    let directory = root.join("cancel-as-end-turn");
    std::fs::create_dir(&directory).expect("fake ACP directory");
    let path = directory.join("fake-acp");
    std::fs::write(
        &path,
        format!(
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1}}}}'
      ;;
    *'"method":"session/new"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"{FAKE_SESSION_ID}"}}}}'
      ;;
    *'"method":"session/prompt"'*)
      :
      ;;
    *'"method":"session/cancel"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"end_turn"}}}}'
      ;;
  esac
done
"#
        ),
    )
    .expect("fake cancelling ACP script");
    let mut permissions = path.metadata().expect("metadata").permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(&path, permissions).expect("executable");
    path
}

fn fake_acp_config_option(root: &Path) -> (PathBuf, PathBuf) {
    let directory = root.join("config-option");
    std::fs::create_dir(&directory).expect("fake ACP directory");
    let path = directory.join("fake-acp");
    let observed_request = directory.join("request.json");
    std::fs::write(
        &path,
        format!(
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1}}}}'
      ;;
    *'"method":"session/new"'*)
      printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"{FAKE_SESSION_ID}"}}}}'
      ;;
    *'"method":"session/set_config_option"'*)
      printf '%s\n' "$line" > '{}'
      printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{}}}}'
      ;;
  esac
done
"#,
            observed_request.display(),
        ),
    )
    .expect("fake config ACP script");
    let mut permissions = path.metadata().expect("metadata").permissions();
    permissions.set_mode(0o700);
    std::fs::set_permissions(&path, permissions).expect("executable");
    (path, observed_request)
}

// Reuse the transport fixtures for the ordered OpenCode/Kilo observer.
#[path = "session_stream.rs"]
mod session_stream;
