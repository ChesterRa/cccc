//! A single Chet per home. Only the daemon chooses its holder. An ordinary
//! read must never create a holder or fall back to a second local session.
use super::chet;
use cccc_core::HomeLayout;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

// Internal to the daemon and the session owner. This is deliberately not a
// variant of the user-facing Chet request, which must specify a generation.
#[cfg(unix)]
pub(super) const STOP_ALL_CHET: &str = "stop_all_chet";

#[derive(Default)]
pub(super) struct Resource {
    holder: chet::Holder,
    starting: AtomicBool,
    closing: AtomicBool,
    start_stop: Mutex<()>,
}

impl Resource {
    #[cfg(unix)]
    pub(super) fn state(&self) -> super::protocol::ChetState {
        use super::protocol::ChetState;
        if self.starting.load(Ordering::Acquire) {
            ChetState::Starting
        } else if self.holder.generation().is_some() {
            ChetState::Held
        } else {
            ChetState::Empty
        }
    }

    /// Reserve before dispatching off the admission thread. This covers the
    /// interval before a slow provider can publish its first generation.
    pub(super) fn reserve(&self, command: &Value) -> io::Result<()> {
        if self.closing.load(Ordering::Acquire) {
            return Err(io::Error::other("Chet holder is stopping"));
        }
        if chet::is_launch(command)
            && (self.holder.generation().is_some() || self.starting.swap(true, Ordering::AcqRel))
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Chet already has an owner",
            ));
        }
        Ok(())
    }

    pub(super) fn execute(&self, home: &HomeLayout, command: Value) -> io::Result<Value> {
        #[cfg(unix)]
        if command.get("op").and_then(Value::as_str) == Some(STOP_ALL_CHET) {
            self.stop()?;
            return Ok(Value::Null);
        }
        if !chet::is_launch(&command) {
            if self.starting.load(Ordering::Acquire) && chet::is_discover(&command) {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "Chet is starting",
                ));
            }
            if self.holder.generation().is_none() {
                return if chet::is_discover(&command) {
                    Ok(Value::Null)
                } else {
                    Err(unavailable())
                };
            }
            return self.holder.execute(home, command);
        }
        // Do not hold this mutex while a submission, question or poll waits
        // on the Runtime. Stop and Cancel must be able to reach it.
        let _guard = self.start_stop.lock().map_err(|_| unavailable())?;
        let result = if self.closing.load(Ordering::Acquire) {
            Err(io::Error::other("Chet holder is stopping"))
        } else {
            self.holder.execute(home, command)
        };
        self.starting.store(false, Ordering::Release);
        result
    }

    pub(super) fn detach(&self) {
        self.holder.detach();
    }

    pub(super) fn stop(&self) -> io::Result<()> {
        self.closing.store(true, Ordering::Release);
        let _guard = self.start_stop.lock().map_err(|_| unavailable())?;
        self.detach();
        self.holder.stop()?;
        if self.holder.generation().is_some() {
            return Err(io::Error::other("Chet stop is unconfirmed"));
        }
        Ok(())
    }
}

fn unavailable() -> io::Error {
    io::Error::other("Chet holder unavailable")
}

pub(super) fn launch_permit(
    home: &HomeLayout,
) -> io::Result<crate::runtime_start_gate::StartPermit> {
    let permit = crate::runtime_start_gate::permit(home).map_err(io::Error::other)?;
    if super::selected_shutdown(home)?.is_some() {
        return Err(io::Error::other("daemon shutdown is in progress"));
    }
    Ok(permit)
}

fn local_holders() -> &'static Mutex<BTreeMap<PathBuf, Arc<Resource>>> {
    static LOCAL: OnceLock<Mutex<BTreeMap<PathBuf, Arc<Resource>>>> = OnceLock::new();
    LOCAL.get_or_init(Default::default)
}

pub(super) fn initialize_local(home: &HomeLayout) -> io::Result<()> {
    let mut holders = local_holders().lock().map_err(|_| unavailable())?;
    if holders.contains_key(home.root()) {
        return Err(io::Error::other("Chet holder already registered"));
    }
    holders.insert(home.root().to_path_buf(), Arc::default());
    Ok(())
}

pub(crate) fn route_chet(home: &HomeLayout, command: Value) -> io::Result<Value> {
    #[cfg(unix)]
    if super::platform_supported() {
        return super::controller::route_chet(home, command);
    }
    let resource = {
        let _permit = chet::is_launch(&command)
            .then(|| launch_permit(home))
            .transpose()?;
        let holders = local_holders().lock().map_err(|_| unavailable())?;
        let resource = holders.get(home.root()).ok_or_else(unavailable)?.clone();
        resource.reserve(&command)?;
        resource
    };
    resource.execute(home, command)
}

/// Normal shutdown drains Chet while the daemon can still settle its last
/// receipts. The final owner-wide stop must still verify all resources.
pub(crate) fn drain_chet(home: &HomeLayout) -> io::Result<()> {
    if super::shutdown_request(home).mode != super::ShutdownMode::Stop {
        return Ok(());
    }
    #[cfg(unix)]
    if super::platform_supported() {
        return super::controller::drain_chet(home);
    }
    stop_in_process_chet(home)
}

/// Called by the daemon's synchronous shutdown path, which can itself run in
/// Tokio. The holder drives protocol closure on its own managed runtime.
pub(super) fn stop_in_process_chet(home: &HomeLayout) -> io::Result<()> {
    let resource = local_holders()
        .lock()
        .map_err(|_| unavailable())?
        .get(home.root())
        .cloned();
    if let Some(resource) = resource {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .spawn_scoped(scope, || resource.stop())?
                .join()
                .map_err(|_| unavailable())?
        })?;
        let mut holders = local_holders().lock().map_err(|_| unavailable())?;
        if holders
            .get(home.root())
            .is_some_and(|entry| Arc::ptr_eq(entry, &resource))
        {
            holders.remove(home.root());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::session_owner::protocol::ChetState;
    use serde_json::json;

    #[test]
    fn cold_chet_reads_do_not_create_a_session_owner() {
        let temp = tempfile::tempdir().expect("isolated home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        crate::session_owner::initialize(&home).expect("empty controller");
        let observed = route_chet(&home, json!({"op":"discover"})).expect("observe");
        assert!(observed.is_null());
        assert!(
            route_chet(
                &home,
                json!({"op":"control","generation":"absent","action":"cancel"})
            )
            .is_err()
        );
        crate::runtime_start_gate::prevent(&home).expect("prevent launch after preflight");
        assert!(route_chet(&home, json!({"op":"launch"})).is_err());
        crate::runtime_start_gate::allow(&home).expect("release fixture gate");
        assert!(!home.daemon_dir().join("session-owners").exists());
        crate::session_owner::finish(
            &home,
            crate::session_owner::ShutdownMode::Stop,
            "stop".into(),
        )
        .expect("clean empty controller");
    }

    #[test]
    fn only_ordinary_shutdown_closes_the_in_process_holder() {
        let temp = tempfile::tempdir().expect("isolated home");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        initialize_local(&home).expect("register");
        crate::session_owner::prepare_shutdown(&home, Default::default()).expect("prepare");
        crate::session_owner::select_shutdown(
            &home,
            crate::session_owner::ShutdownMode::PreserveAgents,
            "keep".into(),
        )
        .expect("keep");
        assert!(launch_permit(&home).is_err());
        drain_chet(&home).expect("maintenance must not stop Chet");
        assert!(
            local_holders()
                .lock()
                .expect("local")
                .contains_key(home.root())
        );
        stop_in_process_chet(&home).expect("ordinary stop");
        assert!(
            !local_holders()
                .lock()
                .expect("local")
                .contains_key(home.root())
        );
    }

    #[cfg(unix)]
    #[test]
    fn queued_chet_launch_reserves_the_holder_until_it_runs() {
        let backend = super::super::backend::Backend::default();
        let launch = json!({"op":"launch"});
        assert_eq!(backend.chet.state(), ChetState::Empty);
        backend.chet.reserve(&launch).expect("reserve");
        assert_eq!(backend.chet.state(), ChetState::Starting);
        assert!(backend.chet.reserve(&launch).is_err());
        assert!(!backend.is_empty().expect("registered start"));
        assert!(backend.retire().is_err());
    }
}
