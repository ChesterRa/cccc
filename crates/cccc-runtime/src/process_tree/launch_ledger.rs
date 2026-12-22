//! Windows ends an owner's processes with its job object, so only launches
//! that a provider may keep in its own background service need evidence here.
//! The file format and the review rules are those of the Unix ledger.
//!
//! Every write happens before the launch it covers and after the stop it
//! confirms. The committed file therefore never lacks a possible launch, and an
//! interrupted temporary file proves nothing.

use super::guard_record::{LaunchIntent, Ledger, Origin, Record};
use crate::process_recovery::{RecoveryError, RecoveryRecord, RecoverySnapshot, RetryResult};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

struct Active {
    ledger: PathBuf,
    /// Launches this owner still accounts for itself.
    current: Vec<(LaunchIntent, Arc<AtomicBool>)>,
    /// Launches whose outcome only a retry or the user can settle.
    uncertain: Vec<LaunchIntent>,
}

pub(super) struct PreparedIntent {
    pub(super) entry: LaunchIntent,
    abandoned: Arc<AtomicBool>,
}

impl Drop for PreparedIntent {
    fn drop(&mut self) {
        self.abandoned.store(true, Ordering::Release);
    }
}

fn active() -> MutexGuard<'static, Option<Active>> {
    static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);
    ACTIVE.lock().unwrap_or_else(|error| error.into_inner())
}

impl Active {
    fn persist(&self) -> io::Result<()> {
        write(
            &self.ledger,
            self.current
                .iter()
                .map(|(intent, _)| intent)
                .chain(&self.uncertain),
        )
    }

    /// Run one change; the memory keeps matching the file if writing it fails.
    fn change<T>(&mut self, change: impl FnOnce(&mut Self) -> Option<T>) -> io::Result<Option<T>> {
        let before = (self.current.clone(), self.uncertain.clone());
        let changed = change(self);
        if changed.is_some()
            && let Err(error) = self.persist()
        {
            (self.current, self.uncertain) = before;
            return Err(error);
        }
        Ok(changed)
    }

    fn collect_abandoned(&mut self) {
        let uncertain = &mut self.uncertain;
        self.current.retain(|(intent, abandoned)| {
            let keep = !abandoned.load(Ordering::Acquire);
            if !keep {
                uncertain.push(intent.clone());
            }
            keep
        });
    }
}

pub(crate) fn active_for(ledger: &Path) -> bool {
    active()
        .as_ref()
        .is_some_and(|active| active.ledger == ledger)
}

/// Take over the ledger of this owner. Its instance lock is held.
pub(super) fn enable(ledger: &Path) -> io::Result<()> {
    let mut active = active();
    if active
        .as_ref()
        .is_some_and(|active| active.ledger != ledger)
    {
        return Err(io::Error::other("another launch ledger is active"));
    }
    if active.is_none() {
        recover(ledger)?;
        *active = Some(Active {
            ledger: ledger.to_path_buf(),
            current: Vec::new(),
            uncertain: read(ledger)?,
        });
    }
    Ok(())
}

/// Record a launch before it starts.
pub(super) fn begin_intent() -> io::Result<PreparedIntent> {
    let mut active = active();
    let active = active
        .as_mut()
        .ok_or_else(|| io::Error::other("the launch ledger is not active"))?;
    let created_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    let entry = LaunchIntent {
        id: uuid::Uuid::new_v4(),
        source_id: None,
        created_at,
        origin: current_origin(),
    };
    let abandoned = Arc::new(AtomicBool::new(false));
    active.change(|active| {
        active.current.push((entry.clone(), abandoned.clone()));
        Some(())
    })?;
    Ok(PreparedIntent { entry, abandoned })
}

/// The provider confirmed that the launched work no longer exists.
pub(super) fn confirm_stopped(id: uuid::Uuid) -> io::Result<()> {
    changed(|active| {
        let before = active.current.len() + active.uncertain.len();
        active.current.retain(|(intent, _)| intent.id != id);
        active.uncertain.retain(|intent| intent.id != id);
        (active.current.len() + active.uncertain.len() != before).then_some(())
    })
}

pub(super) fn retain_uncertain(id: uuid::Uuid) -> io::Result<()> {
    changed(|active| {
        if active.uncertain.iter().any(|intent| intent.id == id) {
            return Some(());
        }
        let index = active
            .current
            .iter()
            .position(|(intent, _)| intent.id == id)?;
        let (intent, _) = active.current.remove(index);
        active.uncertain.push(intent);
        Some(())
    })
}

fn changed(change: impl FnOnce(&mut Active) -> Option<()>) -> io::Result<()> {
    active()
        .as_mut()
        .ok_or_else(|| io::Error::other("the launch ledger is not active"))?
        .change(change)?
        .ok_or_else(|| io::Error::other("the launch record is missing"))
}

/// Drop what an ended logon session proves gone. The owner is not running.
pub(super) fn recover(ledger: &Path) -> io::Result<()> {
    let mut intents = read(ledger)?;
    let before = intents.len();
    intents.retain(|intent| !ended(intent));
    if intents.len() != before {
        write(ledger, &intents)?;
    }
    Ok(())
}

pub(crate) fn list_active(ledger: &Path) -> Result<RecoverySnapshot, RecoveryError> {
    let mut active = active();
    let active = reviewed(&mut active, ledger)?;
    snapshot(&active.uncertain)
}

pub(crate) fn retry_active(
    ledger: &Path,
    id: &str,
    version: &str,
) -> Result<RetryResult, RecoveryError> {
    let mut active = active();
    let active = reviewed(&mut active, ledger)?;
    let index = find(&active.uncertain, id, version)?;
    if !ended(&active.uncertain[index]) {
        return Ok(RetryResult::StillPending);
    }
    remove_active(active, index)?;
    Ok(RetryResult::Cleared)
}

pub(crate) fn accept_active(ledger: &Path, id: &str, version: &str) -> Result<(), RecoveryError> {
    let mut active = active();
    let active = reviewed(&mut active, ledger)?;
    let index = find(&active.uncertain, id, version)?;
    remove_active(active, index)
}

fn reviewed<'a>(
    active: &'a mut Option<Active>,
    ledger: &Path,
) -> Result<&'a mut Active, RecoveryError> {
    let active = active
        .as_mut()
        .filter(|active| active.ledger == ledger)
        .ok_or(RecoveryError::Unavailable)?;
    active.collect_abandoned();
    Ok(active)
}

fn remove_active(active: &mut Active, index: usize) -> Result<(), RecoveryError> {
    active
        .change(|active| Some(active.uncertain.remove(index)))
        .map(|_| ())
        .map_err(|_| RecoveryError::Unavailable)
}

pub(crate) fn list_locked_ledger(ledger: &Path) -> Result<RecoverySnapshot, RecoveryError> {
    if active_for(ledger) {
        return Err(RecoveryError::Unavailable);
    }
    match read(ledger) {
        Ok(intents) => snapshot(&intents),
        Err(_) => Ok(RecoverySnapshot {
            records: vec![unreadable(ledger)?],
            diagnostics: Vec::new(),
        }),
    }
}

pub(crate) fn retry_locked_ledger(
    ledger: &Path,
    id: &str,
    version: &str,
) -> Result<RetryResult, RecoveryError> {
    if active_for(ledger) {
        return Err(RecoveryError::Unavailable);
    }
    let Ok(mut intents) = read(ledger) else {
        unreadable_matches(ledger, id, version)?;
        return Ok(RetryResult::StillPending);
    };
    let index = find(&intents, id, version)?;
    if !ended(&intents[index]) {
        return Ok(RetryResult::StillPending);
    }
    intents.remove(index);
    write(ledger, &intents).map_err(|_| RecoveryError::Unavailable)?;
    Ok(RetryResult::Cleared)
}

pub(crate) fn accept_locked_ledger(
    ledger: &Path,
    id: &str,
    version: &str,
) -> Result<(), RecoveryError> {
    if active_for(ledger) {
        return Err(RecoveryError::Unavailable);
    }
    let Ok(mut intents) = read(ledger) else {
        unreadable_matches(ledger, id, version)?;
        return std::fs::remove_file(ledger).map_err(|_| RecoveryError::Unavailable);
    };
    let index = find(&intents, id, version)?;
    intents.remove(index);
    write(ledger, &intents).map_err(|_| RecoveryError::Unavailable)
}

fn find(intents: &[LaunchIntent], id: &str, version: &str) -> Result<usize, RecoveryError> {
    let id = uuid::Uuid::parse_str(id).map_err(|_| RecoveryError::Changed)?;
    let index = intents
        .iter()
        .position(|intent| intent.id == id)
        .ok_or(RecoveryError::Changed)?;
    (record_version(&intents[index])? == version)
        .then_some(index)
        .ok_or(RecoveryError::Changed)
}

fn snapshot(intents: &[LaunchIntent]) -> Result<RecoverySnapshot, RecoveryError> {
    let current = current_origin();
    Ok(RecoverySnapshot {
        records: intents
            .iter()
            .map(|intent| {
                Ok(RecoveryRecord {
                    id: intent.id.to_string(),
                    version: record_version(intent)?,
                    kind: "launch_intent",
                    created_at_unix_seconds: Some(intent.created_at),
                    origin: if intent.origin.is_some() && intent.origin == current {
                        "same_origin"
                    } else {
                        "unknown"
                    },
                    reason: "launch_incomplete",
                    retryable: true,
                    acceptance_supported: true,
                })
            })
            .collect::<Result<_, _>>()?,
        diagnostics: Vec::new(),
    })
}

/// An unreadable file may hold any number of launches. The user can accept
/// exactly the bytes that were reviewed.
fn unreadable(ledger: &Path) -> Result<RecoveryRecord, RecoveryError> {
    let digest = Sha256::digest(std::fs::read(ledger).map_err(|_| RecoveryError::Unavailable)?);
    Ok(RecoveryRecord {
        id: uuid::Builder::from_slice(&digest[..16])
            .map_err(|_| RecoveryError::Unavailable)?
            .into_uuid()
            .to_string(),
        version: hex(&digest),
        kind: "opaque_evidence",
        created_at_unix_seconds: None,
        origin: "unknown",
        reason: "evidence_invalid",
        retryable: false,
        acceptance_supported: true,
    })
}

fn unreadable_matches(ledger: &Path, id: &str, version: &str) -> Result<(), RecoveryError> {
    let current = unreadable(ledger)?;
    (current.id == id && current.version == version)
        .then_some(())
        .ok_or(RecoveryError::Changed)
}

fn record_version(intent: &LaunchIntent) -> Result<String, RecoveryError> {
    serde_json::to_vec(intent)
        .map(|bytes| hex(&Sha256::digest(bytes)))
        .map_err(|_| RecoveryError::Unavailable)
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn read(ledger: &Path) -> io::Result<Vec<LaunchIntent>> {
    let bytes = match std::fs::read(ledger) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        bytes => bytes?,
    };
    if bytes == b"[]" {
        return Ok(Vec::new());
    }
    Ledger::from_bytes(&bytes)?
        .records
        .into_iter()
        .map(|record| match record {
            Record::LaunchIntent(intent) => Ok(intent),
            Record::ProcessGroup(_) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a process group record belongs to another platform",
            )),
        })
        .collect()
}

fn write<'a>(ledger: &Path, intents: impl IntoIterator<Item = &'a LaunchIntent>) -> io::Result<()> {
    use std::io::Write;
    let records = intents
        .into_iter()
        .cloned()
        .map(Record::LaunchIntent)
        .collect();
    let bytes = Ledger::new(records).to_disk_bytes()?;
    // A new file of this call's own never writes through an existing link.
    let temporary = ledger.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
    let mut file = std::fs::File::create_new(&temporary)?;
    let written = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    let published = written.and_then(|()| std::fs::rename(&temporary, ledger));
    if published.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    published
}

/// The sessions that could hold the launched work, not only the launcher's.
#[cfg(windows)]
fn current_origin() -> Option<Origin> {
    let logons = cccc_windows_process::Logon::of_this_user().ok()?;
    Some(Origin::Windows {
        logons: logons.iter().map(|logon| (logon.id, logon.time)).collect(),
    })
}

#[cfg(windows)]
fn logon_ended((id, time): (u64, u64)) -> bool {
    cccc_windows_process::Logon { id, time }.ended()
}

#[cfg(all(test, not(windows)))]
fn current_origin() -> Option<Origin> {
    Some(Origin::Windows {
        logons: vec![(7, 1)],
    })
}

/// The fixture's one session is alive; any other has ended.
#[cfg(all(test, not(windows)))]
fn logon_ended(logon: (u64, u64)) -> bool {
    logon != (7, 1)
}

fn ended(intent: &LaunchIntent) -> bool {
    matches!(&intent.origin, Some(Origin::Windows { logons })
        if !logons.is_empty() && logons.iter().copied().all(logon_ended))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Far above any ID that Windows has given out since it started.
    const ENDED: (u64, u64) = (0x7fff_ffff_ffff_fff0, 1);

    fn ledger() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("private directory");
        let path = directory.path().join("owned-process-groups.json");
        (directory, path)
    }

    fn stored(path: &Path, logons: &[(u64, u64)]) -> LaunchIntent {
        let intent = LaunchIntent {
            id: uuid::Uuid::new_v4(),
            source_id: None,
            created_at: 5,
            origin: Some(Origin::Windows {
                logons: logons.to_vec(),
            }),
        };
        let mut intents = read(path).expect("stored records");
        intents.push(intent.clone());
        write(path, &intents).expect("store a record");
        intent
    }

    /// One test, because a process has a single active ledger.
    #[test]
    fn a_launch_stays_on_disk_until_its_stop_is_confirmed() {
        let (_directory, path) = ledger();
        assert!(begin_intent().is_err(), "nothing may start unrecorded");
        enable(&path).expect("activate");
        assert!(!path.exists(), "an owner without such work writes nothing");

        let healthy = begin_intent().expect("record the launch");
        let kept = begin_intent().expect("record another launch");
        assert_eq!(read(&path).expect("on disk before the launch").len(), 2);
        assert!(list_active(&path).expect("review").records.is_empty());
        confirm_stopped(healthy.entry.id).expect("confirmed stop");
        assert!(confirm_stopped(healthy.entry.id).is_err());
        assert_eq!(read(&path).expect("only the other one").len(), 1);

        let failed = begin_intent().expect("record a launch that will fail");
        retain_uncertain(failed.entry.id).expect("its outcome is unknown");
        retain_uncertain(failed.entry.id).expect("saying so twice is harmless");
        assert_eq!(list_active(&path).expect("review").records.len(), 1);
        confirm_stopped(failed.entry.id).expect("a later stop still settles it");

        let id = kept.entry.id;
        drop(kept);
        let review = list_active(&path).expect("an unsettled launch is listed");
        assert_eq!(review.records[0].id, id.to_string());
        let version = review.records[0].version.clone();
        assert_eq!(
            retry_active(&path, &id.to_string(), &version).expect("retry"),
            RetryResult::StillPending
        );
        assert!(accept_active(&path, &id.to_string(), "stale").is_err());
        assert!(list_locked_ledger(&path).is_err(), "the owner is alive");
        accept_active(&path, &id.to_string(), &version).expect("accept the risk");
        assert_eq!(std::fs::read(&path).expect("empty ledger"), b"[]");
    }

    #[test]
    fn only_the_end_of_every_recorded_session_clears_a_dead_owners_launch() {
        let (_directory, path) = ledger();
        stored(&path, &[ENDED, (ENDED.0 - 1, 1)]);
        let Some(Origin::Windows { logons }) = current_origin() else {
            panic!("the sessions of this user");
        };
        let alive = stored(&path, &[&[ENDED], logons.as_slice()].concat());
        recover(&path).expect("settle what is proved");
        assert_eq!(
            read(&path).expect("remaining"),
            std::slice::from_ref(&alive)
        );
        let listed = list_locked_ledger(&path).expect("review").records.remove(0);
        assert_eq!(
            retry_locked_ledger(&path, &listed.id, &listed.version).expect("retry"),
            RetryResult::StillPending
        );
        accept_locked_ledger(&path, &listed.id, &listed.version).expect("accept");
        assert!(read(&path).expect("nothing left").is_empty());
    }

    #[test]
    fn impossible_sessions_are_damage_and_never_clear_a_launch() {
        let (_directory, path) = ledger();
        for logons in ["[]", "[[0,1]]", "[[5,0]]", "[[5,1],[5,2]]"] {
            let id = uuid::Uuid::new_v4();
            std::fs::write(&path, format!(r#"{{"version":2,"records":[{{"type":"launch_intent","evidence":{{"id":"{id}","created_at":5,"origin":{{"platform":"windows","logons":{logons}}}}}}}]}}"#))
                .expect("write a record");
            assert!(recover(&path).is_err(), "{logons}");
            assert_eq!(
                list_locked_ledger(&path).expect("review").records[0].kind,
                "opaque_evidence"
            );
        }
    }

    #[test]
    fn a_damaged_ledger_blocks_until_exactly_it_is_accepted() {
        let (_directory, path) = ledger();
        std::fs::write(&path, b"{\"version\":2,").expect("damage");
        assert!(recover(&path).is_err());
        let listed = list_locked_ledger(&path).expect("review").records.remove(0);
        assert!(!listed.retryable && listed.acceptance_supported);
        std::fs::write(&path, b"{\"version\":3,").expect("change it after the review");
        assert!(accept_locked_ledger(&path, &listed.id, &listed.version).is_err());
        let listed = list_locked_ledger(&path).expect("review").records.remove(0);
        accept_locked_ledger(&path, &listed.id, &listed.version).expect("accept");
        assert!(!path.exists());
        assert!(
            list_locked_ledger(&path)
                .expect("review")
                .records
                .is_empty()
        );
    }
}
