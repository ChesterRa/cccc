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

pub(super) fn is_inherited_key(key: &str) -> bool {
    CLOUD.contains(&key) || carried().any(|name| name == key)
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
    let Some(files) = settings_files(config_dir, cwd, Path::new(MANAGED)) else {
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

fn settings_files(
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
        .map(|path| read(path))
        .collect()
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
        let files = || settings_files(&root.join("none"), &root.join("none"), root);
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
}
