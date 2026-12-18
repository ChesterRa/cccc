use anyhow::{Result, bail};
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
    if let Some(group_id) = requested.filter(|v| !v.trim().is_empty()).or_else(|| {
        std::env::var("CCCC_GROUP_ID")
            .ok()
            .filter(|v| !v.trim().is_empty())
    }) {
        return Ok(group_id);
    }
    active::get(home)?.ok_or_else(|| {
        anyhow::anyhow!("no active group; pass --group or run `cccc use <group_id>`")
    })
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
