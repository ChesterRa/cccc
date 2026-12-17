//! ACP receipts are separate from the native TUI receipt. Switching surfaces never erases history.
use super::*;

const CLI_SOURCE: &str = "agy-acp";

pub(crate) fn receipt_path(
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

pub(crate) fn check(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    cwd: &Path,
    command: &[String],
    data_dir: &Path,
    current: &decision::Parts,
) -> std::io::Result<Option<String>> {
    if !resume_enabled() {
        return Ok(None);
    }
    let file = receipt_path(home, group, actor)?;
    let Some(saved) = paths::read_file(&file)? else {
        return Ok(None);
    };
    let doc = Value::Object(saved.clone());
    if doc["identity"]["workspace_path"] != workspace_path(cwd) {
        return Err(decision::Conflict::Workspace.into_io());
    }
    if doc["identity"]["provider_home"] != data_dir.to_string_lossy().as_ref() {
        return Err(decision::Conflict::Storage.into_io());
    }
    if doc["v"] != 1 || doc["identity"]["version"] != CLI_SOURCE {
        return Err(decision::Conflict::Settings.into_io());
    }
    if saved.contains_key(decision::Parts::KEY) {
        let previous = decision::Parts::from_receipt(&saved)
            .ok_or_else(|| decision::Conflict::Settings.into_io())?;
        decision::compare(&previous, current, decision::Applies::default())
            .map_err(decision::Conflict::into_io)?;
    } else if doc["identity"] != identity(cwd, command, data_dir) {
        return Err(decision::Conflict::Settings.into_io());
    }
    session_id(&doc).map(Some)
}

fn session_id(value: &Value) -> std::io::Result<String> {
    let id = value["provider_session_id"]
        .as_str()
        .filter(|value| uuid::Uuid::parse_str(value).is_ok())
        .ok_or_else(|| {
            std::io::Error::other(
                "Invalid Antigravity ACP resume receipt; use New Session to retire it",
            )
        })?;
    Ok(id.to_owned())
}

#[cfg(test)]
pub(crate) fn record(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    cwd: &Path,
    command: &[String],
    data_dir: &Path,
    session: (&str, bool),
) -> std::io::Result<()> {
    record_launch(home, group, actor, cwd, command, data_dir, session, None)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn record_launch(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    cwd: &Path,
    command: &[String],
    data_dir: &Path,
    session: (&str, bool),
    parts: Option<&decision::Parts>,
) -> std::io::Result<()> {
    if !resume_enabled() {
        return Ok(());
    }
    let (id, resumed) = session;
    let mut doc = json!({
        "v": 1,
        "identity": identity(cwd, command, data_dir),
        "provider_session_id": id,
        "resumed": resumed,
        "updated_at": utc_now(),
    });
    if let Some(parts) = parts {
        doc[decision::Parts::KEY] = json!(parts);
    }
    replaced::write_recorded(&receipt_path(home, group, actor)?, doc)
}

pub(crate) fn remove(home: &HomeLayout, group: &str, actor: &str) -> std::io::Result<()> {
    match std::fs::remove_file(receipt_path(home, group, actor)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
