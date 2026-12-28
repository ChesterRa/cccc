//! Instance-scoped Chet execution. Only the daemon can route a Web command to a
//! holder. The holder keeps the live Runtime, not an HTTP server or a Group Actor.
use crate::dispatch::{OpError, OpResult, object};
use crate::ops::{
    codex_voice_analyst::{self, AcpAuthenticationRequired, LaunchConfig},
    codex_voice_controller::CodexVoiceAnalyst,
    codex_voice_lifecycle::{AnalystLifecycleEvent, AnalystTurnOrigin, GroupWaitDeadline},
    hermes_runtime::HermesLaunchFailure,
};
use anyhow::{Context, Result, bail};
use cccc_contracts::{ActorRuntime, DaemonRequest};
use cccc_core::{
    HomeLayout,
    chet_history::VoiceDelegation,
    codex_voice_settings::{self, ResolvedAgentRuntime},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

mod client;
mod expiry;
pub mod history;
pub mod manual;
mod resource;
pub mod terminal;
pub use crate::ops::codex_voice_analyst::ProgramProblem;
pub(crate) use client::Remote;
pub use client::{LaunchRejection, OwnerUnavailable};
pub(crate) use resource::Holder;

const OP: &str = "chet_runtime";

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Discover,
    Identity {
        fingerprint: [u8; 32],
    },
    Launch {
        attempt: Uuid,
        fingerprint: [u8; 32],
        resume_thread_id: Option<String>,
        resume_identity: Option<String>,
        grok_workspace: Option<Value>,
    },
    Control {
        generation: String,
        action: Action,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Observe {
        after: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        before_input: bool,
    },
    Permission {
        id: String,
        allow: bool,
    },
    Interaction {
        id: String,
        reply: Value,
    },
    Manual {
        id: String,
        text: String,
        call_generation: Option<String>,
        input: String,
    },
    Submit {
        id: String,
        text: String,
        origin: AnalystTurnOrigin,
        wait: Option<(String, Wait)>,
    },
    RecordVoice {
        key: String,
        delegation: VoiceDelegation,
    },
    ObserveWait {
        id: String,
        wait: Wait,
    },
    Expired {
        id: String,
    },
    SettleWait {
        id: String,
        expired: bool,
    },
    InFlight {
        id: String,
    },
    Admitted {
        id: String,
    },
    RejectNative {
        id: String,
    },
    Busy {
        replacement: bool,
    },
    TerminalAllowed,
    Terminal(Value),
    Cancel,
    Retire,
    Stop {
        interrupt: bool,
    },
    Detach,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Wait {
    remaining_ms: u64,
    observed: Option<bool>,
}

impl From<&GroupWaitDeadline> for Wait {
    fn from(deadline: &GroupWaitDeadline) -> Self {
        Self {
            remaining_ms: deadline.remaining_ms(),
            observed: deadline.observation(),
        }
    }
}

impl Wait {
    fn deadline(self) -> GroupWaitDeadline {
        let now = tokio::time::Instant::now();
        let wait =
            GroupWaitDeadline::new(now + Duration::from_millis(self.remaining_ms.min(600_000)));
        match self.observed {
            Some(true) => wait.mark_expired(),
            Some(false) => wait.observe_idle(now),
            None => {}
        }
        wait
    }
}

#[derive(Serialize, Deserialize)]
struct Launch {
    config: LaunchConfig,
    host: BTreeMap<String, String>,
    info: HeldLaunch,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct HeldLaunch {
    pub runtime: ActorRuntime,
    pub mode: cccc_contracts::RuntimeMode,
    pub fingerprint: [u8; 32],
    pub linked: bool,
    pub grok_workspace: Option<Value>,
    pub identity: String,
    attempt: Uuid,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct State {
    pub permissions: Vec<Value>,
    pub queued: usize,
    pub in_flight: Option<(Vec<String>, Vec<String>)>,
    pub lost: bool,
    pub disconnected: bool,
    pub failed: bool,
    pub materialized: bool,
    pub resumable: bool,
    pub voice: HashMap<String, Uuid>,
}
#[derive(Serialize, Deserialize)]
pub(crate) struct Description {
    pub generation: String,
    pub thread_id: String,
    pub launch: HeldLaunch,
    pub manual: manual::Snapshot,
    pub tui_ready: bool,
    pub structured: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checks_claude_input: bool,
    pub state: State,
    pub cursor: u64,
}
#[derive(Serialize, Deserialize)]
struct Observation {
    state: State,
    cursor: u64,
    events: Vec<AnalystLifecycleEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    input_ready: Option<bool>,
}

pub(crate) fn is_launch(value: &Value) -> bool {
    value.get("op").and_then(Value::as_str) == Some("launch")
}
pub(crate) fn is_discover(value: &Value) -> bool {
    value.get("op").and_then(Value::as_str) == Some("discover")
}
pub(crate) fn is_query(value: &Value) -> bool {
    is_discover(value) || value["action"].get("observe").is_some()
}

// Resolve the saved Profile locally. Launch requests never carry executable
// arguments or an environment. The private owner hop is the only exception.
pub(crate) fn handle(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    if request.args.get("by").and_then(Value::as_str) != Some("user")
        || request
            .args
            .keys()
            .any(|k| !matches!(k.as_str(), "by" | "command"))
    {
        return Err(OpError::new(
            "permission_denied",
            "Chet requires an unbound local user",
        ));
    }
    let req = request
        .args
        .get("command")
        .cloned()
        .ok_or_else(|| OpError::invalid("missing Chet command"))?;
    let parsed: Request = serde_json::from_value(req.clone())
        .map_err(|_| OpError::invalid("invalid Chet command"))?;
    let command = match parsed {
        Request::Identity { fingerprint } => {
            // A separately launched Web may use a different HOME. Session storage
            // belongs to the daemon's launch environment even before first use.
            let resolved = resolved_settings(home)
                .map_err(|_| unavailable_settings())?
                .1;
            if resolved.fingerprint() != fingerprint {
                return Err(changed_settings());
            }
            let identity = codex_voice_settings::workdir(home)
                .and_then(|dir| resolved.identity_fingerprint_at(&dir))
                .map_err(|_| unavailable_settings())?;
            return object(json!({"reply":{"value":identity}}));
        }
        Request::Launch {
            attempt,
            fingerprint,
            resume_thread_id,
            resume_identity,
            grok_workspace,
        } => {
            let launch = prepare_launch(home, attempt, resume_thread_id, grok_workspace)
                .map_err(|_| unavailable_settings())?;
            if launch.info.fingerprint != fingerprint
                || launch
                    .config
                    .resume_thread_id
                    .as_ref()
                    .map(|_| &launch.info.identity)
                    != resume_identity.as_ref()
            {
                return Err(changed_settings());
            }
            json!({"op":"launch","launch":launch})
        }
        _ => req,
    };
    let reply = super::route_chet(home, command).map_err(|_| {
        OpError::new(
            "chet_owner_unavailable",
            "Chet's session owner could not be confirmed.",
        )
    })?;
    object(json!({"reply":reply}))
}

fn unavailable_settings() -> OpError {
    OpError::new(
        "chet_settings_unavailable",
        "Cannot read Chet's launch settings.",
    )
}

fn changed_settings() -> OpError {
    OpError::new("chet_settings_changed", "Recheck Chet's launch settings.")
}

fn resolved_settings(
    home: &HomeLayout,
) -> Result<(cccc_contracts::AgentRuntimeSettings, ResolvedAgentRuntime)> {
    let settings = codex_voice_settings::load(home)?;
    let resolved = codex_voice_settings::resolve_existing(
        home,
        &settings,
        &codex_voice_settings::private_environment(home)?,
    )?;
    Ok((settings, resolved))
}

fn prepare_launch(
    home: &HomeLayout,
    attempt: Uuid,
    resume_thread_id: Option<String>,
    grok_workspace: Option<Value>,
) -> Result<Launch> {
    let (settings, resolved) = resolved_settings(home)?;
    let workdir = codex_voice_settings::workdir(home)?;
    let workspace = if resolved.runtime == ActorRuntime::Grok {
        let key = if resume_thread_id.is_none() {
            crate::ops::GrokWorkspaceKey::New
        } else {
            crate::ops::GrokWorkspaceKey::Resume(grok_workspace.as_ref())
        };
        let cwd = crate::ops::grok_provider_cwd(&workdir, key)?;
        (cwd.as_os_str() != workdir.as_os_str())
            .then(|| Value::String(cwd.to_string_lossy().into_owned()))
    } else {
        None
    };
    let info = HeldLaunch {
        runtime: resolved.runtime,
        mode: resolved.runtime_mode,
        fingerprint: resolved.fingerprint(),
        identity: resolved.identity_fingerprint_at(&workdir)?,
        linked: settings.uses_profile(),
        grok_workspace: workspace,
        attempt,
    };
    let mut host = if resolved.runtime == ActorRuntime::Claude {
        codex_voice_analyst::claude_host_environment(cccc_runtime::unicode_environment())
    } else {
        cccc_runtime::unicode_environment()
            .filter(|(key, _)| !key.starts_with("CCCC_"))
            .collect()
    };
    crate::ops::codex_mcp::set_actor_cli(&mut host);
    let config = LaunchConfig {
        workdir,
        runtime: resolved.runtime,
        runtime_mode: resolved.runtime_mode,
        command: resolved.command,
        environment: resolved.environment,
        resume_thread_id,
        grok_resume_workspace_path: grok_workspace,
    };
    Ok(Launch { config, host, info })
}

fn error_code(error: &anyhow::Error) -> &'static str {
    if let Some(reason) = error.downcast_ref::<HermesLaunchFailure>() {
        return reason.code();
    }
    if let Some(cause) = error.downcast_ref::<io::Error>() {
        if let Some(auth) = AcpAuthenticationRequired::from_io(cause) {
            return auth.code();
        }
        if codex_voice_analyst::hermes_setup_required(cause) {
            return HermesLaunchFailure::Setup.code();
        }
        if let Some(failure) = cause
            .get_ref()
            .and_then(|e| e.downcast_ref::<HermesLaunchFailure>())
        {
            return failure.code();
        }
        if codex_voice_analyst::untrusted_claude_workspace(cause).is_some() {
            return "claude_workspace_untrusted";
        }
        if cause.kind() == io::ErrorKind::TimedOut {
            return "timeout";
        }
    }
    "chet_request_failed"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(command: Value) -> DaemonRequest {
        DaemonRequest {
            v: 1,
            op: OP.into(),
            args: serde_json::Map::from_iter([
                ("by".into(), json!("user")),
                ("command".into(), command),
            ]),
        }
    }

    #[test]
    fn resume_must_match_the_daemons_storage_and_effective_settings() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let settings = resolved_settings(&home).expect("resolve settings").1;
        let fingerprint = settings.fingerprint();
        let identity = handle(
            &home,
            &request(json!({"op":"identity","fingerprint":fingerprint})),
        )
        .expect("get identity");
        assert_eq!(
            identity["reply"]["value"],
            settings
                .identity_fingerprint_at(&codex_voice_settings::workdir(&home).expect("workdir"))
                .expect("fingerprint")
        );
        for mut launch in [
            json!({"op":"launch","resume_thread_id":"test","resume_identity":"another-store"}),
            json!({"op":"launch","resume_thread_id":"test"}),
        ] {
            launch["attempt"] = json!(Uuid::new_v4());
            launch["fingerprint"] = json!(fingerprint);
            assert_eq!(
                handle(&home, &request(launch))
                    .expect_err("wrong store")
                    .code,
                "chet_settings_changed"
            );
        }
        let mut stale = fingerprint;
        stale[0] ^= 1;
        assert_eq!(
            handle(
                &home,
                &request(json!({"op":"identity","fingerprint":stale}))
            )
            .expect_err("settings changed")
            .code,
            "chet_settings_changed"
        );
    }

    #[test]
    fn no_bound_call_or_raw_provider_launch_reaches_the_holder() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        for field in [
            "_cccc_native_binding",
            "_cccc_native_source_binding",
            "_cccc_web_binding",
            "actor_id",
        ] {
            let mut command = request(json!({"op":"discover"}));
            command.args.insert(field.into(), json!({}));
            assert_eq!(
                handle(&home, &command).expect_err("binding").code,
                "permission_denied"
            );
        }
        let invalid = request(
            json!({"op":"launch","attempt":Uuid::new_v4(),"fingerprint":vec![0;32],"launch":{}}),
        );
        assert_eq!(
            handle(&home, &invalid).expect_err("private command").code,
            "invalid_args"
        );
    }

    #[test]
    fn transferring_a_wait_does_not_reopen_a_settled_deadline() {
        let now = tokio::time::Instant::now();
        let idle = GroupWaitDeadline::new(now);
        idle.observe_idle(now);
        assert_eq!(Wait::from(&idle).deadline().observation(), Some(false));
        let blocked = GroupWaitDeadline::new(now);
        blocked.mark_expired();
        assert!(Wait::from(&blocked).deadline().expired());
    }
}
