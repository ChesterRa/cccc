use anyhow::Result;
use cccc_client::DaemonClient;
use cccc_core::{HomeLayout, session_nodes};
use serde_json::{Map, Value, json};
use std::path::Path;

use crate::args::{ActorAction, ActorArgs};
use crate::commands::common::{call, env, group, print};

pub async fn run(client: &DaemonClient, home: &HomeLayout, args: ActorArgs) -> Result<()> {
    let response = match args.action {
        ActorAction::List { group_id } => {
            call(
                client,
                "actor_list",
                json!({"group_id":group(home,group_id)?,"by":"user"}),
            )
            .await?
        }
        ActorAction::Add {
            actor_id,
            title,
            model_label,
            runtime,
            runtime_mode,
            command,
            env: raw_env,
            scope,
            submit,
            group_id,
            by,
        } => {
            let command = parse_command(&command)?;
            let scope = scope_root(&scope)?;
            call(
                client,
                "actor_add",
                json!({
                    "group_id":group(home,group_id)?,"actor_id":actor_id,"title":title,
                    "model_label":model_label,"runtime":runtime,"runtime_mode":runtime_mode,"command":command,"env":env(raw_env)?,
                    "default_scope_key":scope,"submit":submit,"by":by
                }),
            )
            .await?
        }
        ActorAction::Remove(target) => lifecycle(client, home, "actor_remove", target).await?,
        ActorAction::Start(target) => lifecycle(client, home, "actor_start", target).await?,
        ActorAction::Stop(target) => lifecycle(client, home, "actor_stop", target).await?,
        ActorAction::Restart(target) => lifecycle(client, home, "actor_restart", target).await?,
        ActorAction::NewSession(target) => {
            lifecycle(client, home, "actor_new_session", target).await?
        }
        ActorAction::Update {
            actor_id,
            group_id,
            title,
            model_label,
            runtime,
            runtime_mode,
            scope,
            command,
            env: raw_env,
            submit,
            enabled,
            by,
        } => {
            let mut patch = Map::new();
            optional(&mut patch, "title", title);
            optional(&mut patch, "model_label", model_label);
            optional(&mut patch, "runtime", runtime);
            optional(&mut patch, "runtime_mode", runtime_mode);
            if let Some(scope) = scope {
                patch.insert(
                    "default_scope_key".into(),
                    Value::String(scope_root(&scope)?),
                );
            }
            optional(&mut patch, "submit", submit);
            if let Some(enabled) = enabled {
                patch.insert("enabled".into(), Value::Bool(enabled));
            }
            if let Some(command) = command {
                patch.insert("command".into(), json!(parse_command(&command)?));
            }
            if !raw_env.is_empty() {
                patch.insert("env".into(), Value::Object(env(raw_env)?));
            }
            call(
                client,
                "actor_update",
                json!({"group_id":group(home,group_id)?,"actor_id":actor_id,"patch":patch,"by":by}),
            )
            .await?
        }
        ActorAction::Avatar {
            actor_id,
            group_id,
            initials,
            color,
            image,
            reset,
            by,
        } => {
            let by = by
                .or_else(|| std::env::var("CCCC_ACTOR_ID").ok())
                .map(|by| by.trim().to_owned())
                .filter(|by| !by.is_empty())
                .unwrap_or_else(|| "user".into());
            let mut args = json!({"group_id":group(home,group_id)?,"actor_id":actor_id,"by":by});
            if reset {
                args["mode"] = json!("default");
            } else if let Some(image) = image {
                // Relative to where the command runs, like `cccc send --file`; the daemon still
                // keeps an agent inside its workspace.
                let path = std::path::absolute(&image)?;
                args["mode"] = json!("image");
                args["path"] = json!(path.to_string_lossy());
            } else {
                args["mode"] = json!("badge");
                if let Some(initials) = initials {
                    args["initials"] = json!(initials);
                }
                if let Some(color) = color {
                    args["color"] = json!(color);
                }
            }
            call(client, "actor_avatar_update", args).await?
        }
        ActorAction::Switch {
            actor_id,
            group_id,
            session,
            runtime,
            profile,
            runtime_mode,
            command,
            env: raw_env,
            submit,
            scope,
            no_start,
            finish,
        } => {
            let group_id = group(home, group_id)?;
            if finish {
                call(
                    client,
                    "actor_runtime_switch_complete",
                    json!({"group_id":group_id,"actor_id":actor_id,"by":"user"}),
                )
                .await?
            } else {
                let target = if let Some(source_id) = session {
                    let device = session_nodes::is_remote_source(&source_id);
                    let sources = if device {
                        call(client, "session_node_source_list", json!({"by":"user"})).await?
                    } else {
                        call(client, "local_session_list", json!({})).await?
                    };
                    let source = expect_ok(&sources)?["sources"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|source| source["source_id"] == source_id.as_str())
                        .cloned()
                        .ok_or_else(|| {
                            anyhow::anyhow!("native session is not connected: {source_id}")
                        })?;
                    if device {
                        json!({
                            "kind":"device",
                            "source_id":source_id,
                            "expected_source_revision":source["source_revision"],
                        })
                    } else {
                        json!({
                            "kind":"native",
                            "source_id":source_id,
                            "expected_native_session_id":source["native_session_id"],
                        })
                    }
                } else if runtime.is_some() || profile.is_some() {
                    let mut patch = Map::new();
                    optional(&mut patch, "runtime", runtime);
                    optional(&mut patch, "runtime_mode", runtime_mode);
                    optional(&mut patch, "submit", submit);
                    if let Some(scope) = scope {
                        patch.insert(
                            "default_scope_key".into(),
                            Value::String(scope_root(&scope)?),
                        );
                    }
                    if let Some(command) = command {
                        patch.insert("command".into(), json!(parse_command(&command)?));
                    }
                    if !raw_env.is_empty() {
                        patch.insert("env".into(), Value::Object(env(raw_env)?));
                    }
                    let mut target = json!({"kind":"managed","patch":patch,"start":!no_start});
                    if let Some(profile_id) = profile {
                        let shown = call(
                            client,
                            "actor_profile_get",
                            json!({"profile_id":profile_id,"by":"user"}),
                        )
                        .await?;
                        target["profile_id"] = json!(profile_id);
                        target["expected_profile_revision"] =
                            expect_ok(&shown)?["profile"]["revision"].clone();
                    }
                    target
                } else {
                    anyhow::bail!("choose --session, --runtime or --profile, or use --finish");
                };
                // The switch applies only to the member as read here.
                let listed = call(
                    client,
                    "actor_list",
                    json!({"group_id":group_id,"by":"user"}),
                )
                .await?;
                let actor = expect_ok(&listed)?["actors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|actor| actor["id"] == actor_id.as_str())
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("actor not found: {actor_id}"))?;
                let generation = match actor["generation"].as_str() {
                    Some(generation) if !generation.is_empty() => generation.to_owned(),
                    _ => format!(
                        "legacy:{}",
                        actor["created_at"].as_str().unwrap_or_default()
                    ),
                };
                let mut args = json!({
                    "group_id":group_id,"actor_id":actor_id,"by":"user",
                    "expected_actor_generation":generation,
                    "expected_actor_updated_at":actor["updated_at"],
                    "target":target,
                });
                if let Some(source) = actor["external_session_id"]
                    .as_str()
                    .filter(|source| !source.is_empty())
                {
                    args["expected_source_id"] = json!(source);
                }
                // Not retried, and the actor was read just before: the daemon
                // was reachable, so the switch may have finished.
                call(client, "actor_runtime_switch", args)
                    .await
                    .map_err(|error| {
                        anyhow::anyhow!(
                            "{error}. The switch may have finished: check `cccc actor list` before trying again"
                        )
                    })?
            }
        }
        ActorAction::Secrets {
            actor_id,
            group_id,
            set,
            unset,
            clear,
            keys,
            restart,
            by,
        } => {
            let group_id = group(home, group_id)?;
            if keys || (set.is_empty() && unset.is_empty() && !clear) {
                call(
                    client,
                    "actor_env_private_keys",
                    json!({"group_id":group_id,"actor_id":actor_id,"by":by}),
                )
                .await?
            } else {
                let updated = call(client, "actor_env_private_update", json!({"group_id":group_id,"actor_id":actor_id,"set":env(set)?,"unset":unset,"clear":clear,"by":&by})).await?;
                if restart && updated.ok {
                    call(
                        client,
                        "actor_restart",
                        json!({"group_id":group_id,"actor_id":actor_id,"by":by}),
                    )
                    .await?
                } else {
                    updated
                }
            }
        }
    };
    note_session_replaced(&response);
    print(response)
}

/// A start that began a new conversation instead of the saved one says so where the
/// operator is looking, on stderr so the JSON result stays parseable. A Group start
/// reports each member it replaced.
pub(crate) fn note_session_replaced(response: &cccc_contracts::DaemonResponse) {
    if !response.ok {
        return;
    }
    let single = response.result.get("runtime_session_replaced").into_iter();
    let each = response
        .result
        .get("runtime_sessions_replaced")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    for message in single
        .chain(each)
        .filter_map(|replaced| replaced["message"].as_str())
    {
        eprintln!("Note: {message}");
    }
}

fn expect_ok(response: &cccc_contracts::DaemonResponse) -> Result<Value> {
    if response.ok {
        return Ok(Value::Object(response.result.clone()));
    }
    let error = response.error.as_ref().map_or_else(
        || "unknown daemon error".to_owned(),
        |error| format!("{}: {}", error.code, error.message),
    );
    anyhow::bail!(error)
}

fn scope_root(path: &str) -> Result<String> {
    if path.trim().is_empty() {
        return Ok(String::new());
    }
    Ok(cccc_core::scope::detect(Path::new(path))?.url)
}

async fn lifecycle(
    client: &DaemonClient,
    home: &HomeLayout,
    op: &str,
    target: crate::args::ActorTarget,
) -> Result<cccc_contracts::DaemonResponse> {
    call(
        client,
        op,
        json!({"group_id":group(home,target.group_id)?,"actor_id":target.actor_id,"by":target.by}),
    )
    .await
}

fn parse_command(command: &str) -> Result<Vec<String>> {
    if command.trim().is_empty() {
        return Ok(Vec::new());
    }
    #[cfg(windows)]
    return parse_windows_command(command);
    #[cfg(not(windows))]
    shell_words::split(command).map_err(Into::into)
}

/// Split the human-facing `--command` value without treating Windows path
/// separators as POSIX escapes. Quotes only group text and are not retained.
#[cfg(any(windows, test))]
fn parse_windows_command(command: &str) -> Result<Vec<String>> {
    let mut values = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut started = false;
    let mut characters = command.chars().peekable();
    while let Some(character) = characters.next() {
        if quote != Some('\'') && character == '\\' {
            let mut backslashes = 1;
            while characters.peek() == Some(&'\\') {
                characters.next();
                backslashes += 1;
            }
            if characters.peek() == Some(&'"') {
                current.extend(std::iter::repeat_n('\\', backslashes / 2));
                characters.next();
                if backslashes % 2 == 1 {
                    current.push('"');
                } else if quote == Some('"') {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some('"');
                } else {
                    current.push('"');
                }
                started = true;
                continue;
            }
            current.extend(std::iter::repeat_n('\\', backslashes));
            started = true;
            continue;
        }
        match (quote, character) {
            (None, '\'' | '"') => {
                quote = Some(character);
                started = true;
            }
            (Some(open), value) if value == open => quote = None,
            (None, value) if value.is_whitespace() => {
                if started {
                    values.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            (_, value) => {
                current.push(value);
                started = true;
            }
        }
    }
    anyhow::ensure!(quote.is_none(), "unterminated quote in command");
    if started {
        values.push(current);
    }
    Ok(values)
}

fn optional(map: &mut Map<String, Value>, key: &str, value: Option<String>) {
    if let Some(value) = value {
        map.insert(key.into(), Value::String(value));
    }
}

#[cfg(test)]
mod tests {
    use super::parse_windows_command;

    #[test]
    fn scope_passes_the_checkout_root_to_the_daemon() {
        let temp = tempfile::tempdir().expect("fixture");
        let project = temp.path().join("two words");
        let child = project.join("src");
        std::fs::create_dir_all(&child).expect("project");
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(&project)
                .status()
                .expect("git")
                .success()
        );
        let root = super::scope_root(child.to_str().expect("path")).expect("root");
        assert_eq!(
            std::fs::canonicalize(root).expect("root"),
            project.canonicalize().expect("project")
        );
        assert_eq!(super::scope_root("").expect("follow Group"), "");
    }

    #[test]
    fn windows_command_parser_preserves_path_separators() {
        assert_eq!(
            parse_windows_command(
                r#"C:\Users\USER\AppData\Roaming\npm\claude.cmd --dangerously-skip-permissions"#
            )
            .expect("command"),
            [
                r"C:\Users\USER\AppData\Roaming\npm\claude.cmd",
                "--dangerously-skip-permissions"
            ]
        );
    }

    #[test]
    fn windows_command_parser_groups_quoted_paths_and_empty_arguments() {
        assert_eq!(
            parse_windows_command(r#""C:\Program Files\Claude\claude.exe" --name ''"#)
                .expect("command"),
            [r"C:\Program Files\Claude\claude.exe", "--name", ""]
        );
    }

    #[test]
    fn windows_command_parser_rejects_unterminated_quotes() {
        assert!(parse_windows_command(r#""C:\Program Files\Claude"#).is_err());
    }

    #[test]
    fn windows_command_parser_preserves_escaped_json_quotes() {
        assert_eq!(
            parse_windows_command("tool --json \"{\\\"key\\\":\\\"value\\\"}\"").expect("command"),
            ["tool", "--json", r#"{"key":"value"}"#]
        );
    }
}
