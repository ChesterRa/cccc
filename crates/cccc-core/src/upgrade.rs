use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::EntryType;
use thiserror::Error;

use crate::HomeLayout;

pub const DEFAULT_UPGRADE_REPO: &str = "ChesterRa/cccc";
pub const SHA256SUMS_ASSET_NAME: &str = "SHA256SUMS";

#[derive(Debug, Error)]
pub enum UpgradeError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("malformed SHA256SUMS line {line_number}: {detail}")]
    MalformedChecksumLine { line_number: usize, detail: String },
    #[error("missing SHA-256 checksum for asset `{asset}` in SHA256SUMS")]
    MissingChecksum { asset: String },
    #[error("SHA-256 mismatch for asset `{asset}`: expected {expected}, got {actual}")]
    ChecksumMismatch {
        asset: String,
        expected: String,
        actual: String,
    },
    #[error("unsupported platform for native upgrade: os={os}, arch={arch}")]
    UnsupportedPlatform { os: String, arch: String },
    #[error("invalid version string: `{0}`")]
    InvalidVersion(String),
    #[error("unsupported archive format for asset `{0}`")]
    UnsupportedArchive(String),
    #[error("unsafe archive entry `{entry}`: {reason}")]
    UnsafeArchiveEntry { entry: String, reason: String },
    #[error("archive `{asset}` does not contain expected binary `{expected}`")]
    BinaryNotFoundInArchive { asset: String, expected: String },
    #[error("extracted binary from `{asset}` is empty")]
    EmptyBinary { asset: String },
    #[error("invalid upgrade channel `{0}` (expected `stable` or `rc`)")]
    InvalidChannel(String),
    #[error("no matching release found for {criteria}")]
    NoMatchingRelease { criteria: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradePaths {
    pub root: PathBuf,
    pub lock_file: PathBuf,
    pub hold_file: PathBuf,
    pub recovery_hold_file: PathBuf,
    pub rollback_latch_file: PathBuf,
    pub last_record_file: PathBuf,
    pub backup_dir: PathBuf,
}

impl UpgradePaths {
    #[must_use]
    pub fn from_home(home: &HomeLayout) -> Self {
        Self::from_root(home.root().join("upgrade"))
    }

    #[must_use]
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            lock_file: root.join("upgrade.lock"),
            hold_file: root.join("hold"),
            recovery_hold_file: root.join("recovery-hold.json"),
            rollback_latch_file: root.join("rollback-latch.json"),
            last_record_file: root.join("last.json"),
            backup_dir: root.join("backup"),
            root,
        }
    }

    pub fn ensure_dirs(&self) -> io::Result<()> {
        fs::create_dir_all(&self.root)?;
        fs::create_dir_all(&self.backup_dir)?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldState {
    pub reason: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackLatch {
    pub reason: String,
    pub created_at: String,
    pub attempt_id: String,
    pub from_version: String,
    pub failed_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeRecord {
    pub attempt_id: String,
    pub timestamp: String,
    pub mode: String,
    pub status: String,
    pub from_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_pid: Option<u32>,
    #[serde(default)]
    pub preserved_agents: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub systemd_unit: Option<String>,
    #[serde(default)]
    pub cancelled_jobs: Vec<String>,
}

/// Atomically writes `data` to `path` using a temporary file in the same
/// directory, `sync_all` on the file, `rename`, and parent-directory `sync_all`
/// on Unix.
pub fn write_atomic_fsync(path: &Path, data: &[u8]) -> io::Result<()> {
    write_atomic_fsync_impl(path, data, false)
}

/// Same as [`write_atomic_fsync`], preserving existing file permissions when
/// replacing an existing file (used for executable binary swaps).
pub fn write_atomic_fsync_preserving_mode(path: &Path, data: &[u8]) -> io::Result<()> {
    write_atomic_fsync_impl(path, data, true)
}

fn write_atomic_fsync_impl(path: &Path, data: &[u8], preserve_mode: bool) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("atomic write target has no parent directory"))?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    if preserve_mode && let Ok(existing) = fs::metadata(path) {
        temp.as_file().set_permissions(existing.permissions())?;
    }
    let kept = temp.into_temp_path().keep().map_err(|err| err.error)?;
    if let Err(err) = fs::rename(&kept, path) {
        let _ = fs::remove_file(&kept);
        return Err(err);
    }
    sync_parent_dir(parent)
}

#[cfg(unix)]
fn sync_parent_dir(dir: &Path) -> io::Result<()> {
    let handle = File::open(dir)?;
    handle.sync_all()
}

#[cfg(not(unix))]
fn sync_parent_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// Computes lowercase hex SHA-256 digest of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Computes lowercase hex SHA-256 digest of the file at `path`.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(out)
}

pub fn read_hold_file(paths: &UpgradePaths) -> io::Result<Option<String>> {
    match fs::read_to_string(&paths.hold_file) {
        Ok(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(Some("operator hold file is present".to_owned()))
            } else {
                Ok(Some(trimmed.to_owned()))
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

pub fn write_hold_file(paths: &UpgradePaths, reason: &str) -> io::Result<()> {
    let content = if reason.trim().is_empty() {
        "operator hold\n".to_owned()
    } else {
        format!("{}\n", reason.trim())
    };
    write_atomic_fsync(&paths.hold_file, content.as_bytes())
}

pub fn clear_hold_file(paths: &UpgradePaths) -> io::Result<()> {
    remove_if_exists(&paths.hold_file)
}

pub fn read_recovery_hold(paths: &UpgradePaths) -> Result<Option<HoldState>, UpgradeError> {
    read_optional_json(&paths.recovery_hold_file)
}

pub fn write_recovery_hold(paths: &UpgradePaths, state: &HoldState) -> Result<(), UpgradeError> {
    write_json_atomic(&paths.recovery_hold_file, state)
}

pub fn clear_recovery_hold(paths: &UpgradePaths) -> io::Result<()> {
    remove_if_exists(&paths.recovery_hold_file)
}

pub fn read_rollback_latch(paths: &UpgradePaths) -> Result<Option<RollbackLatch>, UpgradeError> {
    read_optional_json(&paths.rollback_latch_file)
}

pub fn write_rollback_latch(
    paths: &UpgradePaths,
    latch: &RollbackLatch,
) -> Result<(), UpgradeError> {
    write_json_atomic(&paths.rollback_latch_file, latch)
}

pub fn clear_rollback_latch(paths: &UpgradePaths) -> io::Result<()> {
    remove_if_exists(&paths.rollback_latch_file)
}

pub fn read_last_record(paths: &UpgradePaths) -> Result<Option<UpgradeRecord>, UpgradeError> {
    read_optional_json(&paths.last_record_file)
}

pub fn write_last_record(paths: &UpgradePaths, record: &UpgradeRecord) -> Result<(), UpgradeError> {
    write_json_atomic(&paths.last_record_file, record)
}

/// Checks whether any operator hold, recovery hold, or rollback latch is active.
/// Returns `Some(reason)` when `--apply` / auto-apply must be blocked.
/// Fails closed if a hold/latch file exists but cannot be parsed.
#[must_use]
pub fn check_apply_blocked(paths: &UpgradePaths) -> Option<String> {
    if paths.hold_file.exists() {
        let detail = match read_hold_file(paths) {
            Ok(Some(reason)) => reason,
            Ok(None) => "operator hold file is present".to_owned(),
            Err(err) => format!("operator hold file is present (unreadable: {err})"),
        };
        return Some(format!(
            "upgrade apply blocked by hold file ({}): {detail}",
            paths.hold_file.display()
        ));
    }

    if paths.recovery_hold_file.exists() {
        let detail = match read_recovery_hold(paths) {
            Ok(Some(state)) => format!("{} (since {})", state.reason, state.created_at),
            Ok(None) => "recovery hold file is present".to_owned(),
            Err(err) => format!("recovery hold file is present but unreadable: {err}"),
        };
        return Some(format!(
            "upgrade apply blocked by recovery hold ({}): {detail}",
            paths.recovery_hold_file.display()
        ));
    }

    if paths.rollback_latch_file.exists() {
        let detail = match read_rollback_latch(paths) {
            Ok(Some(latch)) => format!(
                "{} (failed version {}, attempt {}, since {})",
                latch.reason, latch.failed_version, latch.attempt_id, latch.created_at
            ),
            Ok(None) => "rollback latch file is present".to_owned(),
            Err(err) => format!("rollback latch file is present but unreadable: {err}"),
        };
        return Some(format!(
            "upgrade apply blocked by rollback latch ({}): {detail}",
            paths.rollback_latch_file.display()
        ));
    }

    None
}

fn read_optional_json<T: for<'de> Deserialize<'de>>(
    path: &Path,
) -> Result<Option<T>, UpgradeError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(UpgradeError::Io(err)),
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), UpgradeError> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    write_atomic_fsync(path, &bytes)?;
    Ok(())
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Parses GNU `sha256sum` formatted text (`<64-hex>  <filename>` or `<64-hex> *<filename>`).
/// Rejects malformed lines, invalid hex digests, unsafe filenames, or conflicting duplicates.
pub fn parse_sha256sums(text: &str) -> Result<BTreeMap<String, String>, UpgradeError> {
    let mut sums = BTreeMap::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line_number = idx + 1;
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        if line.len() < 67 {
            return Err(UpgradeError::MalformedChecksumLine {
                line_number,
                detail: "line too short for 64-char hex digest and filename".to_owned(),
            });
        }
        let Some((digest_part, rest)) = line.split_at_checked(64) else {
            return Err(UpgradeError::MalformedChecksumLine {
                line_number,
                detail: "digest prefix is not valid UTF-8 boundary".to_owned(),
            });
        };
        if !digest_part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(UpgradeError::MalformedChecksumLine {
                line_number,
                detail: "digest must be 64 hexadecimal characters".to_owned(),
            });
        }
        let filename = if let Some(name) = rest.strip_prefix("  ") {
            name
        } else if let Some(name) = rest.strip_prefix(" *") {
            name
        } else {
            return Err(UpgradeError::MalformedChecksumLine {
                line_number,
                detail: "expected two spaces or space-asterisk separator after digest".to_owned(),
            });
        };
        if filename.is_empty()
            || filename.starts_with(' ')
            || filename.contains('/')
            || filename.contains('\\')
            || filename == "."
            || filename == ".."
        {
            return Err(UpgradeError::MalformedChecksumLine {
                line_number,
                detail: format!("invalid asset filename `{filename}`"),
            });
        }
        let normalized = digest_part.to_ascii_lowercase();
        if let Some(existing) = sums.insert(filename.to_owned(), normalized.clone())
            && existing != normalized
        {
            return Err(UpgradeError::MalformedChecksumLine {
                line_number,
                detail: format!("conflicting duplicate checksum for `{filename}`"),
            });
        }
    }
    Ok(sums)
}

/// Verifies `bytes` for `asset_name` against GNU `SHA256SUMS` text.
/// Fails closed on parse error, missing checksum entry, or digest mismatch.
pub fn verify_bytes_against_sha256sums(
    asset_name: &str,
    bytes: &[u8],
    sums_text: &str,
) -> Result<String, UpgradeError> {
    let sums = parse_sha256sums(sums_text)?;
    let expected = sums
        .get(asset_name)
        .ok_or_else(|| UpgradeError::MissingChecksum {
            asset: asset_name.to_owned(),
        })?;
    let actual = sha256_hex(bytes);
    if actual != *expected {
        return Err(UpgradeError::ChecksumMismatch {
            asset: asset_name.to_owned(),
            expected: expected.clone(),
            actual,
        });
    }
    Ok(actual)
}

/// Returns the expected release asset filename for `ChesterRa/cccc`.
pub fn platform_asset_name(version: &str, os: &str, arch: &str) -> Result<String, UpgradeError> {
    let clean_ver = version.trim().strip_prefix('v').unwrap_or(version.trim());
    if clean_ver.is_empty()
        || clean_ver.contains('/')
        || clean_ver.contains('\\')
        || clean_ver.contains("..")
    {
        return Err(UpgradeError::InvalidVersion(version.to_owned()));
    }
    let suffix = match (os, arch) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu.tar.gz",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu.tar.gz",
        ("macos", "aarch64") => "aarch64-apple-darwin.tar.gz",
        ("macos", "x86_64") => "x86_64-apple-darwin.tar.gz",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc.zip",
        ("windows", "aarch64") => "aarch64-pc-windows-msvc.zip",
        _ => {
            return Err(UpgradeError::UnsupportedPlatform {
                os: os.to_owned(),
                arch: arch.to_owned(),
            });
        }
    };
    Ok(format!("cccc-v{clean_ver}-{suffix}"))
}

/// Extracts the `cccc` / `cccc.exe` binary from a verified `.tar.gz` or `.zip`
/// release archive, rejecting symlinks, hardlinks, and path traversal entries.
pub fn extract_binary_from_archive(
    asset_name: &str,
    archive_bytes: &[u8],
) -> Result<Vec<u8>, UpgradeError> {
    if asset_name.ends_with(".tar.gz") || asset_name.ends_with(".tgz") {
        extract_binary_from_tar_gz(asset_name, archive_bytes)
    } else if asset_name.ends_with(".zip") {
        extract_binary_from_zip(asset_name, archive_bytes)
    } else {
        Err(UpgradeError::UnsupportedArchive(asset_name.to_owned()))
    }
}

fn validate_archive_entry_path(path: &Path) -> Result<(), UpgradeError> {
    let display = path.display().to_string();
    if path.is_absolute() {
        return Err(UpgradeError::UnsafeArchiveEntry {
            entry: display,
            reason: "absolute path is not allowed".to_owned(),
        });
    }
    for component in path.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(UpgradeError::UnsafeArchiveEntry {
                    entry: display,
                    reason: "path traversal or root component is not allowed".to_owned(),
                });
            }
        }
    }
    Ok(())
}

fn extract_binary_from_tar_gz(
    asset_name: &str,
    archive_bytes: &[u8],
) -> Result<Vec<u8>, UpgradeError> {
    let decoder = GzDecoder::new(Cursor::new(archive_bytes));
    let mut archive = tar::Archive::new(decoder);
    let mut found: Option<Vec<u8>> = None;

    for entry_res in archive.entries()? {
        let mut entry = entry_res?;
        let path = entry.path()?.into_owned();
        validate_archive_entry_path(&path)?;

        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(UpgradeError::UnsafeArchiveEntry {
                entry: path.display().to_string(),
                reason: "symlinks and hardlinks are not allowed in release archives".to_owned(),
            });
        }
        if !matches!(entry_type, EntryType::Regular | EntryType::Directory) {
            return Err(UpgradeError::UnsafeArchiveEntry {
                entry: path.display().to_string(),
                reason: format!("disallowed tar entry type {entry_type:?}"),
            });
        }

        if entry_type.is_file()
            && let Some(file_name) = path.file_name().and_then(|n| n.to_str())
            && file_name == "cccc"
        {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            found = Some(buf);
        }
    }

    let binary = found.ok_or_else(|| UpgradeError::BinaryNotFoundInArchive {
        asset: asset_name.to_owned(),
        expected: "cccc".to_owned(),
    })?;
    if binary.is_empty() {
        return Err(UpgradeError::EmptyBinary {
            asset: asset_name.to_owned(),
        });
    }
    Ok(binary)
}

fn extract_binary_from_zip(
    asset_name: &str,
    archive_bytes: &[u8],
) -> Result<Vec<u8>, UpgradeError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(archive_bytes))
        .map_err(|err| io::Error::other(format!("invalid zip archive `{asset_name}`: {err}")))?;
    let mut found: Option<Vec<u8>> = None;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|err| io::Error::other(format!("zip entry {i} read error: {err}")))?;
        let Some(enclosed_path) = entry.enclosed_name() else {
            return Err(UpgradeError::UnsafeArchiveEntry {
                entry: entry.name().to_owned(),
                reason: "path traversal or invalid zip entry path".to_owned(),
            });
        };
        validate_archive_entry_path(&enclosed_path)?;

        // Reject Unix symlinks encoded in zip external file attributes (S_IFLNK = 0o120000).
        if let Some(mode) = entry.unix_mode()
            && (mode & 0o170000) == 0o120000
        {
            return Err(UpgradeError::UnsafeArchiveEntry {
                entry: entry.name().to_owned(),
                reason: "symlinks are not allowed in release archives".to_owned(),
            });
        }

        if entry.is_dir() {
            continue;
        }
        if let Some(file_name) = enclosed_path.file_name().and_then(|n| n.to_str())
            && (file_name == "cccc.exe" || file_name == "cccc")
        {
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf)?;
            found = Some(buf);
        }
    }

    let binary = found.ok_or_else(|| UpgradeError::BinaryNotFoundInArchive {
        asset: asset_name.to_owned(),
        expected: "cccc.exe".to_owned(),
    })?;
    if binary.is_empty() {
        return Err(UpgradeError::EmptyBinary {
            asset: asset_name.to_owned(),
        });
    }
    Ok(binary)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub assets: Vec<GitHubAsset>,
}

impl GitHubRelease {
    /// Returns the normalized version string without a leading `v`.
    #[must_use]
    pub fn normalized_version(&self) -> &str {
        self.tag_name
            .trim()
            .strip_prefix('v')
            .unwrap_or(self.tag_name.trim())
    }

    #[must_use]
    pub fn semver(&self) -> Option<Version> {
        Version::parse(self.normalized_version()).ok()
    }

    #[must_use]
    pub fn find_asset(&self, name: &str) -> Option<&GitHubAsset> {
        self.assets.iter().find(|asset| asset.name == name)
    }
}

/// Selects the newest non-draft release matching `channel` (`"stable"` or `"rc"`)
/// or an explicit `requested_tag` (accepting tags with or without a leading `v`).
pub fn select_release<'a>(
    releases: &'a [GitHubRelease],
    channel: &str,
    requested_tag: Option<&str>,
) -> Result<&'a GitHubRelease, UpgradeError> {
    if let Some(raw_tag) = requested_tag.map(str::trim).filter(|s| !s.is_empty()) {
        let wanted = raw_tag.strip_prefix('v').unwrap_or(raw_tag);
        return releases
            .iter()
            .filter(|r| !r.draft)
            .find(|r| r.normalized_version() == wanted)
            .ok_or_else(|| UpgradeError::NoMatchingRelease {
                criteria: format!("tag `{raw_tag}`"),
            });
    }

    let allow_prerelease = match channel.trim() {
        "" | "stable" => false,
        "rc" => true,
        other => return Err(UpgradeError::InvalidChannel(other.to_owned())),
    };

    let mut candidates: Vec<&GitHubRelease> = releases
        .iter()
        .filter(|r| !r.draft)
        .filter(|r| {
            if allow_prerelease {
                true
            } else {
                !r.prerelease && r.semver().is_none_or(|v| v.pre.is_empty())
            }
        })
        .collect();

    candidates.sort_by(|a, b| match (a.semver(), b.semver()) {
        (Some(va), Some(vb)) => va.cmp(&vb),
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (None, None) => a
            .published_at
            .cmp(&b.published_at)
            .then_with(|| a.tag_name.cmp(&b.tag_name)),
    });

    candidates
        .pop()
        .ok_or_else(|| UpgradeError::NoMatchingRelease {
            criteria: format!("channel `{channel}`"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    fn make_tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut builder = tar::Builder::new(&mut encoder);
            for (path, data) in entries {
                let mut header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_mode(0o755);
                header.set_cksum();
                builder
                    .append_data(&mut header, *path, *data)
                    .expect("append tar entry");
            }
            builder.finish().expect("finish tar");
        }
        encoder.finish().expect("finish gzip")
    }

    fn make_release(tag: &str, draft: bool, prerelease: bool) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.to_owned(),
            draft,
            prerelease,
            published_at: None,
            html_url: None,
            assets: Vec::new(),
        }
    }

    #[test]
    fn hold_and_latch_detection_blocks_apply() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init home");
        let paths = UpgradePaths::from_home(&home);
        paths.ensure_dirs().expect("ensure dirs");

        assert!(check_apply_blocked(&paths).is_none());

        // Plain operator hold file
        write_hold_file(&paths, "maintenance window").expect("write hold");
        let reason = check_apply_blocked(&paths).expect("hold blocks apply");
        assert!(reason.contains("hold file"));
        assert!(reason.contains("maintenance window"));
        clear_hold_file(&paths).expect("clear hold");
        assert!(check_apply_blocked(&paths).is_none());

        // Recovery hold
        let recovery = HoldState {
            reason: "restore failed".to_owned(),
            created_at: "2026-12-18T00:00:00Z".to_owned(),
            attempt_id: Some("attempt-1".to_owned()),
            failed_version: Some("0.4.79".to_owned()),
            details: None,
        };
        write_recovery_hold(&paths, &recovery).expect("write recovery hold");
        assert_eq!(read_recovery_hold(&paths).expect("read"), Some(recovery));
        let reason = check_apply_blocked(&paths).expect("recovery hold blocks apply");
        assert!(reason.contains("recovery hold"));
        assert!(reason.contains("restore failed"));
        clear_recovery_hold(&paths).expect("clear recovery hold");
        assert!(check_apply_blocked(&paths).is_none());

        // Rollback latch
        let latch = RollbackLatch {
            reason: "health check failed".to_owned(),
            created_at: "2026-12-18T00:01:00Z".to_owned(),
            attempt_id: "attempt-2".to_owned(),
            from_version: "0.4.78".to_owned(),
            failed_version: "0.4.79".to_owned(),
            restored_sha256: Some("abc123".to_owned()),
        };
        write_rollback_latch(&paths, &latch).expect("write latch");
        assert_eq!(read_rollback_latch(&paths).expect("read"), Some(latch));
        let reason = check_apply_blocked(&paths).expect("rollback latch blocks apply");
        assert!(reason.contains("rollback latch"));
        assert!(reason.contains("0.4.79"));
        clear_rollback_latch(&paths).expect("clear latch");
        assert!(check_apply_blocked(&paths).is_none());
    }

    #[test]
    fn sha256sums_verification_handles_valid_mismatch_missing_and_malformed() {
        let payload = b"cccc binary payload";
        let digest = sha256_hex(payload);
        let sums = format!(
            "{digest}  cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz\n\
             {} *cccc-v0.4.79-x86_64-pc-windows-msvc.zip\n",
            "a".repeat(64)
        );

        let verified = verify_bytes_against_sha256sums(
            "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz",
            payload,
            &sums,
        )
        .expect("valid checksum");
        assert_eq!(verified, digest);

        // Mismatch fails closed
        let err = verify_bytes_against_sha256sums(
            "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz",
            b"tampered payload",
            &sums,
        )
        .expect_err("mismatch must fail");
        assert!(matches!(err, UpgradeError::ChecksumMismatch { .. }));

        // Missing asset fails closed
        let err = verify_bytes_against_sha256sums(
            "cccc-v0.4.79-aarch64-apple-darwin.tar.gz",
            payload,
            &sums,
        )
        .expect_err("missing sum must fail");
        assert!(matches!(err, UpgradeError::MissingChecksum { .. }));

        // Malformed lines fail closed
        assert!(matches!(
            parse_sha256sums("not-a-valid-line"),
            Err(UpgradeError::MalformedChecksumLine { .. })
        ));
        assert!(matches!(
            parse_sha256sums(&format!("{} single_space.tar.gz", "b".repeat(64))),
            Err(UpgradeError::MalformedChecksumLine { .. })
        ));
        assert!(matches!(
            parse_sha256sums(&format!("{}  ../escape.tar.gz", "b".repeat(64))),
            Err(UpgradeError::MalformedChecksumLine { .. })
        ));
    }

    #[test]
    fn platform_asset_naming_matches_release_conventions() {
        assert_eq!(
            platform_asset_name("0.4.79", "linux", "x86_64").expect("linux x86_64"),
            "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            platform_asset_name("v0.4.79", "macos", "aarch64").expect("macos aarch64"),
            "cccc-v0.4.79-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(
            platform_asset_name("0.4.79", "windows", "x86_64").expect("windows x86_64"),
            "cccc-v0.4.79-x86_64-pc-windows-msvc.zip"
        );
        assert!(matches!(
            platform_asset_name("0.4.79", "freebsd", "x86_64"),
            Err(UpgradeError::UnsupportedPlatform { .. })
        ));
    }

    #[test]
    fn tar_gz_extraction_extracts_binary_and_rejects_symlinks_or_traversal() {
        let bin_bytes = b"#!/bin/sh\necho cccc 0.4.79\n";
        let archive = make_tar_gz(&[("cccc-v0.4.79/cccc", bin_bytes)]);
        let extracted =
            extract_binary_from_archive("cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz", &archive)
                .expect("extract binary");
        assert_eq!(extracted, bin_bytes);

        // Symlink entry must be rejected
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut builder = tar::Builder::new(&mut encoder);
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            header.set_cksum();
            builder
                .append_link(&mut header, "cccc", "/etc/passwd")
                .expect("append symlink");
            builder.finish().expect("finish tar");
        }
        let symlink_archive = encoder.finish().expect("finish gzip");
        let err = extract_binary_from_archive(
            "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz",
            &symlink_archive,
        )
        .expect_err("symlink must be rejected");
        assert!(matches!(err, UpgradeError::UnsafeArchiveEntry { .. }));

        // Path traversal entry must be rejected
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut builder = tar::Builder::new(&mut encoder);
            let mut header = tar::Header::new_gnu();
            header.set_size(4);
            header.set_mode(0o755);
            // Write raw path bytes with traversal directly into header name field
            header.as_gnu_mut().expect("gnu header").name[..7].copy_from_slice(b"../cccc");
            header.set_cksum();
            builder
                .append(&header, &b"evil"[..])
                .expect("append traversal");
            builder.finish().expect("finish tar");
        }
        let traversal_archive = encoder.finish().expect("finish gzip");
        let err = extract_binary_from_archive(
            "cccc-v0.4.79-x86_64-unknown-linux-gnu.tar.gz",
            &traversal_archive,
        )
        .expect_err("traversal must be rejected");
        assert!(matches!(err, UpgradeError::UnsafeArchiveEntry { .. }));
    }

    #[test]
    fn release_selection_respects_channel_drafts_and_requested_tag() {
        let releases = vec![
            make_release("v0.4.77", false, false),
            make_release("v0.4.79-rc.1", false, true),
            make_release("v0.4.78", false, false),
            make_release("v0.4.80", true, false),
        ];

        // Stable skips drafts and prereleases
        let selected = select_release(&releases, "stable", None).expect("stable");
        assert_eq!(selected.tag_name, "v0.4.78");

        // RC allows prereleases (still skips drafts)
        let selected_rc = select_release(&releases, "rc", None).expect("rc");
        assert_eq!(selected_rc.tag_name, "v0.4.79-rc.1");

        // Explicit tag accepts with or without leading `v`
        let exact_no_v = select_release(&releases, "stable", Some("0.4.77")).expect("exact");
        assert_eq!(exact_no_v.tag_name, "v0.4.77");
        let exact_with_v =
            select_release(&releases, "stable", Some("v0.4.79-rc.1")).expect("exact rc");
        assert_eq!(exact_with_v.tag_name, "v0.4.79-rc.1");

        // Draft cannot be selected even by tag
        assert!(matches!(
            select_release(&releases, "stable", Some("v0.4.80")),
            Err(UpgradeError::NoMatchingRelease { .. })
        ));
    }
}
