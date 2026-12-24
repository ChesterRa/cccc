use super::*;
use crate::ops::deepseek_runtime::{Launch, Policy};
use cccc_contracts::DEEPSEEK_PROTOCOL_VERSION;
use serde_json::json;
use std::time::Duration;

impl AnalystSession {
    /// dsh runs from its member directory, but opens the actual project.
    /// It always starts a fresh ACP session and has no terminal attachment.
    pub(crate) async fn launch_deepseek(
        launch: Launch,
        env: BTreeMap<String, String>,
        generation: String,
        policy: Policy,
        private: Vec<String>,
    ) -> io::Result<Self> {
        // The official launcher can fetch the model catalog during initialize.
        let timeout = Duration::from_secs(if policy.pinned { 30 } else { 5 });
        let (process, stdin, stdout) = process::spawn_member(
            &launch.command,
            &launch.cwd,
            &env,
            ActorRuntime::Deepseek,
            |e| e,
        )?;
        let process = Arc::new(process);
        let protocol = AcpClient::deepseek(stdin, stdout, generation.clone(), policy, private)
            .map_err(|error| PendingManagedStartup::stop_after_failure(&process, error))?;
        let thread_id = match initialize(&protocol, &launch, timeout).await {
            Ok(id) => id,
            Err(error) => {
                protocol.close().await;
                return Err(PendingManagedStartup::stop_after_failure(&process, error));
            }
        };
        Ok(Self {
            #[cfg(test)]
            binding: WorkspaceBinding {
                root: launch.session_cwd,
            },
            generation,
            runtime: ActorRuntime::Deepseek,
            endpoint: String::new(),
            thread_id,
            remote_tui_prefix: Vec::new(),
            environment: env,
            protocol: ManagedProtocol::Acp(protocol),
            process: Some(process),
            auxiliary_processes: Vec::new(),
            native_tui_command: None,
            cleanup_paths: Vec::new(),
            thread_resumed: false,
            delegations: tokio::sync::Mutex::new(HashMap::new()),
        })
    }
}

async fn initialize(
    protocol: &AcpClient,
    launch: &Launch,
    timeout: Duration,
) -> io::Result<String> {
    let init = protocol
        .request(
            "initialize",
            json!({
                "protocolVersion":DEEPSEEK_PROTOCOL_VERSION,
                "clientCapabilities":{},
                "clientInfo":{"name":"cccc","version":env!("CARGO_PKG_VERSION")}
            }),
            timeout,
        )
        .await?;
    if init["protocolVersion"] != DEEPSEEK_PROTOCOL_VERSION
        || init["agentInfo"]["name"]
            .as_str()
            .is_none_or(|name| name.trim().is_empty())
    {
        return Err(io::Error::other(
            "Invalid DeepSeek ACP initialization response",
        ));
    }
    let cwd = launch
        .session_cwd
        .to_str()
        .ok_or_else(|| io::Error::other("DeepSeek requires a UTF-8 workspace path"))?;
    let session = protocol
        .request(
            "session/new",
            json!({"cwd":cwd,"mcpServers":launch.mcp_servers,"additionalDirectories":[]}),
            timeout,
        )
        .await?;
    session["sessionId"]
        .as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| io::Error::other("DeepSeek returned an empty session id"))
}
