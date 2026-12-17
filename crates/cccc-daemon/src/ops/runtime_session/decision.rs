//! What a managed launch does with the conversation its member last used on
//! this runtime.
//!
//! A launch compares the settings saved with that conversation to the
//! settings it is about to use, part by part, before anything reaches the
//! provider. A change the runtime can apply to the resumed conversation and
//! read back is applied; any other change that could affect the conversation
//! stops the launch with the most specific reason. Only New session starts
//! over.

use crate::dispatch::OpError;
use cccc_contracts::ActorRuntime;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::io;

/// The parts of a launch that decide whether its conversation can resume.
/// A receipt keeps them under [`Parts::KEY`]; digests are lowercase SHA-256.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Parts {
    /// The selected model; empty selects the runtime's default.
    pub(crate) model: String,
    /// Codex reasoning effort or Pi thinking level; empty when not set.
    pub(crate) effort: String,
    /// The canonical workspace path.
    pub(crate) workspace: String,
    /// Digest of the provider home, account and session store selectors.
    pub(crate) storage: String,
    /// Digest of the provider and endpoint settings CCCC recognises.
    pub(crate) address: String,
    /// Digest of every other launch setting, without the model, the effort
    /// and the switches CCCC normalises.
    pub(crate) settings: String,
}

impl Parts {
    pub(crate) const KEY: &'static str = "parts";

    /// The parts a receipt saved, or `None` for a receipt written before they
    /// were recorded.
    pub(crate) fn from_receipt(receipt: &Map<String, Value>) -> Option<Self> {
        serde_json::from_value(receipt.get(Self::KEY)?.clone()).ok()
    }

    pub(crate) fn insert_into(&self, receipt: &mut Map<String, Value>) {
        receipt.insert(Self::KEY.into(), json!(self));
    }
}

pub(crate) fn digest(value: &impl Serialize) -> String {
    let encoded = serde_json::to_vec(value).expect("resume part serializes");
    format!("{:x}", Sha256::digest(encoded))
}

/// What a runtime can apply to a resumed conversation and read back before
/// delivery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Applies {
    pub(crate) model: bool,
    pub(crate) effort: bool,
}

/// The diagnostic of a resume whose runtime did not report the new model or
/// reasoning setting back for the saved conversation.
pub(crate) const UNCONFIRMED: &str =
    "The runtime did not confirm the saved conversation with the new model or reasoning setting.";

/// A setting change to apply to the resumed conversation and to confirm.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Change {
    pub(crate) original_model: String,
    pub(crate) target_model: String,
    pub(crate) original_effort: String,
    pub(crate) target_effort: String,
}

impl Change {
    /// Accept a launch only when it reports the saved conversation, and the
    /// new value of each setting this change sets. A setting the change keeps
    /// is not checked: the runtime may report its default by name. `effort`
    /// is `None` when the runtime cannot report it.
    pub(crate) fn confirm(
        &self,
        expected_id: &str,
        id: &str,
        model: &str,
        effort: Option<&str>,
    ) -> io::Result<()> {
        let model_confirmed =
            self.target_model == self.original_model || model == self.target_model;
        let effort_confirmed = self.target_effort == self.original_effort
            || effort == Some(self.target_effort.as_str());
        if expected_id.is_empty() || id != expected_id || !model_confirmed || !effort_confirmed {
            return Err(io::Error::other(UNCONFIRMED));
        }
        Ok(())
    }
}

/// A changed setting that stops a resume before anything is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Conflict {
    /// The workspace differs. Several runtimes keep working in the old one.
    Workspace,
    /// The provider home, account or session store differs.
    Storage,
    /// A provider or endpoint CCCC recognises differs.
    Address,
    /// Another launch setting differs and CCCC cannot tell its effect.
    Settings,
    /// The model or reasoning setting differs and this runtime cannot
    /// confirm the new value before delivery.
    UnconfirmedModel,
}

const CONFLICTS: [Conflict; 5] = [
    Conflict::Workspace,
    Conflict::Storage,
    Conflict::Address,
    Conflict::Settings,
    Conflict::UnconfirmedModel,
];

/// What the user can do after a refused start.
const NEXT: &str = "Change the setting back, then start the member again to try resuming the saved conversation. Or choose New session to start over with the new settings.";

/// What the user can do after a refused runtime switch.
const SWITCH_NEXT: &str = "The runtime was not switched. Change the setting back and switch again to try resuming that conversation, or switch without starting (--no-start), then choose New session to start over.";

impl Conflict {
    /// The error code of a start this decision refuses.
    pub(crate) const CODE: &'static str = "resume_settings_changed";

    /// The reason a refused start and a waiting delivery both carry.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Workspace => "resume_workspace",
            Self::Storage => "resume_storage",
            Self::Address => "resume_address",
            Self::Settings => "resume_settings",
            Self::UnconfirmedModel => "resume_model_unconfirmed",
        }
    }

    pub(crate) fn from_reason(reason: &str) -> Option<Self> {
        CONFLICTS
            .into_iter()
            .find(|conflict| conflict.reason() == reason)
    }

    fn cause(self) -> &'static str {
        match self {
            Self::Workspace => "The workspace changed since the saved conversation.",
            Self::Storage => "The account or session storage changed since the saved conversation.",
            Self::Address => {
                "The provider or endpoint changed since the saved conversation. Resuming could send that conversation to the new service."
            }
            Self::Settings => {
                "Launch settings changed in a way CCCC cannot confirm for the saved conversation."
            }
            Self::UnconfirmedModel => {
                "The model or reasoning setting changed, and this runtime cannot confirm it before delivery."
            }
        }
    }

    fn text(self) -> String {
        format!("{} {NEXT}", self.cause())
    }

    fn refusal_with(self, message: String) -> OpError {
        let mut error = OpError::new(Self::CODE, message);
        error.details.insert("reason".into(), json!(self.reason()));
        error
    }

    /// The refusal a controller returns before it stops or starts anything.
    pub(crate) fn refusal(self) -> OpError {
        self.refusal_with(self.text())
    }

    /// A runtime switch refused before it saved anything. New session would
    /// act on the member's current runtime and settings, so the way to start
    /// over is a switch without a start.
    pub(crate) fn switch_refusal(self) -> OpError {
        self.refusal_with(format!("{} {SWITCH_NEXT}", self.cause()))
    }

    /// The launch error a session owner returns before anything is sent.
    pub(crate) fn into_io(self) -> io::Error {
        io::Error::other(ResumeRefused(self))
    }
}

#[derive(Debug)]
pub(crate) struct ResumeRefused(pub(crate) Conflict);

impl std::fmt::Display for ResumeRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.text())
    }
}

impl std::error::Error for ResumeRefused {}

/// The conflict a launch error carries, if the launch stopped on one.
pub(crate) fn refused(error: &io::Error) -> Option<Conflict> {
    error
        .get_ref()?
        .downcast_ref::<ResumeRefused>()
        .map(|refused| refused.0)
}

/// Compare saved parts with the launch's, giving the most specific reason
/// first. `Ok(None)` resumes as saved; `Ok(Some(change))` resumes, applies
/// and confirms `change`; an error stops the launch before anything is sent.
pub(crate) fn compare(
    saved: &Parts,
    current: &Parts,
    applies: Applies,
) -> Result<Option<Change>, Conflict> {
    if saved.workspace != current.workspace {
        return Err(Conflict::Workspace);
    }
    if saved.storage != current.storage {
        return Err(Conflict::Storage);
    }
    if saved.address != current.address {
        return Err(Conflict::Address);
    }
    if saved.settings != current.settings {
        return Err(Conflict::Settings);
    }
    change(
        (&saved.model, &current.model),
        (&saved.effort, &current.effort),
        applies,
    )
}

/// The same decision for a receipt saved before its parts were recorded,
/// once the caller has compared everything the receipt keeps apart (such as
/// the workspace and the launch identity). `substituted_matches` tells
/// whether the current command, with the saved model put back, reproduces
/// the saved command fingerprint.
pub(crate) fn compare_legacy(
    saved_model: &str,
    current_model: &str,
    substituted_matches: bool,
    applies: Applies,
) -> Result<Option<Change>, Conflict> {
    if !substituted_matches {
        return Err(Conflict::Settings);
    }
    change((saved_model, current_model), ("", ""), applies)
}

/// For a receipt without parts: whether the current configured command, with
/// the saved model put back, reproduces the saved command `fingerprint`.
/// Commands with the same model are compared as they are, so a member that
/// never names a model still resumes.
pub(crate) fn legacy_matches(
    runtime: ActorRuntime,
    command: &[String],
    (saved_model, current_model): (&str, &str),
    saved_fingerprint: &str,
    fingerprint: impl FnOnce(&[String]) -> Option<String>,
) -> bool {
    let restored;
    let command = if saved_model == current_model {
        command
    } else {
        match restore_model(runtime, command, saved_model) {
            Some(command) => {
                restored = command;
                &restored
            }
            None => return false,
        }
    };
    !saved_fingerprint.is_empty() && fingerprint(command).is_some_and(|f| f == saved_fingerprint)
}

/// The configured command with its one explicit model option set back to
/// `old`, keeping its spelling; with `old` empty, the option removed. `None`
/// when the command names no model, names one twice or has no usable value:
/// a change of spelling, another option or a removed model must not make two
/// different commands look the same.
pub(crate) fn restore_model(
    runtime: ActorRuntime,
    command: &[String],
    old: &str,
) -> Option<Vec<String>> {
    let mut found = None;
    // Which runtimes also take `-m`, and whether they accept `-m=value`.
    let short = match runtime {
        ActorRuntime::Codex | ActorRuntime::Opencode | ActorRuntime::Grok => Some(false),
        ActorRuntime::Hermes | ActorRuntime::Kimi => Some(true),
        _ => None,
    };
    for (i, arg) in command.iter().enumerate().skip(1) {
        if arg == "--" {
            break;
        }
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(f, v)| (f, Some(v)));
        if flag != "--model"
            && !(flag == "-m" && short.is_some_and(|equals| inline.is_none() || equals))
        {
            continue;
        }
        if found.is_some() {
            return None;
        }
        let value = inline.or_else(|| command.get(i + 1).map(String::as_str))?;
        if value.is_empty() || value.starts_with('-') || value.trim() != value {
            return None;
        }
        found = Some((i, inline.is_some(), flag));
    }
    let (i, inline, flag) = found?;
    let mut restored = command.to_vec();
    if old.is_empty() {
        restored.drain(i..i + if inline { 1 } else { 2 });
    } else if inline {
        restored[i] = format!("{flag}={old}");
    } else {
        restored[i + 1] = old.to_owned();
    }
    Some(restored)
}

fn change(
    (saved_model, model): (&str, &str),
    (saved_effort, effort): (&str, &str),
    applies: Applies,
) -> Result<Option<Change>, Conflict> {
    let model_changed = saved_model != model;
    let effort_changed = saved_effort != effort;
    if !model_changed && !effort_changed {
        return Ok(None);
    }
    // Removing a value asks for the runtime default, which a resumed
    // conversation keeps from its saved settings instead.
    if (model_changed && model.is_empty()) || (effort_changed && effort.is_empty()) {
        return Err(Conflict::Settings);
    }
    if (model_changed && !applies.model) || (effort_changed && !applies.effort) {
        return Err(Conflict::UnconfirmedModel);
    }
    Ok(Some(Change {
        original_model: saved_model.into(),
        target_model: model.into(),
        original_effort: saved_effort.into(),
        target_effort: effort.into(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> Parts {
        Parts {
            model: "model-a".into(),
            effort: "low".into(),
            workspace: "/work/a".into(),
            storage: digest(&"home-a"),
            address: digest(&"https://a.example"),
            settings: digest(&["--flag"]),
        }
    }

    const BOTH: Applies = Applies {
        model: true,
        effort: true,
    };

    #[test]
    fn unchanged_parts_resume_as_saved() {
        assert_eq!(compare(&parts(), &parts(), Applies::default()), Ok(None));
    }

    #[test]
    fn the_most_specific_conflict_is_reported_first() {
        let mut current = parts();
        current.settings = digest(&["--other"]);
        current.address = digest(&"https://b.example");
        current.storage = digest(&"home-b");
        current.workspace = "/work/b".into();
        current.model = "model-b".into();
        let order = [
            Conflict::Workspace,
            Conflict::Storage,
            Conflict::Address,
            Conflict::Settings,
        ];
        let saved = parts();
        for expected in order {
            assert_eq!(compare(&saved, &current, BOTH), Err(expected));
            match expected {
                Conflict::Workspace => current.workspace = saved.workspace.clone(),
                Conflict::Storage => current.storage = saved.storage.clone(),
                Conflict::Address => current.address = saved.address.clone(),
                Conflict::Settings => current.settings = saved.settings.clone(),
                Conflict::UnconfirmedModel => unreachable!(),
            }
        }
        assert!(matches!(compare(&saved, &current, BOTH), Ok(Some(_))));
    }

    #[test]
    fn a_model_change_applies_only_where_the_runtime_confirms_it() {
        let mut current = parts();
        current.model = "model-b".into();
        let change = compare(&parts(), &current, BOTH)
            .expect("model change applies")
            .expect("a change");
        assert_eq!(
            (change.original_model.as_str(), change.target_model.as_str()),
            ("model-a", "model-b")
        );
        assert_eq!(
            compare(&parts(), &current, Applies::default()),
            Err(Conflict::UnconfirmedModel)
        );
        current.effort = "high".into();
        let model_only = Applies {
            model: true,
            effort: false,
        };
        assert_eq!(
            compare(&parts(), &current, model_only),
            Err(Conflict::UnconfirmedModel)
        );
    }

    #[test]
    fn removing_the_model_or_effort_cannot_be_confirmed() {
        let mut current = parts();
        current.model.clear();
        assert_eq!(compare(&parts(), &current, BOTH), Err(Conflict::Settings));
        let mut current = parts();
        current.effort.clear();
        assert_eq!(compare(&parts(), &current, BOTH), Err(Conflict::Settings));
    }

    #[test]
    fn a_legacy_receipt_resumes_only_a_model_change_it_can_prove() {
        let applies = Applies {
            model: true,
            effort: false,
        };
        assert_eq!(
            compare_legacy("model-a", "model-a", true, applies),
            Ok(None)
        );
        assert!(matches!(
            compare_legacy("model-a", "model-b", true, applies),
            Ok(Some(Change { ref target_model, .. })) if target_model == "model-b"
        ));
        assert_eq!(
            compare_legacy("model-a", "model-b", false, applies),
            Err(Conflict::Settings)
        );
        assert_eq!(
            compare_legacy("model-a", "", true, applies),
            Err(Conflict::Settings)
        );
        assert_eq!(
            compare_legacy("model-a", "model-b", true, Applies::default()),
            Err(Conflict::UnconfirmedModel)
        );
    }

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn restoring_the_model_keeps_the_spelling_and_needs_one_explicit_value() {
        for (args, expected) in [
            (vec!["codex", "--model=b"], vec!["codex", "--model=a"]),
            (
                vec!["codex", "-m", "b", "-c", "reason=true"],
                vec!["codex", "-m", "a", "-c", "reason=true"],
            ),
            (vec!["codex", "--model", "b"], vec!["codex", "--model", "a"]),
        ] {
            assert_eq!(
                restore_model(ActorRuntime::Codex, &argv(&args), "a"),
                Some(argv(&expected))
            );
        }
        for args in [
            vec!["codex"],
            vec!["codex", "--model"],
            vec!["codex", "-m", "-c"],
            vec!["codex", "--model="],
            vec!["codex", "--model", "b", "-m", "c"],
            vec!["codex", "--", "--model", "b"],
        ] {
            assert_eq!(restore_model(ActorRuntime::Codex, &argv(&args), "a"), None);
        }
        for (runtime, args, prior) in [
            (
                ActorRuntime::Codex,
                vec!["codex", "-m", "new", "-c", "a=1"],
                vec!["codex", "-c", "a=1"],
            ),
            (
                ActorRuntime::Claude,
                vec!["claude", "--model=new"],
                vec!["claude"],
            ),
            (
                ActorRuntime::Hermes,
                vec!["hermes", "-m=new"],
                vec!["hermes"],
            ),
            (ActorRuntime::Kimi, vec!["kimi", "-m=new"], vec!["kimi"]),
            (ActorRuntime::Kimi, vec!["kimi", "-m", "new"], vec!["kimi"]),
            (ActorRuntime::Grok, vec!["grok", "-m", "new"], vec!["grok"]),
        ] {
            assert_eq!(restore_model(runtime, &argv(&args), ""), Some(argv(&prior)));
        }
        for (runtime, args) in [
            (ActorRuntime::Claude, vec!["claude", "-m", "b"]),
            (ActorRuntime::Grok, vec!["grok", "-m=b"]),
            (ActorRuntime::Codex, vec!["codex", "-m=b"]),
        ] {
            assert_eq!(restore_model(runtime, &argv(&args), "a"), None);
        }
    }

    #[test]
    fn a_legacy_command_matches_as_is_or_with_the_saved_model_put_back() {
        let print = |command: &[String]| Some(command.join(" "));
        let plain = argv(&["codex", "-c", "a=1"]);
        assert!(legacy_matches(
            ActorRuntime::Codex,
            &plain,
            ("", ""),
            "codex -c a=1",
            print
        ));
        let changed = argv(&["codex", "-m", "b", "-c", "a=1"]);
        assert!(legacy_matches(
            ActorRuntime::Codex,
            &changed,
            ("a", "b"),
            "codex -m a -c a=1",
            print
        ));
        assert!(!legacy_matches(
            ActorRuntime::Codex,
            &changed,
            ("a", "b"),
            "codex -m a -c a=2",
            print
        ));
        assert!(!legacy_matches(
            ActorRuntime::Codex,
            &plain,
            ("a", ""),
            "codex -m a -c a=1",
            print
        ));
        assert!(!legacy_matches(
            ActorRuntime::Codex,
            &plain,
            ("", ""),
            "",
            print
        ));
    }

    #[test]
    fn confirmation_needs_the_saved_conversation_and_the_new_settings() {
        let change = Change {
            original_model: "model-a".into(),
            target_model: "model-b".into(),
            original_effort: "low".into(),
            target_effort: "low".into(),
        };
        assert!(change.confirm("id-1", "id-1", "model-b", None).is_ok());
        assert!(
            change
                .confirm("id-1", "id-1", "model-b", Some("low"))
                .is_ok()
        );
        // A kept effort may come back as the runtime's own name for it.
        assert!(
            change
                .confirm("id-1", "id-1", "model-b", Some("medium"))
                .is_ok()
        );
        assert!(change.confirm("id-1", "id-2", "model-b", None).is_err());
        assert!(change.confirm("id-1", "id-1", "model-a", None).is_err());
        assert!(change.confirm("", "", "model-b", None).is_err());
        let effort = Change {
            target_effort: "high".into(),
            ..change
        };
        assert!(effort.confirm("id-1", "id-1", "model-b", None).is_err());
        assert!(
            effort
                .confirm("id-1", "id-1", "model-b", Some("low"))
                .is_err()
        );
        assert!(
            effort
                .confirm("id-1", "id-1", "model-b", Some("high"))
                .is_ok()
        );
        // Only the effort changes: an implicit model is reported by its name.
        let effort_only = Change {
            original_model: String::new(),
            target_model: String::new(),
            original_effort: "low".into(),
            target_effort: "high".into(),
        };
        assert!(
            effort_only
                .confirm("id-1", "id-1", "gpt-default", Some("high"))
                .is_ok()
        );
        let error = effort_only
            .confirm("id-1", "id-1", "gpt-default", Some("low"))
            .expect_err("effort not applied");
        assert_eq!(error.to_string(), UNCONFIRMED);
    }

    #[test]
    fn parts_round_trip_through_a_receipt_and_old_receipts_have_none() {
        let mut receipt = Map::new();
        assert_eq!(Parts::from_receipt(&receipt), None);
        parts().insert_into(&mut receipt);
        assert_eq!(Parts::from_receipt(&receipt), Some(parts()));
        receipt.insert(Parts::KEY.into(), json!({"model": "model-a"}));
        assert_eq!(Parts::from_receipt(&receipt), None);
    }

    #[test]
    fn a_refusal_keeps_its_reason_across_error_types() {
        for conflict in CONFLICTS {
            assert_eq!(Conflict::from_reason(conflict.reason()), Some(conflict));
            let refusal = conflict.refusal();
            assert_eq!(refusal.code, Conflict::CODE);
            assert_eq!(refusal.details["reason"], json!(conflict.reason()));
            assert!(refusal.message.contains("New session"));
            let switch = conflict.switch_refusal();
            assert_eq!(switch.code, Conflict::CODE);
            assert_eq!(switch.details, refusal.details);
            assert!(switch.message.starts_with(conflict.cause()));
            assert!(switch.message.contains("switch without starting"));
            assert_eq!(refused(&conflict.into_io()), Some(conflict));
        }
        assert_eq!(Conflict::from_reason("resume_unknown"), None);
        assert_eq!(refused(&io::Error::other("other")), None);
    }
}
