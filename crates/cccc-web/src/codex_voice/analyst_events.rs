use super::*;
use cccc_daemon::experimental_codex_voice::AnalystCompletionSource;

impl AnalystRuntime {
    pub(super) fn start_monitor(
        self: &Arc<Self>,
        home: HomeLayout,
        history_failure: Arc<AtomicBool>,
    ) {
        let mut events = self.analyst.subscribe_lifecycle();
        let weak = Arc::downgrade(self);
        // A managed analyst has its own writer. This subscriber is only a
        // console projection and may disappear while a turn is running.
        let history_tx = (!self.analyst.is_managed())
            .then(|| self.local_history_writer(home.clone(), Arc::clone(&history_failure)));
        let task = tokio::spawn(async move {
            loop {
                let event = match events.recv().await {
                    Ok(event) => event,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::warn!(skipped, "Voice Analyst runtime projection lost events");
                        if let Some(runtime) = weak.upgrade() {
                            history_failure.store(true, Ordering::Release);
                            runtime.analyst.revoke_group_terminal();
                            chet_events::clear_live(&runtime);
                            runtime.project_manual_event(&AnalystLifecycleEvent::NeedsAttention {
                                code: "analyst_event_gap",
                            });
                            runtime.mark_failed("analyst_event_gap");
                        }
                        break;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        if let Some(runtime) = weak.upgrade() {
                            runtime.analyst.revoke_group_terminal();
                            chet_events::clear_live(&runtime);
                        }
                        break;
                    }
                };
                let Some(runtime) = weak.upgrade() else {
                    break;
                };
                // A failed notification projection does not invalidate other
                // live work or settle a manual task as unconfirmed.
                if matches!(
                    event,
                    AnalystLifecycleEvent::NeedsAttention {
                        code: "actor_result_return_failed"
                    }
                ) {
                    runtime.mark_failed("actor_result_return_failed");
                    continue;
                }
                let completion = matches!(event, AnalystLifecycleEvent::Completed { .. });
                if !completion || history_tx.is_none() {
                    chet_events::update_live(&runtime, &event);
                }
                if let Some(history_tx) = &history_tx
                    && cccc_daemon::session_owner::chet::history::is_history_event(&event)
                    && history_tx
                        .try_send(chet_events::HistoryCommand::Lifecycle(event.clone()))
                        .is_err()
                {
                    history_failure.store(true, Ordering::Release);
                    tracing::warn!("Chet lifecycle history queue is unavailable");
                    if completion {
                        chet_events::update_live(&runtime, &event);
                    }
                }
                runtime.project_manual_event(&event);
                match event {
                    AnalystLifecycleEvent::Started { .. } => {
                        runtime.mark_working();
                        if let Err(error) = persistence::persist_analyst(&home, &runtime, true) {
                            tracing::warn!(%error, "failed to persist materialized Voice Analyst");
                        }
                    }
                    AnalystLifecycleEvent::Associated { .. } => runtime.mark_working(),
                    AnalystLifecycleEvent::Completed {
                        source,
                        turn_id,
                        delegation_ids,
                        status,
                        error,
                        result,
                        ..
                    } => {
                        runtime.mark_completed(&status, &result, &error);
                        if history_tx.is_some()
                            && source != AnalystCompletionSource::HostUnconfirmed
                            && let Err(error) = cccc_core::voice_notifications::processed(
                                &home,
                                &delegation_ids,
                                runtime.analyst.generation(),
                                &turn_id,
                                &notification_result_text(&status, &result),
                            )
                        {
                            tracing::warn!(%error, "failed to persist Voice notification result");
                            runtime.mark_failed("actor_result_return_failed");
                        }
                    }
                    AnalystLifecycleEvent::NeedsAttention { code } => runtime.mark_failed(code),
                    AnalystLifecycleEvent::Disconnected => {
                        runtime.analyst.revoke_group_terminal();
                        runtime.mark_failed("analyst_disconnected");
                    }
                    AnalystLifecycleEvent::Progress { text, .. } => runtime.add_progress(&text),
                    AnalystLifecycleEvent::Queued { .. } => {}
                    AnalystLifecycleEvent::Retired => break,
                }
            }
        });
        *self
            .monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(task);
    }

    fn local_history_writer(
        self: &Arc<Self>,
        home: HomeLayout,
        failure: Arc<AtomicBool>,
    ) -> tokio::sync::mpsc::Sender<chet_events::HistoryCommand> {
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        *self
            .chet_writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tx.clone());
        let weak = Arc::downgrade(self);
        let mut recorder = cccc_daemon::session_owner::chet::history::Recorder::new(
            home,
            self.analyst.generation().to_owned(),
        );
        let writer = tokio::spawn(async move {
            while let Some(command) = rx.recv().await {
                let saved = recorder.record(&command).await.is_ok();
                if !saved {
                    failure.store(true, Ordering::Release);
                    tracing::warn!("Chet lifecycle history could not be confirmed");
                }
                if let chet_events::HistoryCommand::Lifecycle(
                    event @ AnalystLifecycleEvent::Completed { .. },
                ) = &command
                {
                    if saved && recorder.project_group_result(event).await.is_err() {
                        tracing::warn!("Chet Group Voice result could not be confirmed");
                        if let Some(runtime) = weak.upgrade() {
                            runtime.mark_failed("actor_result_return_failed");
                        }
                    }
                    if let Some(runtime) = weak.upgrade() {
                        chet_events::update_live(&runtime, event);
                    }
                }
            }
        });
        *self
            .chet_history_task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(writer);
        tx
    }

    /// The lifecycle publishes retirement after its last event. Wait for the
    /// monitor to hand off those events before confirming the history writes.
    pub(super) async fn finish_chet_projection(&self) -> anyhow::Result<()> {
        let monitor = self
            .monitor
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let monitor_result = match monitor {
            Some(task) => task.await,
            None => Ok(()),
        };
        self.chet_writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let writer = self
            .chet_history_task
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(mut writer) = writer {
            match tokio::time::timeout(restart::CLEANUP_TIMEOUT, &mut writer).await {
                Ok(result) => result?,
                Err(_) => {
                    *self
                        .chet_history_task
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(writer);
                    anyhow::bail!("Chet history did not finish saving before the stop deadline");
                }
            }
        }
        monitor_result?;
        Ok(())
    }
}
