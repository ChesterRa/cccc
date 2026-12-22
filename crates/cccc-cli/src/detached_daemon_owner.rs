#[cfg(windows)]
use anyhow::{Result, bail};
#[cfg(windows)]
use cccc_client::DaemonClient;
#[cfg(windows)]
use cccc_core::HomeLayout;
#[cfg(windows)]
use cccc_daemon::DetachedDaemon;

/// Why a host stops the daemon it started.
#[derive(Clone, Copy)]
pub(crate) enum Stop {
    Asked,
    /// The daemon keeps what it took over from an earlier one.
    StartFailed,
    /// The start that failed was to keep every agent.
    KeepAgents,
}

impl Stop {
    fn request(self, expected_pid: u32) -> (&'static str, serde_json::Value) {
        let start_failed = match self {
            Self::KeepAgents => {
                return (
                    "shutdown_preserving_agents",
                    serde_json::json!({"expected_pid":expected_pid}),
                );
            }
            Self::StartFailed => true,
            Self::Asked => false,
        };
        (
            "shutdown",
            serde_json::json!({"expected_pid":expected_pid,"start_failed":start_failed}),
        )
    }
}

#[cfg(windows)]
pub(crate) struct OwnedDetachedDaemon {
    child: std::process::Child,
    process_tree: cccc_runtime::OwnedProcessTree,
}

#[cfg(windows)]
pub(crate) type SharedOwnedDetachedDaemon =
    std::sync::Arc<tokio::sync::Mutex<Option<OwnedDetachedDaemon>>>;

#[cfg(windows)]
pub(crate) fn shared(owner: Option<OwnedDetachedDaemon>) -> SharedOwnedDetachedDaemon {
    std::sync::Arc::new(tokio::sync::Mutex::new(owner))
}

#[cfg(windows)]
pub(crate) async fn stop_shared(
    owner: &SharedOwnedDetachedDaemon,
    client: &DaemonClient,
    stop: Stop,
) -> Result<()> {
    let expected_pid = owner.lock().await.as_ref().map(|owner| owner.child.id());
    let Some(expected_pid) = expected_pid else {
        return Ok(());
    };
    let deadline = tokio::time::Instant::now() + crate::daemon_lifecycle::DAEMON_SHUTDOWN_TIMEOUT;
    let lifecycle_client = client
        .clone()
        .with_timeout(crate::daemon_lifecycle::DAEMON_SHUTDOWN_TIMEOUT);
    let (operation, args) = stop.request(expected_pid);
    let _ = crate::call(&lifecycle_client, operation, args).await;
    if exited_by(owner, deadline).await? {
        return Ok(());
    }
    force_stop_shared(owner).await
}

/// Stop the daemon for an update. Its receipt names `request_id`. Returns what
/// went wrong; the caller still checks the receipt.
#[cfg(windows)]
pub(crate) async fn stop_for_update(
    owner: &SharedOwnedDetachedDaemon,
    client: &DaemonClient,
    request_id: &str,
) -> Option<anyhow::Error> {
    let pid = owner.lock().await.as_ref().map(|owner| owner.pid())?;
    let args = serde_json::json!({"expected_pid":pid,"request_id":request_id});
    // Accepting the request is quick; the wait for the stop is bounded below.
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        crate::call(client, "shutdown", args),
    )
    .await;
    wait_for_update_stop(owner).await
}

/// Wait for a daemon that already accepted its stop.
#[cfg(windows)]
pub(crate) async fn wait_for_update_stop(
    owner: &SharedOwnedDetachedDaemon,
) -> Option<anyhow::Error> {
    let deadline = tokio::time::Instant::now() + crate::daemon_lifecycle::DAEMON_SHUTDOWN_TIMEOUT;
    match exited_by(owner, deadline).await {
        Ok(true) => None,
        Ok(false) => {
            let _ = force_stop_shared(owner).await;
            Some(anyhow::anyhow!(
                "the daemon did not finish shutdown before its deadline"
            ))
        }
        Err(error) => Some(error),
    }
}

#[cfg(windows)]
async fn exited_by(
    owner: &SharedOwnedDetachedDaemon,
    deadline: tokio::time::Instant,
) -> Result<bool> {
    loop {
        let mut guard = owner.lock().await;
        let Some(owned) = guard.as_mut() else {
            return Ok(true);
        };
        if owned.wait_for_exit(std::time::Duration::ZERO).await? {
            guard.take();
            return Ok(true);
        }
        drop(guard);
        if tokio::time::Instant::now() >= deadline {
            return Ok(false);
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// Terminate the exact child retained by the Web host before process::exit can
/// skip its destructor. Agents are held by session owners outside its Job; one that
/// was not yet asked to stop keeps running for the next start.
#[cfg(windows)]
pub(crate) async fn force_stop_shared(owner: &SharedOwnedDetachedDaemon) -> Result<()> {
    let mut guard = owner.lock().await;
    let Some(owner) = guard.as_mut() else {
        return Ok(());
    };
    owner.terminate_owned().await?;
    guard.take();
    Ok(())
}

#[cfg(windows)]
impl OwnedDetachedDaemon {
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    pub(crate) async fn start(
        home: &HomeLayout,
        client: &DaemonClient,
        update_resume: Option<&std::path::Path>,
        on_failure: Stop,
    ) -> Result<Option<Self>> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            if crate::daemon_lifecycle::startup_ping(client, deadline).await {
                return Ok(None);
            }
            if tokio::time::Instant::now() >= deadline {
                bail!("Rust daemon did not become compatible before the startup deadline");
            }

            let executable = std::env::current_exe()?;
            let mut daemon = DetachedDaemon::new(executable, ["daemon", "run"]);
            if let Some(transaction) = update_resume {
                daemon = daemon.with_update_resume(transaction.to_owned());
            }
            match daemon.start_supervised_until(home, deadline).await? {
                Some((child, process_tree)) => {
                    let mut owner = Self {
                        child,
                        process_tree,
                    };
                    if crate::daemon_lifecycle::wait_until_ready(client, deadline).await {
                        return Ok(Some(owner));
                    }
                    let cleanup = owner.abandon_start(client, on_failure).await;
                    if let Err(error) = cleanup {
                        bail!(
                            "Rust daemon failed to become compatible and cleanup failed: {error}; see {}",
                            home.daemon_dir().join("ccccd.log").display()
                        );
                    }
                    bail!(
                        "Rust daemon failed to become compatible; see {}",
                        home.daemon_dir().join("ccccd.log").display()
                    );
                }
                None => {
                    if tokio::time::Instant::now() >= deadline {
                        bail!(
                            "existing daemon did not hand off to the Rust daemon; see {}",
                            home.daemon_dir().join("ccccd.log").display()
                        );
                    }
                    tokio::time::sleep_until(
                        deadline.min(
                            tokio::time::Instant::now() + std::time::Duration::from_millis(100),
                        ),
                    )
                    .await;
                }
            }
        }
    }

    async fn abandon_start(&mut self, client: &DaemonClient, stop: Stop) -> Result<()> {
        if self.wait_for_exit(std::time::Duration::ZERO).await? {
            return Ok(());
        }

        // A shutdown may legitimately wait behind an in-flight global write.
        // Give it the full lifecycle deadline and fence it with the exact PID
        // we spawned so DaemonClient's descriptor retry cannot stop a
        // replacement daemon.
        let deadline =
            tokio::time::Instant::now() + crate::daemon_lifecycle::DAEMON_SHUTDOWN_TIMEOUT;
        let lifecycle_client = client
            .clone()
            .with_timeout(crate::daemon_lifecycle::DAEMON_SHUTDOWN_TIMEOUT);
        let (operation, args) = stop.request(self.child.id());
        let _ = super::call(&lifecycle_client, operation, args).await;
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if self.wait_for_exit(remaining).await? {
            return Ok(());
        }
        self.terminate_owned().await
    }

    async fn terminate_owned(&mut self) -> Result<()> {
        if self.wait_for_exit(std::time::Duration::ZERO).await? {
            return Ok(());
        }
        if let Err(error) = self.process_tree.terminate()
            && !self.wait_for_exit(std::time::Duration::ZERO).await?
        {
            bail!(
                "failed to terminate owned daemon {}: {error}",
                self.child.id()
            );
        }
        if self
            .wait_for_exit(crate::daemon_lifecycle::DAEMON_SHUTDOWN_TIMEOUT)
            .await?
        {
            return Ok(());
        }
        bail!(
            "owned daemon {} did not exit within {} seconds",
            self.child.id(),
            crate::daemon_lifecycle::DAEMON_SHUTDOWN_TIMEOUT.as_secs()
        )
    }

    async fn wait_for_exit(&mut self, timeout: std::time::Duration) -> Result<bool> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if self
                .process_tree
                .try_wait(|| self.child.try_wait())?
                .is_some()
            {
                return Ok(true);
            }
            if tokio::time::Instant::now() >= deadline {
                return Ok(false);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Stop;
    use serde_json::json;

    #[test]
    fn every_stop_names_the_spawned_daemon_and_only_a_failed_keep_preserves_all() {
        assert_eq!(
            Stop::Asked.request(41),
            ("shutdown", json!({"expected_pid":41,"start_failed":false}))
        );
        assert_eq!(
            Stop::StartFailed.request(41),
            ("shutdown", json!({"expected_pid":41,"start_failed":true}))
        );
        assert_eq!(
            Stop::KeepAgents.request(41),
            ("shutdown_preserving_agents", json!({"expected_pid":41}))
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn forced_stop_terminates_the_retained_child() {
        let (child, process_tree) = cccc_runtime::OwnedProcessTree::spawn(
            std::process::Command::new("cmd").args(["/C", "ping -n 30 127.0.0.1 > NUL"]),
        )
        .expect("spawn child");
        let owner = super::shared(Some(super::OwnedDetachedDaemon {
            child,
            process_tree,
        }));

        super::force_stop_shared(&owner)
            .await
            .expect("force stop exact child");

        assert!(owner.lock().await.is_none(), "owned child must be consumed");
    }
}
