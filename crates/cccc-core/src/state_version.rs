use serde_json::{Map, Value};
use std::io;
use std::path::Path;

pub(crate) const MAX_REGISTRY_VERSION: u8 = 1;
pub(crate) const MAX_CONTEXT_VERSION: u8 = 3;

pub(crate) fn check_max_version(path: &Path, found: u64, max_supported: u8) -> io::Result<()> {
    if found > u64::from(max_supported) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "unsupported state version in {}: found version {found}, highest supported version is {max_supported}",
                path.display()
            ),
        ));
    }
    Ok(())
}

pub(crate) fn check_optional_map_version(
    path: &Path,
    map: &Map<String, Value>,
    max_supported: u8,
) -> io::Result<()> {
    let Some(value) = map.get("v") else {
        return Ok(());
    };
    let found = value.as_u64().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "invalid state version in {}: expected non-negative integer for `v`",
                path.display()
            ),
        )
    })?;
    check_max_version(path, found, max_supported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn check_max_version_accepts_current_and_older_versions() {
        let path = Path::new("state.json");
        assert!(check_max_version(path, 0, 1).is_ok());
        assert!(check_max_version(path, 1, 1).is_ok());
        assert!(check_max_version(path, 3, 3).is_ok());
    }

    #[test]
    fn check_max_version_rejects_newer_versions_with_details() {
        let path = Path::new("registry.json");
        let error = check_max_version(path, 2, 1).expect_err("newer version must fail");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        let message = error.to_string();
        assert!(message.contains("registry.json"), "{message}");
        assert!(message.contains("found version 2"), "{message}");
        assert!(
            message.contains("highest supported version is 1"),
            "{message}"
        );
    }

    #[test]
    fn check_optional_map_version_handles_missing_valid_invalid_and_newer() {
        let path = Path::new("context.yaml");
        let empty = Map::new();
        assert!(check_optional_map_version(path, &empty, 3).is_ok());

        let current = json!({"v": 3}).as_object().cloned().expect("object");
        assert!(check_optional_map_version(path, &current, 3).is_ok());

        let newer = json!({"v": 4}).as_object().cloned().expect("object");
        let error = check_optional_map_version(path, &newer, 3).expect_err("newer version");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("found version 4"));

        let invalid = json!({"v": "4"}).as_object().cloned().expect("object");
        let error = check_optional_map_version(path, &invalid, 3).expect_err("non-integer version");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
