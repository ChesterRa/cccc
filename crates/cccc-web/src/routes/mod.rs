pub(crate) mod access_token_support;
mod access_tokens;
mod actor_assets;
mod actor_profiles;
mod actors;
mod assistants;
mod backlog;
mod blob_download;
mod browser_delivery_view;
mod capabilities;
mod chet;
mod codex_voice;
mod connect;
mod context;
mod diagnostics;
mod file_response;
mod filesystem;
mod grok_webhook;
mod group_copy;
mod group_prompt_notify;
mod group_prompts;
mod group_space;
mod group_space_provider;
mod group_terminal;
mod group_workspace;
mod groups;
mod headless;
mod headless_store;
mod im;
mod im_authorization;
mod local_session_controls;
mod local_sessions;
mod membership;
mod message_pins;
mod messaging;
mod messaging_cross_group;
mod nomcp;
mod nomcp_admin;
mod nomcp_pages;
mod nomcp_render;
mod nomcp_resources;
mod nomcp_send;
mod presentation;
mod presentation_browser;
pub(crate) mod process_recovery;
mod quick_reply_templates;
mod realtime;
mod remote_access;
mod remote_access_projection;
#[cfg(test)]
mod remote_maintenance_test_daemon;
mod session_nodes;
mod settings;
mod streams;
mod system;
mod system_branding;
mod system_branding_assets;
mod system_branding_manifest;
mod system_scope;
mod terminal;
mod terminal_ws;
mod terminal_ws_admin;
mod terminal_ws_bootstrap;
mod terminal_ws_flow;
mod terminal_ws_protocol;
pub(crate) mod update;
mod voice_secretary;
mod voice_secretary_terminal;
mod web_model_browser;
mod web_model_connector_activity;
mod web_model_connector_provisioning;
mod web_model_connector_session;
mod web_model_connector_store;
mod web_model_connectors;
mod web_model_delivery;
mod web_model_delivery_completion;
mod web_model_delivery_state;
mod web_model_dots;
mod web_model_pairing;
mod web_model_shared_browser;
mod web_model_supervisor;

use crate::AppState;
use axum::Router;
use serde_json::Value;

fn first_non_blank<'a>(value: &'a Value, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| {
        value
            .get(name)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    })
}

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(system::routes())
        .merge(system_branding::routes())
        .merge(system_branding_assets::routes())
        .merge(system_branding_manifest::routes())
        .merge(system_scope::routes())
        .merge(filesystem::routes())
        .merge(access_tokens::routes())
        .merge(groups::routes())
        .merge(local_sessions::routes())
        .merge(session_nodes::routes())
        .merge(group_copy::routes())
        .merge(actors::routes())
        .merge(assistants::routes())
        .merge(voice_secretary::routes())
        .merge(group_space::routes())
        .merge(group_space_provider::routes())
        .merge(group_terminal::routes())
        .merge(group_workspace::routes())
        .merge(headless::routes())
        .merge(im::routes())
        .merge(messaging::routes())
        .merge(message_pins::routes())
        .merge(quick_reply_templates::routes())
        .merge(messaging_cross_group::routes())
        .merge(presentation::routes())
        .merge(presentation_browser::routes())
        .merge(process_recovery::routes())
        .merge(web_model_connectors::routes())
        .merge(web_model_dots::routes())
        .merge(grok_webhook::routes())
        .merge(web_model_browser::routes())
        .merge(web_model_pairing::routes())
        .merge(web_model_shared_browser::routes())
        .merge(nomcp::routes())
        .merge(context::routes())
        .merge(backlog::routes())
        .merge(codex_voice::routes())
        .merge(diagnostics::routes())
        .merge(membership::routes())
        .merge(connect::routes())
        .merge(remote_access::routes())
        .merge(update::routes())
        .merge(settings::routes())
        .merge(capabilities::routes())
        .merge(chet::routes())
        .merge(streams::routes())
        .merge(realtime::routes())
        .merge(terminal::routes())
}

pub(crate) use assistants::spawn_voice_model_cleanup;
pub(crate) use grok_webhook::spawn as spawn_grok_webhooks;
pub(crate) use web_model_delivery::wait_for_browser_work;
pub(crate) use web_model_dots::spawn as spawn_dots_events;
pub(crate) use web_model_supervisor::spawn as spawn_web_model_supervisor;
