//! Which waiting Group message Chet reads next.
//!
//! Chet reads one message at a time, so with many Groups the order decides how
//! long a question waits. A Group with a question goes first, but within a Group
//! nothing is overtaken: an earlier message can withdraw what a later one asks.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};

/// How many messages may wait here. Those beyond it stay in the channel, and
/// past that in their ledgers, which a later sweep reads again.
pub(super) const CAPACITY: usize = 1024;
/// After this many turns in a row for Groups that wait for an answer, a Group
/// that does not gets one.
const MAX_ASKING_IN_A_ROW: usize = 3;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Kind {
    /// The user's own request to Chet.
    User,
    /// An agent's request to Chet.
    Direct,
    /// A copy of a message that asks the user for an answer.
    Question,
    /// A copy of any other message to the user.
    Message,
}

impl Kind {
    /// Whether it is a copy of a message to the user.
    fn is_copy(self) -> bool {
        matches!(self, Self::Question | Self::Message)
    }
}

pub(super) struct Entry<T> {
    pub group_id: String,
    pub event_id: String,
    pub kind: Kind,
    /// When the message was sent.
    pub at: DateTime<Utc>,
    pub work: T,
}

/// Messages handed to the worker, in the order they arrived.
pub(super) struct Waiting<T> {
    entries: Vec<Entry<T>>,
    asking_in_a_row: usize,
}

impl<T> Default for Waiting<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            asking_in_a_row: 0,
        }
    }
}

/// A Group's first waiting message, which is the only one it can offer.
struct Head {
    index: usize,
    at: DateTime<Utc>,
    /// When the oldest message was sent that still waits for an answer.
    asked: Option<DateTime<Utc>>,
}

impl<T> Waiting<T> {
    pub fn push(&mut self, entry: Entry<T>) {
        self.entries.push(entry);
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether any message here is a copy of one to the user.
    pub fn has_copies(&self) -> bool {
        self.entries.iter().any(|entry| entry.kind.is_copy())
    }

    pub fn is_full(&self) -> bool {
        self.entries.len() >= CAPACITY
    }

    /// The Groups with a question here, to check which ones still wait for an answer.
    pub fn asking_groups(&self) -> HashSet<String> {
        self.entries
            .iter()
            .filter(|entry| entry.kind == Kind::Question)
            .map(|entry| entry.group_id.clone())
            .collect()
    }

    /// From now on reads this Group's questions that are not in `open` as
    /// ordinary messages. Once answered or withdrawn, a question stays closed.
    pub fn settle(&mut self, group_id: &str, open: &HashSet<String>) {
        for entry in &mut self.entries {
            if entry.kind == Kind::Question
                && entry.group_id == group_id
                && !open.contains(&entry.event_id)
            {
                entry.kind = Kind::Message;
            }
        }
    }

    /// Takes the message to hand over next.
    pub fn next(&mut self) -> Option<T> {
        // Without copies to put in order, requests to Chet stay as they came.
        if !self.has_copies() {
            self.asking_in_a_row = 0;
            return (!self.entries.is_empty()).then(|| self.entries.remove(0).work);
        }
        let mut heads = HashMap::<&str, Head>::new();
        for (index, entry) in self.entries.iter().enumerate() {
            let asks = entry.kind != Kind::Message;
            let head = heads.entry(&entry.group_id).or_insert(Head {
                index,
                at: entry.at,
                asked: None,
            });
            if asks && head.asked.is_none_or(|asked| entry.at < asked) {
                head.asked = Some(entry.at);
            }
        }
        let longest_waiting = |asking: bool| {
            heads
                .values()
                .filter(|head| head.asked.is_some() == asking)
                .min_by_key(|head| (head.asked.unwrap_or(head.at), head.index))
                .map(|head| head.index)
        };
        let (asking, other) = (longest_waiting(true), longest_waiting(false));
        let index = match (asking, other) {
            (Some(_), Some(other)) if self.asking_in_a_row >= MAX_ASKING_IN_A_ROW => {
                self.asking_in_a_row = 0;
                other
            }
            (Some(asking), _) => {
                self.asking_in_a_row += 1;
                asking
            }
            (None, other) => {
                self.asking_in_a_row = 0;
                other?
            }
        };
        Some(self.entries.remove(index).work)
    }

    /// Takes the message to try while Chet's turns fail. One that fails is not
    /// handed over again, so it is an ordinary copy if a Group can offer one,
    /// then a question, which stays open for the user, then a request to Chet.
    pub fn next_trial(&mut self) -> Option<T> {
        let mut offered = HashSet::new();
        let (index, _) = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| offered.insert(entry.group_id.as_str()))
            .min_by_key(|(index, entry)| (Reverse(entry.kind), entry.at, *index))?;
        let group = &self.entries[index].group_id;
        let asks = |entry: &Entry<T>| entry.group_id == *group && entry.kind != Kind::Message;
        // It counts as a turn of its Group, as in `next`.
        self.asking_in_a_row = if self.entries.iter().any(asks) {
            self.asking_in_a_row + 1
        } else {
            0
        };
        Some(self.entries.remove(index).work)
    }

    /// Takes out the copies that unattended mode no longer covers. Nothing waits
    /// for them, so they leave from behind others as well.
    pub fn withdraw(&mut self, covered: impl Fn(DateTime<Utc>) -> bool) -> Vec<T> {
        let withdrawn = |entry: &mut Entry<T>| entry.kind.is_copy() && !covered(entry.at);
        let entries = self.entries.extract_if(.., withdrawn);
        entries.map(|entry| entry.work).collect()
    }

    /// Whether the user asked Chet something from a Group.
    pub fn user_asks(&self) -> bool {
        self.entries.iter().any(|entry| entry.kind == Kind::User)
    }

    /// Takes what the user asked, even from behind others of its Group. Chet
    /// gets the Group's latest messages with it.
    pub fn next_from_user(&mut self) -> Option<T> {
        let own = |entry: &Entry<T>| entry.kind == Kind::User;
        let index = self.entries.iter().position(own)?;
        Some(self.entries.remove(index).work)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages in the order they arrive: `A4` is Group A's message sent in
    /// second 4, `A4?` a question, `A4!` an agent's request to Chet and `A4@`
    /// the user's.
    fn waiting(words: &str) -> Waiting<String> {
        let mut waiting = Waiting::default();
        add(&mut waiting, words);
        waiting
    }

    fn add(waiting: &mut Waiting<String>, words: &str) {
        for word in words.split_whitespace() {
            let name = word.trim_end_matches(['?', '!', '@']);
            waiting.push(Entry {
                group_id: name[..1].into(),
                event_id: name.into(),
                kind: match &word[name.len()..] {
                    "?" => Kind::Question,
                    "!" => Kind::Direct,
                    "@" => Kind::User,
                    _ => Kind::Message,
                },
                at: DateTime::from_timestamp(name[1..].parse().expect("second"), 0).expect("time"),
                work: name.into(),
            });
        }
    }

    /// The next message once the questions in `closed` are answered.
    fn next(waiting: &mut Waiting<String>, closed: &str) -> Option<String> {
        for group in waiting.asking_groups() {
            let ids = waiting.entries.iter().map(|entry| entry.event_id.clone());
            let open = ids.filter(|id| !closed.split(' ').any(|closed| closed == id));
            let open = open.collect();
            waiting.settle(&group, &open);
        }
        waiting.next()
    }

    /// Reads everything that waits.
    fn read(waiting: &mut Waiting<String>, closed: &str) -> String {
        std::iter::from_fn(|| next(waiting, closed))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[track_caller]
    fn check(words: &str, closed: &str, expected: &str) {
        let mut waiting = waiting(words);
        assert_eq!(read(&mut waiting, closed), expected);
        assert!(waiting.is_empty());
    }

    #[test]
    fn the_oldest_question_goes_first_and_nothing_overtakes_within_its_group() {
        check("A1 B2 C3 D4?", "", "D4 A1 B2 C3");
        // A1 is older than B2, but B asked before A did.
        check("A1 B2? C3 A4?", "", "B2 A1 A4 C3");
        // A withdrawal is read before the question that follows it.
        check("A1 B2 C3 C4? C5", "", "C3 C4 A1 B2 C5");
    }

    #[test]
    fn a_group_without_a_question_gets_a_turn_after_three_for_the_others() {
        check(
            "A1? B2? C3? D4? E5? F6? G7? H8 I9",
            "",
            "A1 B2 C3 H8 D4 E5 F6 I9 G7",
        );
        // Ordinary messages read on the way to a question count too.
        check("A1 A2 A3 A4? B5", "", "A1 A2 A3 B5 A4");
        // The turn is due even when the ordinary message came after the third.
        let mut waiting = waiting("A1? B2? C3? D4?");
        for expected in ["A1", "B2", "C3"] {
            assert_eq!(next(&mut waiting, "").as_deref(), Some(expected));
        }
        add(&mut waiting, "E5");
        assert_eq!(read(&mut waiting, ""), "E5 D4");
    }

    #[test]
    fn questions_alone_are_read_without_a_pause() {
        let words = (0..40).map(|n| format!("{}{n}?", char::from(b'A' + n)));
        let words = words.collect::<Vec<_>>().join(" ");
        check(&words, "", &words.replace('?', ""));
    }

    #[test]
    fn a_closed_question_is_still_read_but_lifts_nothing() {
        check("A1? B2 C3?", "", "A1 C3 B2");
        check("A1? B2 C3?", "A1", "C3 A1 B2");
        // Another open question of the same Group keeps the Group in front, by its own time.
        check("A1? A2? B3? C4", "A1", "A1 A2 B3 C4");
        check("A1? B2? A3?", "A1", "B2 A1 A3");
    }

    #[test]
    fn a_copied_group_keeps_the_ids_of_its_questions_but_not_their_answers() {
        // B is a copy of A made while A1 was open. The user answered it in A only.
        let mut waiting = waiting("A1? C2 B3?");
        waiting.settle("A", &HashSet::new());
        waiting.settle("B", &HashSet::from(["A1".into(), "B3".into()]));
        assert_eq!(waiting.asking_groups(), HashSet::from(["B".into()]));
        assert_eq!(waiting.next().as_deref(), Some("B3"));
        assert_eq!(waiting.next().as_deref(), Some("A1"));
    }

    #[test]
    fn each_turn_looks_again_at_what_is_open() {
        let mut waiting = waiting("A1? B2? C3? D4");
        assert_eq!(next(&mut waiting, "").as_deref(), Some("A1"));
        // The user answers B2 while Chet reads A1.
        assert_eq!(read(&mut waiting, "B2"), "C3 B2 D4");
    }

    #[test]
    fn a_request_to_chet_goes_first_among_copies_and_alone_stays_as_it_came() {
        check("A1 B2! C3?", "", "B2 C3 A1");
        check("A9! B8! C7!", "", "A9 B8 C7");
    }

    #[test]
    fn a_clock_that_steps_back_never_reorders_a_group_and_a_tie_goes_to_the_first() {
        check("A9 A3? B5?", "", "A9 A3 B5");
        check("B5? A5?", "", "B5 A5");
        check("A5 B5", "", "A5 B5");
    }

    #[test]
    fn a_trial_risks_an_ordinary_message_first_and_overtakes_nothing_in_its_group() {
        // Each Group offers only its first. C's question waits behind C4.
        let mut waiting = waiting("A3? B1! C4 C2? D5 E6?");
        let tried = std::iter::from_fn(|| waiting.next_trial());
        assert_eq!(tried.collect::<Vec<_>>().join(" "), "C4 D5 C2 A3 E6 B1");
    }

    #[test]
    fn a_trial_counts_as_a_turn_of_its_group() {
        // E does not ask, so its trial is the turn that was due.
        let mut waiting = waiting("A1? B2? C3? D4? E5 F6");
        for expected in ["A1", "B2", "C3"] {
            assert_eq!(waiting.next().as_deref(), Some(expected));
        }
        assert_eq!(waiting.next_trial().as_deref(), Some("E5"));
        assert_eq!(waiting.next().as_deref(), Some("D4"));
    }

    #[test]
    fn a_trial_of_a_question_does_not_postpone_a_group_that_does_not_ask() {
        let mut waiting = waiting("A1? B2? C3? D4? E5? F6?");
        assert_eq!(waiting.next().as_deref(), Some("A1"));
        assert_eq!(waiting.next().as_deref(), Some("B2"));
        assert_eq!(waiting.next_trial().as_deref(), Some("C3"));
        add(&mut waiting, "G7");
        assert_eq!(read(&mut waiting, ""), "G7 D4 E5 F6");
    }

    #[test]
    fn copies_no_longer_covered_leave_the_requests_to_chet_behind() {
        let mut waiting = waiting("A1! A2 B3? A4! C5 C6? A7@");
        // The mode was turned on again in second 5.
        let since = DateTime::from_timestamp(5, 0).expect("time");
        assert_eq!(waiting.withdraw(|sent| sent >= since), ["A2", "B3"]);
        assert!(waiting.has_copies());
        assert_eq!(waiting.withdraw(|_| false), ["C5", "C6"]);
        assert!(!waiting.has_copies());
        assert_eq!(read(&mut waiting, ""), "A1 A4 A7");
    }

    #[test]
    fn what_the_user_asks_waits_behind_nobody() {
        let mut waiting = waiting("A1 A2@ B3! A4@ C5?");
        assert!(waiting.user_asks());
        assert_eq!(waiting.next_from_user().as_deref(), Some("A2"));
        assert_eq!(waiting.next_from_user().as_deref(), Some("A4"));
        assert!(!waiting.user_asks());
        assert_eq!(read(&mut waiting, ""), "B3 C5 A1");
    }

    #[test]
    fn a_question_that_was_answered_is_tried_like_an_ordinary_message() {
        let mut waiting = waiting("A1? B2? C3?");
        waiting.settle("B", &HashSet::new());
        assert_eq!(waiting.next_trial().as_deref(), Some("B2"));
        // Once Chet completes a turn, the usual order goes on.
        assert_eq!(read(&mut waiting, ""), "A1 C3");
    }

    #[test]
    fn the_queue_is_full_at_its_capacity() {
        let mut waiting = Waiting::default();
        for _ in 0..CAPACITY {
            assert!(!waiting.is_full());
            add(&mut waiting, "A1");
        }
        assert!(waiting.is_full());
        next(&mut waiting, "");
        assert!(!waiting.is_full());
    }
}
