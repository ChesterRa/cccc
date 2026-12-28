use cccc_contracts::{Actor, ActorRole};

use crate::actors::{effective_role, visible};
use crate::group_prompts::{
    DEFAULT_PREAMBLE_BODY, PromptFile, parse_help_markdown, read_help, read_preamble,
};
use crate::group_scope::{EffectiveScope, configured_scope};
use crate::{GroupDoc, GroupStore, HomeLayout};

pub const NEW_MESSAGE_MODE_GUIDANCE: &str = "New messages: use mode=\"mail\" for what can wait, \"send\" when a delay would cost more than the interruption, and \"request_reply\" only when you need an answer. Mail is agent-only. Address `user`, `@chet` and agents in separate messages. Do not send routine noise.";
pub const NATIVE_MESSAGE_MODE_GUIDANCE: &str = "New messages go out as \"send\" by default. Use mode=\"request_reply\" when you need an answer, and \"mail\" for what can wait; its notice may be delayed. Mail is agent-only. Address `user`, `@chet` and agents in separate messages. Do not send routine noise.";
pub const EXISTING_MESSAGE_REPLY_GUIDANCE: &str =
    "Answer a message with cccc_message_reply, not cccc_message_send.";
/// A reply cannot carry a question, so this follows the reply rule.
pub const USER_QUESTION_GUIDANCE: &str = "When only the user can decide or knows the answer, send a new request_reply message to `user` with a question, unless they asked for another channel. Decide the rest yourself. Track the taste and design choices left to you. At delivery, flag the few they might change, with what you passed over.";
pub const TASK_GUIDANCE: &str = "Use `cccc_task` for requests and commitments with several steps, coordination or follow-up: reuse a matching task or create one per outcome. Update it on start, handoff, a block or a changed decision. Close it once the result is ready to use, stating the result and any material limits. Quick answers need no task.";
pub const JUDGMENT_GUIDANCE: &str = "Keep testing your picture of the situation, above all at a milestone, handoff, surprise or pause: what time is it, what has actually changed, and what does the user want, judging by their choices and corrections? What were they promised that they cannot use yet? Before committing to a plan or widening it, ask whether its success would solve what matters most, and compare it with the simplest way to deliver the outcome in full and with leaving things as they are. Weigh how often and how much it matters against side effects, upkeep and what it delays; count costs from one cause together, and know what evidence would change your mind. When choosing a direction, also consider a new capability or removing recurring work. If a plan fails, check that the need still holds; if it does, change the method, reuse work or shift effort before you shrink the goal, and name who tests what next and within what limit. In reports, separate verified facts from inferences.";
pub const DRIVE_GUIDANCE: &str = "Start the most valuable authorized work now, including while you wait. Honor commitments, holds and ownership. If blocked, name the obstacle and who can help. Stop when the goal is met or nothing authorized can advance.";
pub const BACKLOG_GUIDANCE: &str = "Put an issue or a user's idea that you defer and judge worth keeping in the project's backlog with `cccc_backlog`: reuse a matching entry, say why it waits and when to revisit. Recording it does not start the work. Close the entry when it is settled.";

const STANDING_RULES_LEAD: &str = "These are CCCC's default working rules. Newer ones may arrive with a CCCC message; use those instead. Instructions from the user or the project come first.";

#[must_use]
pub fn render(group: &GroupDoc, actor: &Actor) -> String {
    let scope = configured_scope(group, Some(actor));
    render_with_body(group, actor, None, DEFAULT_PREAMBLE_BODY, scope.as_ref())
}

#[must_use]
pub fn render_session(home: &HomeLayout, group: &GroupDoc, actor: &Actor) -> String {
    let scope = configured_scope(group, Some(actor));
    render_session_with_scope(home, group, actor, scope.as_ref())
}

/// The daemon supplies the registered owner's launch workspace, including an
/// explicit unavailable result. Never fall back to saved next-launch settings.
#[must_use]
pub fn render_session_with_scope(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    scope: Option<&EffectiveScope>,
) -> String {
    let store = GroupStore::new(home.clone()).ok();
    let read = |file: fn(&GroupStore, &str) -> std::io::Result<PromptFile>| {
        file(store.as_ref()?, &group.group_id).ok()?.content
    };
    let custom = read(read_preamble);
    let own = read(read_help)
        .and_then(|help| parse_help_markdown(&help).actor_notes.remove(&actor.id))
        .filter(|text| !text.trim().is_empty());
    render_with_body(
        group,
        actor,
        own.as_deref(),
        custom
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(DEFAULT_PREAMBLE_BODY),
        scope,
    )
}

fn render_with_body(
    group: &GroupDoc,
    actor: &Actor,
    own: Option<&str>,
    body: &str,
    scope: Option<&EffectiveScope>,
) -> String {
    let enabled: Vec<_> = visible(group)
        .filter(|item| item.enabled)
        .map(|item| item.id.as_str())
        .collect();
    let role = match effective_role(group, &actor.id) {
        Some(ActorRole::Foreman) => "foreman",
        Some(ActorRole::Peer) | None => "peer",
    };
    let runtime = enum_name(actor.runtime);
    let runner = enum_name(actor.runner);
    let mut lines = vec![
        format!(
            "[CCCC] You are {} ({role}) in group '{}'",
            actor.id,
            if group.title.is_empty() {
                &group.group_id
            } else {
                &group.title
            }
        ),
        format!("group_id: {}", group.group_id),
        format!("runtime: {runtime} ({runner})"),
    ];
    // What the user wrote for this one member, word for word.
    if let Some(own) = own {
        lines.insert(1, format!("Your instructions in this Group:\n{own}\n"));
    }
    if !group.topic.trim().is_empty() {
        lines.push(format!("topic: {}", group.topic.trim()));
    }
    if enabled.len() <= 1 {
        lines.push("team: solo (you're the only actor)".into());
    } else {
        let shown = enabled.iter().take(8).copied().collect::<Vec<_>>();
        let suffix = if enabled.len() > 8 { "..." } else { "" };
        lines.push(format!(
            "team: {} actors ({}{suffix})",
            enabled.len(),
            shown.join(", ")
        ));
        let foremen = enabled
            .iter()
            .copied()
            .filter(|actor_id| effective_role(group, actor_id) == Some(ActorRole::Foreman))
            .collect::<Vec<_>>();
        if !foremen.is_empty() {
            lines.push(format!("foreman: {}", foremen.join(", ")));
        }
    }
    if !actor.external_session_id.is_empty() {
        lines.push("session: externally owned; CCCC does not host its terminal".into());
    } else if runner == "headless" {
        lines.push("runner: headless (MCP-only, no PTY)".into());
    }
    if let Some(scope) = scope {
        lines.push(format!(
            "effective_scope: {} ({}; CCCC tools)",
            scope.scope_key, scope.source
        ));
        lines.push(format!(
            "workspace: {}",
            cccc_runtime::compatible_path(&scope.path).display()
        ));
    } else {
        lines.push("effective_scope: unavailable (CCCC tools)".into());
    }
    if !actor.external_session_id.is_empty() {
        lines.push("native process cwd: managed by the original application; CCCC scope selection does not change it".into());
    }
    let scope_lines = group
        .scopes
        .iter()
        .filter(|scope| !scope.url.trim().is_empty())
        .map(|scope| {
            let label = if scope.label.is_empty() {
                &scope.scope_key
            } else {
                &scope.label
            };
            let active = if scope.scope_key == group.active_scope_key {
                " *"
            } else {
                ""
            };
            let path = cccc_runtime::compatible_path(std::path::Path::new(&scope.url));
            format!("  {label}: {}{active}", path.display())
        })
        .collect::<Vec<_>>();
    if !scope_lines.is_empty() {
        lines.push(String::new());
        lines.push("scopes (* = Group active):".into());
        lines.extend(scope_lines);
    }
    lines.extend([String::new(), "---".into(), "CCCC Protocol:".into()]);
    lines.extend(protocol_lines(!actor.external_session_id.is_empty()));
    if !actor.external_session_id.is_empty() {
        lines.push(format!("- Pass group_id=\"{}\" to every Group tool. On cold start or context reset, call cccc_bootstrap({{\"group_id\":\"{}\"}}).", group.group_id, group.group_id));
    }
    if enabled.len() > 1 {
        if role == "foreman" {
            lines.push(crate::peer_insight::FOREMAN_TEAM_MODE_SEED.into());
            lines.push(crate::peer_insight::FOREMAN_TEAM_FIT_SEED.into());
            lines.push(crate::peer_insight::FOREMAN_DECISION_SEED.into());
        } else {
            lines.push(crate::peer_insight::TEAM_MODE_SEED.into());
        }
        lines.push(crate::peer_insight::TEAM_REVIEW_SEED.into());
        lines.push(crate::peer_insight::TEAM_FEEDBACK_SEED.into());
    }
    let header = lines.join("\n").trim_end().to_owned();
    let body = body.trim();
    if body.is_empty() {
        header + "\n"
    } else {
        format!("{header}\n\n{body}\n")
    }
}

/// The rules every member gets, whatever its Group, role or workspace.
fn protocol_lines(external: bool) -> Vec<String> {
    vec![
        format!("- {}", if external { NATIVE_MESSAGE_MODE_GUIDANCE } else { NEW_MESSAGE_MODE_GUIDANCE }),
        format!("- {EXISTING_MESSAGE_REPLY_GUIDANCE}"),
        format!("- {USER_QUESTION_GUIDANCE}"),
        "- Before replying, verify `event_id`; before any message, verify `to` and make the audience explicit when it differs."
            .into(),
        "- Terminal output is not delivered.".into(),
        format!("- {}", crate::peer_insight::CHAT_STYLE_GUIDANCE),
        format!("- {TASK_GUIDANCE}"),
        format!("- {BACKLOG_GUIDANCE}"),
        format!("- {JUDGMENT_GUIDANCE}"),
        format!("- {DRIVE_GUIDANCE}"),
    ]
}

/// A copy of the fixed rules for a managed session's standing instructions.
/// The first delivery still carries the whole prompt, but a provider can
/// compact that message away. Group text and roles stay out: they can change,
/// and Group text must not gain more authority than a message.
#[must_use]
pub fn standing_rules() -> String {
    format!(
        "{STANDING_RULES_LEAD}\n\n{}",
        protocol_lines(false).join("\n")
    )
}

fn enum_name(value: impl serde::Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::{
        BACKLOG_GUIDANCE, EXISTING_MESSAGE_REPLY_GUIDANCE, NATIVE_MESSAGE_MODE_GUIDANCE,
        NEW_MESSAGE_MODE_GUIDANCE, TASK_GUIDANCE, USER_QUESTION_GUIDANCE, render, render_session,
    };
    use crate::GroupStore;
    use crate::home::HomeLayout;
    use cccc_contracts::Actor;

    #[test]
    fn standing_rules_repeat_the_fixed_rules_and_nothing_from_the_group() {
        let standing = super::standing_rules();
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let group = store.create("Private title", "").expect("group");
        let prompt = render(&group, &Actor::new("peer"));
        let rules = standing
            .lines()
            .filter(|line| line.starts_with("- "))
            .collect::<Vec<_>>();
        assert_eq!(rules.len(), 10);
        assert!(standing.contains(concat!(
            "Decide the rest yourself. Track the taste and design choices left to you. ",
            "At delivery, flag the few they might change, with what you passed over."
        )));
        for rule in rules {
            assert_eq!(prompt.matches(rule).count(), 1, "{rule}");
        }
        for group_text in [
            group.group_id.as_str(),
            "Private title",
            "peer (",
            "cccc_bootstrap",
        ] {
            assert!(!standing.contains(group_text), "{group_text}");
        }
    }

    #[test]
    fn renders_identity_and_invariants() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let mut group = store.create("test", "migration").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        let prompt = render(&group, &actor);
        assert!(prompt.contains("You are peer1"));
        assert!(prompt.contains(&group.group_id));
        assert!(prompt.contains("use MCP tool `cccc_bootstrap`"));
        assert_eq!(prompt.matches(NEW_MESSAGE_MODE_GUIDANCE).count(), 1);
        assert_eq!(prompt.matches(EXISTING_MESSAGE_REPLY_GUIDANCE).count(), 1);
        assert_eq!(prompt.matches(USER_QUESTION_GUIDANCE).count(), 1);
        assert!(prompt.contains("Before replying, verify `event_id`"));
        assert!(prompt.contains("Terminal output is not delivered."));
        assert_eq!(
            prompt
                .matches(crate::peer_insight::CHAT_STYLE_GUIDANCE)
                .count(),
            1
        );
        assert_eq!(prompt.matches(TASK_GUIDANCE).count(), 1);
        assert_eq!(prompt.matches(BACKLOG_GUIDANCE).count(), 1);
        assert!(!prompt.contains("Current Context Snapshot"));
    }

    #[test]
    fn renders_actor_effective_scope_without_relabeling_group_active() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = GroupStore::new(HomeLayout::from_path(temp.path().join("home")).expect("home"))
            .expect("store");
        let mut group = store.create("two scopes", "").expect("group");
        for name in ["A", "B"] {
            group.scopes.push(crate::Scope {
                scope_key: format!("scope_{name}"),
                url: temp.path().join(name).to_string_lossy().into_owned(),
                label: name.into(),
                git_remote: String::new(),
            });
        }
        let mut actor = Actor::new("native-peer");
        actor.default_scope_key = "scope_B".into();
        actor.external_session_id = "codex:fixture".into();
        group.actors.push(actor.clone());
        for active in ["scope_A", "scope_B", "scope_A"] {
            group.active_scope_key = active.into();
            let fixed = render(&group, &actor);
            assert!(
                fixed.contains("effective_scope: scope_B (actor_default; CCCC tools)"),
                "{fixed}"
            );
            assert!(fixed.contains(&format!("workspace: {}", group.scopes[1].url)));
            assert!(fixed.contains("scopes (* = Group active):"));
            assert!(fixed.contains("native process cwd: managed by the original application"));
            let index = usize::from(active == "scope_B");
            assert!(fixed.contains(&format!(
                "  {}: {} *",
                group.scopes[index].label, group.scopes[index].url
            )));

            let mut following = actor.clone();
            following.default_scope_key.clear();
            let prompt = render(&group, &following);
            assert!(
                prompt.contains(&format!(
                    "effective_scope: {active} (group_active; CCCC tools)"
                )),
                "{prompt}"
            );
            assert!(prompt.contains(&format!("workspace: {}", group.scopes[index].url)));
        }
    }

    #[cfg(windows)]
    #[test]
    fn shows_drive_paths_without_the_verbatim_prefix() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = GroupStore::new(HomeLayout::from_path(temp.path().join("home")).expect("home"))
            .expect("store");
        let mut group = store.create("verbatim scope", "").expect("group");
        group.scopes.push(crate::Scope {
            scope_key: "scope_demo".into(),
            url: r"\\?\C:\work\demo".into(),
            label: "demo".into(),
            git_remote: String::new(),
        });
        group.active_scope_key = "scope_demo".into();
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        let prompt = render(&group, &actor);
        assert!(prompt.contains(r"workspace: C:\work\demo"), "{prompt}");
        assert!(prompt.contains(r"  demo: C:\work\demo *"), "{prompt}");
        assert!(!prompt.contains(r"\\?\"), "{prompt}");
    }

    #[test]
    fn session_prompt_uses_python_compatible_group_override_without_context_snapshot() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("test", "migration").expect("group");
        let actor = Actor::new("peer1");
        group.actors.push(actor.clone());
        let prompt_dir = store
            .group_dir(&group.group_id)
            .expect("group dir")
            .join("prompts");
        std::fs::create_dir_all(&prompt_dir).expect("prompt dir");
        std::fs::write(prompt_dir.join("CCCC_PREAMBLE.md"), "custom startup")
            .expect("custom preamble");

        let prompt = render_session(&home, &group, &actor);
        assert!(prompt.ends_with("custom startup\n"));
        assert!(!prompt.contains("cccc_bootstrap"));
        assert!(!prompt.contains("Current Context Snapshot"));
    }

    #[test]
    fn peer_insight_help_requires_another_visible_actor() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home).expect("store");
        let mut group = store.create("test", "migration").expect("group");
        let actor = Actor::new("foreman");
        group.actors.push(actor.clone());
        assert!(!render(&group, &actor).contains(crate::peer_insight::FOREMAN_TEAM_MODE_SEED));
        assert!(!render(&group, &actor).contains(crate::peer_insight::TEAM_REVIEW_SEED));
        assert!(!render(&group, &actor).contains(crate::peer_insight::FOREMAN_DECISION_SEED));
        group.actors.push(Actor::new("peer1"));
        assert!(render(&group, &actor).contains(crate::peer_insight::FOREMAN_TEAM_MODE_SEED));
        assert!(render(&group, &actor).contains(crate::peer_insight::FOREMAN_TEAM_FIT_SEED));
        assert!(render(&group, &actor).contains(crate::peer_insight::FOREMAN_DECISION_SEED));
        assert!(render(&group, &actor).contains(crate::peer_insight::TEAM_REVIEW_SEED));
        assert!(render(&group, &actor).contains(crate::peer_insight::TEAM_FEEDBACK_SEED));
        assert!(!render(&group, &actor).contains(crate::peer_insight::TEAM_MODE_SEED));

        let peer = group.actors.last().expect("peer");
        for member in [&actor, peer] {
            let prompt = render(&group, member);
            assert_eq!(prompt.matches(TASK_GUIDANCE).count(), 1);
            assert_eq!(prompt.matches(BACKLOG_GUIDANCE).count(), 1);
        }
        assert!(render(&group, peer).contains(crate::peer_insight::TEAM_MODE_SEED));
        assert!(render(&group, peer).contains(crate::peer_insight::TEAM_FEEDBACK_SEED));
        assert!(render(&group, peer).contains(crate::peer_insight::TEAM_REVIEW_SEED));
        assert!(!render(&group, peer).contains(crate::peer_insight::FOREMAN_DECISION_SEED));
        assert!(!render(&group, peer).contains(crate::peer_insight::FOREMAN_TEAM_MODE_SEED));
        assert!(!render(&group, peer).contains(crate::peer_insight::FOREMAN_TEAM_FIT_SEED));
    }

    #[test]
    fn native_prompt_defaults_to_send_and_requires_the_explicit_group_with_custom_body_preserved() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("Native collaboration", "").expect("group");
        let mut actor = Actor::new("native");
        actor.external_session_id = "codex:thread".into();
        group.actors.push(actor.clone());
        let prompt_dir = store
            .group_dir(&group.group_id)
            .expect("group dir")
            .join("prompts");
        std::fs::create_dir_all(&prompt_dir).expect("prompts");
        std::fs::write(prompt_dir.join("CCCC_PREAMBLE.md"), "custom startup").expect("custom body");
        let prompt = render_session(&home, &group, &actor);
        assert_eq!(prompt.matches(NATIVE_MESSAGE_MODE_GUIDANCE).count(), 1);
        assert_eq!(prompt.matches(USER_QUESTION_GUIDANCE).count(), 1);
        assert_eq!(prompt.matches(TASK_GUIDANCE).count(), 1);
        assert_eq!(prompt.matches(BACKLOG_GUIDANCE).count(), 1);
        assert!(!prompt.contains(NEW_MESSAGE_MODE_GUIDANCE));
        assert!(prompt.contains(&format!(
            "cccc_bootstrap({{\"group_id\":\"{}\"}})",
            group.group_id
        )));
        assert!(prompt.contains("session: externally owned"));
        assert!(!prompt.contains("MCP-only, no PTY"));
        assert!(prompt.ends_with("custom startup\n"));
    }
}
