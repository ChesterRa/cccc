//! Carries the API provider chosen in the environment CCCC was started from
//! across the managed launcher's env_clear boundary.
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The credentials Claude Code uses without asking.
const TOKENS: &[&str] = &["ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN"];
/// Used only once someone has approved it in Claude Code.
const API_KEY: &str = "ANTHROPIC_API_KEY";
const ENDPOINT: &[&str] = &["ANTHROPIC_BASE_URL", "ANTHROPIC_CUSTOM_HEADERS"];
/// A provider's models go with its credential: another provider lacks them.
const MODELS: &[&str] = &[
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_FABLE_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "CLAUDE_CODE_SUBAGENT_MODEL",
    "CLAUDE_CODE_AUTO_COMPACT_WINDOW",
];
/// Cloud providers also need their own credential chain, which is not carried.
const CLOUD: &[&str] = &[
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
];

/// Where an organisation's settings files are, by platform. Policies delivered
/// by a server or a device manager are not visible here.
const MANAGED: &str = if cfg!(test) {
    "/nonexistent/claude-code"
} else if cfg!(windows) {
    r"C:\Program Files\ClaudeCode"
} else if cfg!(target_os = "macos") {
    "/Library/Application Support/ClaudeCode"
} else {
    "/etc/claude-code"
};

fn carried() -> impl Iterator<Item = &'static str> {
    TOKENS
        .iter()
        .chain(&[API_KEY])
        .chain(ENDPOINT)
        .chain(MODELS)
        .copied()
}

pub(super) fn keys() -> impl Iterator<Item = &'static str> {
    CLOUD.iter().copied().chain(carried())
}

/// Fills the session's settings with the host's provider variables when nothing
/// else says how this session reaches a model.
///
/// The host's variables are not added to a provider found elsewhere, because
/// that would send one provider's credential to another's endpoint. The
/// session's own variables come first, then the Claude settings files on this
/// machine, the organisation's included; either one choosing a credential, an
/// endpoint or a cloud provider leaves the host's out, and so does a file that
/// cannot be read. An endpoint is carried only with a token: without one,
/// or with an API key nobody has approved, Claude Code would send a stored
/// sign-in to it.
pub(super) fn inherit(
    settings: &mut Map<String, Value>,
    host: &BTreeMap<String, String>,
    config_dir: &Path,
    cwd: &Path,
) {
    let set = |key: &str| host.get(key).filter(|value| !value.is_empty());
    let any = |keys: &[&str]| keys.iter().any(|key| set(key).is_some());
    let usable = any(TOKENS) || (any(&[API_KEY]) && !any(ENDPOINT));
    if !usable || any(CLOUD) || chooses_provider(settings) {
        return;
    }
    let Some(files) = settings_for_inheritance(config_dir, cwd, Path::new(MANAGED)) else {
        return;
    };
    if files.iter().any(chooses_provider) {
        return;
    }
    let Some(env) = settings.get_mut("env").and_then(Value::as_object_mut) else {
        return;
    };
    for key in carried() {
        let elsewhere = || {
            files
                .iter()
                .any(|file| file.get("env").is_some_and(|env| env.get(key).is_some()))
        };
        if let Some(value) = set(key)
            && !env.contains_key(key)
            && !elsewhere()
        {
            env.insert(key.into(), Value::String(value.clone()));
        }
    }
}

fn settings_for_inheritance(
    config_dir: &Path,
    cwd: &Path,
    managed: &Path,
) -> Option<Vec<Map<String, Value>>> {
    let mut paths: Vec<PathBuf> = vec![
        config_dir.join("settings.json"),
        cwd.join(".claude/settings.json"),
        cwd.join(".claude/settings.local.json"),
        managed.join("managed-settings.json"),
    ];
    // Claude also reads personal settings at the main checkout. Shared
    // settings.json stays relative to the directory the session runs in.
    if !cfg!(windows) {
        let root = local_settings_root(cwd);
        if root != cwd {
            paths.push(root.join(".claude/settings.local.json"));
        }
    }
    match std::fs::read_dir(managed.join("managed-settings.d")) {
        Ok(entries) => {
            for entry in entries {
                paths.push(entry.ok()?.path());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    paths
        .iter()
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .map(|path| {
            let mut file = read(path)?;
            // A Windows settings file can select a provider with any casing.
            // Check it before carrying credentials into the new session.
            if let Some(env) = file.get_mut("env").and_then(Value::as_object_mut) {
                super::normalize_settings_env(env);
            }
            // A managed sign-in requirement can reject an otherwise valid
            // token. The same keys in ordinary settings need not enforce it.
            if path.starts_with(managed)
                && (file.contains_key("forceLoginMethod")
                    || file.contains_key("forceLoginOrgUUID")
                    || file.contains_key("forceLoginGatewayUrl")
                    || file.get("enforceAnthropicSignIn").and_then(Value::as_bool) == Some(true))
            {
                return None;
            }
            Some(file)
        })
        .collect()
}

fn local_settings_root(cwd: &Path) -> PathBuf {
    let root = cccc_core::runtime_mcp::workspace_root(cwd);
    main_checkout(&root).unwrap_or(root)
}

/// Claude uses the main checkout only when both links agree. A worktree
/// mounted by itself in a container may have no access to the other end.
fn main_checkout(root: &Path) -> Option<PathBuf> {
    let marker = root.join(".git");
    let private = git_path(&marker, "gitdir: ")?;
    let git = git_path(&private.join("commondir"), "")?;
    if !git.ends_with(".git") || !git.is_dir() || git_path(&private.join("gitdir"), "")? != marker {
        return None;
    }
    git.parent().map(Path::to_path_buf)
}

fn git_path(file: &Path, prefix: &str) -> Option<PathBuf> {
    if !file.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    let path = text.trim_end_matches(['\r', '\n']).strip_prefix(prefix)?;
    if path.is_empty() {
        return None;
    }
    file.parent()?.join(path).canonicalize().ok()
}

fn chooses_provider(settings: &Map<String, Value>) -> bool {
    settings.contains_key("apiKeyHelper")
        || settings
            .get("env")
            .and_then(Value::as_object)
            .is_some_and(|env| {
                TOKENS
                    .iter()
                    .chain(&[API_KEY])
                    .chain(ENDPOINT)
                    .chain(CLOUD)
                    .any(|key| env.contains_key(*key))
            })
}

/// `None` when the file is there but says nothing certain.
fn read(path: &Path) -> Option<Map<String, Value>> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).ok(),
        Err(error) => (error.kind() == std::io::ErrorKind::NotFound).then(Map::new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn filled(member: Value, host: &[(&str, &str)], user: Value, project: Value) -> Value {
        let temp = tempfile::tempdir().expect("tempdir");
        let (config, cwd) = (temp.path().join("config"), temp.path().join("project"));
        std::fs::create_dir_all(cwd.join(".claude")).expect("project settings directory");
        std::fs::create_dir_all(&config).expect("user settings directory");
        std::fs::write(config.join("settings.json"), user.to_string()).expect("user settings");
        std::fs::write(cwd.join(".claude/settings.json"), project.to_string())
            .expect("project settings");
        let mut settings = json!({"env": member}).as_object().expect("object").clone();
        let host = host
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        inherit(&mut settings, &host, &config, &cwd);
        settings["env"].clone()
    }

    const HOST: &[(&str, &str)] = &[
        ("ANTHROPIC_AUTH_TOKEN", "host"),
        ("ANTHROPIC_BASE_URL", "https://gateway.invalid"),
        ("ANTHROPIC_MODEL", "vendor-large"),
        ("UNRELATED_SECRET", "not-for-claude"),
    ];

    #[test]
    fn a_host_provider_reaches_a_member_that_chose_none() {
        assert_eq!(
            filled(json!({"CCCC_ACTOR_ID":"peer"}), HOST, json!({}), json!({})),
            json!({"CCCC_ACTOR_ID":"peer","ANTHROPIC_AUTH_TOKEN":"host",
                "ANTHROPIC_BASE_URL":"https://gateway.invalid","ANTHROPIC_MODEL":"vendor-large"})
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_launch_env_project_endpoint_blocks_host_credentials() {
        let host = &[
            ("ANTHROPIC_AUTH_TOKEN", "host"),
            ("ANTHROPIC_MODEL", "host-model"),
        ];
        let project = json!({"env":{"Anthropic_Base_Url":"another-endpoint"}});
        assert_eq!(filled(json!({}), host, json!({}), project), json!({}));
        let user = json!({"env":{"anthropic_model":"user-model"}});
        assert_eq!(
            filled(json!({}), host, user, json!({})),
            json!({"ANTHROPIC_AUTH_TOKEN":"host"})
        );
    }

    #[test]
    fn a_provider_chosen_elsewhere_is_never_mixed_with_the_hosts() {
        for member in [
            json!({"ANTHROPIC_API_KEY":"member"}),
            json!({"ANTHROPIC_BASE_URL":"https://member.invalid"}),
            json!({"CLAUDE_CODE_USE_BEDROCK":"1"}),
        ] {
            assert_eq!(filled(member.clone(), HOST, json!({}), json!({})), member);
        }
        for file in [
            json!({"apiKeyHelper":"helper"}),
            json!({"env":{"ANTHROPIC_BASE_URL":"https://user.invalid"}}),
            json!("not an object"),
        ] {
            assert_eq!(filled(json!({}), HOST, file.clone(), json!({})), json!({}));
            assert_eq!(filled(json!({}), HOST, json!({}), file), json!({}));
        }
    }

    #[test]
    fn nothing_that_could_redirect_a_stored_sign_in_is_carried() {
        for host in [
            &[("ANTHROPIC_BASE_URL", "https://gateway.invalid")][..],
            &[
                ("ANTHROPIC_API_KEY", "key"),
                ("ANTHROPIC_BASE_URL", "https://gateway.invalid"),
            ],
            &[("ANTHROPIC_AUTH_TOKEN", ""), ("ANTHROPIC_BASE_URL", "")],
            &[
                ("ANTHROPIC_AUTH_TOKEN", "host"),
                ("CLAUDE_CODE_USE_VERTEX", "1"),
            ],
        ] {
            assert_eq!(filled(json!({}), host, json!({}), json!({})), json!({}));
        }
    }

    #[test]
    fn an_api_key_without_an_endpoint_is_carried_for_claude_code_to_judge() {
        assert_eq!(
            filled(
                json!({}),
                &[("ANTHROPIC_API_KEY", "key")],
                json!({}),
                json!({})
            ),
            json!({"ANTHROPIC_API_KEY":"key"})
        );
    }

    #[test]
    fn an_organisations_settings_files_are_read() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path();
        let files = || settings_for_inheritance(&root.join("none"), &root.join("none"), root);
        assert_eq!(files(), Some(vec![Map::new(); 4]));
        let parts = root.join("managed-settings.d");
        std::fs::create_dir(&parts).expect("managed parts");
        std::fs::write(
            parts.join("10-gateway.json"),
            r#"{"apiKeyHelper":"helper"}"#,
        )
        .expect("managed part");
        std::fs::write(parts.join("notes.txt"), "ignored").expect("unrelated file");
        assert!(files().expect("readable").iter().any(chooses_provider));
        std::fs::write(root.join("managed-settings.json"), "{broken").expect("broken file");
        assert_eq!(files(), None);
    }

    #[test]
    fn a_model_in_the_users_settings_stays() {
        let filled = filled(
            json!({}),
            HOST,
            json!({"env":{"ANTHROPIC_MODEL":"mine"}}),
            json!({}),
        );
        assert_eq!(filled["ANTHROPIC_AUTH_TOKEN"], "host");
        assert!(filled.get("ANTHROPIC_MODEL").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_worktree_respects_only_the_main_checkouts_local_settings() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let main = root.join("main checkout");
        let private = main.join(".git/worktrees/topic");
        let linked = root.join("topic");
        let local = main.join(".claude/settings.local.json");
        for dir in [&private, &main.join(".claude"), &linked, &main.join("src")] {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(
            linked.join(".git"),
            "gitdir: ../main checkout/.git/worktrees/topic\n",
        )?;
        std::fs::write(private.join("commondir"), "../..\n")?;
        std::fs::write(
            private.join("gitdir"),
            linked.join(".git").as_os_str().as_encoded_bytes(),
        )?;
        let launch = |cwd: &Path| {
            let mut settings = Map::from_iter([("env".to_owned(), json!({}))]);
            let host = HOST
                .iter()
                .map(|&(k, v)| (k.to_owned(), v.to_owned()))
                .collect();
            inherit(&mut settings, &host, &root, cwd);
            settings["env"].clone()
        };
        let provider = r#"{"env":{"ANTHROPIC_BASE_URL":"https://project.invalid"}}"#;
        std::fs::write(main.join(".claude/settings.json"), provider)?;
        assert_eq!(launch(&linked)["ANTHROPIC_AUTH_TOKEN"], "host");
        std::fs::write(&local, provider)?;
        assert_eq!(launch(&linked), json!({}));
        assert_eq!(launch(&main.join("src")), json!({}));
        std::fs::write(&local, r#"{"env":{"ANTHROPIC_MODEL":"local"}}"#)?;
        let env = launch(&linked);
        assert!(env.get("ANTHROPIC_MODEL").is_none());
        assert_eq!(env["ANTHROPIC_AUTH_TOKEN"], "host");
        std::fs::write(&local, "{broken")?;
        assert_eq!(launch(&linked), json!({}));
        std::fs::write(private.join("gitdir"), "missing")?;
        assert_eq!(local_settings_root(&linked), linked);
        Ok(())
    }

    #[test]
    fn a_submodule_or_standalone_worktree_keeps_its_own_root() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let parent = temp.path().canonicalize()?;
        let module = parent.join("module");
        std::fs::create_dir_all(parent.join(".git/modules/module"))?;
        std::fs::create_dir_all(module.join("src"))?;
        let marker = module.join(".git");
        std::fs::write(&marker, "gitdir: ../.git/modules/module")?;
        assert_eq!(local_settings_root(&module.join("src")), module);
        std::fs::write(&marker, "bad")?;
        assert_eq!(local_settings_root(&module), module);
        let private = parent.join("bare.git/worktrees/topic");
        std::fs::create_dir_all(&private)?;
        std::fs::write(&marker, "gitdir: ../bare.git/worktrees/topic")?;
        std::fs::write(private.join("commondir"), "../..")?;
        std::fs::write(private.join("gitdir"), "../../../module/.git")?;
        assert_eq!(local_settings_root(&module), module);
        Ok(())
    }

    #[test]
    fn managed_login_requirements_take_precedence_over_the_host() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let managed = root.join("managed");
        let parts = managed.join("managed-settings.d");
        std::fs::create_dir_all(&parts)?;
        let policy = parts.join("login.json");
        let files = || settings_for_inheritance(root, root, &managed);
        for value in [
            json!({"forceLoginMethod":"claudeai"}),
            json!({"forceLoginOrgUUID":"org"}),
            json!({"forceLoginGatewayUrl":"https://gateway.invalid"}),
            json!({"enforceAnthropicSignIn":true}),
        ] {
            std::fs::write(&policy, value.to_string())?;
            assert!(files().is_none());
        }
        std::fs::write(&policy, r#"{"enforceAnthropicSignIn":false}"#)?;
        std::fs::write(
            root.join("settings.json"),
            r#"{"forceLoginMethod":"claudeai"}"#,
        )?;
        assert!(
            !files()
                .expect("ordinary settings")
                .iter()
                .any(chooses_provider)
        );
        Ok(())
    }
}
