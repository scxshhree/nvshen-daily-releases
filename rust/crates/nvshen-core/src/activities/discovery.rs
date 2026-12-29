//! Local observations of complete catalogs, separate from reward and spending records.

use crate::{
    accounts::no_redirect,
    login::{directory::valid_server_id, gateway::Role, Channel},
    settings::{diagnostic_file, strict_json_value},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

pub(crate) const FOLDER: &str = "activity_discovery";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const HISTORY_SIZE: usize = 32;
const POLL_SECONDS: u32 = 300;

pub(super) type Catalog = BTreeMap<u32, Row>;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Row {
    bid: u32,
    camp_id: u32,
    panel_type: u8,
    cli_type: u32,
    title: String,
    end_time: u32,
    end_code: u8,
}

impl Row {
    pub(super) fn new(entry: &super::Entry, end: &super::End) -> Self {
        Self {
            bid: entry.bid,
            camp_id: entry.camp_id,
            panel_type: entry.panel_type,
            cli_type: entry.cli_type,
            title: entry.title.clone(),
            end_time: end.end_time,
            end_code: end.code,
        }
    }
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    channel: Channel,
    srv_id: String,
    rid: u32,
}

impl Scope {
    fn file_name(&self) -> String {
        // Python json.dumps(..., sort_keys=True) uses spaces in the hash input.
        let key = format!(
            r#"{{"channel": "{}", "rid": {}, "srv_id": "{}"}}"#,
            self.channel.id(),
            self.rid,
            self.srv_id
        );
        format!("{:x}.json", Sha256::digest(key.as_bytes()))
    }

    fn path(&self, root: &Path) -> PathBuf {
        root.join(FOLDER).join(self.file_name())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    first: bool,
    added: Vec<String>,
    removed: Vec<String>,
    changed: Vec<String>,
    captured_at: u32,
}

impl Change {
    fn between(previous: Option<&State>, current: &Catalog, captured_at: u32) -> Self {
        let mut delta = Self {
            first: previous.is_none(),
            added: Vec::new(),
            removed: Vec::new(),
            changed: Vec::new(),
            captured_at,
        };
        let old = previous.map(|state| &state.activities);
        for (bid, row) in current {
            match old.and_then(|rows| rows.get(bid)) {
                None => delta.added.push(bid.to_string()),
                Some(previous) if previous != row => delta.changed.push(bid.to_string()),
                _ => {}
            }
        }
        if let Some(old) = old {
            delta.removed.extend(
                old.keys()
                    .filter(|bid| !current.contains_key(bid))
                    .map(u32::to_string),
            );
        }
        delta
    }

    fn any_changes(&self) -> bool {
        !(self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty())
    }

    fn valid(&self) -> bool {
        self.any_changes()
            && [&self.added, &self.removed, &self.changed]
                .into_iter()
                .all(|ids| {
                    let mut previous = 0;
                    ids.iter().all(|id| {
                        id.parse::<u32>().is_ok_and(|value| {
                            let valid = value > previous && value.to_string() == *id;
                            previous = value;
                            valid
                        })
                    })
                })
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct State {
    schema: u8,
    scope: Scope,
    captured_at: u32,
    activities: Catalog,
    history: Vec<Change>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    #[serde(flatten)]
    delta: Change,
    history: Vec<Change>,
    pub previous_at: Option<u32>,
    pub count: usize,
    pub delay: u32,
}

fn bad() -> String {
    "活动发现记录未保存，原记录已保留".into()
}

fn parse_snapshot(raw: &[u8]) -> Result<State, String> {
    if raw.len() as u64 > MAX_BYTES {
        return Err(bad());
    }
    let value = strict_json_value(raw).map_err(|_| bad())?;
    let state: State = serde_json::from_value(value).map_err(|_| bad())?;
    if state.schema != 1
        || state.scope.rid == 0
        || !valid_server_id(&state.scope.srv_id)
        || state.activities.len() > 5_000
        || state
            .activities
            .iter()
            .any(|(bid, row)| *bid == 0 || row.bid != *bid)
        || state.history.len() > HISTORY_SIZE
        || state.history.iter().any(|entry| !entry.valid())
    {
        return Err(bad());
    }
    Ok(state)
}

pub(crate) fn is_snapshot_file(name: &str) -> bool {
    name.strip_suffix(".json").is_some_and(|key| {
        key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

pub(crate) fn validate_transfer_snapshot(name: &str, raw: &[u8]) -> Result<(), String> {
    let state = parse_snapshot(raw)?;
    if state.scope.file_name() != name {
        return Err(bad());
    }
    Ok(())
}

fn read(path: &Path, scope: &Scope) -> Result<Option<State>, String> {
    let Some(raw) = diagnostic_file(path, MAX_BYTES).map_err(|_| bad())? else {
        return Ok(None);
    };
    let state = parse_snapshot(&raw)?;
    if state.scope != *scope {
        return Err(bad());
    }
    Ok(Some(state))
}

fn delay(catalog: &Catalog, now: u32) -> u32 {
    catalog
        .values()
        .filter(|row| row.end_time != 0)
        .map(|row| {
            if row.end_time <= now {
                30
            } else {
                (row.end_time - now).saturating_add(2)
            }
        })
        .fold(POLL_SECONDS, u32::min)
        .max(5)
}

pub(super) fn record(
    root: &Path,
    legacy: Option<&Path>,
    channel: Channel,
    role: &Role,
    captured_at: u32,
    catalog: &Catalog,
) -> Result<Report, String> {
    if role.rid == 0 || !valid_server_id(&role.server_id) {
        return Err("活动发现缺少有效角色身份".into());
    }
    let scope = Scope {
        channel,
        srv_id: role.server_id.clone(),
        rid: role.rid,
    };
    let path = scope.path(root);
    let folder = root.join(FOLDER);
    let lock_path = folder.join("activity-discovery.lock");
    let _generation =
        crate::migration::generation::write_lease(&root.join(FOLDER)).map_err(|_| bad())?;
    no_redirect(&lock_path).map_err(|_| bad())?;
    fs::create_dir_all(&folder).map_err(|_| bad())?;
    no_redirect(&lock_path).map_err(|_| bad())?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|_| bad())?;
    fs2::FileExt::try_lock_exclusive(&lock).map_err(|_| bad())?;

    let native = read(&path, &scope)?;
    let replace = native.is_some();
    let previous = match (native, legacy) {
        (None, Some(source)) => read(&scope.path(source), &scope)?,
        (value, _) => value,
    };
    let previous_at = previous.as_ref().map(|state| state.captured_at);
    if previous_at.is_some_and(|at| at > captured_at) {
        return Err("活动发现时间早于已有记录，原记录已保留".into());
    }
    let delta = Change::between(previous.as_ref(), catalog, captured_at);
    let mut history = previous.map(|state| state.history).unwrap_or_default();
    if delta.any_changes() {
        history.push(delta.clone());
        if history.len() > HISTORY_SIZE {
            history.remove(0);
        }
    }
    let report = Report {
        delta,
        history,
        previous_at,
        count: catalog.len(),
        delay: delay(catalog, captured_at),
    };
    if replace && previous_at == Some(captured_at) && !report.delta.any_changes() {
        return Ok(report);
    }
    let state = State {
        schema: 1,
        scope,
        captured_at,
        activities: catalog.clone(),
        history: report.history.clone(),
    };
    let raw = serde_json::to_vec_pretty(&state).map_err(|_| bad())?;
    if raw.len() as u64 > MAX_BYTES {
        return Err(bad());
    }
    let mut temp = tempfile::NamedTempFile::new_in(&folder).map_err(|_| bad())?;
    temp.write_all(&raw).map_err(|_| bad())?;
    temp.as_file().sync_all().map_err(|_| bad())?;
    no_redirect(&path).map_err(|_| bad())?;
    if replace {
        let staged = temp.into_temp_path();
        crate::stargod::receipts::replace(&staged, &path).map_err(|_| bad())?;
    } else {
        temp.persist_noclobber(&path).map_err(|_| bad())?;
    }
    Ok(report)
}

pub(crate) fn record_category(
    root: &Path,
    legacy: Option<&Path>,
    channel: Channel,
    role: &Role,
    captured_at: u32,
    directory: &crate::transport::Packet,
    end_pages: &[crate::transport::Packet],
) -> Result<Report, String> {
    // The category runner already checks wire completeness and batch ownership.
    let directory = super::Directory::deserialize(directory.data.as_ref().ok_or_else(bad)?)
        .map_err(|_| bad())?;
    if directory.holiday_list.len() > 5000 {
        return Err(bad());
    }
    let mut ends = BTreeMap::new();
    for page in end_pages {
        let page = super::Ends::deserialize(page.data.as_ref().ok_or_else(bad)?)
            .map_err(|_| bad())?;
        for end in page.status {
            if ends.insert(end.bid, end).is_some() {
                return Err(bad());
            }
        }
    }
    let mut catalog = Catalog::new();
    for entry in directory.holiday_list {
        let end = ends.remove(&entry.bid).ok_or_else(bad)?;
        if entry.bid == 0 || catalog.insert(entry.bid, Row::new(&entry, &end)).is_some() {
            return Err(bad());
        }
    }
    if !ends.is_empty() {
        return Err(bad());
    }
    record(root, legacy, channel, role, captured_at, &catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        }
    }

    fn scope() -> Scope {
        Scope {
            channel: Channel::H365,
            srv_id: "ns_300".into(),
            rid: 7,
        }
    }

    fn row(bid: u32, end_time: u32) -> Row {
        Row {
            bid,
            camp_id: 1,
            panel_type: 2,
            cli_type: 3,
            title: format!("Act {bid}"),
            end_time,
            end_code: 0,
        }
    }

    #[test]
    fn activity_discovery_history_tracks_native_changes_and_limits_history() {
        let root = tempfile::tempdir().unwrap();
        let mut catalog = Catalog::from([(2, row(2, 0)), (10, row(10, 1080))]);
        let record =
            |at, rows: &Catalog| record(root.path(), None, Channel::H365, &role(), at, rows).unwrap();
        let first = record(1000, &catalog);
        assert!(first.delta.first);
        assert_eq!(first.delta.added, ["2", "10"]);
        assert_eq!(first.delay, 82);
        let duplicate = record(1001, &catalog);
        assert_eq!(duplicate.previous_at, Some(1000));
        assert!(!duplicate.delta.any_changes());
        catalog.remove(&2);
        catalog.insert(3, row(3, 0));
        catalog.get_mut(&10).unwrap().end_time = 2000;
        let changed = record(1002, &catalog);
        assert_eq!(changed.delta.added, ["3"]);
        assert_eq!(changed.delta.removed, ["2"]);
        assert_eq!(changed.delta.changed, ["10"]);
        for time in 1003..1040 {
            catalog.get_mut(&10).unwrap().camp_id = time;
            assert_eq!(record(time, &catalog).delta.changed, ["10"]);
        }
        let empty = record(1040, &Catalog::new());
        assert_eq!(empty.delta.removed, ["3", "10"]);
        let state = read(&scope().path(root.path()), &scope()).unwrap().unwrap();
        assert_eq!(state.history.len(), HISTORY_SIZE);
        assert_eq!(empty.history, state.history);
        assert_eq!(state.history.last().unwrap(), &empty.delta);
        assert!(state.activities.is_empty());
    }

    #[test]
    fn activity_discovery_history_import_is_read_only_and_scoped() {
        let legacy = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let legacy_path = legacy
            .path()
            .join(FOLDER)
            .join("0ccde94f93b851c1db174a54abcf6fa9a95a2acfb1e66d0d203a056076d6ffbb.json");
        assert_eq!(legacy_path, scope().path(legacy.path()));
        fs::create_dir(legacy.path().join(FOLDER)).unwrap();
        let original = br#"{"schema":1,"scope":{"channel":"h365","srv_id":"ns_300","rid":7},"capturedAt":1000,"activities":{"1":{"bid":1,"camp_id":1,"panel_type":2,"cli_type":3,"title":"Act 1","end_time":0,"end_code":0}},"history":[{"first":true,"added":["1"],"removed":[],"changed":[],"capturedAt":1000}]}"#;
        fs::write(&legacy_path, original).unwrap();
        let catalog = Catalog::from([(1, row(1, 0))]);
        let base = record(
            root.path(),
            Some(legacy.path()),
            Channel::H365,
            &role(),
            1001,
            &catalog,
        )
        .unwrap();
        assert_eq!(base.previous_at, Some(1000));
        assert!(!base.delta.any_changes());
        assert_eq!(fs::read(&legacy_path).unwrap(), original);
        for (channel, role) in [
            (Channel::Gjx, role()),
            (Channel::H365, Role { rid: 8, ..role() }),
            (
                Channel::H365,
                Role {
                    server_id: "ns_301".into(),
                    ..role()
                },
            ),
        ] {
            let result = record(
                root.path(),
                Some(legacy.path()),
                channel,
                &role,
                1001,
                &catalog,
            )
            .unwrap();
            assert!(result.delta.first);
        }
        assert_eq!(
            read(&scope().path(root.path()), &scope())
                .unwrap()
                .unwrap()
                .history
                .len(),
            1
        );
    }

    #[test]
    fn activity_discovery_history_refuses_malformed_foreign_and_old_snapshots() {
        let root = tempfile::tempdir().unwrap();
        let path = scope().path(root.path());
        let record = |at| {
            record(
                root.path(),
                None,
                Channel::H365,
                &role(),
                at,
                &Catalog::from([(1, row(1, 0))]),
            )
        };
        record(1000).unwrap();
        let before = fs::read(&path).unwrap();
        assert!(record(999).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        let foreign = String::from_utf8(before)
            .unwrap()
            .replace("ns_300", "ns_301");
        for corrupt in [foreign.as_bytes(), b"{", br#"{"schema":1,"schema":1}"#] {
            fs::write(&path, corrupt).unwrap();
            assert!(record(1001).is_err());
            assert_eq!(fs::read(&path).unwrap(), corrupt);
        }
    }

    #[test]
    fn activity_discovery_history_respects_end_boundary() {
        assert_eq!(delay(&Catalog::from([(1, row(1, 1004))]), 1000), 6);
        assert_eq!(delay(&Catalog::from([(1, row(1, 1001))]), 1000), 5);
        assert_eq!(delay(&Catalog::from([(1, row(1, 999))]), 1000), 30);
        assert_eq!(delay(&Catalog::from([(1, row(1, 0))]), 1000), 300);
    }

    #[test]
    fn activity_discovery_history_refuses_active_device_transfer() {
        let root = tempfile::tempdir().unwrap();
        let catalog = Catalog::from([(1, row(1, 0))]);
        record(root.path(), None, Channel::H365, &role(), 1000, &catalog).unwrap();
        let path = scope().path(root.path());
        let before = fs::read(&path).unwrap();
        let transfer = crate::migration::generation::Exclusive::acquire(root.path()).unwrap();
        assert!(record(root.path(), None, Channel::H365, &role(), 1001, &catalog).is_err());
        assert_eq!(fs::read(path).unwrap(), before);
        drop(transfer);
        record(root.path(), None, Channel::H365, &role(), 1001, &catalog).unwrap();
    }
}
