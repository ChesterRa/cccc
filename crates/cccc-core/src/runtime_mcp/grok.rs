//! Grok's ACP client and native terminal reload the same native MCP registry.
//! Register only our server, keeping vendor imports and Actor identity separate.
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use toml_edit::{DocumentMut, Item, Table, TableLike, value};

const MCP_COMMAND: &str = "${CCCC_CLI:-cccc}";
// Grok's ACP launcher only forwards these through explicit MCP environment
// entries. The defaults are for Grok sessions started outside CCCC.
const MCP_ENVIRONMENT: [(&str, &str); 7] = [
    ("CCCC_HOME", ""),
    ("CCCC_ACTOR_ID", ""),
    // An explicit empty Group keeps Chet global. The unresolved reference
    // tells CCCC to use the active Group if the variable was entirely unset.
    ("CCCC_GROUP_ID", "$CCCC_GROUP_ID"),
    ("CCCC_MCP_TOOL_PROFILE", ""),
    (crate::voice_notifications::ORIGIN_ENV, ""),
    (cccc_contracts::group_terminal::CHET_INSTANCE_ENV, ""),
    // A Voice Secretary task's grant stays in its host-owned file. Only the
    // path is passed in the environment; the task-owned MCP server reads the
    // grant from the file.
    ("CCCC_SECRETARY_TASK_TOKEN_FILE", ""),
];

fn environment_reference(key: &str, default: &str) -> String {
    format!("${{{key}:-{default}}}")
}

pub fn ensure(
    cwd: &Path,
    environment: &BTreeMap<String, String>,
    executable: &Path,
    grok: &str,
) -> io::Result<PathBuf> {
    let mut effective = cccc_runtime::unicode_environment().collect();
    cccc_runtime::extend_launch_env(&mut effective, environment.clone());
    let mut environment = effective;
    environment.insert("CCCC_CLI".into(), executable.to_string_lossy().into_owned());
    let config = config_path(cwd, &environment)?;
    let grok = super::resolve_program_in(
        grok,
        cccc_runtime::launch_env_value(&environment, "PATH").map(std::ffi::OsStr::new),
        cwd,
    );
    ensure_entry(&config, executable, &environment, |args| {
        let output = cccc_runtime::capture_command_blocking(
            cccc_runtime::background_command(&grok)
                .args(args)
                .current_dir(cwd)
                .envs(&environment),
            None,
            Duration::from_secs(10),
            2_000_000,
        )?;
        // Provider output can include private configuration. Keep it out of
        // errors returned through the daemon and CLI.
        if !output.status.success() || output.stdout_truncated || output.stderr_truncated {
            return Err(io::Error::other(
                "Grok MCP setup failed; check `grok inspect` and `grok mcp list --json`",
            ));
        }
        Ok(output.stdout)
    })
}

fn config_path(cwd: &Path, environment: &BTreeMap<String, String>) -> io::Result<PathBuf> {
    let configured =
        cccc_runtime::launch_env_value(environment, "GROK_HOME").filter(|value| !value.is_empty());
    let root = if let Some(root) = configured {
        PathBuf::from(root)
    } else {
        let keys = if cfg!(windows) {
            ["USERPROFILE", "HOME"]
        } else {
            ["HOME", "USERPROFILE"]
        };
        let home = keys
            .iter()
            .find_map(|key| {
                cccc_runtime::launch_env_value(environment, key).filter(|value| !value.is_empty())
            })
            .ok_or_else(|| io::Error::other("Grok MCP setup requires a user home directory"))?;
        Path::new(home).join(".grok")
    };
    Ok(if root.is_absolute() {
        root
    } else {
        cwd.join(root)
    }
    .join("config.toml"))
}

fn ensure_entry(
    config: &Path,
    executable: &Path,
    environment: &BTreeMap<String, String>,
    mut run: impl FnMut(&[&str]) -> io::Result<Vec<u8>>,
) -> io::Result<PathBuf> {
    let before = Registry::load(config)?;
    match inspect(config, executable, environment, &mut run) {
        Ok(Some(registration)) if registration.complete => return Ok(registration.path),
        // Another CCCC process may have updated the registry between native
        // discovery and the effective check. Recheck under its lock in that case.
        Err(error) if read_config(config)? == before.raw => return Err(error),
        _ => {}
    }
    let resolved = resolve_config(config)?;
    crate::fs::with_exclusive_lock(&resolved.with_extension("cccc.lock"), || {
        let mut registry = Registry::load(&resolved)?;
        let registration = inspect(config, executable, environment, &mut run)?;
        if let Some(registration) = registration {
            if registration.complete {
                return Ok(registration.path);
            }
        } else if registry.entry().is_some() {
            return Err(unavailable());
        }
        registry.complete_entry(&resolved)?;
        if resolve_config(config)? != resolved || read_config(&resolved)? != registry.raw {
            return Err(io::Error::other(
                "Grok MCP configuration changed during setup; retry with the current configuration",
            ));
        }
        crate::fs::atomic_write_preserving_mode(
            &resolved,
            registry.document.to_string().as_bytes(),
        )?;
        inspect(config, executable, environment, &mut run)?
            .filter(|registration| registration.complete)
            .map(|registration| registration.path)
            .ok_or_else(unavailable)
    })
}

fn resolve_config(config: &Path) -> io::Result<PathBuf> {
    match std::fs::canonicalize(config) {
        Ok(resolved) => Ok(resolved),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !config.is_symlink() => {
            Ok(config.to_owned())
        }
        Err(error) => Err(error),
    }
}

fn unavailable() -> io::Error {
    io::Error::other(
        "Grok did not expose the configured CCCC MCP server; check `grok inspect` for project overrides, disabled servers, or managed policies",
    )
}

struct Registration {
    path: PathBuf,
    complete: bool,
}

fn inspect(
    config: &Path,
    executable: &Path,
    environment: &BTreeMap<String, String>,
    run: &mut impl FnMut(&[&str]) -> io::Result<Vec<u8>>,
) -> io::Result<Option<Registration>> {
    let invalid = || io::Error::other("Grok returned an invalid MCP configuration report");
    let report: Value =
        serde_json::from_slice(&run(&["inspect", "--json"])?).map_err(|_| invalid())?;
    let entries = report["mcpServers"].as_array().ok_or_else(invalid)?;
    let Some(entry) = entries.iter().find(|entry| entry["name"] == "cccc") else {
        return Ok(None);
    };
    if !entry["disabledReason"].is_null() {
        return Err(blocked());
    }
    let source = &entry["source"];
    match source["type"].as_str() {
        Some("configToml") => {}
        // The explicit native entry takes precedence over imports.
        Some("claudeJson" | "cursorMcpJson" | "mcpJson" | "plugin") => return Ok(None),
        _ => return Err(invalid()),
    }
    let path = Path::new(source["path"].as_str().ok_or_else(invalid)?);
    let registry = Registry::load(path)?;
    let user_entry = path == config || resolve_config(path)? == resolve_config(config)?;
    if let Some(present) = registry.entry().and_then(registered_environment)
        && entry["transport"] == "stdio"
        && entry["target"].as_str() == executable.to_str()
    {
        verify_effective(executable, environment, &present, run)?;
        let complete = present.len() == MCP_ENVIRONMENT.len();
        if complete || user_entry {
            return Ok(Some(Registration {
                path: path.to_owned(),
                complete,
            }));
        }
    }
    if !user_entry {
        return Err(io::Error::other(format!(
            "Grok project MCP entry `cccc` in {} overrides the user configuration; remove or correct it before starting the Actor",
            path.display()
        )));
    }
    Err(io::Error::other(
        "Grok's `cccc` MCP entry conflicts with CCCC's managed registration; correct it before starting the Actor",
    ))
}

fn blocked() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Grok reports the CCCC MCP server as blocked; check `grok inspect` and the native MCP policy before starting the Actor",
    )
}

fn verify_effective(
    executable: &Path,
    environment: &BTreeMap<String, String>,
    present: &[(&str, &str)],
    run: &mut impl FnMut(&[&str]) -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    // Native list resolves version overrides and environment expansion. The
    // discovery report omits arguments/env; the raw table is not authoritative.
    let invalid =
        || io::Error::other("Grok returned an invalid effective MCP configuration report");
    let report: Value =
        serde_json::from_slice(&run(&["mcp", "list", "--json"])?).map_err(|_| invalid())?;
    let entries = report.as_array().ok_or_else(invalid)?;
    let entry = entries
        .iter()
        .find(|entry| entry["name"] == "cccc")
        .ok_or_else(invalid)?;
    if !entry["blocked_reason"].is_null() {
        return Err(blocked());
    }
    let configured = entry.get("env");
    let resolved = configured.and_then(Value::as_object);
    let identity_matches = configured.is_none_or(Value::is_object)
        && present.iter().all(|&(key, default)| {
            let expected = environment.get(key).map_or(default, String::as_str);
            resolved
                .and_then(|values| values.get(key))
                .and_then(Value::as_str)
                == Some(expected)
        })
        && resolved.is_none_or(|values| {
            values
                .keys()
                .filter(|key| reserved_environment(key))
                .all(|key| {
                    present
                        .iter()
                        .any(|(registered, _)| key.as_str() == *registered)
                })
        });
    if entry["command"].as_str() == executable.to_str()
        && entry["args"] == serde_json::json!(["mcp"])
        && entry["enabled"] == true
        && entry.get("url").is_none()
        && identity_matches
    {
        return Ok(());
    }
    Err(io::Error::other(
        "Grok's effective MCP entry `cccc` overrides its executable, arguments, or process identity; check `grok mcp list --json` and correct conflicting version/project overrides before starting the Actor",
    ))
}

fn reserved_environment(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    key.starts_with("CCCC_") || key == "PATH"
}

fn read_config(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(raw) => Ok(Some(raw)),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !path.is_symlink() => Ok(None),
        Err(error) => Err(error),
    }
}

fn invalid_config(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!(
            "invalid Grok MCP configuration at {}; correct the TOML before setup",
            path.display()
        ),
    )
}

struct Registry {
    raw: Option<String>,
    document: DocumentMut,
}

impl Registry {
    fn load(path: &Path) -> io::Result<Self> {
        let raw = read_config(path)?;
        let document = raw
            .as_deref()
            .unwrap_or_default()
            .parse::<DocumentMut>()
            .map_err(|_| invalid_config(path))?;
        if let Some(servers) = document.get("mcp_servers") {
            let servers = servers
                .as_table_like()
                .ok_or_else(|| invalid_config(path))?;
            if servers
                .get("cccc")
                .is_some_and(|entry| !entry.is_table_like())
            {
                return Err(invalid_config(path));
            }
        }
        Ok(Self { raw, document })
    }

    fn entry(&self) -> Option<&dyn TableLike> {
        self.document
            .get("mcp_servers")?
            .as_table_like()?
            .get("cccc")?
            .as_table_like()
    }

    fn complete_entry(&mut self, path: &Path) -> io::Result<()> {
        let invalid = || invalid_config(path);
        let servers = self
            .document
            .entry("mcp_servers")
            .or_insert_with(|| Item::Table(Table::new()))
            .as_table_like_mut()
            .ok_or_else(invalid)?;
        if !servers.contains_key("cccc") {
            let mut entry = Table::new();
            entry.insert("command", value(MCP_COMMAND));
            entry.insert(
                "args",
                value(["mcp"].into_iter().collect::<toml_edit::Array>()),
            );
            servers.insert("cccc", Item::Table(entry));
        }
        let entry = servers
            .get_mut("cccc")
            .and_then(Item::as_table_like_mut)
            .ok_or_else(invalid)?;
        if registered_environment(entry).is_none() {
            return Err(invalid());
        }
        if !entry.contains_key("env") {
            entry.insert("env", Item::Table(Table::new()));
        }
        let env = entry
            .get_mut("env")
            .and_then(Item::as_table_like_mut)
            .ok_or_else(invalid)?;
        for (key, default) in MCP_ENVIRONMENT {
            if !env.contains_key(key) {
                env.insert(key, value(environment_reference(key, default)));
            }
        }
        Ok(())
    }
}

fn registered_environment(entry: &dyn TableLike) -> Option<Vec<(&'static str, &'static str)>> {
    let matches = entry.get("command").and_then(Item::as_str) == Some(MCP_COMMAND)
        && entry
            .get("args")
            .and_then(Item::as_array)
            .is_some_and(|args| {
                args.len() == 1 && args.get(0).and_then(toml_edit::Value::as_str) == Some("mcp")
            })
        && entry
            .get("enabled")
            .is_none_or(|value| value.as_bool() == Some(true))
        && entry.get("url").is_none();
    if !matches {
        return None;
    }
    entry.get("env").map_or_else(
        || Some(Vec::new()),
        |env| {
            env.as_table_like()?
                .iter()
                .filter(|(key, _)| reserved_environment(key))
                .map(|(key, value)| {
                    let &(name, default) = MCP_ENVIRONMENT.iter().find(|(name, _)| *name == key)?;
                    let reference = environment_reference(name, default);
                    (value.as_str() == Some(reference.as_str())).then_some((name, default))
                })
                .collect()
        },
    )
}

#[cfg(test)]
mod tests;
