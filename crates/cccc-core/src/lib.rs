#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
pub mod access_tokens;
pub mod active;
pub mod actors;
#[cfg(test)]
mod actors_tests;
pub mod antigravity_hook;
pub mod assistant_state;
pub mod attended_update;
pub mod automation;
mod automation_render;
mod automation_schedule;
pub mod avatar;
pub mod backlog;
pub mod blobs;
pub mod branding;
pub mod branding_icon;
pub mod build_info;
pub mod capabilities;
mod capability_builtin;
pub mod capability_legacy;
#[cfg(test)]
mod capability_legacy_tests;
pub mod capability_recommendations;
pub mod chet_history;
pub mod cloudflared;
pub mod codex_voice_settings;
pub mod connect;
pub mod connect_catalog;
pub mod connect_delivery;
pub mod connect_groups;
pub mod connect_peer;
pub mod context;
pub mod deepseek_restart_gate;
pub mod direct;
pub mod fs;
pub mod group;
pub mod group_bridge_retirement;
pub mod group_copy;
mod group_delete;
pub mod group_prompts;
pub mod group_scope;
pub mod home;
pub mod im_state;
pub mod inbox;
#[cfg(test)]
mod inbox_tests;
pub mod install_command;
pub mod instance_identity;
pub mod integration_state;
pub mod ledger;
pub mod ledger_archive;
pub mod ledger_index;
pub mod local_network;
pub mod local_sessions;
pub mod mail_pending;
pub mod membership;
pub mod monitor_records;
pub mod nomcp;
pub mod owned_mcp;
pub mod path_input;
pub mod peer_insight;
pub mod permissions;
pub mod presentation;
pub mod profiles;
pub mod registry;
pub mod runtime_mcp;
pub mod runtime_switches;
pub mod scope;
pub mod session_nodes;
pub mod settings;
pub mod space_credentials;
pub(crate) mod state_version;
pub mod system_prompt;
pub mod unattended;
#[cfg(unix)]
pub mod unix_socket_path;
pub mod update_capabilities;
pub mod update_image;
pub mod user_requests;
pub mod voice_notifications;
pub mod voice_recording_lease;
pub mod voice_secretary;
pub mod voice_secretary_settings;
pub mod web_bootstrap;
pub mod web_login_grants;
pub mod web_model_connectors;
pub mod web_runtime_proof;
pub mod workspace;
pub mod workspace_changes;
pub mod workspace_git;

pub use capability_builtin::{
    CORE_TOOL_NAMES, LOCAL_SESSION_TOOL_NAMES, SELF_EVOLUTION_CAPABILITY_ID,
    USER_CONTROL_TOOL_NAMES, VOICE_SECRETARY_TASK_TOOL_NAMES, actor_base_tool_names,
    is_builtin_capability_pack_tool, web_model_tool_names,
};
pub use group::{GroupDoc, GroupStore, Scope};
pub use home::{HomeError, HomeLayout};
pub use registry::{GroupMeta, Registry};
#[cfg(test)]
cccc_runtime::process_watchdog_test_entry!();
