//! The Web's new-message indicator. One ID per reader and Group, independent
//! of delivery receipts, reply obligations, and voice notifications.

use crate::dispatch::{OpError, OpResult, object, required_arg};
use cccc_contracts::DaemonRequest;
use cccc_core::{HomeLayout, access_tokens::AccessTokenStore, fs, user_requests};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io, path::PathBuf};

#[derive(Serialize, Deserialize)]
struct Views {
    since: DateTime<Utc>,
    seen: BTreeMap<String, BTreeMap<String, String>>,
}

fn path(home: &HomeLayout) -> PathBuf {
    home.root().join("state/user_messages.json")
}

/// The daemon holds the home lock. Never backfill dots on upgrade or
/// move the baseline when a browser opens after a night away.
pub(crate) fn initialize(home: &HomeLayout) -> io::Result<()> {
    let file = path(home);
    if !file.try_exists()? {
        fs::write_json(
            &file,
            &Views {
                since: Utc::now(),
                seen: BTreeMap::new(),
            },
        )?;
    }
    Ok(())
}

pub(super) struct Reader {
    key: String,
    allowed: Option<Vec<String>>,
    views: Views,
}

pub(super) fn read(home: &HomeLayout, request: &DaemonRequest) -> Result<Option<Reader>, OpError> {
    super::reply_requests::require_user(request)?;
    if request
        .args
        .keys()
        .any(|key| key.starts_with("_cccc_") && key.ends_with("_binding"))
    {
        return Err(OpError::new("permission_denied", "user authority required"));
    }
    let mut key = required_arg(request, "web_reader")?;
    // Damage to this optional state cannot make the questions disappear.
    let Ok(mut views) = fs::read_json::<Views>(&path(home)) else {
        return Ok(None);
    };
    let mut allowed = None;
    if key != "admin" {
        let token = AccessTokenStore::new(home.clone())
            .and_then(|store| store.list())
            .map_err(OpError::io)?
            .into_iter()
            .find(|token| !token.is_admin && token.token_id() == key)
            .ok_or_else(|| OpError::new("permission_denied", "unknown reader"))?;
        if let Ok(created) = token.created_at.parse::<DateTime<Utc>>() {
            views.since = views.since.max(created);
        }
        key = format!("{key}:{}", token.created_at);
        allowed = Some(token.allowed_groups);
    }
    Ok(Some(Reader {
        key,
        allowed,
        views,
    }))
}

impl Reader {
    fn allows(&self, group: &str) -> bool {
        self.allowed
            .as_ref()
            .is_none_or(|ids| ids.iter().any(|id| id == group))
    }

    pub(super) fn project(&self, group: &str, summary: &user_requests::Summary, row: &mut Value) {
        if !self.allows(group) {
            return;
        }
        let new = summary.latest_message.as_ref().filter(|(id, ts)| {
            ts.parse::<DateTime<Utc>>()
                .is_ok_and(|ts| ts >= self.views.since)
                && self.views.seen.get(&self.key).and_then(|m| m.get(group)) != Some(id)
        });
        row["new_message_id"] = json!(new.map(|(id, _)| id));
    }
}

pub(super) fn seen(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let reader =
        read(home, request)?.ok_or_else(|| OpError::new("unavailable", "cannot read views"))?;
    let group = required_arg(request, "group_id")?;
    if !reader.allows(&group) {
        return Err(OpError::new("permission_denied", "group access denied"));
    }
    let id = required_arg(request, "event_id")?;
    let summary = user_requests::summary(home, &group).map_err(OpError::io)?;
    if summary
        .latest_message
        .is_none_or(|(latest, _)| latest != id)
    {
        return object(json!({"seen": false}));
    }
    // The Group write holds the ledger steady. Other Groups share this file.
    let file = path(home);
    fs::with_exclusive_lock(&file.with_extension("lock"), || {
        let mut views: Views = fs::read_json(&file)?;
        let seen = views.seen.entry(reader.key).or_default();
        if seen.get(&group) != Some(&id) {
            seen.insert(group, id);
            fs::write_json(&file, &views)?;
        }
        Ok(())
    })
    .map_err(OpError::io)?;
    object(json!({"seen": true}))
}
