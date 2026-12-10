use cccc_contracts::codex_voice::relay::MAX_TRANSCRIPT_BYTES;
use serde_json::Value;
use std::collections::VecDeque;
use std::time::Instant;

const MAX_SAFE_AUDIO_MS: u64 = 9_007_199_254_740_991;
const MAX_TURN_ID_BYTES: usize = 256;
const MAX_TRACKED_TURNS: usize = 128;
const MAX_TRACKED_SWITCHES: usize = 64;
const MAX_CONTINUATION_GAP_MS: u64 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TurnOrigin {
    Pending,
    Revision(u64),
    Crossing(u64),
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TurnRole {
    User,
    Assistant,
}

impl TurnRole {
    fn parse(role: &str) -> Option<Self> {
        match role {
            "user" => Some(Self::User),
            "assistant" => Some(Self::Assistant),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum TurnEvent {
    Created,
    Done,
}

#[derive(Clone, Copy)]
enum TurnState {
    Open(Option<u64>),
    Done(u64),
    Invalid { open: bool },
}

impl TurnState {
    fn is_open(self) -> bool {
        matches!(self, Self::Open(_) | Self::Invalid { open: true })
    }
}

struct Turn {
    id: String,
    role: TurnRole,
    start_ms: Option<u64>,
    state: TurnState,
    final_text: FinalText,
    finished_at: Option<Instant>,
    handoff_prepared: bool,
}

#[derive(PartialEq, Eq)]
pub(super) enum FinalText {
    Waiting,
    Observed(Option<String>),
    Oversize(Option<usize>),
    Conflicting,
}

impl FinalText {
    pub(super) fn text(&self) -> Option<&str> {
        match self {
            Self::Observed(text) => text.as_deref(),
            _ => None,
        }
    }

    pub(super) fn rejection(&self) -> (&'static str, Option<usize>) {
        match self {
            Self::Waiting | Self::Observed(None) => ("missing", None),
            Self::Observed(Some(text)) => ("invalid", Some(text.len())),
            Self::Oversize(bytes) => ("oversize", *bytes),
            Self::Conflicting => ("conflict", None),
        }
    }
}

impl Turn {
    fn observe(
        &mut self,
        event: TurnEvent,
        role: TurnRole,
        start_ms: Option<u64>,
        end_ms: Option<u64>,
    ) {
        let open =
            self.state.is_open() && (self.role != role || matches!(event, TurnEvent::Created));
        if self.role != role || matches!(self.state, TurnState::Invalid { .. }) {
            self.state = TurnState::Invalid { open };
            return;
        }
        if let Some(start) = start_ms {
            if self.start_ms.is_some_and(|prior| prior != start) {
                self.state = TurnState::Invalid { open };
                return;
            }
            self.start_ms = Some(start);
        }
        let range_end_ms = end_ms.filter(|end| start_ms.is_some_and(|start| start <= *end));
        self.state = match (event, self.state, range_end_ms) {
            // `turn.created` may report the end of the audio observed so far.
            (TurnEvent::Created, TurnState::Open(prior_end), end) => {
                TurnState::Open(prior_end.max(end))
            }
            (TurnEvent::Created, TurnState::Done(final_end), end)
                if end.is_none_or(|end| end <= final_end) =>
            {
                TurnState::Done(final_end)
            }
            (TurnEvent::Done, TurnState::Open(prior_end), Some(end))
                if prior_end.is_none_or(|prior| prior <= end) =>
            {
                TurnState::Done(end)
            }
            (TurnEvent::Done, TurnState::Done(final_end), Some(end)) if end == final_end => {
                TurnState::Done(final_end)
            }
            _ => TurnState::Invalid { open },
        };
    }

    fn observe_text(&mut self, event: TurnEvent, source: &Value) {
        if self.role != TurnRole::User
            || !matches!(event, TurnEvent::Done)
            || !matches!(self.state, TurnState::Done(_))
        {
            return;
        }
        self.finished_at.get_or_insert_with(Instant::now);
        let text = source["transcript"].as_str();
        let bytes = text.map(str::len);
        let observed = if source["transcript_oversize"] == true
            || bytes.is_some_and(|len| len > MAX_TRANSCRIPT_BYTES)
        {
            FinalText::Oversize(bytes)
        } else {
            FinalText::Observed(text.map(str::to_owned))
        };
        if self.final_text == FinalText::Waiting {
            self.final_text = observed;
        } else if self.final_text != observed {
            self.final_text = FinalText::Conflicting;
        }
    }
}

struct SwitchBoundary {
    revision: u64,
    start_ms: u64,
    end_ms: u64,
}

pub(super) struct TurnBinding {
    turns: VecDeque<Turn>,
    switches: VecDeque<SwitchBoundary>,
    oldest_revision: u64,
    oldest_revision_start_ms: u64,
    retired_turn_start_ms: Option<u64>,
}

impl TurnBinding {
    pub(super) fn new() -> Self {
        Self {
            turns: VecDeque::new(),
            switches: VecDeque::new(),
            oldest_revision: 1,
            oldest_revision_start_ms: 0,
            retired_turn_start_ms: None,
        }
    }

    pub(super) fn observe(&mut self, message: &Value) {
        if message["type"] != "provider_turn" {
            return;
        }
        let event = match message["event"].as_str() {
            Some("turn.created") => TurnEvent::Created,
            Some("turn.done") => TurnEvent::Done,
            _ => return,
        };
        let source = &message["turn"];
        let Some(id) = source["id"].as_str().filter(|id| valid_turn_id(id)) else {
            return;
        };
        let Some(role) = source["role"].as_str().and_then(TurnRole::parse) else {
            return;
        };
        let start_ms = audio_ms(&source["start_ms"]);
        let end_ms = audio_ms(&source["end_ms"]);
        if let Some(turn) = self.turns.iter_mut().find(|turn| turn.id == id) {
            turn.observe(event, role, start_ms, end_ms);
            turn.observe_text(event, source);
            return;
        }
        if start_ms.is_some_and(|start| !self.retains_audio_start(start)) {
            return;
        }
        if self.turns.len() == MAX_TRACKED_TURNS
            && let Some(retired) = self.turns.pop_front()
        {
            self.retired_turn_start_ms = self.retired_turn_start_ms.max(retired.start_ms);
        }
        let mut turn = Turn {
            id: id.to_owned(),
            role,
            start_ms: None,
            state: TurnState::Open(None),
            final_text: FinalText::Waiting,
            finished_at: None,
            handoff_prepared: false,
        };
        turn.observe(event, role, start_ms, end_ms);
        turn.observe_text(event, source);
        self.turns.push_back(turn);
    }

    pub(super) fn user_final_text(&self, id: &str) -> Option<&FinalText> {
        self.completed_user_turn(id).map(|turn| &turn.final_text)
    }

    pub(super) fn user_finished_at(&self, id: &str) -> Option<Instant> {
        self.completed_user_turn(id)?.finished_at
    }

    pub(super) fn uncertain_continuation(&self, id: &str) -> bool {
        let Some(turn) = self.completed_user_turn(id) else {
            return false;
        };
        let (Some(start), TurnState::Done(end)) = (turn.start_ms, turn.state) else {
            return false;
        };
        let origin = self.window_origin(start, end);
        self.turns.iter().any(|other| {
            if other.id == id || other.role != TurnRole::User {
                return false;
            }
            let Some(other_start) = other.start_ms else {
                return false;
            };
            if !self.retains_audio_start(other_start)
                || (other.handoff_prepared && other_start < start)
            {
                return false;
            }
            let other_end = match other.state {
                TurnState::Done(end) | TurnState::Open(Some(end)) => end,
                _ => other_start,
            };
            // A new user turn can follow a short assistant acknowledgement
            // even when the user is in the middle of the same request.
            other_start <= end.saturating_add(MAX_CONTINUATION_GAP_MS)
                && start <= other_end.saturating_add(MAX_CONTINUATION_GAP_MS)
                && self.window_origin(other_start, other_end) == origin
        })
    }

    pub(super) fn prepare_handoff(&mut self, id: &str) {
        if let Some(turn) = self.turns.iter_mut().find(|turn| turn.id == id) {
            turn.handoff_prepared = true;
        }
    }

    fn completed_user_turn(&self, id: &str) -> Option<&Turn> {
        self.turns.iter().find(|turn| {
            turn.id == id && turn.role == TurnRole::User && matches!(turn.state, TurnState::Done(_))
        })
    }

    pub(super) fn quiet(&self) -> bool {
        [TurnRole::User, TurnRole::Assistant]
            .into_iter()
            .all(|role| {
                let latest = self
                    .turns
                    .iter()
                    .filter(|turn| {
                        turn.role == role && !matches!(turn.state, TurnState::Invalid { .. })
                    })
                    .filter_map(|turn| turn.start_ms)
                    .filter(|start| self.retains_audio_start(*start))
                    .max();
                !self.turns.iter().any(|turn| {
                    turn.role == role
                        && turn.state.is_open()
                        && turn.start_ms.is_none_or(|start| {
                            self.retains_audio_start(start)
                                && latest.is_none_or(|latest| start >= latest)
                        })
                })
            })
    }

    pub(super) fn confirm_switch(&mut self, revision: u64, start_ms: u64, end_ms: u64) -> bool {
        let (previous_revision, previous_end_ms) = self.switches.back().map_or(
            (self.oldest_revision, self.oldest_revision_start_ms),
            |switch| (switch.revision, switch.end_ms),
        );
        if previous_revision.checked_add(1) != Some(revision)
            || start_ms < previous_end_ms
            || start_ms >= end_ms
            || end_ms > MAX_SAFE_AUDIO_MS
        {
            return false;
        }
        if self.switches.len() == MAX_TRACKED_SWITCHES
            && let Some(retired) = self.switches.pop_front()
        {
            self.oldest_revision = retired.revision;
            self.oldest_revision_start_ms = retired.end_ms;
        }
        self.switches.push_back(SwitchBoundary {
            revision,
            start_ms,
            end_ms,
        });
        true
    }

    pub(super) fn origin(&self, id: &str, role: &str) -> TurnOrigin {
        let Some(role) = TurnRole::parse(role).filter(|_| valid_turn_id(id)) else {
            return TurnOrigin::Unknown;
        };
        let Some(turn) = self.turns.iter().find(|turn| turn.id == id) else {
            return TurnOrigin::Pending;
        };
        if turn.role != role
            || turn
                .start_ms
                .is_some_and(|start| !self.retains_audio_start(start))
        {
            return TurnOrigin::Unknown;
        }
        match (turn.start_ms, turn.state) {
            (_, TurnState::Open(_)) => TurnOrigin::Pending,
            (Some(start), TurnState::Done(end)) => self.window_origin(start, end),
            _ => TurnOrigin::Unknown,
        }
    }

    pub(super) fn crossings(&self) -> Vec<u64> {
        self.switches
            .iter()
            .filter(|switch| {
                self.turns.iter().any(|turn| {
                    turn.role == TurnRole::User
                        && matches!(turn.state, TurnState::Done(end) if end > switch.start_ms)
                        && turn.start_ms.is_some_and(|start| {
                            start < switch.end_ms && self.retains_audio_start(start)
                        })
                })
            })
            .map(|switch| switch.revision)
            .collect()
    }

    fn retains_audio_start(&self, start_ms: u64) -> bool {
        start_ms >= self.oldest_revision_start_ms
            && self
                .retired_turn_start_ms
                .is_none_or(|retired| start_ms > retired)
    }

    fn window_origin(&self, start_ms: u64, end_ms: u64) -> TurnOrigin {
        let mut revision = self.oldest_revision;
        for switch in &self.switches {
            if end_ms <= switch.start_ms {
                break;
            }
            if start_ms < switch.end_ms {
                return TurnOrigin::Crossing(switch.revision);
            }
            revision = switch.revision;
        }
        TurnOrigin::Revision(revision)
    }
}

fn valid_turn_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_TURN_ID_BYTES && id.trim() == id
}

fn audio_ms(value: &Value) -> Option<u64> {
    value.as_u64().filter(|ms| *ms <= MAX_SAFE_AUDIO_MS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn frame(event: &str, id: &str, role: &str, start_ms: u64, end_ms: u64) -> Value {
        json!({
            "type": "provider_turn",
            "event": event,
            "turn": { "id": id, "role": role, "start_ms": start_ms, "end_ms": end_ms }
        })
    }

    #[test]
    fn early_action_waits_for_the_exact_complete_user_turn() {
        let mut binding = TurnBinding::new();
        assert_eq!(binding.origin("u", "user"), TurnOrigin::Pending);
        let mut opened = frame("turn.created", "u", "user", 4000, 4200);
        opened["turn"]["transcript"] = json!("Restart the server");
        binding.observe(&opened);
        binding.observe(&frame("turn.done", "a", "assistant", 3600, 4200));
        assert!(!binding.quiet());
        assert_eq!(binding.origin("u", "user"), TurnOrigin::Pending);
        assert_eq!(binding.origin("a", "user"), TurnOrigin::Unknown);
        assert!(binding.user_final_text("u").is_none());

        let mut done = frame("turn.done", "u", "user", 4000, 7000);
        done["turn"]["transcript"] = json!("Check the server and do not restart it.");
        binding.observe(&done);
        let first_completion = binding.user_finished_at("u").expect("completed user turn");
        assert!(binding.quiet());
        assert_eq!(binding.origin("u", "user"), TurnOrigin::Revision(1));
        assert_eq!(
            binding.user_final_text("u").and_then(FinalText::text),
            Some("Check the server and do not restart it.")
        );
        binding.observe(&done);
        assert_eq!(binding.user_finished_at("u"), Some(first_completion));
        assert_eq!(
            binding.user_final_text("u").and_then(FinalText::text),
            Some("Check the server and do not restart it.")
        );

        done["turn"]["transcript"] = json!("Restart the server.");
        binding.observe(&done);
        assert_eq!(
            binding.user_final_text("u").map(FinalText::rejection),
            Some(("conflict", None))
        );
        assert_eq!(binding.origin("u", "user"), TurnOrigin::Revision(1));

        binding.observe(&frame("turn.created", "a2", "assistant", 6800, 7000));
        assert!(!binding.quiet());
        binding.observe(&frame("turn.done", "a2", "assistant", 6800, 12200));
        assert!(binding.quiet());
    }

    #[test]
    fn a_short_assistant_reply_does_not_separate_neighboring_user_fragments() {
        let mut binding = TurnBinding::new();
        binding.observe(&frame("turn.done", "first", "user", 9200, 11600));
        binding.observe(&frame("turn.done", "reply", "assistant", 11400, 12200));
        assert!(!binding.uncertain_continuation("first"));

        binding.observe(&frame("turn.created", "second", "user", 12000, 12200));
        assert!(binding.uncertain_continuation("first"));
        binding.observe(&frame("turn.done", "second", "user", 12000, 20200));
        binding.observe(&frame("turn.created", "limits", "user", 20200, 20400));
        binding.observe(&frame("turn.done", "limits", "user", 20200, 23800));
        assert!(binding.uncertain_continuation("second"));
        assert!(binding.uncertain_continuation("limits"));
    }

    #[test]
    fn a_new_target_or_prepared_handoff_separates_neighboring_user_turns() {
        let mut binding = TurnBinding::new();
        binding.observe(&frame("turn.done", "sent", "user", 500, 1400));
        binding.prepare_handoff("sent");
        assert!(binding.confirm_switch(2, 3050, 3200));
        binding.observe(&frame("turn.done", "before", "user", 1900, 3000));
        binding.observe(&frame("turn.done", "after", "user", 3350, 4200));
        assert!(!binding.uncertain_continuation("before"));
        assert!(!binding.uncertain_continuation("after"));
    }

    #[test]
    fn continuation_check_uses_the_neighboring_audio_gap() {
        for (gap_ms, uncertain) in [(1499, true), (1501, false)] {
            let mut binding = TurnBinding::new();
            binding.observe(&frame("turn.done", "first", "user", 1000, 3000));
            let next = 3000 + gap_ms;
            binding.observe(&frame("turn.created", "next", "user", next, next + 200));
            assert_eq!(binding.uncertain_continuation("first"), uncertain);
        }
    }

    #[test]
    fn completion_text_needs_a_user_id_range_and_whole_utf8_body() {
        let mut binding = TurnBinding::new();
        binding.observe(&frame("turn.done", "u", "user", 20, 40));
        let mut missing_id = frame("turn.done", "", "user", 20, 40);
        missing_id["turn"]["transcript"] = json!("A nearby sentence.");
        binding.observe(&missing_id);
        let mut assistant = frame("turn.done", "a", "assistant", 40, 50);
        assistant["turn"]["transcript"] = json!("A reply.");
        binding.observe(&assistant);
        let mut oversized = frame("turn.done", "over", "user", 50, 60);
        oversized["turn"]["transcript"] = json!("長".repeat(MAX_TRANSCRIPT_BYTES / 3 + 1));
        binding.observe(&oversized);
        let mut omitted = frame("turn.done", "omitted", "user", 55, 60);
        omitted["turn"]["transcript_oversize"] = json!(true);
        binding.observe(&omitted);
        let mut missing_range = frame("turn.done", "no-range", "user", 60, 70);
        missing_range["turn"]["start_ms"] = Value::Null;
        missing_range["turn"]["transcript"] = json!("A sentence without timing.");
        binding.observe(&missing_range);
        for (id, evidence) in [
            ("u", Some(("missing", None))),
            ("a", None),
            ("over", Some(("oversize", Some(32769)))),
            ("omitted", Some(("oversize", None))),
            ("no-range", None),
        ] {
            let final_text = binding.user_final_text(id);
            assert_eq!(final_text.and_then(FinalText::text), None);
            assert_eq!(final_text.map(FinalText::rejection), evidence);
        }
    }

    #[test]
    fn a_newer_turn_can_restore_quiet_without_borrowing_its_origin() {
        let mut binding = TurnBinding::new();
        binding.observe(&frame("turn.created", "unfinished", "user", 30, 35));
        binding.observe(&frame("turn.done", "earlier", "user", 10, 25));
        assert!(!binding.quiet());
        binding.observe(&frame("turn.created", "new", "user", 40, 45));
        assert!(!binding.quiet());
        binding.observe(&frame("turn.done", "new", "user", 40, 50));
        assert!(binding.quiet());
        assert_eq!(binding.origin("unfinished", "user"), TurnOrigin::Pending);
    }

    #[test]
    fn complete_audio_windows_determine_origins_and_crossings() {
        let mut binding = TurnBinding::new();
        binding.observe(&frame("turn.created", "u", "user", 13600, 13800));
        assert!(binding.confirm_switch(2, 15000, 15200));
        assert!(binding.crossings().is_empty());

        binding.observe(&frame("turn.done", "old", "user", 13800, 15000));
        binding.observe(&frame("turn.done", "u", "user", 13600, 16400));
        binding.observe(&frame("turn.done", "new", "user", 15200, 17000));
        binding.observe(&frame("turn.done", "inside", "user", 15000, 15200));
        assert_eq!(binding.origin("old", "user"), TurnOrigin::Revision(1));
        assert_eq!(binding.origin("u", "user"), TurnOrigin::Crossing(2));
        assert_eq!(binding.origin("new", "user"), TurnOrigin::Revision(2));
        assert_eq!(binding.origin("inside", "user"), TurnOrigin::Crossing(2));
        assert_eq!(binding.crossings(), vec![2]);

        assert!(binding.confirm_switch(3, 17500, 17700));
        binding.observe(&frame("turn.done", "assistant", "assistant", 17400, 18000));
        assert_eq!(
            binding.origin("assistant", "assistant"),
            TurnOrigin::Crossing(3)
        );
        assert_eq!(binding.crossings(), vec![2]);
    }

    #[test]
    fn invalid_or_replayed_switch_bounds_preserve_the_current_revision() {
        let mut binding = TurnBinding::new();
        assert!(!binding.confirm_switch(3, 100, 200));
        assert!(!binding.confirm_switch(2, 300, 200));
        assert!(!binding.confirm_switch(2, 300, 300));
        assert!(!binding.confirm_switch(2, 300, MAX_SAFE_AUDIO_MS + 1));
        assert!(binding.confirm_switch(2, 100, 200));
        assert!(!binding.confirm_switch(2, 300, 400));
        assert!(!binding.confirm_switch(3, 100, 200));
        assert!(!binding.confirm_switch(3, 199, 300));

        binding.observe(&frame("turn.done", "u", "user", 400, 500));
        assert_eq!(binding.origin("u", "user"), TurnOrigin::Revision(2));
        assert!(binding.confirm_switch(3, 500, 600));
        assert_eq!(binding.origin("u", "user"), TurnOrigin::Revision(2));
    }

    #[test]
    fn late_and_duplicate_frames_keep_the_original_window_until_evidence_conflicts() {
        let mut binding = TurnBinding::new();
        assert!(binding.confirm_switch(2, 300, 400));
        let original = frame("turn.done", "replayed", "user", 100, 250);
        binding.observe(&original);
        binding.observe(&frame("turn.created", "replayed", "user", 100, 150));
        binding.observe(&original);
        assert!(binding.quiet());
        assert_eq!(binding.origin("replayed", "user"), TurnOrigin::Revision(1));

        binding.observe(&frame("turn.done", "replayed", "user", 500, 600));
        binding.observe(&original);
        assert_eq!(binding.origin("replayed", "user"), TurnOrigin::Unknown);

        binding.observe(&frame("turn.created", "role", "user", 500, 550));
        binding.observe(&frame("turn.done", "role", "assistant", 500, 600));
        assert!(!binding.quiet());
        assert_eq!(binding.origin("role", "user"), TurnOrigin::Unknown);
        assert_eq!(binding.origin("role", "assistant"), TurnOrigin::Unknown);
        binding.observe(&frame("turn.done", "role", "user", 500, 600));
        assert!(binding.quiet());
        assert_eq!(binding.origin("role", "user"), TurnOrigin::Unknown);
    }

    #[test]
    fn incomplete_and_malformed_frames_cannot_bind_an_action() {
        let mut binding = TurnBinding::new();
        let created = json!({
            "type": "provider_turn", "event": "turn.created", "turn": { "id": "u", "role": "user" }
        });
        binding.observe(&created);
        assert_eq!(binding.origin("u", "user"), TurnOrigin::Pending);
        assert!(!binding.quiet());
        binding.observe(&frame("turn.done", "u", "user", 100, 200));
        assert_eq!(binding.origin("u", "user"), TurnOrigin::Revision(1));

        for end in [
            Value::Null,
            json!("200"),
            json!(-1),
            json!(200.5),
            json!(99),
            json!(MAX_SAFE_AUDIO_MS + 1),
        ] {
            let mut binding = TurnBinding::new();
            let mut malformed = frame("turn.done", "u", "user", 100, 200);
            malformed["turn"]["end_ms"] = end;
            binding.observe(&malformed);
            assert_eq!(binding.origin("u", "user"), TurnOrigin::Unknown);
        }
        assert_eq!(binding.origin(" u ", "user"), TurnOrigin::Unknown);
        assert_eq!(binding.origin("u", "system"), TurnOrigin::Unknown);
    }

    #[test]
    fn aged_out_windows_never_bind_to_the_latest_revision_on_replay() {
        let mut binding = TurnBinding::new();
        let retired = frame("turn.done", "retired", "user", 0, 1);
        binding.observe(&retired);
        for n in 1..=MAX_TRACKED_TURNS as u64 {
            binding.observe(&frame(
                "turn.done",
                &format!("u{n}"),
                "user",
                n * 2,
                n * 2 + 1,
            ));
        }
        binding.observe(&retired);
        assert_eq!(binding.origin("retired", "user"), TurnOrigin::Pending);
        assert_eq!(binding.turns.len(), MAX_TRACKED_TURNS);

        for n in 1..=MAX_TRACKED_SWITCHES as u64 + 1 {
            assert!(binding.confirm_switch(n + 1, n * 2, n * 2 + 1));
        }
        assert_eq!(binding.switches.len(), MAX_TRACKED_SWITCHES);
        assert_eq!(binding.origin("u1", "user"), TurnOrigin::Unknown);
        assert_eq!(binding.origin("u128", "user"), TurnOrigin::Revision(66));
    }
}
