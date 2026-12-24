//! OMP discovers this extension only on a CCCC terminal launch. All members
//! use the same files: OMP expands the values inside the launching process.
use super::{HomeLayout, OpError, is_direct_cli_for};
use cccc_core::fs;
use serde_json::json;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

type Env = BTreeMap<String, String>;

fn option<'a>(command: &'a [String], name: &str) -> Option<&'a str> {
    command.iter().enumerate().rev().find_map(|(i, arg)| {
        if arg == name {
            command.get(i + 1).map(String::as_str)
        } else {
            arg.strip_prefix(name)?.strip_prefix('=')
        }
    })
}

pub(crate) fn validate_terminal(command: &[String]) -> Result<(), OpError> {
    let Some(program) = command.first() else {
        return Ok(());
    };
    if !is_direct_cli_for(program, "omp", cfg!(windows)) {
        return Err(OpError::invalid(
            "Use the omp executable directly for an OMP member.",
        ));
    }
    let mut args = command[1..].iter();
    while let Some(arg) = args.next() {
        let (key, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
        match key {
            "--model"
            | "--profile"
            | "--thinking"
            | "--approval-mode"
            | "--provider"
            | "--smol"
            | "--slow"
            | "--plan"
            | "--models"
            | "--append-system-prompt" => {
                if inline
                    .or_else(|| args.next().map(String::as_str))
                    .is_none_or(|v| v.is_empty() || v.starts_with('-'))
                {
                    return Err(OpError::invalid("An OMP option is missing its value."));
                }
            }
            "--yolo" | "--no-lsp" | "--offline" | "--hide-thinking" if inline.is_none() => (),
            _ => {
                return Err(OpError::invalid(
                    "Use OMP terminal options for model, profile, thinking or approval. CCCC selects the workspace, session and MCP tools.",
                ));
            }
        }
    }
    Ok(())
}

fn provider_dir(cwd: &Path, command: &[String], env: &Env) -> io::Result<PathBuf> {
    let nonempty = |name| cccc_runtime::launch_env_value(env, name).filter(|s| !s.is_empty());
    let profile = option(command, "--profile")
        .or_else(|| cccc_runtime::launch_env_value(env, "OMP_PROFILE"))
        .or_else(|| nonempty("PI_PROFILE"))
        .unwrap_or_default()
        .trim();
    let named = !matches!(profile, "" | "default");
    if !named && let Some(dir) = nonempty("PI_CODING_AGENT_DIR") {
        return Ok(cwd.join(dir));
    }
    let home = (if cfg!(windows) {
        nonempty("USERPROFILE")
    } else {
        None
    })
    .or_else(|| nonempty("HOME"))
    .ok_or_else(|| io::Error::other("Cannot locate the OMP user directory"))?;
    // Like OMP's path.join, even a leading separator is relative to home.
    let config = nonempty("PI_CONFIG_DIR")
        .unwrap_or(".omp")
        .trim_start_matches(std::path::is_separator);
    let mut root = Path::new(home).join(config);
    if named {
        if profile.contains(['/', '\\', ':']) || matches!(profile, "." | "..") {
            return Err(io::Error::other("Invalid OMP profile name"));
        }
        root = root.join("profiles").join(profile);
    }
    Ok(root.join("agent"))
}

// A native cccc definition wins over -e even if the latter is loaded last.
// Never let it silently replace the active member's tool identity.
fn check_servers(dir: &Path, scope: &str) -> io::Result<()> {
    for file in ["mcp.json", ".mcp.json"] {
        let refused = |message| {
            let reason = cccc_contracts::NotStarted::Process;
            crate::ops::not_started::error(reason, io::ErrorKind::InvalidData, message)
        };
        let config = cccc_core::runtime_mcp::omp_configuration(&dir.join(file)).map_err(|_| {
            refused(format!(
                "Could not check the OMP {scope} configuration in {file}."
            ))
        })?;
        if config["mcpServers"].get("cccc").is_some()
            || config["disabledServers"]
                .as_array()
                .is_some_and(|list| list.iter().any(|s| s == "cccc"))
        {
            return Err(refused(format!(
                "OMP has a conflicting cccc MCP entry in the {scope} configuration ({file}). Resolve it in OMP or use ACP mode."
            )));
        }
    }
    Ok(())
}

// Use the effective launch configuration, including Profile and private settings.
// The directory names can themselves be private, so never echo them on error.
pub(crate) fn check_terminal(cwd: &Path, command: &[String], env: &mut Env) -> io::Result<()> {
    cccc_runtime::inherit_acp_login_environment(cccc_contracts::ActorRuntime::Omp, env);
    check_servers(&cwd.join(".omp"), "project")?;
    check_servers(&provider_dir(cwd, command, env)?, "user")
}

pub(crate) fn configure(
    home: &HomeLayout,
    cwd: &Path,
    command: &mut Vec<String>,
    env: &mut Env,
    terminal: bool,
) -> io::Result<()> {
    let dir = home.daemon_dir().join("omp");
    let settings = dir.join(if terminal { "terminal.yml" } else { "acp.yml" });
    let mut overlay = json!({
        "tools":{"commands":false},
        "mcp":{"shared":false, "namespaceThreshold":0},
        "task":{"crossInstance":false}
    });
    env.insert("OMP_SKIP_SETUP".into(), "1".into());
    if terminal {
        check_terminal(cwd, command, env)?;
        let package = dir.join("member");
        fs::write_json(
            &package.join("package.json"),
            &json!({
                "name":"cccc-member","version":env!("CARGO_PKG_VERSION"),"omp":{"extensions":["./index.ts"]}
            }),
        )?;
        fs::atomic_write(
            &package.join("index.ts"),
            b"export default function () {}\n",
        )?;
        let mut config = json!({
            "mcpServers":{"cccc":{"command":"${CCCC_CLI}","args":["mcp"],"env":{
                "CCCC_HOME":"${CCCC_HOME}","CCCC_GROUP_ID":"${CCCC_GROUP_ID}","CCCC_ACTOR_ID":"${CCCC_ACTOR_ID}"
            }}}
        });
        // OMP caches tool schemas by server configuration across restarts.
        if let Some(id) = cccc_core::build_info::source_id() {
            config["mcpServers"]["cccc"]["env"]["CCCC_MCP_BUILD"] = json!(id);
        }
        fs::write_json(&package.join("mcp.json"), &config)?;
        command.extend([
            "-e".into(),
            cccc_runtime::compatible_path(&package)
                .to_string_lossy()
                .into_owned(),
        ]);
        // Keep the empty editor and model selector recognizable even when
        // the user runs a different layout in their own OMP terminals.
        overlay["symbolPreset"] = json!("unicode");
        overlay["statusLine"] = json!({"preset":"default","separator":"powerline-thin"});
        overlay["composer"] = json!({"predictions":false});
        overlay["launch"] = json!({"persist":false});
    } else {
        // OMP forces persistent launch services in non-interactive modes.
        overlay["launch"] = json!({"enabled":false});
    }
    fs::write_json(&settings, &overlay)?;
    command.extend([
        "--config".into(),
        cccc_runtime::compatible_path(&settings)
            .to_string_lossy()
            .into_owned(),
    ]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn two_terminal_members_only_share_an_identity_free_extension() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = HomeLayout::from_path(tmp.path().join("cccc")).expect("test home");
        let mut previous = None;
        for actor in ["member-one", "member-two"] {
            let mut env = Env::from([
                ("HOME".into(), tmp.path().display().to_string()),
                ("USERPROFILE".into(), tmp.path().display().to_string()),
                ("PI_CONFIG_DIR".into(), ".omp".into()),
                ("OMP_PROFILE".into(), "test".into()),
                ("CCCC_GROUP_ID".into(), "example-group".into()),
                ("CCCC_ACTOR_ID".into(), actor.into()),
                ("CCCC_CLI".into(), "/example bin/cccc".into()),
            ]);
            let mut cmd = vec!["omp".into(), "--yolo".into()];
            configure(&home, tmp.path(), &mut cmd, &mut env, true)?;
            assert_eq!(env["OMP_SKIP_SETUP"], "1");
            let path = Path::new(option(&cmd, "-e").expect("extension package"));
            let config: Value = fs::read_json(&path.join("mcp.json"))?;
            let server = &config["mcpServers"]["cccc"];
            assert_eq!(server["command"], "${CCCC_CLI}");
            assert_eq!(server["env"]["CCCC_ACTOR_ID"], "${CCCC_ACTOR_ID}");
            assert!(!server.to_string().contains(actor));
            if let Some(before) = previous {
                assert_eq!(config, before);
            }
            previous = Some(config);
            let overlay: Value =
                fs::read_json(Path::new(option(&cmd, "--config").expect("overlay")))?;
            assert_eq!(overlay["mcp"]["shared"], false);
            assert_eq!(overlay["task"]["crossInstance"], false);
            assert_eq!(overlay["composer"]["predictions"], false);
            assert_eq!(overlay["statusLine"]["separator"], "powerline-thin");
            assert_eq!(overlay["launch"]["persist"], false);
        }
        let mut acp = vec!["omp".into(), "acp".into()];
        configure(&home, tmp.path(), &mut acp, &mut Env::new(), false)?;
        assert!(option(&acp, "-e").is_none());
        let settings: Value = fs::read_json(Path::new(option(&acp, "--config").expect("overlay")))?;
        assert_eq!(settings["launch"]["enabled"], false);
        Ok(())
    }

    #[test]
    fn check_the_effective_omp_profile_and_project_without_modifying_either() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let env = Env::from([
            ("HOME".into(), root.display().to_string()),
            ("USERPROFILE".into(), root.display().to_string()),
            ("PI_CONFIG_DIR".into(), "/.client".into()),
            ("PI_CODING_AGENT_DIR".into(), "custom".into()),
            ("PI_PROFILE".into(), "old".into()),
            ("OMP_PROFILE".into(), String::new()),
        ]);
        assert_eq!(provider_dir(root, &[], &env)?, root.join("custom"));
        let named = provider_dir(root, &["omp".into(), "--profile=work".into()], &env)?;
        assert_eq!(named, root.join(".client/profiles/work/agent"));
        for dir in [&named, &root.join(".omp")] {
            for file in ["mcp.json", ".mcp.json"] {
                let path = dir.join(file);
                fs::write_json(&path, &json!({"mcpServers":{"usertools":{}}}))?;
                check_servers(dir, "user")?;
                for harmless in ["", " \n", "\u{feff}{}", "\u{feff}"] {
                    std::fs::write(&path, harmless)?;
                    check_servers(dir, "user")?;
                }
                let bad = json!({"mcpServers":{"cccc":{"command":"other"}}}).to_string();
                for (text, said) in [
                    (bad.clone(), "conflicting"),
                    (format!("\u{feff}{bad}"), "conflicting"),
                    // What OMP makes of these is not ours to guess.
                    (format!("// mine\n{bad}"), "Could not check"),
                    (bad.replace("}}}", "},}}"), "Could not check"),
                ] {
                    std::fs::write(&path, &text)?;
                    let error = check_servers(dir, "user").expect_err("refused");
                    assert_eq!(
                        crate::ops::not_started::from_io(&error),
                        Some(cccc_contracts::NotStarted::Process)
                    );
                    let diagnostic = error.to_string();
                    assert!(diagnostic.contains(file) && diagnostic.contains(said));
                    assert!(!diagnostic.contains(&root.display().to_string()));
                    assert_eq!(std::fs::read_to_string(&path)?, text);
                }
                std::fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    #[test]
    fn switching_to_acp_checks_terminal_options_before_stopping_the_member() {
        use crate::ops::actor_runtime::validate_start_command;
        use cccc_contracts::{Actor, ActorRuntime, RuntimeMode};
        let mut actor = Actor::new("worker");
        actor.runtime = ActorRuntime::Omp;
        actor.command = vec!["omp".into(), "--yolo".into(), "--no-lsp".into()];
        validate_start_command(&actor, "actor.start").expect("terminal option");
        actor.runtime_mode = RuntimeMode::Acp;
        for action in ["actor.restart", "actor.new_session"] {
            assert!(validate_start_command(&actor, action).is_err());
        }
        actor.command.pop();
        validate_start_command(&actor, "actor.restart").expect("ACP command");
    }

    #[test]
    fn terminal_arguments_cannot_replace_the_session_or_transport() {
        for flag in [
            "acp",
            "--session-id=x",
            "-c",
            "--cwd=x",
            "--mode=acp",
            "--config=x",
            "--resume",
            "--only-mcp=x",
        ] {
            assert!(validate_terminal(&["omp".into(), flag.into()]).is_err());
        }
        validate_terminal(&[
            "omp".into(),
            "--model".into(),
            "lab/twin".into(),
            "--yolo".into(),
        ])
        .expect("valid OMP options");
    }
}
