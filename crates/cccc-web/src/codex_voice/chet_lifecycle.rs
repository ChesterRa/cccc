use super::*;
use crate::api::ApiError;
use crate::chet_group_input::{Expiry, record_wait_expiry};
use anyhow::Result;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug)]
pub(crate) enum ChetAdmissionGate {
    Stopped,
    RestartRequired,
    SettingsUnavailable,
}

impl ChetAdmissionGate {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Stopped => "chet_stopped",
            Self::RestartRequired => "chet_restart_required",
            Self::SettingsUnavailable => "chet_settings_unavailable",
        }
    }

    pub(crate) fn api_error(self) -> ApiError {
        match self {
            Self::Stopped | Self::RestartRequired => {
                ApiError::conflict(self.code(), self.to_string(), json!({}))
            }
            Self::SettingsUnavailable => ApiError::unavailable(self.code(), self.to_string()),
        }
    }
}

impl std::fmt::Display for ChetAdmissionGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::RestartRequired => {
                "Chet's Runtime Profile has changed. Restart Chet before sending a request."
            }
            Self::Stopped => "Chet is stopped. Start Chet before sending a request.",
            Self::SettingsUnavailable => "CCCC could not confirm Chet's settings.",
        })
    }
}

impl std::error::Error for ChetAdmissionGate {}

pub(crate) fn manually_stopped(home: &HomeLayout) -> Result<bool, ChetAdmissionGate> {
    cccc_core::settings::load(home)
        .map(|settings| settings.codex_voice.chet_manually_stopped)
        .map_err(|_| ChetAdmissionGate::SettingsUnavailable)
}

pub(crate) fn require_chet_enabled(home: &HomeLayout) -> Result<(), ChetAdmissionGate> {
    if manually_stopped(home)? {
        return Err(ChetAdmissionGate::Stopped);
    }
    Ok(())
}

pub(crate) fn api_error(error: &anyhow::Error) -> Option<ApiError> {
    error
        .downcast_ref::<ChetAdmissionGate>()
        .map(|gate| gate.api_error())
}

fn save_pause(home: &HomeLayout, stopped: bool) -> Result<(), ChetAdmissionGate> {
    let saved = cccc_core::settings::update(home, |settings| {
        settings.codex_voice.chet_manually_stopped = stopped;
        Ok(())
    });
    // The rename can have happened even when the directory sync fails.
    if saved.is_err() && !manually_stopped(home).is_ok_and(|value| value == stopped) {
        return Err(ChetAdmissionGate::SettingsUnavailable);
    }
    Ok(())
}

fn start_failed(problem: Option<Value>) -> ApiError {
    ApiError::unavailable("chet_start_failed", "Chet could not start.")
        .with_details(json!({"start_problem": problem}))
}

fn stop_failed() -> ApiError {
    ApiError::unavailable(
        "chet_stop_failed",
        "Chet has not finished stopping. Please try again.",
    )
    .with_details(json!({"manually_stopped":true,"retryable":true}))
}

pub(super) struct FreshStart {
    token: String,
    attempt: persistence::ControlledResume,
    epoch: u64,
    paused: bool,
}

impl CodexVoiceSessions {
    pub(crate) fn chet_epoch(&self) -> u64 {
        self.chet_admission_epoch.load(Ordering::Acquire)
    }

    /// A private input's absent/present lookup and registration must agree with
    /// concurrent Stop and Start. Runtime admission occurs after this guard drops.
    pub(crate) async fn lock_chet_registration(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.cleanup_gate.lock().await
    }

    /// Publish the same owner for registration without extending its lifetime.
    /// Only the holder of the manager lock can replace or retire it.
    pub(super) fn set_chet_owner(
        &self,
        state: &mut ManagedState,
        owner: Option<Arc<AnalystRuntime>>,
    ) {
        let mut current = self
            .registration_owner
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *current = owner.as_ref().map(Arc::downgrade).unwrap_or_default();
        state.fresh_start = None;
        state.analyst = owner;
    }

    pub(super) fn offer_fresh_start(
        &self,
        state: &mut ManagedState,
        attempt: Option<&persistence::ControlledResume>,
        paused: bool,
    ) {
        let epoch = self.chet_epoch();
        // Waiting Group inputs can keep retrying this same load while the
        // user is reading the confirmation dialog.
        if let Some(offer) = state.fresh_start.as_ref()
            && Some(&offer.attempt) == attempt
            && offer.epoch == epoch
            && offer.paused == paused
        {
            return;
        }
        state.fresh_start = attempt.map(|attempt| FreshStart {
            token: uuid::Uuid::new_v4().to_string(),
            attempt: attempt.clone(),
            epoch,
            paused,
        });
    }

    fn fresh_start_offer<'a>(
        &self,
        state: &'a ManagedState,
        paused: bool,
    ) -> Option<&'a FreshStart> {
        state.fresh_start.as_ref().filter(|offer| {
            state.analyst.is_none()
                && state.active.is_none()
                && offer.epoch == self.chet_epoch()
                && offer.paused == paused
        })
    }

    pub(crate) fn chet_needs_restart(&self) -> bool {
        let owner = self
            .registration_owner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upgrade();
        owner.is_some_and(|owner| owner.restart_required())
    }

    pub(crate) fn chet_user_status(&self, home: &HomeLayout) -> Result<Value, ChetAdmissionGate> {
        let state = self.state.try_lock().ok();
        let paused = manually_stopped(home)?;
        let mut status = self.chet_lifecycle_status(state.as_deref(), paused);
        if let Some(state) = state.as_deref()
            && let Some(offer) = self.fresh_start_offer(state, paused)
            && offer.attempt.current_runtime(home).is_some()
        {
            status["fresh_start_token"] = json!(offer.token);
        }
        Ok(status)
    }

    fn chet_lifecycle_status(&self, state: Option<&ManagedState>, paused: bool) -> Value {
        let mut status = self.chet_status_locked(state);
        status["manually_stopped"] = json!(paused);
        let backoff = self
            .chet_backoff
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(backoff) = backoff.filter(|_| !paused) {
            status["backoff"] = backoff;
        }
        if let Some(owner) = state.and_then(|state| state.analyst.as_ref()) {
            status["runtime"] = json!(owner.launch_runtime.runtime);
            if owner.restart_required() {
                status["restart_required"] = json!(true);
            }
        }
        status
    }

    pub(crate) async fn start_chet(
        &self,
        home: &HomeLayout,
        new_session_for: Option<String>,
    ) -> Result<Value, ApiError> {
        let sessions = self.clone();
        let home = home.clone();
        tokio::spawn(async move { sessions.start_chet_locked(&home, new_session_for).await })
            .await
            .map_err(|_| start_failed(None))?
    }

    async fn start_chet_locked(
        &self,
        home: &HomeLayout,
        new_session_for: Option<String>,
    ) -> Result<Value, ApiError> {
        let _cleanup = self.cleanup_gate.lock().await;
        self.reconnect(home).await.map_err(|_| start_failed(None))?;
        let mut state = Arc::clone(&self.state).lock_owned().await;
        self.ensure_open()
            .map_err(|error| restart::api_error(&error).unwrap_or_else(|| start_failed(None)))?;
        let paused = manually_stopped(home).map_err(ChetAdmissionGate::api_error)?;
        let start = if let Some(token) = new_session_for {
            let offer = self
                .fresh_start_offer(&state, paused)
                .filter(|offer| offer.token == token);
            let fresh = match offer {
                Some(offer) if offer.attempt.still_current(home).await => {
                    offer.attempt.fresh_start(home)
                }
                _ => None,
            }
            .ok_or_else(|| {
                ApiError::conflict(
                    "chet_generation_changed",
                    start_error::GenerationChanged.to_string(),
                    json!({}),
                )
            })?;
            state.fresh_start = None;
            if !paused {
                self.chet_admission_epoch.fetch_add(1, Ordering::AcqRel);
            }
            fresh
        } else {
            AnalystStart::Explicit
        };
        if paused {
            self.retire_chet_owner(home, &mut state, true)
                .await
                .map_err(|_| stop_failed())?;
        } else if state
            .analyst
            .as_ref()
            .is_some_and(|owner| owner.reusable_for_call())
        {
            return Ok(self.chet_lifecycle_status(Some(&state), false));
        }

        let (mut state, _) =
            self.prepare_chet_locked(home, state, start)
                .await
                .map_err(|failure| {
                    if let RealtimeChetSubmitError::NotStarted { error, .. } = failure
                        && let Some(api) = restart::api_error(&error)
                    {
                        return api;
                    }
                    let problem = self
                        .chet_start_problem
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone();
                    start_failed(problem)
                })?;
        if let Err(error) = self.ensure_open() {
            if paused
                && self
                    .retire_chet_owner(home, &mut state, false)
                    .await
                    .is_err()
            {
                tracing::warn!("Chet could not stop after its start was superseded");
            }
            return Err(restart::api_error(&error).unwrap_or_else(|| start_failed(None)));
        }
        if paused {
            if let Err(error) = save_pause(home, false) {
                if self
                    .retire_chet_owner(home, &mut state, false)
                    .await
                    .is_err()
                {
                    tracing::warn!("Chet could not stop after its settings write failed");
                }
                return Err(error.api_error());
            }
            self.chet_admission_epoch.fetch_add(1, Ordering::AcqRel);
        }
        Ok(self.chet_lifecycle_status(Some(&state), false))
    }

    pub(crate) async fn stop_chet(&self, home: &HomeLayout) -> Result<Value, ApiError> {
        let sessions = self.clone();
        let home = home.clone();
        tokio::spawn(async move {
            let _cleanup = sessions.cleanup_gate.lock().await;
            sessions.reconnect(&home).await.map_err(|_| stop_failed())?;
            let mut state = sessions.state.lock().await;
            let paused = manually_stopped(&home).map_err(ChetAdmissionGate::api_error)?;
            let owner = state.analyst.clone();
            let save_intent = || {
                if !paused {
                    save_pause(&home, true)?;
                    sessions.chet_admission_epoch.fetch_add(1, Ordering::AcqRel);
                }
                if let Some(owner) = &owner {
                    owner.terminal_retired.store(true, Ordering::Release);
                }
                Ok(())
            };
            if let Some(owner) = &owner {
                owner.analyst.begin_retirement(save_intent).await
            } else {
                save_intent()
            }
            .map_err(ChetAdmissionGate::api_error)?;
            state.fresh_start = None;
            sessions
                .retire_chet_owner(&home, &mut state, true)
                .await
                .map_err(|_| stop_failed())?;
            Ok(sessions.chet_lifecycle_status(Some(&state), true))
        })
        .await
        .map_err(|_| {
            ApiError::unavailable("chet_stop_failed", "CCCC could not confirm Chet stopped.")
        })?
    }

    /// Keep the exact owner available for a retry if one of its parts cannot
    /// be stopped. A formal call only detaches that owner's Analyst.
    pub(super) async fn retire_chet_owner(
        &self,
        home: &HomeLayout,
        state: &mut ManagedState,
        interrupt_terminal: bool,
    ) -> Result<()> {
        let Some(analyst) = state.analyst.clone() else {
            return Ok(());
        };
        analyst
            .analyst
            .begin_retirement(|| {
                analyst.terminal_retired.store(true, Ordering::Release);
                Ok::<(), std::convert::Infallible>(())
            })
            .await?;
        let call = if let Some(call) = state.active.as_ref()
            && call
                .analyst()
                .is_some_and(|attached| Arc::ptr_eq(&attached, &analyst))
        {
            if call.realtime().is_some() {
                call.detach_realtime_analyst(analyst.analyst.generation());
                Ok(())
            } else {
                call.connection_state
                    .store(CONNECTION_CLOSING, Ordering::Release);
                let result = call.call.stop_for_web(call.call.generation()).await;
                if result.is_ok() {
                    state.active = None;
                }
                result
            }
        } else {
            Ok(())
        };
        let (terminal, runtime) = analyst
            .retire_parts(interrupt_terminal, analyst.analyst.finish_retirement())
            .await;
        if analyst.analyst.history_failed() {
            self.mark_chet_history_write_failed();
        }
        let expiries = if analyst.analyst.is_managed() {
            Ok(())
        } else {
            settle_chet_expiries(home, &state.group_waits, &analyst.analyst).await
        };
        if runtime.is_ok()
            && let Err(error) = analyst.finish_chet_projection().await
        {
            self.mark_chet_history_write_failed();
            return Err(error);
        }
        if expiries.is_err() {
            self.mark_chet_history_write_failed();
        }
        call?;
        terminal?;
        runtime?;
        expiries?;
        self.set_chet_owner(state, None);
        Ok(())
    }
}

async fn settle_chet_expiries(
    home: &HomeLayout,
    waits: &[ChetGroupWait],
    owner: &CodexVoiceAnalyst,
) -> Result<()> {
    let client = cccc_client::DaemonClient::new(home.clone())
        .without_voice_origin()
        .with_timeout(std::time::Duration::from_secs(5));
    for source in waits {
        if !source.wait.upgrade().is_some_and(|wait| wait.expired()) {
            continue;
        }
        let correlation = format!("chet-group:{}", source.input_id);
        match record_wait_expiry(&client, source.input_id, &source.group_id).await? {
            Expiry::Recorded => owner.confirm_group_wait_expiry(&correlation).await,
            Expiry::OtherOutcome => owner.release_group_wait_unconfirmed(&correlation).await,
        }
    }
    Ok(())
}
