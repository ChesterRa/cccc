use cccc_core::HomeLayout;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct DaemonPaths {
    pub home: HomeLayout,
    pub daemon_dir: PathBuf,
    pub socket: PathBuf,
    pub address: PathBuf,
    pub pid: PathBuf,
    pub log: PathBuf,
    pub lock: PathBuf,
}

impl DaemonPaths {
    #[must_use]
    pub fn new(home: HomeLayout) -> Self {
        let daemon_dir = home.daemon_dir();
        let lock = home.daemon_lock_path();
        Self {
            home,
            socket: daemon_dir.join("ccccd.sock"),
            address: daemon_dir.join("ccccd.addr.json"),
            pid: daemon_dir.join("ccccd.pid"),
            log: daemon_dir.join("ccccd.log"),
            lock,
            daemon_dir,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_paths_default_under_home_daemon_dir() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let paths = DaemonPaths::new(home.clone());
        let expected = home.root().join("daemon");
        assert_eq!(paths.daemon_dir, expected);
        assert_eq!(paths.socket, expected.join("ccccd.sock"));
        assert_eq!(paths.address, expected.join("ccccd.addr.json"));
        assert_eq!(paths.pid, expected.join("ccccd.pid"));
        assert_eq!(paths.log, expected.join("ccccd.log"));
        assert_eq!(paths.lock, expected.join("ccccd.lock"));
    }

    #[test]
    fn daemon_paths_redirect_under_runtime_dir_when_configured() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home_root = temp.path().join("home");
        let runtime_root = temp.path().join("runtime");
        let home = HomeLayout::from_path(&home_root)
            .expect("home")
            .with_runtime_dir(&runtime_root)
            .expect("runtime dir");
        let paths = DaemonPaths::new(home.clone());
        assert_eq!(paths.daemon_dir, runtime_root);
        assert_eq!(paths.socket, runtime_root.join("ccccd.sock"));
        assert_eq!(paths.address, runtime_root.join("ccccd.addr.json"));
        assert_eq!(paths.pid, runtime_root.join("ccccd.pid"));
        assert_eq!(paths.log, runtime_root.join("ccccd.log"));
        assert_eq!(paths.lock, home_root.join("daemon").join("ccccd.lock"));
        assert_eq!(paths.home.groups_dir(), home_root.join("groups"));
        assert_eq!(paths.home.registry_path(), home_root.join("registry.json"));
    }
}
