use cccc_contracts::utc_now;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;

use crate::fs::{read_json, with_exclusive_lock, write_json_committed, write_json_committed_with};
use crate::home::HomeLayout;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupMeta {
    pub group_id: String,
    pub title: String,
    #[serde(default)]
    pub topic: String,
    pub path: String,
    #[serde(default)]
    pub default_scope_key: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Registry {
    pub v: u8,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub groups: BTreeMap<String, GroupMeta>,
    #[serde(default)]
    pub defaults: BTreeMap<String, String>,
    #[serde(skip)]
    home: Option<HomeLayout>,
}

impl Registry {
    #[must_use]
    pub fn empty(home: HomeLayout) -> Self {
        let now = utc_now();
        Self {
            v: 1,
            created_at: now.clone(),
            updated_at: now,
            groups: BTreeMap::new(),
            defaults: BTreeMap::new(),
            home: Some(home),
        }
    }

    pub fn load(home: &HomeLayout) -> io::Result<Self> {
        home.initialize().map_err(io::Error::other)?;
        let path = home.registry_path();
        if path.exists() {
            return Self::load_unlocked(home);
        }
        with_exclusive_lock(&registry_lock_path(home), || {
            if path.exists() {
                Self::load_unlocked(home)
            } else {
                let registry = Self::empty(home.clone());
                registry.save_unlocked()?;
                Ok(registry)
            }
        })
    }

    pub fn mutate<T>(
        home: &HomeLayout,
        change: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        Self::mutate_with_writer(home, change, write_json_committed)
    }

    pub(crate) fn mutate_with_writer<T>(
        home: &HomeLayout,
        change: impl FnOnce(&mut Self) -> io::Result<T>,
        write: impl FnOnce(&std::path::Path, &Self) -> io::Result<()>,
    ) -> io::Result<T> {
        home.initialize().map_err(io::Error::other)?;
        with_exclusive_lock(&registry_lock_path(home), || {
            let mut registry = if home.registry_path().exists() {
                Self::load_unlocked(home)?
            } else {
                Self::empty(home.clone())
            };
            let result = change(&mut registry)?;
            registry.updated_at = utc_now();
            registry.save_unlocked_with(write)?;
            Ok(result)
        })
    }

    fn load_unlocked(home: &HomeLayout) -> io::Result<Self> {
        let path = home.registry_path();
        let mut registry: Self = match read_json(&path) {
            Ok(registry) => registry,
            Err(error) => {
                if let Ok(Value::Object(map)) = read_json::<Value>(&path) {
                    crate::state_version::check_optional_map_version(
                        &path,
                        &map,
                        crate::state_version::MAX_REGISTRY_VERSION,
                    )?;
                }
                return Err(error);
            }
        };
        crate::state_version::check_max_version(
            &path,
            u64::from(registry.v),
            crate::state_version::MAX_REGISTRY_VERSION,
        )?;
        registry.home = Some(home.clone());
        Ok(registry)
    }

    fn save_unlocked(&self) -> io::Result<()> {
        self.save_unlocked_with(write_json_committed)
    }

    fn save_unlocked_with(
        &self,
        write: impl FnOnce(&std::path::Path, &Self) -> io::Result<()>,
    ) -> io::Result<()> {
        let home = self
            .home
            .as_ref()
            .ok_or_else(|| io::Error::other("registry has no home"))?;
        let mut stored = self.clone();
        stored.updated_at = utc_now();
        stored.home = None;
        write_json_committed_with(&home.registry_path(), &stored, write)
    }
}

fn registry_lock_path(home: &HomeLayout) -> std::path::PathBuf {
    home.root().join("registry.json.lock")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::write_json;

    #[test]
    fn committed_registry_replace_survives_a_trailing_sync_error() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        Registry::load(&home).expect("initialize");
        let result = Registry::mutate_with_writer(
            &home,
            |registry| {
                registry.defaults.insert("scope".into(), "g_test".into());
                Ok(())
            },
            |path, value| {
                write_json(path, value)?;
                Err(io::Error::other("injected sync_dir failure"))
            },
        );
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(
            Registry::load(&home).expect("registry").defaults["scope"],
            "g_test"
        );
    }

    #[test]
    fn rejects_newer_registry_version_on_load_and_mutate() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let mut registry = Registry::load(&home).expect("initialize");
        registry.v = crate::state_version::MAX_REGISTRY_VERSION + 1;
        write_json(&home.registry_path(), &registry).expect("write newer registry");
        let original = std::fs::read(home.registry_path()).expect("original bytes");

        let load_err = Registry::load(&home).expect_err("newer registry version must fail");
        assert_eq!(load_err.kind(), io::ErrorKind::InvalidData);
        let msg = load_err.to_string();
        assert!(msg.contains("registry.json"), "{msg}");
        assert!(msg.contains("found version 2"), "{msg}");
        assert!(msg.contains("highest supported version is 1"), "{msg}");

        let mutate_err = Registry::mutate(&home, |reg| {
            reg.defaults.insert("scope".into(), "g_test".into());
            Ok(())
        })
        .expect_err("mutating newer registry version must fail");
        assert_eq!(mutate_err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            std::fs::read(home.registry_path()).expect("preserved bytes"),
            original
        );
    }

    #[test]
    fn rejects_newer_registry_version_with_incompatible_schema() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        std::fs::write(home.registry_path(), r#"{"v": 999, "future_schema": true}"#)
            .expect("write future registry");

        let error = Registry::load(&home).expect_err("future schema must fail on version");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        let msg = error.to_string();
        assert!(msg.contains("registry.json"), "{msg}");
        assert!(msg.contains("found version 999"), "{msg}");
        assert!(msg.contains("highest supported version is 1"), "{msg}");
    }

    #[test]
    fn accepts_current_and_older_registry_versions() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let mut registry = Registry::load(&home).expect("initialize");
        for version in [0u8, 1u8] {
            registry.v = version;
            write_json(&home.registry_path(), &registry).expect("write registry");
            let loaded = Registry::load(&home).expect("supported version loads");
            assert_eq!(loaded.v, version);
        }
    }
}
