use super::operation::{
    Operation,
    Policy::{GlobalWrite, Read, Write},
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cccc_contracts::DaemonRequest;
use cccc_core::HomeLayout;
use cccc_core::group_copy;
use serde_json::json;
use std::fs;
use uuid::Uuid;

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "group_copy_export" => Operation::new(Read, |home, request| export(home, request, false)),
        "group_copy_export_file" => {
            Operation::new(Write, |home, request| export(home, request, true))
        }
        "group_copy_preview_import" => Operation::new(Read, preview),
        "group_copy_import" => Operation::new(GlobalWrite, import),
        _ => return None,
    })
}

fn export(home: &HomeLayout, request: &DaemonRequest, to_file: bool) -> OpResult {
    let group_id = required_arg(request, "group_id")?;
    let (bytes, manifest, filename) =
        group_copy::export(&store(home)?, &group_id).map_err(OpError::io)?;
    if !to_file {
        return object(json!({
            "package_b64":STANDARD.encode(bytes),
            "filename":filename,
            "manifest":manifest
        }));
    }
    let directory = home.root().join("tmp/group-copy-export");
    fs::create_dir_all(&directory).map_err(OpError::io)?;
    let path = directory.join(format!("{}.zip", Uuid::new_v4().simple()));
    cccc_core::fs::atomic_write(&path, &bytes).map_err(OpError::io)?;
    object(json!({
        "package_path":path,
        "package_size_bytes":bytes.len(),
        "filename":filename,
        "manifest":manifest
    }))
}

fn preview(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let bytes = package_bytes(home, request)?;
    let preview = group_copy::preview(&store(home)?, &bytes).map_err(OpError::invalid)?;
    object(json!({"preview":preview}))
}

fn import(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    import_with_live_check(home, request, |group_id| group_is_live(home, group_id))
}

fn import_with_live_check(
    home: &HomeLayout,
    request: &DaemonRequest,
    is_live: impl Fn(&str) -> bool,
) -> OpResult {
    let preserve_identity = match request.args.get("preserve_identity") {
        None => false,
        Some(serde_json::Value::Bool(value)) => *value,
        Some(_) => return Err(OpError::invalid("preserve_identity must be a boolean")),
    };
    let bytes = package_bytes(home, request)?;
    let group_store = store(home)?;
    if preserve_identity {
        let inspected = group_copy::preview(&group_store, &bytes).map_err(OpError::invalid)?;
        if is_live(&inspected.source_group_id) {
            return Err(OpError::new(
                "group_already_live",
                format!(
                    "cannot preserve identity: group {} is already live on the daemon",
                    inspected.source_group_id
                ),
            ));
        }
    }
    let result = group_copy::import_with_options(
        &group_store,
        &bytes,
        &string_arg(request, "workspace_root").unwrap_or_default(),
        &string_arg(request, "title").unwrap_or_default(),
        group_copy::ImportOptions { preserve_identity },
    )
    .map_err(|error| {
        if preserve_identity && error.kind() == std::io::ErrorKind::AlreadyExists {
            OpError::new("group_already_exists", error.to_string())
        } else {
            OpError::invalid(error)
        }
    })?;
    object(result)
}

fn group_is_live(home: &HomeLayout, group_id: &str) -> bool {
    crate::session_owner::recovery_groups()
        .iter()
        .any(|id| id == group_id)
        || store(home)
            .ok()
            .and_then(|s| s.load(group_id).ok())
            .is_some_and(|doc| doc.running)
}

fn package_bytes(home: &HomeLayout, request: &DaemonRequest) -> Result<Vec<u8>, OpError> {
    let encoded = string_arg(request, "package_b64").unwrap_or_default();
    let package_path = string_arg(request, "package_path").unwrap_or_default();
    if encoded.is_empty() == package_path.is_empty() {
        return Err(OpError::new(
            "invalid_args",
            "exactly one of package_b64 or package_path is required",
        ));
    }
    if !encoded.is_empty() {
        return STANDARD.decode(encoded).map_err(OpError::invalid);
    }
    let path = std::path::Path::new(&package_path)
        .canonicalize()
        .map_err(OpError::io)?;
    let tmp = home
        .root()
        .join("tmp")
        .canonicalize()
        .map_err(OpError::io)?;
    if !path.starts_with(tmp) || !path.is_file() {
        return Err(OpError::new(
            "invalid_args",
            "package_path must be a staged file under CCCC_HOME/tmp",
        ));
    }
    if fs::metadata(&path).map_err(OpError::io)?.len() > group_copy::MAX_PACKAGE_BYTES as u64 {
        return Err(OpError::new(
            "invalid_args",
            "group copy package exceeds 1 GiB",
        ));
    }
    fs::read(path).map_err(OpError::io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn staged_package_is_size_checked_before_reading() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("initialize");
        let path = home.root().join("tmp/oversized.zip");
        fs::create_dir_all(path.parent().expect("tmp directory")).expect("create tmp");
        let file = File::create(&path).expect("file");
        file.set_len(group_copy::MAX_PACKAGE_BYTES as u64 + 1)
            .expect("sparse file");
        let request = DaemonRequest {
            v: 1,
            op: "group_copy_import".into(),
            args: serde_json::from_value(json!({"package_path": path})).expect("args"),
        };

        let error = package_bytes(&home, &request).expect_err("oversized package");
        assert_eq!(error.code, "invalid_args");
        assert!(error.message.contains("1 GiB"));
    }

    fn export_fixture(home: &HomeLayout, title: &str) -> (String, String) {
        let store = crate::dispatch::store(home).expect("store");
        let group = store.create(title, "").expect("group");
        let (bytes, _, _) = group_copy::export(&store, &group.group_id).expect("export");
        (group.group_id, STANDARD.encode(bytes))
    }

    #[test]
    fn preserve_identity_refuses_live_group_on_daemon() {
        let source_tmp = tempfile::tempdir().expect("source tmp");
        let source_home = HomeLayout::from_path(source_tmp.path().join("home")).expect("home");
        source_home.initialize().expect("init");
        let (group_id, package_b64) = export_fixture(&source_home, "Live Group");

        let target_tmp = tempfile::tempdir().expect("target tmp");
        let target_home = HomeLayout::from_path(target_tmp.path().join("home")).expect("home");
        target_home.initialize().expect("init");
        let request = DaemonRequest {
            v: 1,
            op: "group_copy_import".into(),
            args: serde_json::from_value(json!({
                "package_b64": package_b64,
                "preserve_identity": true,
            }))
            .expect("args"),
        };

        let error = import_with_live_check(&target_home, &request, |id| id == group_id)
            .expect_err("live group must be refused");
        assert_eq!(error.code, "group_already_live");
        assert!(error.message.contains(&group_id));
        assert!(
            crate::dispatch::store(&target_home)
                .expect("store")
                .list()
                .expect("list")
                .is_empty()
        );
    }

    #[test]
    fn preserve_identity_refuses_registered_group_and_default_allocates_new_id() {
        let tmp = tempfile::tempdir().expect("tmp");
        let home = HomeLayout::from_path(tmp.path().join("home")).expect("home");
        home.initialize().expect("init");
        let (group_id, package_b64) = export_fixture(&home, "Registered");

        let preserve_request = DaemonRequest {
            v: 1,
            op: "group_copy_import".into(),
            args: serde_json::from_value(json!({
                "package_b64": package_b64,
                "preserve_identity": true,
            }))
            .expect("args"),
        };
        let error = import_with_live_check(&home, &preserve_request, |_| false)
            .expect_err("registered group must be refused");
        assert_eq!(error.code, "group_already_exists");
        assert!(error.message.contains(&group_id));

        let default_request = DaemonRequest {
            v: 1,
            op: "group_copy_import".into(),
            args: serde_json::from_value(json!({ "package_b64": package_b64 })).expect("args"),
        };
        let result = import_with_live_check(&home, &default_request, |_| false)
            .expect("default import succeeds with new id");
        assert_ne!(result["group_id"], json!(group_id));
        assert_eq!(result["group_id_conflict"], json!(true));
    }

    #[test]
    fn preserve_identity_rejects_non_boolean_argument() {
        let tmp = tempfile::tempdir().expect("tmp");
        let home = HomeLayout::from_path(tmp.path().join("home")).expect("home");
        home.initialize().expect("init");
        let request = DaemonRequest {
            v: 1,
            op: "group_copy_import".into(),
            args: serde_json::from_value(json!({
                "package_b64": "",
                "preserve_identity": "yes",
            }))
            .expect("args"),
        };
        let error =
            import_with_live_check(&home, &request, |_| false).expect_err("non-bool rejected");
        assert_eq!(error.code, "invalid_args");
    }
}
