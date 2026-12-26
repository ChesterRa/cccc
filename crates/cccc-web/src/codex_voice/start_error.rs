use anyhow::Error;
use cccc_core::voice_recording_lease::LeaseError;
use cccc_daemon::experimental_codex_voice::{
    AcpAuthenticationRequired, HermesLaunchFailure, RealtimeCallError,
};
use cccc_daemon::session_owner::chet::ProgramProblem;
use serde::Serialize;
use serde_json::{Value, json};
use std::io;

use crate::api::ApiError;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StartStage {
    Configuration,
    Analyst,
    Recording,
    Realtime,
}

impl std::fmt::Display for StartStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Codex Voice {self:?} startup failed")
    }
}

/// Only known categories and numbers may cross the diagnostic boundary.
/// Never serialize the underlying error, paths, SDP, auth or provider body.
#[derive(Debug, Serialize)]
pub(crate) struct StartDiagnostic {
    code: &'static str,
    stage: StartStage,
    elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    http_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    os_error: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tls_error: Option<&'static str>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum PreviousRuntime {
    None,
    Unchanged,
    Restored,
    Stopped,
}

impl std::fmt::Display for PreviousRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::None => "Chet could not validate these settings",
            Self::Unchanged => "The current Chet session is unchanged",
            Self::Restored => {
                "Chet settings were rejected; previous settings and Runtime were restored"
            }
            Self::Stopped => "The previous Chet Runtime could not be restored",
        })
    }
}

#[derive(Debug)]
pub(super) struct GenerationChanged;

impl std::fmt::Display for GenerationChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Chet's session changed. Refresh its status and try again.")
    }
}

impl std::error::Error for GenerationChanged {}

/// Both start status and a rejected settings change use the same safe fields.
fn program_fields(problem: ProgramProblem) -> (&'static str, Value) {
    match problem {
        ProgramProblem::CommandNotFound => ("command_not_found", json!({})),
        ProgramProblem::ClaudeOutdated {
            installed: (a, b, c),
            required: (x, y, z),
        } => (
            "claude_outdated",
            json!({"installed":format!("{a}.{b}.{c}"), "required":format!("{x}.{y}.{z}")}),
        ),
    }
}

pub(super) fn program_start_problem(error: &Error) -> Option<Value> {
    let (code, mut fields) = program_fields(ProgramProblem::from_error(error)?);
    fields["code"] = json!(code);
    Some(fields)
}

pub(crate) fn replacement_api_error(error: &Error) -> Option<ApiError> {
    if let Some(gate) = super::chet_lifecycle::api_error(error) {
        return Some(gate);
    }
    if let Some(changed) = error.downcast_ref::<GenerationChanged>() {
        return Some(ApiError::conflict(
            "chet_generation_changed",
            changed.to_string(),
            serde_json::json!({}),
        ));
    }
    let (code, message, mut details) =
        if let Some(problem) = error.downcast_ref::<HermesLaunchFailure>() {
            (problem.code(), problem.to_string(), json!({}))
        } else {
            let problem = ProgramProblem::from_error(error)?;
            let (code, fields) = program_fields(problem);
            (code, problem.to_string(), fields)
        };
    let previous = match error.downcast_ref::<PreviousRuntime>() {
        Some(PreviousRuntime::Unchanged) => "unchanged",
        Some(PreviousRuntime::Restored) => "restored",
        Some(PreviousRuntime::Stopped) => "stopped",
        Some(PreviousRuntime::None) | None => "none",
    };
    details["previous_runtime_status"] = json!(previous);
    Some(ApiError::bad_code(code, message, details))
}

pub(crate) fn authentication_refused(error: &Error) -> Option<AcpAuthenticationRequired> {
    error
        .chain()
        .filter_map(|cause| cause.downcast_ref::<io::Error>())
        .find_map(AcpAuthenticationRequired::from_io)
}

pub(crate) fn retired_runtime(error: &Error) -> Option<cccc_contracts::RetiredRuntime> {
    error
        .chain()
        .filter_map(|cause| cause.downcast_ref::<io::Error>())
        .find_map(cccc_contracts::RetiredRuntime::from_io)
}

pub(crate) fn retired_runtime_api_error(error: &Error) -> Option<ApiError> {
    let retired = retired_runtime(error)?;
    Some(ApiError::bad_code(
        cccc_contracts::RetiredRuntime::CODE,
        retired.to_string(),
        serde_json::json!({"runtime": retired.runtime()}),
    ))
}

#[derive(Debug)]
pub(super) struct PreviousRuntimeStopped;

impl std::fmt::Display for PreviousRuntimeStopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The previous Chet Runtime also requires authentication and remains stopped")
    }
}

pub(crate) fn authentication_api_error(error: &Error) -> Option<ApiError> {
    let reason = authentication_refused(error)?;
    let details = if error.downcast_ref::<PreviousRuntimeStopped>().is_some() {
        serde_json::json!({"previous_runtime_stopped":true})
    } else {
        serde_json::json!({})
    };
    Some(ApiError::bad_code(
        reason.code(),
        reason.guidance(),
        details,
    ))
}

impl StartDiagnostic {
    pub(crate) fn from_error(error: &Error, elapsed_ms: u64) -> Self {
        let mut stage = error
            .downcast_ref::<StartStage>()
            .copied()
            .unwrap_or(StartStage::Configuration);
        let io_error = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<io::Error>());
        let request = error.downcast_ref::<reqwest::Error>();
        let request_kind = request.map(|request| {
            if request.is_connect() {
                "connect"
            } else if request.is_body() {
                "body"
            } else if request.is_decode() {
                "decode"
            } else if request.is_builder() {
                "builder"
            } else if request.is_redirect() {
                "redirect"
            } else {
                "request"
            }
        });
        let tls_error = find_tls_error(error.as_ref()).map(|cause| match cause {
            rustls::Error::InvalidCertificate(_) => "invalid_certificate",
            rustls::Error::NoCertificatesPresented => "missing_certificate",
            rustls::Error::AlertReceived(_) => "peer_alert",
            _ => "tls_protocol",
        });
        let realtime = error.downcast_ref::<RealtimeCallError>();
        let http_status = match realtime {
            Some(RealtimeCallError::HttpStatus(status)) => Some(*status),
            _ => None,
        };
        let code = if let Some(
            RealtimeCallError::GrokCredentials
            | RealtimeCallError::GrokRuntime
            | RealtimeCallError::GrokAuthentication,
        ) = realtime
        {
            stage = StartStage::Realtime;
            match realtime {
                Some(RealtimeCallError::GrokRuntime) => "grok_voice_runtime_missing",
                Some(RealtimeCallError::GrokCredentials) => "grok_voice_login_required",
                _ => "grok_voice_auth_failed",
            }
        } else if let Some(lease) = error.downcast_ref::<LeaseError>() {
            stage = StartStage::Recording;
            match lease.code {
                "assistant_voice_recording_busy"
                    if lease
                        .details
                        .get("active_lease")
                        .is_some_and(|active| active["dispatch_target"] == "composer") =>
                {
                    "codex_voice_dictation_busy"
                }
                "assistant_voice_recording_busy" => "codex_voice_recording_busy",
                _ => "codex_voice_recording_failed",
            }
        } else {
            match stage {
                StartStage::Configuration => "codex_voice_setup_failed",
                StartStage::Analyst => {
                    if let Some(reason) = authentication_refused(error) {
                        reason.code()
                    } else if io_error.is_some_and(|error| error.kind() == io::ErrorKind::TimedOut)
                    {
                        "codex_voice_analyst_start_timeout"
                    } else {
                        "codex_voice_analyst_start_failed"
                    }
                }
                StartStage::Recording => "codex_voice_recording_failed",
                StartStage::Realtime => match realtime {
                    Some(RealtimeCallError::Credentials | RealtimeCallError::HttpStatus(401)) => {
                        "codex_voice_realtime_auth_failed"
                    }
                    Some(RealtimeCallError::HttpStatus(429)) => "codex_voice_realtime_rate_limited",
                    Some(RealtimeCallError::HttpStatus(_)) => "codex_voice_realtime_rejected",
                    Some(
                        RealtimeCallError::GrokCredentials
                        | RealtimeCallError::GrokRuntime
                        | RealtimeCallError::GrokAuthentication,
                    ) => unreachable!("handled above"),
                    None if request.is_some_and(reqwest::Error::is_timeout) => {
                        "codex_voice_realtime_timeout"
                    }
                    None if request.is_some() => "codex_voice_realtime_connection_failed",
                    None => "codex_voice_realtime_failed",
                },
            }
        };
        Self {
            code,
            stage,
            elapsed_ms,
            http_status,
            os_error: io_error.and_then(io::Error::raw_os_error),
            request_kind,
            tls_error,
        }
    }

    pub(crate) fn details(&self) -> serde_json::Value {
        serde_json::json!(self)
    }

    pub(crate) fn into_api_error(self) -> ApiError {
        if let Some(reason) = AcpAuthenticationRequired::from_code(self.code) {
            return ApiError::unavailable(self.code, reason.guidance())
                .with_details(self.details());
        }
        let message = match self.code {
            "grok_voice_runtime_missing" => {
                "Install Grok Build on the CCCC host before starting Grok Voice."
            }
            "grok_voice_login_required" => {
                "Sign in with grok login on the CCCC host. Grok Voice uses that account, without an API key."
            }
            "grok_voice_auth_failed" => {
                "Grok could not provide a usable native login. Update Grok Build or sign in again; any existing Chet session is retained."
            }
            "codex_voice_setup_failed" => {
                "Codex Voice configuration could not be loaded. Check Voice settings."
            }
            "codex_voice_analyst_start_timeout" => {
                "Chet timed out while starting. Check its Runtime and try again."
            }
            "codex_voice_analyst_start_failed" => {
                "Chet could not start. Check its Runtime settings."
            }
            "codex_voice_recording_busy" => {
                "Another voice session still holds recording access. Stop it or wait briefly, then try again."
            }
            "codex_voice_dictation_busy" => {
                "Dictation is using the microphone. Stop dictation to start a realtime voice call."
            }
            "codex_voice_recording_failed" => {
                "CCCC could not acquire or keep recording access. Try starting voice again."
            }
            "codex_voice_realtime_auth_failed" => {
                "Realtime Voice could not use the selected account login. Check its login; any existing Chet session is retained."
            }
            "codex_voice_realtime_timeout" => {
                "Connecting to Realtime Voice timed out. Try again; any existing Chet session is retained."
            }
            "codex_voice_realtime_connection_failed" => {
                "CCCC could not communicate with Realtime Voice. Check the network or proxy; any existing Chet session is retained."
            }
            "codex_voice_realtime_rate_limited" => {
                "Realtime Voice returned a usage or rate limit. Check account limits or try later; any existing Chet session is retained."
            }
            "codex_voice_realtime_rejected" => {
                "Realtime Voice rejected this connection. Try again later; any existing Chet session is retained."
            }
            _ => {
                "Realtime Voice returned an unusable connection response. Try again; any existing Chet session is retained."
            }
        };
        ApiError::unavailable(self.code, message).with_details(self.details())
    }
}

fn find_tls_error<'a>(
    mut cause: &'a (dyn std::error::Error + 'static),
) -> Option<&'a rustls::Error> {
    loop {
        if let Some(error) = cause.downcast_ref::<rustls::Error>() {
            return Some(error);
        }
        // I/O errors delegate source() to their payload's source(), skipping the
        // payload itself. TLS transports can nest several such wrappers.
        cause = match cause
            .downcast_ref::<io::Error>()
            .and_then(io::Error::get_ref)
        {
            Some(inner) => inner,
            None => cause.source()?,
        };
    }
}

#[cfg(test)]
#[path = "start_error_tests.rs"]
mod tests;
