//! Append-only execution summaries, separate from gameplay receipts.
use crate::{
    free_rewards::{Kind, Observation, ObservationState},
    login::{gateway::Role, service::ManualDailyPhase},
    tasks::Batch,
};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_DAILY_STEPS: usize = 128;
const MAX_DAILY_STEP_DETAIL: usize = 2048;
const MAX_RECORD_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub task: String,
    pub kind: Kind,
    pub done: usize,
    #[serde(default)]
    pub remaining_rewards: usize,
    pub detail: String,
    #[serde(default)]
    pub observations: Vec<Observation>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    pub task: String,
    pub write_result_unknown: bool,
    pub mirror_finalization_pending: bool,
}
impl Verification {
    pub(crate) fn from_summary(row: &crate::free_rewards::ResultSummary) -> Option<Self> {
        let write_result_unknown = row.basic_write_unresolved()
            || row.evidence.iter().any(|fact| fact["unknownWrite"].as_bool() == Some(true)
                || (row.task == "fastcombat" && fact["quickbattleReceipt"].is_string()
                    && fact["state"] == "attempted"));
        let mirror_finalization_pending = row.task == "giftcode"
            && row.evidence.iter().any(|fact| fact["mirrorFinalizationPending"].as_bool() == Some(true));
        (write_result_unknown || mirror_finalization_pending).then(|| Self {
            task: row.task.into(), write_result_unknown, mirror_finalization_pending,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StepSource {
    SelectedTasks,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualDailyHistoryStep {
    pub task: String,
    pub phase: ManualDailyPhase,
    pub detail: String,
}
impl ManualDailyHistoryStep {
    pub(crate) fn collect(steps: &mut Vec<Self>, task: &str, phase: ManualDailyPhase, detail: &str) {
        if steps.len() >= MAX_DAILY_STEPS {
            return;
        }
        let detail = if detail.len() <= MAX_DAILY_STEP_DETAIL {
            detail.to_owned()
        } else {
            let end = detail.floor_char_boundary(MAX_DAILY_STEP_DETAIL - 3);
            format!("{}...", &detail[..end])
        };
        steps.push(Self { task: task.to_owned(), phase, detail });
    }
}

#[derive(Clone, Default)]
pub(crate) struct ExecutionSteps(std::sync::Arc<std::sync::Mutex<Vec<ManualDailyHistoryStep>>>);
impl ExecutionSteps {
    pub(crate) fn observe(&self, admission: crate::tasks::ExecutionAdmission) -> crate::tasks::ExecutionAdmission {
        let collected = self.clone();
        admission.observe_manual_daily_row(move |step| {
            if let Ok(mut steps) = collected.0.lock() {
                ManualDailyHistoryStep::collect(&mut steps, &step.task, step.phase, &step.detail);
            }
        })
    }
    pub(crate) fn take(self) -> Vec<ManualDailyHistoryStep> {
        self.0.lock().map(|mut steps| std::mem::take(&mut *steps)).unwrap_or_default()
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    schema: u8,
    pub id: String,
    pub at: String,
    #[serde(with = "stored_role")]
    pub role: Role,
    pub generation: u64,
    pub results: Vec<Outcome>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verification: Vec<Verification>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<ManualDailyHistoryStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_source: Option<StepSource>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub caretaker_maintenance: bool,
    pub remaining: Vec<String>,
    pub stop_reason: Option<String>,
    pub resources_queried: usize,
}
// Gateway deserialization uses wire names; history reopens the serialized UI snapshot.
mod stored_role {
    use super::Role;
    use serde::{Deserialize, Serialize};
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Snapshot {
        rid: u32,
        server_id: String,
        name: String,
        level: u16,
    }
    pub fn serialize<S: serde::Serializer>(role: &Role, serializer: S) -> Result<S::Ok, S::Error> {
        role.serialize(serializer)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Role, D::Error> {
        let value = Snapshot::deserialize(deserializer)?;
        Ok(Role {
            rid: value.rid,
            server_id: value.server_id,
            name: value.name,
            level: value.level,
        })
    }
}
impl Record {
    pub fn failed_attempt(
        binding: &crate::accounts::Binding,
        remaining: Vec<String>,
        detail: String,
    ) -> Self {
        Self {
            schema: 1,
            id: uuid::Uuid::new_v4().to_string(),
            at: chrono::Utc::now().to_rfc3339(),
            role: Role {
                rid: binding.rid,
                server_id: binding.server_id.clone(),
                name: binding.name.clone(),
                level: 0,
            },
            generation: 0,
            results: vec![],
            verification: vec![],
            steps: vec![],
            step_source: None,
            caretaker_maintenance: false,
            remaining,
            stop_reason: Some(detail),
            resources_queried: 0,
        }
    }
    pub fn from_batch(batch: &Batch) -> Self {
        Self {
            schema: 1,
            id: uuid::Uuid::new_v4().to_string(),
            at: chrono::Utc::now().to_rfc3339(),
            role: batch.role.clone(),
            generation: batch.generation,
            results: batch
                .results
                .iter()
                .map(|row| Outcome {
                    task: row.task.into(),
                    kind: row.kind.clone(),
                    done: row.done,
                    remaining_rewards: row.remaining_rewards,
                    detail: row.detail.clone(),
                    observations: row.observations.clone(),
                })
                .collect(),
            verification: batch.results.iter().filter_map(Verification::from_summary).collect(),
            steps: vec![],
            step_source: None,
            caretaker_maintenance: false,
            remaining: batch.remaining.clone(),
            stop_reason: batch.stop_reason.clone(),
            resources_queried: batch.resources.as_ref().map_or(0, |row| row.fields.len()),
        }
    }
    pub fn has_issue(&self) -> bool {
        self.stored_issue_v1() || !self.verification.is_empty()
            || self.results.iter().any(|row| row.kind == Kind::Skipped || row.remaining_rewards > 0)
    }
    // Existing databases and rollback binaries use this exact index definition.
    fn stored_issue_v1(&self) -> bool {
        self.stop_reason.is_some()
            || !self.remaining.is_empty()
            || self.results.iter().any(|row| {
                matches!(row.kind, Kind::Failed | Kind::Pending | Kind::Deferred)
                    || row
                        .observations
                        .iter()
                        .any(|row| row.state != ObservationState::Info)
            })
    }
    fn valid(&self) -> bool {
        let key_valid = |key: &str| {
            !key.is_empty()
                && key.len() <= 64
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        };
        self.schema == 1
            && uuid::Uuid::parse_str(&self.id).is_ok()
            && chrono::DateTime::parse_from_rfc3339(&self.at).is_ok()
            && self.role.rid > 0
            && crate::login::directory::valid_server_id(&self.role.server_id)
            && !self.role.name.is_empty()
            && self.role.name.len() <= 512
            && self.results.len() <= 1000
            && self.verification.len() <= self.results.len()
            && self.verification.iter().all(|v| (v.write_result_unknown || v.mirror_finalization_pending)
                && (!v.mirror_finalization_pending || v.task=="giftcode")
                && self.results.iter().any(|r|r.task==v.task))
            && self.steps.len() <= MAX_DAILY_STEPS
            && self.steps.iter().all(|step| key_valid(&step.task) && step.detail.len() <= MAX_DAILY_STEP_DETAIL)
            && self.remaining.len() <= 1000
            && self.results.iter().all(|row| {
                key_valid(&row.task)
                    && row.detail.len() <= 16384
                    && row.done <= 100000
                    && row.remaining_rewards <= 100000
                    && row.observations.len() <= 10000
                    && row
                        .observations
                        .iter()
                        .all(|row| row.label.len() <= 512 && row.detail.len() <= 16384)
            })
            && self.remaining.iter().all(|key| key_valid(key))
            && self
                .stop_reason
                .as_ref()
                .is_none_or(|text| text.len() <= 16384)
    }
}
#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    pub offset: u32,
    pub limit: u16,
    pub role: String,
    pub issues_only: bool,
    #[serde(default)]
    pub date_from: Option<String>,
    #[serde(default)]
    pub date_to: Option<String>,
}
const FILTER_DATES: &str = "date(at_order / 1000000 - (at_order % 1000000 < 0), 'unixepoch', 'localtime') COLLATE BINARY";

pub(crate) fn dates<'a>(from: Option<&'a str>, to: Option<&'a str>) -> Result<(Option<&'a str>, Option<&'a str>), String> {
    let valid = |s: &str| {
        s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .is_ok_and(|date| date.format("%Y-%m-%d").to_string() == s)
    };
    let from = from.filter(|s| !s.is_empty());
    let to = to.filter(|s| !s.is_empty());
    if from.is_some_and(|s| !valid(s)) || to.is_some_and(|s| !valid(s))
        || from.zip(to).is_some_and(|(a, b)| a > b)
    {
        return Err("执行历史日期范围无效".into());
    }
    Ok((from, to))
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub rows: Vec<Record>,
    pub total: u64,
}
pub struct Store {
    path: PathBuf,
}
fn error() -> String {
    "执行历史无法读取或保存，原记录未重置".into()
}
impl Store {
    pub fn new(path: &Path) -> Self {
        Self { path: path.into() }
    }
    fn open(&self, write: bool) -> Result<Option<Connection>, String> {
        crate::accounts::no_redirect(&self.path).map_err(|_| error())?;
        if !write && !self.path.exists() {
            return Ok(None);
        }
        if let Some(parent) = self.path.parent() {
            crate::accounts::no_redirect(parent).map_err(|_| error())?;
            if write {
                std::fs::create_dir_all(parent).map_err(|_| error())?;
            }
        }
        let db = Connection::open_with_flags(
            &self.path,
            if write {
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
            } else {
                OpenFlags::SQLITE_OPEN_READ_ONLY
            },
        )
        .map_err(|_| error())?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| error())?;
        if write {
            db.pragma_update(None, "synchronous", "FULL")
                .map_err(|_| error())?;
            db.execute_batch("CREATE TABLE IF NOT EXISTS task_run_history (
                id TEXT PRIMARY KEY,at TEXT NOT NULL,role TEXT NOT NULL,issue INTEGER NOT NULL,
                protected TEXT NOT NULL,at_order INTEGER NOT NULL);
                CREATE INDEX IF NOT EXISTS task_run_history_time ON task_run_history(at_order DESC,id DESC);")
                .map_err(|_|error())?;
        }
        Ok(Some(db))
    }
    pub fn append(&self, record: &Record) -> Result<(), String> {
        if !record.valid() {
            return Err("执行历史内容无效，未保存".into());
        }
        let mut raw = zeroize::Zeroizing::new(serde_json::to_vec(record).map_err(|_| error())?);
        if raw.len() > MAX_RECORD_BYTES && !record.steps.is_empty() {
            // Optional trace must not displace the original result and verification.
            let mut summary = record.clone();
            summary.steps.clear();
            raw = zeroize::Zeroizing::new(serde_json::to_vec(&summary).map_err(|_| error())?);
        }
        if raw.len() > MAX_RECORD_BYTES {
            return Err("执行历史内容过大，未保存".into());
        }
        let protected = crate::credentials::protect(&raw).map_err(|_| error())?;
        let at_order = chrono::DateTime::parse_from_rfc3339(&record.at)
            .map_err(|_| error())?
            .timestamp_micros();
        let db = self.open(true)?.ok_or_else(error)?;
        db.execute(
            "INSERT INTO task_run_history VALUES (?,?,?,?,?,?)",
            params![
                record.id,
                record.at,
                record.role.name,
                i64::from(record.stored_issue_v1()),
                protected,
                at_order
            ],
        )
        .map_err(|_| error())?;
        Ok(())
    }
    pub fn get(&self, id: &str) -> Result<Option<Record>, String> {
        self.get_between(id, None, None)
    }
    pub fn get_between(&self, id: &str, from: Option<&str>, to: Option<&str>) -> Result<Option<Record>, String> {
        if uuid::Uuid::parse_str(id).is_err() {
            return Err("执行编号无效".into());
        }
        let (from, to) = dates(from, to)?;
        let Some(db) = self.open(false)? else { return Ok(None) };
        let mut stmt = db.prepare(&format!(
            "SELECT id,at,role,issue,protected,at_order FROM task_run_history
             WHERE id=?1 AND (?2 IS NULL OR {FILTER_DATES}>=?2) AND (?3 IS NULL OR {FILTER_DATES}<=?3)"
        )).map_err(|_| error())?;
        let mut cursor = stmt.query(params![id, from, to]).map_err(|_| error())?;
        cursor.next().map_err(|_| error())?.map(Self::read_record).transpose()
    }
    fn read_record(row: &rusqlite::Row<'_>) -> Result<Record, String> {
        let protected: String = row.get(4).map_err(|_| error())?;
        let raw = crate::credentials::unprotect(&protected).map_err(|_| error())?;
        Self::decode_record(row, &raw)
    }
    fn decode_record(row: &rusqlite::Row<'_>, raw: &[u8]) -> Result<Record, String> {
        if raw.len() > MAX_RECORD_BYTES {
            return Err(error());
        }
        let record: Record = serde_json::from_slice(raw).map_err(|_| error())?;
        if !record.valid()
            || record.id != row.get::<_, String>(0).map_err(|_| error())?
            || record.at != row.get::<_, String>(1).map_err(|_| error())?
            || record.role.name != row.get::<_, String>(2).map_err(|_| error())?
            || record.stored_issue_v1() != row.get::<_, bool>(3).map_err(|_| error())?
            || chrono::DateTime::parse_from_rfc3339(&record.at)
                .map_err(|_| error())?.timestamp_micros() != row.get::<_, i64>(5).map_err(|_| error())?
        {
            return Err(error());
        }
        Ok(record)
    }
    pub(crate) fn visit_for_diagnostics(
        &self, slots:usize, matches:impl Fn(&str,&str)->Result<bool,String>,
        mut receive:impl FnMut(Record)->Result<bool,String>,
    )->Result<Option<&'static str>,String>{
        let Some(db)=self.open(false)? else{return Ok(None)};
        // One ordered SQLite snapshot; do not decrypt unrelated roles or load the database into the ZIP.
        let mut stmt=db.prepare("SELECT id,at,role,issue,
            CASE WHEN length(CAST(protected AS BLOB))<=4000000 THEN protected END,at_order
            FROM task_run_history ORDER BY at_order DESC,id DESC LIMIT 1001").map_err(|_|error())?;
        let mut rows=stmt.query([]).map_err(|_|error())?;
        let (mut scanned,mut emitted,mut bytes)=(0,0,0usize);
        while let Some(row)=rows.next().map_err(|_|error())?{
            if scanned==1000{return Ok(Some("native-history-scan-limit"))} scanned+=1;
            let name=row.get_ref(2).map_err(|_|error())?.as_str().map_err(|_|error())?;
            let at=row.get_ref(1).map_err(|_|error())?.as_str().map_err(|_|error())?;
            if name.len()>512||at.len()>96{return Err(error());}
            if !matches(name,at)?{continue;}
            if emitted==slots{return Ok(Some("history-count-limit"));}
            let blob=row.get_ref(4).map_err(|_|error())?.as_str().map_err(|_|error())?;
            bytes=bytes.checked_add(blob.len()).ok_or_else(error)?;
            if bytes>64_000_000{return Ok(Some("native-history-scan-size-limit"));}
            if !receive(Self::read_record(row)?)?{return Ok(Some("history-size-limit"));}
            emitted+=1;
        }
        Ok(None)
    }
    pub fn list(&self, query: &Query) -> Result<Page, String> {
        if query.limit == 0 || query.limit > 200 || query.offset > 100000 || query.role.len() > 512
        {
            return Err("执行历史查询范围无效".into());
        }
        let (from, to) = dates(query.date_from.as_deref(), query.date_to.as_deref())?;
        let filter = format!("instr(role,?1)>0 AND (?2 IS NULL OR {FILTER_DATES}>=?2)
            AND (?3 IS NULL OR {FILTER_DATES}<=?3)");
        let Some(mut db) = self.open(false)? else {
            return Ok(Page {
                rows: vec![],
                total: 0,
            });
        };
        // Pagination metadata and records must come from the same SQLite snapshot.
        let tx = db.transaction().map_err(|_| error())?;
        if query.issues_only {
            // Older indexes omitted skipped and remaining-only tasks. Filter the original
            // protected summaries in order without rewriting any of their rows or counts.
            let mut stmt = tx.prepare(&format!("SELECT id,at,role,issue,protected,at_order FROM task_run_history
                WHERE {filter} ORDER BY at_order DESC,id DESC")).map_err(|_| error())?;
            let mut cursor = stmt.query(params![query.role, from, to]).map_err(|_| error())?;
            let mut rows = Vec::new();
            let mut total = 0u64;
            while let Some(row) = cursor.next().map_err(|_| error())? {
                let in_page = total >= u64::from(query.offset) && rows.len() < usize::from(query.limit);
                if !in_page && row.get::<_, bool>(3).map_err(|_| error())? {
                    total += 1;
                    continue;
                }
                let record = Self::read_record(row)?;
                if record.has_issue() {
                    total += 1;
                    if in_page { rows.push(record); }
                }
            }
            return Ok(Page { rows, total });
        }
        let total = tx
            .query_row(
                &format!("SELECT COUNT(*) FROM task_run_history WHERE {filter}"),
                params![query.role, from, to],
                |row| row.get(0),
            )
            .map_err(|_| error())?;
        let mut stmt = tx
            .prepare(&format!(
                "SELECT id,at,role,issue,protected,at_order FROM task_run_history
                 WHERE {filter} ORDER BY at_order DESC,id DESC LIMIT ?4 OFFSET ?5",
            ))
            .map_err(|_| error())?;
        let mut cursor = stmt
            .query(params![
                query.role,
                from,
                to,
                query.limit,
                query.offset
            ])
            .map_err(|_| error())?;
        let mut rows = vec![];
        while let Some(row) = cursor.next().map_err(|_| error())? {
            rows.push(Self::read_record(row)?);
        }
        Ok(Page { rows, total })
    }
}

#[path = "history_migration.rs"]
pub(crate) mod migration;
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    fn record(index: u8, failed: bool) -> Record {
        Record {
            schema: 1,
            id: uuid::Uuid::new_v4().to_string(),
            at: format!("2026-11-03T00:00:{index:02}+00:00"),
            role: Role {
                rid: u32::from(index) + 1,
                server_id: "ns_300".into(),
                name: format!("Fixture {index}"),
                level: 67,
            },
            generation: 1,
            results: vec![Outcome {
                task: "goldtouch".into(),
                kind: if failed {
                    Kind::Failed
                } else {
                    Kind::Completed
                },
                done: 1,
                remaining_rewards: 0,
                observations: vec![],
                detail: if failed {
                    "第二次结果未知，未重发"
                } else {
                    "独立确认"
                }
                .into(),
            }],
            verification: vec![],
            steps: vec![],
            step_source: None,
            caretaker_maintenance: false,
            remaining: if failed { vec!["mail".into()] } else { vec![] },
            stop_reason: failed.then(|| "第二次结果未知，未重发".into()),
            resources_queried: 0,
        }
    }
    fn query() -> Query {
        Query {
            limit: 20,
            ..Query::default()
        }
    }
    #[test]
    fn manual_daily_history_keeps_legacy_shape_and_bounds_optional_trace() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(&folder.path().join("history.sqlite3"));
        let old = record(0, false);
        assert!(serde_json::to_value(&old).unwrap().get("steps").is_none());
        store.append(&old).unwrap();
        assert!(store.get(&old.id).unwrap().unwrap().steps.is_empty());

        let mut row = record(1, true);
        let detail = "\u{65e5}".repeat(MAX_DAILY_STEP_DETAIL);
        for _ in 0..MAX_DAILY_STEPS + 1 {
            ManualDailyHistoryStep::collect(&mut row.steps, "goldtouch", ManualDailyPhase::Pending, &detail);
        }
        assert_eq!(row.steps.len(), MAX_DAILY_STEPS);
        assert!(row.steps.iter().all(|step| step.detail.len() <= MAX_DAILY_STEP_DETAIL && step.detail.ends_with("...")));
        store.append(&row).unwrap();
        assert_eq!(store.get(&row.id).unwrap().unwrap().steps.len(), MAX_DAILY_STEPS);

        let mut large = record(2, true);
        large.results = (0..120).map(|_| Outcome {
            detail: "a".repeat(16384),
            ..large.results[0].clone()
        }).collect();
        large.steps = row.steps;
        store.append(&large).unwrap();
        let saved = store.get(&large.id).unwrap().unwrap();
        assert!(saved.steps.is_empty());
        assert_eq!(saved.results.len(), large.results.len());
        assert_eq!(saved.stop_reason, large.stop_reason);
    }
    #[test]
    fn empty_read_creates_nothing_and_invalid_queries_never_create_a_store() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.sqlite3");
        let store = Store::new(&path);
        assert_eq!(store.list(&query()).unwrap().total, 0);
        assert!(!path.exists());
        assert!(store.list(&Query::default()).is_err());
        assert!(store.list(&Query { date_from: Some("2026-02-30".into()), ..query() }).is_err());
        assert!(store.get_between(&uuid::Uuid::new_v4().to_string(), Some("2026-11-02"), Some("2026-11-01")).is_err());
        assert!(!path.exists());
    }
    #[test]
    fn date_range_matches_display_day_for_pages_issues_and_exact_id() {
        use chrono::{Local, TimeZone};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.sqlite3");
        let store = Store::new(&path);
        let mut records = [record(0, false), record(1, true), record(2, true)];
        for (row, (day, hour, minute, second)) in records.iter_mut()
            .zip([(8, 0, 0, 0), (8, 23, 59, 59), (9, 0, 0, 0)])
        {
            row.at = Local.with_ymd_and_hms(2026, 11, day, hour, minute, second).single().unwrap()
                .with_timezone(&chrono::Utc).to_rfc3339();
            store.append(row).unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let day = "2026-11-08";
        let mut options = Query { date_from: Some(day.into()), date_to: Some(day.into()), limit: 1, ..query() };
        let page = store.list(&options).unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.rows[0].id, records[1].id);
        options.offset = 1;
        assert_eq!(store.list(&options).unwrap().rows[0].id, records[0].id);
        options.offset = 0;
        options.issues_only = true;
        let page = store.list(&options).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.rows[0].id, records[1].id);
        for (row, inside) in records.iter().zip([true, true, false]) {
            assert_eq!(store.get_between(&row.id, Some(day), Some(day)).unwrap().is_some(), inside);
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    #[test]
    fn protected_append_reopen_paging_filters_and_partial_counts_preserve_records() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.sqlite3");
        let store = Store::new(&path);
        for index in 0..4 {
            store.append(&record(index, index % 2 == 0)).unwrap();
        }
        let mut options = query();
        options.limit = 2;
        let page = Store::new(&path).list(&options).unwrap();
        assert_eq!(page.total, 4);
        assert_eq!(page.rows[0].role.name, "Fixture 3");
        options.offset = 2;
        let page = store.list(&options).unwrap();
        assert_eq!(page.rows[0].results[0].done, 1);
        assert!(page.rows[1].has_issue());
        options.offset = 0;
        options.issues_only = true;
        assert_eq!(store.list(&options).unwrap().total, 2);
        options.role = "Fixture 0".into();
        let page = store.list(&options).unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.rows[0].remaining, vec!["mail"]);
        assert!(!String::from_utf8_lossy(&std::fs::read(path).unwrap()).contains("第二次结果未知"));
    }
    #[test]
    fn duplicates_and_corrupt_metadata_do_not_replace_or_reset_history() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.sqlite3");
        let store = Store::new(&path);
        let value = record(1, true);
        store.append(&value).unwrap();
        assert!(store.append(&value).is_err());
        assert_eq!(store.list(&query()).unwrap().total, 1);
        Connection::open(&path)
            .unwrap()
            .execute("UPDATE task_run_history SET issue=0", [])
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(store.list(&query()).is_err());
        assert!(store.get(&value.id).is_err());
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
    #[test]
    fn exact_history_id_reopens_original_beyond_first_page_among_identically_named_roles() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.sqlite3");
        let store = Store::new(&path);
        let unique = uuid::Uuid::new_v4().to_string();
        assert!(store.get("not-an-id").is_err());
        assert!(store.get(&unique).unwrap().is_none());
        assert!(!path.exists());
        let mut original = record(0, true);
        original.role.name = "同名角色".into();
        store.append(&original).unwrap();
        for i in 1..=21 {
            let mut newer = record(i, false);
            newer.role.name = original.role.name.clone();
            store.append(&newer).unwrap();
        }
        let reopened = Store::new(&path);
        let page = reopened.list(&Query {role: original.role.name.clone(), ..query()}).unwrap();
        assert_eq!(page.total, 22);
        assert!(page.rows.iter().all(|r| r.id != original.id));
        let found = reopened.get(&original.id).unwrap().unwrap();
        assert_eq!(found.role, original.role);
        assert_eq!(found.stop_reason, original.stop_reason);
        assert_eq!(found.results[0].done, 1);
        assert!(reopened.get(&unique).unwrap().is_none());
    }
    #[test]
    fn concurrent_appends_keep_independent_execution_ids() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("history.sqlite3");
        Store::new(&path).append(&record(0, false)).unwrap();
        let threads = (1..=4)
            .map(|index| {
                let path = path.clone();
                std::thread::spawn(move || Store::new(&path).append(&record(index, false)))
            })
            .collect::<Vec<_>>();
        for thread in threads {
            thread.join().unwrap().unwrap();
        }
        assert_eq!(Store::new(&path).list(&query()).unwrap().total, 5);
    }
    #[test]
    fn chronology_uses_instants_not_lexical_timezone_offsets() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(&folder.path().join("history.sqlite3"));
        let mut first = record(1, false);
        first.at = "2026-11-03T08:30:00+08:00".into();
        let mut second = record(2, false);
        second.at = "2026-11-03T01:00:00+00:00".into();
        store.append(&first).unwrap();
        store.append(&second).unwrap();
        assert_eq!(store.list(&query()).unwrap().rows[0].id, second.id);
    }
    #[test]
    fn ready_rewards_left_by_a_limit_remain_in_issue_filter() {
        for kind in [Kind::Pending, Kind::Deferred] {
            let folder = tempfile::tempdir().unwrap();
            let store = Store::new(&folder.path().join("history.sqlite3"));
            let mut value = record(1, false);
            value.results[0].kind = kind;
            value.results[0].remaining_rewards = 2;
            store.append(&value).unwrap();
            let mut options = query();
            options.issues_only = true;
            let page = store.list(&options).unwrap();
            assert_eq!(page.total, 1);
            assert_eq!(page.rows[0].results[0].done, 1);
            assert_eq!(page.rows[0].results[0].remaining_rewards, 2);
        }
    }
    #[test]
    fn history113_legacy_skip_and_remaining_count_in_the_right_page_without_changing_bytes() {
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("history.sqlite3");
        let store=Store::new(&path);
        let mut ids=Vec::new();
        for (index,kind,left) in [(1,Kind::Skipped,0),(2,Kind::Ready,0),(3,Kind::Queried,2),(4,Kind::Failed,0)] {
            let mut row=record(index,false);
            row.results[0].kind=kind;row.results[0].remaining_rewards=left;row.results[0].done=0;
            store.append(&row).unwrap();
            ids.push(row.id);
        }
        let bytes=std::fs::read(&path).unwrap();
        assert_eq!(Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
            .query_row("SELECT SUM(issue) FROM task_run_history",[],|r|r.get::<_,u32>(0)).unwrap(),1);
        for (offset,expected) in [Some(&ids[3]),Some(&ids[2]),Some(&ids[0]),None].into_iter().enumerate() {
            let page=store.list(&Query{issues_only:true,limit:1,offset:offset as u32,..query()}).unwrap();
            assert_eq!(page.total,3);
            assert_eq!(page.rows.first().map(|r|&r.id),expected);
        }
        let old=store.get(&ids[0]).unwrap().unwrap();
        assert!(old.has_issue() && old.verification.is_empty());
        assert_eq!(std::fs::read(path).unwrap(),bytes);
    }
    #[test]
    fn history113_reopening_original_results_preserves_pending_write_and_mirror_without_promoting_counts() {
        use crate::free_rewards::ResultSummary;
        use serde_json::json;
        let mut basic=ResultSummary::failure("goldtouch","原结果".into());
        basic.done=1;
        basic.evidence=vec![json!({"attempted":true,"confirmed":false})];
        let mut mirror=ResultSummary::failure("giftcode","本地收尾".into());
        mirror.evidence=vec![json!({"unknownWrite":false,"mirrorFinalizationPending":true})];
        let mut accounted=ResultSummary::failure("fastcombat","旧账保守计入".into());
        accounted.evidence=vec![json!({"accounted":true})];
        let mut not_sent=ResultSummary::failure("sign","未发出".into());
        not_sent.evidence=vec![json!({"attempted":true,"notSent":true})];
        let mut rejected=ResultSummary::failure("dailygift","已拒绝".into());
        rejected.evidence=vec![json!({"attempted":true,"rejected":true})];
        let mut raw=ResultSummary::failure("sweep","未核实".into());
        raw.evidence=vec![json!({"unknownWrite":true})];
        let batch=Batch{role:record(1,false).role,generation:1,resources:None,
            results:vec![basic,mirror,accounted,not_sent,rejected,raw],remaining:vec![],stop_reason:None,
            history_error:None,history_id:None,inventory:None,recruit180:vec![]};
        let dir=tempfile::tempdir().unwrap();
        let store=Store::new(&dir.path().join("history.sqlite3"));
        let row=Record::from_batch(&batch);
        store.append(&row).unwrap();
        let reopened=store.get(&row.id).unwrap().unwrap();
        let flags=reopened.verification.iter().map(|v|(v.task.as_str(),v.write_result_unknown,v.mirror_finalization_pending)).collect::<Vec<_>>();
        assert_eq!(flags,[("goldtouch",true,false),("giftcode",false,true),("sweep",true,false)]);
        assert_eq!(reopened.results.iter().map(|r|r.done).sum::<usize>(),1);
        assert!(reopened.results.iter().all(|r|r.kind==Kind::Failed));
    }
}
