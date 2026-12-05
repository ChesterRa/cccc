//! ACP receipts are separate from the native TUI receipt. Switching surfaces never erases history.
use super::*;

const CLI_SOURCE: &str = "agy-acp";

pub(super) fn receipt_path(
    home: &HomeLayout,
    group: &str,
    actor: &str,
) -> std::io::Result<PathBuf> {
    let base = path(home, group, actor)?;
    Ok(base
        .parent()
        .expect("runtime session directory")
        .join("antigravity-acp")
        .join(base.file_name().expect("receipt name")))
}

fn identity(cwd: &Path, command: &[String], data_dir: &Path) -> Value {
    json!({
        "workspace_path": workspace_path(cwd),
        "command_fingerprint": command_fingerprint(command),
        "provider_home": data_dir.to_string_lossy(),
        "version": CLI_SOURCE,
    })
}

pub(crate) fn prepare(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    cwd: &Path,
    command: &[String],
    data_dir: &Path,
) -> std::io::Result<Option<String>> {
    if !resume_enabled() {
        return Ok(None);
    }
    let path = receipt_path(home, group, actor)?;
    if !path.exists() {
        return Ok(None);
    }
    let value: Value = cccc_core::fs::read_json(&path)?;
    // A receipt applies only to the same workspace, command and agy data directory.
    // Builds that kept Antigravity's conversations in CCCC_HOME, including the
    // standalone ACP server releases, recorded another directory or source, so those
    // members start a new conversation.
    if value["v"] != 1 || value["identity"] != identity(cwd, command, data_dir) {
        return Ok(None);
    }
    let id = value["provider_session_id"]
        .as_str()
        .filter(|value| uuid::Uuid::parse_str(value).is_ok())
        .ok_or_else(|| {
            std::io::Error::other(
                "Invalid Antigravity ACP resume receipt; use New Session to retire it",
            )
        })?;
    Ok(Some(id.to_owned()))
}

pub(crate) fn record(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    cwd: &Path,
    command: &[String],
    data_dir: &Path,
    session: (&str, bool),
) -> std::io::Result<()> {
    if !resume_enabled() {
        return Ok(());
    }
    let (id, resumed) = session;
    replaced::write_recorded(
        &receipt_path(home, group, actor)?,
        json!({
            "v": 1,
            "identity": identity(cwd, command, data_dir),
            "provider_session_id": id,
            "resumed": resumed,
            "updated_at": utc_now(),
        }),
    )
}

pub(crate) fn remove(home: &HomeLayout, group: &str, actor: &str) -> std::io::Result<()> {
    match std::fs::remove_file(receipt_path(home, group, actor)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
