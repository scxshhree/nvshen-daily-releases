//! Compatible expected awards in the original database, never wallet or spending proof.
use crate::free_rewards::dispatch_claim_native::{self,Order, Quote, Settlement};
use crate::transport::{guildbox_native::PaidOwner,Packet};
#[derive(Clone)]
struct Admission {owner:PaidOwner}
impl Admission {
    fn recheck(&self)->Result<(),String> {self.owner.current()}
    fn check_result_custody(&self)->Result<(),String> {self.owner.journal_current()}
    fn folder(&self)->&std::path::Path {self.owner.admission().source_folder().expect("sealed native mutation source")}
}
use rusqlite::{params, Connection, OpenFlags, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs::File, io::Read, path::PathBuf, time::Duration};

const RULES_PIN: &str = "fad7872b1871155e37d7383c94f8228131d763460d54c8d6e506abe9d0db234e";
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    day: i64,
    diamonds: Option<i64>,
    state: String,
}
pub(crate) struct Prepared {
    admission: Admission,
    identity: String,
    quote: Quote,
    rows: BTreeMap<u32, (String, Row)>,
}
fn error() -> String {
    "Original dispatch expected-reward statistics unavailable; rows retained".into()
}
pub(crate) fn key(order: &Order) -> Result<String, String> {
    let raw = serde_json::to_vec(&(order.order_id, order.order_bid, order.end_time))
        .map_err(|_| error())?;
    Ok(format!("{:x}", Sha256::digest(raw)))
}
fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}
fn recheck(admission: &Admission, result_only: bool) -> Result<(), String> {
    if result_only { admission.check_result_custody() } else { admission.recheck() }
}
fn path_kind(admission: &Admission, result_only: bool) -> Result<PathBuf, String> {
    recheck(admission, result_only)?;
    let path = admission.folder().join("diamond_spending.sqlite3");
    crate::accounts::no_redirect(&path).map_err(|_| error())?;
    let metadata = path.metadata().map_err(|_| error())?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(error());
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        crate::accounts::no_redirect(
            &admission
                .folder()
                .join(format!("diamond_spending.sqlite3{suffix}")),
        )
        .map_err(|_| error())?;
    }
    Ok(path)
}
fn validate(db: &Transaction<'_>, identity: &str) -> Result<(), String> {
    if !valid_hash(identity) {
        return Err(error());
    }
    let mut statement = db
        .prepare("PRAGMA table_info(dispatch_rewards)")
        .map_err(|_| error())?;
    let columns = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .map_err(|_| error())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| error())?;
    let expected: [(String, String, i64, i64); 5] = [
        ("identity", "TEXT", 1, 1),
        ("order_key", "TEXT", 1, 2),
        ("day", "INTEGER", 1, 0),
        ("diamonds", "INTEGER", 0, 0),
        ("state", "TEXT", 1, 0),
    ]
    .map(|(name, kind, nonnull, pk)| (name.to_string(), kind.to_string(), nonnull, pk));
    if columns != expected {
        return Err("Original dispatch_rewards schema missing or changed".into());
    }
    let definition:String=db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='dispatch_rewards'",[],|row|row.get(0)).map_err(|_|error())?;
    let normalized=definition.chars().filter(|c|!c.is_whitespace()).flat_map(char::to_lowercase).collect::<String>().replace("ifnotexists","");
    if normalized!="createtabledispatch_rewards(identitytextnotnull,order_keytextnotnull,dayintegernotnull,diamondsinteger,statetextnotnull,primarykey(identity,order_key))" {return Err(error());}
    let triggers:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='dispatch_rewards'",[],|row|row.get(0)).map_err(|_|error())?;
    let mut statement=db.prepare("PRAGMA index_list(dispatch_rewards)").map_err(|_|error())?;
    let indexes=statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?))).map_err(|_|error())?
        .collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;
    if triggers!=0||indexes!=[("sqlite_autoindex_dispatch_rewards_1".into(),true,"pk".into(),false)] {return Err(error());}

    let mut statement = db
        .prepare("SELECT order_key,day,diamonds,state FROM dispatch_rewards WHERE identity=?")
        .map_err(|_| error())?;
    let rows = statement
        .query_map([identity], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|_| error())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| error())?;
    for (key, day, diamonds, state) in rows {
        if !valid_hash(&key)
            || !(18518..=47482).contains(&day)
            || diamonds.is_some_and(|amount| amount < 0)
            || !["pending", "assigned", "confirmed"].contains(&state.as_str())
        {
            return Err("Original dispatch expected-reward row is invalid".into());
        }
    }
    Ok(())
}
fn database<T>(
    admission: &Admission,
    identity: &str,
    operation: impl FnOnce(&Transaction<'_>) -> Result<T, String>,
) -> Result<T, String> {
    database_kind(admission, identity, false, operation)
}
fn database_kind<T>(
    admission: &Admission,
    identity: &str,
    result_only: bool,
    operation: impl FnOnce(&Transaction<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let original = path_kind(admission, result_only)?;
    let mut db = Connection::open_with_flags(
        &original,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| error())?;
    db.busy_timeout(Duration::from_secs(5))
        .map_err(|_| error())?;
    db.pragma_update(None, "synchronous", "FULL")
        .map_err(|_| error())?;
    let transaction = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| error())?;
    recheck(admission, result_only)?;
    if path_kind(admission, result_only)? != original {
        return Err(error());
    }
    let mut statement=transaction.prepare("SELECT type,sql FROM sqlite_master WHERE name='dispatch_rewards'").map_err(|_|error())?;
    let objects=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,Option<String>>(1)?))).map_err(|_|error())?
        .collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;drop(statement);
    if objects.is_empty() {
        transaction.execute_batch("CREATE TABLE dispatch_rewards (identity TEXT NOT NULL,order_key TEXT NOT NULL,day INTEGER NOT NULL,diamonds INTEGER,state TEXT NOT NULL,PRIMARY KEY(identity,order_key))").map_err(|_|error())?;
    }else if objects.len()!=1||objects[0].0!="table" {return Err(error());}
    validate(&transaction, identity)?;
    let output = operation(&transaction)?;
    recheck(admission, result_only)?;
    transaction.commit().map_err(|_| error())?;
    Ok(output)
}
fn awards(admission: &Admission) -> Result<BTreeMap<u32, Option<i64>>, String> {
    let source = admission.folder().join("dispatch_cfg.json");
    crate::accounts::no_redirect(&source).map_err(|_| error())?;
    let file = match File::open(&source) {
        Ok(file) => file,
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(_) => return Err(error()),
    };
    let metadata = file.metadata().map_err(|_| error())?;
    if !metadata.is_file() || metadata.len() > 4 * 1024 * 1024 {
        return Err(error());
    }
    let mut raw = vec![];
    file.take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut raw)
        .map_err(|_| error())?;
    if format!("{:x}", Sha256::digest(&raw)) != RULES_PIN {
        return Err("Original dispatch rule bytes differ; expected values were not guessed".into());
    }
    let rules: Value = serde_json::from_slice(&raw).map_err(|_| error())?;
    let rows = rules
        .get("orders")
        .and_then(Value::as_object)
        .ok_or_else(error)?;
    let mut result = BTreeMap::new();
    for (id, row) in rows {
        let id = id.parse::<u32>().map_err(|_| error())?;
        let amount = row
            .get("award")
            .and_then(Value::as_array)
            .and_then(|awards| {
                let mut total = 0i64;
                for award in awards {
                    let pair = award.as_array()?;
                    if pair.len() != 2 {
                        return None;
                    }
                    let item = pair[0].as_u64()?;
                    let amount = pair[1].as_i64().filter(|amount| *amount >= 0)?;
                    if item == 3 {
                        total = total.checked_add(amount)?;
                    }
                }
                Some(total)
            });
        result.insert(id, amount);
    }
    Ok(result)
}
fn prepare_admission(
    admission: &Admission,
    identity: &str,
    quote: &Quote,
    day: i64,
) -> Result<Prepared, String> {
    if !(18518..=47482).contains(&day) {
        return Err(error());
    }
    let awards = awards(admission)?;
    let rows = database(admission, identity, |db| {
        let mut rows = BTreeMap::new();
        for order in quote
            .state()
            .order_list
            .iter()
            .filter(|order| order.status == 3)
        {
            let key = key(order)?;
            let existing = db.query_row(
                "SELECT day,diamonds,state FROM dispatch_rewards WHERE identity=? AND order_key=?",
                params![identity, key],
                |row| {
                    Ok(Row {
                        day: row.get(0)?,
                        diamonds: row.get(1)?,
                        state: row.get(2)?,
                    })
                },
            );
            let row = match existing {
                Ok(row) => row,
                Err(rusqlite::Error::QueryReturnedNoRows) => {
                    let diamonds = awards.get(&order.order_bid).copied().flatten();
                    db.execute("INSERT INTO dispatch_rewards (identity,order_key,day,diamonds,state) VALUES (?,?,?,?,'pending')",
                        params![identity,key,day,diamonds]).map_err(|_| error())?;
                    Row {
                        day,
                        diamonds,
                        state: "pending".into(),
                    }
                }
                Err(_) => return Err(error()),
            };
            rows.insert(order.order_id, (key, row));
        }
        Ok(rows)
    })?;
    Ok(Prepared {
        admission: admission.clone(),
        identity: identity.into(),
        quote: quote.clone(),
        rows,
    })
}
impl Prepared {
    pub(crate) fn confirm(&self, settlement: &Settlement) -> Result<Value, String> {
        self.confirm_kind(settlement, false)
    }
    pub(crate) fn confirm_original(&self, settlement: &Settlement) -> Result<Value, String> {
        self.confirm_kind(settlement, true)
    }
    fn confirm_kind(&self, settlement: &Settlement, result_only: bool) -> Result<Value, String> {
        if !settlement.belongs_to(&self.quote) {
            return Err("Statistics settlement belongs to another dispatch quote".into());
        }
        database_kind(&self.admission, &self.identity, result_only, |db| {
            let mut amount = 0i64;
            let mut unknown = 0usize;
            for id in settlement.claimed() {
                let (key, before) = self.rows.get(id).ok_or_else(error)?;
                let current:Row = db.query_row("SELECT day,diamonds,state FROM dispatch_rewards WHERE identity=? AND order_key=?",
                    params![self.identity,key],|row| Ok(Row { day:row.get(0)?,diamonds:row.get(1)?,state:row.get(2)? }))
                    .map_err(|_| error())?;
                if &current != before {
                    return Err("Original dispatch statistics changed after preparation".into());
                }
                if current.state != "confirmed" {
                    let changed = db
                        .execute(
                            "UPDATE dispatch_rewards SET state='confirmed'
                        WHERE identity=? AND order_key=? AND day=? AND diamonds IS ? AND state=?",
                            params![
                                self.identity,
                                key,
                                current.day,
                                current.diamonds,
                                current.state
                            ],
                        )
                        .map_err(|_| error())?;
                    if changed != 1 {
                        return Err(error());
                    }
                }
                match current.diamonds {
                    Some(value) => amount = amount.checked_add(value).ok_or_else(error)?,
                    None => unknown += 1,
                }
            }
            Ok(
                json!({"kind":"configured-dispatch-rewards","orders":settlement.claimed().len(),
                "expectedDiamonds":amount,"unknownAmounts":unknown,
                "walletCreditProven":false,"spendingDebit":false,"originalSchemaPreserved":true}),
            )
        })
    }
}

pub(crate) fn prepare(owner:&PaidOwner)->Result<Prepared,String> {
    owner.current()?;
    if owner.plan().phase!=crate::guildbox::Phase::Voyage {return Err(error());}
    let quote=dispatch_claim_native::guildbox_quote(owner,owner.snapshot(),owner.packets())?;
    prepare_admission(&Admission {owner:owner.clone()},&owner.admission().identity()?,&quote,owner.admission().day().map_err(|_|error())?)
}
impl Prepared {
    pub(crate) fn confirm_native(&self,owner:&PaidOwner,after:&crate::guildbox::Snapshot,packets:&[Packet],ack:&Packet,history:&[Packet])->Result<Value,String> {
        owner.journal_current()?;
        if owner.attempt()!=self.admission.owner.attempt()||!owner.admission().same(self.admission.owner.admission()) {return Err(error());}
        let after=dispatch_claim_native::guildbox_quote(owner,after,packets)?;
        let cache=owner.packets().iter().chain(history.iter()).cloned().collect::<std::collections::VecDeque<_>>();
        let settled=dispatch_claim_native::settle(&self.quote,ack,&after,&cache)?;
        let facts=self.confirm_original(&settled)?;owner.journal_current()?;Ok(facts)
    }
}
