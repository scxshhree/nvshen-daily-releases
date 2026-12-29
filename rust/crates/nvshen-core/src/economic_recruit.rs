//! Durable recruitment attempts. Historical JSON never reconstructs live authority.
#[path="economic_recruit_cleanup.rs"]
pub(crate) mod cleanup;
#[path="economic_recruit_preflight130.rs"]
pub(crate) mod preflight;
#[path="economic_recruit_attempt193.rs"]
pub(crate) mod attempt193;
#[path="arena235_foreign.rs"]
mod arena235_foreign;
pub(super) use arena235_foreign::foreign_arena_for_day;
#[path="recruit_daily_recheck.rs"]
mod daily_recheck;
pub(super) fn record_daily_reset(db:&Connection,journal:&Journal,day:i64,packets:&[Packet;4])->Result<usize,Error>{
    daily_recheck::record_reset(db,journal,day,packets)
}
pub(super) use arena235_foreign::{foreign_labyrinth,foreign_interstellar,foreign_helper,foreign_blackshop,foreign_guildsecret,foreign_recruit_socket,foreign_cleanup_socket,foreign_bossrealm,foreign_endless2,foreign_arena235,foreign_arena_completion,foreign_owned_arena_battle,foreign_owned_arena_control,foreign_guildboss,foreign_heaven,foreign_guildbox,foreign_element};
use super::{Error, Journal};
use crate::{codec::Codec, recruit_domain::Consumption, transport::Packet};
use crate::transport::recruit_native_read::action::{
    self, ActionCheck, ActionOwner, NativeAck, NativePublication, NativeSettlement,
    NativeUnsent, NativeWireEntry, PublicationCheck,
};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::PathBuf, time::Duration};

const DRAW: &str = "recruit_draw_attempts_v1";
#[cfg(all(test,windows))]
#[path="economic_cleanup145_fixture.rs"]
mod cleanup145_fixture;
#[cfg(all(test,windows))]
pub(crate) use cleanup145_fixture::coherent_omit_cleanup_wallet_update145;
const CLEANUP: &str = "recruit_cleanup_attempts_v1";
const MAX_JSON: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;
#[cfg(test)]
thread_local! {
    static BEFORE_HASH_CALLS260: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
#[cfg(test)]
pub(crate) fn before_hash_count260() -> u64 {
    BEFORE_HASH_CALLS260.with(std::cell::Cell::get)
}
const ENTRIES_SQL: &str = "CREATE TABLE IF NOT EXISTS entries (
    id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,category TEXT NOT NULL,
    reserved INTEGER NOT NULL,spent INTEGER,income INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL,created INTEGER NOT NULL,updated INTEGER NOT NULL)";
const COLUMNS: &[&str] = &[
    "id", "identity", "role_key", "day", "run_owner", "before_json", "state",
    "handoff_json", "wire_json", "ack_json", "known_json", "terminal_json",
    "debit_id", "version", "created", "updated",
];

fn digest(bytes: &[u8]) -> String { format!("{:X}", Sha256::digest(bytes)) }
fn hash_valid(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_lowercase())
}
fn identity_valid(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}
fn uuid_valid(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok_and(|id| !id.is_nil() && id.simple().to_string() == value)
}
fn encode<T: Serialize>(value: &T) -> Result<String, Error> {
    let encoded = serde_json::to_string(value).map_err(|_| Error::Invalid)?;
    if encoded.len() > MAX_JSON { return Err(Error::Invalid); }
    Ok(encoded)
}
fn decode<T: for<'de> Deserialize<'de> + Serialize>(raw: &str) -> Result<T, Error> {
    #[cfg(test)]
    let _deep_json_decode=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.recruit-json-decode");
    if raw.len() > MAX_JSON { return Err(Error::Storage); }
    let parsed: T = serde_json::from_str(raw).map_err(|_| Error::Storage)?;
    // This also rejects duplicate keys, alternate encodings and unknown fields.
    if encode(&parsed).map_err(|_| Error::Storage)? != raw { return Err(Error::Storage); }
    Ok(parsed)
}
fn native_error(_: impl std::fmt::Display) -> Error { Error::Proof }
fn integer(value: &Value, key: &str) -> Result<u32, Error> {
    value.get(key).and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok()).ok_or(Error::Storage)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Fact {
    command: u16,
    sequence: u64,
    body: Vec<u8>,
    body_sha256: String,
    data: Value,
}
impl Fact {
    fn capture(packet: &Packet) -> Result<Self, Error> {
        let data = crate::economic_resources::complete_native_packet(
            Codec::bundled().map_err(|_| Error::Proof)?, packet,
        ).map_err(native_error)?;
        if packet.sequence == 0 { return Err(Error::Proof); }
        Ok(Self { command:packet.command, sequence:packet.sequence,
            body:packet.body.to_vec(), body_sha256:digest(&packet.body), data:data.clone() })
    }
    fn validate(&self) -> Result<(), Error> {
        let packet = Packet { command:self.command, sequence:self.sequence,
            body:self.body.clone().into(), data:Some(self.data.clone()), tail:Vec::new().into() };
        if self.sequence == 0 || digest(&self.body) != self.body_sha256
            || Self::capture(&packet).map_err(|_| Error::Storage)? != *self
        { return Err(Error::Storage); }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Before {
    schema: u8,
    family: String,
    journal: PathBuf,
    account: String,
    channel: String,
    rid: u32,
    server: String,
    run: String,
    attempt: String,
    timestamp: i64,
    day: i64,
    source: Value,
    original_before: Value,
    proposal: Value,
    command: u16,
    request: Value,
    body: Vec<u8>,
    clock: Fact,
    wallet: Option<Fact>,
    amount: u32,
    policy: Option<Value>,
}
impl Before {
    fn is_daily_cleanup(&self)->bool {
        self.family=="cleanup" && self.amount==0 && self.command==11076 && self.policy.is_none()
            && self.original_before["pendingIntent"]["kind"]=="original-planner-pending-single"
            && self.original_before["pendingIntent"]["options"]["allow_gold"]==false
            && self.proposal["selected"].as_array().is_some_and(|selected| {
                (1..=3).contains(&selected.len()) && self.proposal["requiredDeficit"]==selected.len()
                    && self.request["list"].as_array().is_some_and(|list|list.len()==selected.len())
            })
    }
    fn is_no_diamond_daily(&self)->bool {
        self.family=="draw" && self.amount==0 && self.original_before["daily"]["command"]==10400
            && self.proposal["originalOptions"]["allow_gold"]==false
            && matches!(self.request["group_id"].as_u64(),Some(100|300))
            && matches!(self.request["recruit_type"].as_u64(),Some(1|4))
    }
    fn from_actor(check: &mut ActionCheck<'_>) -> Result<Self, Error> {
        check.recheck().map_err(native_error)?;
        let owner = check.owner();
        owner.check_original().map_err(native_error)?;
        let amount = match owner.proposal().consumption() {
            Consumption::Free { .. } | Consumption::OwnedItem { .. }
            | Consumption::Friendship { .. } => 0,
            paid if paid.paid_total()==Some(220) => 220,
            _ => return Err(Error::Proof),
        };
        let before = Self {
            schema:1, family:"draw".into(), journal:owner.journal_path().into(),
            account:owner.account().into(), channel:owner.channel().into(),
            rid:owner.rid(), server:owner.server().into(),
            run:owner.run_id().simple().to_string(), attempt:owner.attempt_id().simple().to_string(),
            timestamp:owner.timestamp(), day:owner.day().map_err(native_error)?,
            source:owner.source_evidence(), original_before:owner.before_evidence(),
            proposal:owner.proposal().evidence(), command:23201,
            request:owner.proposal().request_values(),
            body:Codec::bundled().map_err(|_| Error::Proof)?.encode(
                23201, &owner.proposal().request_values(),
            ).map_err(|_| Error::Proof)?,
            clock:Fact::capture(owner.clock_packet())?,
            wallet:owner.wallet_packet().map(Fact::capture).transpose()?,
            amount, policy:owner.policy().map(|policy| policy.evidence()),
        };
        before.validate()?;
        check.recheck().map_err(native_error)?;
        Ok(before)
    }
    fn identity(&self) -> Result<String, Error> {
        crate::spending::identity(&self.account,&self.channel,self.rid,&self.server)
            .map_err(|_| Error::Storage)
    }
    fn role_key(&self) -> Result<String, Error> {
        crate::legacy_giftcode::role_digest(self.rid,&self.server).map_err(|_| Error::Storage)
    }
    fn debit_id(&self) -> Option<String> {
        (self.amount != 0).then(|| format!("recruit-{}",self.attempt))
    }
    fn hash(&self) -> Result<String, Error> {
        #[cfg(test)]
        let _deep_before_hash=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.recruit-before-hash");
        #[cfg(test)]
        BEFORE_HASH_CALLS260.with(|count|count.set(count.get()+1));
        Ok(digest(encode(self)?.as_bytes()))
    }
    fn validate(&self) -> Result<(), Error> {
        self.validate_fields()?;
        if self.family == "cleanup" {
            cleanup::validate_before(self)?;
        }
        Ok(())
    }
    fn validate_fields(&self) -> Result<(), Error> {
        if self.schema != 1 || !["draw","cleanup"].contains(&self.family.as_str())
            || !crate::migration_lineage::historical_absolute(&self.journal)
            || crate::migration_lineage::historical_file_name(&self.journal) != Some("diamond_spending.sqlite3")
            || !uuid_valid(&self.run) || !uuid_valid(&self.attempt)
            || crate::spending::server_day(self.timestamp).map_err(|_| Error::Storage)? != self.day
            || !self.source.as_object().is_some_and(|value|!value.is_empty())
            || !self.original_before.as_object().is_some_and(|value|!value.is_empty())
        { return Err(Error::Storage); }
        self.identity()?;
        self.role_key()?;
        self.clock.validate()?;
        if self.clock.command != 1199 || i64::from(integer(&self.clock.data,"time")?) != self.timestamp {
            return Err(Error::Storage);
        }
        if Codec::bundled().map_err(|_| Error::Storage)?.encode(self.command,&self.request)
            .map_err(|_| Error::Storage)? != self.body
        { return Err(Error::Storage); }
        if let Some(wallet) = &self.wallet {
            wallet.validate()?;
            if wallet.command != 10302 { return Err(Error::Storage); }
        }
        if self.family == "cleanup" {
            return self.validate_cleanup_fields();
        }
        if self.command != 23201 || self.proposal["request"] != self.request
            || !self.request.as_object().is_some_and(|value|value.len() == 3)
            || ![100,200,300].contains(&integer(&self.request,"group_id")?)
            || integer(&self.request,"times")? != 1
        { return Err(Error::Storage); }
        crate::recruit_domain::RecruitOptions::parse(Some(&self.proposal["originalOptions"]))
            .map_err(|_| Error::Storage)?;
        match integer(&self.request,"recruit_type")? {
            1 if self.amount == 0 => {
                if self.proposal["consumption"].get("Free").is_none()
                    || integer(&self.request,"group_id")? == 200
                { return Err(Error::Storage); }
            },
            4 if self.amount == 0 => {
                let item = &self.proposal["consumption"]["OwnedItem"];
                let friend = &self.proposal["consumption"]["Friendship"];
                let pool = integer(&self.request,"group_id")?;
                if !((pool == 100 && integer(item,"base_id").ok() == Some(10401)
                    || pool == 300 && integer(item,"base_id").ok() == Some(10403))
                    && integer(item,"quantity").ok() == Some(1)
                    || pool == 200 && integer(friend,"asset_id").ok() == Some(14)
                        && integer(friend,"quantity").ok() == Some(100))
                { return Err(Error::Storage); }
            },
            3 if self.amount == 220 => {
                let consumption:Consumption=serde_json::from_value(self.proposal["consumption"].clone())
                    .map_err(|_|Error::Storage)?;
                if serde_json::to_value(&consumption).map_err(|_|Error::Storage)?!=self.proposal["consumption"]
                    || self.original_before["consumption"]!=self.proposal["consumption"] {
                    return Err(Error::Storage);
                }
                self.wallet.as_ref().ok_or(Error::Storage)?;
                let policy = self.policy.as_ref().ok_or(Error::Storage)?;
                crate::settings::recruit_policy::validate_historical_paid(policy,&self.source["selection"],
                    &self.account,&self.channel,self.rid,&self.server).map_err(|_|Error::Storage)?;
                if integer(&self.request,"group_id")? != 300
                    || consumption.paid_total()!=Some(220)
                    || consumption.paid_balance(integer(&self.original_before["wallet"],"gold")?,
                        integer(&self.original_before["wallet"],"red_gold")?).is_none()
                    || self.proposal["originalOptions"]["allow_gold"] != true
                    || self.source["policy"]!=*policy
                    || self.source["selection"]["options"]!=self.proposal["originalOptions"]
                { return Err(Error::Storage); }
            },
            _ => return Err(Error::Storage),
        }
        Ok(())
    }
    fn ledger_amounts(&self,facts:&Value)->Result<(u32,u32),Error> {
        if self.proposal["consumption"].get("CombinedDiamonds").is_some() {
            let gold=integer(facts,"grossGoldDebit")?;
            let red=integer(facts,"grossRedGoldDebit")?;
            let income=integer(facts,"grossGoldIncome")?.checked_add(integer(facts,"grossRedGoldIncome")?)
                .ok_or(Error::Storage)?;
            let debit=gold.checked_add(red).ok_or(Error::Storage)?;
            if debit!=integer(facts,"grossDiamondDebit")? || income!=integer(facts,"grossDiamondIncome")? {
                return Err(Error::Storage);
            }
            Ok((debit,income))
        } else {Ok((integer(facts,"grossGoldDebit")?,integer(facts,"grossGoldIncome")?))}
    }
    fn validate_cleanup_fields(&self) -> Result<(), Error> {
        if self.command != 11076 || self.amount != 0 || self.policy.is_some()
            || !self.request.as_object().is_some_and(|value|value.len() == 1)
        { return Err(Error::Storage); }
        let ids = self.request["list"].as_array().ok_or(Error::Storage)?;
        let selected = self.proposal["selected"].as_array().ok_or(Error::Storage)?;
        if ids.is_empty() || ids.len() > 15 || ids.len() != selected.len() { return Err(Error::Storage); }
        let mut seen = BTreeSet::new();
        for (id, selected) in ids.iter().zip(selected) {
            let id = integer(id,"partner_id")?;
            if id == 0 || !seen.insert(id) || integer(selected,"id")? != id
                || !selected["rawSha256"].as_str().is_some_and(hash_valid)
            { return Err(Error::Storage); }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all="camelCase")]
struct Phase {
    attempt: String,
    before_sha256: String,
    request_sha256: String,
    phase: String,
    facts: Value,
}
impl Phase {
    fn from_witness(value: Value, before: &Before, phase: &str) -> Result<Self, Error> {
        let parsed: Self = serde_json::from_value(value).map_err(|_| Error::Proof)?;
        parsed.validate(before,phase).map_err(|_| Error::Proof)?;
        Ok(parsed)
    }
    fn validate(&self, before: &Before, phase: &str) -> Result<(), Error> {
        self.validate_links(before,phase,&before.hash()?,&digest(&before.body))
    }
    fn validate_links(&self,before:&Before,phase:&str,before_hash:&str,body_hash:&str)->Result<(),Error> {
        if self.attempt != before.attempt || self.before_sha256 != before_hash
            || self.request_sha256 != body_hash || self.phase != phase
            || !self.facts.as_object().is_some_and(|value|!value.is_empty())
        { return Err(Error::Storage); }
        Ok(())
    }
}

// One invocation reads the same multi-megabyte rosters at every SQLite boundary.
// Cache only the immutable decode, never pending state, role checks or live permissions.
type DecodedBefore = std::sync::Arc<Before>;
tokio::task_local! {
    static DECODED_ROSTERS: std::cell::RefCell<Vec<(Box<str>,DecodedBefore)>>;
}
pub(crate) async fn with_roster_reads<F:std::future::Future>(work:F)->F::Output {
    DECODED_ROSTERS.scope(std::cell::RefCell::new(Vec::new()),super::stonedun::with_sweep_reads(work)).await
}
fn read_before(raw:&str)->Result<DecodedBefore,Error> {
    if let Ok(Some(value))=DECODED_ROSTERS.try_with(|held| held.borrow().iter()
        .find(|(text,_)|text.as_ref()==raw).map(|(_,value)|value.clone())) {return Ok(value);}
    let parsed=DecodedBefore::new(decode(raw)?);
    if matches!(parsed.family.as_str(),"cleanup"|"draw") && raw.len()<=MAX_JSON {
        let _=DECODED_ROSTERS.try_with(|held| {
            let mut entries=held.borrow_mut();
            // The same chronological scan repeats at each boundary. Evicting
            // the oldest here made every single row a miss on the next scan.
            if entries.len()<32 && entries.iter().map(|(s,_)|s.len()).sum::<usize>()+raw.len()<=40*1024*1024 {
                entries.push((raw.into(),parsed.clone()));
            }
        });
    }
    Ok(parsed)
}
struct Row {
    rechecked: bool,
    before: DecodedBefore,
    before_json: String,
    state: String,
    handoff: Option<Phase>,
    wire: Option<Phase>,
    ack: Option<Phase>,
    known: Option<Phase>,
    terminal: Option<Phase>,
    debit_id: Option<String>,
    version: u32,
}
impl Row {
    fn pending(&self) -> bool { self.terminal.is_none() && !self.rechecked }
    fn phase_state(&self) -> Result<&'static str,Error> {
        if self.wire.is_some() && self.handoff.is_none()
            || self.ack.is_some() && self.wire.is_none()
            || self.known.is_some() && self.ack.is_none()
        { return Err(Error::Storage); }
        if let Some(terminal) = &self.terminal {
            match terminal.phase.as_str() {
                "complete" if self.known.is_some() => Ok("complete"),
                "not_sent" if self.wire.is_none() && self.ack.is_none() && self.known.is_none() => Ok("not_sent"),
                "not_sent" if self.before.is_no_diamond_daily() && self.debit_id.is_none()
                    && self.wire.is_some() && self.ack.is_none() && self.known.is_none()
                    && terminal.facts==json!({"socketRefusedBeforeWrite":true}) => Ok("not_sent"),
                _ => Err(Error::Storage),
            }
        } else if self.known.is_some() { Ok("known") }
        else if self.ack.is_some() { Ok("ack") }
        else if self.wire.is_some() { Ok("wire_entered") }
        else if self.handoff.is_some() { Ok("handed") }
        else { Ok("reserved") }
    }
    fn validate(&self, db: &Connection) -> Result<(), Error> {
        #[cfg(test)]
        let _deep_row_validate=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.recruit-row-validation");
        // The family-specific phase replay below also validates the entire original Before.
        self.before.validate_fields()?;
        let mut links=None;
        let mut validate_phase=|phase:&Phase,name:&str| {
            if links.is_none() {links=Some((digest(self.before_json.as_bytes()),digest(&self.before.body)));}
            let (before_hash,body_hash)=links.as_ref().ok_or(Error::Storage)?;
            phase.validate_links(&self.before,name,before_hash,body_hash)
        };
        for (phase,name) in [(&self.handoff,"handed"),(&self.wire,"wire_entered"),
            (&self.ack,"ack"),(&self.known,"known")]
        {
            if let Some(phase) = phase { validate_phase(phase,name)?; }
        }
        let expected = self.phase_state()?;
        if self.state != expected || self.version != u32::from(self.handoff.is_some())
            + u32::from(self.wire.is_some()) + u32::from(self.ack.is_some())
            + u32::from(self.known.is_some()) + u32::from(self.terminal.is_some())
            || self.debit_id != self.before.debit_id()
        { return Err(Error::Storage); }
        if let Some(terminal) = &self.terminal { validate_phase(terminal,expected)?; }
        if self.before.family == "draw" {
            let before = serde_json::to_value(self.before.as_ref()).map_err(|_| Error::Storage)?;
            let ack = self.ack.as_ref().map(serde_json::to_value).transpose().map_err(|_| Error::Storage)?;
            let known = self.known.as_ref().map(serde_json::to_value).transpose().map_err(|_| Error::Storage)?;
            let complete = self.terminal.as_ref().filter(|terminal|terminal.phase == "complete")
                .map(serde_json::to_value).transpose().map_err(|_| Error::Storage)?;
            let handoff=self.handoff.as_ref().map(serde_json::to_value).transpose().map_err(|_|Error::Storage)?;
            let wire=self.wire.as_ref().map(serde_json::to_value).transpose().map_err(|_|Error::Storage)?;
            action::validate_persisted_draw(&before,handoff.as_ref(),wire.as_ref(),ack.as_ref(),known.as_ref(),complete.as_ref())
                .map_err(|_| Error::Storage)?;
        } else if self.before.family == "cleanup" {
            cleanup::validate_row(self)?;
        }
        if let Some(id) = &self.debit_id {
            let debit: (String,i64,String,i64,Option<i64>,i64,String) = db.query_row(
                "SELECT identity,day,category,reserved,spent,income,state FROM entries WHERE id=?",
                [id], |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,
                    row.get(4)?,row.get(5)?,row.get(6)?)),
            ).map_err(|_| Error::Storage)?;
            let (state,spent,income) = if let Some(known) = &self.known {
                let (debit,income) = self.before.ledger_amounts(&known.facts)?;
                if debit != self.before.amount { return Err(Error::Storage); }
                ("confirmed",Some(i64::from(debit)),i64::from(income))
            } else if self.state == "not_sent" { ("cancelled",None,0) }
            else { ("pending",None,0) };
            if debit != (self.before.identity()?,self.before.day,"other".into(),220,spent,income,state.into()) {
                return Err(Error::Storage);
            }
        }
        Ok(())
    }
}

fn table_sql(table: &str) -> Result<&'static str, Error> {
    match table {
        DRAW => Ok("CREATE TABLE IF NOT EXISTS recruit_draw_attempts_v1 (
            id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,day INTEGER NOT NULL,
            run_owner TEXT NOT NULL,before_json TEXT NOT NULL,state TEXT NOT NULL,handoff_json TEXT,
            wire_json TEXT,ack_json TEXT,known_json TEXT,terminal_json TEXT,debit_id TEXT,
            version INTEGER NOT NULL,created INTEGER NOT NULL,updated INTEGER NOT NULL)"),
        CLEANUP => Ok("CREATE TABLE IF NOT EXISTS recruit_cleanup_attempts_v1 (
            id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,day INTEGER NOT NULL,
            run_owner TEXT NOT NULL,before_json TEXT NOT NULL,state TEXT NOT NULL,handoff_json TEXT,
            wire_json TEXT,ack_json TEXT,known_json TEXT,terminal_json TEXT,debit_id TEXT,
            version INTEGER NOT NULL,created INTEGER NOT NULL,updated INTEGER NOT NULL)"),
        _ => Err(Error::Storage),
    }
}
fn table_present(db: &Connection, table: &str) -> Result<bool, Error> {
    let found: Option<(String,String)> = db.query_row(
        "SELECT name,type FROM sqlite_master WHERE name=? COLLATE NOCASE",[table],|row|Ok((row.get(0)?,row.get(1)?)),
    ).optional().map_err(|_| Error::Storage)?;
    match found { None=>Ok(false),Some((name,kind)) if name==table && kind=="table"=>Ok(true),_=>Err(Error::Storage) }
}
fn normalized_sql(sql: &str) -> String {
    sql.split_whitespace().collect::<String>().to_ascii_uppercase().replace("IFNOTEXISTS","")
}
fn schema_table(db: &Connection, table: &str) -> Result<(), Error> {
    if !table_present(db,table)? { return Ok(()); }
    let sql: String = db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name=?",
        [table],|row|row.get(0)).map_err(|_| Error::Storage)?;
    if normalized_sql(&sql) != normalized_sql(table_sql(table)?) { return Err(Error::Storage); }
    let mut statement = db.prepare(&format!("PRAGMA table_info({table})")).map_err(|_| Error::Storage)?;
    let columns = statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,String>(2)?,
        row.get::<_,bool>(3)?,row.get::<_,Option<String>>(4)?,row.get::<_,u32>(5)?)))
        .map_err(|_| Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_| Error::Storage)?;
    if columns.len() != COLUMNS.len() || columns.iter().enumerate().any(|(index,column)| {
        let integer = ["day","version","created","updated"].contains(&column.0.as_str());
        let nullable = ["id","handoff_json","wire_json","ack_json","known_json","terminal_json","debit_id"]
            .contains(&column.0.as_str());
        column.0 != COLUMNS[index] || column.1 != if integer { "INTEGER" } else { "TEXT" }
            || column.2 == nullable || column.3.is_some() || column.4 != u32::from(index == 0)
    }) { return Err(Error::Storage); }
    let triggers: u32 = db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name=?",
        [table],|row|row.get(0)).map_err(|_| Error::Storage)?;
    if triggers != 0 { return Err(Error::Storage); }
    let mut statement = db.prepare(&format!("PRAGMA index_list({table})")).map_err(|_| Error::Storage)?;
    let indexes = statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,
        row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_| Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_| Error::Storage)?;
    let expected = [(format!("sqlite_autoindex_{table}_1"),true,"pk".to_string(),false),
        (format!("{table}_identity_state"),false,"c".to_string(),false),
        (format!("{table}_role_state"),false,"c".to_string(),false)];
    if indexes.len() != expected.len() || expected.iter().any(|index|!indexes.contains(index)) {
        return Err(Error::Storage);
    }
    for (index,_,origin,_) in &indexes {
        let expected: &[&str] = if origin == "pk" { &["id"] }
            else if index.ends_with("_identity_state") { &["identity","state"] }
            else { &["role_key","state"] };
        let mut query = db.prepare(&format!("PRAGMA index_info({index})")).map_err(|_| Error::Storage)?;
        let actual = query.query_map([],|row|row.get::<_,String>(2))
            .map_err(|_| Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_| Error::Storage)?;
        if actual.len() != expected.len()
            || actual.iter().zip(expected).any(|(actual,expected)|actual.as_str() != *expected)
        { return Err(Error::Storage); }
        if origin != "pk" {
            let sql: String = db.query_row("SELECT sql FROM sqlite_master WHERE type='index' AND name=?",
                [index],|row|row.get(0)).map_err(|_| Error::Storage)?;
            if normalized_sql(&sql) != normalized_sql(&format!("CREATE INDEX {index} ON {table}({})",expected.join(","))) {
                return Err(Error::Storage);
            }
        }
    }
    Ok(())
}
fn entries_schema(db: &Connection) -> Result<(), Error> {
    if !table_present(db,"entries")? { return Ok(()); }
    let sql: String = db.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='entries'",
        [],|row|row.get(0)).map_err(|_| Error::Storage)?;
    if normalized_sql(&sql) != normalized_sql(ENTRIES_SQL) { return Err(Error::Storage); }
    let triggers: u32 = db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='entries'",
        [],|row|row.get(0)).map_err(|_| Error::Storage)?;
    if triggers != 0 { return Err(Error::Storage); }
    let mut statement = db.prepare("PRAGMA table_info(entries)").map_err(|_| Error::Storage)?;
    let columns = statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,String>(2)?,
        row.get::<_,bool>(3)?,row.get::<_,Option<String>>(4)?,row.get::<_,u32>(5)?)))
        .map_err(|_| Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_| Error::Storage)?;
    let names = ["id","identity","day","category","reserved","spent","income","state","created","updated"];
    if columns.len() != names.len() || columns.iter().enumerate().any(|(index,column)| {
        column.0 != names[index]
            || column.1 != if [2,4,5,6,8,9].contains(&index) { "INTEGER" } else { "TEXT" }
            || column.2 != ![0,5].contains(&index)
            || column.3 != if index == 6 { Some("0".into()) } else { None }
            || column.4 != u32::from(index == 0)
    }) { return Err(Error::Storage); }
    let mut statement = db.prepare("PRAGMA index_list(entries)").map_err(|_| Error::Storage)?;
    let indexes = statement.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,
        row.get::<_,String>(3)?,row.get::<_,bool>(4)?)))
        .map_err(|_| Error::Storage)?.collect::<Result<Vec<_>,_>>().map_err(|_| Error::Storage)?;
    if indexes != [("sqlite_autoindex_entries_1".to_string(),true,"pk".to_string(),false)] {
        return Err(Error::Storage);
    }
    Ok(())
}
pub(crate) fn schema(db: &Connection) -> Result<(), Error> {
    super::story_sweep::validate_schema(db)?;
    super::pyramid::validate_schema(db)?;
    super::usegift::validate_schema(db)?;
    super::helper::validate_schema(db)?;
    super::heaven::validate_schema(db)?;
    super::bossrealm::validate_schema(db)?;
    super::guildsecret::validate_schema(db)?;super::labyrinth::validate_schema(db)?;
    super::endless2::validate_schema(db)?;
    super::guildbox::validate_schema(db)?;
    super::element::validate_schema(db)?;
    super::arena235::validate_schema(db)?;
    super::guildboss::validate_schema(db)?;
    table_present(db,"entries")?;
    schema_table(db,DRAW)?;
    schema_table(db,CLEANUP)?;
    if table_present(db,DRAW)? || table_present(db,CLEANUP)? {
        entries_schema(db)?;
    }
    Ok(())
}
fn create(db: &Connection) -> Result<(), Error> {
    entries_schema(db)?;
    schema(db)?;
    db.execute_batch(ENTRIES_SQL)
        .map_err(|_| Error::Storage)?;
    for table in [DRAW,CLEANUP] {
        if table_present(db,table)? { continue; }
        db.execute_batch(table_sql(table)?).map_err(|_| Error::Storage)?;
        db.execute_batch(&format!("CREATE INDEX {table}_identity_state ON {table}(identity,state);
            CREATE INDEX {table}_role_state ON {table}(role_key,state)"))
            .map_err(|_| Error::Storage)?;
    }
    schema(db)
}
fn validate_entries(db: &Connection) -> Result<(), Error> {
    #[cfg(test)]
    let _deep_entries=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.entries-validation");
    entries_schema(db)?;
    if !table_present(db,"entries")? { return Ok(()); }
    let mut statement = db.prepare("SELECT id,identity,day,category,reserved,spent,income,state,created,updated
        FROM entries ORDER BY rowid").map_err(|_| Error::Storage)?;
    let mut query = statement.query([]).map_err(|_| Error::Storage)?;
    let mut count = 0;
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
        count += 1;
        let id: String = row.get(0).map_err(|_| Error::Storage)?;
        let identity: String = row.get(1).map_err(|_| Error::Storage)?;
        let day: i64 = row.get(2).map_err(|_| Error::Storage)?;
        let category: String = row.get(3).map_err(|_| Error::Storage)?;
        let reserved: i64 = row.get(4).map_err(|_| Error::Storage)?;
        let spent: Option<i64> = row.get(5).map_err(|_| Error::Storage)?;
        let income: i64 = row.get(6).map_err(|_| Error::Storage)?;
        let state: String = row.get(7).map_err(|_| Error::Storage)?;
        let created: i64 = row.get(8).map_err(|_| Error::Storage)?;
        let updated: i64 = row.get(9).map_err(|_| Error::Storage)?;
        if count > MAX_ROWS || id.is_empty() || !identity_valid(&identity) || day <= 0
            || !crate::spending::CATEGORIES.contains(&category.as_str()) || reserved < 0
            || spent.is_some_and(|value|value < 0) || income < 0
            || !["pending","confirmed","accounted","cancelled"].contains(&state.as_str())
            || ["confirmed","accounted"].contains(&state.as_str()) && spent.is_none()
            || state=="pending" && (spent.is_some() || income != 0)
            // The original Python ledger also records a cancelled reservation
            // as spent=0. It carries no debit and never settles a pending row.
            || state=="cancelled" && (spent.is_some_and(|value|value!=0) || income != 0)
            || created <= 0 || updated < created
        { return Err(Error::Storage); }
    }
    Ok(())
}
fn rows(db: &Connection) -> Result<Vec<Row>, Error> {
    scoped_rows(db,None)
}
fn scoped_rows(db:&Connection,owner:Option<&super::role_owner::RoleOwner>)->Result<Vec<Row>,Error>{
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.recruit.rows");
    #[cfg(test)]
    let _deep_rows=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.recruit-rows");
    schema(db)?;
    if !table_present(db,DRAW)? && !table_present(db,CLEANUP)? {
        return Ok(Vec::new());
    }
    validate_entries(db)?;
    let mut rechecks = daily_recheck::load(db,owner)?;
    let mut rows = Vec::new();
    let mut pending_identities = BTreeSet::new();
    let mut pending_roles = BTreeSet::new();
    let mut attempts = BTreeSet::new();
    let mut debits = BTreeSet::new();
    for table in [DRAW,CLEANUP] {
        if !table_present(db,table)? { continue; }
        let mut statement = db.prepare(&format!("SELECT {} FROM {table} WHERE ?1 IS NULL OR identity=?1 OR role_key=?2 ORDER BY rowid",COLUMNS.join(",")))
            .map_err(|_| Error::Storage)?;
        let mut query = statement.query(params![owner.map(|o|o.identity()),owner.map(|o|o.role_key())]).map_err(|_| Error::Storage)?;
        while let Some(raw) = query.next().map_err(|_| Error::Storage)? {
            if rows.len() >= MAX_ROWS { return Err(Error::Storage); }
            #[cfg(test)]
            let deep_row_decode=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.recruit-row-decode");
            let before_json: String = raw.get(5).map_err(|_| Error::Storage)?;
            let before = read_before(&before_json)?;
            let optional = |index| -> Result<Option<Phase>,Error> {
                raw.get::<_,Option<String>>(index).map_err(|_| Error::Storage)?
                    .map(|value|decode(&value)).transpose()
            };
            let mut row = Row { rechecked:false,before,before_json,state:raw.get(6).map_err(|_| Error::Storage)?,
                handoff:optional(7)?,wire:optional(8)?,ack:optional(9)?,known:optional(10)?,
                terminal:optional(11)?,debit_id:raw.get(12).map_err(|_| Error::Storage)?,
                version:raw.get(13).map_err(|_| Error::Storage)? };
            let created: i64 = raw.get(14).map_err(|_| Error::Storage)?;
            let updated: i64 = raw.get(15).map_err(|_| Error::Storage)?;
            #[cfg(test)]
            drop(deep_row_decode);
            if row.before.family != if table == DRAW { "draw" } else { "cleanup" }
                || raw.get::<_,String>(0).map_err(|_| Error::Storage)? != row.before.attempt
                || raw.get::<_,String>(1).map_err(|_| Error::Storage)? != row.before.identity()?
                || raw.get::<_,String>(2).map_err(|_| Error::Storage)? != row.before.role_key()?
                || raw.get::<_,i64>(3).map_err(|_| Error::Storage)? != row.before.day
                || raw.get::<_,String>(4).map_err(|_| Error::Storage)? != row.before.run
                || created <= 0 || updated < created || !attempts.insert(row.before.attempt.clone())
            { return Err(Error::Storage); }
            let proof = rechecks.remove(&row.before.attempt);
            crate::migration_lineage::with_record(db,&row.before_json,|| {
                let Some(proof) = &proof else {
                    if row.debit_id.is_some() || row.before.amount!=0 {return row.validate(db);}
                    let mut key=serde_json::to_string(&(&row.state,&row.handoff,&row.wire,
                        &row.ack,&row.known,&row.terminal,row.version)).map_err(|_|Error::Storage)?;
                    // JSON cannot contain a literal NUL. Keep exact original bytes without re-encoding the roster.
                    key.push(char::from(0));
                    key.push_str(&row.before_json);
                    return super::pure_proof_cache::validate(super::pure_proof_cache::Family::RecruitNonpaid,
                        &key,||row.validate(db));
                };
                // Only independently reconciled no-debit draws are pure. Every
                // SQL key and cross-row dependency is still checked on each scan.
                if row.debit_id.is_some() || !(row.before.is_no_diamond_daily() || row.before.is_daily_cleanup()) {
                    return Err(Error::Storage);
                }
                let mut key = serde_json::to_string(&(&row.state,&row.handoff,&row.wire,
                    &row.ack,&row.known,&row.terminal,row.version,proof)).map_err(|_|Error::Storage)?;
                key.push('\0');
                key.push_str(&row.before_json);
                super::pure_proof_cache::validate(super::pure_proof_cache::Family::DailyDrawRecheck,&key,||{
                    row.validate(db)?;
                    daily_recheck::validate(&row,proof)
                })
            },|_|Error::Storage)?;
            row.rechecked=proof.is_some();
            if row.pending() && (!pending_identities.insert(row.before.identity()?)
                || !pending_roles.insert(row.before.role_key()?))
            { return Err(Error::Storage); }
            if row.debit_id.as_ref().is_some_and(|id|!debits.insert(id.clone())) { return Err(Error::Storage); }
            rows.push(row);
        }
    }
    #[cfg(test)]
    let deep_credit_links=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.recruit-credit-links");
    if !rechecks.is_empty() {return Err(Error::Storage);}
    preflight::check_credit_links(&rows)?;
    #[cfg(test)]
    drop(deep_credit_links);
    Ok(rows)
}

pub(super) fn validate_bound_history(db:&Connection, owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    scoped_rows(db,Some(owner)).map(drop)
}
pub(super) fn validate_storage(db: &Connection, identity: &str) -> Result<bool,Error> {
    Ok(rows(db)?.iter().any(|row|row.pending() && row.before.identity().as_deref() == Ok(identity)))
}
pub(crate) fn check_role_reservation(
    db: &Connection, owner: &super::role_owner::RoleOwner,
) -> Result<(),Error> {
    super::arena235::check_role_pending(db,owner)?;
    super::guildboss::check_role_pending(db,owner)?;
    check_native_role_reservation235(db,owner)
}
pub(crate) fn check_native_role_reservation235(db:&Connection,owner:&super::role_owner::RoleOwner)->Result<(),Error> {
    for row in scoped_rows(db,Some(owner))? {
        if row.pending() && owner.includes(&row.before.identity()?,&row.before.role_key()?) {
            if row.state=="wire_entered" && row.debit_id.is_none() && row.before.is_no_diamond_daily()
                && owner.prior_independent_attempt(&row.before.identity()?,row.before.rid,&row.before.server,row.before.day) {
                continue;
            }
            return Err(Error::Pending);
        }
    }
    Ok(())
}
pub(crate) fn check_pending_in(db: &Connection, journal: &Journal) -> Result<(),Error> {
    if let Some(owner) = journal.role_owner.as_ref() {
        if owner.identity() != journal.identity { return Err(Error::Changed); }
        return check_role_reservation(db,owner);
    }
    #[cfg(test)]
    {
        super::arena235::check_identity_pending(db,&journal.identity)?;
        super::guildboss::check_identity_pending(db,&journal.identity)?;
        if validate_storage(db,&journal.identity)? { return Err(Error::Pending); }
        Ok(())
    }
    #[cfg(not(test))]
    { Err(Error::Proof) }
}
pub(crate) fn check_gate_reservation(db: &Connection, gate: &crate::spending::Gate) -> Result<(),Error> {
    check_role_reservation(db,gate.recruit_role_owner().map_err(|_| Error::Changed)?)
}
fn foreign_in(db: &Connection, journal: &Journal, free_day: Option<i64>) -> Result<(),Error> {
    // The dungeon reservation check also performs the recruit check. Keep both
    // in the same transaction and scope; never retain this scope on a permit.
    let scoped=journal.ticket_draw_scope(free_day);
    super::stonedun::check_journal_reservation(db,&scoped)?;
    super::battlepass::check_foreign_reservation(db,&journal.identity)?;
    // The caller holds a transaction which has already decoded and validated
    // the role's recruit rows. check_journal_reservation above validates the
    // shared dungeon history and all matching role aliases in that snapshot.
    let records=if free_day.is_some() && journal.role_owner.is_some() && !db.is_autocommit() {
        Journal::records_after_shared_history(db,&journal.identity)?
    }else{Journal::records_in(db,&journal.identity)?};
    if records.iter().any(|row|row.state.pending())
        || super::tower::blocks_recruit(db,&journal.identity,free_day)?
        || super::quickbattle::pending_except_archived(db,journal,free_day)?
        || super::equipment_daily_selected::validate_storage(db,&journal.identity)?
    { return Err(Error::Pending); }
    validate_entries(db)?;
    check_foreign_debits(db,&journal.identity,free_day)
}
fn check_foreign_debits(db:&Connection,identity:&str,free_day:Option<i64>)->Result<(),Error>{
    // Only a zero-diamond daily draw can coexist with an older, fully
    // accounted unrelated expense. Do not reinterpret it as a confirmed debit.
    let audited_day=if free_day.is_some() && table_present(db,"resolution_audit")? {free_day}else{None};
    let unresolved:bool=if let Some(day)=audited_day {
        db.query_row("SELECT EXISTS(SELECT 1 FROM entries e WHERE e.identity=? AND
            (e.state='pending' OR (e.state='accounted' AND NOT (
                e.day<? AND e.category<>'other' AND e.spent=e.reserved AND e.income=0 AND
                EXISTS(SELECT 1 FROM resolution_audit a WHERE a.entry_id=e.id AND a.identity=e.identity
                    AND a.original_state='pending' AND a.resolution='accounted'
                    AND a.reserved=e.reserved AND length(trim(a.evidence))>0)))))",
            params![identity,day],|r|r.get(0)).map_err(|_|Error::Storage)?
    }else{
        db.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE identity=? AND state IN ('pending','accounted'))",
            [identity],|r|r.get(0)).map_err(|_|Error::Storage)?
    };
    if unresolved { return Err(Error::Pending); }
    Ok(())
}
#[test]
fn free_daily_draw_only_accepts_audited_prior_unrelated_expenses() {
    let db=Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE entries(id TEXT PRIMARY KEY,identity TEXT,day INTEGER,category TEXT,reserved INTEGER,spent INTEGER,income INTEGER,state TEXT);
        INSERT INTO entries VALUES ('old','role',20807,'pass',150,150,0,'accounted');").unwrap();
    assert_eq!(check_foreign_debits(&db,"role",Some(20808)),Err(Error::Pending));
    db.execute_batch("CREATE TABLE resolution_audit(entry_id TEXT PRIMARY KEY,identity TEXT,original_state TEXT,resolution TEXT,reserved INTEGER,evidence TEXT);
        INSERT INTO resolution_audit VALUES ('old','role','pending','accounted',150,'verified');").unwrap();
    check_foreign_debits(&db,"role",Some(20808)).unwrap();
    assert_eq!(check_foreign_debits(&db,"role",None),Err(Error::Pending));
    assert_eq!(check_foreign_debits(&db,"role",Some(20807)),Err(Error::Pending));
    db.execute_batch("UPDATE resolution_audit SET reserved=149").unwrap();
    assert_eq!(check_foreign_debits(&db,"role",Some(20808)),Err(Error::Pending));
    db.execute_batch("UPDATE resolution_audit SET reserved=150; UPDATE entries SET category='other'").unwrap();
    assert_eq!(check_foreign_debits(&db,"role",Some(20808)),Err(Error::Pending));
    db.execute_batch("UPDATE entries SET category='pass', state='pending', spent=NULL").unwrap();
    assert_eq!(check_foreign_debits(&db,"role",Some(20808)),Err(Error::Pending));
}

pub(crate) struct ReservationQuote<'a> { before: &'a Before, owner: &'a ActionOwner }
impl ReservationQuote<'_> {
    pub(crate) fn validate(&self) -> Result<(),Error> {
        self.owner.check_original().map_err(native_error)?;
        self.before.validate()?;
        let policy = self.owner.policy().ok_or(Error::Proof)?;
        if self.before.amount != 220 || self.before.family != "draw"
            || self.before.attempt != self.owner.attempt_id().simple().to_string()
            || self.before.journal != self.owner.journal_path()
            || self.before.policy.as_ref() != Some(&policy.evidence())
            || self.before.proposal != self.owner.proposal().evidence()
        { return Err(Error::Proof); }
        Ok(())
    }
    pub(crate) fn identity(&self) -> Result<String,Error> { self.before.identity() }
    pub(crate) fn rid(&self) -> u32 { self.before.rid }
    pub(crate) fn server(&self) -> &str { &self.before.server }
    pub(crate) fn day(&self) -> i64 { self.before.day }
    pub(crate) fn timestamp(&self) -> i64 { self.before.timestamp }
    pub(crate) fn policy(&self) -> Result<&crate::settings::recruit_policy::PolicyOrigin,Error> {
        self.owner.policy().ok_or(Error::Proof)
    }
    pub(crate) fn balance(&self) -> Result<u32,Error> {
        let current=self.owner.original_current_wallet().map_err(native_error)?;
        if self.before.original_before["wallet"]!=current {return Err(Error::Proof);}
        self.owner.proposal().consumption().paid_balance(integer(&current,"gold")?,integer(&current,"red_gold")?)
            .ok_or(Error::Proof)
    }
}

impl Journal {
    pub(super) fn recruit_database<T>(
        &self, behavior: TransactionBehavior,
        mut check: impl FnMut() -> Result<(),Error>,
        operation: impl FnOnce(&Transaction<'_>) -> Result<T,Error>,
    ) -> Result<T,Error> {
        self.recruit_database_with_connection(behavior,|_|check(),operation)
    }
    fn recruit_database_with_connection<T>(
        &self, behavior:TransactionBehavior,
        check:impl FnMut(Option<&Connection>)->Result<(),Error>,
        operation:impl FnOnce(&Transaction<'_>)->Result<T,Error>,
    )->Result<T,Error> {
        self.recruit_database_with_rows(behavior,check,|db,rows| {
            drop(rows);
            operation(db)
        })
    }
    fn recruit_database_with_rows<T>(
        &self, behavior:TransactionBehavior,
        mut check:impl FnMut(Option<&Connection>)->Result<(),Error>,
        operation:impl FnOnce(&Transaction<'_>,Vec<Row>)->Result<T,Error>,
    )->Result<T,Error> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.database.total");
        #[cfg(all(test, windows))]
        let deep_initial = crate::transport::guildboss::cost_test("sql.database.initial-check");
        check(None)?;
        self.checked_paths()?;
        #[cfg(all(test, windows))]
        drop(deep_initial);
        let parent = self.path.parent().ok_or(Error::Storage)?;
        crate::accounts::no_redirect(parent).map_err(|_| Error::Storage)?;
        std::fs::create_dir_all(parent).map_err(|_| Error::Storage)?;
        self.checked_paths()?;
        #[cfg(all(test, windows))]
        let deep_open = crate::transport::guildboss::cost_test("sql.database.open-and-schema");
        let mut db = Connection::open(&self.path).map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_| Error::Storage)?;
        db.pragma_update(None,"synchronous","FULL").map_err(|_| Error::Storage)?;
        Journal::schema(&db)?;
        schema(&db)?;
        #[cfg(all(test, windows))]
        drop(deep_open);
        #[cfg(all(test,windows))]
        action::test_transaction127(&self.path,matches!(behavior,TransactionBehavior::Exclusive));
        #[cfg(all(test, windows))]
        let deep_begin = crate::transport::guildboss::cost_test("sql.database.begin");
        let transaction = db.transaction_with_behavior(behavior).map_err(|_| Error::Storage)?;
        #[cfg(all(test, windows))]
        drop(deep_begin);
        // Both BEGIN IMMEDIATE and final BEGIN EXCLUSIVE may have waited.
        #[cfg(all(test, windows))]
        let deep_validation1 = crate::transport::guildboss::cost_test("sql.database.validation-before-operation");
        self.checked_paths()?;
        check(Some(&transaction))?;
        Journal::schema(&transaction)?;
        create(&transaction)?;
        let validated = scoped_rows(&transaction,self.role_owner.as_ref())?;
        #[cfg(all(test, windows))]
        drop(deep_validation1);
        #[cfg(all(test, windows))]
        let deep_operation = crate::transport::guildboss::cost_test("sql.database.operation");
        let output = operation(&transaction,validated)?;
        #[cfg(all(test, windows))]
        drop(deep_operation);
        #[cfg(all(test, windows))]
        let deep_validation2 = crate::transport::guildboss::cost_test("sql.database.validation-before-commit");
        scoped_rows(&transaction,self.role_owner.as_ref())?;
        self.checked_paths()?;
        check(Some(&transaction))?;
        #[cfg(all(test, windows))]
        drop(deep_validation2);
        #[cfg(all(test, windows))]
        let deep_commit = crate::transport::guildboss::cost_test("sql.database.commit");
        transaction.commit().map_err(|_| Error::Storage)?;
        #[cfg(all(test, windows))]
        drop(deep_commit);
        #[cfg(all(test,windows))]
        action::configured180::test_after_commit193(&self.path);
        #[cfg(all(test,windows))]
        crate::transport::usegift_native::test_after_commit(&self.path);
        #[cfg(all(test,windows))]
        crate::transport::heaven_native::test_after_commit(&self.path);
        #[cfg(all(test,windows))]
        crate::transport::bossrealm_native::test_after_commit(&self.path);
        #[cfg(all(test,windows))]
        crate::transport::guildsecret_native::test_after_commit(&self.path);
        #[cfg(all(test,windows))]
        crate::transport::endless2_native::test_after_commit(&self.path);
        #[cfg(all(test,windows))]
        crate::transport::guildbox_native::test_after_commit(&self.path);
        #[cfg(all(test,windows))]
        crate::transport::element_native::test_after_commit(&self.path);
        #[cfg(all(test,windows))]
        crate::transport::story_sweep_native::test_after_commit(&self.path);
        #[cfg(all(test,windows))]
        crate::transport::pyramid_native::test_after_commit(&self.path);
        #[cfg(all(test, windows))]
        let deep_validation3 = crate::transport::guildboss::cost_test("sql.database.validation-after-commit");
        self.checked_paths()?;
        check(None)?;
        #[cfg(all(test, windows))]
        drop(deep_validation3);
        Ok(output)
    }
    pub(crate) fn reserve_recruit(&self, check: &mut ActionCheck<'_>) -> Result<RecruitPermit,Error> {
        let before = Before::from_actor(check)?;
        let owner = check.owner().clone();
        if self.identity != before.identity()? || self.path != before.journal { return Err(Error::Changed); }
        self.check_bound_role(before.rid,&before.server)?;
        let before_json = encode(&before)?;
        let mut inserted=false;
        let outcome=self.recruit_database(TransactionBehavior::Immediate,|| {
            check.recheck().map_err(native_error)?;
            if !owner.same(check.owner()) { return Err(Error::Proof); }
            owner.check_original().map_err(native_error)
        },|db| {
            let free_day=(before.is_no_diamond_daily()
                && crate::spending::is_full_approval_active()).then_some(before.day);
            foreign_in(db,self,free_day)?;
            if let Some(debit_id) = before.debit_id() {
                let policy = owner.policy().ok_or(Error::Proof)?;
                let gate = crate::spending::Gate::new(&self.path,&before.account,&before.channel,
                    before.rid,&before.server,policy.policy().clone()).map_err(|_| Error::Proof)?;
                gate.reserve_original_recruit_in(db,&self.path,&debit_id,
                    &ReservationQuote { before:&before,owner:&owner }).map_err(|error|match error {
                        crate::spending::Error::Pending=>Error::Pending,
                        crate::spending::Error::Limit | crate::spending::Error::Reserve=>Error::Invalid,
                        _=>Error::Storage,
                    })?;
            }
            let now = chrono::Utc::now().timestamp();
            db.execute("INSERT INTO recruit_draw_attempts_v1 VALUES
                (?,?,?,?,?,?,'reserved',NULL,NULL,NULL,NULL,NULL,?,0,?,?)",
                params![before.attempt,self.identity,before.role_key()?,before.day,before.run,
                    before_json,before.debit_id(),now,now]).map_err(|_| Error::Storage)?;
            inserted=true;
            Ok(())
        });
        let mut permit=RecruitPermit { journal:self.clone(),owner,before,before_json,version:0 };
        if let Err(error)=outcome {
            if inserted && permit.before.is_no_diamond_daily() {
                let witness=NativeUnsent::before_handoff(permit.owner.clone());
                if let Err(e)=permit.not_sent(&witness) {eprintln!("招募预约取消未确认：{e}");}
            }
            return Err(error);
        }
        Ok(permit)
    }
    // Load shared history before acquiring short-lived roster samples. The
    // reservation still checks all conflicts again under BEGIN IMMEDIATE.
    fn ticket_draw_scope(&self,day:Option<i64>)->Self {
        let mut scoped=self.clone();
        if let (Some(day),Some(role))=(day.filter(|_|crate::spending::is_full_approval_active()),self.role_owner.as_ref()){
            scoped.role_owner=Some(role.for_ticket_draw(day));
        }
        scoped
    }
    pub(crate) fn recruit_history_preflight(&self,free_day:Option<i64>) -> Result<(),Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(());}
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let tx=db.transaction().map_err(|_|Error::Storage)?;
        Journal::schema(&tx)?;
        check_pending_in(&tx,&self.ticket_draw_scope(free_day))
    }
    pub(crate) fn recruit_pending(&self) -> Result<Vec<Value>,Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? { return Ok(vec![]); }
        let db = Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_| Error::Storage)?;
        Journal::schema(&db)?;
        let mut pending = Vec::new();
        for row in scoped_rows(&db,self.role_owner.as_ref())? {
            if !row.pending() {continue;}
            let includes=if let Some(owner)=&self.role_owner {
                if owner.identity()!=self.identity {return Err(Error::Changed);}
                owner.includes(&row.before.identity()?,&row.before.role_key()?)
            } else {
                #[cfg(test)]
                {row.before.identity()?==self.identity}
                #[cfg(not(test))]
                {return Err(Error::Proof);}
            };
            if includes {
                pending.push(json!({"id":row.before.attempt,"family":row.before.family,
                    "state":row.state,"before":row.before.as_ref(),"ack":row.ack,"known":row.known,
                    "replayAuthorized":false,"resumableOwnerEstablished":false}));
            }
        }
        self.checked_paths()?;
        Ok(pending)
    }
}

pub(crate) struct RecruitHandoff { body: Vec<u8>, before_sha256: String, attempt: String }
impl RecruitHandoff {
    pub(crate) fn command(&self) -> u16 { 23201 }
    pub(crate) fn body(&self) -> &[u8] { &self.body }
    pub(crate) fn before_sha256(&self) -> &str { &self.before_sha256 }
    pub(crate) fn attempt_id(&self) -> &str { &self.attempt }
}
pub(crate) struct RecruitPermit {
    journal: Journal,
    owner: ActionOwner,
    before: Before,
    before_json: String,
    version: u32,
}
impl RecruitPermit {
    pub(crate) fn before_sha256(&self) -> Result<String,Error> { self.before.hash() }
    pub(crate) fn attempt_id(&self) -> &str { &self.before.attempt }
    fn original(&self, owner: &ActionOwner) -> Result<(),Error> {
        if !self.owner.same(owner) || self.before.attempt != owner.attempt_id().simple().to_string() {
            return Err(Error::Proof);
        }
        self.owner.check_original().map_err(native_error)
    }
    fn update(
        &mut self, final_write: bool,
        mut check: impl FnMut()->Result<(),Error>,
        change: impl FnOnce(&mut Row,&Transaction<'_>)->Result<(),Error>,
    ) -> Result<(),Error> {
        let journal = self.journal.clone();
        let old_version = self.version;
        journal.recruit_database_with_rows(if final_write { TransactionBehavior::Exclusive }
            else { TransactionBehavior::Immediate },|_|check(),|db,validated| {
            self.owner.check_original().map_err(native_error)?;
            let mut row = validated.into_iter().find(|row|row.before.attempt == self.before.attempt)
                .ok_or(Error::Changed)?;
            if row.before_json != self.before_json || row.version != old_version || !row.pending() {
                return Err(Error::Changed);
            }
            change(&mut row,db)?;
            let count = db.execute("UPDATE recruit_draw_attempts_v1
                SET state=?,handoff_json=?,wire_json=?,ack_json=?,known_json=?,terminal_json=?,
                version=version+1,updated=MAX(updated,?)
                WHERE id=? AND identity=? AND before_json=? AND version=? AND terminal_json IS NULL",
                params![row.state,row.handoff.as_ref().map(encode).transpose()?,
                    row.wire.as_ref().map(encode).transpose()?,row.ack.as_ref().map(encode).transpose()?,
                    row.known.as_ref().map(encode).transpose()?,row.terminal.as_ref().map(encode).transpose()?,
                    chrono::Utc::now().timestamp(),self.before.attempt,journal.identity,self.before_json,old_version])
                .map_err(|_| Error::Storage)?;
            if count != 1 { return Err(Error::Changed); }
            Ok(())
        })?;
        self.version = old_version.checked_add(1).ok_or(Error::Changed)?;
        Ok(())
    }
    pub(crate) fn handoff(&mut self, check: &mut ActionCheck<'_>) -> Result<RecruitHandoff,Error> {
        self.original(check.owner())?;
        let owner = self.owner.clone();
        let phase = Phase { attempt:self.before.attempt.clone(),before_sha256:self.before.hash()?,
            request_sha256:digest(&self.before.body),phase:"handed".into(),
            facts:json!({"before1197":true}) };
        self.update(false,|| {
            if !owner.same(check.owner()) { return Err(Error::Proof); }
            check.recheck().map_err(native_error)
        },|row,_| {
            if row.state != "reserved" { return Err(Error::Changed); }
            row.handoff = Some(phase);
            row.state = "handed".into();
            Ok(())
        })?;
        Ok(RecruitHandoff { body:self.before.body.clone(),before_sha256:self.before.hash()?,
            attempt:self.before.attempt.clone() })
    }
    pub(crate) fn wire_entered(&mut self, witness: &NativeWireEntry) -> Result<(),Error> {
        self.original(witness.original_owner())?;
        let phase = Phase::from_witness(witness.evidence(),&self.before,"wire_entered")?;
        #[cfg(all(test,windows))]
        action::test_before_sql127(&self.owner,&self.journal.path,"wire_entered");
        let result=self.update(false,||witness.check().map_err(native_error),|row,_| {
            if row.state != "handed" { return Err(Error::Changed); }
            row.wire = Some(phase); row.state = "wire_entered".into(); Ok(())
        });
        #[cfg(all(test,windows))]
        action::test_after_sql127(&self.owner,&self.journal.path,"wire_entered",result.is_ok());
        result
    }
    pub(crate) fn ack(&mut self, witness: &NativeAck) -> Result<(),Error> {
        self.original(witness.original_owner())?;
        let phase = Phase::from_witness(witness.evidence(),&self.before,"ack")?;
        self.update(false,||witness.check().map_err(native_error),|row,_| {
            if row.state != "wire_entered" { return Err(Error::Changed); }
            row.ack = Some(phase); row.state = "ack".into(); Ok(())
        })
    }
    pub(crate) fn known(&mut self, witness: &NativeSettlement) -> Result<(),Error> {
        self.original(witness.original_owner())?;
        let phase = Phase::from_witness(witness.evidence(),&self.before,"known")?;
        let (debit,income)=self.before.ledger_amounts(&phase.facts)?;
        if integer(&phase.facts,"grossGoldDebit")? != witness.gross_gold_debit()
            || integer(&phase.facts,"grossGoldIncome")? != witness.gross_gold_income()
            || (debit,income)!=(witness.ledger_debit(),witness.ledger_income())
            || debit != self.before.amount
        { return Err(Error::Proof); }
        self.update(false,||witness.check().map_err(native_error),|row,db| {
            if row.state != "ack" { return Err(Error::Changed); }
            if let Some(id) = &row.debit_id {
                let count = db.execute("UPDATE entries SET state='confirmed',spent=?,income=?,updated=MAX(updated,?)
                    WHERE id=? AND identity=? AND day=? AND category='other'
                    AND reserved=220 AND state='pending' AND spent IS NULL AND income=0",
                    params![debit,income,chrono::Utc::now().timestamp(),
                        id,row.before.identity()?,row.before.day]).map_err(|_| Error::Storage)?;
                if count != 1 { return Err(Error::Changed); }
            }
            row.known = Some(phase); row.state = "known".into(); Ok(())
        })
    }
    pub(crate) fn finish(
        &mut self, witness: &NativePublication, check: &mut PublicationCheck<'_>,
    ) -> Result<(),Error> {
        self.original(witness.original_owner())?;
        let phase = Phase::from_witness(witness.evidence(),&self.before,"complete")?;
        #[cfg(all(test,windows))]
        action::test_before_sql127(&self.owner,&self.journal.path,"complete");
        let result=self.update(true,|| {
            witness.check().map_err(native_error)?;
            check.recheck(witness).map_err(native_error)
        },|row,_| {
            if row.state != "known" { return Err(Error::Changed); }
            row.terminal = Some(phase); row.state = "complete".into(); Ok(())
        });
        #[cfg(all(test,windows))]
        action::test_after_sql127(&self.owner,&self.journal.path,"complete",result.is_ok());
        result
    }
    pub(crate) fn not_sent(&mut self, witness: &NativeUnsent) -> Result<(),Error> {
        self.original(witness.original_owner())?;
        witness.check().map_err(native_error)?;
        // A reservation can fail before the actor receives its handoff hash.
        // Bind cancellation to the same immutable reservation as the SQL CAS.
        let refused=witness.socket_refused();
        let phase = Phase { attempt:self.before.attempt.clone(),before_sha256:self.before.hash()?,
            request_sha256:digest(&self.before.body),phase:"not_sent".into(),
            facts:if refused {json!({"socketRefusedBeforeWrite":true})}else{json!({"wireNeverEntered":true})} };
        self.update(false,||witness.check().map_err(native_error),|row,db| {
            if row.ack.is_some() || row.known.is_some() {return Err(Error::Proof);}
            if refused {
                if !row.before.is_no_diamond_daily() || row.debit_id.is_some()
                    || row.state!="wire_entered" || row.wire.is_none() {return Err(Error::Proof);}
            } else if !["reserved","handed"].contains(&row.state.as_str()) || row.wire.is_some() {
                return Err(Error::Proof);
            }
            if let Some(id) = &row.debit_id {
                let count = db.execute("UPDATE entries SET state='cancelled',updated=MAX(updated,?)
                    WHERE id=? AND identity=? AND day=? AND category='other' AND reserved=220
                    AND state='pending' AND spent IS NULL AND income=0",
                    params![chrono::Utc::now().timestamp(),id,row.before.identity()?,row.before.day])
                    .map_err(|_| Error::Storage)?;
                if count != 1 { return Err(Error::Changed); }
            }
            row.terminal = Some(phase); row.state = "not_sent".into(); Ok(())
        })
    }
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;

impl RecruitPermit {
    pub(crate) fn socket_current_in(&self,db:&Connection,owner:&ActionOwner,floor:u64,serial:u64,body:&[u8],wire:&[u8])->Result<(),Error>{
        self.original(owner)?;self.journal.checked_paths()?;
        let values=scoped_rows(db,self.journal.role_owner.as_ref())?;let row=values.iter().find(|row|row.before.attempt==self.before.attempt).ok_or(Error::Changed)?;
        if row.before_json!=self.before_json||row.before.as_ref()!=&self.before||row.version!=self.version||row.state!="wire_entered"||row.ack.is_some()||row.terminal.is_some(){return Err(Error::Changed);}
        let expected=Phase::from_witness(owner.socket_wire_evidence(floor,serial,body,wire),&self.before,"wire_entered")?;
        if row.wire.as_ref().map(encode).transpose()?.as_deref()!=Some(encode(&expected)?.as_str()){return Err(Error::Changed);}
        let free_day=self.before.is_no_diamond_daily().then_some(self.before.day);
        foreign_recruit_socket(db,&self.journal.ticket_draw_scope(free_day),owner)?;
        let role=self.journal.role_owner.as_ref().ok_or(Error::Proof)?;
        for other in values {if other.pending()&&role.includes(&other.before.identity()?,&other.before.role_key()?)&&other.before.attempt!=self.before.attempt{return Err(Error::Pending);}}
        self.owner.check_original().map_err(|_|Error::Proof)?;self.journal.checked_paths()
    }
}

pub(super) use arena235_foreign::foreign_crossarena;
pub(super) use arena235_foreign::foreign_crossladder;

pub(super) use arena235_foreign::foreign_trial_training;

pub(super) use arena235_foreign::foreign_stargod_draw;
pub(super) fn stargod_entries(db:&Connection)->Result<(),Error>{validate_entries(db)}
pub(super) use arena235_foreign::foreign_shop_purchase;

pub(super) use arena235_foreign::foreign_arena_team;
pub(super) use arena235_foreign::foreign_practise_primus;

pub(super) use arena235_foreign::foreign_gemrealm;
pub(super) use arena235_foreign::foreign_elitematch;

pub(super) use arena235_foreign::foreign_home_progression;
pub(super) use arena235_foreign::foreign_additional_play;

pub(super) use arena235_foreign::foreign_guild_modes;

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}

pub(super) fn validate_transfer_entries(db:&Connection)->Result<(),Error>{schema(db)?;if table_present(db,"entries")?{validate_entries(db)?;}Ok(())}
