use anyhow::{Context, Result, bail};
use cccc_client::{ClientError, DaemonClient};
use cccc_contracts::{DaemonRequest, DaemonResponse};
use cccc_core::{HomeLayout, active};
use serde_json::Value;

pub async fn call(client: &DaemonClient, op: &str, args: Value) -> Result<DaemonResponse> {
    let args = args.as_object().cloned().unwrap_or_default();
    client
        .call(&DaemonRequest {
            v: 1,
            op: op.into(),
            args,
        })
        .await
        .map_err(daemon_call_error)
}

fn daemon_call_error(error: ClientError) -> anyhow::Error {
    match error {
        error @ ClientError::OutcomeUnknown { .. } => anyhow::Error::new(error).context(
            "The request's outcome could not be confirmed. Check the result before trying again",
        ),
        error => anyhow::anyhow!(
            "daemon unavailable ({error}); run `cccc` to start the daemon and Web UI, or `cccc daemon start` for the daemon only"
        ),
    }
}

pub fn print(response: DaemonResponse) -> Result<()> {
    if response.ok {
        println!("{}", serde_json::to_string_pretty(&response.result)?);
        return Ok(());
    }
    let error = response.error.map_or_else(
        || "unknown daemon error".into(),
        |error| format!("{}: {}", error.code, error.message),
    );
    bail!(error)
}

pub fn group(home: &HomeLayout, requested: Option<String>) -> Result<String> {
    if let Some(id) = requested.filter(|v| !v.trim().is_empty()) {
        return Ok(id);
    }
    default_group(home)?.ok_or_else(|| {
        anyhow::anyhow!("no active group; pass --group or run `cccc use <group_id>`")
    })
}

fn environment_group() -> Option<String> {
    std::env::var("CCCC_GROUP_ID")
        .ok()
        .filter(|v| !v.trim().is_empty())
}

pub fn default_group(home: &HomeLayout) -> Result<Option<String>> {
    if let Some(id) = environment_group() {
        return Ok(Some(id));
    }
    if let Some(selection) = read_terminal(home)? {
        return Ok(Some(selection.current().context(READ_ERROR)?));
    }
    Ok(active::get(home)?)
}

const READ_ERROR: &str =
    "Cannot read this terminal's Group selection. Pass --group to target a Group explicitly.";

pub fn terminal_selection(home: &HomeLayout) -> Result<Option<active::terminal::Selection>> {
    // An agent or script with its own Group may have inherited a shell
    // selector through a service restart. It must not change that shell.
    if environment_group().is_some() {
        return Ok(None);
    }
    read_terminal(home)
}

fn read_terminal(home: &HomeLayout) -> Result<Option<active::terminal::Selection>> {
    match active::terminal::Selection::from_env(home) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(error.into()),
        result => result.context(READ_ERROR),
    }
}

pub fn record_selection(selection: &active::terminal::Selection, id: &str) -> Result<()> {
    selection.set(id).with_context(|| format!(
        "Selected {id} in the shared home but could not save this terminal's selection. Pass --group {id} explicitly."
    ))
}

/// Both attach and group_create select their result in the shared home.
pub async fn select_after_call(
    client: &DaemonClient,
    home: &HomeLayout,
    op: &str,
    args: Value,
) -> Result<DaemonResponse> {
    let selection = terminal_selection(home)?;
    let response = call(client, op, args).await?;
    if response.ok
        && let Some(selection) = selection
    {
        let id = response
            .result
            .get("group_id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("{op} returned no group_id"))?;
        record_selection(&selection, id)?;
    }
    Ok(response)
}

pub fn env(values: Vec<String>) -> Result<serde_json::Map<String, Value>> {
    values
        .into_iter()
        .map(|item| {
            let (key, value) = item
                .split_once('=')
                .ok_or_else(|| anyhow::anyhow!("environment value must be KEY=VALUE: {item}"))?;
            if key.trim().is_empty() {
                bail!("environment key cannot be empty");
            }
            Ok((key.trim().into(), Value::String(value.into())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_outcome_preserves_the_daemon_error_and_guides_verification() {
        let error = daemon_call_error(ClientError::OutcomeUnknown {
            op: "group_space_ingest".into(),
            message: "request timed out after exchange started".into(),
        });
        let message = format!("{error:#}");
        assert!(message.contains("Check the result before trying again"));
        assert!(message.contains("group_space_ingest"));
        assert!(!message.contains("cccc daemon start"));
        assert!(matches!(
            error.downcast_ref::<ClientError>(),
            Some(ClientError::OutcomeUnknown { .. })
        ));
    }
}
