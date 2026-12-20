use cccc_core::HomeLayout;
use std::collections::BTreeMap;
use std::io;

#[path = "codex_mcp_launcher.rs"]
mod launcher;
pub(crate) use launcher::{
    configure_actor_cli, configure_actor_cli_with_process_path, resolve_beside_cccc,
    resolve_cccc_executable, resolve_launch_fallback, set_actor_cli,
};
#[path = "codex_mcp_overrides.rs"]
mod overrides;
use overrides::{append_global_user_mcp_overrides, append_mcp_overrides};

pub(crate) fn configure_mcp_only(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    command: &mut Vec<String>,
    env: &mut BTreeMap<String, String>,
) -> io::Result<bool> {
    let Some(executable) = configure_actor_cli(home, env)? else {
        return Ok(false);
    };
    append_mcp_overrides(command, home.root(), &executable, group_id, actor_id);
    if let Some(file) = crate::session_owner::mcp_binding_file(group_id, actor_id) {
        overrides::insert_before_prompt_tail(
            command,
            [
                "-c".into(),
                format!(
                    "mcp_servers.cccc.env.{}={}",
                    cccc_core::owned_mcp::BINDING_FILE_ENV,
                    serde_json::to_string(&file.to_string_lossy())
                        .expect("binding file JSON string")
                ),
            ],
        );
    }
    env.insert(
        "CCCC_HOME".into(),
        home.root().to_string_lossy().into_owned(),
    );
    if let Some(runtime_dir) = home.runtime_dir() {
        let value = runtime_dir.to_string_lossy().into_owned();
        env.insert("CCCC_RUNTIME_DIR".into(), value.clone());
        overrides::insert_before_prompt_tail(
            command,
            [
                "-c".into(),
                format!(
                    "mcp_servers.cccc.env.CCCC_RUNTIME_DIR={}",
                    serde_json::to_string(&value).expect("runtime dir JSON string")
                ),
            ],
        );
    }
    Ok(true)
}

pub(crate) fn configure_global_user_mcp(
    home: &HomeLayout,
    command: &mut Vec<String>,
    env: &mut BTreeMap<String, String>,
) -> io::Result<bool> {
    let Some(executable) = configure_actor_cli(home, env)? else {
        return Ok(false);
    };
    append_global_user_mcp_overrides(command, home.root(), &executable);
    for key in [
        cccc_core::voice_notifications::ORIGIN_ENV,
        cccc_contracts::group_terminal::CHET_INSTANCE_ENV,
    ] {
        if let Some(value) = env.get(key) {
            set_app_server_mcp_env(command, key, value);
        }
    }
    env.insert(
        "CCCC_HOME".into(),
        home.root().to_string_lossy().into_owned(),
    );
    if let Some(runtime_dir) = home.runtime_dir() {
        let value = runtime_dir.to_string_lossy().into_owned();
        set_app_server_mcp_env(command, "CCCC_RUNTIME_DIR", &value);
        env.insert("CCCC_RUNTIME_DIR".into(), value);
    }
    env.insert("CCCC_GROUP_ID".into(), String::new());
    env.insert("CCCC_ACTOR_ID".into(), "user".into());
    env.insert("CCCC_MCP_TOOL_PROFILE".into(), "full".into());
    Ok(true)
}

pub(crate) fn set_app_server_mcp_env(command: &mut Vec<String>, key: &str, value: &str) {
    let index = command
        .iter()
        .position(|arg| arg == "app-server")
        .unwrap_or(command.len());
    command.splice(
        index..index,
        [
            "-c".into(),
            format!(
                "mcp_servers.cccc.env.{key}={}",
                serde_json::to_string(value).expect("MCP environment string")
            ),
        ],
    );
}

#[cfg(test)]
#[path = "codex_mcp_tests.rs"]
mod tests;
