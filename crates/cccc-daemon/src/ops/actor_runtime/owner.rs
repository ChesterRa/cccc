//! What runs for an Actor now. Saved settings describe the next launch; a
//! delivery or a pull that follows them could reach the wrong session.

use crate::session_owner::runtime as cccc_runtime;
use cccc_contracts::{Actor, ActorRuntime};
use cccc_core::{GroupDoc, HomeLayout};
use cccc_runtime::{ActorLaunch, RuntimeError, SessionStatus};
use std::io;

use crate::dispatch::OpError;
use crate::ops::local_headless;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum OwnerState {
    Running,
    /// Failed or in trust recovery: not taking work, and not gone either.
    Holding,
    /// Its process exited; only the terminal is kept.
    Exited,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum OwnerIdentity {
    DeepSeek {
        generation: String,
    },
    /// A trust or confirmation terminal runs before the session has a generation.
    Managed {
        generation: Option<String>,
    },
    Pty {
        pid: Option<u32>,
        started_at: String,
        launch: ActorLaunch,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct RegisteredOwner {
    pub(crate) identity: OwnerIdentity,
    pub(crate) state: OwnerState,
}

impl RegisteredOwner {
    fn new(identity: OwnerIdentity, running: bool, stopped: OwnerState) -> Self {
        let state = if running {
            OwnerState::Running
        } else {
            stopped
        };
        Self { identity, state }
    }

    fn of_pty(status: &SessionStatus, launch: ActorLaunch) -> Self {
        Self::new(
            OwnerIdentity::Pty {
                pid: status.pid,
                started_at: status.started_at.clone(),
                launch,
            },
            status.running,
            OwnerState::Exited,
        )
    }
}

/// The registered owner, or `None` when only saved settings apply. A failed
/// query is an error: guessing here would hand work to the wrong session.
pub(crate) fn registered_owner(
    group_id: &str,
    actor_id: &str,
) -> io::Result<Option<RegisteredOwner>> {
    Ok(registration(group_id, actor_id)?.0)
}

fn registration(
    group_id: &str,
    actor_id: &str,
) -> io::Result<(Option<RegisteredOwner>, ConfirmedStop)> {
    if let Some(snapshot) = crate::session_owner::snapshot(group_id, actor_id)? {
        let stop = if snapshot.provider_exited {
            ConfirmedStop {
                generation: snapshot.actor.generation,
                actor_created_at: Some(snapshot.actor.actor_created_at),
                actor_generation: snapshot
                    .workspace
                    .map(|workspace| workspace.actor_generation),
            }
        } else {
            ConfirmedStop::default()
        };
        return Ok((snapshot.owner, stop));
    }
    if let Some(local) = local_headless::local_registration(group_id, actor_id)? {
        let stop = ConfirmedStop {
            generation: local
                .stopped_actor_generation
                .as_ref()
                .map(|_| local.generation.clone()),
            actor_created_at: None,
            actor_generation: local.stopped_actor_generation,
        };
        let owner = RegisteredOwner::new(
            OwnerIdentity::Managed {
                generation: Some(local.generation),
            },
            local.running,
            OwnerState::Holding,
        );
        return Ok((Some(owner), stop));
    }
    Ok((
        terminal_owner(group_id, actor_id)?,
        ConfirmedStop::default(),
    ))
}

fn terminal_owner(group_id: &str, actor_id: &str) -> io::Result<Option<RegisteredOwner>> {
    // The recovery is registered before its terminal is published, and the
    // terminal's marker before recovery retires. Read in that handoff order.
    if local_headless::waiting_for_workspace_trust(group_id, actor_id)?
        || local_headless::confirmation_terminal_owns(group_id, actor_id)?
    {
        return Ok(Some(RegisteredOwner::new(
            OwnerIdentity::Managed { generation: None },
            false,
            OwnerState::Holding,
        )));
    }
    match cccc_runtime::status(group_id, actor_id) {
        Ok(status) => Ok(status
            .launch
            .map(|launch| RegisteredOwner::of_pty(&status, launch))),
        Err(RuntimeError::NotFound(_, _)) => Ok(None),
        Err(error) => Err(io::Error::other(error)),
    }
}

/// What is known about the stop of a managed session, read together with its
/// registration: the generation whose stop was confirmed, and the member it
/// was launched for.
#[derive(Default, Clone)]
struct ConfirmedStop {
    generation: Option<String>,
    actor_created_at: Option<String>,
    actor_generation: Option<String>,
}

/// A Web Model can collect work without clearing its former session's
/// registration. Failure, setup and a stop belonging to a previous member
/// of the same name do not establish that this session stopped.
fn retired_for_pull(owner: &RegisteredOwner, stop: &ConfirmedStop, actor: &Actor) -> bool {
    let OwnerIdentity::Managed {
        generation: Some(generation),
    } = &owner.identity
    else {
        return false;
    };
    owner.state == OwnerState::Holding
        && !generation.is_empty()
        && stop.generation.as_ref() == Some(generation)
        && stop
            .actor_created_at
            .as_ref()
            .is_none_or(|created_at| *created_at == actor.created_at)
        && stop.actor_generation.as_deref()
            == Some(cccc_core::actors::generation_identity(actor).as_str())
        && actor.runtime.is_web_model()
}

/// A retained terminal or confirmed provider exit can allow a pull without
/// discarding the registration used for history and lifecycle operations.
pub(crate) fn delivery_owner(group_id: &str, actor: &Actor) -> io::Result<Option<RegisteredOwner>> {
    let (owner, stop) = registration(group_id, &actor.id)?;
    Ok(owner.filter(|owner| {
        owner.state != OwnerState::Exited && !retired_for_pull(owner, &stop, actor)
    }))
}

/// Look at the registered launch to recognize a Cursor process kept across
/// an upgrade, even when its saved settings now select another runtime.
pub(super) fn retained_runtime(group_id: &str, actor: &Actor) -> io::Result<Option<ActorRuntime>> {
    let runtime = |structured: &serde_json::Value| {
        if structured["running"].as_bool() == Some(true) {
            serde_json::from_value::<ActorRuntime>(structured["runtime"].clone()).ok()
        } else {
            None
        }
    };
    if let Some(snapshot) = crate::session_owner::snapshot(group_id, &actor.id)? {
        if snapshot.actor.actor_created_at != actor.created_at {
            return Ok(None);
        }
        return Ok(snapshot.structured.as_ref().and_then(runtime).or_else(|| {
            snapshot
                .terminal
                .filter(|status| status.running)
                .and(snapshot.terminal_launch)
                .map(|launch| launch.runtime)
        }));
    }
    Ok(local_headless::structured_state(group_id, &actor.id)
        .as_ref()
        .and_then(runtime)
        .or_else(|| {
            ::cccc_runtime::status(group_id, &actor.id)
                .ok()
                .filter(|status| status.running)
                .and_then(|status| status.launch)
                .map(|launch| launch.runtime)
        }))
}

/// Browser work in progress ends before the Actor's route changes. This answers
/// busy rather than waits: a holder may be calling the daemon right now. Dropping
/// the file releases it.
pub(crate) fn hold_browser_work(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
) -> Result<std::fs::File, OpError> {
    let lock = cccc_core::web_model_connectors::browser_work_lock(home, group_id, actor_id);
    cccc_core::fs::try_exclusive_lock(&lock)
        .map_err(OpError::io)?
        .ok_or_else(|| {
            OpError::new(
                "actor_browser_busy",
                "This member is delivering to its browser. Try again in a moment.",
            )
        })
}

pub(crate) fn hold_group_browser_work(
    home: &HomeLayout,
    group: &GroupDoc,
) -> Result<Vec<std::fs::File>, OpError> {
    group
        .actors
        .iter()
        .map(|actor| hold_browser_work(home, &group.group_id, &actor.id))
        .collect()
}

/// The Actor as its terminal launched. Saved settings apply from the next launch.
pub(crate) fn as_launched(actor: &Actor, launch: ActorLaunch) -> Actor {
    let mut launched = actor.clone();
    launched.runtime = launch.runtime;
    launched.submit = launch.submit;
    launched
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::cccc_runtime::LaunchSpec;
    use cccc_contracts::{ActorRuntime, ActorSubmit, RunnerKind};

    fn spec(group_id: &str, actor_id: &str, cwd: &std::path::Path) -> LaunchSpec {
        LaunchSpec {
            group_id: group_id.into(),
            actor_id: actor_id.into(),
            runner: RunnerKind::Pty,
            command: vec!["sh".into(), "-c".into(), "exec sleep 30".into()],
            cwd: cwd.into(),
            env: Default::default(),
            cols: 80,
            rows: 24,
        }
    }

    fn managed(generation: Option<&str>, state: OwnerState) -> RegisteredOwner {
        RegisteredOwner {
            identity: OwnerIdentity::Managed {
                generation: generation.map(str::to_owned),
            },
            state,
        }
    }

    /// Saved as a Web Model after its managed session `g1` was started.
    fn saved_to_pull() -> Actor {
        let mut actor = Actor::new("x");
        actor.created_at = "2026-12-30T00:00:00Z".into();
        actor.generation = "member-1".into();
        actor.runtime = ActorRuntime::WebModel;
        actor.runner = RunnerKind::Headless;
        actor
    }

    fn stopped(generation: &str, actor: &Actor) -> ConfirmedStop {
        ConfirmedStop {
            generation: Some(generation.into()),
            actor_created_at: Some(actor.created_at.clone()),
            actor_generation: Some(cccc_core::actors::generation_identity(actor)),
        }
    }

    #[test]
    fn a_confirmed_stop_releases_work_only_to_the_same_member_saved_to_pull() {
        let actor = saved_to_pull();
        let held = managed(Some("g1"), OwnerState::Holding);
        let stop = stopped("g1", &actor);
        assert!(retired_for_pull(&held, &stop, &actor));
        // In-process sessions bind to the member through the launch workspace.
        let in_process = ConfirmedStop {
            actor_created_at: None,
            ..stop.clone()
        };
        assert!(retired_for_pull(&held, &in_process, &actor));

        // Not running is not stopped: nothing confirmed, or another generation's stop.
        assert!(!retired_for_pull(&held, &ConfirmedStop::default(), &actor));
        assert!(!retired_for_pull(&held, &stopped("g0", &actor), &actor));
        assert!(!retired_for_pull(
            &managed(Some(""), OwnerState::Holding),
            &stopped("", &actor),
            &actor
        ));
        for runtime in [ActorRuntime::GrokWebModel, ActorRuntime::ChatgptDots] {
            let mut connector = actor.clone();
            connector.runtime = runtime;
            assert!(retired_for_pull(&held, &stop, &connector));
        }
        // Still running, or a setup terminal that has no generation yet.
        let running = managed(Some("g1"), OwnerState::Running);
        assert!(!retired_for_pull(&running, &stop, &actor));
        assert!(!retired_for_pull(
            &managed(None, OwnerState::Holding),
            &stop,
            &actor
        ));
        // A member removed and added again under the same name is someone else.
        let mut readded = actor.clone();
        readded.created_at = "2026-12-30T01:00:00Z".into();
        assert!(!retired_for_pull(&held, &stop, &readded));
        let mut regenerated = actor.clone();
        regenerated.generation = "member-2".into();
        assert!(!retired_for_pull(&held, &stop, &regenerated));
        let unknown_member = ConfirmedStop {
            actor_generation: None,
            ..stop.clone()
        };
        assert!(!retired_for_pull(&held, &unknown_member, &actor));
        // Saved as the same pushed kind: the next start takes it, as before.
        let mut pushed = actor.clone();
        pushed.runtime = ActorRuntime::Claude;
        pushed.runner = RunnerKind::Pty;
        pushed.command = vec!["claude".into()];
        assert!(!retired_for_pull(&held, &stopped("g1", &pushed), &pushed));
        let mut custom = actor.clone();
        custom.runtime = ActorRuntime::Custom;
        assert!(!retired_for_pull(&held, &stop, &custom));
        // Other kinds of owner are judged as before.
        let deepseek = RegisteredOwner {
            identity: OwnerIdentity::DeepSeek {
                generation: "g1".into(),
            },
            state: OwnerState::Holding,
        };
        assert!(!retired_for_pull(&deepseek, &stop, &actor));
    }

    #[test]
    fn only_a_launched_terminal_is_an_owner() {
        let temp = tempfile::tempdir().expect("fixture");
        let group = "g_registered_owner";
        assert_eq!(registered_owner(group, "none").expect("query"), None);

        // A viewer or other shared terminal runs nobody's launch.
        cccc_runtime::start(spec(group, "viewer", temp.path())).expect("terminal");
        assert_eq!(registered_owner(group, "viewer").expect("query"), None);
        cccc_runtime::stop(group, "viewer").expect("stop");

        let launch = ActorLaunch {
            runtime: ActorRuntime::Custom,
            submit: ActorSubmit::Newline,
        };
        let home = cccc_core::HomeLayout::from_path(temp.path().join("home")).expect("home");
        let history =
            super::super::terminal_history::config(&home, group, "member").expect("history");
        let status = cccc_runtime::start_actor_with_history(
            spec(group, "member", temp.path()),
            history,
            launch,
        )
        .expect("primary terminal");
        let owner = registered_owner(group, "member")
            .expect("query")
            .expect("owner");
        assert_eq!(owner.state, OwnerState::Running);
        assert_eq!(
            owner.identity,
            OwnerIdentity::Pty {
                pid: status.pid,
                started_at: status.started_at,
                launch,
            }
        );
        cccc_runtime::stop(group, "member").expect("stop");
        assert_eq!(registered_owner(group, "member").expect("query"), None);
    }
}
