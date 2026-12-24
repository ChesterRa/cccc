use anyhow::{Context, Result, bail};
use cccc_core::HomeLayout;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::args::SetupArgs;

const SUPPORTED: &[&str] = &[
    "claude",
    "cline",
    "codex",
    "copilot",
    "devin",
    "kiro",
    "kilo",
    "antigravity",
    "droid",
    "amp",
    "auggie",
    "grok",
    "hermes",
    "kimi",
    "omp",
    "opencode",
    "pi",
    "qoder",
    "vibe",
    "deepseek",
    "custom",
];

/// Hermes members get CCCC's server in their own sessions. A `cccc` server
/// saved in the Hermes profile would give every session there one identity,
/// so CCCC no longer asks for one and refuses to start past it.
fn hermes_setup() -> serde_json::Value {
    json!({
        "runtime":"hermes","mode":"managed_session","status":"ready","managed":true,
        "mcp":"injected_per_session",
        "note":"CCCC gives each Hermes member its own CCCC server in its session. Set up Hermes itself (login, model) with `hermes model`; do not add a cccc server to the Hermes profile."
    })
}

pub fn run(home: &HomeLayout, args: SetupArgs) -> Result<()> {
    let runtime = args.runtime.as_deref().map(str::trim).unwrap_or("");
    if let Ok(runtime) = serde_json::from_value::<cccc_contracts::ActorRuntime>(json!(runtime)) {
        runtime.require_active()?;
    }
    let executable = public_executable()?;
    if args.login && (runtime != "antigravity" || args.runtime_mode != "acp") {
        bail!("--login requires --runtime antigravity --runtime-mode acp");
    }
    let acp = args.runtime_mode == "acp";
    let mode = if acp { "managed_session" } else { "terminal" };
    let mcp = if acp {
        "injected_per_session"
    } else {
        "injected_per_launch"
    };
    if runtime == "qoder" {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "runtime":"qoder", "runtime_mode":args.runtime_mode, "mode":mode,
                "status":"ready", "minimum_version":cccc_runtime::QODER_ACP_VERSION,
                "tested_version":cccc_runtime::QODER_ACP_VERSION,
                "mcp":mcp, "login_command":"qoder login",
                "note":"Install stable Qoder CLI on the CCCC host and sign in with qoder login (or qodercli login when using that command); setup does not check the installation or sign-in."
            }))?
        );
        return Ok(());
    }
    if runtime == "omp" {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "runtime":"omp", "runtime_mode":args.runtime_mode, "mode":mode,
                "status":"ready", "minimum_version":cccc_runtime::OMP_VERSION,
                "tested_version":cccc_runtime::OMP_VERSION,
                "mcp":mcp, "setup_command":"omp",
                "note":"Install stable OMP from omp.sh on the CCCC host, then run omp once to sign in and choose a model. CCCC does not change OMP's own settings; setup does not check the installation, sign-in or model."
            }))?
        );
        return Ok(());
    }
    if runtime == "vibe" {
        let setup_command = if acp { "vibe-acp --setup" } else { "vibe" };
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "runtime":"vibe", "runtime_mode":args.runtime_mode, "mode":mode,
                "status":"ready", "minimum_version":cccc_runtime::VIBE_ACP_VERSION,
                "tested_version":cccc_runtime::VIBE_ACP_VERSION,
                "mcp":mcp, "setup_command":setup_command,
                "note":"Install the minimum or newer stable Mistral Vibe CLI on the CCCC host. Configure Vibe's provider there. A compatible local provider can run without a Mistral key. Setup does not check the installation or provider credentials."
            }))?
        );
        return Ok(());
    }
    if acp && !matches!(runtime, "antigravity" | "grok") {
        if !matches!(
            runtime,
            "auggie" | "copilot" | "devin" | "kimi" | "kiro" | "hermes" | "droid"
        ) {
            bail!("--runtime-mode acp requires a Runtime with official optional ACP support");
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "runtime":runtime, "runtime_mode":"acp", "mode":"managed_session",
                "status":"ready", "managed":true, "mcp":"injected_per_session",
                "note":"Install and authenticate the official CLI before starting a session; setup does not verify provider credentials."
            }))?
        );
        return Ok(());
    }
    if acp && runtime == "antigravity" {
        // Antigravity ACP runs the user's own agy. Setup only finds it, or runs agy's
        // terminal sign-in, the same one interactive agy uses; nothing is installed.
        if args.login {
            cccc_daemon::antigravity_acp_setup::login()?;
        } else {
            cccc_daemon::antigravity_acp_setup::locate()?;
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "runtime":"antigravity", "runtime_mode":"acp", "mode":"managed_session",
                "status":if args.login {"authenticated"} else {"ready"}, "managed":true,
                "mcp":"injected_per_session",
                "login_command":cccc_daemon::antigravity_acp_setup::LOGIN_COMMAND
            }))?
        );
        return Ok(());
    }
    let config = json!({
        "mcpServers":{"cccc":{"command":executable,"args":["mcp"],"env":{"CCCC_HOME":home.root()}}}
    });
    if runtime.is_empty() {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "mode":"overview","runtimes":overview(),
                "note":"Nothing was written. Run `cccc setup --runtime <name>` to prepare one runtime."
            }))?
        );
        return Ok(());
    }
    if !SUPPORTED.contains(&runtime) {
        bail!(
            "unsupported runtime {runtime}; supported: {}",
            SUPPORTED.join(", ")
        );
    }
    if runtime == "hermes" {
        println!("{}", serde_json::to_string_pretty(&hermes_setup())?);
        return Ok(());
    }
    if runtime == "custom" {
        println!("{}", serde_json::to_string_pretty(&config)?);
        return Ok(());
    }
    if runtime == "deepseek" {
        println!("{}", serde_json::to_string_pretty(&setup_deepseek(home))?);
        return Ok(());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&setup_one(home, &args, runtime, &executable, &config)?)?
    );
    Ok(())
}

fn setup_deepseek(home: &HomeLayout) -> serde_json::Value {
    let mut env = cccc_runtime::unicode_environment().collect();
    deepseek_setup_json(home, cccc_daemon::deepseek_setup::ensure(home, &mut env))
}

fn deepseek_setup_json(
    home: &HomeLayout,
    result: Result<cccc_daemon::deepseek_setup::DeepSeekSetupOutcome, String>,
) -> serde_json::Value {
    match result {
        Ok(outcome) => json!({
            "runtime":"deepseek",
            "mode":"managed_session",
            "status":"ready",
            "managed":true,
            "mcp":"injected_per_session",
            "home":home.root(),
            "dsh_home":outcome.dsh_home,
            "profile":outcome.profile,
            "packages_installed":outcome.packages_installed,
            "profile_created":outcome.profile_created
        }),
        Err(error) => setup_required(error),
    }
}

fn setup_required(message: String) -> serde_json::Value {
    json!({
        "runtime": "deepseek",
        "status": "setup_required",
        "code": "setup_required",
        "message": message,
    })
}

pub(super) fn public_executable() -> Result<PathBuf> {
    let current = std::env::current_exe()?;
    Ok(select_public_executable(
        current,
        std::env::var_os("CCCC_LAUNCHER_PATH").map(PathBuf::from),
    ))
}

fn select_public_executable(current: PathBuf, launcher: Option<PathBuf>) -> PathBuf {
    launcher
        .filter(|path| {
            path.is_absolute()
                && path.is_file()
                && path.file_stem().is_some_and(|name| name == "cccc")
        })
        .unwrap_or(current)
}

/// What setup without `--runtime` reports instead of writing: how members CCCC
/// starts get its MCP server, and what `--runtime <name>` would change.
fn overview() -> Vec<serde_json::Value> {
    SUPPORTED
        .iter()
        .map(|runtime| {
            let (members, setup_writes) = match *runtime {
                "claude" | "opencode" | "kilo" | "omp" | "pi" | "hermes" | "qoder" | "vibe" => {
                    ("per_launch", None)
                }
                "codex" => (
                    "per_launch",
                    Some("user MCP entry for Codex sessions you start yourself"),
                ),
                "copilot" => (
                    "per_launch",
                    Some("user MCP entry for Copilot sessions you start yourself"),
                ),
                "deepseek" => ("per_launch", Some("the pinned DeepSeek Harness")),
                "custom" => ("manual", None),
                _ => ("user_config_entry", Some("user MCP entry `cccc`")),
            };
            json!({"runtime":runtime,"members":members,"setup_writes":setup_writes})
        })
        .collect()
}

fn setup_one(
    home: &HomeLayout,
    args: &SetupArgs,
    runtime: &str,
    executable: &Path,
    config: &serde_json::Value,
) -> Result<serde_json::Value> {
    if runtime == "antigravity" {
        let environment = cccc_runtime::unicode_environment().collect();
        let cwd = absolute(&args.path)?;
        let command = add_command(runtime, executable)?;
        let path = cccc_core::runtime_mcp::ensure_antigravity(&cwd, &environment, || {
            let program = cccc_core::runtime_mcp::resolve_program_in(
                &command[0],
                std::env::var_os("PATH").as_deref(),
                &cwd,
            );
            let output = cccc_runtime::capture_command_blocking(
                cccc_runtime::background_command(program)
                    .args(&command[1..])
                    .current_dir(&cwd),
                None,
                std::time::Duration::from_secs(30),
                32_768,
            )
            .map_err(|error| {
                if missing_program(&error, &cwd) {
                    std::io::Error::new(error.kind(), cccc_daemon::antigravity_acp_setup::NOT_FOUND)
                } else {
                    error
                }
            })?;
            if !output.status.success() || output.stdout_truncated || output.stderr_truncated {
                return Err(std::io::Error::other(
                    "Antigravity MCP setup failed; verify that the installed agy supports `mcp add` and its configuration is writable",
                ));
            }
            Ok(())
        })?;
        return Ok(
            json!({"runtime":runtime,"mode":"auto","status":"ready","path":path,
            "config":{"mcpServers":{"cccc":{"command":"cccc","args":["mcp"]}}}}),
        );
    }
    if runtime == "grok" {
        let environment = cccc_runtime::unicode_environment().collect();
        let path = cccc_core::runtime_mcp::ensure_grok(
            &absolute(&args.path)?,
            &environment,
            executable,
            "grok",
        )?;
        let acp = args.runtime_mode == "acp";
        return Ok(json!({
            "runtime":runtime,"runtime_mode":args.runtime_mode,
            "mode":if acp {"managed_session"} else {"terminal"},"status":"ready",
            "managed":acp,"mcp":"native_registry","path":path,
            "note":"Only Grok's cccc MCP entry is managed. Other imported MCP servers remain available; standalone Grok also uses this native entry."
        }));
    }
    if matches!(runtime, "claude" | "opencode" | "kilo" | "pi") {
        return Ok(json!({
            "runtime":runtime,
            "mode":"managed_session",
            "status":"ready",
            "managed":true,
            "mcp":"injected_per_session"
        }));
    }
    if runtime == "kimi" {
        let mut environment =
            cccc_runtime::unicode_environment().collect::<std::collections::BTreeMap<_, _>>();
        environment.insert(
            "CCCC_HOME".into(),
            home.root().to_string_lossy().into_owned(),
        );
        let path =
            cccc_core::runtime_mcp::ensure_kimi(&absolute(&args.path)?, &environment, executable)?;
        return Ok(json!({"runtime":runtime,"mode":"auto","status":"ready","path":path}));
    }
    let command = add_command(runtime, executable)?;
    let cwd = absolute(&args.path)?;
    if runtime == "codex"
        && let Some(registered) = codex_mcp_entry(home, &cwd)?
    {
        // The provider's public registry is authoritative. Ordinary setup must
        // not downgrade a native entry or move it to this invocation's Home.
        let transport = &registered["transport"];
        let registered_args = transport["args"].as_array().and_then(|args| {
            args.iter()
                .map(serde_json::Value::as_str)
                .collect::<Option<Vec<_>>>()
        });
        let native = transport["type"] == "stdio"
            && transport["command"]
                .as_str()
                .is_some_and(|command| !command.trim().is_empty())
            && registered_args.is_some_and(|args| {
                args.contains(&"--local-session-runtime=codex")
                    || args
                        .windows(2)
                        .any(|pair| pair == ["--local-session-runtime", "codex"])
            });
        if native {
            // Leave the complete entry untouched, including enabled state,
            // filters, timeouts, launcher and any additional environment.
            return Ok(json!({
                "runtime":"codex","mode":"native_session","status":"ready",
                "mcp":"native_registry","preserved":true,
                "enabled":registered["enabled"],"home":transport["env"]["CCCC_HOME"],
                "note":"Existing native-session MCP configuration and CCCC_HOME were preserved. Use `cccc sessions disable --runtime codex` to switch to ordinary MCP."
            }));
        }
    }
    let mut output = run_command(&command, &cwd, home)?;
    if !output.status.success()
        && already_exists(&output)
        && let Some(remove) = remove_command(runtime)
    {
        let removed = run_command(&remove, &cwd, home)?;
        if !removed.status.success() {
            bail!(
                "failed to replace existing CCCC MCP entry: {}",
                failure_detail(&removed)
            );
        }
        output = run_command(&command, &cwd, home)?;
    }
    if !output.status.success() {
        bail!(
            "{} failed ({}): {}",
            display(&command),
            output.status,
            failure_detail(&output)
        );
    }
    let mut result = json!({
        "runtime":runtime,"mode":"auto","status":"added","command":command,"config":config
    });
    if runtime == "auggie" {
        result["note"] = json!(outside_session_note("An Auggie session"));
    }
    Ok(result)
}

/// For runtimes whose user entry maps the context variables instead of fixing them.
fn outside_session_note(session: &str) -> String {
    format!(
        "{session} started outside CCCC takes CCCC_HOME, CCCC_GROUP_ID and CCCC_ACTOR_ID from the shell that starts it; without CCCC_HOME it uses the default CCCC home."
    )
}

pub(super) fn codex_mcp_entry(home: &HomeLayout, cwd: &Path) -> Result<Option<serde_json::Value>> {
    let output = cccc_runtime::capture_command_blocking(
        &mut codex_registry_command(home, cwd),
        None,
        std::time::Duration::from_secs(30),
        32_768,
    )
    .map_err(|error| {
        let message = if missing_program(&error, cwd) {
            "codex CLI not found"
        } else {
            CODEX_INSPECTION_ERROR
        };
        anyhow::Error::new(error).context(message)
    })?;
    parse_codex_registry(&output)
}

pub(super) async fn codex_mcp_entry_async(
    home: &HomeLayout,
    cwd: &Path,
) -> Result<Option<serde_json::Value>> {
    let output = cccc_runtime::capture_command(
        &mut codex_registry_command(home, cwd),
        None,
        std::time::Duration::from_secs(30),
        32_768,
    )
    .await
    .context(CODEX_INSPECTION_ERROR)?;
    parse_codex_registry(&output)
}

const CODEX_INSPECTION_ERROR: &str = "Could not safely identify Codex's cccc MCP configuration; it was left unchanged. Inspect it with `codex mcp list --json` before retrying.";

fn codex_registry_command(home: &HomeLayout, cwd: &Path) -> Command {
    let program =
        cccc_core::runtime_mcp::resolve_program("codex", std::env::var_os("PATH").as_deref());
    let mut command = cccc_runtime::background_command(program);
    command
        .args(["mcp", "list", "--json"])
        .current_dir(cwd)
        .env("CCCC_HOME", home.root());
    command
}

fn parse_codex_registry(
    output: &cccc_runtime::CapturedOutput,
) -> Result<Option<serde_json::Value>> {
    let inspection_error = CODEX_INSPECTION_ERROR;
    anyhow::ensure!(
        output.status.success() && !output.stdout_truncated && !output.stderr_truncated,
        "{inspection_error}"
    );
    let registry: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|_| anyhow::anyhow!(inspection_error))?;
    let entries = registry.as_array().context(inspection_error)?;
    anyhow::ensure!(
        entries.iter().all(|entry| entry["name"].is_string()),
        "{inspection_error}"
    );
    let mut matches = entries.iter().filter(|entry| entry["name"] == "cccc");
    let entry = matches.next().cloned();
    anyhow::ensure!(matches.next().is_none(), "{inspection_error}");
    Ok(entry)
}

fn run_command(command: &[String], cwd: &Path, home: &HomeLayout) -> Result<std::process::Output> {
    let inherited_path = std::env::var_os("PATH");
    let program = cccc_core::runtime_mcp::resolve_program(&command[0], inherited_path.as_deref());
    cccc_runtime::background_command(program)
        .args(&command[1..])
        .current_dir(cwd)
        .env("CCCC_HOME", home.root())
        .output()
        .with_context(|| format!("{} CLI not found", command[0]))
}

fn already_exists(output: &std::process::Output) -> bool {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .to_ascii_lowercase();
    ["already exists", "already added", "duplicate"]
        .iter()
        .any(|needle| text.contains(needle))
}

fn failure_detail(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if stderr.is_empty() {
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    } else {
        stderr
    }
}

fn remove_command(runtime: &str) -> Option<Vec<String>> {
    cccc_core::runtime_mcp::from_name(runtime).and_then(cccc_core::runtime_mcp::remove_command)
}

fn add_command(runtime: &str, executable: &Path) -> Result<Vec<String>> {
    cccc_core::runtime_mcp::from_name(runtime)
        .and_then(|runtime| cccc_core::runtime_mcp::add_command(runtime, executable))
        .ok_or_else(|| anyhow::anyhow!("runtime {runtime} requires manual MCP setup"))
}

/// A launch fails with NotFound both when the program is absent and when its
/// working directory is; only the first means the CLI is not installed.
fn missing_program(error: &std::io::Error, cwd: &Path) -> bool {
    error.kind() == std::io::ErrorKind::NotFound && cwd.is_dir()
}

fn absolute(path: &str) -> Result<std::path::PathBuf> {
    let path = std::path::PathBuf::from(path);
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn display(command: &[String]) -> String {
    command.join(" ")
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
