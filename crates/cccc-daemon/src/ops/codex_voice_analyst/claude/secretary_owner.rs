//! Task-owned Agent View jobs need control cleanup, not process-group inference.
use super::*;
use cccc_core::HomeLayout;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Owner {
    config_dir: PathBuf,
    settings_path: PathBuf,
}

pub(super) fn path(cwd: &Path) -> io::Result<PathBuf> {
    Ok(cwd
        .parent()
        .ok_or_else(|| io::Error::other("Secretary task directory is missing"))?
        .join("claude-owner.json"))
}

pub(super) fn record(cwd: &Path, prepared: &command::PreparedClaude) -> io::Result<()> {
    cccc_core::fs::write_json(
        &path(cwd)?,
        &Owner {
            config_dir: prepared.config_dir.clone(),
            settings_path: prepared.settings_path.clone(),
        },
    )
}

pub(super) async fn cleanup(home: &HomeLayout, cwd: &Path) -> io::Result<()> {
    let path = path(cwd)?;
    let owner: Owner = match cccc_core::fs::read_json(&path) {
        Ok(owner) => owner,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let settings_parent = owner
        .settings_path
        .parent()
        .ok_or_else(|| io::Error::other("Secretary settings owner is invalid"))?
        .canonicalize()?;
    if settings_parent != home.daemon_dir().join("claude-managed").canonicalize()? {
        return Err(io::Error::other("Secretary settings owner is invalid"));
    }
    let canonical_cwd = cwd.canonicalize()?;
    let matches_cwd = |value: &Value| {
        value["cwd"].as_str().is_some_and(|value| {
            Path::new(value) == cwd
                || Path::new(value)
                    .canonicalize()
                    .is_ok_and(|path| path == canonical_cwd)
        })
    };
    // The task working directory is unique and is never used by an Actor or
    // Analyst. Only records with this exact cwd can be stopped.
    let listed = match control::Endpoint::resolve(&owner.config_dir) {
        Ok(endpoint) => match control::list(&endpoint).await {
            // Any other failure can come from a service that is there.
            Err(error)
                if !matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                return Err(error);
            }
            listed => listed.map(|jobs| (endpoint, jobs)),
        },
        Err(error) => Err(error),
    };
    match listed {
        Ok((endpoint, jobs)) => {
            for value in jobs {
                if !matches_cwd(&value) {
                    continue;
                }
                let job = parse_job_required(&value)?;
                validate_worker_version(&job)?;
                kill_and_confirm(&endpoint, &job.short).await?;
            }
        }
        Err(error) if retryable_control_error(&error) => {
            // A rejected launch may never create a supervisor, and Claude's
            // exits soon after its last job stops. Durable job records still
            // prevent declaring an inaccessible worker cleaned, but Claude also
            // keeps the record of a stopped job, without a process ID.
            let jobs = owner.config_dir.join("jobs");
            if jobs.is_dir() {
                for entry in std::fs::read_dir(jobs)? {
                    let entry = entry?;
                    if !entry.file_type()?.is_dir() {
                        continue;
                    }
                    let state: Value = cccc_core::fs::read_json(&entry.path().join("state.json"))?;
                    let ended = state["state"] == "stopped" && state["pid"].is_null();
                    if matches_cwd(&state) && !ended {
                        return Err(io::Error::other(
                            "Secretary Agent View cleanup requires its control service",
                        ));
                    }
                }
            }
        }
        Err(error) => return Err(error),
    }
    let instructions = command::instructions_path(&owner.settings_path);
    for file in [&owner.settings_path, &instructions] {
        match std::fs::remove_file(file) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    std::fs::remove_file(path)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::os::unix::net::UnixListener;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Service {
        Gone,
        Crashed,
        Starting,
    }

    #[tokio::test]
    async fn without_a_control_service_only_a_stopped_job_counts_as_cleaned() {
        for (service, state, cleaned) in [
            (Service::Gone, json!({"state":"stopped"}), true),
            (Service::Crashed, json!({"state":"stopped"}), true),
            (Service::Starting, json!({"state":"stopped"}), false),
            (Service::Gone, json!({"state":"stopped","pid":42}), false),
            (Service::Gone, json!({"state":"failed"}), false),
            (Service::Gone, json!({"state":"working"}), false),
            (Service::Crashed, json!({"state":"working"}), false),
            (Service::Gone, json!({}), false),
        ] {
            let temp = tempfile::tempdir().expect("tempdir");
            let home = HomeLayout::from_path(temp.path().join("cccc")).expect("home");
            home.initialize().expect("init");
            let cwd = temp.path().join("task/workspace");
            let config_dir = temp.path().join("provider");
            let settings_path = home.daemon_dir().join("claude-managed/task.json");
            for directory in [&cwd, &config_dir.join("jobs/abcdef12")] {
                std::fs::create_dir_all(directory).expect("directory");
            }
            cccc_core::fs::write_secret_json(&settings_path, &json!({})).expect("settings");
            let owner = json!({"config_dir":config_dir,"settings_path":settings_path});
            let owner_path = path(&cwd).expect("owner path");
            cccc_core::fs::write_json(&owner_path, &owner).expect("owner");
            let mut record = state.clone();
            record["cwd"] = json!(cwd);
            cccc_core::fs::write_json(&config_dir.join("jobs/abcdef12/state.json"), &record)
                .expect("job record");
            // Claude leaves its key behind, and after a crash its socket too.
            let key = config_dir.join("daemon/control.key");
            cccc_core::fs::write_secret_json(&key, &json!(null)).expect("key directory");
            std::fs::write(&key, "f".repeat(32)).expect("key");
            let config_dir = config_dir.canonicalize().expect("config");
            let digest = format!(
                "{:x}",
                Sha256::digest(config_dir.to_string_lossy().as_bytes())
            );
            let uid = std::fs::metadata(&config_dir).expect("metadata").uid();
            let control = Path::new("/tmp")
                .join(format!("cc-daemon-{uid}"))
                .join(&digest[..8]);
            if service != Service::Gone {
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&control)
                    .expect("control directory");
                let listener = UnixListener::bind(control.join("control.sock")).expect("socket");
                if service == Service::Starting {
                    std::thread::spawn(move || {
                        let (mut stream, _) = listener.accept().expect("request");
                        let mut request = String::new();
                        BufReader::new(&stream)
                            .read_line(&mut request)
                            .expect("read request");
                        writeln!(stream, "{}", json!({"ok":false,"code":"ESTARTING"}))
                            .expect("answer");
                    });
                }
            }

            let result = cleanup(&home, &cwd).await;
            if service != Service::Gone {
                std::fs::remove_dir_all(&control).expect("remove control directory");
            }

            assert_eq!(result.is_ok(), cleaned, "{service:?} {state} {result:?}");
            assert_eq!(owner_path.exists(), !cleaned, "{service:?} {state}");
            assert_eq!(settings_path.exists(), !cleaned, "{service:?} {state}");
            if service == Service::Starting {
                let error = result.expect_err("a starting service");
                assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
            }
        }
    }
}
