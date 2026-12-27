use serde::{Deserialize, Serialize};

/// Why a member's own process certainly never came up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotStarted {
    /// The launch looked for the member's command and found none.
    #[serde(rename = "command_not_found")]
    Command,
    /// The operating system refused the launch, or a prerequisite such as a
    /// version check or OMP configuration check failed before launch.
    #[serde(rename = "process_not_started")]
    Process,
    /// The member's program reported a version below the required minimum.
    #[serde(rename = "command_outdated")]
    Outdated,
    /// The member's CLI ran and refused the CCCC MCP entry.
    #[serde(rename = "cccc_setup_failed")]
    Setup,
    #[serde(rename = "profile_missing")]
    Profile,
    /// The member's own project directory, not the one the Group shares.
    #[serde(rename = "project_missing")]
    Project,
}

impl NotStarted {
    const fn text(self) -> &'static str {
        match self {
            Self::Command => "its command was not found",
            Self::Process => "its command could not be started",
            Self::Outdated => "its program is too old for CCCC",
            Self::Setup => "its CLI refused the CCCC setup; it may not be signed in",
            Self::Profile => "its profile is missing",
            Self::Project => "its project folder is missing",
        }
    }
}

/// A reason this release does not know is none: it proves nothing, and says no
/// more than that the member did not start.
pub fn known<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<NotStarted>, D::Error> {
    serde_json::Value::deserialize(deserializer).map(|reason| serde_json::from_value(reason).ok())
}

/// A member that did not start. The failure's own message stays with a
/// start of that member alone: it can hold a whole command line, paths or
/// another program's output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedActor {
    pub actor_id: String,
    /// The daemon always gives one.
    #[serde(
        default,
        deserialize_with = "known",
        skip_serializing_if = "Option::is_none"
    )]
    pub reason: Option<NotStarted>,
}

impl FailedActor {
    /// The members a successful Group start left out.
    #[must_use]
    pub fn left_out(result: &serde_json::Map<String, serde_json::Value>) -> Vec<Self> {
        result
            .get("failed_actors")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|failed| serde_json::from_value(failed.clone()).ok())
            .collect()
    }

    fn sentence(&self) -> String {
        match self.reason {
            Some(reason) => format!("{} did not start: {}.", self.actor_id, reason.text()),
            None => format!("{} did not start.", self.actor_id),
        }
    }

    /// What to tell a person or an agent about the members left out.
    #[must_use]
    pub fn describe(failed: &[Self]) -> String {
        let mut text = failed
            .iter()
            .map(Self::sentence)
            .collect::<Vec<_>>()
            .join(" ");
        text.push_str(match failed.len() {
            0 => "",
            1 => " Start it on its own to see the full error.",
            _ => " Start each on its own to see the full error.",
        });
        text
    }

    /// The same in one short line: every name comes before any reason.
    #[must_use]
    pub fn summarize(failed: &[Self]) -> String {
        match failed {
            [one] => one.sentence(),
            _ => {
                let names = failed.iter().map(|failed| failed.actor_id.as_str());
                format!(
                    "{} members did not start: {}.",
                    failed.len(),
                    names.collect::<Vec<_>>().join(", ")
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_confirmed_outdated_command_is_described_as_too_old() {
        let member = |reason| FailedActor {
            actor_id: "X".into(),
            reason: Some(reason),
        };
        assert_eq!(
            FailedActor::describe(&[member(NotStarted::Outdated)]),
            "X did not start: its program is too old for CCCC. Start it on its own to see the full error."
        );
        assert_eq!(
            FailedActor::describe(&[member(NotStarted::Process)]),
            "X did not start: its command could not be started. Start it on its own to see the full error."
        );
    }

    #[test]
    fn a_member_left_out_for_a_reason_from_a_later_release_is_still_named() {
        let result = json!({"failed_actors": [
            {"actor_id": "c", "reason": "command_not_found"},
            {"actor_id": "k", "reason": "a_later_reason"},
            {"reason": "command_not_found"},
        ]});
        let failed = FailedActor::left_out(result.as_object().expect("result"));
        assert_eq!(
            FailedActor::describe(&failed),
            "c did not start: its command was not found. k did not start. \
             Start each on its own to see the full error."
        );
        assert_eq!(
            FailedActor::summarize(&failed),
            "2 members did not start: c, k."
        );
        assert_eq!(
            FailedActor::summarize(&failed[..1]),
            "c did not start: its command was not found."
        );
        assert!(FailedActor::left_out(&serde_json::Map::new()).is_empty());
    }
}
