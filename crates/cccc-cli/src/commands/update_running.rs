//! `cccc update` while CCCC runs: the running Web host carries the update out, as it does for the
//! button in the Web. It keeps the agents unless told to stop them, brings the Web back and can go back to the
//! previous version. This command only asks for that update and reports the result recorded for it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use cccc_client::DaemonClient;
use cccc_core::HomeLayout;
use cccc_web::{UpdateAgents, UpdateMode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use crate::args::UpdateArgs;
use crate::daemon_takeover::{LockState, probe_lock};
use crate::web_instance;

/// The host downloads and checks the release before it answers a start.
const START_TIMEOUT: Duration = Duration::from_secs(16 * 60);
/// From the handoff until the host that came back has recorded the result.
const RESULT_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const STATUS_TIMEOUT: Duration = Duration::from_secs(10);
const UNKNOWN: &str =
    "CCCC did not confirm whether the update goes on. Open CCCC to check before you try again.";
const BY_HAND: &str = "The update did not start. To stop the running agents and update anyway, run `cccc update --stop-agents`.";

#[derive(Deserialize)]
struct Status {
    status: Recorded,
    #[serde(default)]
    install_dir: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Recorded {
    last: Option<Last>,
}

#[derive(Deserialize)]
struct Last {
    transaction: String,
    to_version: String,
    result: String,
    reason: Option<String>,
    agents: UpdateAgents,
}

/// The running CCCC this command can hand the update to.
enum Host {
    /// No Web runs with this home.
    None,
    /// One runs, but it cannot take the update over; why.
    Unusable(String),
    /// The one that runs is another installation; how to go on.
    Other(String),
    Ready(Web),
}

/// Returns whether the running CCCC took the update over. `false` leaves it to the installer, which
/// stops a running daemon and its agents: only when that was asked for, or nothing would stop.
pub(super) async fn update(
    home: &HomeLayout,
    install_dir: &Path,
    version: &str,
    args: &UpdateArgs,
) -> Result<bool> {
    let web = match find(home, install_dir).await? {
        Host::Ready(web) => web,
        Host::Other(advice) => bail!("{advice}"),
        _ if args.stop_agents => return Ok(false),
        Host::Unusable(reason) => bail!("{reason} {BY_HAND}"),
        Host::None if !agents_may_run(home).await? => return Ok(false),
        Host::None => bail!(
            "agents or Group terminals are running or may be, and an update can keep them only while CCCC runs with its Web, as `cccc` starts it. {BY_HAND}"
        ),
    };
    let mode = if args.stop_agents {
        UpdateMode::Restart
    } else {
        println!(
            "CCCC will try to keep running agents and Group terminals. To stop them instead, use `cccc update --stop-agents`."
        );
        UpdateMode::Keep
    };
    println!("Preparing CCCC {version}. The running CCCC restarts once it is ready.");
    let transaction = match web.start(version, mode).await? {
        Ok(transaction) => transaction,
        Err(reason) if args.stop_agents => bail!(
            "{reason}. The update did not start. To update without the running CCCC, run `cccc daemon stop`, then `cccc update`."
        ),
        Err(reason) => bail!("{reason}. {BY_HAND}"),
    };
    println!("Restarting CCCC.");
    report(&follow(home, &transaction).await?, version)?;
    Ok(true)
}

/// Whether stopping the daemon could stop an agent or a Group terminal. A daemon that runs but
/// does not say counts as running some.
async fn agents_may_run(home: &HomeLayout) -> Result<bool> {
    if probe_lock(home)? == LockState::Free {
        return Ok(false);
    }
    let budget = Duration::from_secs(3);
    let seen = DaemonClient::new(home.clone())
        .with_timeout(budget + Duration::from_secs(1))
        .update_agent_observations(budget)
        .await;
    Ok(seen.is_none_or(|seen| {
        let terminals = &seen.group_terminals;
        !(seen.running.is_empty()
            && seen.unconfirmed.is_empty()
            && seen.unavailable_owners.is_empty()
            && terminals.running.is_empty()
            && terminals.unconfirmed.is_empty())
    }))
}

async fn find(home: &HomeLayout, install_dir: &Path) -> Result<Host> {
    let Some(web) = Web::running(home).await? else {
        // An update can be the first command to need the Web and daemon locks.
        home.initialize()?;
        // The Web host holds this lock even while starting or unresponsive.
        return Ok(match web_instance::try_claim(home)? {
            web_instance::Claim::Acquired(_) => Host::None,
            web_instance::Claim::Running(_) => {
                Host::Unusable("CCCC is running but did not answer.".into())
            }
        });
    };
    let status = match web.status().await {
        Ok(status) => status,
        Err(error) => {
            return Ok(Host::Unusable(format!(
                "the running CCCC did not say how it can update ({error:#})."
            )));
        }
    };
    let Some(running) = status.install_dir else {
        return Ok(Host::Unusable(
            "the running CCCC cannot take this update over. If it was updated without a restart, restart it first."
                .into(),
        ));
    };
    if canonical(&running) != canonical(install_dir) {
        return Ok(Host::Other(format!(
            "the running CCCC is another installation ({}); this command belongs to {}. The update did not start. Update the running one with its own `cccc update`, or run `cccc daemon stop` first to update this one.",
            running.display(),
            install_dir.display()
        )));
    }
    Ok(Host::Ready(web))
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Waits for the result of this one update. A lost answer is never sent again.
async fn follow(home: &HomeLayout, transaction: &str) -> Result<Last> {
    let deadline = Instant::now() + RESULT_TIMEOUT;
    while Instant::now() < deadline {
        sleep(Duration::from_millis(500)).await;
        // The Web is away while CCCC restarts, and may come back as another process.
        let Ok(Some(web)) = Web::running(home).await else {
            continue;
        };
        if let Ok(status) = web.status().await
            && let Some(last) = status.status.last
            && last.transaction == transaction
            && last.agents.state != "observing"
        {
            return Ok(last);
        }
    }
    bail!(
        "CCCC did not report the result of this update in time. It may still be finishing. Open CCCC, or run `cccc status` and `cccc --version`, before you try again."
    )
}

fn report(last: &Last, version: &str) -> Result<()> {
    let agents = crate::update_host::agents_line(&last.agents);
    if last.result == "installed" && last.to_version == version {
        println!("CCCC {version} is running. {agents}");
        return Ok(());
    }
    let reason = last.reason.as_deref().unwrap_or_default();
    match last.result.as_str() {
        "undone" | "abandoned" | "not_started" => {
            bail!("the update to {version} was not installed. {reason} {agents}")
        }
        _ => bail!(
            "the update to {version} is not confirmed ({}). {reason} {agents}",
            last.result
        ),
    }
}

/// The Web that proved it belongs to this home.
struct Web {
    home: HomeLayout,
    endpoint: String,
}

impl Web {
    async fn running(home: &HomeLayout) -> Result<Option<Self>> {
        let lookup = home.clone();
        let Some((host, port)) =
            tokio::task::spawn_blocking(move || cccc_daemon::live_web_binding(&lookup)).await?
        else {
            return Ok(None);
        };
        Ok(Some(Self {
            home: home.clone(),
            endpoint: crate::web_endpoint::format(&host, port),
        }))
    }

    async fn status(&self) -> Result<Status> {
        let value = self
            .call("status", None, STATUS_TIMEOUT)
            .await?
            .map_err(anyhow::Error::msg)?;
        serde_json::from_value(value).context("unexpected update status")
    }

    /// The id of the update the host accepted, or why it refused and changed nothing.
    async fn start(&self, version: &str, mode: UpdateMode) -> Result<Result<String, String>> {
        let body = json!({"source":"release","version":version,"mode":mode.as_str()});
        let value = match self.call("start", Some(body), START_TIMEOUT).await? {
            Ok(value) => value,
            Err(reason) => return Ok(Err(reason)),
        };
        value["transaction"]
            .as_str()
            .map(|transaction| Ok(transaction.to_owned()))
            .context("CCCC took the update but did not name it. Open CCCC to see its result.")
    }

    /// The answer of the running CCCC, or the reason it gives for refusing.
    async fn call(
        &self,
        route: &str,
        body: Option<Value>,
        limit: Duration,
    ) -> Result<Result<Value, String>> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(limit)
            .build()?;
        let url = format!("{}/api/v1/update/{route}", self.endpoint);
        let request = match &body {
            Some(body) => client.post(url).json(body),
            None => client.get(url),
        };
        let request = match cccc_daemon::web_bearer(&self.home, &self.endpoint)? {
            Some(bearer) => request.bearer_auth(bearer),
            None => request,
        };
        let response = request.send().await.map_err(|error| lost(route, &error))?;
        let status = response.status();
        let answer: Value = response.json().await.map_err(|error| lost(route, &error))?;
        if status.is_success() && answer["ok"] == true {
            return Ok(Ok(answer["result"].clone()));
        }
        // Only its own refusal says that it did nothing.
        match answer.pointer("/error/message").and_then(Value::as_str) {
            Some(message) if answer["ok"] == false => {
                Ok(Err(message.trim_end_matches('.').to_owned()))
            }
            _ if route == "start" => bail!("{UNKNOWN}"),
            _ => bail!("the running CCCC gave an unexpected answer ({status})"),
        }
    }
}

/// Without an answer to a start, the update may or may not go on.
fn lost(route: &str, error: &reqwest::Error) -> anyhow::Error {
    if route == "start" && !error.is_connect() {
        return anyhow::anyhow!("{UNKNOWN}");
    }
    anyhow::anyhow!("could not reach the running CCCC")
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs2::FileExt;

    #[tokio::test]
    async fn an_update_can_probe_both_locks_before_the_first_launch() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let host = find(&home, temp.path()).await.expect("check for Web");
        assert!(matches!(host, Host::None));
        assert!(!agents_may_run(&home).await.expect("check for agents"));
        home.initialize().expect("home usable after the update");
    }

    #[tokio::test]
    async fn a_cccc_that_runs_but_does_not_answer_is_not_handed_to_the_installer() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let update = async |stop_agents| {
            let args = UpdateArgs {
                channel: None,
                check: false,
                offline: false,
                stop_agents,
                self_check: false,
                installer_check: false,
                resume: None,
                recover: None,
            };
            super::update(&home, Path::new("/opt/cccc"), "9.9.9", &args)
                .await
                .map_err(|error| error.to_string())
        };
        assert_eq!(update(false).await, Ok(false), "nothing runs");

        let Ok(web_instance::Claim::Acquired(web)) = web_instance::try_claim(&home) else {
            panic!("Web lock");
        };
        let refused = update(false).await.expect_err("a Web runs");
        assert!(refused.contains("did not answer"), "{refused}");
        assert_eq!(update(true).await, Ok(false), "asked to stop");
        drop(web);

        let daemon = std::fs::File::create(crate::daemon_takeover::lock_path(&home)).expect("lock");
        daemon.try_lock_exclusive().expect("daemon lock");
        let refused = update(false).await.expect_err("a daemon runs");
        assert!(refused.contains("agents or Group terminals"), "{refused}");
        assert!(refused.contains("--stop-agents"), "{refused}");
        assert_eq!(update(true).await, Ok(false), "asked to stop");
    }
}
