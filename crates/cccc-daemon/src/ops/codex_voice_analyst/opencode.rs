use super::{
    AcpClient, SessionPurpose,
    acp::{PermissionPolicy, PromptCompletion},
    launch_command, process,
};
use crate::ops::not_started;
use cccc_contracts::NotStarted;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

mod command;
pub(in crate::ops) use command::{matches_opencode_auto_switch, validate_kilo_member_command};
#[cfg(test)]
mod launch_tests;
mod lifecycle;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod model_sync_tests;
mod session;
pub(super) mod stream;
pub(super) mod v2;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const START_ATTEMPTS: usize = 3;
const VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const MIN_MANAGED_VERSION: (u64, u64, u64) = (2, 1, 4);

pub(super) struct PreparedOpenCode {
    runtime: super::ActorRuntime,
    auto: bool,
    launch_prefix: Vec<String>,
    acp_arguments: Vec<String>,
    tui_arguments: Vec<String>,
    model: Option<String>,
    pub(super) verify_continuation: bool,
    agent: Option<String>,
}

impl PreparedOpenCode {
    pub(super) async fn check_version(
        &self,
        cwd: &Path,
        environment: &BTreeMap<String, String>,
    ) -> io::Result<()> {
        if self.runtime == super::ActorRuntime::Opencode {
            require_supported_version(&self.launch_prefix[0], cwd, environment)
                .await
                .map_err(not_started::version_probe)?;
        }
        Ok(())
    }
}

pub(super) struct LaunchedOpenCode {
    pub(super) protocol: super::ManagedProtocol,
    pub(super) process: Arc<process::ChildOwner>,
    pub(super) session_id: String,
    pub(super) tui_command: Vec<String>,
    pub(super) environment: BTreeMap<String, String>,
    pub(super) resumed: bool,
}

pub(super) fn prepare(
    configured: &[String],
    environment: &BTreeMap<String, String>,
    runtime: super::ActorRuntime,
    preferred: Option<&Path>,
) -> io::Result<PreparedOpenCode> {
    let name = if runtime == super::ActorRuntime::Kilo {
        "kilo"
    } else {
        "opencode"
    };
    let default_command = [name.to_owned()];
    let configured = if configured.is_empty() {
        &default_command[..]
    } else {
        configured
    };
    let executable =
        launch_command::resolve_runtime_executable(&configured[0], environment, preferred)?;
    let launch_prefix = command::launch_prefix(&executable, name, environment)?;
    let parsed = command::parse_arguments(&configured[1..])?;
    Ok(PreparedOpenCode {
        runtime,
        auto: parsed.auto,
        launch_prefix,
        acp_arguments: parsed.acp_arguments,
        tui_arguments: parsed.tui_arguments,
        model: parsed.model,
        verify_continuation: false,
        agent: parsed.agent,
    })
}

pub(super) async fn launch(
    prepared: PreparedOpenCode,
    cwd: &Path,
    base_environment: BTreeMap<String, String>,
    generation: &str,
    purpose: SessionPurpose,
    resume_session_id: Option<&str>,
    mcp_server: Value,
) -> io::Result<LaunchedOpenCode> {
    if prepared.runtime == super::ActorRuntime::Opencode {
        return v2::launch(
            prepared,
            cwd,
            base_environment,
            generation,
            purpose,
            resume_session_id,
            mcp_server,
        )
        .await;
    }
    if purpose == SessionPurpose::VoiceAnalyst {
        command::write_voice_agent(
            cwd,
            super::launch::ANALYST_INSTRUCTIONS,
            prepared.runtime,
            command::VOICE_ANALYST_AGENT,
        )?;
    }
    if purpose == SessionPurpose::VoiceSecretary {
        command::write_voice_agent(
            cwd,
            super::launch_secretary::INSTRUCTIONS,
            prepared.runtime,
            command::VOICE_SECRETARY_AGENT,
        )?;
    }
    let mut last_error = None;
    for _ in 0..START_ATTEMPTS {
        let port = lifecycle::reserve_loopback_port()?;
        let password = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let is_kilo = prepared.runtime == super::ActorRuntime::Kilo;
        let username = if is_kilo { "kilo" } else { "opencode" };
        let prefix = if is_kilo { "KILO" } else { "OPENCODE" };
        let endpoint = format!("http://127.0.0.1:{port}");
        let mut environment = base_environment.clone();
        environment.insert(format!("{prefix}_SERVER_USERNAME"), username.into());
        environment.insert(format!("{prefix}_SERVER_PASSWORD"), password.clone());
        if is_kilo {
            environment.insert("KILO_NO_DAEMON".into(), "1".into());
        }
        let mut acp_command = prepared.launch_prefix.clone();
        acp_command.push("acp".into());
        acp_command.extend(prepared.acp_arguments.clone());
        acp_command.extend([
            "--hostname".into(),
            "127.0.0.1".into(),
            "--port".into(),
            port.to_string(),
            "--cwd".into(),
            cwd.to_string_lossy().into_owned(),
        ]);
        let (owner, stdin, stdout) = process::spawn_piped(
            &acp_command,
            cwd,
            &environment,
            if is_kilo { "kilo-acp" } else { "opencode-acp" },
        )?;
        let owner = Arc::new(owner);
        if let Err(error) = lifecycle::wait_for_authenticated_backend(
            &endpoint,
            username,
            &password,
            Arc::clone(&owner),
        )
        .await
        {
            last_error = Some(error.to_string());
            let _ = owner.stop();
            continue;
        }
        let protocol = AcpClient::new(
            stdin,
            stdout,
            generation.to_owned(),
            username,
            PermissionPolicy::AllowOnce,
            PromptCompletion::SessionEvents,
        )?;
        let initialized = protocol
            .request(
                "initialize",
                json!({
                    "protocolVersion":1,
                    "clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false}},
                    "clientInfo":{"name":"cccc","version":env!("CARGO_PKG_VERSION")}
                }),
                STARTUP_TIMEOUT,
            )
            .await;
        let initialized = match initialized {
            Ok(value)
                if value.get("protocolVersion") == Some(&json!(1))
                    && value.pointer("/agentCapabilities/loadSession")
                        == Some(&Value::Bool(true)) =>
            {
                value
            }
            Ok(_) => {
                protocol.close().await;
                let _ = owner.stop();
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "OpenCode/Kilo ACP does not advertise protocol v1 with loadSession support",
                ));
            }
            Err(error) => {
                protocol.close().await;
                let _ = owner.stop();
                return Err(error);
            }
        };
        drop(initialized);
        let desired_agent = if purpose == SessionPurpose::VoiceAnalyst {
            Some(command::VOICE_ANALYST_AGENT)
        } else if purpose == SessionPurpose::VoiceSecretary {
            Some(command::VOICE_SECRETARY_AGENT)
        } else {
            prepared.agent.as_deref()
        };
        let initialized_session = session::initialize(
            &protocol,
            cwd,
            resume_session_id,
            mcp_server,
            prepared.model.as_deref(),
            desired_agent,
        )
        .await;
        let (session_id, resumed) = match initialized_session {
            Ok(value) => value,
            Err(error) => {
                protocol.close().await;
                let _ = owner.stop();
                return Err(error);
            }
        };
        if let Err(error) =
            lifecycle::attach(&protocol, &endpoint, username, &password, &session_id, cwd).await
        {
            protocol.close().await;
            let _ = owner.stop();
            return Err(error);
        }
        let mut tui_command = prepared.launch_prefix.clone();
        tui_command.extend(["attach".into(), endpoint]);
        tui_command.extend(prepared.tui_arguments.clone());
        tui_command.extend([
            "--session".into(),
            session_id.clone(),
            "--dir".into(),
            cwd.to_string_lossy().into_owned(),
        ]);
        return Ok(LaunchedOpenCode {
            protocol: super::ManagedProtocol::Acp(protocol),
            process: owner,
            session_id,
            tui_command,
            environment,
            resumed,
        });
    }
    Err(io::Error::new(
        io::ErrorKind::AddrInUse,
        format!(
            "OpenCode/Kilo authenticated backend could not start: {}",
            last_error.unwrap_or_else(|| "no loopback port was available".into())
        ),
    ))
}

async fn require_supported_version(
    executable: &str,
    cwd: &Path,
    environment: &BTreeMap<String, String>,
) -> io::Result<()> {
    let mut command = cccc_runtime::background_tokio_command(executable);
    command
        .arg("--version")
        .current_dir(cwd)
        .envs(environment)
        .kill_on_drop(true);
    let output = tokio::time::timeout(VERSION_PROBE_TIMEOUT, command.output())
        .await
        .map_err(|_| {
            io::Error::new(io::ErrorKind::TimedOut, "OpenCode version probe timed out")
        })??;
    if !output.status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "OpenCode version could not be verified for a managed V2 session",
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // A warning before the version can contain another program's version
    // or an IP address. Prefer the launcher's own line, as for Claude.
    let own = launcher_version(&stdout).or_else(|| launcher_version(&stderr));
    let version = own
        .or_else(|| parse_version(&stdout))
        .or_else(|| parse_version(&stderr))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "OpenCode returned an unrecognized version for a managed V2 session",
            )
        })?;
    if version < MIN_MANAGED_VERSION {
        let reason = if own.is_some() {
            NotStarted::Outdated
        } else {
            NotStarted::Process
        };
        return Err(not_started::error(
            reason,
            io::ErrorKind::Unsupported,
            format!(
                "OpenCode {}.{}.{} is unsupported; install official OpenCode V2 2.1.4 or newer",
                version.0, version.1, version.2
            ),
        ));
    }
    Ok(())
}

fn launcher_version(text: &str) -> Option<(u64, u64, u64)> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let raw = line
            .strip_prefix("opencode ")
            .or_else(|| line.strip_prefix("OpenCode "))
            .unwrap_or(line);
        launch_command::version_number(raw.strip_suffix(" (stable)").unwrap_or(raw))
    })
}

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    text.split_whitespace().find_map(|word| {
        let mut parts = word
            .trim_matches(|character: char| !character.is_ascii_digit() && character != '.')
            .split('.');
        Some((
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_official_opencode_versions() {
        assert_eq!(launcher_version("opencode v2.6.7"), Some((2, 6, 7)));
        assert_eq!(launcher_version("proxy 127.0.0.1"), None);
        assert_eq!(launcher_version("shim 1.2.3 ready"), None);
        assert_eq!(parse_version("1.18.27"), Some((1, 18, 27)));
        assert_eq!(
            parse_version("opencode 2.1.4 (stable)"),
            Some(MIN_MANAGED_VERSION)
        );
        assert_eq!(parse_version("unknown"), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_v1_before_the_v2_managed_backend() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().expect("tempdir");
        let executable = root.path().join("opencode");
        std::fs::write(
            &executable,
            "#!/bin/sh\necho 'proxy 127.0.0.1'\necho 1.18.13\n",
        )
        .expect("old OpenCode");
        let mut permissions = executable.metadata().expect("metadata").permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(&executable, permissions).expect("permissions");

        let error = require_supported_version(
            executable.to_str().expect("UTF-8 path"),
            root.path(),
            &BTreeMap::new(),
        )
        .await
        .expect_err("old OpenCode must fail closed");
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert_eq!(not_started::from_io(&error), Some(NotStarted::Outdated));
        assert!(error.to_string().contains("OpenCode V2 2.1.4 or newer"));

        std::fs::write(&executable, "#!/bin/sh\necho 2.1.4\n").expect("supported OpenCode");
        require_supported_version(
            executable.to_str().expect("UTF-8 path"),
            root.path(),
            &BTreeMap::new(),
        )
        .await
        .expect("minimum supported OpenCode");
    }
}
