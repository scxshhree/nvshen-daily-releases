//! Formation attempts share the original native receipt database; no day grants a replay.
use super::*;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::path::Path;
const TABLE:&str="CREATE TABLE formation_receipts_v1 (id TEXT PRIMARY KEY,rid INTEGER NOT NULL,server TEXT NOT NULL,account TEXT NOT NULL,channel TEXT NOT NULL,mode TEXT NOT NULL,state TEXT NOT NULL,before_json TEXT NOT NULL,target_json TEXT NOT NULL,created INTEGER NOT NULL)";
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub mode: Mode,
    pub state: String,
    pub before: State,
    pub target: State,
    pub created: i64,
}
fn db_error() -> String {
    "布阵原交易记录不可用，未清空或重发".into()
}
fn schema(db: &Connection) -> Result<bool> {
    let sql:Option<String>=db.query_row("SELECT sql FROM sqlite_master WHERE name='formation_receipts_v1' COLLATE NOCASE AND type='table'",[],|r|r.get(0)).optional().map_err(|_|db_error())?;
    let Some(sql) = sql else {
        return Ok(false);
    };
    let normalize = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_lowercase()
    };
    if normalize(&sql)!=normalize(TABLE)||db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='formation_receipts_v1'",[],|r|r.get::<_,u32>(0)).map_err(|_|db_error())?!=0{return Err(db_error());}
    Ok(true)
}
fn read_rows(db: &Connection, rid: u32, server: &str) -> Result<Vec<Record>> {
    if !schema(db)? {
        return Ok(vec![]);
    }
    let mut statement=db.prepare("SELECT id,mode,state,before_json,target_json,created FROM formation_receipts_v1 WHERE rid=? AND server=? ORDER BY created DESC,id DESC LIMIT 1001").map_err(|_|db_error())?;
    let rows = statement
        .query_map(params![rid, server], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .map_err(|_| db_error())?;
    let mut out = Vec::new();
    for row in rows {
        let (id, mode, state, before, target, created) = row.map_err(|_| db_error())?;
        let mode: Mode = serde_json::from_value(json!(mode)).map_err(|_| db_error())?;
        let before: State = serde_json::from_str(&before).map_err(|_| db_error())?;
        let target: State = serde_json::from_str(&target).map_err(|_| db_error())?;
        if uuid::Uuid::parse_str(&id).is_err()
            || !matches!(
                state.as_str(),
                "attempted" | "confirmed" | "notSent" | "rejected"
            )
            || before.mode != mode
            || before.target(&target.teams)? != target
            || created < 0
        {
            return Err(db_error());
        }
        out.push(Record {
            id,
            mode,
            state,
            before,
            target,
            created,
        });
    }
    if out.len() > 1000 {
        return Err("布阵交易记录超过单页限制，请先保留原记录再检查".into());
    }
    Ok(out)
}
pub(crate) fn read(path: &Path, rid: u32, server: &str) -> Result<Vec<Record>> {
    crate::accounts::no_redirect(path).map_err(|_| db_error())?;
    if !path.try_exists().map_err(|_| db_error())? {
        return Ok(vec![]);
    }
    let custody = crate::settings::daily_complete::ReceiptJournalCustody::capture_existing(path)?;
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| db_error())?;
    db.busy_timeout(crate::run_scope::live_window(1, 30))
        .map_err(|_| db_error())?;
    custody.require_same_file(Path::new(db.path().ok_or_else(db_error)?))?;
    let records = read_rows(&db, rid, server)?;
    custody.current()?;
    Ok(records)
}
pub(crate) struct Pending {
    pub id: String,
    pub before: State,
    pub target: State,
    rid: u32,
    server: String,
    account: String,
    channel: String,
    created: i64,
    db: Connection,
    custody: crate::settings::daily_complete::ReceiptJournalCustody,
}
impl Pending {
    pub(crate) fn reserve(
        path: &Path,
        rid: u32,
        server: &str,
        account: &str,
        channel: &str,
        before: &State,
        target: &State,
        now: i64,
    ) -> Result<Self> {
        let physical = crate::settings::daily_complete::FreeJournalCustody::capture(path)?;
        physical.ensure_present()?;
        let mut db = Connection::open(path).map_err(|_| db_error())?;
        db.busy_timeout(crate::run_scope::live_window(1, 30))
            .map_err(|_| db_error())?;
        let custody =
            crate::settings::daily_complete::ReceiptJournalCustody::capture_existing(path)?;
        custody.require_same_file(Path::new(db.path().ok_or_else(db_error)?))?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| db_error())?;
        if !schema(&tx)? {
            tx.execute_batch(TABLE).map_err(|_| db_error())?;
        }
        let previous = read_rows(&tx, rid, server)?;
        if previous
            .iter()
            .any(|row| row.mode == before.mode && row.state == "attempted")
        {
            return Err("本角色此玩法有未确认的布阵请求，保留原记录，未重发".into());
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let old = serde_json::to_string(before).map_err(|_| db_error())?;
        let desired = serde_json::to_string(target).map_err(|_| db_error())?;
        tx.execute(
            "INSERT INTO formation_receipts_v1 VALUES (?,?,?,?,?,?,'attempted',?,?,?)",
            params![
                id,
                rid,
                server,
                account,
                channel,
                before.mode.key(),
                old,
                desired,
                now
            ],
        )
        .map_err(|_| db_error())?;
        custody.current()?;
        tx.commit().map_err(|_| db_error())?;
        custody.current()?;
        Ok(Self {
            id,
            before: before.clone(),
            target: target.clone(),
            rid,
            server: server.into(),
            account: account.into(),
            channel: channel.into(),
            created: now,
            db,
            custody,
        })
    }
    pub(crate) fn current(&self) -> Result<()> {
        self.custody.current()?;
        if !schema(&self.db)? {
            return Err(db_error());
        }
        let row:(String,u32,String,String,String,String,String,String,i64)=self.db.query_row(
            "SELECT state,rid,server,account,channel,mode,before_json,target_json,created FROM formation_receipts_v1 WHERE id=?",
            [&self.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?))).map_err(|_|db_error())?;
        let expected = (
            "attempted".into(),
            self.rid,
            self.server.clone(),
            self.account.clone(),
            self.channel.clone(),
            self.before.mode.key().into(),
            serde_json::to_string(&self.before).map_err(|_| db_error())?,
            serde_json::to_string(&self.target).map_err(|_| db_error())?,
            self.created,
        );
        if row != expected {
            return Err(db_error());
        }
        Ok(())
    }
    pub(crate) fn finish(&mut self, state: &str) -> Result<()> {
        if !matches!(state, "confirmed" | "notSent" | "rejected") {
            return Err(db_error());
        }
        self.current()?;
        let changed = self
            .db
            .execute(
                "UPDATE formation_receipts_v1 SET state=? WHERE id=? AND state='attempted'",
                params![state, self.id],
            )
            .map_err(|_| db_error())?;
        if changed != 1 {
            return Err(db_error());
        }
        self.custody.current()
    }
}

/// Owning semantic validation for a quiescent authenticated device transfer.
/// The caller preserves the entire SQLite file and exact original row bytes.
pub(crate) fn validate_transfer(db: &Connection) -> Result<()> {
    if !schema(db)? {
        return Ok(());
    }
    let mut query=db.prepare("SELECT id,rid,server,account,channel,mode,state,before_json,target_json,created FROM formation_receipts_v1 ORDER BY id").map_err(|_|db_error())?;
    let mut rows = query.query([]).map_err(|_| db_error())?;
    let mut count = 0usize;
    while let Some(row) = rows.next().map_err(|_| db_error())? {
        count += 1;
        if count > 100000 {
            return Err(db_error());
        }
        let id: String = row.get(0).map_err(|_| db_error())?;
        let rid: u32 = row.get(1).map_err(|_| db_error())?;
        let server: String = row.get(2).map_err(|_| db_error())?;
        let account: String = row.get(3).map_err(|_| db_error())?;
        let channel: String = row.get(4).map_err(|_| db_error())?;
        let mode: String = row.get(5).map_err(|_| db_error())?;
        let state: String = row.get(6).map_err(|_| db_error())?;
        let before: String = row.get(7).map_err(|_| db_error())?;
        let target: String = row.get(8).map_err(|_| db_error())?;
        let created: i64 = row.get(9).map_err(|_| db_error())?;
        let uuid = uuid::Uuid::parse_str(&id).map_err(|_| db_error())?;
        let mode: Mode = serde_json::from_value(json!(mode)).map_err(|_| db_error())?;
        if uuid.is_nil()
            || uuid.simple().to_string() != id
            || rid == 0
            || !crate::login::directory::valid_server_id(&server)
            || created <= 0
            || account.trim().is_empty()
            || account.len() > 256
            || account.chars().any(char::is_control)
            || serde_json::from_value::<crate::login::Channel>(json!(channel)).is_err()
            || before.len() > 1024 * 1024
            || target.len() > 1024 * 1024
            || !matches!(
                state.as_str(),
                "attempted" | "confirmed" | "notSent" | "rejected"
            )
        {
            return Err(db_error());
        }
        crate::spending::identity(&account, &channel, rid, &server).map_err(|_| db_error())?;
        let before: State = serde_json::from_str(&before).map_err(|_| db_error())?;
        let target: State = serde_json::from_str(&target).map_err(|_| db_error())?;
        if before.mode != mode
            || target.mode != mode
            || before == target
            || !before.party.is_empty()
            || before.round != 0
            || before.combat != 0
            || !mode.editable()
            || before.target(&target.teams)? != target
        {
            return Err(db_error());
        }
        for team in &before.teams {
            team.validate(mode)?;
        }
    }
    Ok(())
}
