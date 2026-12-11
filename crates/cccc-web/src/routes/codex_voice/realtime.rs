use super::delegation_diagnostics;
use super::targets;
use super::turn_binding::{FinalText, TurnBinding, TurnOrigin};
use super::voice_relay::{Invocation, RelayWork, checked_text};
use super::voice_socket::{send_error, send_json};
use crate::AppState;
use crate::codex_voice::{
    ActiveSession, RealtimeChetSubmitError, SelectedVoiceTarget, realtime::target_label,
};
use axum::extract::ws::WebSocket;
use cccc_contracts::codex_voice::VoiceHandoffContext;
use cccc_contracts::codex_voice::relay::{
    VoiceRelayGroup, VoiceRelayMember, VoiceRelayTarget, VoiceTarget, VoiceTargetView,
};
use cccc_core::chet_history::{Record, Store, TranscriptRole};
use cccc_core::{HomeLayout, voice_notifications, voice_recording_lease};
use cccc_daemon::experimental_codex_voice::{
    CodexVoiceCall, ProviderDelegation, realtime_notice_commands,
};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WAIT_TO_SEND: Duration = Duration::from_secs(8);
const WAIT_TO_CONFIRM: Duration = Duration::from_secs(5);
const WAIT_FOR_TURN: Duration = Duration::from_secs(5);
// Allow some transport skew in addition to the 1.5-second audio gap.
const WAIT_FOR_CONTINUATION: Duration = Duration::from_secs(2);
const MAX_PENDING: usize = 8;
const MAX_DELEGATIONS: usize = 4096;
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

type SocketResult = Result<(), &'static str>;

fn waiting_for_continuation(finished_at: Instant, now: Instant) -> bool {
    now < finished_at + WAIT_FOR_CONTINUATION
}

pub(super) struct Realtime {
    turns: TurnBinding,
    chet_revisions: HashSet<u64>,
    shown_crossings: HashSet<u64>,
    seen_delegations: HashSet<String>,
    delegated_turns: HashSet<String>,
    proposals: VecDeque<Proposal>,
    switching: Option<Switch>,
    ready: bool,
    report_window: Option<Arc<voice_notifications::DirectReportWindow>>,
    context_end: u64,
    context_pending: u64,
    next_report_scan: Instant,
    history_cursor: u64,
    chet_tasks: Vec<ChetTask>,
    chet_submissions: tokio::task::JoinSet<ChetSubmission>,
    waiting_chet_submissions: VecDeque<BoxFuture<'static, ChetSubmission>>,
    early_replies: VecDeque<cccc_contracts::Event>,
    shown_replies: HashSet<String>,
}

struct Proposal {
    id: String,
    turn_id: String,
    chet_epoch: u64,
    context: VoiceHandoffContext,
    until: Instant,
}

struct Switch {
    id: String,
    target: SelectedVoiceTarget,
    command: Value,
    phase: SwitchPhase,
}

#[derive(Clone, Copy)]
enum SwitchPhase {
    Waiting(Instant),
    Sent {
        send_by: Instant,
        confirm_by: Instant,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum SwitchPoll {
    Keep,
    Dispatch(Instant),
    RejectBusy,
    EndUnconfirmed,
}

impl SwitchPhase {
    fn poll(self, now: Instant, may_dispatch: impl FnOnce() -> bool) -> SwitchPoll {
        match self {
            Self::Waiting(send_by) if now >= send_by => SwitchPoll::RejectBusy,
            Self::Waiting(send_by) if may_dispatch() => SwitchPoll::Dispatch(send_by),
            Self::Sent { confirm_by, .. } if now >= confirm_by => SwitchPoll::EndUnconfirmed,
            _ => SwitchPoll::Keep,
        }
    }

    fn dispatched(send_by: Instant, sent_at: Instant) -> Self {
        Self::Sent {
            send_by,
            confirm_by: sent_at + WAIT_TO_CONFIRM,
        }
    }

    fn confirmation_deadline(self, now: Instant) -> Option<Instant> {
        match self {
            Self::Sent { confirm_by, .. } if now < confirm_by => Some(confirm_by),
            _ => None,
        }
    }

    fn note_unsent(&mut self, now: Instant, pending: Option<u64>) -> bool {
        let Self::Sent {
            send_by,
            confirm_by,
        } = *self
        else {
            return false;
        };
        if now >= confirm_by {
            return false;
        }
        // The browser proved this dispatch never reached the provider. A context backlog can
        // drain within the original wait. With nothing to wait for, the next poll rejects it.
        *self = Self::Waiting(if pending.is_some_and(|count| count > 0) {
            send_by
        } else {
            now
        });
        true
    }
}

pub(super) struct ChetSubmission {
    previous: Option<String>,
    request: ProviderDelegation,
    result: Result<(uuid::Uuid, bool), RealtimeChetSubmitError>,
}

struct ChetTask {
    input: uuid::Uuid,
    asked: String,
}

impl Realtime {
    pub(super) fn new(target: &VoiceTargetView) -> Self {
        Self {
            turns: TurnBinding::new(),
            chet_revisions: if matches!(target.identity, VoiceTarget::Chet {}) {
                HashSet::from([1])
            } else {
                HashSet::new()
            },
            shown_crossings: HashSet::new(),
            seen_delegations: HashSet::new(),
            delegated_turns: HashSet::new(),
            proposals: VecDeque::new(),
            switching: None,
            ready: false,
            report_window: None,
            context_end: 0,
            context_pending: 0,
            next_report_scan: Instant::now(),
            history_cursor: 0,
            chet_tasks: Vec::new(),
            chet_submissions: tokio::task::JoinSet::new(),
            waiting_chet_submissions: VecDeque::new(),
            early_replies: VecDeque::new(),
            shown_replies: HashSet::new(),
        }
    }

    pub(super) fn can_report(&self) -> bool {
        self.report_window.is_some() && self.switching.is_none() && self.turns.quiet()
    }

    pub(super) fn report_window(&self) -> Option<Arc<voice_notifications::DirectReportWindow>> {
        self.report_window.clone()
    }

    pub(super) fn can_save_transcript(
        &self,
        id: &str,
        role: &TranscriptRole,
        text: &str,
        complete: bool,
    ) -> bool {
        if !self.ready || self.switch_sent() {
            return false;
        }
        let role = match role {
            TranscriptRole::User => {
                // A history frame can inherit a turn ID in the browser. The
                // user text must also match that provider turn's own final.
                let final_text = self.turns.user_final_text(id).and_then(FinalText::text);
                if !complete || final_text.map(str::trim) != Some(text) {
                    return false;
                }
                "user"
            }
            TranscriptRole::Assistant => "assistant",
        };
        matches!(self.turns.origin(id, role), TurnOrigin::Revision(revision)
            if self.chet_revisions.contains(&revision))
    }

    pub(super) async fn browser(
        &mut self,
        conn: &mut Connection<'_>,
        message: &Value,
    ) -> SocketResult {
        match message["type"].as_str() {
            Some("media_ready") if !self.ready => {
                let target = conn.target().0;
                self.ready = true;
                self.history_cursor = Store::new(conn.state.home.root())
                    .page(None, 1)
                    .map_or(0, |page| page.head);
                match with_report_lease(&conn.state.home, conn.session.call(), |home, _| {
                    voice_notifications::begin_direct_reports(home)
                })
                .await?
                {
                    Ok(window) => self.report_window = Some(Arc::new(window)),
                    Err(_) => {
                        tracing::warn!("Could not capture Voice notification boundaries");
                        conn.session.pause_notifications();
                    }
                }
                match targets::by_id(conn.state, &target.view.identity).await {
                    Ok(current) if current == target => {
                        conn.enable_notifications(&target.view.identity, None)
                            .await?;
                    }
                    _ => {
                        conn.send(json!({"type":"error","code":"target_unavailable"}))
                            .await?;
                    }
                }
            }
            Some("provider_turn") => self.turns.observe(message),
            Some("provider_receipt") => self.context_receipt(conn, message).await?,
            Some("switch_target") => {
                let Some(id) = valid_identifier(&message["request_id"]).map(str::to_owned) else {
                    return Ok(());
                };
                let target = serde_json::from_value::<VoiceTarget>(message["target"].clone());
                match target {
                    Ok(target) => match targets::by_id(conn.state, &target).await {
                        Ok(target) => self.switch(conn, id, target).await?,
                        Err(problem) => conn.reject_switch(&id, problem.reason).await?,
                    },
                    Err(_) => conn.reject_switch(&id, "target_unknown").await?,
                }
            }
            Some("provider_event") => self.receive(conn, message).await?,
            _ => {}
        }
        self.poll(conn).await
    }

    pub(super) async fn poll(&mut self, conn: &mut Connection<'_>) -> SocketResult {
        self.poll_switch(conn).await?;
        if self.ready {
            self.admit_ready(conn).await?;
        }
        for revision in self.turns.crossings() {
            if self.shown_crossings.insert(revision) {
                conn.send(json!({
                    "type":"switch_notice","reason":"turn_spans_switch","target_revision":revision,
                }))
                .await?;
            }
        }
        Ok(())
    }

    pub(super) async fn scan_reports(&mut self, conn: &mut Connection<'_>) -> SocketResult {
        if !self.ready || Instant::now() < self.next_report_scan {
            return Ok(());
        }
        self.next_report_scan = Instant::now() + Duration::from_secs(1);
        let Some(window) = self.report_window() else {
            return self.chet_replies(conn).await;
        };
        if *conn.session.notification_status().borrow() {
            return self.chet_replies(conn).await;
        }
        let chet_admitted = self.chet_submissions.is_empty();
        let scanned = with_report_lease(
            &conn.state.home,
            conn.session.call(),
            move |home, generation| {
                voice_notifications::collect_direct_reports(
                    home,
                    &window,
                    chet_admitted.then_some(generation),
                )
            },
        )
        .await?;
        match scanned {
            Ok(Some(revision)) => {
                conn.send(json!({"type":"preferences_changed","revision":revision}))
                    .await?;
            }
            Ok(None) => {}
            Err(_) => {
                tracing::warn!("Could not collect Voice notification sources");
                conn.session.pause_notifications();
            }
        }
        self.chet_replies(conn).await
    }

    pub(super) async fn observe_reply(
        &mut self,
        conn: &mut Connection<'_>,
        event: cccc_contracts::Event,
    ) -> SocketResult {
        if let Some(reply) = conn.relay.observed_reply(&conn.state.home, &event) {
            if self.shown_replies.insert(event.id) {
                conn.send(reply).await?;
            }
        } else if conn.relay.awaiting_record(&event) {
            // A local actor may answer before the daemon RPC delivers the receipt.
            if self.early_replies.len() == 32 {
                self.early_replies.pop_front();
            }
            self.early_replies.push_back(event);
        }
        Ok(())
    }

    pub(super) async fn flush_replies(&mut self, conn: &mut Connection<'_>) -> SocketResult {
        let early = std::mem::take(&mut self.early_replies);
        for event in early {
            self.observe_reply(conn, event).await?;
        }
        Ok(())
    }

    async fn chet_replies(&mut self, conn: &mut Connection<'_>) -> SocketResult {
        // A Runtime can finish before its admission reaches this socket. Leave
        // those history records unread until their request IDs are known here.
        if self.chet_tasks.is_empty() || !self.chet_submissions.is_empty() {
            return Ok(());
        }
        let history = Store::new(conn.state.home.root());
        let Ok(page) = history.after(self.history_cursor, 100) else {
            return Ok(());
        };
        self.history_cursor = page.next;
        for record in &page.records {
            if let Some(reply) = self.chet_reply(record) {
                conn.send(reply).await?;
            }
        }
        Ok(())
    }

    fn chet_reply(&mut self, record: &Record) -> Option<Value> {
        let report = voice_notifications::chet_history_report(record)?;
        let mut topic = None;
        self.chet_tasks.retain(|task| {
            if report.input_ids.contains(&task.input) {
                topic = Some(task.asked.clone());
                false
            } else {
                true
            }
        });
        let topic = topic?;
        if !self.shown_replies.insert(report.key) {
            return None;
        }
        let mut reply = json!({
            "type":"reply_received", "reply_id":report.id, "source":VoiceTargetView::chet(), "topic":topic,
        });
        if let Some(status) = report.terminal {
            reply["chet_status"] = json!(status);
        }
        Some(reply)
    }

    async fn receive(&mut self, conn: &mut Connection<'_>, message: &Value) -> SocketResult {
        let event = &message["event"];
        if event["type"] != "delegation.created" {
            return Ok(());
        }
        let item = &event["item"];
        if item.is_object() && (item["type"] != "delegation" || item["target"] != "client") {
            return Ok(());
        }
        let Some(id) = valid_identifier(&item["id"]) else {
            delegation_diagnostics::invalid_envelope(conn.session.call().generation(), event);
            return conn.reject_action("relay_invalid_action", None).await;
        };
        if self.seen_delegations.contains(id) {
            return Ok(());
        }
        if self.seen_delegations.len() >= MAX_DELEGATIONS {
            return conn.reject_action("relay_busy", None).await;
        }
        self.seen_delegations.insert(id.to_owned());
        let Some(turn_id) = valid_identifier(&item["user_bidi_turn_id"]) else {
            return conn.reject_action("turn_origin_unconfirmed", None).await;
        };
        if self.delegated_turns.contains(turn_id) {
            return Ok(());
        }
        if !self.ready || self.proposals.len() >= MAX_PENDING {
            return conn.reject_action("relay_busy", None).await;
        }
        let context = if conn
            .session
            .realtime()
            .is_some_and(|binding| binding.allows_private_context())
            && let Some(context) = message.get("context")
        {
            match serde_json::from_value(context.clone()) {
                Ok(context) => context,
                Err(_) => {
                    delegation_diagnostics::invalid_content(
                        conn.session.call().generation(),
                        "private_context",
                        "invalid",
                        None,
                    );
                    return conn.reject_action("relay_invalid_action", None).await;
                }
            }
        } else {
            VoiceHandoffContext::default()
        };
        self.delegated_turns.insert(turn_id.to_owned());
        self.proposals.push_back(Proposal {
            id: id.to_owned(),
            turn_id: turn_id.to_owned(),
            // This proposal may wait for the user's final transcript before it
            // reaches the submission FIFO. It belongs to the Chet it arrived for.
            chet_epoch: conn.state.codex_voice.chet_epoch(),
            context,
            until: Instant::now() + WAIT_FOR_TURN,
        });
        Ok(())
    }

    async fn admit_ready(&mut self, conn: &mut Connection<'_>) -> SocketResult {
        let switch_sent = self.switch_sent();
        for _ in 0..self.proposals.len() {
            let proposal = self.proposals.pop_front().expect("queued proposal");
            let now = Instant::now();
            let finished_at = self.turns.user_finished_at(&proposal.turn_id);
            if now >= proposal.until
                && (switch_sent || finished_at.is_none_or(|finished| finished > proposal.until))
            {
                conn.reject_action("turn_origin_unconfirmed", None).await?;
                continue;
            }
            if switch_sent {
                self.proposals.push_back(proposal);
                continue;
            }
            let origin = self.turns.origin(&proposal.turn_id, "user");
            let (current, revision) = conn.target();
            match origin {
                TurnOrigin::Pending => self.proposals.push_back(proposal),
                TurnOrigin::Unknown => {
                    conn.reject_action("turn_origin_unconfirmed", None).await?;
                }
                TurnOrigin::Crossing(crossed) => {
                    conn.reject_action("turn_spans_switch", Some(crossed))
                        .await?;
                }
                TurnOrigin::Revision(origin_revision) if origin_revision != revision => {
                    conn.reject_action("previous_target_superseded", None)
                        .await?;
                }
                TurnOrigin::Revision(_) => {
                    let final_text = self.turns.user_final_text(&proposal.turn_id);
                    let Some(text) = final_text.and_then(FinalText::text).and_then(checked_text)
                    else {
                        let (evidence, bytes) =
                            final_text.map_or(("missing", None), FinalText::rejection);
                        delegation_diagnostics::invalid_content(
                            conn.session.call().generation(),
                            "turn_transcript",
                            evidence,
                            bytes,
                        );
                        conn.reject_action("turn_text_unavailable", None).await?;
                        continue;
                    };
                    if self.turns.uncertain_continuation(&proposal.turn_id) {
                        delegation_diagnostics::invalid_content(
                            conn.session.call().generation(),
                            "turn_transcript",
                            "uncertain_continuation",
                            None,
                        );
                        conn.reject_action("turn_text_unavailable", None).await?;
                        continue;
                    }
                    if finished_at.is_some_and(|finished| waiting_for_continuation(finished, now)) {
                        self.proposals.push_back(proposal);
                        continue;
                    }
                    self.turns.prepare_handoff(&proposal.turn_id);
                    self.submit(conn, current, revision, proposal, text).await?;
                }
            }
        }
        Ok(())
    }

    async fn submit(
        &mut self,
        conn: &mut Connection<'_>,
        current: SelectedVoiceTarget,
        revision: u64,
        proposal: Proposal,
        text: String,
    ) -> SocketResult {
        let VoiceTarget::Member { group_id, actor_id } = current.view.identity else {
            return self.submit_chet(conn, revision, proposal, text).await;
        };
        let (Some(binding), Some(group_title)) = (current.member, current.view.group_title) else {
            return conn.reject_action("target_unavailable", None).await;
        };
        let member = VoiceRelayMember {
            id: actor_id,
            name: current.view.name,
            generation: binding.member_generation,
        };
        let group = VoiceRelayGroup {
            group_id,
            group_title,
            group_generation: binding.group_generation,
            scope_key: binding.scope_key,
            members: vec![member.clone()],
        };
        let target = VoiceRelayTarget { member, text };
        let outcome = Invocation::new(conn.state, conn.session.call(), group, revision)
            .and_then(|invocation| conn.relay.record(invocation, proposal.id, target));
        match outcome {
            Ok(()) => Ok(()),
            Err(reason) => conn.reject_action(reason, None).await,
        }
    }

    async fn submit_chet(
        &mut self,
        conn: &mut Connection<'_>,
        revision: u64,
        proposal: Proposal,
        text: String,
    ) -> SocketResult {
        if self.chet_submissions.len() + self.waiting_chet_submissions.len() >= MAX_PENDING {
            return conn.reject_action("relay_busy", None).await;
        }
        let request = ProviderDelegation {
            id: proposal.id,
            text,
        };
        let context = proposal.context;
        let session = Arc::clone(conn.session);
        let state = conn.state.clone();
        let chet_epoch = proposal.chet_epoch;
        self.waiting_chet_submissions
            .push_back(Box::pin(async move {
                let previous = session.info().analyst_generation;
                let result = state
                    .codex_voice
                    .submit_realtime_chet(
                        &state.home,
                        &session,
                        revision,
                        chet_epoch,
                        &request,
                        &context,
                    )
                    .await;
                ChetSubmission {
                    previous,
                    request,
                    result,
                }
            }));
        self.start_next_chet();
        Ok(())
    }

    fn start_next_chet(&mut self) {
        if self.chet_submissions.is_empty()
            && let Some(next) = self.waiting_chet_submissions.pop_front()
        {
            self.chet_submissions.spawn(next);
        }
    }

    pub(super) async fn next_chet(&mut self) -> Result<ChetSubmission, tokio::task::JoinError> {
        if self.chet_submissions.is_empty() {
            return std::future::pending().await;
        }
        self.chet_submissions
            .join_next()
            .await
            .expect("pending Chet submission")
    }

    pub(super) async fn settle_chet(
        &mut self,
        conn: &mut Connection<'_>,
        finished: Result<ChetSubmission, tokio::task::JoinError>,
    ) -> SocketResult {
        self.start_next_chet();
        let Ok(finished) = finished else {
            tracing::warn!("Voice Chet admission worker ended without a result");
            let outcome = json!({"state":"unconfirmed","reason":"relay_result_unknown"});
            conn.send(
                json!({"type":"relay_outcome","recipients":[],"reason":"relay_result_unknown"}),
            )
            .await?;
            return conn
                .speak(format!("CCCC submission outcome\n{outcome}"))
                .await;
        };
        let ChetSubmission {
            previous,
            request,
            result: admission,
        } = finished;
        let current = conn.session.info();
        if current.analyst_generation != previous {
            let mut update =
                json!({"type":"call_updated","call":super::payload::info_value(current)});
            if let Some(analyst) = conn.session.analyst() {
                update["analyst"] = super::payload::analyst_info_value(analyst.info());
            }
            conn.send(update).await?;
        }
        let mut task = |input| {
            self.chet_tasks.push(ChetTask {
                input,
                asked: request.text.chars().take(160).collect(),
            });
        };
        let (status, reason) = match admission {
            Ok((input, accepted)) => {
                task(input);
                if accepted {
                    ("accepted", None)
                } else {
                    ("unconfirmed", Some("relay_result_unknown"))
                }
            }
            Err(RealtimeChetSubmitError::NotStarted { reason, error }) => {
                if reason == "relay_invalid_action" {
                    delegation_diagnostics::invalid_content(
                        conn.session.call().generation(),
                        "chet_admission",
                        "invalid",
                        Some(request.text.len()),
                    );
                } else if reason != "chet_stopped" {
                    tracing::warn!(
                        reason,
                        cause_count = error.chain().count(),
                        "Chet could not start a realtime Voice submission"
                    );
                }
                ("rejected", Some(reason))
            }
            Err(RealtimeChetSubmitError::Unconfirmed { input_id, error }) => {
                tracing::warn!(
                    cause_count = error.chain().count(),
                    "Could not confirm Chet admission"
                );
                task(input_id);
                ("unconfirmed", Some("relay_result_unknown"))
            }
        };
        let outcome = json!({"recipients":[{
            "name":"Chet","state":status,"asked":request.text,"reason":reason,
        }]});
        conn.send(
            json!({"type":"relay_outcome","recipients":outcome["recipients"],"reason":reason}),
        )
        .await?;
        conn.speak(format!("CCCC submission outcome\n{outcome}"))
            .await
    }

    fn switch_sent(&self) -> bool {
        self.switching
            .as_ref()
            .is_some_and(|change| matches!(change.phase, SwitchPhase::Sent { .. }))
    }

    async fn switch(
        &mut self,
        conn: &mut Connection<'_>,
        id: String,
        target: SelectedVoiceTarget,
    ) -> SocketResult {
        if !self.ready || self.switching.is_some() {
            return conn.reject_switch(&id, "target_switch_busy").await;
        }
        let current = conn.target().0;
        if current == target {
            return conn.confirmed(&id).await;
        }
        let cue = format!("CCCC current target\n{}", target_label(&target.view));
        let mut frames = realtime_notice_commands(&cue);
        if frames.len() != 1 {
            return conn.reject_switch(&id, "target_unavailable").await;
        }
        let command = frames.pop().expect("one target context frame");
        conn.send(json!({"type":"target_switching","request_id":id,"target":target.view}))
            .await?;
        self.switching = Some(Switch {
            id,
            target,
            command,
            phase: SwitchPhase::Waiting(Instant::now() + WAIT_TO_SEND),
        });
        Ok(())
    }

    async fn poll_switch(&mut self, conn: &mut Connection<'_>) -> SocketResult {
        let Some(change) = self.switching.as_mut() else {
            return Ok(());
        };
        match change.phase.poll(Instant::now(), || {
            self.context_pending == 0 && self.turns.quiet()
        }) {
            SwitchPoll::RejectBusy => {
                let change = self.switching.take().expect("waiting switch");
                conn.reject_switch(&change.id, "target_switch_busy").await
            }
            SwitchPoll::Dispatch(send_by) => {
                conn.send(json!({
                    "type":"provider_command","switch_request_id":change.id,"message":change.command,
                })).await?;
                change.phase = SwitchPhase::dispatched(send_by, Instant::now());
                Ok(())
            }
            SwitchPoll::EndUnconfirmed => conn.unconfirmed().await,
            SwitchPoll::Keep => Ok(()),
        }
    }

    async fn context_receipt(
        &mut self,
        conn: &mut Connection<'_>,
        message: &Value,
    ) -> SocketResult {
        let pending = message["pending"].as_u64();
        if let Some(count) = pending {
            self.context_pending = count;
        }
        if !self.ready {
            return Ok(());
        }
        if let Some(change) = self.switching.as_mut()
            && message["switch_not_sent"].as_str() == Some(&change.id)
            && change.phase.note_unsent(Instant::now(), pending)
        {
            return Ok(());
        }
        let ack = &message["context_ack"];
        if ack["type"] != "session.context.appended" {
            return Ok(());
        }
        let (Some(start), Some(end)) = (ack["start_ms"].as_u64(), ack["end_ms"].as_u64()) else {
            return Ok(());
        };
        if start > end || end > MAX_SAFE_INTEGER {
            return Ok(());
        }
        let Some(until) = self
            .switching
            .as_ref()
            .filter(|change| ack["switch_request_id"].as_str() == Some(&change.id))
            .and_then(|change| change.phase.confirmation_deadline(Instant::now()))
        else {
            self.context_end = self.context_end.max(end);
            return Ok(());
        };
        if start < self.context_end {
            return Ok(());
        }
        let (previous, revision) = conn.target();
        let Some(next) = revision
            .checked_add(1)
            .filter(|revision| *revision <= MAX_SAFE_INTEGER)
        else {
            return conn.unconfirmed().await;
        };
        if !self.turns.confirm_switch(next, start, end) {
            return Ok(());
        }
        let change = self.switching.take().expect("matched switch");
        let live = tokio::time::timeout(
            until.saturating_duration_since(Instant::now()),
            targets::by_id(conn.state, &change.target.view.identity),
        )
        .await;
        if !matches!(live.as_ref(), Ok(Ok(target)) if target == &change.target)
            || conn.advance_revision(revision, next, until).await.is_err()
        {
            return conn.unconfirmed().await;
        }
        self.context_end = end;
        if matches!(change.target.view.identity, VoiceTarget::Chet {}) {
            self.chet_revisions.insert(next);
        }
        conn.session
            .realtime()
            .expect("formal Voice session")
            .confirm(change.target.clone(), next);
        if notification_source(&previous.view.identity)
            != notification_source(&change.target.view.identity)
        {
            conn.enable_notifications(&change.target.view.identity, Some(until))
                .await?;
        }
        if Instant::now() >= until {
            return conn.unconfirmed().await;
        }
        conn.confirmed(&change.id).await?;
        conn.speak(format!(
            "CCCC target changed\n{}",
            target_label(&change.target.view)
        ))
        .await
    }
}

pub(super) struct Connection<'a> {
    pub socket: &'a mut WebSocket,
    pub state: &'a AppState,
    pub session: &'a Arc<ActiveSession>,
    pub relay: &'a mut RelayWork,
    pub principal: &'a crate::auth::Principal,
}

impl Connection<'_> {
    fn target(&self) -> (SelectedVoiceTarget, u64) {
        self.session
            .realtime()
            .expect("formal Voice session")
            .current()
    }

    async fn send(&mut self, value: Value) -> SocketResult {
        if !self.session.info().connected
            || !self
                .principal
                .current_admin(&self.state.home)
                .unwrap_or(false)
        {
            return Err("authorization_lost");
        }
        if send_json(self.socket, value).await {
            Ok(())
        } else {
            Err("browser_write_failed")
        }
    }

    async fn speak(&mut self, text: String) -> SocketResult {
        for command in realtime_notice_commands(&text) {
            self.send(json!({"type":"provider_command","message":command}))
                .await?;
        }
        Ok(())
    }

    async fn reject_action(&mut self, reason: &'static str, revision: Option<u64>) -> SocketResult {
        let mut browser = json!({"type":"relay_outcome","reason":reason,"recipients":[]});
        if let Some(revision) = revision {
            browser["target_revision"] = json!(revision);
        }
        self.send(browser).await?;
        self.speak(format!(
            "CCCC submission outcome\n{}",
            json!({"state":"rejected","reason":reason})
        ))
        .await
    }

    async fn reject_switch(&mut self, id: &str, reason: &'static str) -> SocketResult {
        self.send(json!({"type":"target_rejected","request_id":id,"reason":reason}))
            .await?;
        self.speak(format!(
            "CCCC target switch rejected\n{}",
            json!({"reason":reason})
        ))
        .await
    }

    async fn unconfirmed(&mut self) -> SocketResult {
        let _ = send_error(
            self.socket,
            "target_switch_unconfirmed",
            "The switch could not be confirmed. Start a new Voice call.",
        )
        .await;
        Err("target_switch_unconfirmed")
    }

    async fn confirmed(&mut self, id: &str) -> SocketResult {
        self.send(json!({
            "type":"target_changed","call":super::payload::info_value(self.session.info()),"request_id":id,
        })).await
    }

    async fn advance_revision(
        &mut self,
        previous: u64,
        next: u64,
        until: Instant,
    ) -> anyhow::Result<()> {
        let binding = self.session.realtime().expect("formal Voice session");
        // The switch and Chet submission share this final, in-call admission barrier.
        // Waiting for a cold Chet launch does not hold it.
        let _admission = tokio::time::timeout(
            until.saturating_duration_since(Instant::now()),
            binding.admission.lock(),
        )
        .await?;
        if Instant::now() >= until {
            anyhow::bail!("Voice switch confirmation expired");
        }
        let call = self.session.call();
        let lease = call.relay_lease_id()?;
        let owner = format!("codex-voice:{}", call.generation());
        let home = self.state.home.clone();
        let operation = tokio::task::spawn_blocking(move || {
            voice_recording_lease::advance_voice_target(
                &home, &owner, &lease, previous, next, until,
            )
        });
        tokio::time::timeout_at(until.into(), operation).await???;
        Ok(())
    }

    async fn enable_notifications(
        &mut self,
        target: &VoiceTarget,
        deadline: Option<Instant>,
    ) -> SocketResult {
        let call = self.session.call();
        let Ok(lease) = call.relay_lease_id() else {
            return Err("recording_lease_lost");
        };
        let owner = format!("codex-voice:{}", call.generation());
        let home = self.state.home.clone();
        let target = target.clone();
        let operation = tokio::task::spawn_blocking(move || {
            voice_recording_lease::with_realtime_voice_lease(&home, &owner, &lease, |_, _| {
                voice_notifications::enable_target(&home, &target, deadline)
            })
        });
        let result = match deadline {
            Some(until) => match tokio::time::timeout_at(until.into(), operation).await {
                Ok(result) => result,
                Err(_) => return self.unconfirmed().await,
            },
            None => operation.await,
        };
        match result {
            Ok(Ok(Ok(Some(revision)))) => {
                self.send(json!({"type":"preferences_changed","revision":revision}))
                    .await
            }
            Ok(Ok(Ok(None))) => Ok(()),
            Ok(Err(_)) => Err("recording_lease_lost"),
            _ => {
                tracing::warn!("Could not enable notifications for the confirmed Voice target");
                self.send(json!({"type":"error","code":"voice_preferences_update_failed"}))
                    .await
            }
        }
    }
}

/// Serialize state writes with Stop and lease replacement without holding the
/// lease while the browser accepts an output.
pub(super) async fn with_report_lease<T: Send + 'static>(
    home: &HomeLayout,
    call: &Arc<CodexVoiceCall>,
    operation: impl FnOnce(&HomeLayout, &str) -> std::io::Result<T> + Send + 'static,
) -> Result<std::io::Result<T>, &'static str> {
    let home = home.clone();
    let call = Arc::clone(call);
    match tokio::task::spawn_blocking(move || {
        let lease = call.relay_lease_id().map_err(|_| "recording_lease_lost")?;
        let generation = call.generation();
        voice_recording_lease::with_realtime_voice_lease(
            &home,
            &format!("codex-voice:{generation}"),
            &lease,
            |_, _| operation(&home, generation),
        )
        .map_err(|_| "recording_lease_lost")
    })
    .await
    {
        Ok(result) => result,
        Err(error) => Ok(Err(std::io::Error::other(error))),
    }
}

fn notification_source(target: &VoiceTarget) -> Option<&str> {
    match target {
        VoiceTarget::Chet {} => None,
        VoiceTarget::Member { group_id, .. } => Some(group_id),
    }
}

fn valid_identifier(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 256 && id.trim() == *id)
}

#[cfg(test)]
mod report_tests {
    use super::*;
    use cccc_contracts::codex_voice::relay::VoiceRelayPrincipal;

    #[tokio::test]
    async fn delayed_report_scan_cannot_write_after_lease_replacement() {
        let directory = tempfile::tempdir().expect("fixture home");
        let home = HomeLayout::from_path(directory.path()).expect("home");
        home.initialize().expect("home layout");
        let old = Arc::new(
            CodexVoiceCall::start_realtime(&home, None, &VoiceRelayPrincipal::Local)
                .await
                .expect("first call"),
        );
        let old_window = with_report_lease(&home, &old, |home, _| {
            voice_notifications::begin_direct_reports(home)
        })
        .await
        .expect("old lease")
        .expect("old window");
        // Revoke the exact lease without clearing the old worker's cached identity.
        assert!(
            voice_recording_lease::release(
                &home,
                "",
                &format!("codex-voice:{}", old.generation()),
                &old.relay_lease_id().expect("old lease ID"),
            )
            .expect("release first call")
        );
        let replacement = Arc::new(
            CodexVoiceCall::start_realtime(&home, None, &VoiceRelayPrincipal::Local)
                .await
                .expect("replacement call"),
        );
        let new_window = with_report_lease(&home, &replacement, |home, _| {
            voice_notifications::begin_direct_reports(home)
        })
        .await
        .expect("new lease")
        .expect("new window");

        let late_scan = with_report_lease(&home, &old, move |home, generation| {
            voice_notifications::collect_direct_reports(home, &old_window, Some(generation))
        })
        .await;
        assert!(matches!(late_scan, Err("recording_lease_lost")));
        with_report_lease(&home, &replacement, move |home, generation| {
            voice_notifications::collect_direct_reports(home, &new_window, Some(generation))
        })
        .await
        .expect("replacement still owns the lease")
        .expect("live scan");
    }
}

#[cfg(test)]
mod transcript_tests {
    use super::*;

    #[test]
    fn formal_chet_history_requires_the_user_turns_own_final_text() {
        let mut voice = Realtime::new(&VoiceTargetView::chet());
        voice.ready = true;
        voice.turns.observe(&json!({
            "type":"provider_turn", "event":"turn.done",
            "turn":{"id":"chet-blank","role":"user","start_ms":20,"end_ms":100},
        }));
        assert_eq!(
            voice.turns.origin("chet-blank", "user"),
            TurnOrigin::Revision(1)
        );
        assert!(!voice.can_save_transcript(
            "chet-blank",
            &TranscriptRole::User,
            "member words",
            true
        ));

        voice.turns.observe(&json!({
            "type":"provider_turn", "event":"turn.done",
            "turn":{"id":"chet-full","role":"user","start_ms":110,"end_ms":150,
                    "transcript":"  the Chet request  "},
        }));
        assert!(voice.can_save_transcript(
            "chet-full",
            &TranscriptRole::User,
            "the Chet request",
            true
        ));
        assert!(!voice.can_save_transcript(
            "chet-full",
            &TranscriptRole::User,
            "member words",
            true
        ));
        assert!(!voice.can_save_transcript(
            "chet-full",
            &TranscriptRole::User,
            "the Chet request",
            false
        ));
    }
}

#[cfg(test)]
mod continuation_tests {
    use super::*;

    #[test]
    fn observation_allows_transport_skew_beyond_the_audio_gap() {
        let finished_at = Instant::now();
        assert!(waiting_for_continuation(
            finished_at,
            finished_at + Duration::from_millis(1999)
        ));
        assert!(!waiting_for_continuation(
            finished_at,
            finished_at + Duration::from_millis(2000)
        ));
    }
}

#[cfg(test)]
mod switch_tests {
    use super::{SwitchPhase, SwitchPoll, WAIT_TO_CONFIRM, WAIT_TO_SEND};
    use std::time::{Duration, Instant};

    #[test]
    fn unsent_switch_waits_for_context_and_dispatches_at_the_next_quiet_point() {
        let started = Instant::now();
        let send_by = started + WAIT_TO_SEND;
        let mut phase = SwitchPhase::dispatched(send_by, started);
        let unsent_at = started + Duration::from_millis(100);
        assert!(phase.note_unsent(unsent_at, Some(1)));
        assert!(phase.confirmation_deadline(unsent_at).is_none());
        assert_eq!(phase.poll(unsent_at, || false), SwitchPoll::Keep);

        let drained_at = started + Duration::from_secs(1);
        assert_eq!(phase.poll(drained_at, || false), SwitchPoll::Keep);
        let SwitchPoll::Dispatch(original_deadline) = phase.poll(drained_at, || true) else {
            panic!("quiet and acknowledged context should dispatch again");
        };
        assert_eq!(original_deadline, send_by);
        phase = SwitchPhase::dispatched(original_deadline, drained_at);
        assert_eq!(
            phase.confirmation_deadline(drained_at),
            Some(drained_at + WAIT_TO_CONFIRM)
        );
    }

    #[test]
    fn unsent_switch_without_a_reported_backlog_rejects_immediately() {
        let started = Instant::now();
        let unsent_at = started + Duration::from_millis(100);
        for pending in [Some(0), None] {
            let mut phase = SwitchPhase::dispatched(started + WAIT_TO_SEND, started);
            assert!(phase.note_unsent(unsent_at, pending));
            assert_eq!(phase.poll(unsent_at, || true), SwitchPoll::RejectBusy);
        }
    }

    #[test]
    fn repeated_unsent_dispatches_cannot_extend_the_original_wait() {
        let started = Instant::now();
        let send_by = started + WAIT_TO_SEND;
        let mut phase = SwitchPhase::Waiting(send_by);
        for seconds in [0, 3, 7] {
            let now = started + Duration::from_secs(seconds);
            let SwitchPoll::Dispatch(deadline) = phase.poll(now, || true) else {
                panic!("the original dispatch window is still open");
            };
            assert_eq!(deadline, send_by);
            phase = SwitchPhase::dispatched(deadline, now);
            assert!(phase.note_unsent(now + Duration::from_millis(100), Some(1)));
        }
        assert_eq!(phase.poll(send_by, || false), SwitchPoll::RejectBusy);
        assert_eq!(phase.poll(send_by, || true), SwitchPoll::RejectBusy);
    }

    #[test]
    fn late_unsent_receipt_cannot_revive_an_unconfirmed_dispatch() {
        let started = Instant::now();
        let retry_at = started + Duration::from_secs(7);
        let confirm_by = retry_at + WAIT_TO_CONFIRM;
        let mut phase = SwitchPhase::dispatched(started + WAIT_TO_SEND, retry_at);
        let just_before = confirm_by - Duration::from_millis(1);
        assert_eq!(phase.poll(just_before, || true), SwitchPoll::Keep);
        assert_eq!(phase.confirmation_deadline(just_before), Some(confirm_by));
        assert!(!phase.note_unsent(confirm_by, Some(1)));
        assert_eq!(phase.poll(confirm_by, || true), SwitchPoll::EndUnconfirmed);
        assert!(phase.confirmation_deadline(confirm_by).is_none());
    }
}
