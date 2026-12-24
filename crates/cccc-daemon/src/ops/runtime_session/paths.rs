//! A member's first runtime keeps its historical file. Other runtimes use
//! stable, separate files. Merely observing a member never moves a receipt.
use super::{antigravity, native_acp, path, replaced};
use cccc_contracts::{Actor, ActorRuntime as Runtime};
use cccc_core::{GroupStore, HomeLayout, actors::generation_identity, fs};
use serde_json::{Map, Value};
use std::{
    io,
    path::{Path, PathBuf},
};

type Document = Map<String, Value>;
const SHARED: [Runtime; 6] = [
    Runtime::Codex,
    Runtime::Claude,
    Runtime::Grok,
    Runtime::Pi,
    Runtime::Opencode,
    Runtime::Kilo,
];

fn separate(primary: &Path, runtime: Runtime) -> PathBuf {
    primary
        .with_file_name("by_runtime")
        .join(runtime.wire_name())
        .join(primary.file_name().expect("member receipt filename"))
}

pub(crate) fn read_file(file: &Path) -> io::Result<Option<Document>> {
    match fs::read_json(file) {
        Ok(doc) => Ok(Some(doc)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn stored_actor(home: &HomeLayout, group: &str, id: &str) -> io::Result<Option<Actor>> {
    Ok(GroupStore::new(home.clone())?
        .load(group)?
        .actors
        .into_iter()
        .find(|a| a.id == id))
}

fn generation(
    home: &HomeLayout,
    group: &str,
    id: &str,
    known: Option<&Actor>,
) -> io::Result<String> {
    if let Some(actor) = known {
        return Ok(generation_identity(actor));
    }
    stored_actor(home, group, id)?
        .as_ref()
        .map(generation_identity)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "member no longer exists"))
}

pub(crate) struct Slot {
    pub path: PathBuf,
    pub document: Option<Document>,
    pub acp: Option<Runtime>,
    // Only the six shared-file runtimes have a secondary location.
    family: Option<Runtime>,
    split: bool,
}

impl Slot {
    fn primary(path: PathBuf, document: Option<Document>, family: Option<Runtime>) -> Self {
        Self {
            path,
            document,
            acp: None,
            family,
            split: false,
        }
    }

    pub fn remove(&self, home: &HomeLayout, group: &str, actor: &str) -> io::Result<()> {
        if let Some(runtime) = self.family
            && !self.split
        {
            // A downgraded host can have started a newer conversation in the
            // primary file. Do not expose its older sibling after New Session.
            unlink(&separate(&path(home, group, actor)?, runtime))?;
        }
        unlink(&self.path)
    }

    pub fn save(
        &self,
        home: &HomeLayout,
        group: &str,
        id: &str,
        mut doc: Document,
        note: bool,
    ) -> io::Result<()> {
        if self.split {
            doc.insert(
                "actor_generation".into(),
                generation(home, group, id, None)?.into(),
            );
            doc.insert("actor_id".into(), id.into());
            doc.insert("group_id".into(), group.into());
        }
        if note && self.document.is_some() {
            replaced::write_recorded(&self.path, Value::Object(doc))
        } else {
            fs::write_json(&self.path, &doc)
        }
    }
}

pub(crate) fn slot(
    home: &HomeLayout,
    group: &str,
    id: &str,
    runtime: Runtime,
    known: Option<&Actor>,
) -> io::Result<Slot> {
    let primary = path(home, group, id)?;
    let shared = read_file(&primary)?;
    if let Some(doc) = &shared {
        let holder = doc
            .get("runtime")
            .and_then(Value::as_str)
            .filter(|name| SHARED.iter().any(|r| r.wire_name() == *name))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid runtime session receipt",
                )
            })?;
        if holder == runtime.wire_name() {
            return Ok(Slot::primary(primary, shared, Some(runtime)));
        }
    }
    let file = separate(&primary, runtime);
    let mut secondary = read_file(&file)?;
    if let Some(doc) = &secondary {
        let matches =
            |key: &str, expected: &str| doc.get(key).and_then(Value::as_str) == Some(expected);
        if !matches("group_id", group)
            || !matches("actor_id", id)
            || !matches("runtime", runtime.wire_name())
            || doc
                .get("actor_generation")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid member session binding",
            ));
        }
        if !matches("actor_generation", &generation(home, group, id, known)?) {
            // An older installation may have removed and re-created this ID.
            secondary = None;
        }
    }
    if shared.is_none() && secondary.is_none() {
        return Ok(Slot::primary(primary, None, Some(runtime)));
    }
    Ok(Slot {
        path: file,
        document: secondary,
        acp: None,
        family: Some(runtime),
        split: true,
    })
}

pub(super) fn selected(
    home: &HomeLayout,
    group: &str,
    id: &str,
    known: Option<&Actor>,
) -> io::Result<Slot> {
    let stored;
    let actor = if let Some(a) = known {
        Some(a)
    } else {
        stored = stored_actor(home, group, id)?;
        stored.as_ref()
    };
    let terminal = if let Some(actor) = actor {
        let effective = super::super::actor_profile_runtime::resolve(home, actor)
            .map_err(|error| io::Error::other(error.message))?;
        let rt = effective.runtime;
        if SHARED.contains(&rt) {
            return slot(home, group, id, rt, Some(actor));
        }
        if super::super::actor_runtime::uses_acp_launch(&effective) {
            let file = if rt == Runtime::Antigravity {
                antigravity::receipt_path(home, group, id)?
            } else {
                native_acp::receipt_path(home, group, id, rt)?
            };
            return Ok(Slot {
                document: read_file(&file)?,
                path: file,
                acp: Some(rt),
                family: None,
                split: false,
            });
        }
        if rt == Runtime::Omp {
            let file = super::omp::receipt_path(home, group, id)?;
            return Ok(Slot::primary(file.clone(), read_file(&file)?, None));
        }
        Some(rt)
    } else {
        None
    };
    let file = path(home, group, id)?;
    let document = read_file(&file)?;
    // A plain terminal can have metadata of its own. Never select another
    // runtime's conversation when clearing or restoring that metadata.
    if let Some(rt) = terminal
        && document
            .as_ref()
            .and_then(|d| d.get("runtime"))
            .is_some_and(|name| name.as_str() != Some(rt.wire_name()))
    {
        return Ok(Slot::primary(separate(&file, rt), None, None));
    }
    Ok(Slot::primary(file, document, None))
}

pub(crate) fn read(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    runtime: Runtime,
) -> io::Result<Option<Document>> {
    Ok(slot(home, group, actor, runtime, None)?.document)
}
pub(crate) fn write(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    runtime: Runtime,
    document: &Document,
) -> io::Result<()> {
    slot(home, group, actor, runtime, None)?.save(home, group, actor, document.clone(), false)
}
pub(crate) fn write_recorded(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    runtime: Runtime,
    document: Document,
) -> io::Result<()> {
    slot(home, group, actor, runtime, None)?.save(home, group, actor, document, true)
}
fn unlink(p: &Path) -> io::Result<()> {
    match std::fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
pub(crate) fn retire_all(home: &HomeLayout, group: &str, actor: &str) -> io::Result<()> {
    let primary = path(home, group, actor)?;
    unlink(&super::omp::receipt_path(home, group, actor)?)?;
    for runtime in SHARED {
        unlink(&separate(&primary, runtime))?;
    }
    unlink(&primary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::actors;
    use serde_json::json;

    fn fixture() -> (tempfile::TempDir, HomeLayout, String) {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("per member history", "").expect("create");
        let mut actor = Actor::new("worker");
        actor.runtime = Runtime::Opencode;
        actors::add(&mut group, actor).expect("add");
        store.save(&group).expect("save");
        (temp, home, group.group_id)
    }

    fn saved(rt: Runtime, id: &str) -> Document {
        serde_json::from_value(
            json!({"v":2,"runtime":rt,"status":"usable","provider_session_id":id}),
        )
        .expect("receipt")
    }

    #[test]
    fn a_plain_terminal_leaves_another_runtimes_conversation_alone() {
        let (_temp, h, g) = fixture();
        cccc_core::profiles::ProfileStore::new(h.clone())
            .expect("profiles")
            .upsert(
                json!({"id":"linked","runtime":"custom","command":["sh"]})
                    .as_object()
                    .expect("profile")
                    .clone(),
                None,
            )
            .expect("terminal profile");
        let mut actor = Actor::new("worker");
        actor.runtime = Runtime::Codex;
        actor.profile_id = "linked".into();
        let primary = path(&h, &g, "worker").expect("path");
        let codex = saved(Runtime::Codex, "one");
        fs::write_json(&primary, &codex).expect("managed conversation");
        let slot = selected(&h, &g, "worker", Some(&actor)).expect("plain terminal");
        assert_eq!(slot.path, separate(&primary, Runtime::Custom));
        assert!(slot.document.is_none());
        slot.remove(&h, &g, "worker").expect("new terminal session");
        assert_eq!(read_file(&primary).expect("preserved"), Some(codex));
    }

    #[test]
    fn switching_leaves_the_first_file_and_new_session_only_clears_the_selected_runtime() {
        let (_temp, h, g) = fixture();
        let file = path(&h, &g, "worker").expect("path");
        let before = saved(Runtime::Codex, "one");
        fs::write_json(&file, &before).expect("legacy record");
        let bytes = std::fs::read(&file).expect("old bytes");
        assert!(
            read(&h, &g, "worker", Runtime::Opencode)
                .expect("observe")
                .is_none()
        );
        assert!(!file.with_file_name("by_runtime").exists());
        write_recorded(
            &h,
            &g,
            "worker",
            Runtime::Opencode,
            saved(Runtime::Opencode, "two"),
        )
        .expect("second runtime");
        let snapshot = super::super::snapshot(&h, &g, "worker")
            .expect("snapshot")
            .expect("selected receipt");
        assert_eq!(snapshot["provider_session_id"], "two");
        assert!(snapshot.contains_key("actor_generation"));
        assert_eq!(std::fs::read(&file).expect("primary"), bytes);
        super::super::remove(&h, &g, "worker").expect("new conversation");
        assert!(
            read(&h, &g, "worker", Runtime::Opencode)
                .expect("read")
                .is_none()
        );
        assert_eq!(
            read(&h, &g, "worker", Runtime::Codex).expect("first"),
            Some(before)
        );
        super::super::restore_snapshot(&h, &g, "worker", Some(&snapshot)).expect("rollback");
        assert_eq!(
            read(&h, &g, "worker", Runtime::Opencode).expect("restored"),
            Some(snapshot)
        );
        retire_all(&h, &g, "worker").expect("retire");
        assert!(!file.exists() && !separate(&file, Runtime::Opencode).exists());
    }

    #[test]
    fn a_conversation_started_after_downgrade_takes_precedence_and_cannot_resurrect_its_sibling() {
        let (_temp, h, g) = fixture();
        let shared = path(&h, &g, "worker").expect("path");
        fs::write_json(&shared, &saved(Runtime::Pi, "first")).expect("primary");
        write(
            &h,
            &g,
            "worker",
            Runtime::Opencode,
            &saved(Runtime::Opencode, "older"),
        )
        .expect("other");
        let replacement = saved(Runtime::Opencode, "later");
        fs::write_json(&shared, &replacement).expect("old host wrote to primary");
        assert_eq!(
            read(&h, &g, "worker", Runtime::Opencode).expect("read"),
            Some(replacement)
        );
        super::super::remove(&h, &g, "worker").expect("new conversation");
        assert!(
            read(&h, &g, "worker", Runtime::Opencode)
                .expect("both gone")
                .is_none()
        );
    }

    #[test]
    fn a_replacement_member_cannot_use_a_previous_generations_separate_file() {
        let (_temp, h, g) = fixture();
        let store = GroupStore::new(h.clone()).expect("store");
        write(
            &h,
            &g,
            "worker",
            Runtime::Codex,
            &saved(Runtime::Codex, "first"),
        )
        .expect("primary");
        write(
            &h,
            &g,
            "worker",
            Runtime::Opencode,
            &saved(Runtime::Opencode, "other"),
        )
        .expect("separate");
        let mut group = store.load(&g).expect("read group");
        group.actors[0].generation = "new-owner".into();
        store.save(&group).expect("replacement member");
        assert!(
            read(&h, &g, "worker", Runtime::Opencode)
                .expect("new member")
                .is_none()
        );
        write_recorded(
            &h,
            &g,
            "worker",
            Runtime::Opencode,
            saved(Runtime::Opencode, "replacement"),
        )
        .expect("save");
        let doc = read(&h, &g, "worker", Runtime::Opencode)
            .expect("read")
            .expect("present");
        assert_eq!(doc["actor_generation"], "new-owner");
        assert!(!doc.contains_key("replaced"));
    }

    #[test]
    fn malformed_primary_or_wrongly_bound_secondary_is_not_absence() {
        let (_temp, h, g) = fixture();
        let shared = path(&h, &g, "worker").expect("path");
        fs::write_json(&shared, &json!({})).expect("broken binding");
        assert!(read(&h, &g, "worker", Runtime::Pi).is_err());
        fs::write_json(&shared, &saved(Runtime::Opencode, "primary")).expect("other");
        fs::write_json(
            &separate(&shared, Runtime::Pi),
            &saved(Runtime::Pi, "foreign"),
        )
        .expect("no owner");
        assert!(read(&h, &g, "worker", Runtime::Pi).is_err());
        std::fs::write(&shared, b"[").expect("partial record");
        assert!(read(&h, &g, "worker", Runtime::Opencode).is_err());
    }
}
