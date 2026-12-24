//! The same comparison runs before replacing a live member and again in its launcher.
use super::super::codex_voice_analyst::ActorLaunchConfig;
use super::{
    decision::{self, Applies, Change, Conflict, Parts, digest},
    grok, native_acp, pi, replaced, workspace_path,
};
use cccc_contracts::{ActorRuntime as Runtime, RuntimeMode};
use cccc_core::HomeLayout;
use serde_json::{Map, Value};
use std::{collections::BTreeMap, io, path::Path};

type Env = BTreeMap<String, String>;
type Document = Map<String, Value>;

/// Keep every unrecognised flag, including conflicting overrides, in the
/// comparison. A changed model is safe only when its selector is unambiguous.
fn normalized(rt: Runtime, command: &[String]) -> (Vec<String>, String, String) {
    let mut args = Vec::new();
    let mut model = String::new();
    let mut effort = String::new();
    let mut i = 1;
    while i < command.len() {
        let arg = &command[i];
        let (flag, value) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(a, b)| (a, Some(b)));
        if flag == "--" {
            args.extend_from_slice(&command[i..]);
            break;
        }
        if rt == Runtime::Hermes && matches!(arg.as_str(), "--yolo" | "-y") {
            i += 1;
            continue;
        }
        let is_model = matches!(flag, "--model" | "-m") && rt != Runtime::Kilo;
        let is_effort = matches!(rt, Runtime::Pi | Runtime::Omp) && flag == "--thinking";
        let log = matches!(rt, Runtime::Kilo | Runtime::Opencode) && flag == "--log-level";
        if (is_model || is_effort || log)
            && let Some(v) = value.or_else(|| command.get(i + 1).map(String::as_str))
            && !v.is_empty()
            && !v.starts_with('-')
        {
            if (is_model && !model.is_empty()) || (is_effort && !effort.is_empty()) {
                return (command[1..].to_vec(), String::new(), String::new());
            }
            if is_model {
                model = v.to_owned();
            } else if is_effort {
                effort = v.to_owned();
            }
            i += if value.is_some() { 1 } else { 2 };
            continue;
        }
        args.push(arg.clone());
        i += 1;
    }
    (args, model, effort)
}

/// Only explicit member settings and recognised host selectors identify
/// the launch. The owner also received the controller's unrelated shell state.
pub(crate) fn effective(rt: Runtime, env: &Env, member: &Env) -> Env {
    let mut selected = member.clone();
    selected.retain(|key, _| key != "PATH" && !key.starts_with("CCCC_"));
    let keys: &[&str] = match rt {
        Runtime::Opencode => &[
            "OPENAI_BASE_URL",
            "OPENCODE_CONFIG_CONTENT",
            "OPENCODE_CONFIG",
            "OPENCODE_CONFIG_DIR",
            "OPENCODE_DB",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
        ],
        Runtime::Kilo => &[
            "OPENAI_BASE_URL",
            "KILO_CONFIG_CONTENT",
            "KILO_CONFIG",
            "KILO_CONFIG_DIR",
            "KILO_DB",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
        ],
        Runtime::Pi => &[
            "PI_CODING_AGENT_DIR",
            "PI_CODING_AGENT_SESSION_DIR",
            "OPENAI_BASE_URL",
            "ANTHROPIC_BASE_URL",
        ],
        Runtime::Grok => &["GROK_HOME", "GROK_BASE_URL", "XAI_BASE_URL"],
        Runtime::Hermes => &[
            "HERMES_HOME",
            "HERMES_PROFILE",
            "OPENAI_BASE_URL",
            "ANTHROPIC_BASE_URL",
        ],
        Runtime::Kimi => &["KIMI_CODE_HOME", "KIMI_BASE_URL", "KIMI_API_BASE_URL"],
        Runtime::Copilot => &[
            "COPILOT_HOME",
            "COPILOT_PROVIDER_BASE_URL",
            "COPILOT_PROVIDERS_CONFIG",
            "COPILOT_PROVIDER_TYPE",
            "GH_HOST",
        ],
        Runtime::Omp => cccc_runtime::OMP_ENVIRONMENT,
        Runtime::Qoder => &["QODER_CONFIG_DIR", "QODER_PERSONAL_ACCESS_TOKEN"],
        Runtime::Vibe => &[
            "VIBE_HOME",
            "VIBE_SESSION_LOGGING",
            "VIBE_SESSION_LOGGING__SAVE_DIR",
            "MISTRAL_API_KEY",
            "MISTRAL_BASE_URL",
        ],
        Runtime::Antigravity => &["GEMINI_CLI_HOME", "ANTIGRAVITY_AGENT_HOME"],
        Runtime::Droid => &["FACTORY_HOME"],
        Runtime::Kiro => &["KIRO_HOME"],
        _ => &[],
    };
    for key in ["HOME", "USERPROFILE"].iter().chain(keys) {
        // A local launch without a session owner inherits the daemon's
        // environment for selectors the member did not set.
        if let Some(value) = env
            .get(*key)
            .or_else(|| member.get(*key))
            .cloned()
            .or_else(|| std::env::var(*key).ok())
        {
            selected.insert((*key).to_owned(), value);
        }
    }
    selected
}

pub(crate) fn parts(rt: Runtime, cwd: &Path, cmd: &[String], env: &Env) -> Parts {
    let (args, model, effort) = normalized(rt, cmd);
    let mut storage_flags = Vec::new();
    let mut endpoint_flags = Vec::new();
    let mut flags = args.iter().map(String::as_str);
    while let Some(arg) = flags.next() {
        if arg == "--" {
            break;
        }
        let (key, inline) = arg
            .split_once('=')
            .map_or((arg, None), |(k, v)| (k, Some(v)));
        let target = match (rt, key) {
            (Runtime::Hermes, "-p" | "--profile")
            | (Runtime::Omp, "--profile")
            | (Runtime::Qoder, "--config-dir") => &mut storage_flags,
            (Runtime::Pi, "--provider")
            | (
                Runtime::Grok,
                "--cli-chat-proxy-base-url"
                | "--xai-api-base-url"
                | "--grok-ws-origin"
                | "--grok-ws-url",
            ) => &mut endpoint_flags,
            _ => continue,
        };
        target.push((key, inline.or_else(|| flags.next())));
    }
    let mut storage = BTreeMap::new();
    let mut address = BTreeMap::new();
    let mut rest = BTreeMap::new();
    let mut providers = Vec::new();
    let mut inline = BTreeMap::new();

    for (key, value) in env {
        if key == "PATH" || key.starts_with("CCCC_") {
            continue;
        }
        // Compare the parsed configuration, not its formatting. The provider
        // and endpoint take precedence over other settings. Preserve an
        // unparseable configuration in the ordinary settings comparison.
        if matches!(
            (rt, key.as_str()),
            (Runtime::Opencode, "OPENCODE_CONFIG_CONTENT") | (Runtime::Kilo, "KILO_CONFIG_CONTENT")
        ) && let Ok(mut config) = serde_json::from_str::<Value>(value)
        {
            config.sort_all_objects();
            for table in ["provider", "providers"] {
                if let Some(entries) = config[table].as_object() {
                    for (name, entry) in entries {
                        providers.push((
                            table,
                            name.clone(),
                            entry["options"]["baseURL"].clone(),
                            entry["settings"]["baseURL"].clone(),
                        ));
                    }
                }
            }
            inline.insert(key, config);
            continue;
        }
        if key.ends_with("_HOME")
            || (rt == Runtime::Omp && cccc_runtime::OMP_ENVIRONMENT.contains(&key.as_str()))
            || key.ends_with("_DB")
            || key.ends_with("_CONFIG_DIR")
            || (matches!(
                rt,
                Runtime::Pi | Runtime::Omp | Runtime::Opencode | Runtime::Kilo | Runtime::Hermes
            ) && matches!(
                key.as_str(),
                "OPENAI_API_KEY" | "ANTHROPIC_API_KEY" | "ANTHROPIC_AUTH_TOKEN"
            ))
            || matches!(
                key.as_str(),
                "HOME"
                    | "USERPROFILE"
                    | "HERMES_PROFILE"
                    | "QODER_PERSONAL_ACCESS_TOKEN"
                    | "VIBE_SESSION_LOGGING"
                    | "VIBE_SESSION_LOGGING__SAVE_DIR"
                    | "MISTRAL_API_KEY"
                    | "PI_CODING_AGENT_DIR"
                    | "PI_CODING_AGENT_SESSION_DIR"
                    | "OPENCODE_CONFIG"
                    | "KILO_CONFIG"
            )
        {
            storage.insert(key, value);
        } else if key.ends_with("_BASE_URL")
            || key.ends_with("_ENDPOINT")
            || key.ends_with("_API_BASE")
            || key.contains("PROVIDER")
        {
            address.insert(key, value);
        } else if !(rt == Runtime::Grok && key == "GROK_API_KEY") {
            rest.insert(key, value);
        }
    }
    Parts {
        model,
        effort,
        workspace: workspace_path(cwd),
        storage: digest(&(storage, storage_flags)),
        address: digest(&(address, endpoint_flags, providers)),
        settings: digest(&(args, rest, inline)),
    }
}

fn provider(rt: Runtime, model: &str) -> Option<&str> {
    let sep = match rt {
        Runtime::Opencode | Runtime::Copilot | Runtime::Pi | Runtime::Omp => '/',
        Runtime::Hermes => ':',
        _ => return None,
    };
    model.split_once(sep).map(|(p, _)| p)
}

pub(super) fn compare(
    rt: Runtime,
    command: &[String],
    saved: &Document,
    now: &Parts,
    terminal: bool,
    legacy: impl Fn(&[String]) -> bool,
) -> io::Result<Option<Change>> {
    let applies = Applies {
        model: matches!(
            rt,
            Runtime::Pi | Runtime::Hermes | Runtime::Opencode | Runtime::Kimi | Runtime::Copilot
        ) || (matches!(rt, Runtime::Grok | Runtime::Omp) && !terminal),
        effort: rt == Runtime::Pi,
    };
    let previous = Parts::from_receipt(saved);
    let old = previous
        .as_ref()
        .map(|v| v.model.as_str())
        .or_else(|| saved.get("model").and_then(Value::as_str));
    let result = if let Some(before) = previous.as_ref() {
        decision::compare(before, now, applies)
    } else if saved.contains_key(Parts::KEY) {
        Err(Conflict::Settings)
    } else if legacy(command) {
        Ok(None)
    } else if saved.contains_key("identity")
        && !matches!(rt, Runtime::Opencode | Runtime::Kilo | Runtime::Grok)
    {
        // Older Pi and native ACP receipts combined the entire controller
        // environment with the command in a single digest. A different login
        // shell alone invalidates it. Compare what was stored separately and
        // verify explicit selections before establishing the first baseline.
        let before = Parts {
            model: old.map(str::to_owned).unwrap_or_else(|| {
                if applies.model {
                    String::new()
                } else {
                    now.model.clone()
                }
            }),
            effort: String::new(),
            ..now.clone()
        };
        decision::compare(&before, now, applies)
    } else if let Some(old) = old {
        let matches = old != now.model
            && decision::restore_model(rt, command, old).is_some_and(|prior| legacy(&prior));
        decision::compare_legacy(old, &now.model, matches, applies)
    } else {
        Err(Conflict::Settings)
    };
    if matches!(result, Err(Conflict::Workspace | Conflict::Storage)) {
        return result.map_err(Conflict::into_io);
    }
    // Two different display names can resolve to different providers even
    // though neither name contains a slash. Require a qualified model ID
    // on both sides before changing the model of a saved OMP conversation.
    if rt == Runtime::Omp
        && result.as_ref().is_ok_and(Option::is_some)
        && old
            .and_then(|name| provider(rt, name))
            .is_none_or(str::is_empty)
    {
        return Err(Conflict::Address.into_io());
    }
    if let Some(old) = old
        && !old.is_empty()
        && !now.model.is_empty()
    {
        if provider(rt, old) != provider(rt, &now.model) {
            return Err(Conflict::Address.into_io());
        }
        if rt == Runtime::Opencode
            && old.split_once('#').map(|v| v.1) != now.model.split_once('#').map(|v| v.1)
        {
            return Err(Conflict::Settings.into_io());
        }
    }
    result.map_err(Conflict::into_io)
}

pub(crate) fn controlled(
    rt: Runtime,
    cwd: &Path,
    cmd: &[String],
    env: &Env,
    current: &Parts,
    doc: &Document,
    previous_default: bool,
) -> io::Result<Option<Change>> {
    let saved = Value::Object(doc.clone());
    if saved["identity"]["workspace_path"] != workspace_path(cwd) {
        return Err(Conflict::Workspace.into_io());
    }
    if !saved["identity"]["launch_fingerprint"]
        .as_str()
        .is_some_and(|f| f.len() == 64 && f.bytes().all(|v| v.is_ascii_hexdigit()))
    {
        return Err(Conflict::Settings.into_io());
    }
    compare(rt, cmd, doc, current, false, |prior| {
        if rt == Runtime::Pi {
            let Ok((id, p)) = pi::launch(cwd, prior, env) else {
                return false;
            };
            return p
                .as_ref()
                .is_some_and(|p| replaced::identity_resumes(&saved, &id, p));
        }
        let (id, p) = native_acp::launch(cwd, prior, env);
        if replaced::identity_resumes(&saved, &id, &p) {
            return true;
        }
        if previous_default {
            let (id, p) = native_acp::launch(cwd, &["kimi".into(), "--yolo".into()], env);
            return replaced::identity_resumes(&saved, &id, &p);
        }
        false
    })
}

pub(crate) fn check_grok_terminal(
    home: &HomeLayout,
    group: &str,
    actor: &str,
    cwd: &Path,
    command: &[String],
    env: &Env,
) -> io::Result<()> {
    if !super::resume_enabled()
        || grok::terminal_selects_session(command)
        || command.iter().any(|arg| arg == "--")
    {
        return Ok(());
    }
    grok::check(home, group, actor, cwd, command, env, true)
}

pub(crate) fn check_adapter(home: &HomeLayout, c: &ActorLaunchConfig) -> io::Result<()> {
    let (g, a, rt, cwd, cmd, env) = (
        c.group_id.as_str(),
        c.actor_id.as_str(),
        c.runtime,
        c.workdir.as_path(),
        c.command.as_slice(),
        &c.environment,
    );
    if !super::resume_enabled() {
        return Ok(());
    }
    let settings = effective(rt, env, &c.member_environment);
    match rt {
        Runtime::Grok => grok::check(home, g, a, cwd, cmd, &settings, false),
        Runtime::Kilo | Runtime::Opencode => {
            super::opencode::check(rt, home, g, a, cwd, cmd, &settings)
        }
        Runtime::Pi => {
            if let Some(doc) = pi::launch_slot(home, g, a)?.document {
                controlled(
                    rt,
                    cwd,
                    cmd,
                    env,
                    &parts(rt, cwd, cmd, &settings),
                    &doc,
                    false,
                )?;
            }
            Ok(())
        }
        Runtime::Antigravity if c.runtime_mode == RuntimeMode::Acp => {
            let dir = crate::antigravity_acp_setup::data_dir(cwd, env);
            super::antigravity::check(home, g, a, cwd, cmd, &dir, &parts(rt, cwd, cmd, &settings))
                .map(drop)
        }
        _ if rt == Runtime::Hermes || rt.is_headless_acp(c.runtime_mode) => {
            if let Some((doc, _)) =
                native_acp::read_attempted(&native_acp::receipt_path(home, g, a, rt)?)?
            {
                let mut env = env.clone();
                cccc_runtime::inherit_acp_login_environment(rt, &mut env);
                if rt == Runtime::Auggie {
                    env.insert("AUGMENT_DISABLE_AUTO_UPDATE".to_owned(), "1".to_owned());
                }
                let default;
                let args = if cmd.is_empty() {
                    default = cccc_runtime::default_command_for(rt, RuntimeMode::Acp);
                    &default[..]
                } else {
                    cmd
                };
                controlled(
                    rt,
                    cwd,
                    args,
                    &env,
                    &parts(rt, cwd, args, &effective(rt, &env, &c.member_environment)),
                    &doc,
                    rt == Runtime::Kimi && cmd.is_empty(),
                )?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn classify(
        rt: Runtime,
        old: &[&str],
        new: &[&str],
        terminal: bool,
    ) -> io::Result<Option<Change>> {
        let command = |values: &[&str]| values.iter().map(|v| v.to_string()).collect::<Vec<_>>();
        let mut doc = Document::new();
        let cwd = Path::new("/fixture");
        let env = Env::new();
        parts(rt, cwd, &command(old), &env).insert_into(&mut doc);
        let cmd = command(new);
        compare(
            rt,
            &cmd,
            &doc,
            &parts(rt, cwd, &cmd, &env),
            terminal,
            |_| panic!("not a legacy receipt"),
        )
    }
    #[test]
    fn only_host_selectors_and_member_settings_survive_environment_projection() {
        for rt in [
            Runtime::Pi,
            Runtime::Kimi,
            Runtime::Grok,
            Runtime::Opencode,
            Runtime::Kilo,
            Runtime::Hermes,
        ] {
            let cwd = Path::new("/work");
            let from = |bin: &str, host: &str, home: &str, local: &str| {
                let shared = Env::from([
                    ("SSH_CONNECTION".into(), host.into()),
                    ("HOME".into(), home.into()),
                ]);
                let member = Env::from([
                    ("CCCC_CLI".into(), bin.into()),
                    ("PATH".into(), host.into()),
                    ("CUSTOM".into(), local.into()),
                ]);
                parts(rt, cwd, &[bin.into()], &effective(rt, &shared, &member))
            };
            let old = from("/bin/one", "shell-1", "profile", "first");
            assert_eq!(old, from("/bin/two", "shell-2", "profile", "first"));
            assert_ne!(
                old.storage,
                from("one", "shell-2", "other", "first").storage
            );
            assert_ne!(
                old.settings,
                from("one", "shell-2", "profile", "other").settings
            );
        }
    }

    #[test]
    fn omp_model_switches_require_acp_readback_and_the_same_provider() {
        for old in [&["omp"][..], &["omp", "--model", "First"]] {
            let error = classify(Runtime::Omp, old, &["omp", "--model", "Other"], false)
                .expect_err("unconfirmed provider");
            assert_eq!(decision::refused(&error), Some(Conflict::Address));
        }
        let old = &["omp", "--model", "lab/small"];
        let next = &["omp", "--model", "lab/large"];
        assert!(
            classify(Runtime::Omp, old, next, false)
                .expect("ACP switch")
                .is_some()
        );
        let conflict = |new: &[&str], terminal| {
            decision::refused(
                &classify(Runtime::Omp, old, new, terminal).expect_err("unsupported change"),
            )
        };
        assert_eq!(conflict(next, true), Some(Conflict::UnconfirmedModel));
        assert_eq!(
            conflict(&["omp", "--model", "other/small"], false),
            Some(Conflict::Address)
        );
        assert_eq!(
            conflict(&["omp", "--model", "lab/small", "--thinking", "high"], true),
            Some(Conflict::UnconfirmedModel)
        );
    }

    #[test]
    fn inherited_acp_storage_and_login_selectors_are_compared_without_recording_values() {
        for (runtime, keys) in [
            (Runtime::Omp, cccc_runtime::OMP_ENVIRONMENT),
            (
                Runtime::Qoder,
                &["QODER_CONFIG_DIR", "QODER_PERSONAL_ACCESS_TOKEN"][..],
            ),
            (
                Runtime::Vibe,
                &[
                    "VIBE_HOME",
                    "VIBE_SESSION_LOGGING",
                    "VIBE_SESSION_LOGGING__SAVE_DIR",
                    "MISTRAL_API_KEY",
                ][..],
            ),
        ] {
            for key in keys {
                let selected = |value: &str| {
                    let env = effective(
                        runtime,
                        &Env::from([(key.to_string(), value.to_owned())]),
                        &Env::new(),
                    );
                    parts(runtime, Path::new("/work"), &[], &env)
                };
                let first = selected("fixture-initial");
                assert!(
                    !serde_json::to_string(&first)
                        .expect("parts")
                        .contains("fixture-initial")
                );
                assert_eq!(
                    decision::compare(&first, &selected("fixture-next"), Applies::default()),
                    Err(Conflict::Storage),
                    "{key}"
                );
            }
        }
    }

    #[test]
    fn legacy_environment_hashes_do_not_hide_a_workspace_or_new_receipt_error() {
        for rt in [Runtime::Pi, Runtime::Kimi] {
            let cwd = Path::new("/work");
            let cmd = vec![rt.wire_name().into(), "--model".into(), "b".into()];
            let settings = parts(rt, cwd, &cmd, &Env::new());
            let mut doc:Document = serde_json::from_value(json!({"identity":{"workspace_path":workspace_path(cwd),"launch_fingerprint": "a".repeat(64)}})).expect("legacy");
            let verify =
                |doc: &Document| controlled(rt, cwd, &cmd, &Env::new(), &settings, doc, false);
            assert_eq!(
                verify(&doc).expect("legacy").expect("verify").target_model,
                "b"
            );
            let identity = doc["identity"].clone();
            for invalid in [None, Some(json!(7)), Some(json!(""))] {
                let mut incomplete = identity.clone();
                let object = incomplete.as_object_mut().expect("identity");
                if let Some(value) = invalid {
                    object.insert("launch_fingerprint".into(), value);
                } else {
                    object.remove("launch_fingerprint");
                }
                doc.insert("identity".into(), incomplete);
                assert_eq!(
                    decision::refused(&verify(&doc).expect_err("incomplete identity")),
                    Some(Conflict::Settings)
                );
            }
            doc.insert("identity".into(), identity);
            doc.insert("parts".into(), json!({}));
            assert_eq!(
                decision::refused(&verify(&doc).expect_err("malformed")),
                Some(Conflict::Settings)
            );
            doc["identity"]["workspace_path"] = json!("/elsewhere");
            assert_eq!(
                decision::refused(&verify(&doc).expect_err("cwd")),
                Some(Conflict::Workspace)
            );
        }
    }

    #[test]
    fn a_provider_credential_is_distinct_from_an_unrelated_tool_token() {
        for rt in [
            Runtime::Pi,
            Runtime::Opencode,
            Runtime::Kilo,
            Runtime::Hermes,
        ] {
            let base = parts(rt, Path::new("/work"), &[], &Env::new());
            let classify_key = |key: &str| {
                let member = Env::from([(key.into(), "fixture".into())]);
                let now = parts(rt, Path::new("/work"), &[], &member);
                decision::compare(&base, &now, Applies::default())
            };
            for key in [
                "OPENAI_API_KEY",
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
            ] {
                assert_eq!(classify_key(key), Err(Conflict::Storage), "{rt:?} {key}");
            }
            assert_eq!(classify_key("TOOL_ACCESS_TOKEN"), Err(Conflict::Settings));
        }
    }

    #[test]
    fn a_provider_or_endpoint_is_not_a_model_change() {
        for (rt, key, table, options) in [
            (
                Runtime::Opencode,
                "OPENCODE_CONFIG_CONTENT",
                "providers",
                "settings",
            ),
            (Runtime::Kilo, "KILO_CONFIG_CONTENT", "provider", "options"),
        ] {
            let make = |config: &str| {
                let env = Env::from([(key.into(), config.to_owned())]);
                parts(rt, Path::new("/project"), &[rt.wire_name().into()], &env)
            };
            let config = json!({(table):{"fixture":{(options):{"baseURL":"http://127.0.0.1:4242","apiKey":"secret-fixture"}}}});
            let text = config.to_string();
            let old = make(&text);
            assert_eq!(
                old,
                make(&serde_json::to_string_pretty(&config).expect("pretty"))
            );
            assert!(
                !serde_json::to_string(&old)
                    .expect("json")
                    .contains("secret-fixture")
            );
            for updated in [
                text.replace("4242", "4422"),
                text.replace("\"fixture\"", "\"other\""),
            ] {
                assert_eq!(
                    decision::compare(&old, &make(&updated), Applies::default()),
                    Err(Conflict::Address)
                );
            }
            let mut other = config;
            other["update"] = json!("disable");
            assert_eq!(
                decision::compare(&old, &make(&other.to_string()), Applies::default()),
                Err(Conflict::Settings)
            );
            assert_eq!(
                decision::compare(&make("{"), &make("invalid"), Applies::default()),
                Err(Conflict::Settings)
            );
        }
        let err = classify(
            Runtime::Opencode,
            &["opencode", "--model", "p/m"],
            &["opencode", "--model=q/m"],
            false,
        )
        .expect_err("different provider");
        assert_eq!(decision::refused(&err), Some(Conflict::Address));
    }

    #[test]
    fn only_a_verified_mode_can_apply_a_changed_model() {
        let a = ["grok", "--model", "old"];
        let b = ["grok", "--model=new"];
        assert!(classify(Runtime::Grok, &a, &b, true).is_err());
        assert_eq!(
            classify(Runtime::Grok, &a, &b, false)
                .expect("ACP")
                .expect("apply")
                .target_model,
            "new"
        );
        for rt in [
            Runtime::Droid,
            Runtime::Kiro,
            Runtime::Auggie,
            Runtime::Devin,
            Runtime::Antigravity,
        ] {
            assert!(
                classify(
                    rt,
                    &[rt.wire_name()],
                    &[rt.wire_name(), "--model", "another"],
                    false
                )
                .is_err()
            );
        }
        assert!(
            classify(
                Runtime::Opencode,
                &["opencode", "--model", "p/m"],
                &["opencode"],
                false
            )
            .is_err()
        );
    }

    #[test]
    fn known_local_settings_and_thinking_are_distinct_from_unknown_arguments() {
        assert!(
            classify(Runtime::Hermes, &["hermes"], &["hermes", "--yolo"], false)
                .expect("approval")
                .is_none()
        );
        assert!(
            classify(
                Runtime::Opencode,
                &["opencode"],
                &["opencode", "--log-level=debug"],
                false
            )
            .expect("logging")
            .is_none()
        );
        let p = classify(
            Runtime::Pi,
            &["pi", "--thinking", "low"],
            &["pi", "--thinking=high"],
            false,
        )
        .expect("Pi")
        .expect("apply");
        assert_eq!(p.target_effort, "high");
        assert!(
            classify(
                Runtime::Pi,
                &["pi"],
                &["pi", "--provider", "another"],
                false
            )
            .is_err()
        );
        assert!(
            classify(
                Runtime::Kimi,
                &["kimi"],
                &["kimi", "--model", "x", "--model", "y"],
                false
            )
            .is_err()
        );
    }
}
