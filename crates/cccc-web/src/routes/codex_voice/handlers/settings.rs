use super::require_interactive_web;
use crate::AppState;
use crate::api::{ApiError, ApiResult, success};
use crate::routes::codex_voice::payload;
use axum::Json;
use axum::extract::State;
use cccc_contracts::AgentRuntimeSettings;
use cccc_daemon::experimental_codex_voice::{DEFAULT_REALTIME_VOICE, RealtimeCallConfig};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) const GROK_VOICE_UNAVAILABLE_REASON: &str = "grok_voice_build_login_unsupported";

pub(super) async fn voice_provider_metadata() -> Vec<Value> {
    use cccc_contracts::codex_voice::VoiceProvider;
    use cccc_daemon::experimental_codex_voice::{default_realtime_voice, realtime_voices};

    let codex = VoiceProvider::Codex;
    let codex_voice = default_realtime_voice(codex);
    let codex_credentials = match RealtimeCallConfig::from_environment_with_voice(codex_voice) {
        Ok(config) => read_realtime_credentials_available(&config.auth_path).await,
        Err(_) => false,
    };
    let grok = VoiceProvider::Grok;
    let grok_installed = cccc_runtime::resolve_executable_in_path("grok", None).is_some();

    vec![
        json!({"id":codex,"voices":realtime_voices(codex),"default_voice":codex_voice,
            "credentials_available":codex_credentials,"native_runtime_available":true}),
        json!({"id":grok,"voices":realtime_voices(grok),"default_voice":default_realtime_voice(grok),
            "credentials_available":false,"native_runtime_available":grok_installed,
            "unavailable_reason":GROK_VOICE_UNAVAILABLE_REASON}),
    ]
}

pub(super) async fn codex_voice_readiness(home: &cccc_core::HomeLayout) -> Value {
    let settings = cccc_core::codex_voice_settings::load(home).unwrap_or_default();
    let custom_environment =
        cccc_core::codex_voice_settings::private_environment(home).unwrap_or_default();
    let resolved = cccc_core::codex_voice_settings::resolve(home, &settings, &custom_environment);
    let retired = resolved
        .as_ref()
        .err()
        .and_then(cccc_contracts::RetiredRuntime::from_io);
    let runtime = resolved.ok();
    let analyst_runtime = runtime
        .as_ref()
        .map(|runtime| runtime_name(runtime.runtime))
        .unwrap_or_else(|| {
            runtime_name(retired.map_or(settings.runtime, |retired| retired.runtime()))
        });
    // Read only: whether the profile's program is on its PATH. Antigravity ACP runs the
    // same agy the launch resolves; nothing is started, installed or signed in here.
    let analyst_runtime_available = runtime.as_ref().is_some_and(|runtime| {
        let executable = analyst_runtime_executable(runtime);
        let search_path = cccc_runtime::launch_env_value(&runtime.environment, "PATH");
        if runtime.runtime == cccc_contracts::ActorRuntime::Qoder && executable == "qoder" {
            return cccc_runtime::qoder_executable(search_path).is_some();
        }
        let explicit = std::path::Path::new(&executable).is_absolute()
            || executable == "~"
            || executable.starts_with("~/")
            || executable.starts_with("~\\")
            || executable.contains('/')
            || executable.contains('\\');
        if explicit {
            cccc_core::path_input::expand_user_path(&executable).is_ok_and(|path| path.is_file())
        } else {
            cccc_runtime::resolve_executable_in_path(&executable, search_path).is_some()
        }
    });
    let realtime_credentials_available =
        match RealtimeCallConfig::from_environment_with_voice(DEFAULT_REALTIME_VOICE) {
            Ok(config) => read_realtime_credentials_available(&config.auth_path).await,
            Err(_) => false,
        };
    let mut readiness = json!({
        "supported_modes":["assistant", "persona"],
        "analyst_runtime":analyst_runtime,
        "analyst_runtime_available":analyst_runtime_available,
        "realtime_credentials_available":realtime_credentials_available,
    });
    if retired.is_some() {
        readiness["runtime_retired"] = json!(true);
    }
    readiness
}

fn analyst_runtime_executable(
    runtime: &cccc_core::codex_voice_settings::ResolvedAgentRuntime,
) -> String {
    runtime
        .command
        .first()
        .cloned()
        .or_else(|| {
            cccc_runtime::default_command_for(runtime.runtime, runtime.runtime_mode)
                .into_iter()
                .next()
        })
        .unwrap_or_default()
}

fn runtime_name(runtime: cccc_contracts::ActorRuntime) -> String {
    serde_json::to_value(runtime)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".into())
}

#[derive(Debug, Deserialize)]
pub(in crate::routes::codex_voice) struct AnalystSettingsUpdate {
    pub settings: Value,
    #[serde(default)]
    pub environment_set: BTreeMap<String, String>,
    #[serde(default)]
    pub environment_unset: Vec<String>,
    #[serde(default)]
    pub environment_clear: bool,
    #[serde(default)]
    pub discard_current_work: bool,
}

pub(in crate::routes::codex_voice) async fn analyst_settings(
    State(state): State<AppState>,
) -> ApiResult {
    require_interactive_web(&state)?;
    let settings = cccc_core::codex_voice_settings::load(&state.home).map_err(|error| {
        tracing::warn!(%error, "Voice Analyst settings read failed");
        ApiError::unavailable(
            "codex_voice_settings_unavailable",
            "Chet settings could not be read.",
        )
    })?;
    let environment =
        cccc_core::codex_voice_settings::private_environment(&state.home).map_err(|error| {
            tracing::warn!(%error, "Voice Analyst private environment read failed");
            ApiError::unavailable(
                "codex_voice_settings_unavailable",
                "Chet's private environment metadata could not be read.",
            )
        })?;
    let retired = cccc_core::codex_voice_settings::configured_runtime(&state.home, &settings)
        .is_ok_and(cccc_contracts::ActorRuntime::is_retired);
    let mut result = json!({
        "settings":settings,
        "environment_keys":environment.into_keys().collect::<Vec<_>>(),
    });
    if retired {
        result["runtime_retired"] = json!(true);
    }
    Ok(success(result))
}

pub(in crate::routes::codex_voice) async fn update_analyst_settings(
    State(state): State<AppState>,
    Json(body): Json<AnalystSettingsUpdate>,
) -> ApiResult {
    require_interactive_web(&state)?;
    let settings = parse_analyst_settings(body.settings).map_err(|error| {
        ApiError::bad_code("codex_voice_settings_invalid", error.to_string(), json!({}))
    })?;
    let outcome = state
        .codex_voice
        .apply_analyst_settings(
            &state.home,
            settings,
            body.environment_set,
            body.environment_unset,
            body.environment_clear,
            body.discard_current_work,
        )
        .await;
    replacement_response(outcome)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::routes::codex_voice) struct RestartChet {
    generation: String,
    #[serde(default)]
    discard_current_work: bool,
}

pub(in crate::routes::codex_voice) async fn restart_chet(
    State(state): State<AppState>,
    Json(body): Json<RestartChet>,
) -> ApiResult {
    require_interactive_web(&state)?;
    replacement_response(
        state
            .codex_voice
            .restart_analyst(&state.home, body.generation, body.discard_current_work)
            .await,
    )
}

fn replacement_response(
    outcome: anyhow::Result<crate::codex_voice::AnalystSettingsOutcome>,
) -> ApiResult {
    let outcome = outcome.map_err(|error| {
        if let Some(error) = crate::codex_voice::start_error::replacement_api_error(&error) {
            return error;
        }
        if let Some(error) = crate::codex_voice::restart::api_error(&error) {
            return error;
        }
        if let Some(error) = crate::codex_voice::start_error::authentication_api_error(&error) {
            return error;
        }
        if let Some(error) = crate::codex_voice::start_error::retired_runtime_api_error(&error) {
            return error;
        }
        let message = error.to_string();
        tracing::warn!(%error, "Voice Analyst settings update failed");
        if message.contains("Stop the active") {
            ApiError::conflict(
                "codex_voice_call_active",
                "Stop the active voice call before applying Chet settings.",
                json!({}),
            )
        } else if message.contains("Wait for or cancel") {
            ApiError::conflict(
                "codex_voice_settings_busy",
                "Chet still has active or queued work.",
                json!({}),
            )
        } else {
            ApiError::bad_code("codex_voice_settings_invalid", message, json!({}))
        }
    })?;
    Ok(success(json!({
        "analyst":outcome.analyst.map(payload::analyst_info_value),
        "restarted":outcome.restarted,
        "started_new_session":outcome.started_new_session,
        "discarded_work":outcome.discarded_work,
    })))
}

fn parse_analyst_settings(mut value: Value) -> anyhow::Result<AgentRuntimeSettings> {
    if let Some(command) = value
        .as_object_mut()
        .and_then(|settings| settings.get_mut("command"))
        && let Some(command_line) = command.as_str()
    {
        *command = serde_json::to_value(
            shell_words::split(command_line)
                .map_err(|error| anyhow::anyhow!("invalid runtime command: {error}"))?,
        )?;
    }
    Ok(serde_json::from_value(value)?)
}

async fn read_realtime_credentials_available(path: &std::path::Path) -> bool {
    const MAX_AUTH_BYTES: u64 = 1024 * 1024;
    let Ok(metadata) = tokio::fs::metadata(path).await else {
        return false;
    };
    if !metadata.is_file() || metadata.len() > MAX_AUTH_BYTES {
        return false;
    }
    let Ok(bytes) = tokio::fs::read(path).await else {
        return false;
    };
    realtime_credentials_available(&bytes)
}

fn realtime_credentials_available(bytes: &[u8]) -> bool {
    let Ok(auth) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    ["access_token", "account_id"].into_iter().all(|key| {
        auth.get("tokens")
            .and_then(|tokens| tokens.get(key))
            .and_then(Value::as_str)
            .is_some_and(|value| !value.trim().is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::{
        analyst_runtime_executable, parse_analyst_settings, realtime_credentials_available,
    };
    use cccc_contracts::ActorRuntime;
    use cccc_core::codex_voice_settings::ResolvedAgentRuntime;
    use std::collections::BTreeMap;

    #[test]
    fn readiness_requires_both_codex_token_fields() {
        assert!(realtime_credentials_available(
            br#"{"tokens":{"access_token":"access","account_id":"account"}}"#
        ));
        assert!(!realtime_credentials_available(
            br#"{"tokens":{"access_token":"access"}}"#
        ));
        assert!(!realtime_credentials_available(b"not-json"));
    }

    #[test]
    fn readiness_probes_the_selected_runtime_default() {
        for (runtime, executable) in [
            (ActorRuntime::Codex, "codex"),
            (ActorRuntime::Claude, "claude"),
            (ActorRuntime::Grok, "grok"),
            (ActorRuntime::Opencode, "opencode"),
            (ActorRuntime::Kilo, "kilo"),
            (ActorRuntime::Pi, "pi"),
        ] {
            let resolved = ResolvedAgentRuntime {
                runtime,
                runtime_mode: cccc_contracts::RuntimeMode::default(),
                command: Vec::new(),
                environment: BTreeMap::new(),
            };
            assert_eq!(analyst_runtime_executable(&resolved), executable);
        }
    }

    #[test]
    fn runtime_command_uses_the_same_shell_parser_as_actor_editing() {
        let settings = parse_analyst_settings(serde_json::json!({
            "runtime":"codex",
            "command":"codex -c 'model_provider=\"private provider\"' --search"
        }))
        .expect("settings");
        assert_eq!(
            settings.command,
            [
                "codex",
                "-c",
                "model_provider=\"private provider\"",
                "--search"
            ]
        );
    }
}
