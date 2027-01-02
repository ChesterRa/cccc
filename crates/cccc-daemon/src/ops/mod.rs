pub(crate) mod actor_activity;
mod actor_avatar;
pub(crate) mod actor_delivery;
pub(crate) mod actor_delivery_preamble;
mod actor_delivery_render;
pub(crate) mod actor_delivery_worker;
pub(crate) mod actor_listing;
pub(crate) mod actor_profile_runtime;
mod actor_retirement;
pub(crate) mod actor_runtime;
mod actor_runtime_status;
#[cfg(test)]
mod actor_runtime_status_tests;
#[cfg(test)]
mod actor_runtime_tests;
mod actor_saga;
mod actor_secrets;
mod actor_switch;
mod actors;
mod assistants;
mod automation_config;
mod automation_manage;
mod automation_rule_access;
pub(crate) mod automation_runtime;
mod backlog;
pub(crate) mod capabilities;
mod chet_group_wait;
mod chet_history;
pub(crate) mod codex_mcp;
pub(crate) mod codex_voice_analyst;
pub(crate) mod codex_voice_controller;
pub(crate) mod codex_voice_lifecycle;
mod connect;
mod connect_messages;
pub(crate) mod connect_outbound;
mod connect_peer;
mod context;
mod direct;
#[cfg(all(test, unix))]
mod group_start_tests;
pub(crate) use connect::ConnectService;
mod context_projection;
pub(crate) mod deepseek_runtime;
mod diagnostics;
pub(crate) mod dots_events;
mod event_prefix;
mod grok_webhook;
mod group_activity;
mod group_copy;
mod group_create_rollback;
mod group_creation;
mod group_reset;
mod group_runtime;
mod group_scopes;
mod group_space;
pub(crate) mod group_terminal;
mod groups;
pub(crate) mod hermes_runtime;
mod im;
pub(crate) mod instruction_files;
#[cfg(test)]
pub(crate) mod isolated_test;
pub(crate) mod local_headless;
pub(crate) mod local_sessions;
mod maintenance;
mod membership;
mod owned_process_recovery;
pub(crate) use membership::ReachRestore;
pub(crate) use membership::validated_live_web_binding;
pub use membership::web_bearer;
mod mail_advisory;
mod mcp_identity_notice;
mod membership_account;
mod membership_cloudflared;
mod message_idempotency;
mod message_metadata;
mod message_pins;
mod messaging;
pub(crate) mod not_started;
pub(crate) use messaging::reply_crosses_groups;
mod messaging_inbox;
mod messaging_query;
mod messaging_query_status;
mod messaging_recipients;
mod messaging_status;
mod presentation;
mod profile_access;
mod profiles;
mod quick_reply_templates;
mod remote_access;
mod reply_requests;
mod runtime_completion;
pub(crate) mod runtime_delivery;
mod runtime_mcp;
pub(crate) mod runtime_restore;
mod runtime_session;
pub(crate) use runtime_session::decision::Conflict as ResumeConflict;
pub(crate) use runtime_session::decision::refused as resume_refused;
pub(crate) use runtime_session::resume_failure::ResumeBlocked;
pub(crate) use runtime_session::{LAUNCH_RESUME, actor_resume_enabled};
// Only the Unix session owner reads these.
pub(crate) use runtime_session::{ClaudeResumeBlocked, resume_enabled as runtime_resume_enabled};
pub use runtime_session::{GrokWorkspaceKey, grok_provider_cwd};
#[cfg(test)]
mod context_tests;
mod runtime_state;
mod settings;
mod task_list;
pub(crate) mod team_rules;
mod terminal;
mod terminal_history_source;
mod terminal_text;
pub(crate) mod user_messages;
mod user_snoozes;
mod user_steps;
mod voice_notifications;
pub(crate) use voice_notifications::ordinary_viewed_batch;
pub(crate) mod voice_secretary;
mod web_model_connectors;
pub(crate) mod working_state;
#[cfg(test)]
mod working_state_tests;

use cccc_contracts::DaemonRequest;

pub(crate) mod operation;
use operation::Operation;

pub(crate) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    for resolver in [
        group_creation::resolve_operation,
        groups::resolve_operation,
        hermes_runtime::resolve_operation,
        group_copy::resolve_operation,
        group_scopes::resolve_operation,
        group_space::resolve_operation,
        group_terminal::resolve_operation,
        actors::resolve_operation,
        actor_switch::resolve_operation,
        local_sessions::resolve_operation,
        crate::session_node_host::resolve_operation,
        automation_config::resolve_operation,
        assistants::resolve_operation,
        capabilities::resolve_operation,
        chet_group_wait::resolve_operation,
        chet_history::resolve_operation,
        messaging::resolve_operation,
        message_pins::resolve_operation,
        presentation::resolve_operation,
        profiles::resolve_operation,
        quick_reply_templates::resolve_operation,
        diagnostics::resolve_operation,
        remote_access::resolve_operation,
        membership::resolve_operation,
        connect::resolve_operation,
        connect_peer::resolve_operation,
        direct::resolve_operation,
        connect_outbound::resolve_operation,
        runtime_state::resolve_operation,
        dots_events::resolve_operation,
        grok_webhook::resolve_operation,
        maintenance::resolve_operation,
        owned_process_recovery::resolve_operation,
        im::resolve_operation,
        context::resolve_operation,
        backlog::resolve_operation,
        settings::resolve_operation,
        web_model_connectors::resolve_operation,
        voice_notifications::resolve_operation,
        voice_secretary::resolve_operation,
        terminal::resolve_operation,
    ] {
        if let Some(operation) = resolver(request) {
            return Some(operation);
        }
    }
    None
}

mod connect_cancellation;
