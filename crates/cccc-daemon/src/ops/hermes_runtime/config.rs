use crate::dispatch::OpError;
use serde_yaml::Value as YamlValue;
use std::io;
use std::path::{Path, PathBuf};

use super::SERVER;

/// The `cccc` server entry of one Hermes config.
pub(super) enum PersistentEntry {
    Absent,
    /// The local server launches the CCCC MCP, possibly from a previous installation.
    CcccCommand,
    /// A different service using the same name.
    Other,
}

/// A config that does not parse is reported, never read as empty: nothing
/// may be removed on the strength of a file CCCC could not read.
pub(super) fn persistent_entry(path: &Path) -> Result<PersistentEntry, OpError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(PersistentEntry::Absent);
        }
        Err(error) => {
            return Err(OpError::new(
                "hermes_config_unreadable",
                format!("cannot read Hermes config {}: {error}", path.display()),
            ));
        }
    };
    let invalid = |detail: String| {
        OpError::new(
            "hermes_config_invalid",
            format!(
                "Hermes config {} cannot be parsed ({detail}); CCCC left it unchanged",
                path.display()
            ),
        )
    };
    let config: YamlValue =
        serde_yaml::from_str(&text).map_err(|error| invalid(error.to_string()))?;
    let servers = match &config {
        YamlValue::Null => return Ok(PersistentEntry::Absent),
        YamlValue::Mapping(config) => config.get(key("mcp_servers")),
        _ => return Err(invalid("the document is not a mapping".into())),
    };
    let entry = match servers {
        None | Some(YamlValue::Null) => return Ok(PersistentEntry::Absent),
        Some(YamlValue::Mapping(servers)) => servers.get(key(SERVER)),
        Some(_) => return Err(invalid("mcp_servers is not a mapping".into())),
    };
    Ok(match entry {
        None => PersistentEntry::Absent,
        Some(entry) if launches_cccc_mcp(entry) => PersistentEntry::CcccCommand,
        Some(_) => PersistentEntry::Other,
    })
}

/// Identify the tool, not one installation of it. An upgrade can move or
/// remove the old launcher. Hermes can also keep a disabled entry or append
/// the old installer's --env options to the argument list.
pub(super) fn launches_cccc_mcp(entry: &YamlValue) -> bool {
    let (Some(command), Some(args)) = (
        entry.get("command").and_then(YamlValue::as_str),
        entry.get("args").and_then(YamlValue::as_sequence),
    ) else {
        return false;
    };
    if command.is_empty() || entry.get("url").is_some() {
        return false;
    }
    let name = command
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match args.first().and_then(YamlValue::as_str) {
        Some("mcp") => {
            matches!(
                name.as_str(),
                "cccc" | "cccc.exe" | "cccc.cmd" | "cccc.bat" | "cccc-script.py"
            ) || is_current_cccc(command)
        }
        // Older Python installs without a cccc script used the interpreter.
        Some("-m") => {
            let interpreter = name.strip_suffix(".exe").unwrap_or(&name);
            args.get(1).and_then(YamlValue::as_str) == Some("cccc.ports.mcp.main")
                && interpreter.strip_prefix("python").is_some_and(|version| {
                    version.is_empty()
                        || version.split('.').all(|part| {
                            !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
                        })
                })
        }
        _ => false,
    }
}

/// A custom launcher name or symlink can still resolve to this CCCC.
fn is_current_cccc(command: &str) -> bool {
    let Some(current) = crate::ops::codex_mcp::resolve_cccc_executable() else {
        return false;
    };
    matches!(
        (std::fs::canonicalize(command), std::fs::canonicalize(current)),
        (Ok(saved), Ok(current)) if saved == current
    )
}

fn key(name: &str) -> YamlValue {
    YamlValue::String(name.into())
}

pub(super) fn hermes_home() -> PathBuf {
    std::env::var_os("HERMES_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".hermes")))
        .unwrap_or_else(|| PathBuf::from(".hermes"))
}

pub(super) fn find_executable(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH");
    cccc_core::runtime_mcp::find_program(name, path.as_deref())
}
