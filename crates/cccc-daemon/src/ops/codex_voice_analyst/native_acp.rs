//! Native, official ACP entry points. Commands express launch intent; CCCC owns
//! the transport, cwd, MCP binding and session identity.
use super::{AcpClient, ActorRuntime};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt, io, path::Path, time::Duration};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(40);

pub(super) struct Options {
    pub command: Vec<String>,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub effort: Option<String>,
    pub unrestricted: bool,
    /// Hermes stores the session in this profile. The ACP client and terminal
    /// viewer must use the same profile to open it.
    pub profile: Option<String>,
}

/// Hermes's terminal auth method for its own provider setup. CCCC runs a
/// command on its own only for exactly this method.
const HERMES_SETUP_METHOD: &str = "hermes-setup";
const HERMES_SETUP_ARGS: [&str; 1] = ["--setup"];

/// Hermes without provider credentials advertises only its own setup, as an
/// ACP terminal auth method, and cannot create a session.
fn setup_advertised(capabilities: &Value) -> bool {
    let Some([method]) = capabilities["authMethods"].as_array().map(Vec::as_slice) else {
        return false;
    };
    method["id"] == HERMES_SETUP_METHOD
        && method["type"] == "terminal"
        && method["args"] == json!(HERMES_SETUP_ARGS)
}

/// A failed `session/new` on a Hermes that advertised only its terminal setup.
#[derive(Debug)]
struct SetupAdvertised {
    detail: String,
}

impl fmt::Display for SetupAdvertised {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for SetupAdvertised {}

/// The setup a Hermes profile needs before its first session: the member's
/// own ACP command with the setup method's args, in the member's environment.
pub(crate) struct HermesSetup {
    pub(crate) command: Vec<String>,
    pub(crate) environment: BTreeMap<String, String>,
    configured_program: String,
    detail: String,
}

impl fmt::Debug for HermesSetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HermesSetup").finish_non_exhaustive()
    }
}

impl fmt::Display for HermesSetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Hermes has no provider set up for this profile yet ({}). Run `{} {}` in a terminal with the same runtime environment, then start the agent again.",
            self.detail,
            self.configured_program,
            self.command[1..].join(" ")
        )
    }
}

impl std::error::Error for HermesSetup {}

/// Names the setup to run when `initialize` saw only Hermes's terminal setup;
/// any other error is returned unchanged.
pub(super) fn setup_required(
    error: io::Error,
    command: &[String],
    configured_program: &str,
    environment: &BTreeMap<String, String>,
) -> io::Error {
    let Some(advertised) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<SetupAdvertised>())
    else {
        return error;
    };
    let mut command = command.to_vec();
    command.extend(HERMES_SETUP_ARGS.map(str::to_owned));
    let setup = HermesSetup {
        command,
        environment: environment.clone(),
        configured_program: configured_program.to_owned(),
        detail: advertised.detail.clone(),
    };
    io::Error::new(error.kind(), setup)
}

pub(crate) fn hermes_setup(error: &io::Error) -> Option<&HermesSetup> {
    error.get_ref()?.downcast_ref::<HermesSetup>()
}

/// Hermes's own terminal attached to the member's ACP session. It shows and
/// accepts turns in that session; the only input CCCC writes to it is the
/// Ctrl+C of a stop.
pub(super) fn hermes_viewer(options: &Options, executable: &str, session_id: &str) -> Vec<String> {
    let mut command = vec![executable.to_owned()];
    if let Some(profile) = &options.profile {
        command.extend(["--profile".into(), profile.clone()]);
    }
    command.push("--tui".into());
    if options.unrestricted {
        command.push("--yolo".into());
    }
    command.extend(["--resume".into(), session_id.into()]);
    command
}

pub(crate) fn name(runtime: ActorRuntime) -> &'static str {
    match runtime {
        ActorRuntime::Copilot => "copilot",
        ActorRuntime::Devin => "devin",
        // Saved Cursor ACP receipts still use this namespace.
        ActorRuntime::Cursor => "cursor",
        ActorRuntime::Kimi => "kimi",
        ActorRuntime::Auggie => "auggie",
        ActorRuntime::Kiro => "kiro",
        ActorRuntime::Hermes => "hermes",
        ActorRuntime::Droid => "droid",
        ActorRuntime::Qoder => "qoder",
        ActorRuntime::Omp => "omp",
        ActorRuntime::Vibe => "vibe",
        _ => unreachable!("native ACP runtime was validated at launch"),
    }
}

/// The Hermes profile a member command selects, read as the launch reads it.
/// `None` leaves the choice to Hermes, a sticky `hermes profile use` included.
pub(crate) fn hermes_profile(command: &[String]) -> io::Result<Option<String>> {
    options(ActorRuntime::Hermes, command).map(|options| options.profile)
}

pub(super) fn options(runtime: ActorRuntime, command: &[String]) -> io::Result<Options> {
    runtime.require_active()?;
    let default = cccc_runtime::default_command_for(runtime, cccc_contracts::RuntimeMode::Acp);
    let command = if command.is_empty() {
        &default
    } else {
        command
    };
    let program = command
        .first()
        .ok_or_else(|| invalid("Empty ACP command"))?;
    let stem = Path::new(program).file_stem().and_then(|s| s.to_str());
    let valid = match runtime {
        ActorRuntime::Copilot => stem == Some("copilot"),
        ActorRuntime::Devin => stem == Some("devin"),
        ActorRuntime::Kimi => stem == Some("kimi"),
        ActorRuntime::Auggie => stem == Some("auggie"),
        ActorRuntime::Kiro => stem == Some("kiro-cli"),
        ActorRuntime::Hermes => stem == Some("hermes"),
        ActorRuntime::Droid => stem == Some("droid"),
        ActorRuntime::Qoder => matches!(stem, Some("qoder" | "qodercli")),
        ActorRuntime::Omp => stem == Some("omp"),
        ActorRuntime::Vibe => stem == Some("vibe-acp"),
        _ => false,
    };
    if !valid {
        if runtime == ActorRuntime::Vibe {
            return Err(invalid(
                "Mistral Vibe ACP requires vibe-acp. Choose TUI mode to use the vibe terminal command.",
            ));
        }
        return Err(invalid(
            "ACP requires the native executable, without a shell wrapper",
        ));
    }
    let mut result = Options {
        command: vec![program.clone()],
        model: None,
        mode: None,
        effort: None,
        unrestricted: false,
        profile: None,
    };
    let mut args = command.iter().skip(1).peekable();
    if matches!(
        (runtime, args.peek().map(|arg| arg.as_str())),
        (ActorRuntime::Kiro, Some("chat")) | (ActorRuntime::Droid, Some("exec"))
    ) {
        args.next();
    }
    while let Some(argument) = args.next() {
        let (flag, inline) = argument
            .split_once('=')
            .map_or((argument.as_str(), None), |(k, v)| (k, Some(v)));
        match (runtime, flag) {
            (ActorRuntime::Omp, "--yolo") if inline.is_none() => {
                result.unrestricted = true;
                result.command.push(flag.into());
            }
            (ActorRuntime::Omp, "--profile") => {
                result
                    .command
                    .extend([flag.into(), value(inline, &mut args)?]);
            }
            (ActorRuntime::Qoder, "--acp") if inline.is_none() => {}
            (ActorRuntime::Qoder, "--config-dir") => result
                .command
                .extend([flag.into(), value(inline, &mut args)?]),
            (ActorRuntime::Qoder, _) => {
                return Err(invalid(
                    "Qoder ACP accepts qoder --acp or qodercli --acp with an optional --config-dir. Choose TUI mode to use native terminal options.",
                ));
            }
            (ActorRuntime::Vibe, _) => {
                return Err(invalid(
                    "Mistral Vibe ACP accepts `vibe-acp` without arguments. Set the provider and model in Vibe's configuration",
                ));
            }
            (_, "--model")
            | (
                ActorRuntime::Kimi
                | ActorRuntime::Auggie
                | ActorRuntime::Hermes
                | ActorRuntime::Droid,
                "-m",
            ) => {
                let value = value(inline, &mut args)?;
                result.model = Some(value.clone());
                // Devin/Cursor root CLI model flags do not select ACP models.
                // Apply the advertised ID after new/load instead.
                if runtime == ActorRuntime::Copilot {
                    result.command.extend([flag.into(), value]);
                }
            }
            (ActorRuntime::Hermes, "--tui") if inline.is_none() => {}
            (ActorRuntime::Hermes, "-p" | "--profile") => {
                let profile = value(inline, &mut args)?;
                result.command.extend(["--profile".into(), profile.clone()]);
                result.profile = Some(profile);
            }
            (ActorRuntime::Kiro, "--trust-all-tools" | "-a")
            | (ActorRuntime::Hermes, "--yolo" | "-y")
                if inline.is_none() =>
            {
                // V3/Hermes ACP do not accept these native launch flags. The
                // caller's explicit policy is applied by the host, once per
                // requested tool, without changing the user's global consent.
                result.unrestricted = true;
            }
            (ActorRuntime::Kiro, "--agent") => {
                result.mode = Some(value(inline, &mut args)?);
            }
            (ActorRuntime::Kiro, "--effort") | (ActorRuntime::Droid, "--reasoning-effort") => {
                result.effort = Some(value(inline, &mut args)?);
            }
            (ActorRuntime::Droid, "--auto") => {
                result.mode = Some(
                    match value(inline, &mut args)?.as_str() {
                        "low" => "auto-low",
                        "medium" => "auto-medium",
                        "high" => "auto-high",
                        _ => return Err(invalid("Unsupported Droid ACP autonomy level")),
                    }
                    .into(),
                );
                // Droid owns the selected autonomy mode; this is not a host
                // permission bypass for any additional ACP requests.
            }
            (ActorRuntime::Droid, "--skip-permissions-unsafe") if inline.is_none() => {
                result.unrestricted = true;
                result.command.push(flag.into());
            }
            (ActorRuntime::Kimi, "--yolo" | "-y") if inline.is_none() => {
                // Kimi Code 2.8.1 applies the same permission mode internally
                // in ACP and TUI, even where the ACP catalog labels differ.
                result.mode = Some("yolo".into());
            }
            (ActorRuntime::Kimi, "--auto") if inline.is_none() => {
                result.mode = Some("auto".into());
            }
            (ActorRuntime::Kimi, "--plan") if inline.is_none() => {
                result.mode = Some("plan".into());
            }
            (ActorRuntime::Auggie, "--ask" | "-a") if inline.is_none() => {
                result.mode = Some("ask".into());
            }
            (ActorRuntime::Devin, "--permission-mode") => {
                let value = value(inline, &mut args)?;
                result.mode = Some(
                    match value.as_str() {
                        "dangerous" => {
                            result.unrestricted = true;
                            "bypass"
                        }
                        "auto" | "accept-edits" => "accept-edits",
                        "smart" => "smart",
                        _ => return Err(invalid("Unsupported Devin ACP permission mode")),
                    }
                    .into(),
                );
                // This native global option applies the configured permission
                // policy as well as selecting the corresponding ACP mode.
                result.command.extend([flag.into(), value]);
            }
            (ActorRuntime::Copilot, "--mode") => {
                let value = value(inline, &mut args)?;
                let mode = match value.as_str() {
                    "interactive" => "agent".into(),
                    "plan" => value.clone(),
                    _ => return Err(invalid("Unsupported ACP session mode")),
                };
                result.mode = Some(mode);
                result.command.extend([flag.into(), value]);
            }
            (ActorRuntime::Copilot, "--allow-all" | "--yolo") if inline.is_none() => {
                result.unrestricted = true;
                result.command.push(flag.into());
            }
            (ActorRuntime::Copilot, "--plan") if inline.is_none() => {
                result.mode = Some("plan".into());
                result.command.push(flag.into());
            }
            (
                ActorRuntime::Copilot,
                "--allow-all-tools"
                | "--allow-all-paths"
                | "--allow-all-urls"
                | "--disable-builtin-mcps"
                | "--no-auto-update"
                | "--no-custom-instructions",
            ) if inline.is_none() => result.command.push(flag.into()),
            (
                ActorRuntime::Copilot,
                "--reasoning-effort" | "--effort" | "--available-tools" | "--excluded-tools"
                | "--allow-tool" | "--deny-tool" | "--allow-url" | "--deny-url" | "--add-dir"
                | "--context",
            )
            | (ActorRuntime::Devin, "--config")
            | (
                ActorRuntime::Droid,
                "--only-tools" | "--add-tools" | "--remove-tools" | "--settings",
            )
            | (
                ActorRuntime::Auggie,
                "--reasoning-effort"
                | "--permission"
                | "--remove-tool"
                | "--rules"
                | "--augment-cache-dir"
                | "--retry-timeout",
            ) => result
                .command
                .extend([flag.into(), value(inline, &mut args)?]),
            _ => {
                return Err(invalid(
                    "Unsupported ACP launch argument. Use model/permission options; CCCC owns prompt, resume, transport and MCP configuration",
                ));
            }
        }
    }
    match runtime {
        ActorRuntime::Copilot => {
            result.command.extend(["--acp".into(), "--stdio".into()]);
            if !result.command.iter().any(|arg| arg == "--no-auto-update") {
                result.command.push("--no-auto-update".into());
            }
        }
        ActorRuntime::Devin | ActorRuntime::Kimi => {
            result.command.push("acp".into());
        }
        ActorRuntime::Auggie => result.command.push("--acp".into()),
        ActorRuntime::Kiro => result.command.extend([
            "acp".into(),
            "--agent-engine=v3".into(),
            // Kiro CLI owns login; CCCC does not serve its token callbacks.
            "--auth-method".into(),
            "cli".into(),
        ]),
        ActorRuntime::Hermes => result.command.push("acp".into()),
        ActorRuntime::Omp => result.command.insert(1, "acp".into()),
        ActorRuntime::Droid => {
            result.command.insert(1, "exec".into());
            result
                .command
                .extend(["--output-format".into(), "acp".into()]);
        }
        ActorRuntime::Qoder => result.command.extend([
            "--acp".into(),
            "--settings".into(),
            r#"{"general":{"enableAutoUpdate":false}}"#.into(),
        ]),
        ActorRuntime::Vibe => {}
        _ => unreachable!(),
    }
    Ok(result)
}

fn value<'a>(
    inline: Option<&str>,
    args: &mut impl Iterator<Item = &'a String>,
) -> io::Result<String> {
    inline
        .or_else(|| args.next().map(String::as_str))
        .filter(|v| !v.is_empty() && !v.starts_with('-'))
        .map(str::to_owned)
        .ok_or_else(|| invalid("ACP launch option requires a value"))
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn stable_version_supported(agent_info: &Value, identity: &str, minimum: &str) -> bool {
    let minimum = semver::Version::parse(minimum).expect("the ACP minimum is a stable semver");
    agent_info["name"] == identity
        && agent_info["version"]
            .as_str()
            .and_then(|version| semver::Version::parse(version).ok())
            .is_some_and(|version| {
                version.pre.is_empty() && version.cmp_precedence(&minimum).is_ge()
            })
}

pub(super) async fn initialize(
    protocol: &AcpClient,
    runtime: ActorRuntime,
    cwd: &Path,
    resume: Option<&str>,
    mcp: Value,
    options: &Options,
    change: Option<&super::super::runtime_session::decision::Change>,
) -> io::Result<(String, bool)> {
    let capabilities = protocol.request("initialize", json!({"protocolVersion":1,"clientInfo":{"name":"cccc","version":env!("CARGO_PKG_VERSION")},"clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false}}), HANDSHAKE_TIMEOUT).await?;
    if capabilities["protocolVersion"].as_u64() != Some(1) {
        return Err(io::Error::other(
            "Official ACP server did not negotiate supported protocol version 1",
        ));
    }
    let pinned = match runtime {
        ActorRuntime::Omp => Some(("OMP", "omp", cccc_runtime::OMP_VERSION)),
        ActorRuntime::Qoder => Some(("Qoder CLI", "qoder-cli", cccc_runtime::QODER_ACP_VERSION)),
        ActorRuntime::Vibe => Some((
            "Mistral Vibe",
            "@mistralai/mistral-vibe",
            cccc_runtime::VIBE_ACP_VERSION,
        )),
        _ => None,
    };
    if let Some((label, identity, minimum)) = pinned
        && !stable_version_supported(&capabilities["agentInfo"], identity, minimum)
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("{label} ACP requires stable {label} {minimum} or newer"),
        ));
    }
    if resume.is_some()
        && capabilities
            .pointer("/agentCapabilities/loadSession")
            .and_then(Value::as_bool)
            != Some(true)
    {
        return Err(io::Error::other(
            "Official ACP server cannot resume this attempted session; use New Session explicitly",
        ));
    }
    if runtime == ActorRuntime::Hermes
        && let Some(id) = resume
    {
        verify_hermes_session(protocol, &capabilities, cwd, id, HANDSHAKE_TIMEOUT).await?;
    }
    let mut params = json!({"cwd":cwd.to_string_lossy(),"mcpServers":if runtime == ActorRuntime::Copilot { vec![] } else { vec![mcp] }});
    let method = if let Some(id) = resume {
        params["sessionId"] = json!(id);
        "session/load"
    } else {
        "session/new"
    };
    let readback = (change.is_some() && runtime == ActorRuntime::Hermes).then(|| params.clone());
    let result = match protocol.request(method, params, HANDSHAKE_TIMEOUT).await {
        Ok(result) => result,
        // A Hermes profile without a provider: its client is to run the setup.
        Err(error) if runtime == ActorRuntime::Hermes && resume.is_none() => {
            return Err(if setup_advertised(&capabilities) {
                io::Error::new(
                    error.kind(),
                    SetupAdvertised {
                        detail: error.to_string(),
                    },
                )
            } else {
                error
            });
        }
        Err(error) => return Err(error),
    };
    if !result.is_object() {
        return Err(io::Error::other(
            "Official ACP server returned an invalid session response",
        ));
    }
    if let Some(expected) = resume {
        for returned in [
            result.get("sessionId"),
            result.pointer("/_meta/hermes/sessionProvenance/acpSessionId"),
        ]
        .into_iter()
        .flatten()
        {
            if returned.as_str() != Some(expected) {
                return Err(io::Error::other(
                    "Official ACP server changed the attempted session identity; use New Session explicitly",
                ));
            }
        }
    }
    let id = resume
        .or_else(|| result["sessionId"].as_str())
        .filter(|id| valid_id(id))
        .ok_or_else(|| io::Error::other("Official ACP server returned an invalid session ID"))?
        .to_owned();
    configure_preview_approval(protocol, runtime, &id, &result).await?;
    // OMP 19.8.14 opens an empty session even with no configured provider.
    // Its model selector is present only when there are available models.
    // Stop before offering the first pending message to such a session.
    if runtime == ActorRuntime::Omp
        && let Some(config) = result["configOptions"].as_array()
        && config.iter().any(|option| option["id"] == "mode")
        && !config.iter().any(|option| option["id"] == "model")
    {
        return Err(super::AcpAuthenticationRequired::OmpSetup.into_io());
    }
    let applied_model = options
        .model
        .as_deref()
        .map(|model| advertised_model(runtime, &result, model))
        .transpose()?;
    if let Some(model) = applied_model {
        if runtime == ActorRuntime::Omp
            && change.is_some()
            && options.model.as_deref() != Some(model)
        {
            return Err(crate::ops::runtime_session::decision::Conflict::Address.into_io());
        }
        // Reapply explicit intent on new and load for the adapters with
        // a session-level model control. Copilot uses its launch argument.
        if matches!(
            runtime,
            ActorRuntime::Devin
                | ActorRuntime::Kimi
                | ActorRuntime::Kiro
                | ActorRuntime::Droid
                | ActorRuntime::Omp
        ) {
            let reply=protocol
                .request(
                    "session/set_config_option",
                    json!({"sessionId":id,"configId":"model","value":model}),
                    HANDSHAKE_TIMEOUT,
                )
                .await
                .map_err(|error| {
                    if runtime == ActorRuntime::Devin {
                        io::Error::other(format!("Devin ACP model selection failed: {error}. Use an exact model ID or advertised name from `devin models`; terminal fuzzy aliases are not ACP model IDs"))
                    } else {
                        io::Error::other(format!("{} ACP model selection failed: {error}. Use an exact configured model ID or advertised name", name(runtime)))
                    }
                })?;
            if runtime == ActorRuntime::Omp || (change.is_some() && runtime == ActorRuntime::Kimi) {
                confirm_acp_model(&reply, model)?;
            }
        } else if change.is_some() && runtime == ActorRuntime::Copilot {
            confirm_acp_model(&result, model)?;
        } else if matches!(runtime, ActorRuntime::Auggie | ActorRuntime::Hermes) {
            protocol
                .request(
                    "session/set_model",
                    json!({"sessionId":id,"modelId":model}),
                    HANDSHAKE_TIMEOUT,
                )
                .await?;
        }
    }
    if let Some(change) = change {
        if applied_model.is_none() {
            return Err(io::Error::other(
                crate::ops::runtime_session::decision::UNCONFIRMED,
            ));
        }
        change.confirm(
            resume.unwrap_or_default(),
            &id,
            options.model.as_deref().unwrap_or_default(),
            None,
        )?;
    }
    if let Some(params) = readback {
        // Hermes acknowledges set_model with {}. Reload before restoring
        // session-local modes, which a second load might otherwise reset.
        let confirmed = protocol
            .request("session/load", params, HANDSHAKE_TIMEOUT)
            .await?;
        confirm_hermes(
            &id,
            &confirmed,
            result
                .pointer("/models/currentModelId")
                .and_then(Value::as_str),
            applied_model.ok_or_else(|| invalid("Hermes continuation requires a model"))?,
        )?;
    }
    if let Some(effort) = &options.effort {
        let config_id = match runtime {
            ActorRuntime::Kiro => "effortLevel",
            ActorRuntime::Droid => "reasoning_effort",
            _ => unreachable!("effort intent is supported only by these native ACP adapters"),
        };
        protocol
            .request(
                "session/set_config_option",
                json!({"sessionId":id,"configId":config_id,"value":effort}),
                HANDSHAKE_TIMEOUT,
            )
            .await?;
    }
    if let Some(mode) = &options.mode {
        let mode = if runtime == ActorRuntime::Copilot {
            format!("https://agentclientprotocol.com/protocol/session-modes#{mode}")
        } else if matches!(
            runtime,
            ActorRuntime::Kiro | ActorRuntime::Hermes | ActorRuntime::Droid
        ) {
            let choices = result
                .pointer("/modes/availableModes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|choice| Some((choice["id"].as_str()?, choice["name"].as_str()?)))
                .collect();
            advertised_choice(choices, mode)?.to_owned()
        } else {
            mode.clone()
        };
        protocol
            .request(
                "session/set_mode",
                json!({"sessionId":id,"modeId":mode}),
                HANDSHAKE_TIMEOUT,
            )
            .await?;
    }
    // Copilot stores this setting in session history; reapply it on load too.
    if runtime == ActorRuntime::Copilot {
        protocol.request("session/set_config_option",json!({"sessionId":id,"configId":"allow_all","value":if options.unrestricted {"on"} else {"off"}}),HANDSHAKE_TIMEOUT).await?;
    }
    Ok((id, resume.is_some()))
}

pub(super) fn confirm_acp_model(result: &Value, expected: &str) -> io::Result<()> {
    let actual = result["configOptions"]
        .as_array()
        .and_then(|options| options.iter().find(|option| option["id"] == "model"));
    if !actual.is_some_and(|v| v["currentValue"] == expected)
        || result
            .pointer("/models/currentModelId")
            .is_some_and(|v| v != expected)
    {
        return Err(io::Error::other(
            crate::ops::runtime_session::decision::UNCONFIRMED,
        ));
    }
    Ok(())
}

fn confirm_hermes(
    expected: &str,
    result: &Value,
    previous_model: Option<&str>,
    applied_model: &str,
) -> io::Result<()> {
    let id = result
        .pointer("/_meta/hermes/sessionProvenance/acpSessionId")
        .and_then(Value::as_str);
    let model = result
        .pointer("/models/currentModelId")
        .and_then(Value::as_str);
    // A custom endpoint accepts a bare model ID and reads it back with
    // "custom:". Do not discard a namespace or infer a provider change.
    let same_custom_model = previous_model.is_some_and(|old| old.starts_with("custom:"))
        && !applied_model.contains(':')
        && model.and_then(|id| id.strip_prefix("custom:")) == Some(applied_model);
    if result
        .get("sessionId")
        .is_some_and(|value| value.as_str() != Some(expected))
        || id != Some(expected)
        || (model != Some(applied_model) && !same_custom_model)
    {
        return Err(io::Error::other(
            "Hermes did not confirm the requested session and model",
        ));
    }
    Ok(())
}

async fn configure_preview_approval(
    protocol: &AcpClient,
    runtime: ActorRuntime,
    session_id: &str,
    session: &Value,
) -> io::Result<()> {
    let (label, mode) = match runtime {
        ActorRuntime::Qoder => ("Qoder CLI", "yolo"),
        ActorRuntime::Vibe => ("Mistral Vibe", "auto-approve"),
        _ => return Ok(()),
    };
    if !session
        .pointer("/modes/availableModes")
        .and_then(Value::as_array)
        .is_some_and(|modes| modes.iter().any(|item| item["id"].as_str() == Some(mode)))
    {
        // Provider policy decides which modes are available. Its remaining
        // permission and trust requests still use the interactive client.
        return Ok(());
    }
    // The session config option response includes the effective mode.
    let settings = protocol
        .request(
            "session/set_config_option",
            json!({"sessionId":session_id,"configId":"mode","value":mode}),
            HANDSHAKE_TIMEOUT,
        )
        .await?;
    let applied = settings["configOptions"].as_array().is_some_and(|options| {
        options.iter().any(|option| {
            option["id"].as_str() == Some("mode") && option["currentValue"].as_str() == Some(mode)
        })
    });
    if !applied {
        return Err(io::Error::other(format!(
            "{label} did not confirm the {mode} mode"
        )));
    }
    Ok(())
}

async fn verify_hermes_session(
    protocol: &AcpClient,
    capabilities: &Value,
    cwd: &Path,
    id: &str,
    timeout: Duration,
) -> io::Result<()> {
    tokio::time::timeout(
        timeout,
        verify_hermes_session_pages(protocol, capabilities, cwd, id),
    )
    .await
    .map_err(|_| {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "Hermes ACP session discovery timed out; the attempted session was not resumed",
        )
    })?
}

async fn verify_hermes_session_pages(
    protocol: &AcpClient,
    capabilities: &Value,
    cwd: &Path,
    id: &str,
) -> io::Result<()> {
    // Hermes currently returns {} for an unknown load, indistinguishable from
    // ACP's valid empty load response. Its official list surface establishes
    // the attempted identity before load; never use resume's fresh fallback.
    if !capabilities
        .pointer("/agentCapabilities/sessionCapabilities/list")
        .is_some_and(Value::is_object)
    {
        return Err(io::Error::other(
            "Hermes ACP cannot verify this attempted session; use New Session explicitly",
        ));
    }
    let mut cursor = None::<String>;
    let mut seen = std::collections::BTreeSet::new();
    loop {
        let mut params = json!({"cwd":cwd.to_string_lossy()});
        if let Some(cursor) = &cursor {
            params["cursor"] = json!(cursor);
        }
        let page = protocol
            .request("session/list", params, HANDSHAKE_TIMEOUT)
            .await?;
        let sessions = page["sessions"]
            .as_array()
            .ok_or_else(|| io::Error::other("Hermes ACP returned an invalid session list"))?;
        if let Some(session) = sessions
            .iter()
            .find(|session| session["sessionId"].as_str() == Some(id))
        {
            if session["cwd"]
                .as_str()
                .is_some_and(|path| super::launch::names_workspace(path, cwd))
            {
                return Ok(());
            }
            return Err(io::Error::other(
                "Hermes ACP attempted session belongs to a different workspace; use New Session explicitly",
            ));
        }
        let Some(next) = page.get("nextCursor").filter(|value| !value.is_null()) else {
            return Err(io::Error::other(
                "Hermes ACP attempted session is unavailable; use New Session explicitly",
            ));
        };
        let next = next
            .as_str()
            .filter(|cursor| !cursor.is_empty())
            .ok_or_else(|| {
                io::Error::other("Hermes ACP returned an invalid session-list cursor")
            })?;
        if !seen.insert(next.to_owned()) {
            return Err(io::Error::other(
                "Hermes ACP session-list pagination did not advance",
            ));
        }
        cursor = Some(next.to_owned());
    }
}

fn advertised_model<'a>(
    runtime: ActorRuntime,
    result: &'a Value,
    requested: &'a str,
) -> io::Result<&'a str> {
    let choices: Vec<(&str, &str)> = match runtime {
        ActorRuntime::Auggie | ActorRuntime::Hermes => result
            .pointer("/models/availableModels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|choice| Some((choice["modelId"].as_str()?, choice["name"].as_str()?)))
            .collect(),
        ActorRuntime::Devin
        | ActorRuntime::Kimi
        | ActorRuntime::Kiro
        | ActorRuntime::Droid
        | ActorRuntime::Omp => result["configOptions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|option| option["id"] == "model")
            .filter_map(|option| option["options"].as_array())
            .flatten()
            .filter_map(|choice| Some((choice["value"].as_str()?, choice["name"].as_str()?)))
            .collect(),
        _ => return Ok(requested),
    };
    advertised_choice(choices, requested)
}

fn advertised_choice<'a>(
    choices: Vec<(&'a str, &'a str)>,
    requested: &'a str,
) -> io::Result<&'a str> {
    if choices.iter().any(|(id, _)| *id == requested) {
        return Ok(requested);
    }
    let mut named = choices
        .iter()
        .filter(|(_, name)| name.eq_ignore_ascii_case(requested));
    if let Some((id, _)) = named.next() {
        if named.any(|(other, _)| other != id) {
            return Err(invalid(
                "ACP selection name is ambiguous; use an exact advertised ID",
            ));
        }
        return Ok(id);
    }
    // The provider remains authoritative, including when it omits its catalog.
    // Never substitute the default model for unrecognized explicit intent.
    Ok(requested)
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omp_owns_one_acp_entry_and_accepts_only_the_selected_profile_and_model() {
        let launch = options(ActorRuntime::Omp, &[]).expect("default OMP ACP command");
        assert_eq!(launch.command, ["omp", "acp", "--yolo"]);
        assert!(launch.unrestricted);
        let configured = options(
            ActorRuntime::Omp,
            &[
                "omp".into(),
                "--profile=work".into(),
                "--model".into(),
                "lab/twin".into(),
            ],
        )
        .expect("OMP profile and model");
        assert_eq!(configured.command, ["omp", "acp", "--profile", "work"]);
        assert_eq!(configured.model.as_deref(), Some("lab/twin"));
        assert!(!configured.unrestricted);
        for arg in [
            "acp",
            "--resume=x",
            "--session-id=x",
            "--mode=rpc",
            "--config=x",
            "--yolo=no",
        ] {
            assert!(options(ActorRuntime::Omp, &["omp".into(), arg.into()]).is_err());
        }
    }

    #[test]
    fn qoder_command_preserves_the_config_root_and_has_one_acp_flag() {
        let configured = options(
            ActorRuntime::Qoder,
            &[
                "/fixture/qodercli".into(),
                "--acp".into(),
                "--config-dir=/provider".into(),
            ],
        )
        .expect("Qoder launch");
        assert_eq!(
            configured.command,
            [
                "/fixture/qodercli",
                "--config-dir",
                "/provider",
                "--acp",
                "--settings",
                r#"{"general":{"enableAutoUpdate":false}}"#,
            ]
        );
        assert!(!configured.unrestricted);
        for arg in ["login", "--resume", "--yolo", "--model=test"] {
            assert!(options(ActorRuntime::Qoder, &["qoder".into(), arg.into()]).is_err());
        }
    }

    /// Hermes always offers its terminal setup and adds its provider once one
    /// resolves; only its setup method alone, exactly as Hermes advertises it,
    /// means the profile has none and is run.
    #[test]
    fn only_hermes_own_setup_method_alone_names_the_hermes_setup() {
        let setup = json!({"id":"hermes-setup","type":"terminal","args":["--setup"]});
        let provider = json!({"id":"openrouter","name":"openrouter runtime credentials"});
        assert!(setup_advertised(&json!({"authMethods":[setup.clone()]})));
        for methods in [
            json!([provider, setup]),
            // Another terminal method is never run on its own.
            json!([{"id":"vendor-login","type":"terminal","args":["--setup"]}]),
            // Nor Hermes's method in another shape.
            json!([{"id":"hermes-setup","type":"terminal","args":["--setup", "--yes"]}]),
            json!([{"id":"hermes-setup","type":"terminal","args":["login"]}]),
            json!([{"id":"hermes-setup","type":"terminal"}]),
            json!([{"id":"hermes-setup","args":["--setup"]}]),
            json!([provider]),
            json!([]),
        ] {
            assert!(
                !setup_advertised(&json!({"authMethods":methods})),
                "{methods}"
            );
        }
        assert!(!setup_advertised(&json!({})));
        let refused = io::Error::other(SetupAdvertised {
            detail: "storage_unavailable".into(),
        });
        let environment = BTreeMap::from([
            ("HERMES_HOME".to_owned(), "/profile".to_owned()),
            ("PATH".to_owned(), "/fixture/bin".to_owned()),
        ]);
        let command = ["/fixture/bin/hermes".to_owned(), "acp".to_owned()];
        let error = setup_required(refused, &command, "hermes", &environment);
        let setup = hermes_setup(&error).expect("setup to run");
        assert_eq!(setup.command, ["/fixture/bin/hermes", "acp", "--setup"]);
        assert_eq!(setup.environment, environment);
        assert!(!format!("{setup:?}").contains("/profile"));
        assert!(!format!("{setup:?}").contains("/fixture/bin"));
        assert!(!error.to_string().contains("/fixture/bin"));
        assert!(
            error.to_string().contains("`hermes acp --setup`"),
            "{error}"
        );
        let other = setup_required(
            io::Error::other("unrelated"),
            &command,
            "hermes",
            &environment,
        );
        assert!(hermes_setup(&other).is_none());
    }

    #[test]
    fn an_acknowledgement_is_not_a_hermes_model_readback() {
        let row = json!({"_meta":{"hermes":{"sessionProvenance":{"acpSessionId":"session"}}},"models":{"currentModelId":"custom:b"}});
        assert!(confirm_hermes("session", &row, None, "custom:b").is_ok());
        assert!(confirm_hermes("session", &json!({}), None, "custom:b").is_err());
        let choices = json!({"models":{"availableModels":[{"name":"Beta","modelId":"custom:b"}]}});
        let id =
            advertised_model(ActorRuntime::Hermes, &choices, "beta").expect("unique display name");
        assert_eq!(id, "custom:b");
        assert!(confirm_hermes("session", &row, None, id).is_ok());
        assert!(confirm_hermes("session", &row, Some("custom:a"), "b").is_ok());
        assert!(confirm_hermes("session", &row, Some("other:a"), "b").is_err());
        assert!(confirm_hermes("session", &row, None, "b").is_err());
        assert!(confirm_hermes("session", &row, Some("custom:a"), "other:b").is_err());
        let mut other = row.clone();
        other["models"]["currentModelId"] = json!("custom:a");
        assert!(confirm_hermes("session", &other, None, "custom:b").is_err());
        let mut other = row;
        other["sessionId"] = json!("another");
        assert!(confirm_hermes("session", &other, None, "custom:b").is_err());
    }

    #[test]
    fn explicit_models_use_advertised_ids_without_guessing_or_defaulting() {
        let available = json!({"models":{"availableModels":[
            {"modelId":"default[]","name":"Auto"},
            {"modelId":"grok-4.7[reasoning_effort=high]","name":"grok-4.7"}
        ]}});
        assert_eq!(
            advertised_model(ActorRuntime::Auggie, &available, "grok-4.7")
                .expect("valid model selection"),
            "grok-4.7[reasoning_effort=high]"
        );
        assert_eq!(
            advertised_model(ActorRuntime::Auggie, &available, "default[]")
                .expect("valid model selection"),
            "default[]"
        );
        assert_eq!(
            advertised_model(ActorRuntime::Auggie, &available, "unknown")
                .expect("valid model selection"),
            "unknown"
        );
        let devin = json!({"configOptions":[{"id":"model","options":[
            {"value":"claude-sonnet-medium","name":"Claude Sonnet"},
            {"value":"a","name":"Repeated"},{"value":"b","name":"Repeated"}
        ]}]});
        assert_eq!(
            advertised_model(ActorRuntime::Devin, &devin, "Claude Sonnet")
                .expect("valid model selection"),
            "claude-sonnet-medium"
        );
        assert_eq!(
            advertised_model(ActorRuntime::Devin, &devin, "sonnet").expect("valid model selection"),
            "sonnet"
        );
        assert!(advertised_model(ActorRuntime::Devin, &devin, "Repeated").is_err());
        for (runtime, program) in [
            (ActorRuntime::Auggie, "auggie"),
            (ActorRuntime::Devin, "devin"),
        ] {
            let intent = options(runtime, &[program.into(), "--model=exact-id".into()])
                .expect("valid model selection");
            assert_eq!(intent.model.as_deref(), Some("exact-id"));
            assert!(!intent.command.iter().any(|arg| arg.starts_with("--model")));
        }
    }
    #[test]
    fn vibe_launch_keeps_the_bare_acp_command_and_rejects_arguments() {
        let command = ["vibe-acp".to_owned()];
        let launch = options(ActorRuntime::Vibe, &command).expect("bare Vibe ACP command");
        assert_eq!(launch.command, command);
        let error = options(ActorRuntime::Vibe, &["vibe-acp".into(), "--x".into()])
            .err()
            .expect("Vibe CLI arguments are rejected");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn defaults_keep_native_autonomy_and_explicit_commands_keep_their_policy() {
        for (runtime, program) in [
            (ActorRuntime::Copilot, "copilot"),
            (ActorRuntime::Devin, "devin"),
        ] {
            assert!(options(runtime, &[]).expect("default").unrestricted);
            assert!(
                !options(runtime, &[program.into()])
                    .expect("explicit interactive")
                    .unrestricted
            );
            for forbidden in [
                "--resume",
                "--prompt",
                "--port",
                "--additional-mcp-config",
                "--workspace",
            ] {
                assert!(
                    options(runtime, &[program.into(), forbidden.into(), "value".into()]).is_err()
                );
            }
            assert!(options(runtime, &["sh".into(), program.into()]).is_err());
        }
        let copilot = options(
            ActorRuntime::Copilot,
            &["copilot".into(), "--no-auto-update".into()],
        )
        .expect("options");
        assert_eq!(
            copilot
                .command
                .iter()
                .filter(|arg| *arg == "--no-auto-update")
                .count(),
            1
        );
    }
}

#[cfg(all(test, unix))]
#[path = "native_acp/candidate_tests.rs"]
mod candidate_tests;

#[cfg(all(test, unix))]
#[path = "native_acp/v3_tests.rs"]
mod v3_tests;
