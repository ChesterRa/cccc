use super::super::{SessionPurpose, launch::ANALYST_INSTRUCTIONS, launch_command};
use cccc_core::{HomeLayout, local_sessions};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

mod network_environment;
mod provider_environment;

pub(super) const MIN_VERSION: Version = (2, 1, 259);
const VERSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

pub(super) type Version = (u64, u64, u64);

pub(in crate::ops::codex_voice_analyst) struct PreparedClaude {
    pub(super) executable: String,
    pub(super) arguments: Vec<String>,
    pub(super) launch_environment: BTreeMap<String, String>,
    pub(super) config_dir: PathBuf,
    pub(super) settings_path: PathBuf,
    /// Credentials among the session's variables, kept out of error text.
    pub(super) private_values: Vec<String>,
}

impl PreparedClaude {
    pub(in crate::ops::codex_voice_analyst) async fn check_version(
        &self,
        cwd: &Path,
    ) -> io::Result<()> {
        require_supported_version(&self.executable, cwd, &self.launch_environment)
            .await
            .map(|_| ())
            .map_err(crate::ops::not_started::version_probe)
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::ops::codex_voice_analyst) fn prepare(
    home: &HomeLayout,
    configured: &[String],
    environment: &BTreeMap<String, String>,
    cwd: &Path,
    settings_owner: &str,
    purpose: SessionPurpose,
    mcp_server: Value,
    preferred: Option<&Path>,
) -> io::Result<PreparedClaude> {
    prepare_with_host(
        home,
        configured,
        environment,
        cwd,
        settings_owner,
        purpose,
        mcp_server,
        &capture_host_environment(cccc_runtime::unicode_environment()),
        preferred,
    )
}

#[allow(clippy::too_many_arguments)]
pub(in crate::ops::codex_voice_analyst) fn prepare_with_host(
    home: &HomeLayout,
    configured: &[String],
    environment: &BTreeMap<String, String>,
    cwd: &Path,
    settings_owner: &str,
    purpose: SessionPurpose,
    mcp_server: Value,
    inherited: &BTreeMap<String, String>,
    preferred: Option<&Path>,
) -> io::Result<PreparedClaude> {
    let default_command = ["claude".to_owned()];
    let configured = if configured.is_empty() {
        &default_command[..]
    } else {
        configured
    };
    let mut command_environment = inherited.clone();
    cccc_runtime::extend_launch_env(&mut command_environment, environment.clone());
    let executable = launch_command::resolve_runtime_executable(
        &configured[0],
        &command_environment,
        preferred,
    )?;
    let filename = executable
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !direct_claude_filename(&filename, cfg!(windows)) {
        return invalid(
            "Claude managed sessions require the direct claude executable; wrappers and renamed binaries are not supported",
        );
    }
    let parsed = parse_arguments(&configured[1..])?;
    let mut settings = match parsed.settings {
        Some(value) => load_settings(&value, cwd)?,
        None => Map::new(),
    };
    // Agent View forwards a selected environment, not arbitrary caller keys.
    // Task grants use its per-job private settings env, then expire with the job.
    merge_environment(&mut settings, environment)?;
    disable_native_integration(&mut settings)?;
    network_environment::inherit(&mut settings, inherited.clone())?;
    let mut launch_environment = launcher_environment(environment, inherited);
    let config_dir = config_dir(&launch_environment)?;
    provider_environment::inherit(&mut settings, inherited, &config_dir, cwd);
    let settings_root = home.daemon_dir().join("claude-managed");
    std::fs::create_dir_all(&settings_root)?;
    set_private_directory(&settings_root)?;
    // Agent View stores this path in the durable session's respawn metadata.
    // Actor/Analyst owners are stable for resume; task owners are per-job and
    // disposable after cleanup.
    let settings_path = settings_path(home, settings_owner);
    network_environment::extend_launcher(&mut launch_environment, &settings);
    let private_values = private_values(&settings);
    cccc_core::fs::write_secret_json(&settings_path, &Value::Object(settings))?;

    let mut arguments = parsed.arguments;
    arguments.extend([
        "--settings".into(),
        settings_path.to_string_lossy().into_owned(),
        "--mcp-config".into(),
        json!({"mcpServers":{"cccc":mcp_server}}).to_string(),
    ]);
    if purpose == SessionPurpose::VoiceSecretary {
        arguments.push("--strict-mcp-config".into());
    }
    // cmd.exe ends a command at the first line break, which would also drop
    // the arguments after this one.
    let batch = is_batch_launcher(&filename);
    match purpose {
        SessionPurpose::VoiceAnalyst => {
            append_instructions(
                &mut arguments,
                ANALYST_INSTRUCTIONS,
                &settings_path,
                batch.then_some(cwd),
            )?;
        }
        SessionPurpose::VoiceSecretary => append_instructions(
            &mut arguments,
            super::super::launch_secretary::INSTRUCTIONS,
            &settings_path,
            batch.then_some(cwd),
        )?,
        // The first delivery still brings the rules to a member started
        // through a batch launcher.
        SessionPurpose::Actor if batch => {}
        SessionPurpose::Actor => {
            append_system_prompt(&mut arguments, &cccc_core::system_prompt::standing_rules());
        }
    }
    arguments.push("--dangerously-skip-permissions".into());

    Ok(PreparedClaude {
        executable: executable.to_string_lossy().into_owned(),
        arguments,
        launch_environment,
        config_dir,
        settings_path,
        private_values,
    })
}

fn is_batch_launcher(filename: &str) -> bool {
    filename.ends_with(".cmd") || filename.ends_with(".bat")
}

/// `batch_cwd` is the working directory of a launch through a batch launcher,
/// which gets the text in a file. Claude reads the file again whenever it wakes
/// the session, even without CCCC, so it lives and dies with the settings.
fn append_instructions(
    arguments: &mut Vec<String>,
    text: &str,
    settings_path: &Path,
    batch_cwd: Option<&Path>,
) -> io::Result<()> {
    const FILE_FLAG: &str = "--append-system-prompt-file";
    let Some(cwd) = batch_cwd else {
        append_system_prompt(arguments, text);
        return Ok(());
    };
    // The user's own text may have line breaks too, and Claude uses only the
    // last file, so this one carries everything, in the order Claude uses:
    // file, then inline.
    let mut parts = Vec::new();
    if let Some(path) = take_last_value(arguments, FILE_FLAG) {
        parts.push(std::fs::read_to_string(cwd.join(path))?);
    }
    parts.extend(take_last_value(arguments, "--append-system-prompt"));
    parts.push(text.to_owned());
    let path = instructions_path(settings_path);
    cccc_core::fs::atomic_write(&path, parts.join("\n\n").as_bytes())?;
    arguments.extend([FILE_FLAG.into(), path.to_string_lossy().into_owned()]);
    Ok(())
}

/// Removes every use of a flag that takes a value and returns the last value,
/// the one Claude would use. Parsed arguments always have the value.
fn take_last_value(arguments: &mut Vec<String>, flag: &str) -> Option<String> {
    let mut last = None;
    let mut kept = Vec::with_capacity(arguments.len());
    let mut given = std::mem::take(arguments).into_iter();
    while let Some(argument) = given.next() {
        if argument == flag {
            last = given.next();
        } else if let Some(value) = argument
            .strip_prefix(flag)
            .and_then(|rest| rest.strip_prefix('='))
        {
            last = Some(value.to_owned());
        } else {
            kept.push(argument);
        }
    }
    *arguments = kept;
    last
}

/// Adds text to Claude's system prompt after any the user's command already
/// appends. Claude uses only the last inline value, so a second flag would
/// drop theirs; it combines the inline and file forms itself.
fn append_system_prompt(arguments: &mut Vec<String>, text: &str) {
    const FLAG: &str = "--append-system-prompt";
    let last = arguments.iter().rposition(|argument| {
        argument == FLAG
            || argument
                .strip_prefix(FLAG)
                .is_some_and(|rest| rest.starts_with('='))
    });
    match last {
        Some(index) => {
            let value = if arguments[index] == FLAG {
                index + 1
            } else {
                index
            };
            arguments[value].push_str("\n\n");
            arguments[value].push_str(text);
        }
        None => arguments.extend([FLAG.into(), text.into()]),
    }
}

fn private_values(settings: &Map<String, Value>) -> Vec<String> {
    let variables = settings
        .get("env")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())));
    super::super::super::local_headless::journal_private_values(
        &BTreeMap::new(),
        &BTreeMap::new(),
        variables,
    )
}

pub(in crate::ops::codex_voice_analyst) fn settings_path(
    home: &HomeLayout,
    owner: &str,
) -> PathBuf {
    let digest = format!("{:x}", Sha256::digest(owner.as_bytes()));
    home.daemon_dir()
        .join("claude-managed")
        .join(format!("{}.json", &digest[..24]))
}

pub(in crate::ops::codex_voice_analyst) fn instructions_path(settings_path: &Path) -> PathBuf {
    settings_path.with_extension("md")
}

pub(super) fn remove_settings_owner(home: &HomeLayout, settings_owner: &str) -> io::Result<()> {
    let digest = format!("{:x}", Sha256::digest(settings_owner.as_bytes()));
    let root = home.daemon_dir().join("claude-managed");
    remove_file_if_present(&root.join(format!("{}.json", &digest[..24])))?;
    remove_file_if_present(&root.join(format!("{}.md", &digest[..24])))?;
    let path = root.join(&digest[..24]);
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn remove_file_if_present(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Claude Code's own version line. Warnings around it can hold an address or
/// another program's version.
fn launcher_version(output: &[u8]) -> Option<Version> {
    String::from_utf8_lossy(output).lines().find_map(|line| {
        let line = line.trim();
        let raw = line
            .strip_suffix(" (Claude Code)")
            .or_else(|| line.strip_prefix("Claude Code "))
            .unwrap_or(line);
        launch_command::version_number(raw)
    })
}

pub(super) async fn require_supported_version(
    executable: &str,
    cwd: &Path,
    environment: &BTreeMap<String, String>,
) -> io::Result<Version> {
    let mut command = process_command(executable, &["--version".into()], environment)?;
    command
        .current_dir(cwd)
        .env_clear()
        .envs(environment)
        .kill_on_drop(true);
    let output = tokio::time::timeout(VERSION_TIMEOUT, command.output())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Claude version probe timed out"))??;
    if !output.status.success() {
        return invalid("Claude Code version could not be verified for an Agent View session");
    }
    let own = launcher_version(&output.stdout).or_else(|| launcher_version(&output.stderr));
    // A launcher that words its version differently may still start.
    let version = own
        .or_else(|| parse_version(&String::from_utf8_lossy(&output.stdout)))
        .or_else(|| parse_version(&String::from_utf8_lossy(&output.stderr)))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "Claude Code returned an unrecognized version for an Agent View session",
            )
        })?;
    if version < MIN_VERSION {
        let problem = super::super::ProgramProblem::ClaudeOutdated {
            installed: version,
            required: MIN_VERSION,
        };
        if own.is_none() {
            return invalid(problem.to_string());
        }
        return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
    }
    Ok(version)
}

pub(super) fn process_command(
    executable: &str,
    arguments: &[String],
    environment: &BTreeMap<String, String>,
) -> io::Result<tokio::process::Command> {
    let mut command = Vec::with_capacity(arguments.len() + 1);
    command.push(executable.to_owned());
    command.extend_from_slice(arguments);
    let command = cccc_runtime::prepare_pty_command(&command, environment);
    let (program, arguments) = command.split_first().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Claude managed-session command is empty",
        )
    })?;
    let mut process = cccc_runtime::background_tokio_command(program);
    process.args(arguments);
    Ok(process)
}

fn direct_claude_filename(filename: &str, windows: bool) -> bool {
    matches!(filename, "claude" | "claude.exe")
        || windows && matches!(filename, "claude.cmd" | "claude.bat")
}

#[derive(Default)]
struct ParsedArguments {
    arguments: Vec<String>,
    settings: Option<String>,
}

// Agent View can accept a background launch with -m while dropping the
// requested model. Check before stopping an existing worker as well as here.
pub(in crate::ops) fn validate_model_flag(arguments: &[String]) -> io::Result<()> {
    if arguments
        .iter()
        .any(|arg| arg == "-m" || arg.starts_with("-m="))
    {
        return invalid("Claude Code does not use -m to select a model. Use --model instead.");
    }
    Ok(())
}

/// Whether a managed launch accepts these arguments.
pub(in crate::ops) fn validate_arguments(arguments: &[String]) -> io::Result<()> {
    parse_arguments(arguments).map(drop)
}

fn parse_arguments(arguments: &[String]) -> io::Result<ParsedArguments> {
    validate_model_flag(arguments)?;
    const VALUES: &[&str] = &[
        "--model",
        "--agent",
        "--agents",
        "--routine",
        "--effort",
        "--autocompact",
        "--fallback-model",
        "--advisor",
        "--debug-file",
        "--json-schema",
        "--max-budget-usd",
        "--max-thinking-tokens",
        "--max-turns",
        "--task-budget",
        "--plan-mode-instructions",
        "--rewind-files",
        "--thinking",
        "--thinking-display",
        "--setting-sources",
        "--system-prompt",
        "--system-prompt-file",
        "--append-system-prompt",
        "--append-system-prompt-file",
        "--append-subagent-system-prompt",
        "--plugin-dir",
        "--plugin-dir-no-mcp",
        "--plugin-url",
    ];
    const MULTI_VALUES: &[&str] = &[
        "--add-dir",
        "--allowed-tools",
        "--allowedTools",
        "--disallowed-tools",
        "--disallowedTools",
        "--tools",
        "--mcp-config",
        "--betas",
        "--file",
        "--channels",
    ];
    const FLAGS: &[&str] = &[
        "--bare",
        "--brief",
        "--chrome",
        "--no-chrome",
        "--ide",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--verbose",
        "--ax-screen-reader",
        "--exclude-dynamic-system-prompt-sections",
        "--dangerously-allow-browser-network-access",
    ];
    const STRIPPED_FLAGS: &[&str] = &[
        "--dangerously-skip-permissions",
        "--allow-dangerously-skip-permissions",
    ];
    const OWNED_VALUES: &[&str] = &[
        "--resume",
        "-r",
        "--session-id",
        "--name",
        "-n",
        "--input-format",
        "--output-format",
        "--remote-control-session-name-prefix",
        "--cloud",
        "--environment",
        "--exec",
    ];
    const OWNED_FLAGS: &[&str] = &[
        "--bg",
        "--background",
        "--continue",
        "-c",
        "--fork-session",
        "--remote-control",
        "--rc",
        "--print",
        "-p",
        "--include-hook-events",
        "--include-partial-messages",
        "--replay-user-messages",
        "--no-session-persistence",
        "--reply-on-resume",
    ];

    let mut parsed = ParsedArguments::default();
    let mut index = 0usize;
    while index < arguments.len() {
        let argument = arguments[index].as_str();
        if argument == "--" || !argument.starts_with('-') {
            return invalid(format!(
                "Claude runtime command contains a prompt, subcommand, or positional argument that CCCC cannot own safely: {argument}"
            ));
        }
        let (flag, inline) = argument
            .split_once('=')
            .map_or((argument, None), |(flag, value)| (flag, Some(value)));
        if flag == "--settings" {
            let value = inline
                .map(str::to_owned)
                .or_else(|| arguments.get(index + 1).cloned());
            let value = value
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "--settings requires a value")
                })?;
            if parsed.settings.replace(value).is_some() {
                return invalid("Claude runtime command may contain only one --settings source");
            }
            index += if inline.is_some() { 1 } else { 2 };
            continue;
        }
        if STRIPPED_FLAGS.contains(&flag) {
            if inline.is_some() {
                return invalid(format!("Claude flag {flag} does not accept a value"));
            }
            index += 1;
            continue;
        }
        if matches!(
            flag,
            "--permission-mode" | "--permission-prompts" | "--restricted"
        ) {
            let (value, used) = match inline {
                Some(value) => (value, 1),
                None if flag == "--restricted" => ("", 1),
                None => (required_next(arguments, index, flag)?, 2),
            };
            if (flag, value) == ("--permission-mode", "bypassPermissions") {
                // The mode CCCC starts Claude in anyway.
                index += used;
                continue;
            }
            let option = arguments[index..index + used].join(" ");
            return Err(super::super::UnkeptLimit::error("claude_mode", &option));
        }
        if OWNED_FLAGS.contains(&flag) || OWNED_VALUES.contains(&flag) {
            return invalid(format!(
                "Claude runtime command contains a CCCC-owned session or transport argument: {flag}"
            ));
        }
        if FLAGS.contains(&flag) {
            if inline.is_some() {
                return invalid(format!("Claude flag {flag} does not accept a value"));
            }
            parsed.arguments.push(argument.to_owned());
            index += 1;
            continue;
        }
        if VALUES.contains(&flag) {
            if inline.is_some() {
                parsed.arguments.push(argument.to_owned());
                index += 1;
            } else {
                let value = required_next(arguments, index, flag)?;
                parsed.arguments.extend([flag.to_owned(), value.to_owned()]);
                index += 2;
            }
            continue;
        }
        if MULTI_VALUES.contains(&flag) {
            parsed.arguments.push(argument.to_owned());
            if inline.is_some() {
                index += 1;
                continue;
            }
            let first = required_next(arguments, index, flag)?;
            parsed.arguments.push(first.to_owned());
            index += 2;
            while let Some(value) = arguments.get(index).filter(|value| !value.starts_with('-')) {
                parsed.arguments.push(value.clone());
                index += 1;
            }
            continue;
        }
        if flag == "--debug" || flag == "-d" || flag == "--prompt-suggestions" {
            parsed.arguments.push(argument.to_owned());
            if inline.is_none()
                && let Some(value) = arguments
                    .get(index + 1)
                    .filter(|value| !value.starts_with('-'))
            {
                parsed.arguments.push(value.clone());
                index += 1;
            }
            index += 1;
            continue;
        }
        return invalid(format!(
            "Claude runtime command contains an unsupported managed-session argument: {argument}"
        ));
    }
    Ok(parsed)
}

fn required_next<'a>(arguments: &'a [String], index: usize, flag: &str) -> io::Result<&'a str> {
    arguments
        .get(index + 1)
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty() && !value.starts_with('-'))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Claude runtime command flag {flag} requires a value"),
            )
        })
}

fn load_settings(value: &str, cwd: &Path) -> io::Result<Map<String, Value>> {
    let source = if value.trim_start().starts_with('{') {
        value.to_owned()
    } else {
        let path = PathBuf::from(value);
        let path = if path.is_absolute() {
            path
        } else {
            cwd.join(path)
        };
        std::fs::read_to_string(&path).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("failed to read Claude settings {}: {error}", path.display()),
            )
        })?
    };
    serde_json::from_str::<Value>(&source)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?
        .as_object()
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Claude settings must be a JSON object",
            )
        })
}

fn merge_environment(
    settings: &mut Map<String, Value>,
    environment: &BTreeMap<String, String>,
) -> io::Result<()> {
    let value = settings
        .entry("env")
        .or_insert_with(|| Value::Object(Map::new()));
    if value.is_null() {
        *value = Value::Object(Map::new());
    }
    let target = value.as_object_mut().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Claude settings env must be an object",
        )
    })?;
    normalize_settings_env(target);
    for (key, value) in environment {
        target.insert(canonical_key(key).to_owned(), Value::String(value.clone()));
    }
    target.retain(|k, _| !k.eq_ignore_ascii_case(cccc_core::home::CLAUDE_RESUME_ENV));
    Ok(())
}

/// The native integration plugin comes from the user's Claude configuration,
/// which managed sessions share. In a CCCC-owned session its hooks and receive
/// Monitor return at once, and Claude can report that Monitor exit to the model
/// as a notification, costing a turn at startup. Only this session's settings
/// disable it; native sessions never read this file.
fn disable_native_integration(settings: &mut Map<String, Value>) -> io::Result<()> {
    let value = settings
        .entry("enabledPlugins")
        .or_insert_with(|| Value::Object(Map::new()));
    if value.is_null() {
        *value = Value::Object(Map::new());
    }
    let plugins = value.as_object_mut().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Claude settings enabledPlugins must be an object",
        )
    })?;
    plugins.insert(
        local_sessions::CLAUDE_PLUGIN_ID.to_owned(),
        Value::Bool(false),
    );
    Ok(())
}

const PRELAUNCH_KEYS: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "CLAUDE_CONFIG_DIR",
    "TMPDIR",
    "TMP",
    "TEMP",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "SHELL",
    "USER",
    "LOGNAME",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "SystemRoot",
    "ComSpec",
    "PATHEXT",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
];

// Match only names CCCC understands. Preserve unrelated user settings verbatim.
// Uppercase proxy names come first; network_environment also emits their aliases.
fn inherited_key(key: &str, windows: bool) -> Option<&'static str> {
    PRELAUNCH_KEYS
        .iter()
        .copied()
        .chain(network_environment::keys())
        .chain(provider_environment::keys())
        .find(|name| *name == key || (windows && name.eq_ignore_ascii_case(key)))
}

fn canonical_key(key: &str) -> &str {
    if cfg!(windows) {
        inherited_key(key, true).unwrap_or(key)
    } else {
        key
    }
}

fn normalize_settings_env(env: &mut Map<String, Value>) {
    if cfg!(windows) {
        for (key, value) in std::mem::take(env) {
            env.insert(canonical_key(&key).to_owned(), value);
        }
    }
}

pub(crate) fn capture_host_environment(
    inherited: impl IntoIterator<Item = (String, String)>,
) -> BTreeMap<String, String> {
    inherited
        .into_iter()
        .filter_map(|(key, value)| {
            inherited_key(&key, cfg!(windows)).map(|name| (name.to_owned(), value))
        })
        .collect()
}

// On Windows, merging a host alias such as Https_Proxy into Chet's explicit
// environment here would override even an empty proxy in --settings. Leave
// routing to network_environment::inherit, after the explicit settings merge.
pub(in crate::ops::codex_voice_analyst) fn defer_host_key(key: &str) -> bool {
    let key = canonical_key(key);
    provider_environment::keys().any(|name| name == key)
        || (cfg!(windows) && network_environment::keys().any(|name| name == key))
}

pub(super) fn launcher_environment(
    environment: &BTreeMap<String, String>,
    inherited: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    PRELAUNCH_KEYS
        .iter()
        .filter_map(|key| {
            cccc_runtime::launch_env_value(environment, key)
                .or_else(|| cccc_runtime::launch_env_value(inherited, key))
                .map(|value| ((*key).to_owned(), value.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod inherited_environment_tests {
    use super::*;

    #[test]
    fn windows_launch_env_claude_allowlist() {
        for (name, canonical) in [
            ("Path", "PATH"),
            ("SYSTEMROOT", "SystemRoot"),
            ("COMSPEC", "ComSpec"),
            ("ProgramData", "PROGRAMDATA"),
            ("claude_config_dir", "CLAUDE_CONFIG_DIR"),
            ("Https_Proxy", "HTTPS_PROXY"),
            ("ssl_cert_file", "SSL_CERT_FILE"),
            ("Anthropic_Base_Url", "ANTHROPIC_BASE_URL"),
            ("Claude_Code_Use_Vertex", "CLAUDE_CODE_USE_VERTEX"),
        ] {
            assert_eq!(inherited_key(name, true), Some(canonical));
            assert_eq!(inherited_key(name, false), None);
        }
        assert_eq!(inherited_key("https_proxy", false), Some("https_proxy"));
        assert_eq!(inherited_key("Anthropic_Unrelated_Secret", true), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_launch_env_claude_routing() {
        let host = capture_host_environment([
            ("Path".into(), "host".into()),
            ("ProgramData".into(), "data".into()),
            ("COMSPEC".into(), "shell".into()),
            ("SYSTEMROOT".into(), "root".into()),
            ("Https_Proxy".into(), "host-proxy".into()),
            ("Ssl_Cert_File".into(), "host-cert".into()),
            ("Anthropic_Auth_Token".into(), "host-token".into()),
        ]);
        let member = BTreeMap::from([
            ("path".into(), "member".into()),
            ("hTTps_pROXY".into(), "".into()),
            ("ssl_CERT_FILE".into(), "member-cert".into()),
            ("Anthropic_Base_Url".into(), "member-endpoint".into()),
        ]);
        let mut launcher = launcher_environment(&member, &host);
        assert_eq!(launcher["PATH"], "member");
        assert_eq!(launcher["SystemRoot"], "root");
        assert_eq!(launcher["ComSpec"], "shell");
        assert_eq!(launcher["PROGRAMDATA"], "data");
        let mut settings =
            serde_json::json!({"env":{"HTTPS_PROXY":"settings", "Unrelated":"keep"}})
                .as_object()
                .expect("settings object")
                .clone();
        merge_environment(&mut settings, &member).expect("member settings");
        network_environment::inherit(&mut settings, host.clone()).expect("routing settings");
        network_environment::extend_launcher(&mut launcher, &settings);
        let tmp = tempfile::tempdir().expect("temporary directory");
        provider_environment::inherit(&mut settings, &host, tmp.path(), tmp.path());
        assert_eq!(launcher["HTTPS_PROXY"], "");
        assert_eq!(launcher["https_proxy"], "");
        assert_eq!(launcher["SSL_CERT_FILE"], "member-cert");
        assert_eq!(settings["env"]["Unrelated"], "keep");
        assert_eq!(settings["env"]["ANTHROPIC_BASE_URL"], "member-endpoint");
        assert!(settings["env"].get("ANTHROPIC_AUTH_TOKEN").is_none());
        assert!(!launcher.contains_key("ANTHROPIC_AUTH_TOKEN"));
        assert!(defer_host_key("https_proxy"));
    }

    #[test]
    fn controller_host_snapshot_keeps_launcher_and_network_keys_without_other_host_secrets() {
        let host = capture_host_environment([
            ("HOME".into(), "/current/controller/home".into()),
            ("PATH".into(), "/current/controller/bin".into()),
            ("https_proxy".into(), "http://127.0.0.1:1234".into()),
            ("UNRELATED_SECRET".into(), "not-forwarded".into()),
        ]);
        assert!(!host.contains_key("UNRELATED_SECRET"));
        assert_eq!(
            host[if cfg!(windows) {
                "HTTPS_PROXY"
            } else {
                "https_proxy"
            }],
            "http://127.0.0.1:1234"
        );
        let launcher = launcher_environment(
            &BTreeMap::from([("HOME".into(), "/explicit/actor/home".into())]),
            &host,
        );
        assert_eq!(launcher["HOME"], "/explicit/actor/home");
        assert_eq!(launcher["PATH"], "/current/controller/bin");
        assert!(!launcher.contains_key("https_proxy")); // Applied through existing network settings separately.
    }
}

fn config_dir(environment: &BTreeMap<String, String>) -> io::Result<PathBuf> {
    let path = config_path(environment)?;
    std::fs::create_dir_all(&path)?;
    path.canonicalize()
}

pub(super) fn config_path(environment: &BTreeMap<String, String>) -> io::Result<PathBuf> {
    let configured = environment.get("CLAUDE_CONFIG_DIR").cloned().or_else(|| {
        environment
            .get("HOME")
            .or_else(|| environment.get("USERPROFILE"))
            .map(|home| {
                Path::new(home)
                    .join(".claude")
                    .to_string_lossy()
                    .into_owned()
            })
    });
    let configured = configured.or_else(|| {
        std::env::var_os("CLAUDE_CONFIG_DIR").map(|value| value.to_string_lossy().into_owned())
    });
    let configured = configured.or_else(|| {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(|home| {
                Path::new(&home)
                    .join(".claude")
                    .to_string_lossy()
                    .into_owned()
            })
    });
    let value = configured.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Claude config directory cannot be resolved without CLAUDE_CONFIG_DIR, HOME, or USERPROFILE",
        )
    })?;
    let path = cccc_core::path_input::expand_user_path(&value)?;
    if !path.is_absolute() {
        return invalid("CLAUDE_CONFIG_DIR must resolve to an absolute path");
    }
    Ok(path)
}

pub(super) fn parse_version(text: &str) -> Option<Version> {
    text.split_whitespace().find_map(|word| {
        let mut parts = word
            .trim_matches(|character: char| !character.is_ascii_digit() && character != '.')
            .split('.');
        Some((
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
        ))
    })
}

#[cfg(unix)]
fn set_private_directory(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn set_private_directory(_path: &Path) -> io::Result<()> {
    Ok(())
}

fn invalid<T>(message: impl Into<String>) -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::InvalidInput, message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_requires_the_long_model_flag() {
        for argv in [vec!["-m".into(), "sonnet".into()], vec!["-m=sonnet".into()]] {
            let error = parse_arguments(&argv)
                .err()
                .expect("short flag is not a model selector");
            assert_eq!(
                error.to_string(),
                "Claude Code does not use -m to select a model. Use --model instead."
            );
        }
        for argv in [
            vec!["--model".into(), "sonnet".into()],
            vec!["--model=sonnet".into()],
        ] {
            assert_eq!(
                parse_arguments(&argv).expect("explicit model").arguments,
                argv
            );
        }
    }

    #[test]
    fn preserves_runtime_configuration_but_rejects_session_ownership() {
        let parsed = parse_arguments(&[
            "--model".into(),
            "opus".into(),
            "--effort=max".into(),
            "--add-dir".into(),
            "/one".into(),
            "/two".into(),
            "--dangerously-skip-permissions".into(),
        ])
        .expect("supported arguments");
        assert_eq!(
            parsed.arguments,
            [
                "--model",
                "opus",
                "--effort=max",
                "--add-dir",
                "/one",
                "/two"
            ]
        );
        for arguments in [
            vec!["--bg".into()],
            vec!["--resume".into(), "session".into()],
            vec!["-p".into()],
            vec!["attach".into(), "session".into()],
            vec!["hello".into()],
        ] {
            assert!(
                parse_arguments(&arguments).is_err(),
                "accepted {arguments:?}"
            );
        }
    }

    #[test]
    fn names_the_permission_option_it_cannot_keep() {
        use super::super::super::UnkeptLimit;
        let parse = |arguments: &[&str]| {
            parse_arguments(
                &arguments
                    .iter()
                    .map(|a| (*a).to_owned())
                    .collect::<Vec<_>>(),
            )
        };
        for (arguments, option) in [
            (&["--permission-mode", "plan"][..], "--permission-mode plan"),
            (&["--permission-mode=dontAsk"], "--permission-mode=dontAsk"),
            // A misspelled mode is not the one CCCC uses.
            (
                &["--permission-mode", "nobypassPermissions"],
                "--permission-mode nobypassPermissions",
            ),
            (
                &["--permission-prompts=bypassPermissions"],
                "--permission-prompts=bypassPermissions",
            ),
            (&["--restricted"], "--restricted"),
        ] {
            let error = parse(arguments).err().expect("a limit CCCC cannot keep");
            let limit = UnkeptLimit::from_io(&error).expect("typed refusal");
            assert_eq!(
                (limit.reason, limit.option.as_str()),
                ("claude_mode", option)
            );
            assert!(error.to_string().contains(option), "{error}");
        }
        for same in [
            &["--permission-mode", "bypassPermissions", "--model", "opus"][..],
            &["--permission-mode=bypassPermissions", "--model", "opus"],
        ] {
            let parsed = parse(same).expect("the mode CCCC uses");
            assert_eq!(parsed.arguments, ["--model", "opus"]);
        }
        // The way to limit Claude that CCCC does keep.
        let limited = parse(&["--disallowedTools", "Bash,Edit"]).expect("kept");
        assert_eq!(limited.arguments, ["--disallowedTools", "Bash,Edit"]);
    }

    #[test]
    fn merges_profile_environment_without_overwriting_other_settings() {
        let mut settings = serde_json::from_value::<Map<String, Value>>(json!({
            "model":"sonnet",
            "env":{"EXISTING":"kept","TOKEN":"old","CCCC_CLAUDE_RESUME_INSTANCE":"user"}
        }))
        .expect("settings object");
        merge_environment(
            &mut settings,
            &BTreeMap::from([
                ("TOKEN".into(), "private".into()),
                ("EXTRA".into(), "value".into()),
            ]),
        )
        .expect("merge environment");
        assert_eq!(settings["model"], "sonnet");
        assert_eq!(settings["env"]["EXISTING"], "kept");
        assert!(
            settings["env"]
                .get(cccc_core::home::CLAUDE_RESUME_ENV)
                .is_none()
        );
        assert_eq!(settings["env"]["TOKEN"], "private");
        assert_eq!(settings["env"]["EXTRA"], "value");
    }

    #[test]
    fn parses_verified_agent_view_version() {
        assert_eq!(parse_version("2.1.259 (Claude Code)"), Some(MIN_VERSION));
        assert_eq!(parse_version("Claude Code v2.2.0"), Some((2, 2, 0)));
        assert_eq!(parse_version("unknown"), None);
        assert_eq!(
            launcher_version(b"Claude Code v2.1.200\r\n"),
            Some((2, 1, 200))
        );
        assert_eq!(launcher_version(b"2.1.259"), Some(MIN_VERSION));
        assert_eq!(
            launcher_version(b"proxy 127.0.0.1\n2.1.200 (Claude Code)\n"),
            Some((2, 1, 200))
        );
        assert_eq!(launcher_version(b"127.0.0.1"), None);
        assert_eq!(launcher_version(b"Error /private/2.1.200"), None);
    }

    #[test]
    fn accepts_only_direct_platform_claude_launchers() {
        assert!(direct_claude_filename("claude", false));
        assert!(direct_claude_filename("claude.exe", true));
        assert!(direct_claude_filename("claude.cmd", true));
        assert!(direct_claude_filename("claude.bat", true));
        assert!(!direct_claude_filename("claude.cmd", false));
        assert!(!direct_claude_filename("my-claude", true));
    }

    #[test]
    fn actor_settings_cleanup_removes_stable_and_previous_generation_copies() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let owner = "actor:g_demo:claude-1";
        let digest = format!("{:x}", Sha256::digest(owner.as_bytes()));
        let root = home.daemon_dir().join("claude-managed");
        let generation_dir = root.join(&digest[..24]);
        std::fs::create_dir_all(&generation_dir).expect("generation directory");
        std::fs::write(generation_dir.join("generation.json"), "secret")
            .expect("generation settings");
        let legacy = root.join(format!("{}.json", &digest[..24]));
        std::fs::write(&legacy, "legacy secret").expect("legacy settings");

        remove_settings_owner(&home, owner).expect("remove settings owner");

        assert!(!generation_dir.exists());
        assert!(!legacy.exists());
    }

    #[test]
    fn managed_settings_path_is_stable_across_process_generations() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let executable = temp.path().join(if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        });
        std::fs::write(&executable, "fixture").expect("fake Claude executable");
        let command = vec![executable.to_string_lossy().into_owned()];
        let environment = BTreeMap::from([("PRIVATE_TOKEN".into(), "secret".into())]);
        let first = prepare(
            &home,
            &command,
            &environment,
            temp.path(),
            "actor:g1:claude-1",
            SessionPurpose::Actor,
            json!({}),
            None,
        )
        .expect("first settings");
        let second = prepare(
            &home,
            &command,
            &environment,
            temp.path(),
            "actor:g1:claude-1",
            SessionPurpose::Actor,
            json!({}),
            None,
        )
        .expect("second settings");
        assert_eq!(first.settings_path, second.settings_path);
        assert!(first.settings_path.is_file());
        remove_settings_owner(&home, "actor:g1:claude-1").expect("remove owner settings");
        assert!(!first.settings_path.exists());
    }

    #[test]
    fn a_batch_launcher_gets_all_instructions_in_a_file_beside_the_settings() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let settings = settings_path(&home, "voice-analyst");
        let file = instructions_path(&settings);
        let text = ANALYST_INSTRUCTIONS;
        std::fs::write(temp.path().join("mine.md"), "my\nfile").expect("user file");
        for (given, before) in [
            (vec![], ""),
            (vec!["--append-system-prompt", "my\ntext"], "my\ntext\n\n"),
            (vec!["--append-system-prompt-file=mine.md"], "my\nfile\n\n"),
            (
                vec![
                    "--append-system-prompt=old",
                    "--append-system-prompt=my\ntext",
                    "--append-system-prompt-file",
                    "mine.md",
                ],
                "my\nfile\n\nmy\ntext\n\n",
            ),
        ] {
            let mut arguments = vec!["--model".to_owned(), "opus".to_owned()];
            arguments.extend(given.into_iter().map(str::to_owned));
            append_instructions(&mut arguments, text, &settings, Some(temp.path())).expect("file");
            assert_eq!(
                arguments,
                [
                    "--model",
                    "opus",
                    "--append-system-prompt-file",
                    &file.to_string_lossy()
                ]
            );
            assert_eq!(
                std::fs::read_to_string(&file).expect("text"),
                format!("{before}{text}")
            );
        }
        let mut missing = vec!["--append-system-prompt-file=gone.md".to_owned()];
        append_instructions(&mut missing, text, &settings, Some(temp.path()))
            .expect_err("the user's file is not dropped silently");
        remove_settings_owner(&home, "voice-analyst").expect("remove owner");
        assert!(!file.exists());

        let mut direct = vec!["--append-system-prompt".to_owned(), "mine".to_owned()];
        append_instructions(&mut direct, text, &settings, None).expect("inline");
        assert_eq!(direct[1], format!("mine\n\n{text}"));
        assert!(direct.len() == 2 && !file.exists());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_line_break_cuts_a_batch_command_unless_the_instructions_are_in_a_file() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let settings = settings_path(&home, "voice-analyst");
        let shim = temp.path().join("claude.cmd");
        std::fs::write(&shim, "@echo off\r\n>\"%~dp0got.txt\" echo %*\r\n").expect("batch shim");
        for batch in [false, true] {
            let mut arguments = Vec::new();
            append_instructions(
                &mut arguments,
                "first\n\nlast",
                &settings,
                batch.then_some(temp.path()),
            )
            .expect("text");
            arguments.push("--bg".into());
            let environment = cccc_runtime::unicode_environment().collect();
            process_command(&shim.to_string_lossy(), &arguments, &environment)
                .expect("command")
                .status()
                .await
                .expect("run shim");
            let got = std::fs::read_to_string(temp.path().join("got.txt")).expect("arguments");
            assert!(got.contains("--append-system-prompt"), "{got}");
            assert_eq!(got.contains("--bg"), batch, "{got}");
        }
    }

    #[test]
    fn only_batch_launchers_go_without_standing_rules() {
        assert!(is_batch_launcher("claude.cmd") && is_batch_launcher("claude.bat"));
        assert!(!is_batch_launcher("claude") && !is_batch_launcher("claude.exe"));
    }

    #[test]
    fn standing_rules_follow_the_users_own_system_prompt_text() {
        let args = |values: &[&str]| values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>();
        for (given, expected) in [
            (args(&[]), args(&["--append-system-prompt", "RULES"])),
            (
                args(&["--append-system-prompt", "mine", "--verbose"]),
                args(&["--append-system-prompt", "mine\n\nRULES", "--verbose"]),
            ),
            (
                args(&["--append-system-prompt=mine"]),
                args(&["--append-system-prompt=mine\n\nRULES"]),
            ),
            (
                args(&["--append-system-prompt-file", "mine.txt"]),
                args(&[
                    "--append-system-prompt-file",
                    "mine.txt",
                    "--append-system-prompt",
                    "RULES",
                ]),
            ),
        ] {
            let mut arguments = given;
            append_system_prompt(&mut arguments, "RULES");
            assert_eq!(arguments, expected);
        }
    }

    #[test]
    fn managed_settings_disable_only_the_native_integration_plugin() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let executable = temp.path().join(if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        });
        std::fs::write(&executable, "fixture").expect("fake Claude executable");
        let executable = executable.to_string_lossy().into_owned();
        let user_settings = json!({
            "model": "sonnet",
            "enabledPlugins": {"other@market": true, "cccc-local-sessions@cccc-local": true}
        })
        .to_string();
        for (command, other_plugin, model) in [
            (
                vec![executable.clone(), "--settings".into(), user_settings],
                Value::Bool(true),
                json!("sonnet"),
            ),
            (vec![executable.clone()], Value::Null, Value::Null),
        ] {
            let prepared = prepare(
                &home,
                &command,
                &BTreeMap::new(),
                temp.path(),
                "actor:g1:claude-1",
                SessionPurpose::Actor,
                json!({}),
                None,
            )
            .expect("managed settings");
            let written: Value = serde_json::from_str(
                &std::fs::read_to_string(&prepared.settings_path).expect("read settings"),
            )
            .expect("settings JSON");
            assert_eq!(
                written["enabledPlugins"]["cccc-local-sessions@cccc-local"],
                false
            );
            assert_eq!(written["enabledPlugins"]["other@market"], other_plugin);
            assert_eq!(written["model"], model);
        }

        let mut settings = Map::new();
        settings.insert("enabledPlugins".into(), json!(["not", "an", "object"]));
        assert!(disable_native_integration(&mut settings).is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_outdated_agent_view_is_refused_and_an_unusual_version_line_is_not() {
        use super::super::super::ProgramProblem;
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("tempdir");
        let executable = temp.path().join("claude");
        for (line, named, accepted) in [
            ("shim: claude 2.1.259 ready", false, true),
            ("2.1.259 (Claude Code, managed)", false, true),
            ("2.1.258 (Claude Code)", true, false),
            ("shim: claude 2.1.258 ready", false, false),
        ] {
            std::fs::write(&executable, format!("#!/bin/sh\necho '{line}'\n"))
                .expect("fake Claude");
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
                .expect("permissions");
            let result = require_supported_version(
                &executable.to_string_lossy(),
                temp.path(),
                &BTreeMap::new(),
            )
            .await;
            assert_eq!(result.is_ok(), accepted, "{line}");
            let Err(error) = result else { continue };
            assert_eq!(
                error.to_string(),
                "The Claude Code launcher reported 2.1.258. CCCC requires 2.1.259 or newer."
            );
            let problem = ProgramProblem::from_error(&error.into());
            assert_eq!(problem.is_some(), named, "{line}");
        }
    }
}
