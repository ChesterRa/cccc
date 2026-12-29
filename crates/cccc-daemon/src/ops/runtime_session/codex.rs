//! The Codex app-server thread a managed member resumes, and what its launch
//! must apply to that thread before anything is delivered.

use super::decision::{self, Applies, Change, Conflict, Parts};
use super::{
    CODEX_MANAGED_TRANSPORT, MANAGED_RECORD_VERSION, app_thread_command_fingerprint,
    codex_identity_fingerprint, model_from_command, paths, resume_enabled, resume_failure, string,
    workspace_path,
};
use cccc_contracts::{ActorRuntime, utc_now};
use cccc_core::HomeLayout;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

const RUNTIME: ActorRuntime = ActorRuntime::Codex;
/// A resumed thread takes the requested model and reasoning effort, and
/// `thread/resume` reports both back.
const APPLIES: Applies = Applies {
    model: true,
    effort: true,
};
const EFFORT_KEY: &str = "model_reasoning_effort";
/// `-c` keys that choose the provider or its endpoint, directly or through a
/// profile (Codex 0.178.0 configuration schema).
const ADDRESS_KEYS: [&str; 5] = [
    "model_provider",
    "oss_provider",
    "openai_base_url",
    "chatgpt_base_url",
    "profile",
];
const ADDRESS_TABLES: [&str; 2] = ["model_providers", "profiles"];
/// Older receipts included this shell variable in the address. Codex uses
/// the openai_base_url setting. Explicit member variables still count as settings.
const LEGACY_BASE_URL: &str = "OPENAI_BASE_URL";
/// The variables compared as the thread store and credentials.
const STORAGE_ENVIRONMENT: [&str; 3] = ["CODEX_HOME", "HOME", "USERPROFILE"];

static NO_ENVIRONMENT: BTreeMap<String, String> = BTreeMap::new();

/// A Codex member launch, in the terms its record compares.
pub struct CodexLaunch<'a> {
    cwd: &'a Path,
    /// The app-server command, which records saved before the parts were
    /// kept compare as a whole.
    server: &'a [String],
    /// The member's own arguments. Neither the program path nor what CCCC
    /// adds is compared: updating Codex or CCCC keeps the conversation.
    arguments: &'a [String],
    /// The environment Codex receives.
    environment: &'a BTreeMap<String, String>,
    /// What the member's own configuration sets, before the controller's
    /// host environment is added.
    member_environment: &'a BTreeMap<String, String>,
}

impl<'a> CodexLaunch<'a> {
    pub fn new(
        cwd: &'a Path,
        server: &'a [String],
        arguments: &'a [String],
        environment: &'a BTreeMap<String, String>,
    ) -> Self {
        Self {
            cwd,
            server,
            arguments,
            environment,
            member_environment: &NO_ENVIRONMENT,
        }
    }

    pub fn with_member_environment(mut self, member: &'a BTreeMap<String, String>) -> Self {
        self.member_environment = member;
        self
    }

    // Keep the wire shape of a launch with no host override. Only reconstruct
    // the old grouping when checking a receipt that included a value.
    fn parts(&self, legacy_url: Option<&str>) -> Parts {
        let split = Split::of(self.arguments);
        let mut member = self.member_environment.clone();
        if legacy_url.is_some() {
            member.remove(LEGACY_BASE_URL);
        }
        member.retain(|key, _| {
            key != "PATH"
                && !key.starts_with("CCCC_")
                && !STORAGE_ENVIRONMENT.contains(&key.as_str())
        });
        Parts {
            model: split.model,
            effort: split.effort,
            workspace: workspace_path(self.cwd),
            storage: codex_identity_fingerprint(self.server, self.environment),
            address: decision::digest(&(split.address, [(LEGACY_BASE_URL, legacy_url)])),
            settings: decision::digest(&(split.settings, member)),
        }
    }
}

/// A Codex command's arguments by what they decide.
#[derive(Default)]
struct Split {
    model: String,
    effort: String,
    address: Vec<String>,
    settings: Vec<String>,
}

impl Split {
    fn of(arguments: &[String]) -> Self {
        let mut split = Self::default();
        let mut models = Vec::new();
        let mut efforts = Vec::new();
        let mut index = 0;
        while index < arguments.len() {
            let argument = arguments[index].as_str();
            index += 1;
            let (flag, inline) = match argument.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
                _ => (argument, None),
            };
            let takes_value = matches!(
                flag,
                "-c" | "--config"
                    | "-m"
                    | "--model"
                    | "-p"
                    | "--profile"
                    | "--local-provider"
                    | "--enable"
                    | "--disable"
            );
            let value = match (takes_value, inline) {
                (false, _) => None,
                (true, Some(value)) => Some(value),
                (true, None) => {
                    index += 1;
                    arguments.get(index - 1).map(String::as_str)
                }
            };
            match (flag, value) {
                ("-m" | "--model", Some(value)) => models.push(value.to_owned()),
                ("-c" | "--config", Some(value)) => {
                    let (key, setting) = value.split_once('=').unwrap_or((value, ""));
                    let key = key.trim();
                    let entry = format!("-c {key}={}", setting.trim());
                    if key == EFFORT_KEY {
                        efforts.push(unquote(setting));
                    } else if ADDRESS_KEYS.contains(&key)
                        || ADDRESS_TABLES.iter().any(|table| {
                            key == *table
                                || key
                                    .strip_prefix(table)
                                    .is_some_and(|rest| rest.starts_with('.'))
                        })
                    {
                        split.address.push(entry);
                    } else {
                        split.settings.push(entry);
                    }
                }
                ("-p" | "--profile", Some(value)) => {
                    split.address.push(format!("--profile {value}"));
                }
                ("--local-provider", Some(value)) => {
                    split.address.push(format!("--local-provider {value}"));
                }
                ("--oss", None) => split.address.push("--oss".into()),
                (flag, Some(value)) => split.settings.push(format!("{flag} {value}")),
                (flag, None) => split.settings.push(flag.to_owned()),
            }
        }
        split.model = models.first().cloned().unwrap_or_default();
        split.effort = efforts.last().cloned().unwrap_or_default();
        // Repeated values leave the effective one to Codex; any change of
        // them cannot be confirmed as a model or effort change.
        if models.len() > 1 {
            split.settings.push(format!("--model {}", models.join(" ")));
        }
        if efforts.len() > 1 {
            split
                .settings
                .push(format!("{EFFORT_KEY} {}", efforts.join(" ")));
        }
        split
    }
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner.to_owned();
        }
    }
    value.to_owned()
}

/// The reasoning effort a Codex command sets with `-c model_reasoning_effort`,
/// unquoted; empty when it sets none. The last setting wins, as in Codex.
pub(crate) fn reasoning_effort(arguments: &[String]) -> String {
    Split::of(arguments).effort
}

fn is_thread_record(document: &Map<String, Value>) -> bool {
    document.get("v").and_then(Value::as_u64) == Some(MANAGED_RECORD_VERSION)
        && string(document, "kind") == "runtime_session"
        && string(document, "transport") == CODEX_MANAGED_TRANSPORT
        && string(document, "runtime") == RUNTIME.wire_name()
        && string(document, "provider_session_id").is_empty()
}

/// The saved thread a launch may resume: the record's own kind, with a thread
/// that is usable or waits for an explicit retry.
fn resumable_thread(document: &Map<String, Value>) -> Option<String> {
    if !is_thread_record(document) {
        return None;
    }
    let thread_id = string(document, "provider_thread_id");
    let status = string(document, "status");
    let eligible = status == "resume_failed"
        || (status == "usable" && document.get("resume_eligible") == Some(&json!(true)));
    (!thread_id.is_empty() && eligible).then_some(thread_id)
}

/// What a precheck can tell before the launch: the whole decision for a
/// record with parts, or for an older record when the precheck has the
/// app-server command the launch runs. Otherwise only the workspace and
/// storage an older record kept apart: its command fingerprint covers the
/// program path, which then only the launch knows.
pub(super) fn precheck(document: &Map<String, Value>, launch: &CodexLaunch) -> Option<Conflict> {
    resumable_thread(document)?;
    if document.contains_key(Parts::KEY) || !launch.server.is_empty() {
        return decide(document, launch).err();
    }
    let current = launch.parts(None);
    if string(document, "workspace_path") != current.workspace {
        return Some(Conflict::Workspace);
    }
    (string(document, "identity_fingerprint") != current.storage).then_some(Conflict::Storage)
}

/// What resuming the saved thread needs: nothing, a change to apply and
/// confirm, or a refusal before anything is sent.
fn decide(document: &Map<String, Value>, launch: &CodexLaunch) -> Result<Option<Change>, Conflict> {
    let current = launch.parts(None);
    let matches_command = |saved_model: &str| {
        decision::legacy_matches(
            RUNTIME,
            launch.server,
            (saved_model, &current.model),
            &string(document, "command_fingerprint"),
            |command| Some(app_thread_command_fingerprint(command)),
        )
    };
    if let Some(saved) = Parts::from_receipt(document) {
        let result = decision::compare(&saved, &current, APPLIES);
        if result != Err(Conflict::Address) {
            return result;
        }
        // An unchanged old value still proves the address, even if the
        // executable moved. Reproduce both digests from the same launch.
        let member = launch.member_environment.get(LEGACY_BASE_URL);
        let effective = member
            .or_else(|| launch.environment.get(LEGACY_BASE_URL))
            .cloned()
            .or_else(|| {
                std::env::var_os(LEGACY_BASE_URL).map(|v| v.to_string_lossy().into_owned())
            });
        if let Some(url) = effective {
            let old = launch.parts(Some(&url));
            if old.address == saved.address {
                return decision::compare(&saved, &old, APPLIES);
            }
        }
        // The old value and its source cannot be recovered. With no member
        // override, the whole command (with any model change undone) can
        // independently prove all provider flags. Compare all remaining parts.
        if member.is_none()
            && !launch.server.is_empty()
            && saved.address.len() == 64
            && saved
                .address
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && matches_command(&saved.model)
        {
            let old = Parts {
                address: saved.address.clone(),
                ..current
            };
            return decision::compare(&saved, &old, APPLIES);
        }
        return result;
    }
    // Damaged parts never fall back to the wider legacy comparison.
    if document.contains_key(Parts::KEY) {
        return Err(Conflict::Settings);
    }
    // Saved before the parts were kept. Its identity covers only the three
    // storage variables, and its command fingerprint the whole command.
    if string(document, "workspace_path") != current.workspace {
        return Err(Conflict::Workspace);
    }
    if string(document, "identity_fingerprint") != current.storage {
        return Err(Conflict::Storage);
    }
    let saved_model = string(document, "model");
    let matches = matches_command(&saved_model);
    decision::compare_legacy(&saved_model, &current.model, matches, APPLIES)
}

/// The saved thread this launch resumes, with any change it must apply and
/// confirm, or `None` to start a new thread. A changed setting the launch
/// cannot apply refuses it with a [`Conflict`] before anything is sent.
pub fn prepare_codex_app_thread(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    launch: &CodexLaunch<'_>,
) -> io::Result<Option<resume_failure::ResumeAttempt>> {
    if !resume_enabled() {
        return Ok(None);
    }
    let Some(mut document) = paths::read(home, group_id, actor_id, RUNTIME)? else {
        return Ok(None);
    };
    let Some(thread_id) = resumable_thread(&document) else {
        return Ok(None);
    };
    let change = decide(&document, launch).map_err(Conflict::into_io)?;
    let Some(mut attempt) = resume_failure::begin(&mut document, thread_id)? else {
        return Ok(None);
    };
    attempt.change = change;
    paths::write(home, group_id, actor_id, RUNTIME, &document)?;
    Ok(Some(attempt))
}

/// Settings read back from a resumed thread, to confirm `change` with.
pub(crate) fn confirm(change: &Change, requested: &str, resumed: &Value) -> io::Result<()> {
    change.confirm(
        requested,
        resumed["thread"]["id"].as_str().unwrap_or_default(),
        resumed["model"].as_str().unwrap_or_default(),
        resumed["reasoningEffort"].as_str(),
    )
}

pub struct CodexAppThread<'a> {
    pub id: &'a str,
    pub resumed: bool,
}

pub fn record_codex_app_thread(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    launch: &CodexLaunch<'_>,
    thread: CodexAppThread<'_>,
) -> io::Result<()> {
    let thread_id = thread.id;
    if !resume_enabled() {
        return Ok(());
    }
    if thread_id.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty Codex app-server thread id",
        ));
    }
    let now = utc_now();
    // The fields before `parts` keep the format 0.4.76 reads.
    let mut document = Map::from_iter([
        ("v".into(), json!(MANAGED_RECORD_VERSION)),
        ("kind".into(), json!("runtime_session")),
        ("transport".into(), json!(CODEX_MANAGED_TRANSPORT)),
        ("group_id".into(), json!(group_id)),
        ("actor_id".into(), json!(actor_id)),
        ("runtime".into(), json!(RUNTIME.wire_name())),
        ("workspace_path".into(), json!(workspace_path(launch.cwd))),
        (
            "command_fingerprint".into(),
            json!(app_thread_command_fingerprint(launch.server)),
        ),
        ("model".into(), json!(model_from_command(launch.server))),
        (
            "identity_fingerprint".into(),
            json!(codex_identity_fingerprint(
                launch.server,
                launch.environment
            )),
        ),
        ("provider_session_id".into(), json!("")),
        ("provider_thread_id".into(), json!(thread_id.trim())),
        ("resume_command_hint".into(), json!("")),
        (
            "captured_from".into(),
            json!(if thread.resumed {
                "app_server_thread_resume"
            } else {
                "app_server_thread_start"
            }),
        ),
        ("status".into(), json!("usable")),
        ("resume_eligible".into(), json!(true)),
        ("last_seen_at".into(), json!(now)),
        ("last_resume_attempt_at".into(), json!("")),
        ("last_resume_error".into(), json!("")),
        ("failure_count".into(), json!(0)),
        ("updated_at".into(), json!(utc_now())),
    ]);
    launch.parts(None).insert_into(&mut document);
    paths::write_recorded(home, group_id, actor_id, RUNTIME, document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::GroupStore;
    use std::path::PathBuf;

    fn fixture() -> (tempfile::TempDir, HomeLayout, String, PathBuf) {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let group = GroupStore::new(home.clone())
            .expect("store")
            .create("runtime session", "")
            .expect("group");
        let cwd = temp.path().join("repo");
        std::fs::create_dir(&cwd).expect("cwd");
        (temp, home, group.group_id, cwd)
    }

    /// A member command as the launcher prepares it.
    struct Command {
        server: Vec<String>,
        arguments: Vec<String>,
    }

    impl Command {
        fn new(arguments: &[&str]) -> Self {
            let arguments: Vec<String> = arguments.iter().map(|item| (*item).to_owned()).collect();
            let mut server = vec![
                "/opt/a/codex".to_owned(),
                "-c".into(),
                "check_for_update_on_startup=false".into(),
            ];
            server.extend(arguments.iter().cloned());
            server.extend(["app-server", "--listen", "ws://127.0.0.1:0"].map(str::to_owned));
            Self { server, arguments }
        }

        fn launch<'a>(
            &'a self,
            cwd: &'a Path,
            environment: &'a BTreeMap<String, String>,
        ) -> CodexLaunch<'a> {
            CodexLaunch::new(cwd, &self.server, &self.arguments, environment)
        }
    }

    fn storage(home: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("CODEX_HOME".into(), home.into())])
    }

    fn record(home: &HomeLayout, group: &str, cwd: &Path, command: &Command) {
        record_codex_app_thread(
            home,
            group,
            "peer1",
            &command.launch(cwd, &storage("/tmp/codex-a")),
            CodexAppThread {
                id: "thread-1",
                resumed: false,
            },
        )
        .expect("record app thread");
    }

    fn prepare(
        home: &HomeLayout,
        group: &str,
        launch: &CodexLaunch<'_>,
    ) -> io::Result<Option<resume_failure::ResumeAttempt>> {
        prepare_codex_app_thread(home, group, "peer1", launch)
    }

    fn refusal(result: io::Result<Option<resume_failure::ResumeAttempt>>) -> Conflict {
        decision::refused(&result.err().expect("refused")).expect("a resume conflict")
    }

    #[test]
    fn records_managed_codex_app_thread_metadata() {
        let (_temp, home, group_id, cwd) = fixture();
        let command = Command::new(&["-m", "gpt-a"]);
        record(&home, &group_id, &cwd, &command);
        let stored = paths::read(&home, &group_id, "peer1", RUNTIME)
            .expect("read")
            .expect("stored metadata");
        assert_eq!(stored["v"], MANAGED_RECORD_VERSION);
        assert_eq!(stored["transport"], CODEX_MANAGED_TRANSPORT);
        assert_eq!(stored["provider_session_id"], "");
        assert_eq!(stored["provider_thread_id"], "thread-1");
        assert_eq!(stored["captured_from"], "app_server_thread_start");
        assert_eq!(stored["status"], "usable");
        assert_eq!(stored["resume_eligible"], true);
        assert_eq!(stored["model"], "gpt-a");
        assert_eq!(
            stored["command_fingerprint"],
            json!(app_thread_command_fingerprint(&command.server))
        );
        let parts = Parts::from_receipt(&stored).expect("parts");
        assert_eq!(parts.model, "gpt-a");
        assert_eq!(parts.workspace, workspace_path(&cwd));
    }

    #[test]
    fn updating_codex_or_cccc_keeps_the_conversation() {
        let (_temp, home, group_id, cwd) = fixture();
        record(&home, &group_id, &cwd, &Command::new(&["-c", "a=1"]));
        // Another program path and another argument CCCC adds.
        let mut updated = Command::new(&["-c", "a=1"]);
        updated.server[0] = "/opt/b/codex".into();
        updated.server.insert(1, "--strict-config".into());
        let environment = storage("/tmp/codex-a");
        let attempt = prepare(&home, &group_id, &updated.launch(&cwd, &environment))
            .expect("prepare")
            .expect("resume");
        assert_eq!(attempt.session_id, "thread-1");
        assert_eq!(attempt.change, None);
        let stored = paths::read(&home, &group_id, "peer1", RUNTIME)
            .expect("read")
            .expect("record");
        assert!(
            stored["last_resume_attempt_at"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
        );
    }

    #[test]
    fn host_variables_outside_the_member_configuration_do_not_matter() {
        let (_temp, home, group_id, cwd) = fixture();
        let command = Command::new(&[]);
        record(&home, &group_id, &cwd, &command);
        let mut environment = storage("/tmp/codex-a");
        environment.insert("VSCODE_GIT_IPC_HANDLE".into(), "/run/other.sock".into());
        environment.insert("OPENAI_BASE_URL".into(), "https://other.example".into());
        let member = BTreeMap::from([
            ("PATH".into(), "/elsewhere".into()),
            ("CCCC_CLI".into(), "/new/cccc".into()),
        ]);
        let launch = command
            .launch(&cwd, &environment)
            .with_member_environment(&member);
        assert!(
            prepare(&home, &group_id, &launch)
                .expect("prepare")
                .is_some()
        );
    }

    #[test]
    fn a_member_base_url_is_still_an_explicit_setting() {
        let (_temp, home, group_id, cwd) = fixture();
        let command = Command::new(&[]);
        let mut env = storage("/tmp/codex-a");
        let member = BTreeMap::from([("OPENAI_BASE_URL".into(), "https://first.example".into())]);
        env.extend(member.clone());
        let launch = command.launch(&cwd, &env).with_member_environment(&member);
        record_codex_app_thread(
            &home,
            &group_id,
            "peer1",
            &launch,
            CodexAppThread {
                id: "thread-1",
                resumed: false,
            },
        )
        .expect("record");
        let saved = paths::read(&home, &group_id, "peer1", RUNTIME)
            .expect("read")
            .expect("receipt");
        assert!(
            !serde_json::to_string(&saved)
                .expect("JSON")
                .contains("first.example")
        );
        assert_eq!(precheck(&saved, &launch), None);
        // Deleting a member setting even when the host would supply the same value.
        assert_eq!(
            precheck(&saved, &command.launch(&cwd, &env)),
            Some(Conflict::Settings)
        );
        let changed = BTreeMap::from([("OPENAI_BASE_URL".into(), "https://second.example".into())]);
        env.extend(changed.clone());
        let launch = command.launch(&cwd, &env).with_member_environment(&changed);
        assert_eq!(
            refusal(prepare(&home, &group_id, &launch)),
            Conflict::Settings
        );
    }

    #[test]
    fn an_old_mixed_address_requires_proof_of_the_provider() {
        let (_temp, home, group_id, cwd) = fixture();
        let command = Command::new(&["-c", "openai_base_url=\"https://service.example\""]);
        record(&home, &group_id, &cwd, &command);
        let mut saved = paths::read(&home, &group_id, "peer1", RUNTIME)
            .expect("read")
            .expect("receipt");
        // Previous format with the host (or member) variable present.
        let old_url = "https://other-tool.example";
        saved["parts"]["address"] = json!(decision::digest(&(
            ["-c openai_base_url=\"https://service.example\""],
            [("OPENAI_BASE_URL", Some(old_url))],
        )));
        paths::write(&home, &group_id, "peer1", RUNTIME, &saved).expect("previous receipt");
        let mut env = storage("/tmp/codex-a");
        env.insert("OPENAI_BASE_URL".into(), old_url.into());
        let unchanged = BTreeMap::from([("OPENAI_BASE_URL".into(), old_url.into())]);
        let mut relocated = Command::new(&["-c", "openai_base_url=\"https://service.example\""]);
        relocated.server[0] = "/new/codex".into();
        let moved = relocated.launch(&cwd, &env);
        assert_eq!(precheck(&saved, &moved), None);
        assert_eq!(
            precheck(&saved, &moved.with_member_environment(&unchanged)),
            None
        );
        let new_url = "https://another-tool.example";
        env.insert("OPENAI_BASE_URL".into(), new_url.into());
        let launch = command.launch(&cwd, &env);
        assert_eq!(precheck(&saved, &launch), None);
        assert_eq!(
            precheck(&saved, &relocated.launch(&cwd, &env)),
            Some(Conflict::Address)
        );
        let model = Command::new(&[
            "-c",
            "openai_base_url=\"https://service.example\"",
            "-m",
            "gpt-b",
        ]);
        let change = decide(&saved, &model.launch(&cwd, &env))
            .expect("known model change")
            .expect("verify it on resume");
        assert_eq!(change.target_model, "gpt-b");
        let unresolved = CodexLaunch::new(&cwd, &[], &command.arguments, &env);
        assert_eq!(precheck(&saved, &unresolved), Some(Conflict::Address));
        let explicit = BTreeMap::from([("OPENAI_BASE_URL".into(), new_url.into())]);
        assert_eq!(
            precheck(
                &saved,
                &command
                    .launch(&cwd, &env)
                    .with_member_environment(&explicit)
            ),
            Some(Conflict::Address)
        );
        let other = BTreeMap::from([("OTHER".into(), "value".into())]);
        assert_eq!(
            precheck(
                &saved,
                &command.launch(&cwd, &env).with_member_environment(&other)
            ),
            Some(Conflict::Settings)
        );
        for arg in [
            "openai_base_url=\"https://elsewhere.example\"",
            "model_provider=\"elsewhere\"",
        ] {
            let changed = Command::new(&["-c", arg]);
            let attempt = changed.launch(&cwd, &env);
            assert_eq!(precheck(&saved, &attempt), Some(Conflict::Address));
            assert_eq!(
                refusal(prepare(&home, &group_id, &attempt)),
                Conflict::Address
            );
        }
        let mut damaged = saved.clone();
        damaged["parts"]["address"] = json!("not a digest");
        assert_eq!(precheck(&damaged, &launch), Some(Conflict::Address));
        let mut no_command = saved.clone();
        no_command.remove("command_fingerprint");
        assert_eq!(precheck(&no_command, &launch), Some(Conflict::Address));
        assert_eq!(
            prepare(&home, &group_id, &launch)
                .expect("prepare")
                .expect("resume")
                .session_id,
            "thread-1"
        );
        env.remove("OPENAI_BASE_URL");
        let deleted = command.launch(&cwd, &env);
        assert_eq!(precheck(&saved, &deleted), None);
        assert_eq!(
            prepare(&home, &group_id, &deleted)
                .expect("prepare")
                .expect("resume")
                .session_id,
            "thread-1"
        );
    }

    #[test]
    fn a_model_or_effort_change_resumes_with_a_change_to_confirm() {
        let (_temp, home, group_id, cwd) = fixture();
        record(
            &home,
            &group_id,
            &cwd,
            &Command::new(&["-m", "gpt-a", "-c", "model_reasoning_effort=\"low\""]),
        );
        let command = Command::new(&["-m", "gpt-b", "--config=model_reasoning_effort='high'"]);
        let environment = storage("/tmp/codex-a");
        let attempt = prepare(&home, &group_id, &command.launch(&cwd, &environment))
            .expect("prepare")
            .expect("resume");
        let change = attempt.change.expect("a change");
        assert_eq!(
            (
                change.original_model.as_str(),
                change.target_model.as_str(),
                change.original_effort.as_str(),
                change.target_effort.as_str()
            ),
            ("gpt-a", "gpt-b", "low", "high")
        );
        let resumed =
            json!({"thread": {"id": "thread-1"}, "model": "gpt-b", "reasoningEffort": "high"});
        assert!(confirm(&change, "thread-1", &resumed).is_ok());
        let stale =
            json!({"thread": {"id": "thread-1"}, "model": "gpt-b", "reasoningEffort": "low"});
        assert_eq!(
            confirm(&change, "thread-1", &stale)
                .expect_err("effort not applied")
                .to_string(),
            decision::UNCONFIRMED
        );
        let other =
            json!({"thread": {"id": "thread-2"}, "model": "gpt-b", "reasoningEffort": "high"});
        assert!(confirm(&change, "thread-1", &other).is_err());
    }

    #[test]
    fn other_changes_refuse_with_the_most_specific_reason() {
        let (_temp, home, group_id, cwd) = fixture();
        let command = Command::new(&["-m", "gpt-a", "-c", "a=1"]);
        record(&home, &group_id, &cwd, &command);
        let environment = storage("/tmp/codex-a");
        let other = cwd.parent().expect("parent").to_path_buf();
        assert_eq!(
            refusal(prepare(
                &home,
                &group_id,
                &command.launch(&other, &environment)
            )),
            Conflict::Workspace
        );
        let moved = storage("/tmp/codex-b");
        assert_eq!(
            refusal(prepare(&home, &group_id, &command.launch(&cwd, &moved))),
            Conflict::Storage
        );
        for arguments in [
            ["-c", "model_provider=\"other\""],
            ["-c", "model_providers.x.base_url=\"u\""],
            ["--profile", "p"],
            ["--local-provider", "ollama"],
        ] {
            let mut changed = vec!["-m", "gpt-a", "-c", "a=1"];
            changed.extend(arguments);
            let changed = Command::new(&changed);
            assert_eq!(
                refusal(prepare(
                    &home,
                    &group_id,
                    &changed.launch(&cwd, &environment)
                )),
                Conflict::Address,
                "{arguments:?}"
            );
        }
        let oss = Command::new(&["-m", "gpt-a", "-c", "a=1", "--oss"]);
        assert_eq!(
            refusal(prepare(&home, &group_id, &oss.launch(&cwd, &environment))),
            Conflict::Address
        );
        let changed = Command::new(&["-m", "gpt-a", "-c", "a=2"]);
        assert_eq!(
            refusal(prepare(
                &home,
                &group_id,
                &changed.launch(&cwd, &environment)
            )),
            Conflict::Settings
        );
        let member = BTreeMap::from([("RUST_LOG".into(), "debug".into())]);
        assert_eq!(
            refusal(prepare(
                &home,
                &group_id,
                &command
                    .launch(&cwd, &environment)
                    .with_member_environment(&member)
            )),
            Conflict::Settings
        );
        let implicit = Command::new(&["-c", "a=1"]);
        assert_eq!(
            refusal(prepare(
                &home,
                &group_id,
                &implicit.launch(&cwd, &environment)
            )),
            Conflict::Settings
        );
        // The record is untouched and still resumes once the change is undone.
        assert!(
            prepare(&home, &group_id, &command.launch(&cwd, &environment))
                .expect("prepare")
                .is_some()
        );
    }

    #[test]
    fn a_record_saved_before_parts_resumes_only_what_it_can_prove() {
        let (_temp, home, group_id, cwd) = fixture();
        let command = Command::new(&["-m", "gpt-a", "-c", "a=1"]);
        record(&home, &group_id, &cwd, &command);
        let mut legacy = paths::read(&home, &group_id, "peer1", RUNTIME)
            .expect("read")
            .expect("record");
        legacy.remove(Parts::KEY);
        paths::write(&home, &group_id, "peer1", RUNTIME, &legacy).expect("legacy record");
        let environment = storage("/tmp/codex-a");
        let unchanged = prepare(&home, &group_id, &command.launch(&cwd, &environment))
            .expect("prepare")
            .expect("resume");
        assert_eq!(unchanged.change, None);
        let model = Command::new(&["-m", "gpt-b", "-c", "a=1"]);
        let changed = prepare(&home, &group_id, &model.launch(&cwd, &environment))
            .expect("prepare")
            .expect("resume");
        assert_eq!(
            changed.change.map(|change| change.target_model),
            Some("gpt-b".to_owned())
        );
        let other = Command::new(&["-m", "gpt-b", "-c", "a=2"]);
        assert_eq!(
            refusal(prepare(&home, &group_id, &other.launch(&cwd, &environment))),
            Conflict::Settings
        );
        assert_eq!(
            refusal(prepare(
                &home,
                &group_id,
                &command.launch(&cwd, &storage("/tmp/codex-b"))
            )),
            Conflict::Storage
        );
        // Given the app-server command the launch runs, a precheck decides as
        // the launch does: a reasoning change refuses before a running member
        // stops. Without it, only the workspace and storage are known.
        let effort = Command::new(&[
            "-m",
            "gpt-a",
            "-c",
            "a=1",
            "-c",
            "model_reasoning_effort=\"high\"",
        ]);
        assert_eq!(precheck(&legacy, &command.launch(&cwd, &environment)), None);
        assert_eq!(precheck(&legacy, &model.launch(&cwd, &environment)), None);
        assert_eq!(
            precheck(&legacy, &effort.launch(&cwd, &environment)),
            Some(Conflict::Settings)
        );
        let unresolved = CodexLaunch::new(&cwd, &[], &effort.arguments, &environment);
        assert_eq!(precheck(&legacy, &unresolved), None);
        let elsewhere = storage("/tmp/codex-b");
        assert_eq!(
            precheck(
                &legacy,
                &CodexLaunch::new(&cwd, &[], &command.arguments, &elsewhere)
            ),
            Some(Conflict::Storage)
        );
        // Damaged parts refuse instead of falling back to the legacy rule.
        let mut damaged = legacy.clone();
        damaged.insert(Parts::KEY.into(), json!({"model": 1}));
        paths::write(&home, &group_id, "peer1", RUNTIME, &damaged).expect("damaged record");
        assert_eq!(
            refusal(prepare(
                &home,
                &group_id,
                &command.launch(&cwd, &environment)
            )),
            Conflict::Settings
        );
        // A record of another version is not resumed.
        legacy.insert("v".into(), json!(1));
        paths::write(&home, &group_id, "peer1", RUNTIME, &legacy).expect("old record");
        assert!(
            prepare(&home, &group_id, &command.launch(&cwd, &environment))
                .expect("prepare")
                .is_none()
        );
    }

    #[test]
    fn effort_is_read_unquoted_and_the_last_setting_wins() {
        let arguments = |items: &[&str]| {
            items
                .iter()
                .map(|item| (*item).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(reasoning_effort(&arguments(&[])), "");
        assert_eq!(
            reasoning_effort(&arguments(&["-c", "model_reasoning_effort=\"high\""])),
            "high"
        );
        assert_eq!(
            reasoning_effort(&arguments(&[
                "--config",
                "model_reasoning_effort = 'low'",
                "--config=model_reasoning_effort=minimal"
            ])),
            "minimal"
        );
    }
}
