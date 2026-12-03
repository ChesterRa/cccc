//! The `/install` slash command in a chat message's text and the reference the
//! daemon records for it. Ports use the same derivation to tell that reference
//! apart from references a caller supplied.

use serde_json::{Value, json};

pub const CAPABILITY_ID: &str = "skill:cccc:install";

/// The reference the daemon appends to a chat message whose text is `/install`
/// with optional arguments; None for any other text.
pub fn derived_ref(text: &str) -> Option<Value> {
    let command = parse(text)?;
    Some(json!({
        "kind":"text",
        "title":"slash_command",
        "command":"/install",
        "capability_id":CAPABILITY_ID,
        "args_text":command.args_text,
        "target":command.target,
        "target_kind":classify(&command.target),
    }))
}

struct InstallCommand {
    args_text: String,
    target: String,
}

fn parse(text: &str) -> Option<InstallCommand> {
    let trimmed = text.trim();
    let args = trimmed.strip_prefix("/install")?;
    if !args.is_empty() && !args.starts_with(char::is_whitespace) {
        return None;
    }
    let args_text = args.trim().to_owned();
    let target = shell_words::split(&args_text)
        .unwrap_or_else(|_| args_text.split_whitespace().map(str::to_owned).collect())
        .into_iter()
        .next()
        .unwrap_or_default();
    Some(InstallCommand { args_text, target })
}

fn classify(target: &str) -> &'static str {
    let lower = target.to_ascii_lowercase();
    if target.is_empty() {
        "unspecified"
    } else if ["skill:", "mcp:", "pack:"]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        "capability_id"
    } else if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("ssh://")
        || lower.starts_with("git+")
        || lower.starts_with("git@")
    {
        if lower.contains("github.com") || lower.starts_with("git@github.com:") {
            "github"
        } else {
            "url"
        }
    } else if lower.starts_with("file://")
        || lower.starts_with("./")
        || lower.starts_with("../")
        || lower.starts_with('/')
        || lower.starts_with('~')
    {
        "local_path"
    } else if is_repo_slug(target) {
        "repo_slug"
    } else if target
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "_.-".contains(character))
    {
        "curated_or_named_skill"
    } else {
        "freeform"
    }
}

fn is_repo_slug(target: &str) -> bool {
    let Some((owner, rest)) = target.split_once('/') else {
        return false;
    };
    let repo_end = rest
        .find(|character| "/#:@?".contains(character))
        .unwrap_or(rest.len());
    let repo = &rest[..repo_end];
    !owner.is_empty()
        && !repo.is_empty()
        && owner
            .chars()
            .chain(repo.chars())
            .all(|character| character.is_ascii_alphanumeric() || "_.-".contains(character))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_install_without_matching_longer_commands() {
        let parsed = parse(" /install \"owner/repo\" ").expect("command");
        assert_eq!(parsed.target, "owner/repo");
        assert_eq!(
            parse("/install \"owner/repo").expect("fallback").target,
            "\"owner/repo"
        );
        assert!(parse("/installer nope").is_none());
        assert!(derived_ref("/installer nope").is_none());
    }

    #[test]
    fn classifies_repo_slugs_like_python() {
        assert_eq!(classify("owner/repo#main"), "repo_slug");
        assert_eq!(classify("owner/repo/path"), "repo_slug");
        assert_eq!(classify("not valid/repo"), "freeform");
    }
}
