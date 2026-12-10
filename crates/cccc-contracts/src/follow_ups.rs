//! The `follow_ups` option on a new message: up to five later parts that go
//! to the same single recipient, one at a time.
//!
//! Part 1 is the message itself. Each follow-up becomes part 2, 3 and so on in
//! the order given. A part is released only after the recipient replied to the
//! part before it, so there is no loop and no timer sending on its own.
//!
//! The optional fields of part `k` govern its release, so they are tested
//! against the reply to part `k - 1`: `only_if` and `stop_if` are
//! case-insensitive substrings of that reply, and `timeout_secs` is how long
//! to wait for that reply before the sender is woken. Limits count Unicode
//! scalar values and an over-limit value is rejected, never truncated.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_FOLLOW_UPS: usize = 5;
pub const MAX_TEXT_CHARS: usize = 20_000;
pub const MAX_PREDICATE_CHARS: usize = 200;
pub const MAX_TIMEOUT_SECS: u64 = 7 * 24 * 3600;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowUpPart {
    pub text: String,
    /// Stop the whole sequence when the reply to the previous part contains this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_if: Option<String>,
    /// Release this part only for a reply that contains this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_if: Option<String>,
    /// Wake the sender when the reply to the previous part takes this long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
}

/// Parse and check the argument: a non-empty array of at most
/// [`MAX_FOLLOW_UPS`] items, each a string or an object with `text` and the
/// optional `stop_if`, `only_if` and `timeout_secs`. Absent or null means no
/// follow-ups and is not an error.
pub fn parse(value: Option<&Value>) -> Result<Vec<FollowUpPart>, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };
    let items = value
        .as_array()
        .ok_or("follow_ups must be an array of strings or objects")?;
    if items.is_empty() {
        return Err("follow_ups must not be empty".into());
    }
    if items.len() > MAX_FOLLOW_UPS {
        return Err(format!("follow_ups allows at most {MAX_FOLLOW_UPS} parts"));
    }
    let mut parts = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let part = match item {
            Value::String(text) => FollowUpPart {
                text: text.clone(),
                ..FollowUpPart::default()
            },
            Value::Object(_) => serde_json::from_value::<FollowUpPart>(item.clone())
                .map_err(|error| format!("follow_ups[{index}]: {error}"))?,
            _ => return Err(format!("follow_ups[{index}] must be a string or an object")),
        };
        check(&part).map_err(|error| format!("follow_ups[{index}]: {error}"))?;
        parts.push(part);
    }
    Ok(parts)
}

fn check(part: &FollowUpPart) -> Result<(), String> {
    if part.text.trim().is_empty() {
        return Err("text must not be empty".into());
    }
    if part.text.chars().count() > MAX_TEXT_CHARS {
        return Err(format!("text is over {MAX_TEXT_CHARS} characters"));
    }
    for (name, predicate) in [("stop_if", &part.stop_if), ("only_if", &part.only_if)] {
        if let Some(predicate) = predicate {
            if predicate.trim().is_empty() {
                return Err(format!("{name} must not be empty"));
            }
            if predicate.chars().count() > MAX_PREDICATE_CHARS {
                return Err(format!("{name} is over {MAX_PREDICATE_CHARS} characters"));
            }
        }
    }
    if let Some(secs) = part.timeout_secs
        && (secs == 0 || secs > MAX_TIMEOUT_SECS)
    {
        return Err(format!("timeout_secs must be 1..={MAX_TIMEOUT_SECS}"));
    }
    Ok(())
}

/// A sequence goes to one recipient in this Group: not `user`, no
/// cross-group destination, and exactly one named agent.
pub fn check_recipients(to: &[String], dst_group_id: Option<&str>) -> Result<(), String> {
    if dst_group_id.is_some_and(|group| !group.trim().is_empty()) {
        return Err("follow_ups cannot be sent across groups".into());
    }
    match to {
        [one] if !matches!(one.trim(), "" | "user" | "@user" | "@all") => Ok(()),
        _ => Err("follow_ups needs exactly one named agent recipient".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parsed(value: Value) -> Result<Vec<FollowUpPart>, String> {
        parse(Some(&value))
    }

    #[test]
    fn absent_and_null_mean_no_follow_ups() {
        assert_eq!(parse(None), Ok(Vec::new()));
        assert_eq!(parse(Some(&Value::Null)), Ok(Vec::new()));
    }

    #[test]
    fn strings_and_objects_mix() {
        let parts = parsed(json!([
            "next",
            {"text": "then", "only_if": "ok", "stop_if": "no", "timeout_secs": 60}
        ]))
        .expect("valid");
        assert_eq!(parts[0].text, "next");
        assert_eq!(parts[1].only_if.as_deref(), Some("ok"));
        assert_eq!(parts[1].stop_if.as_deref(), Some("no"));
        assert_eq!(parts[1].timeout_secs, Some(60));
    }

    #[test]
    fn limits_and_shapes_are_rejected() {
        assert!(parsed(json!([])).is_err());
        assert!(parsed(json!("x")).is_err());
        assert!(parsed(json!(["a", "b", "c", "d", "e", "f"])).is_err());
        assert!(parsed(json!([" "])).is_err());
        assert!(parsed(json!([1])).is_err());
        assert!(parsed(json!([{"text": "a", "extra": 1}])).is_err());
        assert!(parsed(json!([{"text": "a", "timeout_secs": 0}])).is_err());
        assert!(parsed(json!([{"text": "a", "only_if": ""}])).is_err());
        assert!(parsed(json!(["a", "b", "c", "d", "e"])).is_ok());
    }

    #[test]
    fn recipients_must_be_one_local_agent() {
        let one = ["alice".to_string()];
        assert!(check_recipients(&one, None).is_ok());
        assert!(check_recipients(&one, Some("")).is_ok());
        assert!(check_recipients(&one, Some("g_other")).is_err());
        assert!(check_recipients(&[], None).is_err());
        assert!(check_recipients(&["alice".into(), "bob".into()], None).is_err());
        assert!(check_recipients(&["user".into()], None).is_err());
        assert!(check_recipients(&["@all".into()], None).is_err());
    }
}
