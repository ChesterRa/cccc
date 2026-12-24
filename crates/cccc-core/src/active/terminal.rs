//! A Group shell's CLI selection. Processes that outlive the shell (such as
//! tmux) keep using the old selection without affecting a replacement shell.
use crate::{GroupStore, HomeLayout, group::validate_group_id};
use cccc_contracts::group_terminal::CLI_SELECTION_ENV;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

pub struct Selection {
    owner: String,
    path: PathBuf,
}

// A login script may spell the daemon's home differently (for example,
// through a symlink). Only switching homes should restore the shared default.
fn same_home(root: &Path, recorded: &[u8]) -> io::Result<bool> {
    if root.as_os_str().as_encoded_bytes() == recorded {
        return Ok(true);
    }
    #[cfg(unix)]
    let recorded = {
        use std::os::unix::ffi::OsStrExt;
        OsStr::from_bytes(recorded)
    };
    #[cfg(not(unix))]
    let recorded = std::str::from_utf8(recorded).map_err(io::Error::other)?;
    match same_file::is_same_file(root, recorded) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        result => result,
    }
}

impl Selection {
    pub fn from_env(home: &HomeLayout) -> io::Result<Option<Self>> {
        let Some(marker) = std::env::var_os(CLI_SELECTION_ENV) else {
            return Ok(None);
        };
        Self::parse(home, &marker)
    }

    fn parse(home: &HomeLayout, marker: &OsStr) -> io::Result<Option<Self>> {
        let invalid = || io::Error::other("invalid Group terminal selection");
        // Split only the two ASCII fields. The home may contain colons (a
        // drive letter on Windows) or bytes that are not valid UTF-8.
        let mut fields = marker.as_encoded_bytes().splitn(3, |b| *b == b':');
        let id = fields.next().ok_or_else(invalid)?;
        let generation = fields.next().ok_or_else(invalid)?;
        if !same_home(home.root(), fields.next().ok_or_else(invalid)?)? {
            return Ok(None);
        }
        let id = std::str::from_utf8(id).map_err(|_| invalid())?;
        if generation.len() != 32 || !generation.iter().all(u8::is_ascii_hexdigit) {
            return Err(invalid());
        }
        let generation = std::str::from_utf8(generation).map_err(|_| invalid())?;
        let state = GroupStore::state_dir_at(home, id)?;
        // Only the daemon creates Group storage. Never recreate a Group
        // that was deleted or reset while this process was still running.
        if !state.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "This shell was opened from Group {id}, which no longer exists. Open a terminal in another Group, or unset CCCC_CLI_TERMINAL to use the shared default."
                ),
            ));
        }
        Ok(Some(Self {
            owner: id.to_owned(),
            path: state.join("pty").join(generation),
        }))
    }

    pub fn current(&self) -> io::Result<String> {
        match std::fs::read_to_string(&self.path) {
            Ok(id) => {
                validate_group_id(&id)?;
                Ok(id)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(self.owner.clone()),
            Err(error) => Err(error),
        }
    }

    pub fn set(&self, group_id: &str) -> io::Result<()> {
        validate_group_id(group_id)?;
        let parent = self.path.parent().expect("selection directory");
        match std::fs::create_dir(parent) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error),
        }
        crate::fs::replace_file(parent, &self.path, group_id.as_bytes(), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_selection_is_local_to_its_home_owner_and_generation() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(dir.path().join("data")).expect("home");
        let other = HomeLayout::from_path(dir.path().join("other")).expect("other");
        let store = GroupStore::new(home.clone()).expect("store");
        let owner = store.create("A", "").expect("group").group_id;
        let generation = "0123456789abcdef0123456789abcdef";
        let marker = |id: &str, gen_id: &str| format!("{id}:{gen_id}:{}", home.root().display());
        assert!(Selection::parse(&home, marker("../a", generation).as_ref()).is_err());
        for bad in ["..", "", "1234", "0123456789abcdef0123456789abcde/"] {
            assert!(Selection::parse(&home, marker(&owner, bad).as_ref()).is_err());
        }
        let tag = marker(&owner, generation);
        other.initialize().expect("another existing home");
        assert!(
            Selection::parse(&other, tag.as_ref())
                .expect("foreign home")
                .is_none()
        );
        let slot = Selection::parse(&home, tag.as_ref())
            .expect("parse")
            .expect("ours");
        assert_eq!(slot.current().expect("initial"), owner);
        assert!(!slot.path.exists());
        slot.set("g_new").expect("select");
        assert_eq!(slot.current().expect("selected"), "g_new");
        std::fs::write(&slot.path, "").expect("bad entry");
        assert!(slot.current().is_err());
        let group_dir = store.group_dir(&owner).expect("owner directory");
        std::fs::remove_dir_all(&group_dir).expect("remove");
        assert!(slot.set("g_new").is_err());
        assert!(Selection::parse(&home, tag.as_ref()).is_err());
        assert!(!group_dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_the_same_home_keeps_the_selection_even_for_non_utf8_paths() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let data = dir.path().join(OsStr::from_bytes(b"data:\xff"));
        let alias = dir.path().join("alias");
        std::fs::create_dir(&data).expect("home");
        std::os::unix::fs::symlink(&data, &alias).expect("alias");
        assert!(same_home(&alias, data.as_os_str().as_bytes()).expect("same directory"));
        std::fs::remove_file(&alias).expect("remove alias");
        assert!(!same_home(&data, alias.as_os_str().as_bytes()).expect("missing directory"));
        std::os::unix::fs::symlink(&alias, &alias).expect("loop");
        assert!(same_home(&data, alias.as_os_str().as_bytes()).is_err());
    }
}
