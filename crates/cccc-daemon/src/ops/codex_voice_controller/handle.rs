use super::*;
use crate::ops::codex_voice_lifecycle::GroupWaitDeadline;
use crate::session_owner::chet::{Action, Remote};
use anyhow::{Result, ensure};
use cccc_core::chet_history::VoiceDelegation;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

impl CodexVoiceAnalyst {
    pub async fn launch(home: &HomeLayout, config: LaunchConfig) -> Result<Self> {
        Self::launch_local(home, config, BTreeMap::new()).await
    }
    pub(crate) async fn launch_local(
        home: &HomeLayout,
        config: LaunchConfig,
        host: BTreeMap<String, String>,
    ) -> Result<Self> {
        Ok(Self(Binding::Local(
            LocalAnalyst::launch(home, config, host).await?,
        )))
    }
    pub async fn launch_identity(home: &HomeLayout, fingerprint: [u8; 32]) -> Result<String> {
        Remote::identity(home, fingerprint).await
    }
    pub async fn launch_managed(
        home: &HomeLayout,
        config: LaunchConfig,
        resume_identity: Option<String>,
    ) -> Result<Self> {
        Ok(Self(Binding::Managed(Arc::new(
            Remote::start(home, config, resume_identity).await?,
        ))))
    }
    pub async fn discover(home: &HomeLayout) -> Result<Option<Self>> {
        Ok(Remote::discover(home)
            .await?
            .map(|r| Self(Binding::Managed(Arc::new(r)))))
    }
    #[cfg(test)]
    pub(crate) fn from_session(session: AnalystSession) -> Self {
        Self(Binding::Local(LocalAnalyst::from_session(session)))
    }
    #[cfg(test)]
    pub(super) fn local(&self) -> &LocalAnalyst {
        match &self.0 {
            Binding::Local(l) => l,
            Binding::Managed(_) => unreachable!("local voice fixture"),
        }
    }
    #[cfg(test)]
    pub fn subscribe(&self) -> broadcast::Receiver<AnalystEvent> {
        self.local().subscribe()
    }
    pub fn is_managed(&self) -> bool {
        matches!(self.0, Binding::Managed(_))
    }
    pub fn held_launch(&self) -> Option<&crate::session_owner::chet::HeldLaunch> {
        match &self.0 {
            Binding::Local(_) => None,
            Binding::Managed(r) => Some(&r.info.launch),
        }
    }

    pub fn holder_gone(&self) -> bool {
        matches!(&self.0, Binding::Managed(r) if r.gone())
    }

    pub fn disconnected(&self) -> bool {
        matches!(&self.0, Binding::Managed(r) if r.state().disconnected)
    }

    pub fn checks_claude_input(&self) -> bool {
        match &self.0 {
            Binding::Local(l) => l.session.runtime() == cccc_contracts::ActorRuntime::Claude,
            Binding::Managed(r) => r.info.checks_claude_input,
        }
    }

    pub async fn ready_for_chet_input(&self) -> bool {
        match &self.0 {
            Binding::Local(l) => l.session.ready_for_chet_input().await,
            Binding::Managed(r) => r.ready_for_chet_input().await,
        }
    }

    pub fn generation(&self) -> &str {
        match &self.0 {
            Binding::Local(l) => l.generation(),
            Binding::Managed(r) => &r.info.generation,
        }
    }
    pub fn thread_id(&self) -> &str {
        match &self.0 {
            Binding::Local(l) => l.thread_id(),
            Binding::Managed(r) => &r.info.thread_id,
        }
    }
    pub fn tui_command(&self) -> Vec<String> {
        match &self.0 {
            Binding::Local(l) => l.tui_command(),
            Binding::Managed(_) => Vec::new(),
        }
    }
    pub fn tui_environment(&self) -> BTreeMap<String, String> {
        match &self.0 {
            Binding::Local(l) => l.tui_environment(),
            Binding::Managed(_) => BTreeMap::new(),
        }
    }
    pub fn tui_ready(&self) -> bool {
        match &self.0 {
            Binding::Local(l) => l.tui_ready(),
            Binding::Managed(r) => r.info.tui_ready,
        }
    }
    pub fn structured_only(&self) -> bool {
        match &self.0 {
            Binding::Local(l) => l.structured_only(),
            Binding::Managed(r) => r.info.structured,
        }
    }
    pub fn resumable(&self) -> bool {
        match &self.0 {
            Binding::Local(l) => l.resumable(),
            Binding::Managed(r) => r.state().resumable,
        }
    }
    pub fn materialized(&self) -> bool {
        matches!(&self.0,Binding::Managed(r) if r.state().materialized)
    }
    pub fn history_failed(&self) -> bool {
        matches!(&self.0,Binding::Managed(r) if r.state().failed)
    }
    pub fn voice_map(&self) -> HashMap<String, Uuid> {
        match &self.0 {
            Binding::Local(_) => HashMap::new(),
            Binding::Managed(r) => r.state().voice.clone(),
        }
    }
    pub async fn record_voice(&self, key: String, delegation: VoiceDelegation) -> Result<()> {
        match &self.0 {
            Binding::Local(_) => anyhow::bail!("local Voice uses its existing history writer"),
            Binding::Managed(r) => r.control(Action::RecordVoice { key, delegation }).await,
        }
    }
    pub fn queued_inputs(&self) -> usize {
        match &self.0 {
            Binding::Local(l) => l.queued_inputs(),
            Binding::Managed(r) => r.state().queued,
        }
    }
    pub fn try_in_flight(&self) -> Option<(Vec<String>, Vec<String>)> {
        match &self.0 {
            Binding::Local(l) => l.try_in_flight(),
            Binding::Managed(r) => r.state().in_flight.clone(),
        }
    }
    pub fn permissions(&self) -> Vec<Value> {
        match &self.0 {
            Binding::Local(l) => l.permissions(),
            Binding::Managed(r) => r.state().permissions.clone(),
        }
    }
    pub async fn respond_permission(&self, generation: &str, id: &str, allow: bool) -> Result<()> {
        ensure!(generation == self.generation(), "Chet session changed");
        match &self.0 {
            Binding::Local(l) => l.respond_permission(generation, id, allow).await,
            Binding::Managed(r) => {
                r.control(Action::Permission {
                    id: id.into(),
                    allow,
                })
                .await
            }
        }
    }
    pub async fn respond_interaction(
        &self,
        generation: &str,
        id: &str,
        reply: Value,
    ) -> Result<()> {
        ensure!(generation == self.generation(), "Chet session changed");
        match &self.0 {
            Binding::Local(l) => l.respond_interaction(generation, id, reply).await,
            Binding::Managed(r) => {
                r.control(Action::Interaction {
                    id: id.into(),
                    reply,
                })
                .await
            }
        }
    }
    pub fn held_tasks(&self) -> Option<crate::session_owner::chet::manual::Snapshot> {
        match &self.0 {
            Binding::Local(_) => None,
            Binding::Managed(r) => Some(r.info.manual.clone()),
        }
    }

    pub async fn submit_manual_input(
        &self,
        id: &str,
        text: &str,
        call_generation: Option<&str>,
        input: &str,
    ) -> Result<VoiceDelegationAdmission> {
        match &self.0 {
            Binding::Local(l) => l.submit_input(id, input).await,
            Binding::Managed(r) => {
                r.control(Action::Manual {
                    id: id.into(),
                    text: text.into(),
                    call_generation: call_generation.map(str::to_owned),
                    input: input.into(),
                })
                .await
            }
        }
    }

    pub async fn submit_input(&self, id: &str, text: &str) -> Result<VoiceDelegationAdmission> {
        self.admit_input(id, text, AnalystTurnOrigin::Terminal)
            .await
    }
    pub async fn submit_chet_text(&self, id: &str, text: &str) -> Result<VoiceDelegationAdmission> {
        self.admit_input(id, text, AnalystTurnOrigin::ChetText)
            .await
    }
    pub async fn submit_group_input(
        &self,
        id: &str,
        text: &str,
    ) -> Result<VoiceDelegationAdmission> {
        self.admit_input(id, text, AnalystTurnOrigin::Group).await
    }
    pub async fn begin_actor_result(
        &self,
        id: &str,
        text: &str,
        speakable: bool,
    ) -> Result<VoiceDelegationAdmission> {
        self.admit_input(id, text, AnalystTurnOrigin::ActorResult { speakable })
            .await
    }
    pub(crate) async fn admit_input(
        &self,
        id: &str,
        text: &str,
        origin: AnalystTurnOrigin,
    ) -> Result<VoiceDelegationAdmission> {
        match &self.0 {
            Binding::Local(l) => match origin {
                AnalystTurnOrigin::Terminal => l.submit_input(id, text).await,
                AnalystTurnOrigin::ChetText => l.submit_chet_text(id, text).await,
                AnalystTurnOrigin::Group => l.submit_group_input(id, text).await,
                AnalystTurnOrigin::ActorResult { speakable } => {
                    l.begin_actor_result(id, text, speakable).await
                }
                _ => l.lifecycle.admit_input(id, text, origin).await,
            },
            Binding::Managed(r) => {
                r.control(Action::Submit {
                    id: id.into(),
                    text: text.into(),
                    origin,
                    wait: None,
                })
                .await
            }
        }
    }
    pub async fn submit_group_input_until(
        &self,
        id: &str,
        text: &str,
        deadline: &GroupWaitDeadline,
    ) -> Result<VoiceDelegationAdmission> {
        self.submit_group_source_until(id, "", text, deadline).await
    }

    pub async fn in_flight(&self, id: &str) -> bool {
        match &self.0 {
            Binding::Local(l) => l
                .try_in_flight()
                .is_none_or(|(q, w)| q.iter().chain(&w).any(|i| i == id)),
            Binding::Managed(r) if r.gone() => false,
            Binding::Managed(r) => r
                .control(Action::InFlight { id: id.into() })
                .await
                .unwrap_or(true),
        }
    }

    pub async fn submit_group_source_until(
        &self,
        id: &str,
        group_id: &str,
        text: &str,
        deadline: &GroupWaitDeadline,
    ) -> Result<VoiceDelegationAdmission> {
        match &self.0 {
            Binding::Local(l) => l.submit_group_input_until(id, text, deadline).await,
            Binding::Managed(r) => {
                r.control(Action::Submit {
                    id: id.into(),
                    text: text.into(),
                    origin: AnalystTurnOrigin::Group,
                    wait: Some((group_id.to_owned(), deadline.into())),
                })
                .await
            }
        }
    }
    pub fn opencode_connection_lost(&self) -> bool {
        match &self.0 {
            Binding::Local(l) => l.opencode_connection_lost(),
            Binding::Managed(r) => r.state().lost,
        }
    }
    pub async fn observe_group_wait(&self, deadline: &GroupWaitDeadline) {
        if let Binding::Local(l) = &self.0 {
            l.observe_group_wait(deadline).await;
        }
    }
    pub async fn observe_held_wait(&self, id: Uuid, deadline: &GroupWaitDeadline) -> Result<()> {
        match &self.0 {
            Binding::Local(l) => l.observe_group_wait(deadline).await,
            Binding::Managed(r) => {
                // Only OpenCode observes this deadline. A disconnected owner can
                // reject even a no-op request before Web replaces it.
                if r.info.launch.runtime != cccc_contracts::ActorRuntime::Opencode {
                    return Ok(());
                }
                if r.control::<bool>(Action::ObserveWait {
                    id: format!("chet-group:{id}"),
                    wait: deadline.into(),
                })
                .await?
                {
                    deadline.mark_expired()
                }
            }
        }
        Ok(())
    }
    pub async fn group_wait_expired(&self, id: &str) -> bool {
        match &self.0 {
            Binding::Local(l) => l.group_wait_expired(id).await,
            Binding::Managed(r) => r
                .control(Action::Expired { id: id.into() })
                .await
                .unwrap_or(false),
        }
    }
    pub async fn confirm_group_wait_expiry(&self, id: &str) {
        match &self.0 {
            Binding::Local(l) => l.confirm_group_wait_expiry(id).await,
            Binding::Managed(r) => {
                let _ = r
                    .control::<()>(Action::SettleWait {
                        id: id.into(),
                        expired: true,
                    })
                    .await;
            }
        }
    }
    pub async fn release_group_wait_unconfirmed(&self, id: &str) {
        match &self.0 {
            Binding::Local(l) => l.release_group_wait_unconfirmed(id).await,
            Binding::Managed(r) => {
                let _ = r
                    .control::<()>(Action::SettleWait {
                        id: id.into(),
                        expired: false,
                    })
                    .await;
            }
        }
    }
    pub async fn input_was_admitted(&self, id: &str) -> bool {
        match &self.0 {
            Binding::Local(l) => l.input_was_admitted(id).await,
            Binding::Managed(r) => r
                .control(Action::Admitted { id: id.into() })
                .await
                .unwrap_or(true),
        }
    }
    pub fn subscribe_lifecycle(&self) -> broadcast::Receiver<AnalystLifecycleEvent> {
        match &self.0 {
            Binding::Local(l) => l.subscribe_lifecycle(),
            Binding::Managed(r) => r.subscribe(),
        }
    }
    pub async fn reject_native_input(&self, id: &str) -> Result<bool> {
        match &self.0 {
            Binding::Local(l) => l.reject_native_input(id).await,
            Binding::Managed(r) => r.control(Action::RejectNative { id: id.into() }).await,
        }
    }
    pub async fn is_busy(&self) -> bool {
        match &self.0 {
            Binding::Local(l) => l.is_busy().await,
            Binding::Managed(r) => r
                .control(Action::Busy { replacement: false })
                .await
                .unwrap_or(true),
        }
    }
    pub async fn is_busy_for_replacement(&self) -> bool {
        match &self.0 {
            Binding::Local(l) => l.is_busy_for_replacement().await,
            Binding::Managed(r) if r.gone() => false,
            Binding::Managed(r) => r
                .control(Action::Busy { replacement: true })
                .await
                .unwrap_or(true),
        }
    }
    pub async fn terminal_input_allowed(&self) -> bool {
        match &self.0 {
            Binding::Local(l) => l.terminal_input_allowed().await,
            Binding::Managed(r) => r.control(Action::TerminalAllowed).await.unwrap_or(false),
        }
    }
    pub async fn terminal_command(&self, command: Value) -> Result<Value> {
        match &self.0 {
            Binding::Local(_) => anyhow::bail!("local terminal"),
            Binding::Managed(r) => r.control(Action::Terminal(command)).await,
        }
    }
    pub async fn cancel_current(&self) -> Result<bool> {
        match &self.0 {
            Binding::Local(l) => l.cancel_current().await,
            Binding::Managed(r) => r.control(Action::Cancel).await,
        }
    }
    pub async fn shutdown(&self) -> Result<()> {
        match &self.0 {
            Binding::Local(l) => l.shutdown().await,
            Binding::Managed(r) => r.stop().await,
        }
    }
    pub fn set_terminal_interrupt(&self, value: bool) {
        if let Binding::Managed(r) = &self.0 {
            r.set_interrupt(value)
        }
    }
    pub async fn begin_retirement<E>(
        &self,
        save_intent: impl FnOnce() -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        match &self.0 {
            Binding::Local(l) => l.begin_retirement(save_intent).await,
            Binding::Managed(r) => {
                save_intent()?;
                let _ = r.control::<()>(Action::Retire).await;
                Ok(())
            }
        }
    }
    pub async fn finish_retirement(&self) -> Result<()> {
        match &self.0 {
            Binding::Local(l) => l.finish_retirement().await,
            Binding::Managed(r) => r.stop().await,
        }
    }
    pub fn revoke_group_terminal(&self) {
        if let Binding::Local(l) = &self.0 {
            l.revoke_group_terminal()
        }
    }
    pub(crate) async fn renew_lease(&self, home: &HomeLayout) {
        if let Binding::Local(l) = &self.0 {
            l.renew_lease(home).await
        }
    }
    pub async fn detach_web(&self) -> Result<()> {
        match &self.0 {
            Binding::Managed(r) => r.control(Action::Detach).await,
            Binding::Local(_) => Ok(()),
        }
    }
    pub fn terminate_local_processes(&self) -> Result<bool> {
        match &self.0 {
            Binding::Local(l) => l.terminate_local_processes(),
            Binding::Managed(_) => Ok(false),
        }
    }
}
