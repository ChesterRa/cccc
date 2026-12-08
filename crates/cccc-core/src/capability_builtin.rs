use crate::capabilities::Capability;

pub const SELF_EVOLUTION_CAPABILITY_ID: &str = "skill:cccc:self-evolution";
pub const LEGACY_SELF_EVOLUTION_CAPABILITY_ID: &str =
    "skill:agent_self_proposed:cccc-self-evolution";
pub const DEFAULT_GROUP_CAPABILITY_SEED_VERSION: u64 = 2;

const SELF_EVOLUTION_CAPSULE: &str = include_str!("../../../resources/cccc-self-evolution.md");

/// Always visible to ordinary Actors, whether or not the daemon is reachable.
pub const CORE_TOOL_NAMES: &[&str] = &[
    "cccc_help",
    "cccc_bootstrap",
    "cccc_capability_search",
    "cccc_capability_use",
    "cccc_inbox_read",
    "cccc_message_history",
    "cccc_connect",
    "cccc_message_send",
    "cccc_message_reply",
    "cccc_message_deliver",
    "cccc_reply_request_cancel",
    "cccc_file",
    "cccc_file_send",
    "cccc_context_get",
    "cccc_coordination",
    "cccc_task",
    "cccc_backlog",
    "cccc_agent_state",
    "cccc_group_terminal",
];

const WEB_MODEL_EXTRA_TOOL_NAMES: &[&str] = &[
    "cccc_capability_state",
    "cccc_capability_enable",
    "cccc_capability_install",
    "cccc_tracked_send",
    "cccc_repo",
    "cccc_presentation",
    "cccc_runtime_wait_next_turn",
    "cccc_runtime_complete_turn",
    "cccc_code_exec",
    "cccc_code_wait",
    "cccc_repo_edit",
    "cccc_apply_patch",
    "cccc_shell",
    "cccc_exec_command",
    "cccc_write_stdin",
    "cccc_git",
];

pub fn web_model_tool_names() -> impl Iterator<Item = &'static str> {
    CORE_TOOL_NAMES
        .iter()
        .filter(|&&name| name != "cccc_group_terminal")
        .chain(WEB_MODEL_EXTRA_TOOL_NAMES)
        .copied()
}

/// Base exposure only. Enabled capability packs and administrative permissions
/// remain the daemon's responsibility; loss of IPC must not change this profile.
pub fn actor_base_tool_names(
    _actor_id: &str,
    actor: Option<&cccc_contracts::Actor>,
) -> impl Iterator<Item = &'static str> {
    let extra = if actor.is_some_and(|a| a.runtime.is_web_model()) {
        WEB_MODEL_EXTRA_TOOL_NAMES
    } else {
        &[]
    };
    CORE_TOOL_NAMES
        .iter()
        .filter(move |&&name| extra.is_empty() || name != "cccc_group_terminal")
        .chain(extra)
        .copied()
}

/// Discovery and conversation entry point for explicitly enabled native sessions.
pub const LOCAL_SESSION_TOOL_NAMES: &[&str] = &["cccc_session"];

/// Local user-authority MCP sessions need the Group control plane without
/// first mutating capability state. Actor sessions keep the smaller core and
/// opt into these operations through `pack:group-runtime`.
pub const USER_CONTROL_TOOL_NAMES: &[&str] = &["cccc_group", "cccc_actor"];

/// Capability-bound global secretary sessions expose no Actor or user tools.
pub const VOICE_SECRETARY_TASK_TOOL_NAMES: &[&str] = &["cccc_voice_secretary_task"];

pub fn is_builtin_capability_pack_tool(name: &str) -> bool {
    all()
        .iter()
        .any(|capability| capability.tool_names.iter().any(|tool| tool == name))
}

pub fn all() -> Vec<Capability> {
    vec![
        skill(
            SELF_EVOLUTION_CAPABILITY_ID,
            "cccc-self-evolution",
            "Review how the team works from the user's words and ledger counts, then propose up to three changes for the user to choose.",
            SELF_EVOLUTION_CAPSULE,
            &["self-evolution", "team-review", "workflow", "cccc-glue"],
        ),
        pack(
            "pack:group-runtime",
            "Group + Runtime Operations",
            &[
                "cccc_group",
                "cccc_actor",
                "cccc_runtime_list",
                "cccc_actor_notes",
            ],
            &["group", "actor", "runtime"],
        ),
        pack(
            "pack:file-im",
            "IM Bind",
            &["cccc_im_bind"],
            &["im", "bind"],
        ),
        pack(
            "pack:space",
            "Group Space",
            &["cccc_space"],
            &["space", "notebooklm", "knowledge"],
        ),
        // Alone in its pack: recalling it must not bind the Group and Runtime tools.
        pack(
            "pack:actor-avatar",
            "Member Avatar",
            &["cccc_actor_avatar"],
            &["avatar", "actor", "badge"],
        ),
        pack(
            "pack:automation",
            "Automation",
            &["cccc_automation"],
            &["automation", "ops"],
        ),
        pack(
            "pack:context-advanced",
            "Extended Context + Delegation",
            &["cccc_tracked_send", "cccc_context_sync"],
            &["context", "delegation"],
        ),
        pack(
            "pack:headless-notify",
            "Headless + Notify",
            &["cccc_headless", "cccc_notify"],
            &["headless", "notify"],
        ),
        pack(
            "pack:diagnostics",
            "Workspace Utilities",
            &[
                "cccc_repo",
                "cccc_presentation",
                "cccc_terminal",
                "cccc_debug",
            ],
            &["workspace", "repo", "presentation", "diagnostics"],
        ),
        pack(
            "pack:capability-admin",
            "Capability Admin",
            &[
                "cccc_capability_state",
                "cccc_capability_enable",
                "cccc_capability_install",
                "cccc_capability_import",
                "cccc_capability_block",
                "cccc_capability_uninstall",
            ],
            &["capability", "install", "admin", "governance"],
        ),
    ]
}

fn skill(id: &str, name: &str, description: &str, capsule_text: &str, tags: &[&str]) -> Capability {
    Capability {
        id: id.into(),
        kind: "skill".into(),
        name: name.into(),
        description: description.into(),
        tool_names: Vec::new(),
        tags: tags.iter().map(|value| (*value).into()).collect(),
        capsule_text: capsule_text.trim().into(),
        source: "cccc_builtin".into(),
        source_uri: String::new(),
        sync_state: String::new(),
        qualification_status: "qualified".into(),
        enable_supported: true,
        metadata: Default::default(),
        release_owned: false,
    }
}

fn pack(id: &str, title: &str, tools: &[&str], tags: &[&str]) -> Capability {
    Capability {
        id: id.into(),
        kind: "pack".into(),
        name: title.into(),
        description: format!("Built-in CCCC capability pack: {title}."),
        tool_names: tools.iter().map(|value| (*value).into()).collect(),
        tags: tags.iter().map(|value| (*value).into()).collect(),
        capsule_text: String::new(),
        source: "cccc_builtin".into(),
        source_uri: String::new(),
        sync_state: String::new(),
        qualification_status: "qualified".into(),
        enable_supported: true,
        metadata: Default::default(),
        release_owned: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text asks the review to settle what the stand-up handed over and to
    /// propose retiring a rule only on evidence; the user's pick decides.
    #[test]
    fn the_team_review_settles_handed_over_questions_and_retires_rules() {
        for promise in [
            concat!(
                "A peer asked to run it passes the foreman only what the foreman can already ",
                "read, or what the user authorized and the team's work needs, while honoring ",
                "confidentiality limits."
            ),
            "in a task's title or at the start of a line in its notes",
            "authorizes no change",
            "leave it open and say what it waits for",
            "no `Review:` question in it is still open",
            "passing the `if_task_rev` you read",
            "do not remove one only because nothing recurred or the user said nothing",
            "each change within your authority worth checking later",
            "the team saw the same failure again",
            "Do not resend a card the user has not answered.",
            "say briefly what you read",
            "Standing rules, their removal and changes to members wait for the user's pick",
            "share only what the user authorized and the team's work needs",
            "honor any confidentiality limits",
            "Do not include its ID unless the user specifically agreed.",
        ] {
            assert!(SELF_EVOLUTION_CAPSULE.contains(promise), "{promise}");
        }
    }
}
