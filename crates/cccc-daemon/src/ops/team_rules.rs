//! A running session receives the Group's team rules (the coordination brief's
//! `constraints`) when it starts and whenever it reads them itself. A rule added
//! later would otherwise reach it only after a restart. When a committed context
//! write changes the rules, the daemon advances the Group's rules generation, and
//! the next delivery to a session that was not told about that generation carries
//! one line pointing to the current rules. The line never quotes them.
//!
//! The daemon records the generation a session starts with when the session
//! joins, attaches or is restored, otherwise at its first delivery; a change made
//! before that record is not reported. A notice counts once the delivery carrying
//! it is accepted. One record is kept per member of each Group: another session
//! registration of that member, or the member recreated under the same id,
//! starts its own, while the same registration keeps its record when it changes
//! directory, since rules belong to the Group. Generations and records live in daemon memory, so
//! a daemon restart clears both and recording starts again.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use cccc_contracts::Actor;
use cccc_core::HomeLayout;

/// Home and Group.
type GroupKey = (PathBuf, String);
/// Home, Group and member.
type MemberKey = (PathBuf, String, String);

struct Recorded {
    session: String,
    told: u64,
}

#[derive(Default)]
struct State {
    generations: HashMap<GroupKey, u64>,
    records: HashMap<MemberKey, Recorded>,
}

impl State {
    fn generation(&self, home: &HomeLayout, group_id: &str) -> u64 {
        self.generations
            .get(&(home.root().to_path_buf(), group_id.to_owned()))
            .copied()
            .unwrap_or(0)
    }
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn member_key(home: &HomeLayout, group_id: &str, actor: &Actor) -> MemberKey {
    (home.root().to_path_buf(), group_id.into(), actor.id.clone())
}

/// A transport's session, qualified by the actor's generation so that an actor
/// recreated under the same id starts from its own record.
fn session_of(actor: &Actor, session: &str) -> String {
    format!(
        "{}\u{0}{session}",
        cccc_core::actors::generation_identity(actor)
    )
}

/// Current baseline for a daemon-launched member, including a retained one.
pub(crate) fn generation(home: &HomeLayout, group_id: &str) -> u64 {
    state().generation(home, group_id)
}

/// A committed context write changed the Group's team rules.
pub(crate) fn changed(home: &HomeLayout, group_id: &str) {
    let mut state = state();
    let generation = state
        .generations
        .entry((home.root().to_path_buf(), group_id.into()))
        .or_default();
    *generation = generation.saturating_add(1);
}

/// Records the generation a session starts with. The same session keeps its
/// earlier record, so a repeated attach does not hide a change; another
/// session replaces it.
pub(crate) fn record(home: &HomeLayout, group_id: &str, actor: &Actor, session: &str) {
    let session = session_of(actor, session);
    let mut state = state();
    let told = state.generation(home, group_id);
    let key = member_key(home, group_id, actor);
    if state
        .records
        .get(&key)
        .is_some_and(|recorded| recorded.session == session)
    {
        return;
    }
    state.records.insert(key, Recorded { session, told });
}

/// A team-rules notice not yet delivered to a session.
pub(crate) struct Pending {
    key: MemberKey,
    session: String,
    generation: u64,
}

/// Whether this session has a team-rules change it was not told about. A
/// session without a record is recorded now and reports nothing until a later
/// change.
pub(crate) fn check(
    home: &HomeLayout,
    group_id: &str,
    actor: &Actor,
    session: &str,
) -> Option<Pending> {
    let session = session_of(actor, session);
    let mut state = state();
    let generation = state.generation(home, group_id);
    let key = member_key(home, group_id, actor);
    match state.records.get(&key) {
        Some(recorded) if recorded.session == session => {
            (recorded.told < generation).then_some(Pending {
                key,
                session,
                generation,
            })
        }
        _ => {
            state.records.insert(
                key,
                Recorded {
                    session,
                    told: generation,
                },
            );
            None
        }
    }
}

fn read_call(group_id: &str) -> String {
    format!(
        "cccc_coordination({})",
        serde_json::json!({"action": "get", "group_id": group_id})
    )
}

pub(crate) fn delivery_line(group_id: &str) -> String {
    format!(
        "[cccc] TEAM RULES CHANGED since CCCC began monitoring them for this session. Read the current team rules with {} before acting.",
        read_call(group_id)
    )
}

impl Pending {
    /// Appended to a delivery that carries the message text.
    pub(crate) fn delivery_line(&self) -> String {
        delivery_line(&self.key.1)
    }

    /// The form for a notification with a small size budget.
    pub(crate) fn short_line(&self) -> String {
        format!(
            "[CCCC] Team rules changed; read them with {} before acting.",
            read_call(&self.key.1)
        )
    }

    /// Call once the delivery carrying a line was accepted; until then the
    /// notice is offered again. A later change is still reported, and an earlier
    /// delivery accepted after this one does not move the record back.
    pub(crate) fn delivered(self) {
        let mut state = state();
        if let Some(recorded) = state
            .records
            .get_mut(&self.key)
            .filter(|recorded| recorded.session == self.session)
        {
            recorded.told = recorded.told.max(self.generation);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _temp: tempfile::TempDir,
        home: HomeLayout,
        actor: Actor,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().expect("temporary home");
            let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
            let mut actor = Actor::new("peer");
            actor.generation = "gen-1".into();
            Self {
                _temp: temp,
                home,
                actor,
            }
        }

        fn check(&self, group_id: &str, session: &str) -> Option<Pending> {
            check(&self.home, group_id, &self.actor, session)
        }
    }

    #[test]
    fn a_session_hears_once_about_rules_changed_after_monitoring_started() {
        let fx = Fixture::new();
        changed(&fx.home, "g1");
        assert!(fx.check("g1", "s").is_none(), "monitoring starts silently");
        assert!(fx.check("g1", "s").is_none());

        changed(&fx.home, "g1");
        changed(&fx.home, "g1");
        let pending = fx.check("g1", "s").expect("one notice for both changes");
        let call = r#"cccc_coordination({"action":"get","group_id":"g1"})"#;
        assert!(
            pending
                .delivery_line()
                .starts_with("[cccc] TEAM RULES CHANGED")
                && pending.delivery_line().contains(call)
                && pending.short_line().contains(call),
            "{}",
            pending.short_line()
        );
        // Not accepted yet: offered again.
        assert!(fx.check("g1", "s").is_some());
        pending.delivered();
        assert!(fx.check("g1", "s").is_none());

        changed(&fx.home, "g1");
        assert!(fx.check("g1", "s").is_some(), "a later change is reported");
    }

    #[test]
    fn an_earlier_acceptance_does_not_move_the_record_back() {
        let fx = Fixture::new();
        assert!(fx.check("g1", "s").is_none());
        changed(&fx.home, "g1");
        let older = fx.check("g1", "s").expect("first change");
        changed(&fx.home, "g1");
        let newer = fx.check("g1", "s").expect("second change");
        newer.delivered();
        older.delivered();
        assert!(fx.check("g1", "s").is_none());
    }

    #[test]
    fn groups_sessions_and_recreated_members_keep_their_own_records() {
        let fx = Fixture::new();
        assert!(fx.check("g1", "s").is_none());
        assert!(fx.check("g2", "s").is_none());
        changed(&fx.home, "g1");
        assert!(fx.check("g2", "s").is_none(), "another Group's rules");
        assert!(fx.check("g1", "s").is_some());

        // Another session of the member starts monitoring again.
        assert!(fx.check("g1", "other").is_none());
        changed(&fx.home, "g1");
        let pending = fx.check("g1", "other").expect("the new session hears it");
        // A notice for a replaced session does not count for the new one.
        let stale = Pending {
            key: pending.key.clone(),
            session: "replaced".into(),
            generation: pending.generation,
        };
        stale.delivered();
        assert!(fx.check("g1", "other").is_some());

        // A member recreated under the same id starts monitoring again.
        let mut recreated = fx.actor.clone();
        recreated.generation = "gen-2".into();
        assert!(check(&fx.home, "g1", &recreated, "other").is_none());
    }
}
