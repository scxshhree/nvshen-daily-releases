//! Original guild_modes attempt and independently linked multi-category diamond rows.
use super::*;
use crate::{
    codec::Codec,
    guild_modes as domain,
    login::gateway::Role,
    transport::{guild_modes_native::GuildModesOwner, Packet},
};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
const TABLE: &str = "guild_modes_attempts_v1";
const SQL:&str="CREATE TABLE guild_modes_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
const LIMIT: usize = 32 * 1024 * 1024;
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Fact {
    sequence: u64,
    command: u16,
    body: Vec<u8>,
    data: Value,
}
impl Fact {
    fn capture(packet: &Packet) -> Result<Self, Error> {
        crate::economic_resources::complete_native_packet(
            Codec::bundled().map_err(|_| Error::Proof)?,
            packet,
        )
        .map_err(|_| Error::Proof)?;
        Ok(Self {
            sequence: packet.sequence,
            command: packet.command,
            body: packet.body.to_vec(),
            data: packet.data.clone().ok_or(Error::Proof)?,
        })
    }
    fn packet(&self) -> Result<Packet, Error> {
        let packet = Packet {
            sequence: self.sequence,
            command: self.command,
            body: self.body.clone().into(),
            tail: Vec::new().into(),
            data: Some(self.data.clone()),
        };
        crate::economic_resources::complete_native_packet(
            Codec::bundled().map_err(|_| Error::Storage)?,
            &packet,
        )
        .map_err(|_| Error::Storage)?;
        Ok(packet)
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct StoredRole {
    rid: u32,
    server: String,
    name: String,
    level: u16,
}
impl StoredRole {
    fn capture(role: &Role) -> Self {
        Self {
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
            level: role.level,
        }
    }
    fn role(&self) -> Role {
        Role {
            rid: self.rid,
            server_id: self.server.clone(),
            name: self.name.clone(),
            level: self.level,
        }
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
    role: StoredRole,
    day: i64,
    source: Value,
    options: Value,
    weekly: Value,
    policy: Option<Value>,
    native: Vec<Fact>,
    reads: Vec<domain::Read>,
    snapshot: domain::Snapshot,
    plan: domain::Plan,
    body: Vec<u8>,
}
impl Before {
    fn capture(owner: &GuildModesOwner) -> Result<Self, Error> {
        owner.original().map_err(|_| Error::Proof)?;
        let admission = owner.admission();
        let value = Self {
            schema: 1,
            attempt: owner.attempt().simple().to_string(),
            run: owner.run().simple().to_string(),
            identity: admission.identity().map_err(|_| Error::Proof)?,
            account: admission.account().into(),
            channel: admission.channel().into(),
            role: StoredRole::capture(admission.role()),
            day: admission.day().map_err(|_| Error::Proof)?,
            source: admission.evidence().map_err(|_| Error::Proof)?,
            options: admission.options().saved().clone(),
            weekly: owner.weekly_evidence().map_err(|_| Error::Proof)?,
            policy: owner
                .policy()
                .map(serde_json::to_value)
                .transpose()
                .map_err(|_| Error::Proof)?,
            native: owner
                .packets()
                .iter()
                .map(Fact::capture)
                .collect::<Result<_, _>>()?,
            reads: owner.reads().to_vec(),
            snapshot: owner.snapshot().clone(),
            plan: owner.plan().clone(),
            body: Codec::bundled()
                .map_err(|_| Error::Proof)?
                .encode(owner.plan().command(), &owner.plan().values())
                .map_err(|_| Error::Proof)?,
        };
        value.validate()?;
        Ok(value)
    }
    fn validate(&self) -> Result<(), Error> {
        let raw = encode(self)?;
        super::pure_proof_cache::validate(
            super::pure_proof_cache::Family::GuildModesBefore,
            &raw,
            || self.validate_pure(),
        )
    }
    fn validate_pure(&self) -> Result<(), Error> {
        if self.schema != 1
            || self.native.len() > 8192
            || self.role.rid == 0
            || crate::spending::identity(
                &self.account,
                &self.channel,
                self.role.rid,
                &self.role.server,
            )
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
        let codec = Codec::bundled().map_err(|_| Error::Storage)?;
        let packets = self
            .native
            .iter()
            .map(Fact::packet)
            .collect::<Result<Vec<_>, _>>()?;
        let options = domain::Options::parse(Some(&self.options)).map_err(|_| Error::Storage)?;
        let (mut before, time) =
            domain::native_snapshot(codec, &self.role.role(), &options, &packets, &self.reads)
                .map_err(|_| Error::Storage)?;
        if !self.weekly.is_null() {
            return Err(Error::Storage);
        }
        if before != self.snapshot
            || before
                .plan(&options, &self.plan.progress)
                .map_err(|_| Error::Storage)?
                .as_ref()
                != Some(&self.plan)
            || self.body
                != codec
                    .encode(self.plan.command(), &self.plan.values())
                    .map_err(|_| Error::Storage)?
            || crate::spending::server_day(i64::from(time)).map_err(|_| Error::Storage)? != self.day
            || self.source["identity"] != self.identity
            || self.source["rid"] != self.role.rid
            || self.source["server"] != self.role.server
            || self.source["source"]["guild_modes"].get(options.task.key())
                != Some(&self.options["params"])
        {
            return Err(Error::Storage);
        }
        let source = &self.source["source"];
        let absolute = |value: &Value| {
            value
                .as_str()
                .is_some_and(|raw| crate::migration_lineage::historical_absolute(std::path::Path::new(raw)))
        };
        let digest = |value: &Value| {
            value.as_str().is_some_and(|raw| {
                raw.len() == 64
                    && raw
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
        };
        if !absolute(&self.source["accountSource"])
            || !absolute(&source["settingsPath"])
            || !absolute(&source["source"])
            || !digest(&self.source["accountRevision"])
            || !digest(&source["settingsRevision"])
            || self.source["grantsWire"] != false
            || source["grantsWire"] != false
            || source.as_object().is_none_or(|row| row.len() != 5)
            || self.source.as_object().is_none_or(|row| row.len() != 7)
        {
            return Err(Error::Storage);
        }
        match (&self.policy, self.plan.total) {
            (Some(raw), amount) if amount > 0 => {
                let policy: crate::spending::Policy =
                    serde_json::from_value(raw.clone()).map_err(|_| Error::Storage)?;
                policy.validate().map_err(|_| Error::Storage)?;
                if self.plan.cost.iter().any(|(key, cost)| {
                    policy.categories.get(key).copied().unwrap_or(0) < u64::from(*cost)
                }) {
                    return Err(Error::Storage);
                }
            }
            (None, 0) => {}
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
    reads: Vec<domain::Read>,
    battle_reads: Vec<domain::Read>,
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
    controls: Vec<domain::Control>,
    known: Option<Known>,
}
impl Record {
    fn pending(&self) -> bool {
        !matches!(self.state.as_str(), "complete" | "rejected" | "not_sent")
    }
    fn validate_record(&self, db: &Connection) -> Result<(), Error> {
        self.validate_record_at(db, "main")
    }
    fn validate_record_at(&self, db: &Connection, schema: &str) -> Result<(), Error> {
        let raw = encode(self)?;
        super::pure_proof_cache::validate(
            super::pure_proof_cache::Family::GuildModes,
            &raw,
            || self.validate_pure(),
        )?;
        self.validate_entries_at(db, schema)
    }
    fn validate_pure(&self) -> Result<(), Error> {
        self.before.validate()?;
        let expected = match self.state.as_str() {
            "reserved" => (0, false, false, false),
            "handed" => (1, false, false, false),
            "wire_entered" => (2, true, false, false),
            "ack" => (3, true, true, false),
            "complete" | "rejected" => (5, true, true, true),
            "not_sent" if matches!(self.version, 1 | 2 | 3) => (self.version, false, false, false),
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
        let codec = Codec::bundled().map_err(|_| Error::Storage)?;
        if let Some(wire) = &self.wire {
            let floor = self.before.native.last().ok_or(Error::Storage)?.sequence;
            if self.before.plan.command() == 21317 {
                domain::validate_repeat_count(
                    &wire.wire,
                    &wire.body,
                    self.before.plan.quote.frames,
                )
                .map_err(|_| Error::Storage)?;
            }
            let (index, time) =
                domain::outbound(codec, self.before.plan.command(), &wire.wire, &wire.body)
                    .map_err(|_| Error::Storage)?
                    .ok_or(Error::Storage)?;
            let previous = self
                .before
                .reads
                .iter()
                .rev()
                .find(|read| crate::transport::needs_signature(read.command))
                .ok_or(Error::Storage)?;
            let (old, _) =
                domain::outbound(codec, previous.command, &previous.wire, &previous.body)
                    .map_err(|_| Error::Storage)?
                    .ok_or(Error::Storage)?;
            let now = self
                .before
                .native
                .iter()
                .rev()
                .find(|fact| fact.command == 1199)
                .and_then(|fact| fact.data["time"].as_u64())
                .ok_or(Error::Storage)?;
            if wire.floor != floor
                || wire.body != self.before.body
                || old.checked_add(1) != Some(index)
                || u64::from(time) < now
                || u64::from(time) >= now + 9
            {
                return Err(Error::Storage);
            }
        }
        if let Some(ack) = &self.ack {
            ack.packet()?;
            if !domain::ack_matches(&self.before.plan, ack.command)
                || ack.sequence <= self.wire.as_ref().ok_or(Error::Storage)?.floor
            {
                return Err(Error::Storage);
            }
        }
        if !self.controls.is_empty() {
            if !matches!(self.state.as_str(), "ack" | "complete" | "rejected")
                || !matches!(self.before.plan.command(), 24202 | 21308)
                || self.controls.len() > 512
            {
                return Err(Error::Storage);
            }
            let mut tokens = BTreeSet::new();
            for control in &self.controls {
                if !matches!(control.command, 20001 | 20028 | 20019 | 20005)
                    || control.token > control.floor
                    || !tokens.insert((control.command, control.token))
                {
                    return Err(Error::Storage);
                }
                domain::outbound(codec, control.command, &control.wire, &control.body)
                    .map_err(|_| Error::Storage)?;
            }
        }
        if let Some(known) = &self.known {
            if (self.state == "rejected") != (known.facts["rejected"] == true) {
                #[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=terminal state={} command={}",self.state,self.before.plan.command());return Err(Error::Storage);
            }
            let ack = self.ack.as_ref().ok_or(Error::Storage)?;
            let replies = known
                .history
                .iter()
                .filter(|fact| domain::ack_matches(&self.before.plan, fact.command))
                .count();
            if replies == 0
                || self.before.plan.command() != 21317 && replies != 1
                || replies > 2 * self.before.plan.quote.frames as usize
                || !known.history.iter().any(|fact| fact == ack)
            {
                #[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=ack-history state={} command={}",self.state,self.before.plan.command());return Err(Error::Storage);
            }
            let history = known
                .history
                .iter()
                .map(Fact::packet)
                .collect::<Result<Vec<_>, _>>()?;
            let mut cursor = self.wire.as_ref().ok_or(Error::Storage)?.floor;
            for packet in &history {
                if cursor.checked_add(1) != Some(packet.sequence) {
                    #[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=history-sequence state={} command={}",self.state,self.before.plan.command());return Err(Error::Storage);
                }
                cursor = packet.sequence;
            }
            let packets = known
                .after
                .iter()
                .map(Fact::packet)
                .collect::<Result<Vec<_>, _>>()?;
            if packets.last().map(|packet| packet.sequence) != Some(cursor)
                || known.after.iter().any(|fact| !known.history.contains(fact))
            {
                #[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=after-history state={} command={}",self.state,self.before.plan.command());return Err(Error::Storage);
            }
            let (mut after, time) = domain::native_snapshot(
                codec,
                &self.before.role.role(),
                &domain::Options::parse(Some(&self.before.options)).map_err(|_| Error::Storage)?,
                &packets,
                &known.reads,
            )
            .map_err(|error|{#[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=native-after command={} error={error:?}",self.before.plan.command());Error::Storage})?;
            after.weekly_count = self.before.snapshot.weekly_count;
            let wire = self.wire.as_ref().ok_or(Error::Storage)?;
            let (mut previous, mut was) =
                domain::outbound(codec, self.before.plan.command(), &wire.wire, &wire.body)
                    .map_err(|_| Error::Storage)?
                    .ok_or(Error::Storage)?;
            let mut signed = Vec::new();
            for read in known.battle_reads.iter().chain(&known.reads) {
                if read.floor < wire.floor || read.through > after.cursor {
                    #[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=read-window state={} command={}",self.state,self.before.plan.command());return Err(Error::Storage);
                }
                if let Some((index, time)) =
                    domain::outbound(codec, read.command, &read.wire, &read.body)
                        .map_err(|_| Error::Storage)?
                {
                    signed.push((index, time, read.floor));
                }
            }
            for control in &self.controls {
                if let Some((index, time)) =
                    domain::outbound(codec, control.command, &control.wire, &control.body)
                        .map_err(|_| Error::Storage)?
                {
                    signed.push((index, time, control.floor));
                }
            }
            signed.sort_by_key(|row| row.0);
            let mut floor = wire.floor;
            for (index, time, nextfloor) in signed {
                if previous.checked_add(1) != Some(index) || time < was || nextfloor < floor {
                    #[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=signature-chain state={} command={}",self.state,self.before.plan.command());return Err(Error::Storage);
                }
                previous = index;
                was = time;
                floor = nextfloor;
            }
            for read in &known.battle_reads {
                if read.command != 1199
                    || read.body
                        != codec
                            .encode(1199, &serde_json::json!({}))
                            .map_err(|_| Error::Storage)?
                    || read.through <= read.floor
                    || known
                        .history
                        .iter()
                        .filter(|p| {
                            read.floor < p.sequence
                                && p.sequence <= read.through
                                && p.command == 1199
                        })
                        .count()
                        != 1
                {
                    #[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=battle-read state={} command={}",self.state,self.before.plan.command());return Err(Error::Storage);
                }
            }
            let before_now = self
                .before
                .native
                .iter()
                .rev()
                .find(|fact| fact.command == 1199)
                .and_then(|fact| fact.data["time"].as_u64())
                .ok_or(Error::Storage)?;
            if u64::from(time) < before_now
                || crate::spending::server_day(i64::from(time)).map_err(|_| Error::Storage)?
                    != self.before.day
                || domain::delivered(
                    codec,
                    &self.before.snapshot,
                    &after,
                    &self.before.plan,
                    &ack.packet()?,
                    &history,
                    self.wire.as_ref().ok_or(Error::Storage)?.floor,
                    &known.reads,
                    &self.controls,
                )
                .map_err(|error|{#[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=delivery-replay command={} error={error:?}",self.before.plan.command());Error::Storage})?
                    != known.facts
            {
                #[cfg(all(test,windows))]eprintln!("[guild-known-refusal] point=delivery-facts state={} command={}",self.state,self.before.plan.command());return Err(Error::Storage);
            }
        }
        Ok(())
    }
    fn validate_entries_at(&self, db: &Connection, schema: &str) -> Result<(), Error> {
        let prefix = guild_modes_schema_prefix(schema)?;
        for (category, reserved) in &self.before.plan.cost {
            let id = format!("{}-{category}", self.before.attempt);
            let row:(String,i64,String,i64,Option<i64>,i64,String)=db.query_row(
                &format!("SELECT identity,day,category,reserved,spent,income,state FROM {prefix}entries WHERE id=?"),[&id],
                |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).map_err(|_|Error::Storage)?;
            let (state, spent) = match self.state.as_str() {
                "complete" | "rejected" => (
                    "confirmed",
                    Some(
                        self.known.as_ref().ok_or(Error::Storage)?.facts["costByCategory"]
                            .get(category)
                            .map_or(Some(0), Value::as_i64)
                            .filter(|v| *v >= 0 && *v <= i64::from(*reserved))
                            .ok_or(Error::Storage)?,
                    ),
                ),
                "not_sent" => ("cancelled", None),
                _ => ("pending", None),
            };
            let income = if matches!(self.state.as_str(), "complete" | "rejected") {
                self.known.as_ref().ok_or(Error::Storage)?.facts["diamondIncome"]
                    .as_i64()
                    .filter(|n| *n >= 0)
                    .ok_or(Error::Storage)?
            } else {
                0
            };
            if row
                != (
                    self.before.identity.clone(),
                    self.before.day,
                    category.clone(),
                    i64::from(*reserved),
                    spent,
                    income,
                    state.into(),
                )
            {
                return Err(Error::Storage);
            }
        }
        Ok(())
    }
}
fn encode<T: Serialize>(value: &T) -> Result<String, Error> {
    let raw = serde_json::to_string(value).map_err(|_| Error::Storage)?;
    if raw.len() > LIMIT {
        return Err(Error::Storage);
    }
    Ok(raw)
}
fn guild_modes_schema_prefix(schema: &str) -> Result<&'static str, Error> {
    match schema {
        "main" => Ok(""),
        "guildsecret_economic" => Ok("guildsecret_economic."),
        "interstellar_economic" => Ok("interstellar_economic."),
        _ => Err(Error::Storage),
    }
}
pub(super) fn validate_schema(db: &Connection) -> Result<bool, Error> {
    validate_schema_at(db, "main")
}
pub(super) fn validate_schema_at(db: &Connection, schema: &str) -> Result<bool, Error> {
    let prefix = guild_modes_schema_prefix(schema)?;
    let found: Option<(String, String, String)> = db
        .query_row(
            &format!("SELECT name,type,sql FROM {prefix}sqlite_master WHERE name=? COLLATE NOCASE"),
            [TABLE],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|_| Error::Storage)?;
    let Some((name, kind, sql)) = found else {
        return Ok(false);
    };
    if name != TABLE || kind != "table" || sql != SQL {
        return Err(Error::Storage);
    }
    let triggers: u32 = db
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM {prefix}sqlite_master WHERE type='trigger' AND tbl_name=?"
            ),
            [TABLE],
            |row| row.get(0),
        )
        .map_err(|_| Error::Storage)?;
    let mut statement = db
        .prepare(&format!(
            "PRAGMA {prefix}index_list(guild_modes_attempts_v1)"
        ))
        .map_err(|_| Error::Storage)?;
    let indexes = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })
        .map_err(|_| Error::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    if triggers != 0
        || indexes
            != [(
                "sqlite_autoindex_guild_modes_attempts_v1_1".into(),
                true,
                "pk".into(),
                false,
            )]
    {
        return Err(Error::Storage);
    }
    Ok(true)
}
pub(super) fn check_story_sweep_replacement_clear(db: &Connection) -> Result<(), Error> {
    super::story_sweep::check_replacement_clear(db)
}
pub(crate) fn check_replacement_clear(db: &Connection) -> Result<(), Error> {
    if rows(db)?.iter().any(Record::pending) {
        return Err(Error::Pending);
    }
    Ok(())
}
fn rows(db: &Connection) -> Result<Vec<Record>, Error> {
    rows_at(db, "main")
}
fn rows_at(db: &Connection, schema: &str) -> Result<Vec<Record>, Error> {
    let prefix = guild_modes_schema_prefix(schema)?;
    if !validate_schema_at(db, schema)? {
        return Ok(Vec::new());
    }
    let mut statement=db.prepare(&format!("SELECT id,identity,role_key,record_json FROM {prefix}guild_modes_attempts_v1 ORDER BY rowid")).map_err(|_|Error::Storage)?;
    let mut query = statement.query([]).map_err(|_| Error::Storage)?;
    let mut result = Vec::new();
    let mut ids = BTreeSet::new();
    let mut pending = BTreeSet::new();
    let mut progress = std::collections::BTreeMap::<String, domain::Progress>::new();
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
        let raw: String = row.get(3).map_err(|_| Error::Storage)?;
        if result.len() >= 100000 || raw.len() > LIMIT {
            return Err(Error::Storage);
        }
        let record: Record = serde_json::from_str(&raw).map_err(|_| Error::Storage)?;
        let role =
            crate::legacy_giftcode::role_digest(record.before.role.rid, &record.before.role.server)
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
        crate::migration_lineage::with_record_at(db,schema,&raw,||record.validate_record_at(db,schema),|_|Error::Storage)?;
        let options =
            domain::Options::parse(Some(&record.before.options)).map_err(|_| Error::Storage)?;
        let initial = record
            .before
            .snapshot
            .seed(&options)
            .map_err(|_| Error::Storage)?;
        let prefix = progress.entry(record.before.run.clone()).or_insert(initial);
        if *prefix != record.before.plan.progress {
            return Err(Error::Storage);
        }
        if record.state == "complete" {
            *prefix = prefix
                .advanced(&record.before.plan, &record.before.attempt)
                .map_err(|_| Error::Storage)?;
            if record.before.plan.command() == 24202
                && record
                    .known
                    .as_ref()
                    .is_some_and(|known| known.facts["result"] == 1)
            {
                prefix.wins += 1;
            }
        }
        result.push(record);
    }
    Ok(result)
}
pub(crate) fn check_role_pending(
    db: &Connection,
    owner: &super::role_owner::RoleOwner,
) -> Result<(), Error> {
    for row in rows(db)? {
        let role =
            crate::legacy_giftcode::role_digest(row.before.role.rid, &row.before.role.server)
                .map_err(|_| Error::Storage)?;
        if row.pending() && owner.includes(&row.before.identity, &role) {
            return Err(Error::Pending);
        }
    }
    Ok(())
}
pub(crate) fn check_role_pending_attached(
    db: &Connection,
    owner: &super::role_owner::RoleOwner,
) -> Result<(), Error> {
    for row in rows_at(db, "guildsecret_economic")? {
        let role =
            crate::legacy_giftcode::role_digest(row.before.role.rid, &row.before.role.server)
                .map_err(|_| Error::Storage)?;
        if row.pending() && owner.includes(&row.before.identity, &role) {
            return Err(Error::Pending);
        }
    }
    Ok(())
}
pub(crate) fn check_receipt_role_pending_at(
    db: &Connection,
    rid: u32,
    server: &str,
) -> Result<(), Error> {
    if rid == 0 || server.is_empty() {
        return Err(Error::Proof);
    }
    for row in rows_at(db, "guildsecret_economic")? {
        if row.pending() && row.before.role.rid == rid && row.before.role.server == server {
            return Err(Error::Pending);
        }
    }
    Ok(())
}
pub(crate) fn check_identity_pending(db: &Connection, identity: &str) -> Result<(), Error> {
    if rows(db)?
        .iter()
        .any(|row| row.pending() && row.before.identity == identity)
    {
        return Err(Error::Pending);
    }
    Ok(())
}
pub(crate) struct GuildModesPermit {
    journal: Journal,
    owner: GuildModesOwner,
    record: Record,
}
impl Journal {
    pub(crate) fn guild_modes_pending(&self) -> Result<bool, Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(false);
        }
        let mut db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        let tx = db.transaction().map_err(|_| Error::Storage)?;
        let result = if let Some(owner) = &self.role_owner {
            check_role_pending(&tx, owner)
        } else {
            #[cfg(test)]
            {
                check_identity_pending(&tx, &self.identity)
            }
            #[cfg(not(test))]
            {
                Err(Error::Proof)
            }
        };
        self.checked_paths()?;
        tx.rollback().map_err(|_| Error::Storage)?;
        self.checked_paths()?;
        result.map(|()| false).or_else(|e| {
            if e == Error::Pending {
                Ok(true)
            } else {
                Err(e)
            }
        })
    }
    pub(crate) fn reserve_guild_modes(
        &self,
        owner: &GuildModesOwner,
        mut check: impl FnMut() -> Result<(), String>,
    ) -> Result<GuildModesPermit, Error> {
        owner
            .admission()
            .reward_current()
            .map_err(|_| Error::Pending)?;
        let before = Before::capture(owner)?;
        if self.path != owner.path() || self.identity != before.identity {
            return Err(Error::Changed);
        }
        self.check_bound_role(before.role.rid, &before.role.server)?;
        let record = Record {
            before,
            state: "reserved".into(),
            version: 0,
            wire: None,
            ack: None,
            controls: vec![],
            known: None,
        };
        self.recruit_database(
            TransactionBehavior::Immediate,
            || check().map_err(|_| Error::Proof),
            |db| {
                super::recruit::foreign_guild_modes(db, self, None)?;
                if owner.plan().total > 0 {
                    let admission = owner.admission();
                    let gate = crate::spending::Gate::new(
                        owner.path(),
                        admission.account(),
                        admission.channel(),
                        admission.role().rid,
                        &admission.role().server_id,
                        owner.policy().ok_or(Error::Proof)?.clone(),
                    )
                    .map_err(|_| Error::Proof)?;
                    gate.with_full_approval(admission.full_approval()).reserve_guild_modes_in(db, owner).map_err(|e| {
                        if e == crate::spending::Error::Pending {
                            Error::Pending
                        } else {
                            Error::Invalid
                        }
                    })?;
                }

                if !validate_schema(db)? {
                    db.execute_batch(SQL).map_err(|_| Error::Storage)?;
                }
                let role = crate::legacy_giftcode::role_digest(
                    record.before.role.rid,
                    &record.before.role.server,
                )
                .map_err(|_| Error::Storage)?;
                db.execute(
                    "INSERT INTO guild_modes_attempts_v1 VALUES (?,?,?,?)",
                    params![record.before.attempt, self.identity, role, encode(&record)?],
                )
                .map_err(|_| Error::Storage)?;
                rows(db)?;
                Ok(())
            },
        )?;
        Ok(GuildModesPermit {
            journal: self.clone(),
            owner: owner.clone(),
            record,
        })
    }
}
impl GuildModesPermit {
    fn change(
        &mut self,
        mut check: impl FnMut() -> Result<(), String>,
        next: impl FnOnce(&mut Record) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let _reward = self
            .owner
            .admission()
            .reward_lease()
            .map_err(|_| Error::Pending)?;
        let old = encode(&self.record)?;
        let mut record = self.record.clone();
        next(&mut record)?;
        let journal = self.journal.clone();
        let owner = self.owner.clone();
        journal.recruit_database(TransactionBehavior::Immediate,||check().map_err(|_|Error::Proof),|db| {
            owner.original().map_err(|_|Error::Proof)?;rows(db)?;
            if matches!(record.state.as_str(),"handed"|"wire_entered"|"ack"|"complete"|"rejected") {
                super::recruit::foreign_guild_modes(db,&journal,Some(&owner))?;
                owner.policy_current_in(db)?;
            }
            if matches!(record.state.as_str(),"complete"|"rejected"|"not_sent") {
                for (category,reserved) in &record.before.plan.cost {
                    let id=format!("{}-{category}",record.before.attempt);
                    let (state,spent)=if matches!(record.state.as_str(),"complete"|"rejected") {("confirmed",Some(record.known.as_ref().ok_or(Error::Proof)?.facts["costByCategory"].get(category).map_or(Some(0),Value::as_i64).ok_or(Error::Proof)?))}else{("cancelled",None)};
                    let changed=db.execute("UPDATE entries SET state=?,spent=?,income=?,updated=? WHERE id=? AND identity=? AND state='pending' AND reserved=? AND category=? AND spent IS NULL AND income=0 AND day=?",
                        params![state,spent,if matches!(record.state.as_str(),"complete"|"rejected"){record.known.as_ref().ok_or(Error::Proof)?.facts["diamondIncome"].as_i64().ok_or(Error::Proof)?}else{0},chrono::Utc::now().timestamp(),id,journal.identity,reserved,category,record.before.day]).map_err(|_|Error::Storage)?;
                    if changed!=1 {return Err(Error::Changed);}
                }
            }
            record.validate_record(db)?;
            let changed=db.execute("UPDATE guild_modes_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",
                params![encode(&record)?,record.before.attempt,journal.identity,old]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}rows(db)?;Ok(())
        })?;
        self.record = record;
        Ok(())
    }
    pub(crate) fn handed(
        &mut self,
        check: impl FnMut() -> Result<(), String>,
    ) -> Result<(), Error> {
        #[cfg(all(test, windows))]
        crate::transport::guild_modes_native::test_point("handed-sql", &self.owner);
        self.change(check, |record| {
            if record.state != "reserved" {
                return Err(Error::Changed);
            }
            record.state = "handed".into();
            record.version = 1;
            Ok(())
        })
    }
    pub(crate) fn wire(&mut self, floor: u64, body: &[u8], wire: &[u8]) -> Result<(), Error> {
        #[cfg(all(test, windows))]
        crate::transport::guild_modes_native::test_point("wire-sql", &self.owner);
        let owner = self.owner.clone();
        self.change(
            move || owner.original(),
            |record| {
                if record.state != "handed" {
                    return Err(Error::Changed);
                }
                record.wire = Some(Wire {
                    floor,
                    body: body.into(),
                    wire: wire.into(),
                });
                record.state = "wire_entered".into();
                record.version = 2;
                Ok(())
            },
        )
    }
    pub(crate) fn ack(&mut self, packet: &Packet) -> Result<(), Error> {
        let owner = self.owner.clone();
        self.change(
            move || owner.original(),
            |record| {
                if record.state != "wire_entered" {
                    return Err(Error::Changed);
                }
                record.ack = Some(Fact::capture(packet)?);
                record.state = "ack".into();
                record.version = 3;
                Ok(())
            },
        )
    }
    pub(crate) fn control(&mut self, control: &domain::Control) -> Result<(), Error> {
        let owner = self.owner.clone();
        self.change(
            move || owner.current(),
            |record| {
                if record.state != "ack"
                    || !matches!(record.before.plan.command(), 24202 | 21308)
                    || record
                        .controls
                        .iter()
                        .any(|old| (old.command, old.token) == (control.command, control.token))
                {
                    return Err(Error::Changed);
                }
                record.controls.push(control.clone());
                Ok(())
            },
        )
    }
    pub(crate) fn complete(
        &mut self,
        history: &[Packet],
        after: &[Packet],
        reads: &[domain::Read],
        battle_reads: &[domain::Read],
        controls: &[domain::Control],
        facts: Value,
        check: impl FnMut() -> Result<(), String>,
    ) -> Result<(), Error> {
        self.change(check, |record| {
            if record.state != "ack" || record.controls != controls {
                return Err(Error::Changed);
            }
            record.known = Some(Known {
                history: history
                    .iter()
                    .map(Fact::capture)
                    .collect::<Result<_, _>>()?,
                after: after.iter().map(Fact::capture).collect::<Result<_, _>>()?,
                reads: reads.to_vec(),
                battle_reads: battle_reads.to_vec(),
                facts,
            });
            record.state = if record
                .known
                .as_ref()
                .is_some_and(|known| known.facts["rejected"] == true)
            {
                "rejected"
            } else {
                "complete"
            }
            .into();
            record.version = 5;
            Ok(())
        })
    }
    pub(crate) fn not_sent(&mut self) -> Result<(), Error> {
        let owner = self.owner.clone();
        self.change(
            move || owner.never_entered(),
            |record| {
                if !matches!(
                    record.state.as_str(),
                    "reserved" | "handed" | "wire_entered"
                ) {
                    return Err(Error::Changed);
                }
                record.wire = None;
                record.state = "not_sent".into();
                record.version += 1;
                Ok(())
            },
        )
    }
}

impl Journal {
    // This is a read-only observation of the exact original owner after a
    // transaction may have committed before its final CURRENT returned an error.
    pub(crate) fn recover_guild_modes(
        &self,
        owner: &GuildModesOwner,
    ) -> Result<Option<GuildModesPermit>, Error> {
        owner.journal_current().map_err(|_| Error::Storage)?;
        let expected = Before::capture(owner)?;
        if self.path != owner.path() || self.identity != expected.identity {
            return Err(Error::Proof);
        }
        self.check_bound_role(expected.role.rid, &expected.role.server)?;
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(None);
        }
        let mut db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        let read = db.transaction().map_err(|_| Error::Storage)?;
        let original = rows(&read)?
            .into_iter()
            .find(|record| record.before.attempt == expected.attempt);
        if original
            .as_ref()
            .is_some_and(|record| record.before != expected)
        {
            return Err(Error::Proof);
        }
        self.checked_paths()?;
        read.rollback().map_err(|_| Error::Storage)?;
        self.checked_paths()?;
        owner.journal_current().map_err(|_| Error::Storage)?;
        Ok(original.map(|record| GuildModesPermit {
            journal: self.clone(),
            owner: owner.clone(),
            record,
        }))
    }
}
impl GuildModesPermit {
    pub(crate) fn confirmed_original(&self) -> Result<Option<(Value, Value)>, Error> {
        self.owner.journal_current().map_err(|_| Error::Proof)?;
        self.journal.checked_paths()?;
        let db = Connection::open_with_flags(&self.journal.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        self.record.validate_record(&db)?;
        let actual: Option<String> = db
            .query_row(
                "SELECT record_json FROM guild_modes_attempts_v1 WHERE id=? AND identity=?",
                params![self.record.before.attempt, self.journal.identity],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| Error::Storage)?;
        if actual.as_deref() != Some(encode(&self.record)?.as_str()) {
            return Err(Error::Changed);
        }
        rows(&db)?;
        drop(db);
        self.journal.checked_paths()?;
        self.owner.journal_current().map_err(|_| Error::Proof)?;
        if !matches!(self.record.state.as_str(), "complete" | "rejected") {
            return Ok(None);
        }
        let known = self.record.known.as_ref().ok_or(Error::Storage)?;
        let packets = known
            .after
            .iter()
            .map(Fact::packet)
            .collect::<Result<Vec<_>, _>>()?;
        let (mut after, _) = domain::native_snapshot(
            Codec::bundled().map_err(|_| Error::Storage)?,
            &self.record.before.role.role(),
            &domain::Options::parse(Some(&self.record.before.options))
                .map_err(|_| Error::Storage)?,
            &packets,
            &known.reads,
        )
        .map_err(|_| Error::Storage)?;
        after.weekly_count = self.record.before.snapshot.weekly_count;
        Ok(Some((known.facts.clone(), after.evidence())))
    }
}

pub(crate) struct GuildModesSocketGuard {
    db: Connection,
    _reward: crate::receipts::guild_modes_fence::RewardLease,
}
impl Drop for GuildModesSocketGuard {
    fn drop(&mut self) {
        let _ = self.db.execute_batch("ROLLBACK");
    }
}
impl GuildModesPermit {
    pub(crate) fn control_socket(
        &self,
        command: u16,
        floor: u64,
        body: &[u8],
        check: impl FnMut() -> Result<(), String>,
    ) -> Result<GuildModesSocketGuard, Error> {
        self.socket_guard(command, floor, body, check)
    }
    pub(crate) fn socket_guard(
        &self,
        command: u16,
        floor: u64,
        body: &[u8],
        mut check: impl FnMut() -> Result<(), String>,
    ) -> Result<GuildModesSocketGuard, Error> {
        check().map_err(|_| Error::Proof)?;
        self.owner.current().map_err(|_| Error::Proof)?;
        self.journal.checked_paths()?;
        #[cfg(all(test, windows))]
        crate::transport::guild_modes_native::test_point("cross-reward-before-lock", &self.owner);
        let reward = self
            .owner
            .admission()
            .reward_lease()
            .map_err(|_| Error::Pending)?;
        let db = Connection::open_with_flags(&self.journal.path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        db.execute_batch("BEGIN IMMEDIATE")
            .map_err(|_| Error::Storage)?;
        let guard = GuildModesSocketGuard {
            db,
            _reward: reward,
        };
        #[cfg(all(test, windows))]
        crate::transport::guild_modes_native::test_point("socket-after-lock", &self.owner);
        // BEGIN can wait: re-read own row, policy/source/custody and all foreign
        // owners on this same held connection immediately before write_all.
        check().map_err(|_| Error::Proof)?;
        self.owner.current().map_err(|_| Error::Proof)?;
        self.journal.checked_paths()?;
        let expected = Before::capture(&self.owner)?;
        let actual = rows(&guard.db)?
            .into_iter()
            .find(|row| row.before.attempt == expected.attempt)
            .ok_or(Error::Changed)?;
        if encode(&actual)? != encode(&self.record)? || actual.before != expected {
            return Err(Error::Changed);
        }
        let wire = actual.wire.as_ref().ok_or(Error::Changed)?;
        let mutation = actual.state == "wire_entered"
            && command == actual.before.plan.command()
            && wire.floor == floor
            && wire.body == body;
        let control = actual.state == "ack"
            && matches!(actual.before.plan.command(), 24202 | 21308)
            && actual
                .controls
                .last()
                .is_some_and(|c| c.command == command && c.floor == floor && c.body == body);
        if !mutation && !control {
            return Err(Error::Changed);
        }
        guard._reward.current().map_err(|_| Error::Pending)?;
        {
            let result =
                super::recruit::foreign_guild_modes(&guard.db, &self.journal, Some(&self.owner));
            #[cfg(all(test, windows))]
            super::blackshop_helper_sql_observer::observe(
                "guild_modes",
                &guard.db,
                "guild_modes_attempts_v1",
                &self.record.before.attempt,
                &result,
            );
            result?;
        }
        self.owner.policy_current_in(&guard.db)?;
        check().map_err(|_| Error::Proof)?;
        self.owner.current().map_err(|_| Error::Proof)?;
        self.journal.checked_paths()?;
        #[cfg(all(test, windows))]
        crate::transport::guild_modes_native::test_point("socket-validated", &self.owner);
        Ok(guard)
    }
}

/// Only this retained live owner can identify its own pending row and debit
/// entries. A stored DTO, matching identity, day, body or copied SQL row cannot.
pub(crate) fn owned_entry_ids(
    db: &Connection,
    journal: &Journal,
    owner: &GuildModesOwner,
) -> Result<BTreeSet<String>, Error> {
    owner.original().map_err(|_| Error::Proof)?;
    journal.checked_paths()?;
    let before = Before::capture(owner)?;
    if journal.path != owner.path() || journal.identity != before.identity {
        return Err(Error::Changed);
    }
    journal.check_bound_role(before.role.rid, &before.role.server)?;
    let scope = journal.role_owner.as_ref().ok_or(Error::Proof)?;
    let mut original = None;
    for row in rows(db)? {
        if row.before.attempt == before.attempt {
            if original.is_some() || row.before != before || !row.pending() {
                return Err(Error::Changed);
            }
            original = Some(row);
        } else {
            let role =
                crate::legacy_giftcode::role_digest(row.before.role.rid, &row.before.role.server)
                    .map_err(|_| Error::Storage)?;
            if row.pending() && scope.includes(&row.before.identity, &role) {
                return Err(Error::Pending);
            }
        }
    }
    original.ok_or(Error::Changed)?;
    Ok(before
        .plan
        .cost
        .keys()
        .map(|category| format!("{}-{category}", before.attempt))
        .collect())
}

/// A durable terminal for the exact live owner; never reconstruction authority.
pub(crate) struct GuildModesTerminal {
    permit: GuildModesPermit,
    raw: String,
}
impl GuildModesTerminal {
    pub(crate) fn owner(&self) -> &GuildModesOwner {
        &self.permit.owner
    }
    pub(crate) fn state(&self) -> &str {
        &self.permit.record.state
    }
    pub(crate) fn current(&self) -> Result<(), String> {
        self.owner().journal_current()?;
        let original = self
            .permit
            .journal
            .recover_guild_modes(self.owner())
            .map_err(|e| e.to_string())?
            .ok_or("Original guild_modes terminal missing")?;
        if original.record.pending()
            || encode(&original.record).map_err(|e| e.to_string())? != self.raw
        {
            return Err("Original guild_modes terminal changed".into());
        }
        self.owner().journal_current()
    }
    pub(crate) fn confirmed(&self) -> Result<Option<(Value, Value)>, Error> {
        self.current().map_err(|_| Error::Proof)?;
        self.permit.confirmed_original()
    }
}
impl GuildModesPermit {
    pub(crate) fn terminal(&self) -> Result<Option<GuildModesTerminal>, Error> {
        if self.record.pending() {
            return Ok(None);
        }
        let terminal = GuildModesTerminal {
            permit: GuildModesPermit {
                journal: self.journal.clone(),
                owner: self.owner.clone(),
                record: self.record.clone(),
            },
            raw: encode(&self.record)?,
        };
        terminal.current().map_err(|_| Error::Proof)?;
        Ok(Some(terminal))
    }
}

pub(super) fn check_journal_pending(db: &Connection, journal: &Journal) -> Result<(), Error> {
    if let Some(owner) = &journal.role_owner {
        return check_role_pending(db, owner);
    }
    #[cfg(test)]
    {
        check_identity_pending(db, &journal.identity)
    }
    #[cfg(not(test))]
    {
        Err(Error::Proof)
    }
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
