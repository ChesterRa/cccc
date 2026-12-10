use super::targets::{self, ResolveProblem};
use super::turn_binding::{TurnBinding, TurnOrigin};
use super::voice_relay::{Invocation, RelayWork, checked_text};
use super::voice_socket::{send_error, send_json};
use crate::AppState;
use crate::codex_voice::{
    ActiveSession, RealtimeChetSubmitError, SelectedVoiceTarget, realtime::target_label,
};
use axum::extract::ws::WebSocket;
use cccc_contracts::codex_voice::VoiceHandoffContext;
use cccc_contracts::codex_voice::relay::{
    MAX_RECIPIENTS, VoiceRelayAction, VoiceRelayMessage, VoiceRelayReceipt, VoiceRelayState,
    VoiceRelayTarget, VoiceTarget, VoiceTargetView,
};
use cccc_core::chet_history::{Record, Store, TranscriptRole};
use cccc_core::{voice_notifications, voice_recording_lease};
use cccc_daemon::experimental_codex_voice::{
    ProviderDelegation, parse_provider_delegation, realtime_notice_commands,
};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WAIT_TO_SEND: Duration = Duration::from_secs(8);
const WAIT_TO_CONFIRM: Duration = Duration::from_secs(5);
const WAIT_FOR_TURN: Duration = Duration::from_secs(5);
const MAX_PENDING: usize = 8;
const MAX_ACTIONS: usize = 4096;
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

type SocketResult = Result<(), &'static str>;

pub(super) struct Realtime {
    turns: TurnBinding,
    chet_revisions: HashSet<u64>,
    shown_crossings: HashSet<u64>,
    seen_actions: HashSet<String>,
    admitted_turns: HashSet<String>,
    proposals: VecDeque<Proposal>,
    switching: Option<Switch>,
    ready: bool,
    has_group_context: bool,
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
    action: VoiceRelayAction,
    context: VoiceHandoffContext,
    until: Instant,
}

struct Switch {
    id: String,
    target: SelectedVoiceTarget,
    command: Value,
    phase: SwitchPhase,
    task: Option<Submission>,
}

enum SwitchPhase {
    Waiting(Instant),
    Sent(Instant),
}

struct Submission {
    id: String,
    messages: Vec<VoiceRelayMessage>,
    context: VoiceHandoffContext,
}

pub(super) struct ChetSubmission {
    previous: Option<String>,
    request: ProviderDelegation,
    corrects: Option<usize>,
    result: Result<(uuid::Uuid, bool), RealtimeChetSubmitError>,
}

struct ChetTask {
    input: uuid::Uuid,
    id: String,
    asked: String,
    correction: bool,
    reply: Option<(uuid::Uuid, String)>,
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
            seen_actions: HashSet::new(),
            admitted_turns: HashSet::new(),
            proposals: VecDeque::new(),
            switching: None,
            ready: false,
            has_group_context: matches!(&target.identity, VoiceTarget::Member { .. }),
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
        self.ready && self.switching.is_none() && self.turns.quiet()
    }

    pub(super) fn notification_submitted(&mut self, id: &str) {
        self.has_group_context |= id.starts_with("group-message:");
    }

    pub(super) fn can_save_transcript(&self, id: &str, role: &TranscriptRole) -> bool {
        if !self.ready || self.switch_sent() {
            return false;
        }
        let role = match role {
            TranscriptRole::User => "user",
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
                        Ok(target) => self.switch(conn, id, target, None).await?,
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
        if self.ready && !self.switch_sent() {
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
        if *conn.session.notification_status().borrow() {
            return self.chet_replies(conn).await;
        }
        let home = conn.state.home.clone();
        let seen_revision = voice_notifications::preferences(&home)
            .ok()
            .map(|p| p.revision);
        let scanned =
            tokio::task::spawn_blocking(move || voice_notifications::collect_direct_reports(&home))
                .await;
        if !matches!(scanned, Ok(Ok(()))) {
            tracing::warn!("Could not collect Voice notification sources");
            conn.session.pause_notifications();
        } else if let Ok(current) = voice_notifications::preferences(&conn.state.home)
            && seen_revision.is_some_and(|revision| revision < current.revision)
        {
            conn.send(json!({"type":"preferences_changed","revision":current.revision}))
                .await?;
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
        if self.chet_tasks.iter().all(|task| task.reply.is_some()) {
            return Ok(());
        }
        let history = Store::new(conn.state.home.root());
        let Ok(page) = history.after(self.history_cursor, 100) else {
            return Ok(());
        };
        self.history_cursor = page.next;
        let mut seen_turns = HashSet::new();
        for record in page.records {
            let Record::Result {
                id,
                outcome,
                input_ids,
                ..
            } = record
            else {
                continue;
            };
            let mut topic = None;
            for task in &mut self.chet_tasks {
                if !input_ids.contains(&task.input) {
                    continue;
                }
                task.reply = Some((id, format_chet_reply(&outcome)));
                topic = Some(task.asked.chars().take(160).collect::<String>());
            }
            if let Some(topic) = topic
                && seen_turns.insert((outcome.generation, outcome.turn_id))
                && self.shown_replies.insert(id.to_string())
            {
                conn.send(json!({
                    "type":"reply_received","reply_id":id,"source":VoiceTargetView::chet(),"topic":topic,
                })).await?;
            }
        }
        Ok(())
    }

    async fn receive(&mut self, conn: &mut Connection<'_>, message: &Value) -> SocketResult {
        let event = &message["event"];
        let delegation = match parse_provider_delegation(event) {
            Ok(Some(delegation)) => delegation,
            Ok(None) => return Ok(()),
            Err(_) => return conn.reject_action("relay_invalid_action", None, &[]).await,
        };
        if self.seen_actions.contains(&delegation.id) {
            return Ok(());
        }
        if self.seen_actions.len() >= MAX_ACTIONS {
            return conn.reject_action("relay_busy", None, &[]).await;
        }
        self.seen_actions.insert(delegation.id.clone());
        let Some(turn_id) = valid_identifier(&event["item"]["user_bidi_turn_id"]) else {
            return conn
                .reject_action("turn_origin_unconfirmed", None, &[])
                .await;
        };
        let Ok(action) = serde_json::from_str::<VoiceRelayAction>(&delegation.text) else {
            return conn.reject_action("relay_invalid_action", None, &[]).await;
        };
        let context = message
            .get("context")
            .cloned()
            .map(serde_json::from_value)
            .transpose();
        let Ok(context) = context else {
            return conn.reject_action("relay_invalid_action", None, &[]).await;
        };
        if !self.ready || self.proposals.len() >= MAX_PENDING {
            return conn.reject_action("relay_busy", None, &[]).await;
        }
        if !self.admitted_turns.insert(turn_id.to_owned()) {
            return conn
                .reject_action("relay_one_proposal_per_turn", None, &[])
                .await;
        }
        self.proposals.push_back(Proposal {
            id: delegation.id,
            turn_id: turn_id.into(),
            action,
            context: context.unwrap_or_default(),
            until: Instant::now() + WAIT_FOR_TURN,
        });
        Ok(())
    }

    async fn admit_ready(&mut self, conn: &mut Connection<'_>) -> SocketResult {
        let now = Instant::now();
        for _ in 0..self.proposals.len() {
            let proposal = self.proposals.pop_front().expect("queued proposal");
            let origin = self.turns.origin(&proposal.turn_id, "user");
            match origin {
                TurnOrigin::Pending if proposal.until > now => self.proposals.push_back(proposal),
                TurnOrigin::Pending | TurnOrigin::Unknown => {
                    conn.reject_action("turn_origin_unconfirmed", None, &[])
                        .await?;
                }
                TurnOrigin::Crossing(revision) => {
                    conn.reject_action("turn_spans_switch", Some(revision), &[])
                        .await?;
                }
                TurnOrigin::Revision(revision) => {
                    if revision != conn.target().1 {
                        conn.reject_action("previous_target_superseded", None, &[])
                            .await?;
                    } else {
                        self.apply_action(conn, proposal).await?;
                    }
                }
            }
        }
        Ok(())
    }

    async fn apply_action(
        &mut self,
        conn: &mut Connection<'_>,
        proposal: Proposal,
    ) -> SocketResult {
        let revision = conn.target().1;
        match proposal.action {
            VoiceRelayAction::Switch { target } => {
                match Self::resolve_switch(conn, &target).await {
                    Ok(target) => self.switch(conn, switch_id(), target, None).await,
                    Err(problem) => {
                        conn.reject_action(problem.reason, None, &problem.candidates)
                            .await
                    }
                }
            }
            VoiceRelayAction::Submit {
                messages,
                switch_to,
            } => {
                let task = Submission {
                    id: proposal.id,
                    messages,
                    context: proposal.context,
                };
                if let Some(label) = switch_to {
                    match Self::resolve_switch(conn, &label).await {
                        Ok(target) => self.switch(conn, switch_id(), target, Some(task)).await,
                        Err(problem) => {
                            conn.reject_action(problem.reason, None, &problem.candidates)
                                .await
                        }
                    }
                } else {
                    self.submit(conn, task, None).await
                }
            }
            VoiceRelayAction::Correct { reference, text } => {
                let chet = self.chet_reference(&reference);
                // A vague reference must not accidentally select a different agent's task.
                let member = conn.relay.has_reference(&reference);
                match (chet, member) {
                    (Some(_), true) => {
                        conn.reject_action("relay_reference_ambiguous", None, &[])
                            .await
                    }
                    (Some(index), false) => {
                        let Ok(text) = checked_text(&text) else {
                            return conn.reject_action("relay_invalid_action", None, &[]).await;
                        };
                        let original = &self.chet_tasks[index];
                        let corrected = format!(
                            "Correction to the earlier request: {}\n\n{}",
                            original.asked, text
                        );
                        if corrected.len() > cccc_contracts::codex_voice::relay::MAX_ACTION_BYTES {
                            return conn.reject_action("relay_invalid_action", None, &[]).await;
                        }
                        self.submit_chet(
                            conn,
                            proposal.id,
                            corrected,
                            &proposal.context,
                            Some(index),
                        )
                        .await
                    }
                    (None, _) => {
                        match conn
                            .relay
                            .correct(
                                conn.state,
                                conn.session.call(),
                                revision,
                                proposal.id,
                                &reference,
                                &text,
                            )
                            .await
                        {
                            Ok(()) => Ok(()),
                            Err(reason) => conn.reject_action(reason, None, &[]).await,
                        }
                    }
                }
            }
            VoiceRelayAction::ReadReply { reference } => {
                self.chet_replies(conn).await?;
                let chet = self.chet_reference(&reference);
                match (chet, conn.relay.has_reference(&reference)) {
                    (Some(_), true) => {
                        conn.reject_action("relay_reference_ambiguous", None, &[])
                            .await
                    }
                    (Some(index), false) => match &self.chet_tasks[index].reply {
                        Some((_, text)) => {
                            conn.speak(format!(
                                "CCCC requested replies\n{}",
                                json!({
                                    "replies":[{"name":"Chet","text":text}],
                                })
                            ))
                            .await
                        }
                        None => {
                            conn.reject_action("relay_reference_pending", None, &[])
                                .await
                        }
                    },
                    (None, _) => {
                        match conn
                            .relay
                            .read_replies(conn.state, conn.session.call(), &reference)
                        {
                            Ok(()) => Ok(()),
                            Err(reason) => conn.reject_action(reason, None, &[]).await,
                        }
                    }
                }
            }
        }
    }

    async fn resolve_switch(
        conn: &mut Connection<'_>,
        label: &cccc_contracts::codex_voice::relay::VoiceTargetLabel,
    ) -> Result<SelectedVoiceTarget, ResolveProblem> {
        let current = conn.target().0.view;
        let target = targets::resolve_one(conn.state, label, &current).await?;
        targets::bind(conn.state, target).await
    }

    async fn submit(
        &mut self,
        conn: &mut Connection<'_>,
        task: Submission,
        switched_to: Option<&VoiceTarget>,
    ) -> SocketResult {
        let (current, revision) = conn.target();
        let prepared = prepare_submission(conn.state, &current, task.messages, switched_to).await;
        match prepared {
            Ok(Delivery::Chet(text)) => {
                self.submit_chet(conn, task.id, text, &task.context, None)
                    .await
            }
            Ok(Delivery::Members(group, recipients, rejected)) => {
                let outcome = Invocation::new(conn.state, conn.session.call(), group, revision)
                    .and_then(|invocation| {
                        conn.relay.record(invocation, task.id, recipients, rejected)
                    });
                match outcome {
                    Ok(()) => Ok(()),
                    Err(reason) => conn.reject_action(reason, None, &[]).await,
                }
            }
            Err(problem) => {
                conn.reject_action(problem.reason, None, &problem.candidates)
                    .await
            }
        }
    }

    async fn submit_chet(
        &mut self,
        conn: &mut Connection<'_>,
        id: String,
        text: String,
        context: &VoiceHandoffContext,
        corrects: Option<usize>,
    ) -> SocketResult {
        if self.chet_submissions.len() + self.waiting_chet_submissions.len() >= MAX_PENDING {
            return conn.reject_action("relay_busy", None, &[]).await;
        }
        let (_, revision) = conn.target();
        let request = ProviderDelegation { id, text };
        let context = if self.has_group_context {
            VoiceHandoffContext::default()
        } else {
            context.clone()
        };
        let session = Arc::clone(conn.session);
        let state = conn.state.clone();
        self.waiting_chet_submissions
            .push_back(Box::pin(async move {
                let previous = session.info().analyst_generation;
                let result = state
                    .codex_voice
                    .submit_realtime_chet(&state.home, &session, revision, &request, &context)
                    .await;
                ChetSubmission {
                    previous,
                    request,
                    corrects,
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
            corrects,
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
        let mut task = |input, accepted| {
            if accepted && let Some(index) = corrects {
                self.chet_tasks[index].correction = true;
            }
            self.chet_tasks.push(ChetTask {
                input,
                id: request.id.clone(),
                asked: request.text.clone(),
                correction: false,
                reply: None,
            });
        };
        let (status, reason) = match admission {
            Ok((input, accepted)) => {
                task(input, accepted);
                if accepted {
                    ("accepted", None)
                } else {
                    ("unconfirmed", Some("relay_result_unknown"))
                }
            }
            Err(RealtimeChetSubmitError::NotStarted { reason, error }) => {
                tracing::warn!(
                    reason,
                    cause_count = error.chain().count(),
                    "Chet could not start a realtime Voice submission"
                );
                ("rejected", Some(reason))
            }
            Err(RealtimeChetSubmitError::Unconfirmed { input_id, error }) => {
                tracing::warn!(
                    cause_count = error.chain().count(),
                    "Could not confirm Chet admission"
                );
                task(input_id, false);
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

    fn chet_reference(&self, reference: &str) -> Option<usize> {
        let label = reference.trim().trim_start_matches('@').to_lowercase();
        let latest = matches!(
            label.as_str(),
            "chet"
                | "last task"
                | "latest task"
                | "previous task"
                | "刚才那条"
                | "刚才那件事"
                | "直前の依頼"
        );
        let mut matches = self
            .chet_tasks
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, task)| {
                !task.correction
                    && (latest
                        || task.id.to_lowercase() == label
                        || task.asked.to_lowercase() == label)
            });
        let first = matches.next()?.0;
        (latest || matches.next().is_none()).then_some(first)
    }

    fn switch_sent(&self) -> bool {
        self.switching
            .as_ref()
            .is_some_and(|change| matches!(change.phase, SwitchPhase::Sent(_)))
    }

    async fn switch(
        &mut self,
        conn: &mut Connection<'_>,
        id: String,
        target: SelectedVoiceTarget,
        task: Option<Submission>,
    ) -> SocketResult {
        if !self.ready || self.switching.is_some() {
            return conn
                .reject_switch_with_task(&id, "target_switch_busy", task.is_some())
                .await;
        }
        let current = conn.target().0;
        if current == target {
            conn.confirmed(&id).await?;
            return if let Some(task) = task {
                self.submit(conn, task, Some(&current.view.identity)).await
            } else {
                Ok(())
            };
        }
        let cue = format!("CCCC current target\n{}", target_label(&target.view));
        let mut frames = realtime_notice_commands(&cue);
        if frames.len() != 1 {
            return conn
                .reject_switch_with_task(&id, "target_unavailable", task.is_some())
                .await;
        }
        let command = frames.pop().expect("one target context frame");
        conn.send(json!({"type":"target_switching","request_id":id,"target":target.view}))
            .await?;
        self.switching = Some(Switch {
            id,
            target,
            command,
            phase: SwitchPhase::Waiting(Instant::now() + WAIT_TO_SEND),
            task,
        });
        Ok(())
    }

    async fn poll_switch(&mut self, conn: &mut Connection<'_>) -> SocketResult {
        let Some(change) = self.switching.as_mut() else {
            return Ok(());
        };
        let now = Instant::now();
        match change.phase {
            SwitchPhase::Waiting(until) if until <= now => {
                let change = self.switching.take().expect("waiting switch");
                conn.reject_switch_with_task(
                    &change.id,
                    "target_switch_busy",
                    change.task.is_some(),
                )
                .await
            }
            SwitchPhase::Waiting(_) if self.turns.quiet() && self.context_pending == 0 => {
                conn.send(json!({
                    "type":"provider_command","switch_request_id":change.id,"message":change.command,
                })).await?;
                change.phase = SwitchPhase::Sent(Instant::now() + WAIT_TO_CONFIRM);
                Ok(())
            }
            SwitchPhase::Sent(until) if until <= now => conn.unconfirmed().await,
            _ => Ok(()),
        }
    }

    async fn context_receipt(
        &mut self,
        conn: &mut Connection<'_>,
        message: &Value,
    ) -> SocketResult {
        if let Some(pending) = message["pending"].as_u64() {
            self.context_pending = pending;
        }
        if !self.ready {
            return Ok(());
        }
        if let Some(change) = self.switching.as_ref()
            && matches!(change.phase, SwitchPhase::Sent(until) if until > Instant::now())
            && message["switch_not_sent"].as_str() == Some(&change.id)
        {
            let change = self.switching.take().expect("switch confirmed not sent");
            return conn
                .reject_switch_with_task(&change.id, "target_switch_busy", change.task.is_some())
                .await;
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
        let candidate = self.switching.as_ref().is_some_and(|change| {
            matches!(change.phase, SwitchPhase::Sent(until) if until > Instant::now())
                && ack["switch_request_id"].as_str() == Some(&change.id)
        });
        if !candidate {
            self.context_end = self.context_end.max(end);
            return Ok(());
        }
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
        let SwitchPhase::Sent(until) = change.phase else {
            unreachable!("sent switch matched")
        };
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
        } else {
            self.has_group_context = true;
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
        .await?;
        if let Some(task) = change.task {
            self.submit(conn, task, Some(&change.target.view.identity))
                .await?;
        }
        Ok(())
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

    async fn reject_action(
        &mut self,
        reason: &'static str,
        revision: Option<u64>,
        candidates: &[VoiceTargetView],
    ) -> SocketResult {
        let mut browser = json!({"type":"relay_outcome","reason":reason,"recipients":[]});
        if let Some(revision) = revision {
            browser["target_revision"] = json!(revision);
        }
        self.send(browser).await?;
        let options = candidates
            .iter()
            .take(MAX_RECIPIENTS)
            .map(target_label)
            .collect::<Vec<_>>();
        self.speak(format!(
            "CCCC submission outcome\n{}",
            json!({
                "state":"rejected","reason":reason,"candidates":options,
            })
        ))
        .await
    }

    async fn reject_switch(&mut self, id: &str, reason: &'static str) -> SocketResult {
        self.reject_switch_with_task(id, reason, false).await
    }

    async fn reject_switch_with_task(
        &mut self,
        id: &str,
        reason: &'static str,
        task: bool,
    ) -> SocketResult {
        self.send(json!({"type":"target_rejected","request_id":id,"reason":reason}))
            .await?;
        if task {
            return self.reject_action(reason, None, &[]).await;
        }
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
                if deadline.is_none() {
                    voice_notifications::initialize_chet_cursor(&home)?;
                }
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

enum Delivery {
    Chet(String),
    Members(
        cccc_contracts::codex_voice::relay::VoiceRelayGroup,
        Vec<VoiceRelayTarget>,
        Vec<VoiceRelayReceipt>,
    ),
}

async fn prepare_submission(
    state: &AppState,
    current: &SelectedVoiceTarget,
    messages: Vec<VoiceRelayMessage>,
    switched_to: Option<&VoiceTarget>,
) -> Result<Delivery, ResolveProblem> {
    let bad = |reason| ResolveProblem {
        reason,
        candidates: vec![],
    };
    let mut labels = Vec::new();
    let mut texts = Vec::new();
    for message in messages {
        let text = checked_text(&message.text).map_err(bad)?;
        if message.to.is_empty() || labels.len() + message.to.len() > MAX_RECIPIENTS {
            return Err(bad("relay_invalid_action"));
        }
        texts.extend(std::iter::repeat_n(text, message.to.len()));
        labels.extend(message.to);
    }
    if labels.is_empty() {
        return Err(bad("recipient_unknown"));
    }
    let resolved = targets::resolve_recipients(state, &labels, &current.view)
        .await
        .map_err(recipient_problem)?;
    let mut targets = Vec::new();
    let mut failures = Vec::new();
    for ((label, target), text) in labels.into_iter().zip(resolved).zip(texts) {
        match target {
            Ok(target) => targets.push((target, text)),
            Err(problem) => failures.push((label, text, recipient_problem(problem))),
        }
    }
    if targets.is_empty() {
        return Err(failures
            .into_iter()
            .next()
            .ok_or_else(|| bad("recipient_unknown"))?
            .2);
    }
    if let Some(required) = switched_to
        && (!failures.is_empty()
            || targets
                .iter()
                .any(|(target, _)| &target.identity != required))
    {
        return Err(bad("recipient_unknown"));
    }
    let (first, _) = &targets[0];
    let VoiceTarget::Member { group_id, .. } = &first.identity else {
        if !failures.is_empty()
            || targets
                .iter()
                .any(|(target, _)| !matches!(target.identity, VoiceTarget::Chet {}))
        {
            return Err(bad("relay_one_destination"));
        }
        let text = targets
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join("\n\n");
        return checked_text(&text).map(Delivery::Chet).map_err(bad);
    };
    if targets.iter().any(|(target, _)| {
        !matches!(&target.identity, VoiceTarget::Member { group_id: group, .. } if group == group_id)
    }) {
        return Err(bad("relay_one_destination"));
    }
    let group = targets::group(state, group_id)
        .await
        .map_err(|_| bad("recipient_unavailable"))?;
    let mut rejected = Vec::new();
    for (label, text, problem) in failures {
        if !targets::label_in_group(&label, &group, &current.view) {
            return Err(problem);
        }
        let reason = if problem.reason == "recipient_unknown"
            && targets::known_group_member(state, &group, &label)
        {
            "recipient_unavailable"
        } else {
            problem.reason
        };
        rejected.push(rejected_recipient(label.name, text, reason));
    }
    let current_member = current.member.as_ref().filter(|_| {
        matches!(&current.view.identity, VoiceTarget::Member { group_id, .. } if group_id == &group.group_id)
    });
    if current_member.is_some_and(|binding| {
        binding.group_generation != group.group_generation || binding.scope_key != group.scope_key
    }) {
        return Err(bad("recipient_unavailable"));
    }
    let mut recipients = BTreeMap::<String, VoiceRelayTarget>::new();
    for (target, text) in targets {
        let VoiceTarget::Member { actor_id, .. } = &target.identity else {
            unreachable!("member group checked")
        };
        let member = group.members.iter().find(|member| {
            &member.id == actor_id
                && member.name == target.name
                && !current_member.is_some_and(|binding| {
                    target.identity == current.view.identity
                        && binding.member_generation != member.generation
                })
        });
        let Some(member) = member.cloned() else {
            rejected.push(rejected_recipient(
                target.name,
                text,
                "recipient_unavailable",
            ));
            continue;
        };
        if recipients
            .get(actor_id)
            .is_some_and(|target| target.text != text)
        {
            return Err(bad("relay_conflict"));
        }
        recipients.insert(
            actor_id.clone(),
            VoiceRelayTarget {
                member,
                text,
                reply_to: None,
            },
        );
    }
    if recipients.is_empty() {
        return Err(bad("recipient_unavailable"));
    }
    Ok(Delivery::Members(
        group,
        recipients.into_values().collect(),
        rejected,
    ))
}

fn recipient_problem(mut problem: ResolveProblem) -> ResolveProblem {
    problem.reason = match problem.reason {
        "target_unknown" => "recipient_unknown",
        "target_unavailable" => "recipient_unavailable",
        "target_ambiguous" => "recipient_ambiguous",
        reason => reason,
    };
    problem
}

fn rejected_recipient(name: String, asked: String, reason: &str) -> VoiceRelayReceipt {
    VoiceRelayReceipt {
        name,
        asked,
        reason: Some(reason.into()),
        event_id: None,
        state: VoiceRelayState::Rejected,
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

fn switch_id() -> String {
    format!("voice-{}", uuid::Uuid::new_v4().simple())
}

fn format_chet_reply(outcome: &cccc_core::chet_history::Outcome) -> String {
    let body = &outcome.text;
    if body.chars().count() > 1800 {
        format!("{} (excerpt)", body.chars().take(1800).collect::<String>())
    } else if body.is_empty() {
        format!("Result status: {}", outcome.status)
    } else {
        body.clone()
    }
}
