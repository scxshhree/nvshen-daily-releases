//! Original one-attempt custody and atomic compatible diamond debit.
use super::*;
use crate::{guildboss as domain, transport::guildboss::AttemptOwner};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
const TABLE: &str = "guildboss_attempts_v1";
const SQL:&str="CREATE TABLE guildboss_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
const LIMIT: usize = 16 * 1024 * 1024;
pub(crate) struct ReplacementGuard {
    custody: Option<crate::settings::recruit::JournalCustody>,
    absent: Option<crate::settings::recruit::DeferredJournalCustody>,
    _connection: Option<Connection>,
}
pub(crate) fn check_replacement_clear(db:&Connection)->Result<(),Error> {
    if records(db)?.iter().any(Record::pending) {return Err(Error::Pending);}Ok(())
}
fn replacement_clear(db: &Connection) -> Result<(), Error> {
    check_replacement_clear(db)?;
    super::arena235::check_replacement_clear(db)?;
    super::usegift::check_replacement_clear(db)?;
    super::battlepass::check_replacement_clear(db)?;
    super::helper::check_replacement_clear(db)?;
    super::heaven::check_replacement_clear(db)?;
    super::bossrealm::check_replacement_clear(db)?;
    super::guildsecret::check_replacement_clear(db)?;
    super::endless2::check_replacement_clear(db)?;
    super::guildbox::check_replacement_clear(db)?;
    super::element::check_replacement_clear(db)?;
    super::story_sweep::check_replacement_clear(db)?;
    super::pyramid::check_replacement_clear(db)?;
    super::blackshop::check_replacement_clear(db)?;
    super::interstellar::check_replacement_clear(db)?;
    super::additional_play::check_replacement_clear(db)
}
pub(crate) fn replacement_path_identity(path:&Path)->Result<Value,Error> {
    crate::accounts::no_redirect(path).map_err(|_|Error::Storage)?;
    if path.try_exists().map_err(|_|Error::Storage)? {
        crate::settings::recruit::JournalCustody::capture_existing(path)
            .and_then(|c|c.physical_identity()).map_err(|_|Error::Storage)
    }else{
        let parent=path.parent().ok_or(Error::Storage)?;
        match std::fs::symlink_metadata(parent) {
            Err(error) if error.kind()==std::io::ErrorKind::NotFound=>{
                // Read-only default Store queries may observe a missing parent.
                // They create no owner; real replacement still captures Deferred custody.
                if !path.is_absolute()||path.file_name().and_then(|name|name.to_str())!=Some("diamond_spending.sqlite3") {
                    return Err(Error::Storage);
                }
                let absent=|leaf:&Path|->Result<(),Error> {
                    crate::accounts::no_redirect(leaf).map_err(|_|Error::Storage)?;
                    match std::fs::symlink_metadata(leaf) {
                        Err(error) if error.kind()==std::io::ErrorKind::NotFound=>Ok(()),
                        Ok(_)=>Err(Error::Changed),
                        Err(_)=>Err(Error::Storage),
                    }
                };
                for suffix in ["","-journal","-wal","-shm"] {
                    let mut name=path.as_os_str().to_owned();name.push(suffix);absent(Path::new(&name))?;
                }
                // A parent or leaf appearing during the read cannot be adopted.
                absent(parent)?;
            }
            Ok(_)=>{
                let absent=crate::settings::recruit::DeferredJournalCustody::capture(path).map_err(|_|Error::Storage)?;
                if absent.existed_originally() {return Err(Error::Changed);}
                absent.current().map_err(|_|Error::Storage)?;
            }
            Err(_)=>return Err(Error::Storage),
        }
        Ok(json!({"exists":false,"path":path}))
    }
}
impl ReplacementGuard {
    pub(crate) fn physical_identity(&self)->Result<Value,Error> {
        self.current()?;
        match (&self.custody,&self.absent) {
            (Some(c),None)=>c.physical_identity().map_err(|_|Error::Storage),
            (None,Some(absent))=>Ok(json!({"exists":false,"path":absent.path()})),
            _=>Err(Error::Storage),
        }
    }
    pub(crate) fn current(&self) -> Result<(), Error> {
        if let Some(c) = &self.custody {
            c.current().map_err(|_| Error::Storage)?;
        }
        if let Some(absent) = &self.absent {
            // Original absent DB, parent and every SQLite sidecar remain absent.
            // In particular, try_exists alone cannot identify a dangling link.
            if absent.existed_originally() {return Err(Error::Changed);}
            absent.current().map_err(|_|Error::Storage)?;
        }
        if let Some(db)=&self._connection {
            replacement_clear(db)?;
        }
        Ok(())
    }
}
pub(crate) fn replacement_guard(path: &Path) -> Result<ReplacementGuard, Error> {
    crate::accounts::no_redirect(path).map_err(|_| Error::Storage)?;
    if !path.try_exists().map_err(|_| Error::Storage)? {
        let absent=crate::settings::recruit::DeferredJournalCustody::capture(path).map_err(|_|Error::Storage)?;
        if absent.existed_originally() {return Err(Error::Changed);}
        let guard = ReplacementGuard {
            custody: None,
            absent: Some(absent),
            _connection: None,
        };
        guard.current()?;
        return Ok(guard);
    }
    let custody = crate::settings::recruit::JournalCustody::capture_existing(path)
        .map_err(|_| Error::Storage)?;
    custody.current().map_err(|_| Error::Storage)?;
    let connection = if path.try_exists().map_err(|_| Error::Storage)? {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        // Hold the SQLite writer reservation through replacement, including WAL.
        // No row, PRAGMA schema or business record is changed.
        db.execute_batch("BEGIN IMMEDIATE")
            .map_err(|_| Error::Storage)?;
        replacement_clear(&db)?;
        Some(db)
    } else {
        None
    };
    let guard = ReplacementGuard {
        custody: Some(custody),
        absent: None,
        _connection: connection,
    };
    guard.current()?;
    Ok(guard)
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Fact {
    sequence: u64,
    command: u16,
    body: Vec<u8>,
    data: Value,
}
impl Fact {
    fn capture(p: &Packet) -> Result<Self, Error> {
        domain::native(Codec::bundled().map_err(|_| Error::Proof)?, p).map_err(|_| Error::Proof)?;
        Ok(Self {
            sequence: p.sequence,
            command: p.command,
            body: p.body.to_vec(),
            data: p.data.clone().ok_or(Error::Proof)?,
        })
    }
    fn packet(&self) -> Result<Packet, Error> {
        let p = Packet {
            sequence: self.sequence,
            command: self.command,
            body: self.body.clone().into(),
            tail: Vec::new().into(),
            data: Some(self.data.clone()),
        };
        if Self::capture(&p).map_err(|_| Error::Storage)? != *self {
            return Err(Error::Storage);
        }
        Ok(p)
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Before {
    schema: u8,
    attempt: String,
    run: String,
    identity: String,
    account: String,
    channel: String,
    rid: u32,
    server: String,
    name: String,
    level: u16,
    day: i64,
    source: Value,
    options: Value,
    bought: u32,
    native: Vec<Fact>,
    reads: Vec<Value>,
    plan: domain::Plan,
    policy: Option<Value>,
    body: Vec<u8>,
}
impl Before {
    fn capture(owner: &AttemptOwner) -> Result<Self, Error> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("proof.before.capture");
        owner.original().map_err(|_| Error::Proof)?;
        let role = owner.role();
        let before = Self {
            schema: 1,
            attempt: owner.attempt().simple().to_string(),
            run: owner.run().simple().to_string(),
            identity: owner.identity().map_err(|_| Error::Proof)?,
            account: owner.account().into(),
            channel: owner.channel().into(),
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
            level: role.level,
            day: owner.day().map_err(|_| Error::Proof)?,
            source: owner.source().map_err(|_| Error::Proof)?,
            options: owner.options().clone(),
            bought: owner.bought(),
            native: owner
                .packets()
                .iter()
                .map(Fact::capture)
                .collect::<Result<_, _>>()?,
            reads: owner.reads().to_vec(),
            plan: owner.plan().clone(),
            policy: owner
                .policy()
                .map(serde_json::to_value)
                .transpose()
                .map_err(|_| Error::Proof)?,
            body: Codec::bundled()
                .map_err(|_| Error::Proof)?
                .encode(owner.plan().command(), &owner.plan().values())
                .map_err(|_| Error::Proof)?,
        };
        before.validate()?;
        Ok(before)
    }
    fn role(&self) -> Role {
        Role {
            rid: self.rid,
            server_id: self.server.clone(),
            name: self.name.clone(),
            level: self.level,
        }
    }
    fn packets(&self) -> Result<Vec<Packet>, Error> {
        self.native.iter().map(Fact::packet).collect()
    }
    fn observe(&self) -> Result<domain::Before, Error> {
        let p = self.packets()?;
        validate_reads(&p, &self.reads)?;
        domain::Before::observe(
            Codec::bundled().map_err(|_| Error::Storage)?,
            &self.role(),
            &p,
        )
        .map_err(|_| Error::Storage)
    }
    fn validate(&self) -> Result<(), Error> {
        if self.schema != 1
            || self.native.len() > 4096
            || self.rid == 0
            || crate::spending::identity(&self.account, &self.channel, self.rid, &self.server)
                .map_err(|_| Error::Storage)?
                != self.identity
            || [&self.attempt, &self.run].iter().any(|raw| {
                uuid::Uuid::parse_str(raw).map_or(true, |id| {
                    id.is_nil() || id.simple().to_string() != raw.as_str()
                })
            })
        {
            return Err(Error::Storage);
        }
        let observed = self.observe()?;
        let options = domain::Options::replay(&self.options, self.source.get("executionProfile"))
            .map_err(|_| Error::Storage)?;
        self.plan
            .allowed(&observed, &options, self.bought)
            .map_err(|_| Error::Storage)?;
        if self.plan.action == domain::Action::Fight {
            let p = self.packets()?;
            let codec = Codec::bundled().map_err(|_| Error::Storage)?;
            let form = p
                .iter()
                .rev()
                .find(|p| p.command == 11211)
                .and_then(|p| p.data.as_ref())
                .ok_or(Error::Storage)?;
            let command = if p.iter().any(|p| p.command == 11025) {
                11025
            } else {
                11000
            };
            let partners = domain::partners(codec, &p, command).map_err(|_| Error::Storage)?;
            if self.plan.squad.as_ref()
                != Some(&domain::squad(form, &partners).map_err(|_| Error::Storage)?)
            {
                return Err(Error::Storage);
            }
        }
        if observed.day().map_err(|_| Error::Storage)? != self.day
            || self.source["identity"] != self.identity
            || self.source["rid"] != self.rid
            || self.source["server"] != self.server
            || self.source["source"]["guildboss"] != self.options
            || Codec::bundled()
                .map_err(|_| Error::Storage)?
                .encode(self.plan.command(), &self.plan.values())
                .map_err(|_| Error::Storage)?
                != self.body
        {
            return Err(Error::Storage);
        }
        match (&self.policy, self.plan.action) {
            (Some(v), domain::Action::PaidSweep) => {
                let p: crate::spending::Policy =
                    serde_json::from_value(v.clone()).map_err(|_| Error::Storage)?;
                p.validate().map_err(|_| Error::Storage)?;
                if p.categories["guildboss"] < 20 {
                    return Err(Error::Storage);
                }
            }
            (None, domain::Action::Fight | domain::Action::FreeSweep) => {}
            _ => return Err(Error::Storage),
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Wire {
    floor: u64,
    body: Vec<u8>,
    wire: Vec<u8>,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Known {
    history: Vec<Fact>,
    after: Vec<Fact>,
    reads: Vec<Value>,
    facts: Value,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    before: Before,
    state: String,
    version: u32,
    wire: Option<Wire>,
    ack: Option<Fact>,
    known: Option<Known>,
}
impl Record {
    fn daily_free_fight(&self)->bool {
        matches!(self.before.plan.action,domain::Action::Fight|domain::Action::FreeSweep) && self.before.policy.is_none()
            && self.before.source["executionProfile"]==json!({"schema":2,"mode":"DAILY_V8","task":"guildboss"})
            && (self.wire.is_some() || (self.wire.is_none() && self.ack.is_none() && matches!(self.state.as_str(),"handed"|"checked_handoff"))) && self.ack.as_ref().is_none_or(|ack|
                ack.command==self.before.plan.command() && ack.data["code"]==1
                && (self.before.plan.action==domain::Action::Fight || ack.data["do_count"]==1))
    }
    fn free_facts(&self,packets:&[Packet],reads:&[Value])->Result<Value,String>{
        if !self.daily_free_fight() || reads.len()!=6 || packets.iter().any(|p|matches!(p.command,21308|21317)) {
            return Err("原记录不符合免费挑战复核条件".into());
        }
        validate_reads(packets,reads).map_err(|_|"公会首领复核查询记录不完整")?;
        let codec=Codec::bundled().map_err(|_|"公会首领复核数据不可用")?;
        let after=domain::Before::observe(codec,&self.before.role(),packets)?;
        let before=self.before.observe().map_err(|_|"公会首领原记录不完整")?;
        let boss=self.before.plan.boss;
        before.same_target(&after,boss)?;
        // A free challenge without an ACK can have stopped at the socket guard.
        // Preserve that distinction: no win, damage, spend or daily credit.
        if self.ack.is_none() && after.idle && before.idle && after.now>=before.now.saturating_add(180)
            && before.boss()?==boss && after.boss()?==boss && !before.daily.complete
            && !after.daily.complete && before.daily==after.daily
            && before.count()?==after.count()? && after.count()?>0
            && before.bought()?==0 && after.bought()?==0
            && before.dps(boss)?==after.dps(boss)? {
            return Ok(json!({"independentRead":true,"boss":boss,"dailyAfter":after.daily,
                "remaining":after.count()?,"damage":0,"checkedAt":after.now,
                "unchangedFreeQuota":true,"grantsReplay":false}));
        }
        if self.wire.is_none() || !after.idle || after.now<before.now.saturating_add(90) || before.boss()?!=boss || after.boss()?!=boss
            || before.daily.complete || before.daily.value.checked_add(1)!=Some(after.daily.value)
            || before.count()?.checked_sub(1)!=Some(after.count()?) || before.bought()?!=after.bought()?
            || after.dps(boss)?<=before.dps(boss)? || ["gold","red_gold"].iter().any(|k|before.wallet[*k]!=after.wallet[*k]) {
            return Err(format!("免费挑战尚未核实：当前进度 {}/3，剩余 {} 次，个人伤害 {}",after.daily.value,after.count()?,after.dps(boss)?));
        }
        Ok(json!({"independentRead":true,"boss":boss,"dailyAfter":after.daily,"remaining":after.count()?,
            "damage":after.dps(boss)?-before.dps(boss)?,"checkedAt":after.now,"grantsReplay":false}))
    }
    fn is_daily_paid(&self) -> bool {
        self.before.plan.action == domain::Action::PaidSweep
            && self.before.source["executionProfile"] == json!({"schema":2,"mode":"DAILY_V8","task":"guildboss"})
            && self.ack.as_ref().is_none_or(|ack|ack.data["code"]==1 && ack.data["do_count"]==1)
    }
    fn paid_facts(&self, packets:&[Packet], reads:&[Value]) -> Result<Value,String> {
        if !self.is_daily_paid() || reads.len()!=6 || packets.iter().any(|p|matches!(p.command,21308|21317)) {
            return Err("公会首领不符合单笔日常首购复核条件".into());
        }
        validate_reads(packets,reads).map_err(|_|"公会首领复核查询记录不完整")?;
        let codec=Codec::bundled().map_err(|_|"公会首领复核数据不可用")?;
        let after=domain::Before::observe(codec,&self.before.role(),packets)?;
        let before=self.before.observe().map_err(|_|"公会首领原记录不完整")?;
        if self.ack.is_none() {
            let boss=self.before.plan.boss;
            before.same_target(&after,boss)?;
            if !after.idle || !before.idle || after.now<before.now.saturating_add(180)
                || before.boss()?!=boss || after.boss()?!=boss || (self.wire.is_none() && !matches!(self.state.as_str(),"handed"|"checked_unwired"))
                || before.daily.value!=2 || before.daily.complete || before.daily!=after.daily
                || before.count()?!=0 || after.count()?!=0 || before.bought()?!=0 || after.bought()?!=0
                || before.dps(boss)?!=after.dps(boss)?
                || ["gold","red_gold"].iter().any(|k|before.wallet[*k]!=after.wallet[*k]) {
                return Err(format!("未收到首购应答，当前进度 {}/3，已购 {} 次，钻石 {} → {}",
                    after.daily.value,after.bought()?,before.wallet["gold"],after.wallet["gold"]));
            }
            return Ok(json!({"independentRead":true,"unchangedPaidQuota":true,"boss":boss,
                "checkedAt":after.now,"goldSpent":0,"grantsReplay":false}));
        }
        domain::recheck_paid_sweep(&before,&self.before.plan,&self.ack.as_ref().ok_or("缺少公会首领应答")?.data,&after)
    }
    fn pending(&self) -> bool {
        !matches!(self.state.as_str(), "complete" | "checked_paid" | "checked_unused"|"checked_unwired" | "checked_free" | "checked_handoff" | "not_sent")
    }
    fn validate(&self, db: &Connection) -> Result<(), Error> {
        // Only immutable receipt evidence can be reused. Always check the live debit.
        super::pure_proof_cache::validate(super::pure_proof_cache::Family::GuildBattle,
            &encode(self)?, || self.validate_receipt())?;
        self.validate_funding(db)
    }
    fn validate_receipt(&self) -> Result<(), Error> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.record.validate");
        self.before.validate()?;
        let expected = match self.state.as_str() {
            "reserved" => (0, false, false, false),
            "handed" => (1, false, false, false),
            "wire_entered" => (2, true, false, false),
            "checked_handoff" => (2,false,false,true),
            "checked_free" => (3+u32::from(self.ack.is_some()), true, self.ack.is_some(), true),
            "checked_unused" => (3,true,false,true),
            "checked_unwired" => (2,false,false,true),
            "ack" => (3, true, true, false),
            "known" | "checked_paid" => (4, true, true, true),
            "complete" => (5, true, true, true),
            "not_sent" if matches!(self.version, 1 | 2) => (self.version, false, false, false),
            _ => return Err(Error::Storage),
        };
        if (
            self.version,
            self.wire.is_some(),
            self.ack.is_some(),
            self.known.is_some(),
        ) != expected
        {
            return Err(Error::Storage);
        }
        if let Some(wire) = &self.wire {
            if wire.floor != self.before.native.last().ok_or(Error::Storage)?.sequence
                || wire.body != self.before.body
            {
                return Err(Error::Storage);
            }
            let current = outbound(self.before.plan.command(), &wire.wire, &wire.body)?;
            if let Some((index, time)) = current {
                let last = self
                    .before
                    .reads
                    .iter()
                    .rev()
                    .find(|r| {
                        r["command"]
                            .as_u64()
                            .is_some_and(|c| crate::transport::needs_signature(c as u16))
                    })
                    .ok_or(Error::Storage)?;
                let command = last["command"]
                    .as_u64()
                    .and_then(|c| u16::try_from(c).ok())
                    .ok_or(Error::Storage)?;
                let body: Vec<u8> =
                    serde_json::from_value(last["body"].clone()).map_err(|_| Error::Storage)?;
                let raw: Vec<u8> =
                    serde_json::from_value(last["wire"].clone()).map_err(|_| Error::Storage)?;
                let (prior, _) = outbound(command, &raw, &body)?.ok_or(Error::Storage)?;
                let now = self
                    .before
                    .native
                    .iter()
                    .rev()
                    .find(|p| p.command == 1199)
                    .and_then(|p| p.data["time"].as_u64())
                    .ok_or(Error::Storage)?;
                if prior.checked_add(1) != Some(index) {
                    return Err(Error::Storage);
                }
                if u64::from(time) < now || u64::from(time) >= now + 9 {
                    return Err(Error::Changed);
                }
            }
        }
        if let Some(ack) = &self.ack {
            if ack.command != self.before.plan.command()
                || ack.sequence <= self.wire.as_ref().ok_or(Error::Storage)?.floor
            {
                return Err(Error::Storage);
            }
            ack.packet()?;
        }
        if matches!(self.state.as_str(),"checked_free"|"checked_handoff") {
            let known=self.known.as_ref().ok_or(Error::Storage)?;
            let packets=known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            if !known.history.is_empty() || self.free_facts(&packets,&known.reads).map_err(|_|Error::Storage)?!=known.facts {
                return Err(Error::Storage);
            }
        } else if matches!(self.state.as_str(),"checked_paid"|"checked_unused"|"checked_unwired") {
            let known = self.known.as_ref().ok_or(Error::Storage)?;
            let packets = known.after.iter().map(Fact::packet).collect::<Result<Vec<_>,_>>()?;
            if !known.history.is_empty() || self.paid_facts(&packets,&known.reads).map_err(|_|Error::Storage)? != known.facts {
                return Err(Error::Storage);
            }
        } else if let Some(known) = &self.known {
            let codec = Codec::bundled().map_err(|_| Error::Storage)?;
            let history = known
                .history
                .iter()
                .map(Fact::packet)
                .collect::<Result<Vec<_>, _>>()?;
            let p = known
                .after
                .iter()
                .map(Fact::packet)
                .collect::<Result<Vec<_>, _>>()?;
            validate_reads(&p, &known.reads)?;
            if p.iter().any(|after| {
                !history.iter().any(|event| {
                    event.sequence == after.sequence
                        && event.command == after.command
                        && event.body == after.body
                        && event.tail == after.tail
                        && event.data == after.data
                })
            }) {
                return Err(Error::Storage);
            }
            let after = domain::Before::observe(codec, &self.before.role(), &p)
                .map_err(|_| Error::Storage)?;
            let facts = domain::settle(
                codec,
                &self.before.observe()?,
                &self.before.plan,
                &history,
                &after,
            )
            .map_err(|_| Error::Storage)?;
            if facts != known.facts || !known.history.iter().any(|p| Some(p) == self.ack.as_ref()) {
                return Err(Error::Storage);
            }
        }
        Ok(())
    }
    fn validate_funding(&self, db: &Connection) -> Result<(), Error> {
        if self.before.plan.action == domain::Action::PaidSweep {
            let row:(String,i64,String,i64,Option<i64>,i64,String)=db.query_row(
                "SELECT identity,day,category,reserved,spent,income,state FROM entries WHERE id=?",[&self.before.attempt],
                |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).map_err(|_|Error::Storage)?;
            let (state, spent) = match self.state.as_str() {
                "complete" | "checked_paid" => (
                    "confirmed",
                    Some(
                        self.known.as_ref().ok_or(Error::Storage)?.facts["goldSpent"]
                            .as_i64()
                            .filter(|v| (0..=20).contains(v))
                            .ok_or(Error::Storage)?,
                    ),
                ),
                "not_sent" | "checked_unused"|"checked_unwired" => ("cancelled", None),
                _ => ("pending", None),
            };
            if row
                != (
                    self.before.identity.clone(),
                    self.before.day,
                    "guildboss".into(),
                    20,
                    spent,
                    0,
                    state.into(),
                )
            {
                return Err(Error::Storage);
            }
        }
        Ok(())
    }
}
fn encode<T: Serialize>(v: &T) -> Result<String, Error> {
    let raw = serde_json::to_string(v).map_err(|_| Error::Storage)?;
    if raw.len() > LIMIT {
        return Err(Error::Storage);
    }
    Ok(raw)
}
pub(super) fn validate_schema(db: &Connection) -> Result<(), Error> {
    schema(db).map(|_| ())
}
fn schema(db: &Connection) -> Result<bool, Error> {
    let mut s = db
        .prepare("SELECT name,type,sql FROM sqlite_master WHERE name=? COLLATE NOCASE")
        .map_err(|_| Error::Storage)?;
    let found = s
        .query_map([TABLE], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|_| Error::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    if found.is_empty() {
        return Ok(false);
    }
    if found.len() != 1 || found[0] != (TABLE.into(), "table".into(), SQL.into()) {
        return Err(Error::Storage);
    }
    let count: u32 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name=?",
            [TABLE],
            |r| r.get(0),
        )
        .map_err(|_| Error::Storage)?;
    let mut s = db
        .prepare("PRAGMA index_list(guildboss_attempts_v1)")
        .map_err(|_| Error::Storage)?;
    let indices = s
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, bool>(4)?,
            ))
        })
        .map_err(|_| Error::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    if count != 0
        || indices
            != [(
                "sqlite_autoindex_guildboss_attempts_v1_1".into(),
                true,
                "pk".into(),
                false,
            )]
    {
        return Err(Error::Storage);
    }
    Ok(true)
}
fn records(db: &Connection) -> Result<Vec<Record>, Error> {
    scoped_records(db,None)
}
fn scoped_records(db:&Connection,scope:Option<&super::role_owner::RoleOwner>)->Result<Vec<Record>,Error>{
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.records");
    if !schema(db)? {
        return Ok(Vec::new());
    }
    let mut s = db
        .prepare(
            "SELECT id,identity,role_key,record_json FROM guildboss_attempts_v1 WHERE ?1 IS NULL OR identity=?1 OR role_key=?2 ORDER BY rowid",
        )
        .map_err(|_| Error::Storage)?;
    let mut cursor = s.query(rusqlite::params![scope.map(|o|o.identity()),scope.map(|o|o.role_key())]).map_err(|_| Error::Storage)?;
    let mut values = Vec::new();
    let mut ids = BTreeSet::new();
    let mut pending = BTreeSet::new();
    while let Some(row) = cursor.next().map_err(|_| Error::Storage)? {
        let raw: String = row.get(3).map_err(|_| Error::Storage)?;
        if raw.len() > LIMIT || values.len() >= 100000 {
            return Err(Error::Storage);
        }
        let record: Record = serde_json::from_str(&raw).map_err(|_| Error::Storage)?;
        record.validate(db)?;
        let role = crate::legacy_giftcode::role_digest(record.before.rid, &record.before.server)
            .map_err(|_| Error::Storage)?;
        if encode(&record)? != raw
            || row.get::<_, String>(0).map_err(|_| Error::Storage)? != record.before.attempt
            || row.get::<_, String>(1).map_err(|_| Error::Storage)? != record.before.identity
            || row.get::<_, String>(2).map_err(|_| Error::Storage)? != role
            || !ids.insert(record.before.attempt.clone())
            || record.pending() && !pending.insert(role)
        {
            return Err(Error::Storage);
        }
        values.push(record);
    }
    Ok(values)
}
pub(crate) fn check_role_pending(
    db: &Connection,
    owner: &super::role_owner::RoleOwner,
) -> Result<(), Error> {
    if scoped_records(db,Some(owner))?.iter().any(|r| {
        r.pending()
            && owner.includes(
                &r.before.identity,
                &crate::legacy_giftcode::role_digest(r.before.rid, &r.before.server)
                    .unwrap_or_default(),
            )
    }) {
        return Err(Error::Pending);
    }
    Ok(())
}
pub(crate) fn check_identity_pending(db: &Connection, identity: &str) -> Result<(), Error> {
    if records(db)?
        .iter()
        .any(|r| r.pending() && r.before.identity == identity)
    {
        return Err(Error::Pending);
    }
    Ok(())
}
pub(crate) struct Permit {
    journal: Journal,
    owner: AttemptOwner,
    record: Record,
}
impl Journal {
    pub(crate) fn observe_guildboss(
        &self,
        owner: &AttemptOwner,
    ) -> Result<Option<(String, Option<Value>)>, Error> {
        #[cfg(all(test, windows))]
        let _deep_context = owner.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.observe");
        owner.original().map_err(|_| Error::Proof)?;
        self.checked_paths()?;
        let expected = Before::capture(owner)?;
        if self.path != owner.path() || self.identity != expected.identity {
            return Err(Error::Changed);
        }
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return owner
                .never_entered()
                .map(|_| None)
                .map_err(|_| Error::Changed);
        }
        let mut db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        let read = db
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|_| Error::Storage)?;
        let values = records(&read)?;
        let row = values.iter().find(|r| r.before.attempt == expected.attempt);
        if row.is_some_and(|r| r.before != expected)
            || row.is_none() && owner.never_entered().is_err()
        {
            return Err(Error::Changed);
        }
        let result = row.map(|r| (r.state.clone(), r.known.as_ref().map(|k| k.facts.clone())));
        owner.original().map_err(|_| Error::Proof)?;
        self.checked_paths()?;
        read.rollback().map_err(|_| Error::Storage)?;
        self.checked_paths()?;
        Ok(result)
    }
    pub(crate) fn cancel_unentered_guildboss(&self, owner: &AttemptOwner) -> Result<(), Error> {
        #[cfg(all(test, windows))]
        let _deep_context = owner.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.cancel");
        owner.never_entered().map_err(|_| Error::Proof)?;
        let expected = Before::capture(owner)?;
        self.checked_paths()?;
        if self.path != owner.path() || self.identity != expected.identity {
            return Err(Error::Changed);
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        let row = records(&db)?
            .into_iter()
            .find(|r| r.before.attempt == expected.attempt);
        drop(db);
        let Some(record) = row else {
            return Ok(());
        };
        if record.before != expected {
            return Err(Error::Changed);
        }
        if record.state == "not_sent" {
            return Ok(());
        }
        if !matches!(record.state.as_str(), "reserved" | "handed") {
            return Err(Error::Changed);
        }
        let mut permit = Permit {
            journal: self.clone(),
            owner: owner.clone(),
            record,
        };
        permit.not_sent()
    }
    fn daily_paid_attempt(&self, db:&Connection, day:i64)->Result<Option<Record>,Error> {
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        let stored=scoped_records(db,Some(owner))?;
        if let Some(row)=stored.iter().find(|r|r.before.identity==self.identity && r.before.day==day
            && owner.matches_role(r.before.rid,&r.before.server) && matches!(r.state.as_str(),"handed"|"wire_entered"|"ack") && r.daily_free_fight()) {
            return Ok(Some(row.clone()));
        }
        let mut rows=stored.into_iter().filter(|r| r.before.identity==self.identity
            && owner.matches_role(r.before.rid,&r.before.server) && r.before.day==day
            && r.before.plan.action==domain::Action::PaidSweep && !matches!(r.state.as_str(),"not_sent"|"checked_unused"|"checked_unwired"));
        let Some(row)=rows.next() else {return Ok(None)};
        if rows.next().is_some() {return Err(Error::Pending);}
        Ok((matches!(row.state.as_str(),"ack"|"wire_entered"|"handed") && row.is_daily_paid()).then_some(row))
    }
    pub(crate) fn daily_guildboss_ack(&self, day:i64)->Result<Option<String>,Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(None);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        let row=self.daily_paid_attempt(&db,day)?;
        self.checked_paths()?;
        Ok(row.map(|r|r.before.attempt))
    }
    pub(crate) fn recheck_paid_guildboss(&self, day:i64, attempt:&str, packets:&[Packet], reads:&[Value],
        mut check:impl FnMut()->Result<(),String>)->Result<(),String> {
        let mut reason=None;
        let result=self.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            let mut row=self.daily_paid_attempt(db,day)?.filter(|r|r.before.attempt==attempt).ok_or(Error::Changed)?;
            let old=encode(&row)?;
            let free=row.daily_free_fight();
            let facts=(if free{row.free_facts(packets,reads)}else{row.paid_facts(packets,reads)})
                .map_err(|why|{reason=Some(why);Error::Proof})?;
            row.known=Some(Known{history:vec![],after:packets.iter().map(Fact::capture).collect::<Result<_,_>>()?,reads:reads.to_vec(),facts});
            row.version+=1;
            let unused=!free && row.ack.is_none();
            row.state=if free && row.wire.is_none(){"checked_handoff"}else if free{"checked_free"}else if unused && row.wire.is_none(){"checked_unwired"}else if unused{"checked_unused"}else{"checked_paid"}.into();
            if !free && db.execute("UPDATE entries SET state=?,spent=?,updated=? WHERE id=? AND identity=? AND day=? AND category='guildboss' AND state='pending' AND reserved=20 AND spent IS NULL AND income=0",
                params![if unused{"cancelled"}else{"confirmed"},(!unused).then_some(20),chrono::Utc::now().timestamp(),attempt,self.identity,day]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            row.validate(db)?;
            if db.execute("UPDATE guildboss_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&row)?,attempt,self.identity,old]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            if !scoped_records(db,self.role_owner.as_ref())?.iter().any(|r|r.before.attempt==attempt && r.state==row.state) {return Err(Error::Changed);}
            Ok(())
        });
        result.map_err(|e|reason.unwrap_or_else(||format!("公会首领记录复核失败：{e}")))
    }
    pub(crate) fn guildboss_pending(&self) -> Result<bool, Error> {
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.pending");
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(false);
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        check_role_pending(&db, self.role_owner.as_ref().ok_or(Error::Proof)?)
            .map(|_| false)
            .or_else(|e| {
                if e == Error::Pending {
                    Ok(true)
                } else {
                    Err(e)
                }
            })
    }
    pub(crate) fn guild_history_preflight(&self, day: i64) -> Result<(), Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? { return Ok(()); }
        let mut db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| Error::Storage)?;
        let tx = db.transaction().map_err(|_| Error::Storage)?;
        super::recruit::foreign_guildboss(&tx, self, None, day)
    }
    pub(crate) fn reserve_guildboss(
        &self,
        owner: &AttemptOwner,
        mut check: impl FnMut() -> Result<(), String>,
    ) -> Result<Permit, Error> {
        #[cfg(all(test, windows))]
        let _deep_context = owner.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.reserve");
        let before = Before::capture(owner)?;
        if self.path != owner.path() || self.identity != before.identity {
            return Err(Error::Changed);
        }
        self.check_bound_role(before.rid, &before.server)?;
        let record = Record {
            before,
            // Reserve funds and hand off to the sole actor in one transaction.
            state: "handed".into(),
            version: 1,
            wire: None,
            ack: None,
            known: None,
        };
        #[cfg(all(test, windows))]
        let mut original_checks = 0u32;
        self.recruit_database(
            TransactionBehavior::Immediate,
            || {
                #[cfg(all(test, windows))]
                {
                    original_checks += 1;
                    crate::transport::guildboss::commit_check(false, original_checks);
                }
                check().map_err(|_| Error::Proof)
            },
            |db| {
                check_role_pending(db, self.role_owner.as_ref().ok_or(Error::Proof)?)?;
                super::recruit::foreign_guildboss(db, self, None,record.before.day)?;
                if owner.plan().action == domain::Action::PaidSweep {
                    let gate = crate::spending::Gate::new(
                        owner.path(),
                        owner.account(),
                        owner.channel(),
                        owner.role().rid,
                        &owner.role().server_id,
                        owner.policy().ok_or(Error::Proof)?.clone(),
                    )
                    .map_err(|_| Error::Proof)?;
                    gate.reserve_guildboss_in(self.role_owner.as_ref().ok_or(Error::Proof)?, db, owner).map_err(|e| match e {
                        crate::spending::Error::Pending => Error::Pending,
                        crate::spending::Error::Limit | crate::spending::Error::Reserve => {
                            Error::Invalid
                        }
                        _ => Error::Storage,
                    })?;
                }
                if !schema(db)? {
                    db.execute_batch(SQL).map_err(|_| Error::Storage)?;
                }
                db.execute(
                    "INSERT INTO guildboss_attempts_v1 VALUES (?,?,?,?)",
                    params![
                        record.before.attempt,
                        self.identity,
                        crate::legacy_giftcode::role_digest(
                            record.before.rid,
                            &record.before.server
                        )
                        .map_err(|_| Error::Storage)?,
                        encode(&record)?
                    ],
                )
                .map_err(|_| Error::Storage)?;
                scoped_records(db,self.role_owner.as_ref())?;
                Ok(())
            },
        )?;
        Ok(Permit {
            journal: self.clone(),
            owner: owner.clone(),
            record,
        })
    }
}
impl Permit {
    fn change(
        &mut self,
        mut check: impl FnMut() -> Result<(), String>,
        next: impl FnOnce(&mut Record) -> Result<(), Error>,
    ) -> Result<(), Error> {
        #[cfg(all(test, windows))]
        let _deep_context = self.owner.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.change");
        let old = encode(&self.record)?;
        let mut new = self.record.clone();
        next(&mut new)?;
        // Reject invalid wire evidence before acquiring the writer lock.
        if new.state == "wire_entered" {
            new.validate_receipt()?;
        }
        let journal = self.journal.clone();
        let owner = self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;scoped_records(db,journal.role_owner.as_ref())?;
            if matches!(new.state.as_str(),"handed"|"wire_entered") {super::recruit::foreign_guildboss(db,&journal,Some(&owner),owner.day().map_err(|_|Error::Proof)?)?;}
            if new.before.plan.action==domain::Action::PaidSweep&&matches!(new.state.as_str(),"complete"|"not_sent") {
                let (state,spent)=if new.state=="complete" {("confirmed",Some(new.known.as_ref().ok_or(Error::Proof)?.facts["goldSpent"].as_i64().ok_or(Error::Proof)?))}
                    else {("cancelled",None)};
                let changed=db.execute("UPDATE entries SET state=?,spent=?,updated=? WHERE id=? AND identity=? AND state='pending' AND reserved=20 AND category='guildboss'",
                    params![state,spent,chrono::Utc::now().timestamp(),new.before.attempt,journal.identity]).map_err(|_|Error::Storage)?;
                if changed!=1 {return Err(Error::Changed);}
            }
            new.validate(db)?;
            let changed=db.execute("UPDATE guildboss_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&new)?,new.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}scoped_records(db,journal.role_owner.as_ref())?;Ok(())
        })?;
        self.record = new;
        Ok(())
    }
    pub(crate) fn wire(&mut self, floor: u64, body: &[u8], wire: &[u8]) -> Result<(), Error> {
        #[cfg(all(test, windows))]
        let _deep_context = self.owner.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.wire");
        #[cfg(all(test, windows))]
        crate::transport::guildboss::sql_point();
        let o = self.owner.clone();
        self.change(
            move || o.original(),
            |r| {
                if r.state != "handed" {
                    return Err(Error::Changed);
                }
                r.wire = Some(Wire {
                    floor,
                    body: body.into(),
                    wire: wire.into(),
                });
                r.state = "wire_entered".into();
                r.version = 2;
                Ok(())
            },
        )
    }
    pub(crate) fn ack(&mut self, p: &Packet) -> Result<(), Error> {
        #[cfg(all(test, windows))]
        let _deep_context = self.owner.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.ack");
        let o = self.owner.clone();
        self.change(
            move || o.original(),
            |r| {
                if r.state != "wire_entered" {
                    return Err(Error::Changed);
                }
                r.ack = Some(Fact::capture(p)?);
                r.state = "ack".into();
                r.version = 3;
                Ok(())
            },
        )
    }
    pub(crate) fn complete(
        &mut self,
        h: &[Packet],
        after: &[Packet],
        reads: &[Value],
        facts: Value,
        mut check: impl FnMut() -> Result<(), String>,
    ) -> Result<(), Error> {
        #[cfg(all(test, windows))]
        let _deep_context = self.owner.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.complete");
        #[cfg(all(test, windows))]
        let mut original_checks = 0u32;
        self.change(
            || {
                #[cfg(all(test, windows))]
                {
                    original_checks += 1;
                    crate::transport::guildboss::commit_check(true, original_checks);
                }
                check()
            },
            |r| {
                if r.state != "ack" {
                    return Err(Error::Changed);
                }
                r.known = Some(Known {
                    history: h.iter().map(Fact::capture).collect::<Result<_, _>>()?,
                    after: after.iter().map(Fact::capture).collect::<Result<_, _>>()?,
                    reads: reads.to_vec(),
                    facts,
                });
                r.state = "complete".into();
                r.version = 5;
                Ok(())
            },
        )
    }
    pub(crate) fn not_sent(&mut self) -> Result<(), Error> {
        #[cfg(all(test, windows))]
        let _deep_context = self.owner.cost_context();
        #[cfg(all(test, windows))]
        let _deep_cost = crate::transport::guildboss::cost_test("sql.guildboss.not-sent");
        let o = self.owner.clone();
        self.change(
            move || o.never_entered(),
            |r| {
                if !matches!(r.state.as_str(), "reserved" | "handed") {
                    return Err(Error::Changed);
                }
                r.state = "not_sent".into();
                r.version += 1;
                Ok(())
            },
        )
    }
    pub(crate) fn pending(&self) -> bool {
        self.record.pending()
    }
}
fn outbound(command: u16, wire: &[u8], body: &[u8]) -> Result<Option<(u32, u32)>, Error> {
    if !crate::transport::needs_signature(command) {
        return if crate::codec::frame(command, body).map_err(|_| Error::Storage)? == wire {
            Ok(None)
        } else {
            Err(Error::Storage)
        };
    }
    let size = u32::from_be_bytes(
        wire.get(..4)
            .ok_or(Error::Storage)?
            .try_into()
            .map_err(|_| Error::Storage)?,
    ) as usize;
    let end = size
        .checked_add(4)
        .filter(|end| *end <= wire.len())
        .ok_or(Error::Storage)?;
    if size < 2 || wire.get(4..6) != Some(1197u16.to_be_bytes().as_slice()) {
        return Err(Error::Storage);
    }
    let codec = Codec::bundled().map_err(|_| Error::Storage)?;
    let mut used = 0;
    let value = crate::codec::decode_fields(
        &codec.schema.send["1197"],
        wire.get(6..end).ok_or(Error::Storage)?,
        &mut used,
        0,
    )
    .map_err(|_| Error::Storage)?;
    let index = value["idx"]
        .as_u64()
        .and_then(|x| u32::try_from(x).ok())
        .filter(|x| *x > 0)
        .ok_or(Error::Storage)?;
    let time = value["time"]
        .as_u64()
        .and_then(|x| u32::try_from(x).ok())
        .filter(|x| *x > 0)
        .ok_or(Error::Storage)?;
    if used != end - 6
        || value != crate::transport::signing_fields(command, index, time)
        || wire.get(end..)
            != Some(
                crate::codec::frame(command, body)
                    .map_err(|_| Error::Storage)?
                    .as_slice(),
            )
    {
        return Err(Error::Storage);
    }
    Ok(Some((index, time)))
}
fn validate_reads(packets: &[Packet], reads: &[Value]) -> Result<(), Error> {
    if reads.is_empty() || reads.len() > 64 || packets.is_empty() {
        return Err(Error::Storage);
    }
    let codec = Codec::bundled().map_err(|_| Error::Storage)?;
    let mut cursor = packets[0].sequence.checked_sub(1).ok_or(Error::Storage)?;
    let mut index = None;
    let mut commands = Vec::new();
    for read in reads {
        let object = read.as_object().ok_or(Error::Storage)?;
        let command = read["command"]
            .as_u64()
            .and_then(|x| u16::try_from(x).ok())
            .ok_or(Error::Storage)?;
        if !matches!(
            command,
            1199 | 10300 | 10400 | 21300 | 20030 | 11211 | 11025 | 11000
        ) || object.len() != 6
            || read["written"] != true
            || read["floor"].as_u64() != Some(cursor)
        {
            return Err(Error::Storage);
        }
        let values = if command == 11211 {
            json!({"type":4})
        } else {
            json!({})
        };
        let body: Vec<u8> =
            serde_json::from_value(read["body"].clone()).map_err(|_| Error::Storage)?;
        let raw: Vec<u8> =
            serde_json::from_value(read["wire"].clone()).map_err(|_| Error::Storage)?;
        if body != codec.encode(command, &values).map_err(|_| Error::Storage)? {
            return Err(Error::Storage);
        }
        if let Some((current, _)) = outbound(command, &raw, &body)? {
            if index.is_some_and(|previous: u32| previous.checked_add(1) != Some(current)) {
                return Err(Error::Storage);
            }
            index = Some(current);
        }
        let through = read["through"]
            .as_u64()
            .filter(|x| *x > cursor || command == 11025 && *x == cursor)
            .ok_or(Error::Storage)?;
        let interval = packets
            .iter()
            .filter(|p| p.sequence > cursor && p.sequence <= through)
            .collect::<Vec<_>>();
        if interval.len() != usize::try_from(through - cursor).map_err(|_| Error::Storage)? {
            return Err(Error::Storage);
        }
        let required = if command == 10300 {
            vec![10301, 10302]
        } else {
            vec![command]
        };
        for expected in required {
            let count = interval.iter().filter(|p| p.command == expected).count();
            if count == 0 && command != 11025
                || count > 1 && !matches!(expected, 21300 | 11025 | 11000)
            {
                return Err(Error::Storage);
            }
        }
        commands.push(command);
        cursor = through;
    }
    if packets.last().map(|p| p.sequence) != Some(cursor)
        || commands.len() < 6
        || commands[commands.len() - 6..] != [1199, 10400, 21300, 20030, 10300, 1199]
    {
        return Err(Error::Storage);
    }
    Ok(())
}

impl Permit {
    /// Full original native replay; caller owns the already-held SQL lease.
    pub(crate) fn socket_current_in(&self,db:&Connection,command:u16,floor:u64,body:&[u8])->Result<(),Error>{
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()?;
        let expected=Before::capture(&self.owner)?;
        let values=scoped_records(db,self.journal.role_owner.as_ref())?;
        let actual=values.iter().find(|row|row.before.attempt==self.record.before.attempt).ok_or(Error::Changed)?;
        if encode(actual)?!=encode(&self.record)?||encode(&actual.before)?!=encode(&expected)?{return Err(Error::Changed);}
        self.journal.check_bound_role(actual.before.rid,&actual.before.server)?;
        super::recruit::foreign_guildboss(db,&self.journal,Some(&self.owner),self.owner.day().map_err(|_|Error::Proof)?)?;
        if command!=self.owner.plan().command() {
            if actual.state!="ack"||actual.ack.as_ref().is_none_or(|ack|ack.command!=self.owner.plan().command()||ack.data["code"]!=1){return Err(Error::Changed);}
        }else{
            let wire=actual.wire.as_ref().ok_or(Error::Changed)?;
            if actual.state!="wire_entered"||command!=self.owner.plan().command()||wire.floor!=floor||wire.body!=body{return Err(Error::Changed);}
        }
        self.owner.original().map_err(|_|Error::Proof)?;self.journal.checked_paths()
    }
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{records(db).map(|_|())}
