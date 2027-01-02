mod agent_state_apply;
mod apply;
mod constraints;
mod migration;
mod model;
mod store;
mod task_apply;
mod task_dependencies;
mod task_revision;
mod user_steps;
mod yaml_files;
mod yaml_storage;

pub(crate) use constraints::without_constraint_sources;
pub use constraints::{
    ConstraintState, is_constraint_write, is_direct_user_message, is_single_constraint,
    observes_constraint_tools,
};
pub use model::{ContextDoc, ContextSyncResult};
pub use store::ContextStore;
pub use task_apply::task_is_unexecuted;
pub use task_dependencies::{
    project_task_dependencies, task_has_open_dependencies, task_is_blocked, task_is_completed,
};
pub use task_revision::TaskConflict;
pub use user_steps::{awaits_user, ready_for_user};
pub use yaml_files::is_task_id;

/// Keep the same task previews whether the daemon or the recovery client
/// shortens the text first.
pub const RECOVERY_NOTES_CHARS: usize = 240;
pub const RECOVERY_OUTCOME_CHARS: usize = 160;

pub fn preview_text(value: &str, max_chars: usize) -> String {
    let text = value.trim();
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 3 {
        return text.chars().take(max_chars).collect();
    }
    format!(
        "{}...",
        text.chars()
            .take(max_chars - 3)
            .collect::<String>()
            .trim_end()
    )
}
