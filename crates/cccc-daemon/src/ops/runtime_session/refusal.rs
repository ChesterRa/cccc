//! Why a member's saved conversation refused its last start. The member
//! listing shows the reason while the member's settings and that runtime's
//! record are as they were then, without rereading launch files. Private
//! values are not read for the listing: changing them, or a start that is no
//! longer refused, clears the note. A note lives only in this daemon; the next
//! start or delivery that is refused notes it again.
use super::{decision::Conflict, paths};
use cccc_contracts::Actor;
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub(super) const FIELD: &str = "runtime_session_refused_reason";

struct Note {
    conflict: Conflict,
    settings: String,
    record: String,
}

fn notes() -> &'static Mutex<HashMap<(String, String), Note>> {
    static NOTES: OnceLock<Mutex<HashMap<(String, String), Note>>> = OnceLock::new();
    NOTES.get_or_init(Mutex::default)
}

fn digest(value: &Value) -> String {
    format!("{:x}", Sha256::digest(value.to_string().as_bytes()))
}

/// The settings a start reads, with its Profile's current revision and the
/// project it works in. Its creation time keeps a note from a removed member
/// off one re-created under its name. `None` when its Profile is unreadable.
fn settings(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> Option<String> {
    let actor = crate::ops::actor_profile_runtime::resolve(home, actor).ok()?;
    let scope = if actor.default_scope_key.is_empty() {
        &group.active_scope_key
    } else {
        &actor.default_scope_key
    };
    Some(digest(&json!([
        actor.created_at,
        actor.runtime,
        actor.runtime_mode,
        actor.runner,
        actor.command,
        actor.env,
        scope,
        actor.profile_id,
        actor.profile_scope,
        actor.profile_owner,
        actor.profile_revision_applied,
    ])))
}

fn record(document: Option<&Map<String, Value>>) -> String {
    digest(&document.map_or(Value::Null, |document| Value::Object(document.clone())))
}

/// Note that starting the stored member `actor_id` was refused. Only a start
/// of the settings the group stores is noted: a runtime switch refused before
/// it commits leaves the member as it was.
pub(crate) fn note(home: &HomeLayout, group: &GroupDoc, actor_id: &str, conflict: Conflict) {
    let Some(mut actor) = group
        .actors
        .iter()
        .find(|actor| actor.id == actor_id)
        .cloned()
    else {
        return;
    };
    actor.normalize_runtime_constraints();
    let (Some(settings), Ok(slot)) = (
        settings(home, group, &actor),
        paths::selected(home, &group.group_id, actor_id, Some(&actor)),
    ) else {
        return clear(&group.group_id, actor_id);
    };
    let note = Note {
        conflict,
        settings,
        record: record(slot.document.as_ref()),
    };
    if let Ok(mut notes) = notes().lock() {
        notes.insert((group.group_id.clone(), actor_id.to_owned()), note);
    }
}

/// Forget the member's refusal: its private values changed, or a start of it
/// is no longer refused.
pub(crate) fn clear(group_id: &str, actor_id: &str) {
    if let Ok(mut notes) = notes().lock() {
        notes.remove(&(group_id.to_owned(), actor_id.to_owned()));
    }
}

/// The reason the listed member's last start was refused, while it applies.
pub(super) fn reason(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    document: Option<&Map<String, Value>>,
) -> Value {
    let Some((conflict, settings, saved)) = notes().lock().ok().and_then(|notes| {
        notes
            .get(&(group.group_id.clone(), actor.id.clone()))
            .map(|note| (note.conflict, note.settings.clone(), note.record.clone()))
    }) else {
        return Value::Null;
    };
    // Resolving the Profile reads a file: not while holding the notes.
    if saved == record(document) && self::settings(home, group, actor).as_ref() == Some(&settings) {
        json!(conflict.reason())
    } else {
        Value::Null
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::ActorRuntime;
    use cccc_core::GroupStore;

    #[test]
    fn a_refusal_is_listed_only_while_the_settings_and_the_record_it_refused_stay() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("refused start", "").expect("group");
        let mut actor = Actor::new("peer");
        actor.runtime = ActorRuntime::Claude;
        actor.command = vec!["claude".into()];
        cccc_core::actors::add(&mut group, actor).expect("member");
        store.save(&group).expect("save");
        let saved = Map::from_iter([
            ("runtime".to_owned(), json!("claude")),
            ("provider_session_id".to_owned(), json!("saved")),
        ]);
        paths::write(&home, &group.group_id, "peer", ActorRuntime::Claude, &saved)
            .expect("saved record");
        let listed = |group: &GroupDoc| {
            let actor = group
                .actors
                .iter()
                .find(|a| a.id == "peer")
                .expect("member");
            super::super::listed_actor_fields(&home, group, actor)[FIELD].clone()
        };
        assert_eq!(listed(&group), Value::Null, "nothing refused yet");

        note(&home, &group, "peer", Conflict::Address);
        assert_eq!(listed(&group), json!("resume_address"));

        // A changed setting hides it; changing it back shows it again.
        let mut changed = group.clone();
        changed.actors[0]
            .env
            .insert("ANTHROPIC_BASE_URL".into(), "https://b".into());
        assert_eq!(listed(&changed), Value::Null);
        assert_eq!(listed(&group), json!("resume_address"));

        // So does the project a member without its own scope works in.
        let mut moved = group.clone();
        moved.active_scope_key = "s_elsewhere".into();
        assert_eq!(listed(&moved), Value::Null);

        // A member re-created under the same name starts without it.
        let mut recreated = group.clone();
        recreated.actors[0].created_at = "2026-12-18T00:00:00Z".into();
        assert_eq!(listed(&recreated), Value::Null);

        // Any write to the record it refused: an attempt, a new conversation.
        let mut attempted = saved.clone();
        attempted.insert("last_resume_attempt_id".into(), json!("next"));
        paths::write(
            &home,
            &group.group_id,
            "peer",
            ActorRuntime::Claude,
            &attempted,
        )
        .expect("attempt");
        assert_eq!(listed(&group), Value::Null);

        note(&home, &group, "peer", Conflict::Storage);
        assert_eq!(listed(&group), json!("resume_storage"));
        clear(&group.group_id, "peer");
        assert_eq!(listed(&group), Value::Null, "private values changed");
    }
}
