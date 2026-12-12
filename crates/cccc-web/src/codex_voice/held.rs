//! Attach once at Web startup, before accepting requests or following Group
//! inputs. Loading a page or observing status must never launch a Runtime.
use super::*;
use anyhow::Result;

impl CodexVoiceSessions {
    pub(crate) async fn attach_held_chet(self: &Arc<Self>, home: &HomeLayout) {
        self.daemon_owned.store(true, Ordering::Release);
        if self.reconnect(home).await.is_err() {
            // Another owner might still be launching. Retry discovery, never a
            // launch or a delivery. The daemon refuses a second live instance.
            let manager = Arc::downgrade(self);
            let home = home.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    let Some(manager) = manager.upgrade() else {
                        return;
                    };
                    if manager.ensure_open().is_err() || manager.reconnect(&home).await.is_ok() {
                        return;
                    }
                }
            });
        }
    }

    pub(super) async fn reconnect(&self, home: &HomeLayout) -> Result<()> {
        if !self.daemon_owned.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut state = self.state.lock().await;
        if let Some(owner) = &state.analyst {
            if !owner.analyst.holder_gone() {
                return Ok(());
            }
            self.set_chet_owner(&mut state, None);
        }
        let Some(analyst) = CodexVoiceAnalyst::discover(home).await? else {
            return Ok(());
        };
        let held = analyst.held_launch().expect("discovered managed Chet");
        let cwd = held.grok_workspace.clone();
        // Never ask the holder to send credentials back to Web. When settings
        // no longer match, keep the real identity and require explicit Apply.
        let resolved = persistence::analyst_runtime(home)
            .ok()
            .filter(|c| c.fingerprint() == held.fingerprint);
        let stale = resolved.is_none();
        let launch = resolved.unwrap_or_else(|| ResolvedAgentRuntime {
            runtime: held.runtime,
            runtime_mode: held.mode,
            command: Vec::new(),
            environment: Default::default(),
        });
        let working = analyst
            .try_in_flight()
            .is_none_or(|(q, w)| !q.is_empty() || !w.is_empty());
        let owner = Arc::new(AnalystRuntime::new(
            (held.linked || stale).then(|| home.clone()),
            cccc_core::codex_voice_settings::workdir(home)?,
            analyst,
            launch,
            cwd,
            if working { "working" } else { "ready" },
            String::new(),
        ));
        if let Some(snapshot) = owner.analyst.held_tasks() {
            owner.restore_manual_tasks(snapshot);
        }
        if owner.analyst.disconnected() {
            owner.mark_failed("analyst_disconnected");
        }
        if owner.analyst.materialized() && !stale {
            persistence::persist_analyst(home, &owner, true)?;
        }
        self.set_chet_owner(&mut state, Some(Arc::clone(&owner)));
        owner.start_monitor(home.clone(), Arc::clone(&self.chet_history_write_failed));
        Ok(())
    }
}
