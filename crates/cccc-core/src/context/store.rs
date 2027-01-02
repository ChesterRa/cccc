use serde_json::{Map, Value};
use std::io;

use super::apply::apply_all;
use super::migration::migrate_legacy_json;
use super::model::{ContextDoc, ContextSyncResult};
use super::yaml_storage::{self, ContextPaths};
use crate::fs::with_exclusive_lock;
use crate::{GroupStore, HomeLayout};

#[derive(Debug, Clone)]
pub struct ContextStore {
    home: HomeLayout,
}

impl ContextStore {
    pub fn new(home: HomeLayout) -> io::Result<Self> {
        home.initialize().map_err(io::Error::other)?;
        Ok(Self { home })
    }

    pub fn load(&self, group_id: &str) -> io::Result<ContextDoc> {
        let paths = self.paths(group_id)?;
        with_exclusive_lock(&paths.lock_file, || {
            migrate_legacy_json(&paths)?;
            yaml_storage::load(&paths)
        })
    }

    /// A narrow snapshot for the Web inbox. Do not load coordination or agent states here.
    pub fn user_task_items(&self, group_id: &str) -> io::Result<Vec<Value>> {
        let paths = self.paths(group_id)?;
        if !paths.tasks_dir.try_exists()? {
            return Ok(Vec::new());
        }
        with_exclusive_lock(&paths.lock_file, || super::user_steps::items(&paths))
    }

    /// Read just this task. Unlike the inbox, its conversation includes
    /// instructions even while a dependency is open.
    pub fn task_instruction_ids(&self, group_id: &str, task_id: &str) -> io::Result<Vec<String>> {
        if !super::is_task_id(task_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid task ID",
            ));
        }
        let paths = self.paths(group_id)?;
        let path = paths.tasks_dir.join(format!("{task_id}.yaml"));
        if !paths.tasks_dir.try_exists()? {
            return Ok(Vec::new());
        }
        with_exclusive_lock(&paths.lock_file, || {
            let mut task = match super::yaml_files::load_task(&path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
                result => result?,
            };
            if super::awaits_user(&task)
                && let Some(ids) = task.remove("user_instructions")
            {
                return Ok(serde_json::from_value(ids)?);
            }
            Ok(Vec::new())
        })
    }

    pub fn load_overview(&self, group_id: &str) -> io::Result<ContextDoc> {
        let paths = self.paths(group_id)?;
        with_exclusive_lock(&paths.lock_file, || {
            migrate_legacy_json(&paths)?;
            yaml_storage::load_overview(&paths)
        })
    }

    pub fn version(&self, document: &ContextDoc) -> io::Result<String> {
        Ok(format!("ctxv:{}", document.revision))
    }

    pub fn tasks_version(&self, document: &ContextDoc) -> String {
        format!("tasksv:{}", document.tasks_revision)
    }

    pub fn sync(
        &self,
        group_id: &str,
        operations: &[Map<String, Value>],
        if_version: Option<&str>,
        by: &str,
        dry_run: bool,
    ) -> io::Result<ContextSyncResult> {
        self.sync_checked(group_id, operations, if_version, by, dry_run, |_, _| Ok(()))
    }

    /// Authorize each operation against the preceding operations' in-memory
    /// result, under the same storage lock. Nothing is persisted on rejection.
    pub fn sync_checked(
        &self,
        group_id: &str,
        operations: &[Map<String, Value>],
        if_version: Option<&str>,
        by: &str,
        dry_run: bool,
        authorize: impl FnMut(&ContextDoc, &Map<String, Value>) -> io::Result<()>,
    ) -> io::Result<ContextSyncResult> {
        let paths = self.paths(group_id)?;
        with_exclusive_lock(&paths.lock_file, || {
            migrate_legacy_json(&paths)?;
            let before = yaml_storage::load(&paths)?;
            let current_version = self.version(&before)?;
            if if_version.is_some_and(|expected| expected != current_version) {
                return Err(io::Error::other("version_conflict"));
            }
            let mut document = before.clone();
            let changes = apply_all(&mut document, operations, by, authorize).map_err(|error| {
                if error
                    .get_ref()
                    .is_some_and(|cause| cause.is::<super::TaskConflict>())
                {
                    error
                } else {
                    io::Error::new(io::ErrorKind::InvalidInput, error)
                }
            })?;
            yaml_storage::touch_updated_at(&mut document);
            let version = if dry_run {
                current_version
            } else {
                let state = yaml_storage::persist_diff(&paths, &before, &document)?;
                document.revision = state.global_rev;
                document.tasks_revision = state.tasks_rev;
                self.version(&document)?
            };
            Ok(ContextSyncResult {
                context: document,
                version,
                changes,
                dry_run,
            })
        })
    }

    /// Keep the constraints in force when a Group takes another's place. The rest of the
    /// brief stays behind, and so do the links to messages the new Group does not have.
    pub fn copy_constraints(&self, from: &str, to: &str) -> io::Result<()> {
        let old = self.paths(from)?;
        let (texts, state) = with_exclusive_lock(&old.lock_file, || {
            migrate_legacy_json(&old)?;
            yaml_storage::load_constraints(&old)
        })?;
        if texts.is_null() {
            return Ok(());
        }
        let paths = self.paths(to)?;
        with_exclusive_lock(&paths.lock_file, || {
            let before = yaml_storage::load(&paths)?;
            let mut document = before.clone();
            let brief = serde_json::json!({"constraints": texts});
            document.coordination.insert("brief".into(), brief);
            document.constraints = state.without_messages();
            yaml_storage::persist_diff(&paths, &before, &document).map(drop)
        })
    }

    fn paths(&self, group_id: &str) -> io::Result<ContextPaths> {
        let groups = GroupStore::new(self.home.clone())?;
        Ok(ContextPaths::new(&groups.group_dir(group_id)?))
    }
}
