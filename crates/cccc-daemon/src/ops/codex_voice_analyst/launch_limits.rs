//! Limits a member's own command sets on it.
//!
//! CCCC gives a member full access and turns approval prompts off, because
//! nobody is at its terminal to answer them. A sandbox or an environment rule
//! in the member's own command replaces that default. A limit CCCC cannot keep
//! refuses the launch: no member runs with more access than its command says.
use super::launch_command::codex_global_arguments;
use std::io;

pub(super) const SKIP_ALL: &str = "--dangerously-bypass-approvals-and-sandbox";
const INHERIT_ENVIRONMENT: &str = "shell_environment_policy.inherit=all";

/// Codex's sandboxes narrower than full access.
const SANDBOXES: [&str; 2] = ["read-only", "workspace-write"];

fn sandbox_setting(mode: &str) -> String {
    format!("sandbox_mode=\"{mode}\"")
}

/// The narrower sandbox an app-server command starts with.
pub(super) fn sandbox_of(app_server: &[String]) -> Option<&'static str> {
    SANDBOXES
        .into_iter()
        .find(|mode| app_server.contains(&sandbox_setting(mode)))
}

/// How Codex names that sandbox when it reports on an open conversation.
pub(super) fn reported_sandbox(mode: &str) -> &'static str {
    if mode == "read-only" {
        "readOnly"
    } else {
        "workspaceWrite"
    }
}

/// The CCCC tools a sandboxed member may call without an approval that nobody
/// is there to give: they write no project file and run no program. Codex lets
/// tools that only read through by itself and refuses the others.
const SANDBOXED_TOOLS: [&str; 7] = [
    "cccc_message_send",
    "cccc_message_reply",
    "cccc_message_deliver",
    "cccc_file_send",
    "cccc_task",
    "cccc_coordination",
    "cccc_agent_state",
];

#[derive(Debug)]
pub(in crate::ops) struct CodexLimits {
    sandbox: Option<&'static str>,
    environment: Vec<String>,
}

impl CodexLimits {
    pub(in crate::ops) fn of(command: &[String]) -> io::Result<Self> {
        let own = command.get(1..).unwrap_or_default();
        let mut environment = Vec::new();
        let mut chosen = None;
        let mut arguments = own.iter().map(String::as_str);
        while let Some(argument) = arguments.next() {
            let (flag, inline) = argument
                .split_once('=')
                .map_or((argument, None), |(flag, value)| (flag, Some(value)));
            let config = matches!(flag, "-c" | "--config");
            if !config && !matches!(flag, "-a" | "--ask-for-approval" | "-s" | "--sandbox") {
                continue;
            }
            let value = inline.or_else(|| arguments.next()).unwrap_or_default();
            let (key, setting) = if config {
                value.split_once('=').unwrap_or((value, ""))
            } else {
                (flag, value)
            };
            let setting = setting.trim().trim_matches(['"', '\'']);
            // Codex also takes one part of a table: `approval_policy.granular.…`.
            match key.trim().split('.').next().unwrap_or_default() {
                "-a" | "--ask-for-approval" | "approval_policy" if setting != "never" => {
                    let option = format!("{flag} {value}");
                    return Err(UnkeptLimit::error("codex_approval", option.trim_end()));
                }
                // Codex's other way to limit access. This launch would drop it.
                "default_permissions" => return Err(UnkeptLimit::error("codex_sandbox", "")),
                "-s" | "--sandbox" | "sandbox_mode" => {
                    let sandbox = SANDBOXES.into_iter().find(|mode| *mode == setting);
                    let unknown = sandbox.is_none() && setting != "danger-full-access";
                    if unknown
                        || chosen
                            .replace(sandbox)
                            .is_some_and(|other| other != sandbox)
                    {
                        return Err(UnkeptLimit::error("codex_sandbox", ""));
                    }
                }
                // The default command repeats the rule CCCC sets itself.
                "shell_environment_policy"
                    if !environment.is_empty() || value != INHERIT_ENVIRONMENT =>
                {
                    environment.extend(["-c".to_owned(), value.to_owned()]);
                }
                _ => {}
            }
        }
        codex_global_arguments(own)?;
        Ok(Self {
            sandbox: chosen.flatten(),
            environment,
        })
    }

    /// Put these limits in place of CCCC's defaults in the command to launch.
    pub(super) fn apply(self, app_server: &mut Vec<String>) {
        let mut own = self.environment;
        if let Some(mode) = self.sandbox {
            // Codex lets this option win over any sandbox.
            app_server.retain(|argument| argument != SKIP_ALL);
            let tools = SANDBOXED_TOOLS
                .map(|tool| format!("mcp_servers.cccc.tools.{tool}.approval_mode=\"approve\""));
            for setting in [sandbox_setting(mode)].into_iter().chain(tools) {
                own.extend(["-c".to_owned(), setting]);
            }
        }
        // Of two settings for one key, Codex uses the later one.
        if let Some(end) = app_server
            .iter()
            .position(|argument| argument == "app-server")
        {
            app_server.splice(end..end, own);
        }
    }
}

/// Why a member cannot be launched with the limit its command names.
#[derive(Debug)]
pub(crate) struct UnkeptLimit {
    /// Selects the text the page shows; `option` is what that text names.
    pub(crate) reason: &'static str,
    pub(crate) option: String,
}

impl UnkeptLimit {
    /// Codex opened the conversation without confirming the sandbox `option`.
    pub(crate) const UNCONFIRMED: &str = "codex_unconfirmed";

    pub(crate) fn error(reason: &'static str, option: &str) -> io::Error {
        let option = option.to_owned();
        io::Error::new(io::ErrorKind::InvalidInput, Self { reason, option })
    }

    pub(crate) fn from_io(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }
}

impl std::fmt::Display for UnkeptLimit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let option = &self.option;
        match self.reason {
            "codex_approval" => write!(
                formatter,
                "CCCC starts Codex with approval_policy=never and cannot keep {option}. Without another limit, removing it means full access. To limit the agent, use --sandbox read-only or --sandbox workspace-write."
            ),
            "claude_mode" => write!(
                formatter,
                "CCCC starts Claude Code with --dangerously-skip-permissions and cannot keep {option}. Without another limit, removing it means full access. To limit the agent, use --disallowedTools Bash,Edit,Write,NotebookEdit."
            ),
            Self::UNCONFIRMED => write!(
                formatter,
                "Codex did not confirm the {option} sandbox this agent's command asks for."
            ),
            _ => formatter.write_str(
                "The Codex command must name one sandbox: read-only, workspace-write or danger-full-access.",
            ),
        }
    }
}

impl std::error::Error for UnkeptLimit {}

#[cfg(test)]
mod tests {
    use super::super::launch_command;
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    const FULL: &str = "sandbox_mode=\"danger-full-access\"";

    fn command(arguments: &[&str]) -> Vec<String> {
        let executable = std::env::current_exe().expect("test executable");
        let executable = executable.to_string_lossy().into_owned();
        let arguments = arguments.iter().map(|argument| (*argument).to_owned());
        std::iter::once(executable).chain(arguments).collect()
    }

    /// The app-server command before and after the member's own limits.
    fn launched(arguments: &[&str]) -> (Vec<String>, Vec<String>) {
        let command = command(arguments);
        let default = launch_command::prepare(&command, &BTreeMap::new())
            .expect("command")
            .app_server;
        let mut limited = default.clone();
        CodexLimits::of(&command)
            .expect("limits CCCC can keep")
            .apply(&mut limited);
        (default, limited)
    }

    fn position(command: &[String], argument: &str) -> usize {
        command
            .iter()
            .position(|other| other == argument)
            .unwrap_or_else(|| panic!("{argument} is missing from {command:?}"))
    }

    #[test]
    fn a_command_without_a_limit_launches_unchanged() {
        for arguments in [
            &[][..],
            // The command CCCC fills in for a new member.
            &[
                "-c",
                "shell_environment_policy.inherit=all",
                "--dangerously-bypass-approvals-and-sandbox",
                "--search",
            ],
            &["--yolo", "--model", "gpt-test"],
            &["-a", "never", "--sandbox", "danger-full-access"],
            &[
                "-c",
                "approval_policy=\"never\"",
                "-c",
                "sandbox_mode=danger-full-access",
            ],
        ] {
            let (default, limited) = launched(arguments);
            assert_eq!(limited, default, "{arguments:?}");
            assert!(sandbox_of(&limited).is_none());
        }
    }

    #[test]
    fn a_sandbox_replaces_full_access_in_every_spelling() {
        for (arguments, mode) in [
            (&["--sandbox", "read-only"][..], "read-only"),
            (&["-s", "read-only"], "read-only"),
            (&["--sandbox=read-only"], "read-only"),
            (&["-c", "sandbox_mode=\"read-only\""], "read-only"),
            (&["--config", "sandbox_mode = 'read-only'"], "read-only"),
            (&["--config=sandbox_mode=read-only"], "read-only"),
            // The skip option CCCC itself puts first does not undo a sandbox.
            (&["--yolo", "-s", "read-only"], "read-only"),
            (
                &["-s", "read-only", "-c", "sandbox_mode=read-only"],
                "read-only",
            ),
            (&["-s", "workspace-write"], "workspace-write"),
        ] {
            let (default, limited) = launched(arguments);
            let own = sandbox_setting(mode);
            assert_eq!(sandbox_of(&limited), Some(mode));
            assert!(!limited.iter().any(|argument| argument == SKIP_ALL));
            // Codex uses the later of two settings and reads none after its
            // subcommand.
            assert!(position(&limited, FULL) < position(&limited, &own));
            assert!(position(&limited, &own) < position(&limited, "app-server"));
            assert!(limited.contains(&"approval_policy=\"never\"".to_owned()));
            let added: Vec<_> = limited.iter().filter(|a| !default.contains(a)).collect();
            assert_eq!(added.len(), 1 + SANDBOXED_TOOLS.len(), "{arguments:?}");
            for tool in SANDBOXED_TOOLS {
                let approval = format!("mcp_servers.cccc.tools.{tool}.approval_mode=\"approve\"");
                assert!(added.contains(&&approval), "{tool}");
            }
        }
    }

    #[test]
    fn a_limit_cccc_cannot_keep_refuses_the_command_and_names_it() {
        for (arguments, reason, option) in [
            (&["-a", "on-request"][..], "codex_approval", "-a on-request"),
            (
                &["--ask-for-approval=untrusted"],
                "codex_approval",
                "--ask-for-approval untrusted",
            ),
            (
                &["-c", "approval_policy=\"on-request\""],
                "codex_approval",
                "-c approval_policy=\"on-request\"",
            ),
            // A sandbox beside it does not make the prompts answerable.
            (
                &["-s", "read-only", "-a", "on-request"],
                "codex_approval",
                "-a on-request",
            ),
            (&["-s", "readonly"], "codex_sandbox", ""),
            // The value is missing.
            (&["--sandbox"], "codex_sandbox", ""),
            (&["-a"], "codex_approval", "-a"),
            (&["-c", "sandbox_mode=\"\""], "codex_sandbox", ""),
            (
                &["-c", "approval_policy.granular.rules=true"],
                "codex_approval",
                "-c approval_policy.granular.rules=true",
            ),
            // A permission profile may be named like a sandbox and allow more.
            (&["-c", "default_permissions=review"], "codex_sandbox", ""),
            (
                &["-c", "default_permissions=read-only"],
                "codex_sandbox",
                "",
            ),
            (
                &["-c", "default_permissions=workspace-write"],
                "codex_sandbox",
                "",
            ),
            (
                &["-s", "read-only", "-c", "sandbox_mode=workspace-write"],
                "codex_sandbox",
                "",
            ),
            (
                &["-s", "danger-full-access", "-s", "read-only"],
                "codex_sandbox",
                "",
            ),
        ] {
            let error = CodexLimits::of(&command(arguments)).expect_err("refused");
            let limit = UnkeptLimit::from_io(&error).expect("typed refusal");
            assert_eq!((limit.reason, limit.option.as_str()), (reason, option));
            let message = error.to_string();
            let named = match reason {
                "codex_sandbox" => ["read-only", "workspace-write", "danger-full-access"],
                _ => [option, "approval_policy=never", "--sandbox read-only"],
            };
            assert!(named.iter().all(|word| message.contains(word)), "{message}");
        }
    }

    #[test]
    fn environment_rules_follow_the_default_they_replace() {
        let own = [
            "shell_environment_policy.inherit=none",
            "shell_environment_policy.exclude=[\"SECRET_*\"]",
            "shell_environment_policy={inherit=\"core\"}",
        ];
        let (_, limited) = launched(&["-c", own[0], "--config", own[1], "-c", own[2]]);
        let default = position(&limited, "shell_environment_policy.inherit=all");
        let places = own.map(|rule| position(&limited, rule));
        assert!(default < places[0] && places.is_sorted());
        assert!(places[2] < position(&limited, "app-server"));
        // The rules do not narrow anything else.
        assert!(limited.contains(&SKIP_ALL.to_owned()));
    }

    /// Codex lets a tool through without an approval when its annotations say
    /// that it only reads, or that it neither destroys nor reaches outside.
    /// Each tool a member has must be let through, opened or refused on purpose.
    #[test]
    fn every_member_tool_is_decided_for_a_sandbox() {
        let refused = ["cccc_backlog", "cccc_group_terminal", "cccc_capability_use"];
        let contract: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../resources/mcp_tools.json"))
                .expect("tool contract");
        let tools = contract["tools"].as_array().or(contract.as_array());
        let asks: BTreeSet<_> = tools
            .expect("tools")
            .iter()
            .filter(|tool| {
                let hint = |name: &str| tool["annotations"][name].as_bool().expect("hint");
                !hint("readOnlyHint") && (hint("destructiveHint") || hint("openWorldHint"))
            })
            .filter_map(|tool| tool["name"].as_str())
            .filter(|name| cccc_core::CORE_TOOL_NAMES.contains(name))
            .collect();
        let decided: BTreeSet<_> = SANDBOXED_TOOLS.into_iter().chain(refused).collect();
        assert_eq!(asks, decided);
    }
}
