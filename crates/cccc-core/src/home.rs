use directories::BaseDirs;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

const MARKER: &str = ".cccc-rust-v1";
pub const VOICE_ANALYST_STATE_FILE: &str = "codex_voice_analyst.json";

#[derive(Debug, Error)]
pub enum HomeError {
    #[error("cannot determine the current user's home directory")]
    MissingUserHome,
    #[error("refusing non-empty directory that is not a CCCC home: {0}")]
    UnmarkedDirectory(PathBuf),
    #[error("failed to access CCCC home {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeLayout {
    root: PathBuf,
    runtime_dir: Option<PathBuf>,
}

/// A CCCC context variable (CCCC_HOME, CCCC_GROUP_ID or CCCC_ACTOR_ID) as this
/// process received it. Two exact values are reserved as the variable's own
/// unresolved placeholder and count as unset, for an MCP server started outside
/// a CCCC member, where the variable is not defined: Cursor passes
/// `${env:NAME}` verbatim, and Auggie expands the `${NAME:-$NAME}` that CCCC
/// registers to `$NAME`. Any other value, even one containing either text, is
/// kept. Callers keep their own rules for empty values.
pub fn context_var_os(name: &str) -> Option<std::ffi::OsString> {
    without_own_placeholder(name, std::env::var_os(name))
}

fn without_own_placeholder(
    name: &str,
    value: Option<std::ffi::OsString>,
) -> Option<std::ffi::OsString> {
    value.filter(|value| {
        *value != std::ffi::OsString::from(format!("${{env:{name}}}"))
            && *value != std::ffi::OsString::from(format!("${name}"))
    })
}

/// [`context_var_os`] for a value that must be Unicode text.
pub fn context_var(name: &str) -> Option<String> {
    context_var_os(name)?.into_string().ok()
}

impl HomeLayout {
    pub fn resolve() -> Result<Self, HomeError> {
        let base = BaseDirs::new().ok_or(HomeError::MissingUserHome)?;
        let configured = context_var_os("CCCC_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| base.home_dir().join(".cccc"));
        let explicit_runtime_dir =
            parse_runtime_dir(context_var_os("CCCC_RUNTIME_DIR"), base.home_dir())?;
        let mut layout = Self::from_path_with_user_home(configured, base.home_dir())?;
        layout.runtime_dir =
            explicit_runtime_dir.or_else(|| read_runtime_dir_pointer(&layout, base.home_dir()));
        Ok(layout)
    }

    pub fn from_path(path: impl Into<PathBuf>) -> Result<Self, HomeError> {
        let base = BaseDirs::new().ok_or(HomeError::MissingUserHome)?;
        Self::from_path_with_user_home(path.into(), base.home_dir())
    }

    pub fn with_runtime_dir(mut self, path: impl Into<PathBuf>) -> Result<Self, HomeError> {
        let base = BaseDirs::new().ok_or(HomeError::MissingUserHome)?;
        self.runtime_dir = parse_runtime_dir(Some(path.into().into_os_string()), base.home_dir())?;
        Ok(self)
    }

    fn from_path_with_user_home(path: PathBuf, user_home: &Path) -> Result<Self, HomeError> {
        let root = absolute(expand_tilde(path, user_home))?;
        Ok(Self {
            root,
            runtime_dir: None,
        })
    }

    pub fn initialize(&self) -> Result<(), HomeError> {
        if self.marker().is_file() && self.daemon_dir().is_dir() && self.groups_dir().is_dir() {
            return Ok(());
        }
        if self.root.exists() && !self.marker().exists() {
            let mut entries = fs::read_dir(&self.root).map_err(|source| self.io(source))?;
            if entries.next().is_some() && !self.is_existing_home() {
                return Err(HomeError::UnmarkedDirectory(self.root.clone()));
            }
        }
        for path in self.layout_dirs() {
            fs::create_dir_all(&path).map_err(|source| self.io(source))?;
        }
        if !self.marker().exists() {
            fs::write(self.marker(), b"CCCC Rust home v1\n").map_err(|source| self.io(source))?;
        }
        Ok(())
    }

    /// The directories a first initialization creates, in order. groups/ comes before
    /// daemon/: `is_existing_home` recognizes a root holding groups/, so a concurrent
    /// first initialization (two setups, or setup and the daemon) only ever finds an
    /// empty root or a recognized one.
    fn layout_dirs(&self) -> [PathBuf; 3] {
        [self.root.clone(), self.groups_dir(), self.daemon_dir()]
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
    #[must_use]
    pub fn runtime_dir(&self) -> Option<&Path> {
        self.runtime_dir.as_deref()
    }
    /// The daemon directory under `CCCC_HOME` itself, unaffected by `CCCC_RUNTIME_DIR`.
    /// Single-instance locking and the active runtime-dir pointer live here so a second
    /// daemon cannot bypass the lock by changing or clearing `CCCC_RUNTIME_DIR`.
    #[must_use]
    pub fn home_daemon_dir(&self) -> PathBuf {
        self.root.join("daemon")
    }
    #[must_use]
    pub fn daemon_lock_path(&self) -> PathBuf {
        self.home_daemon_dir().join("ccccd.lock")
    }
    #[must_use]
    pub fn runtime_dir_pointer_path(&self) -> PathBuf {
        self.home_daemon_dir().join("runtime_dir")
    }
    pub fn write_runtime_dir_pointer(&self) -> std::io::Result<()> {
        let pointer = self.runtime_dir_pointer_path();
        match &self.runtime_dir {
            Some(dir) => {
                fs::create_dir_all(self.home_daemon_dir())?;
                let mut bytes = path_bytes(dir);
                bytes.push(b'\n');
                crate::fs::atomic_write(&pointer, &bytes)
            }
            None => self.clear_runtime_dir_pointer(),
        }
    }
    pub fn clear_runtime_dir_pointer(&self) -> std::io::Result<()> {
        match fs::remove_file(self.runtime_dir_pointer_path()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
    #[must_use]
    pub fn daemon_dir(&self) -> PathBuf {
        self.runtime_dir
            .clone()
            .unwrap_or_else(|| self.home_daemon_dir())
    }
    /// Durable state directory under `CCCC_HOME` itself, unaffected by `CCCC_RUNTIME_DIR`.
    #[must_use]
    pub fn state_dir(&self) -> PathBuf {
        self.root.join("state")
    }
    /// Durable Voice Analyst session receipt path under `$CCCC_HOME/state/`.
    #[must_use]
    pub fn voice_analyst_state_path(&self) -> PathBuf {
        self.state_dir().join(VOICE_ANALYST_STATE_FILE)
    }
    /// Legacy Voice Analyst receipt locations under `daemon_dir()` (and
    /// `home_daemon_dir()` when `CCCC_RUNTIME_DIR` redirects `daemon_dir()`).
    #[must_use]
    pub fn legacy_voice_analyst_state_paths(&self) -> Vec<PathBuf> {
        let mut paths = vec![self.daemon_dir().join(VOICE_ANALYST_STATE_FILE)];
        let home_legacy = self.home_daemon_dir().join(VOICE_ANALYST_STATE_FILE);
        if home_legacy != paths[0] {
            paths.push(home_legacy);
        }
        paths
    }
    /// Path to read Voice Analyst session state from: prefers the durable path
    /// under `$CCCC_HOME/state/`, falling back to legacy `daemon_dir()` paths
    /// if the durable file does not exist yet. Never deletes legacy files.
    #[must_use]
    pub fn read_voice_analyst_state_path(&self) -> PathBuf {
        let durable = self.voice_analyst_state_path();
        if durable.exists() {
            return durable;
        }
        for legacy in self.legacy_voice_analyst_state_paths() {
            if legacy.exists() {
                return legacy;
            }
        }
        durable
    }
    #[must_use]
    pub fn groups_dir(&self) -> PathBuf {
        self.root.join("groups")
    }
    #[must_use]
    pub fn registry_path(&self) -> PathBuf {
        self.root.join("registry.json")
    }
    #[must_use]
    pub fn marker(&self) -> PathBuf {
        self.root.join(MARKER)
    }

    fn is_existing_home(&self) -> bool {
        self.root.join(".initialized").is_file()
            || self.registry_path().is_file()
            || self.groups_dir().is_dir()
    }

    fn io(&self, source: std::io::Error) -> HomeError {
        HomeError::Io {
            path: self.root.clone(),
            source,
        }
    }
}

fn expand_tilde(path: PathBuf, user_home: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if raw == "~" {
        return user_home.to_path_buf();
    }
    raw.strip_prefix("~/")
        .map_or(path.clone(), |tail| user_home.join(tail))
}

fn absolute(path: PathBuf) -> Result<PathBuf, HomeError> {
    if path.is_absolute() {
        return Ok(path);
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(path))
        .map_err(|source| HomeError::Io {
            path: PathBuf::from("."),
            source,
        })
}

fn parse_runtime_dir(
    raw: Option<std::ffi::OsString>,
    user_home: &Path,
) -> Result<Option<PathBuf>, HomeError> {
    let Some(value) = raw else {
        return Ok(None);
    };
    if value.is_empty() {
        return Ok(None);
    }
    let candidate = match value.to_str() {
        Some(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            PathBuf::from(trimmed)
        }
        None => PathBuf::from(value),
    };
    let resolved = absolute(expand_tilde(candidate, user_home))?;
    Ok(Some(resolved.components().collect()))
}

fn path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().as_bytes().to_vec()
    }
}

fn read_runtime_dir_pointer(layout: &HomeLayout, user_home: &Path) -> Option<PathBuf> {
    let raw = fs::read(layout.runtime_dir_pointer_path()).ok()?;
    let trimmed = raw
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .zip(raw.iter().rposition(|byte| !byte.is_ascii_whitespace()))
        .map(|(start, end)| &raw[start..=end])?;
    let os = {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            std::ffi::OsStr::from_bytes(trimmed).to_os_string()
        }
        #[cfg(not(unix))]
        {
            std::ffi::OsString::from(std::str::from_utf8(trimmed).ok()?)
        }
    };
    let dir = parse_runtime_dir(Some(os), user_home).ok().flatten()?;
    if dir.is_dir() && (dir.join("ccccd.addr.json").exists() || dir.join("ccccd.sock").exists()) {
        Some(dir)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adopts_existing_python_home_without_changing_existing_data() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join(".cccc");
        fs::create_dir_all(&root).expect("home");
        fs::write(root.join(".initialized"), "python home\n").expect("legacy marker");
        fs::write(root.join("existing-data"), "keep me\n").expect("existing data");

        let home = HomeLayout::from_path_with_user_home(root.clone(), temp.path()).expect("layout");
        home.initialize().expect("initialize");

        assert_eq!(
            fs::read_to_string(root.join("existing-data")).expect("existing data"),
            "keep me\n"
        );
        assert!(root.join(MARKER).is_file());
    }

    #[test]
    fn every_step_of_a_first_initialization_is_accepted_by_a_concurrent_one() {
        let temp = tempfile::tempdir().expect("tempdir");
        for steps in 1..=3 {
            let root = temp.path().join(format!("rust-home-{steps}"));
            let home = HomeLayout::from_path(&root).expect("layout");
            for path in &home.layout_dirs()[..steps] {
                fs::create_dir_all(path).expect("partial layout");
            }
            home.initialize()
                .unwrap_or_else(|error| panic!("after {steps} of the steps: {error}"));
            assert!(root.join(MARKER).is_file());
        }
    }

    #[test]
    fn marks_new_home_and_reopens_it() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("rust-home");
        let home = HomeLayout::from_path(&root).expect("layout");
        home.initialize().expect("initialize");
        assert!(root.join(MARKER).is_file());
        home.initialize().expect("reopen marked home");
    }

    #[test]
    fn only_a_context_variables_own_unresolved_placeholder_counts_as_unset() {
        use std::ffi::OsString;
        let value = |text: &str| Some(OsString::from(text));
        for placeholder in ["${env:CCCC_HOME}", "$CCCC_HOME"] {
            assert_eq!(
                without_own_placeholder("CCCC_HOME", value(placeholder)),
                None
            );
        }
        assert_eq!(without_own_placeholder("CCCC_HOME", None), None);
        for kept in [
            "/srv/cccc",
            "",
            "${env:CCCC_GROUP_ID}",
            "${env:CCCC_HOME}/x",
            "$CCCC_GROUP_ID",
            "./$CCCC_HOME",
            "/tmp/$CCCC_HOME",
            "$CCCC_HOME ",
            "${CCCC_HOME:-$CCCC_HOME}",
        ] {
            assert_eq!(
                without_own_placeholder("CCCC_HOME", value(kept)),
                value(kept)
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            for bytes in [&b"/srv/\xffhome"[..], &b"$CCCC_HOME\xff"[..]] {
                let path = OsString::from_vec(bytes.to_vec());
                assert_eq!(
                    without_own_placeholder("CCCC_HOME", Some(path.clone())),
                    Some(path)
                );
            }
        }
    }

    #[test]
    fn refuses_non_empty_unmarked_directory() {
        let temp = tempfile::tempdir().expect("tempdir");
        std::fs::write(temp.path().join("existing"), "data").expect("fixture");
        let home = HomeLayout::from_path(temp.path()).expect("layout");
        assert!(matches!(
            home.initialize(),
            Err(HomeError::UnmarkedDirectory(_))
        ));
    }

    #[test]
    fn runtime_dir_unset_empty_or_whitespace_falls_back_to_home_daemon() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("home");
        assert_eq!(parse_runtime_dir(None, temp.path()).expect("none"), None);
        for blank in ["", "   ", "\t\n"] {
            assert_eq!(
                parse_runtime_dir(Some(blank.into()), temp.path()).expect("blank"),
                None
            );
            let home = HomeLayout::from_path(&root)
                .expect("home")
                .with_runtime_dir(blank)
                .expect("blank runtime dir");
            assert_eq!(home.runtime_dir(), None);
            assert_eq!(home.daemon_dir(), root.join("daemon"));
        }
    }

    #[test]
    fn runtime_dir_redirects_daemon_dir_and_keeps_durable_state_under_home() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("home");
        let runtime = temp.path().join("runtime");
        let with_slash = format!("{}/", runtime.display());
        let home = HomeLayout::from_path(&root)
            .expect("home")
            .with_runtime_dir(with_slash)
            .expect("runtime dir with trailing slash");
        assert_eq!(home.runtime_dir(), Some(runtime.as_path()));
        assert_eq!(home.daemon_dir(), runtime);
        assert_eq!(home.groups_dir(), root.join("groups"));
        assert_eq!(home.registry_path(), root.join("registry.json"));
        assert_eq!(home.marker(), root.join(MARKER));
        home.initialize().expect("initialize");
        assert!(runtime.is_dir());
        assert!(root.join("groups").is_dir());
        assert!(root.join(MARKER).is_file());
        assert!(!root.join("daemon").exists());
        assert_eq!(home.home_daemon_dir(), root.join("daemon"));
        assert_eq!(home.daemon_lock_path(), root.join("daemon/ccccd.lock"));
        assert_eq!(
            home.runtime_dir_pointer_path(),
            root.join("daemon/runtime_dir")
        );
    }

    #[test]
    fn runtime_dir_pointer_enables_discovery_and_ignores_stale_targets() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("home");
        let runtime = temp.path().join("runtime");
        fs::create_dir_all(&runtime).expect("runtime dir");

        let with_runtime = HomeLayout::from_path(&root)
            .expect("home")
            .with_runtime_dir(&runtime)
            .expect("runtime dir");
        with_runtime.write_runtime_dir_pointer().expect("write");
        assert!(with_runtime.runtime_dir_pointer_path().is_file());

        // Directory exists but has no endpoint files -> treated as stale.
        assert_eq!(read_runtime_dir_pointer(&with_runtime, temp.path()), None);

        // Once a socket or address file is present, pointer resolves cleanly.
        fs::write(runtime.join("ccccd.addr.json"), "{}").expect("addr");
        assert_eq!(
            read_runtime_dir_pointer(&with_runtime, temp.path()),
            Some(runtime.clone())
        );

        // Clearing pointer removes it cleanly and is idempotent.
        with_runtime.clear_runtime_dir_pointer().expect("clear");
        assert!(!with_runtime.runtime_dir_pointer_path().exists());
        with_runtime
            .clear_runtime_dir_pointer()
            .expect("clear again");

        // Writing with no runtime_dir removes any stale pointer left behind.
        with_runtime.write_runtime_dir_pointer().expect("rewrite");
        let default_home = HomeLayout::from_path(&root).expect("default home");
        default_home
            .write_runtime_dir_pointer()
            .expect("clear stale via default");
        assert!(!default_home.runtime_dir_pointer_path().exists());

        // Missing target directory is treated as stale.
        let missing = temp.path().join("deleted-runtime");
        let stale = HomeLayout::from_path(&root)
            .expect("home")
            .with_runtime_dir(&missing)
            .expect("missing runtime");
        stale.write_runtime_dir_pointer().expect("write stale");
        assert_eq!(read_runtime_dir_pointer(&stale, temp.path()), None);
    }

    #[test]
    fn voice_analyst_state_uses_durable_home_and_falls_back_to_legacy() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("home");
        let runtime = temp.path().join("runtime");

        let default_home = HomeLayout::from_path(&root).expect("default home");
        assert_eq!(default_home.state_dir(), root.join("state"));
        assert_eq!(
            default_home.voice_analyst_state_path(),
            root.join("state").join(VOICE_ANALYST_STATE_FILE)
        );
        assert_eq!(
            default_home.legacy_voice_analyst_state_paths(),
            vec![root.join("daemon").join(VOICE_ANALYST_STATE_FILE)]
        );

        let redirected = HomeLayout::from_path(&root)
            .expect("home")
            .with_runtime_dir(&runtime)
            .expect("runtime dir");
        let durable = redirected.voice_analyst_state_path();
        assert_eq!(durable, root.join("state").join(VOICE_ANALYST_STATE_FILE));
        assert!(!durable.starts_with(&runtime));
        assert_eq!(
            redirected.legacy_voice_analyst_state_paths(),
            vec![
                runtime.join(VOICE_ANALYST_STATE_FILE),
                root.join("daemon").join(VOICE_ANALYST_STATE_FILE),
            ]
        );

        // When nothing exists, read path defaults to durable location.
        assert_eq!(redirected.read_voice_analyst_state_path(), durable);

        // Legacy file in home_daemon_dir is read when durable and runtime legacy are missing.
        let home_legacy = root.join("daemon").join(VOICE_ANALYST_STATE_FILE);
        fs::create_dir_all(home_legacy.parent().expect("parent")).expect("mkdir");
        fs::write(&home_legacy, b"{\"thread_id\":\"home-legacy\"}").expect("write home legacy");
        assert_eq!(redirected.read_voice_analyst_state_path(), home_legacy);

        // Legacy file in redirected daemon_dir takes precedence over home_daemon_dir when durable is missing.
        let runtime_legacy = runtime.join(VOICE_ANALYST_STATE_FILE);
        fs::create_dir_all(&runtime).expect("mkdir runtime");
        fs::write(&runtime_legacy, b"{\"thread_id\":\"runtime-legacy\"}")
            .expect("write runtime legacy");
        assert_eq!(redirected.read_voice_analyst_state_path(), runtime_legacy);

        // Durable file always wins, and legacy files remain untouched on disk.
        fs::create_dir_all(durable.parent().expect("durable parent")).expect("mkdir state");
        fs::write(&durable, b"{\"thread_id\":\"durable\"}").expect("write durable");
        assert_eq!(redirected.read_voice_analyst_state_path(), durable);
        assert!(home_legacy.is_file());
        assert!(runtime_legacy.is_file());
    }
}
