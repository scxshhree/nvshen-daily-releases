//! Original invocation-owned canonical attempts. Stored bytes never mint owners.
use super::*;
use crate::{gemrealm as domain, transport::gemrealm_native::Owner};
use rusqlite::OptionalExtension;
use std::collections::BTreeSet;
const TABLE: &str = "gemrealm_attempts_v1";
const SQL:&str="CREATE TABLE gemrealm_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL)";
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
            data: Some(self.data.clone()),
            tail: Vec::new().into(),
        };
        domain::native(Codec::bundled().map_err(|_| Error::Storage)?, &p)
            .map_err(|_| Error::Storage)?;
        Ok(p)
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Before {
    schema: u8,
    id: String,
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
    policy: Option<crate::spending::Policy>,
    task: domain::Task,
    plan: domain::Plan,
    native: Vec<Fact>,
    reads: Vec<domain::Read>,
    snapshot: Value,
}
impl Before {
    fn capture(owner: &Owner) -> Result<Self, Error> {
        owner.original().map_err(|_| Error::Proof)?;
        let a = owner.admission();
        let role = a.role();
        let out = Self {
            schema: 1,
            id: owner.id().simple().to_string(),
            run: owner.run().simple().to_string(),
            identity: a.identity().map_err(|_| Error::Proof)?,
            account: a.account().into(),
            channel: a.channel().into(),
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
            level: role.level,
            day: a.day().map_err(|_| Error::Proof)?,
            source: a.evidence().map_err(|_| Error::Proof)?,
            options: a.options().saved().clone(),
            policy: owner.policy().cloned(),
            task: a.options().task,
            plan: owner.plan().clone(),
            native: owner
                .packets()
                .iter()
                .map(Fact::capture)
                .collect::<Result<_, _>>()?,
            reads: owner.reads().to_vec(),
            snapshot: serde_json::to_value(owner.before()).map_err(|_| Error::Proof)?,
        };
        out.validate()?;
        Ok(out)
    }
    fn role(&self) -> Role {
        Role {
            rid: self.rid,
            server_id: self.server.clone(),
            name: self.name.clone(),
            level: self.level,
        }
    }
    fn parsed(&self) -> Result<domain::Snapshot, Error> {
        let packets = self
            .native
            .iter()
            .map(Fact::packet)
            .collect::<Result<Vec<_>, _>>()?;
        domain::snapshot(
            Codec::bundled().map_err(|_| Error::Storage)?,
            &self.role(),
            self.task,
            &packets,
            &self.reads,
        )
        .map_err(|_| Error::Storage)
    }
    fn validate(&self) -> Result<(), Error> {
        let before = self.parsed()?;
        let options =
            domain::Options::parse(self.task, Some(&self.options)).map_err(|_| Error::Storage)?;
        if self.schema != 1
            || self.rid == 0
            || [&self.id, &self.run].iter().any(|id| {
                uuid::Uuid::parse_str(id).map_or(true, |u| {
                    u.is_nil() || u.simple().to_string() != id.as_str()
                })
            })
            || crate::spending::identity(&self.account, &self.channel, self.rid, &self.server)
                .map_err(|_| Error::Storage)?
                != self.identity
            || serde_json::to_value(&before).map_err(|_| Error::Storage)? != self.snapshot
            || crate::spending::server_day(i64::from(before.now)).map_err(|_| Error::Storage)?
                != self.day
            || !options.writes()
        {
            return Err(Error::Storage);
        }
        match &self.plan {
            domain::Plan::Resume {
                status_floor,
                resume_sequence,
                target,
                rob_type,
            } => {
                if before
                    .busy
                    .as_ref()
                    .is_none_or(|v| v != &json!({"combat_type":30,"type":1}))
                    || ![1, 2].contains(rob_type)
                    || options.auto_occupy.is_some()
                {
                    return Err(Error::Storage);
                }
                let frames = self
                    .native
                    .iter()
                    .filter(|f| f.sequence > *status_floor && f.command == 20013)
                    .collect::<Vec<_>>();
                if frames.len() != 1
                    || frames[0].sequence != *resume_sequence
                    || before
                        .resume_target(&frames[0].data)
                        .map_err(|_| Error::Storage)?
                        != *target
                {
                    return Err(Error::Storage);
                }
            }
            _ => {
                if before
                    .select(&options)
                    .map_err(|_| Error::Storage)?
                    .as_ref()
                    != Some(&self.plan)
                {
                    return Err(Error::Storage);
                }
            }
        }
        if (self.plan.cost() > 0) != self.policy.is_some() {
            return Err(Error::Storage);
        }
        if let Some(policy) = &self.policy {
            policy.validate().map_err(|_| Error::Storage)?;
            if self.plan.cost() > policy.day_limit
                || self.plan.cost() > policy.categories.get("other").copied().unwrap_or(0)
                || before
                    .resources
                    .total(3)
                    .map_err(|_| Error::Storage)?
                    .checked_sub(self.plan.cost())
                    .is_none_or(|balance| balance < policy.reserve)
            {
                return Err(Error::Storage);
            }
        }
        if self.source["identity"] != self.identity
            || self.source["rid"] != self.rid
            || self.source["server"] != self.server
            || self.source["effectiveOptions"] != self.options
            || self.source["grantsWire"] != false
        {
            return Err(Error::Storage);
        }
        if crate::settings::gemrealm::source_record::replay_for(
            &self.source["sourceReceipt"],
            &self.account,
            &self.channel,
            &self.role(),
        )
        .map_err(|_| Error::Storage)?
            != self.options
        {
            return Err(Error::Storage);
        }
        let source = &self.source["source"];
        let absolute = |v: &Value| v.as_str().is_some_and(|p| crate::migration_lineage::historical_absolute(Path::new(p)));
        let digest = |v: &Value| {
            v.as_str().is_some_and(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
        };
        if self.source.as_object().is_none_or(|m| m.len() != 10)
            || source.as_object().is_none_or(|m| m.len() != 9)
            || !absolute(&self.source["accountSource"])
            || !absolute(&source["settingsPath"])
            || !absolute(&source["source"])
            || !digest(&self.source["accountRevision"])
            || !digest(&source["settingsRevision"])
            || source["grantsWire"] != false
            || ["whitelistSha256", "allRolesSha256", "accountsSavedSha256"]
                .iter()
                .any(|key| !source[*key].is_null() && !digest(&source[*key]))
        {
            return Err(Error::Storage);
        }
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Wire {
    command: u16,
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
    controls: Vec<domain::Control>,
    facts: Value,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Record {
    before: Before,
    state: String,
    wire: Vec<Wire>,
    ack: Vec<Fact>,
    known: Option<Known>,
}
impl Record {
    fn paid(&self, db: &Connection, name: &str) -> Result<(), Error> {
        if self.before.plan.cost() == 0 {
            return Ok(());
        }
        if !matches!(name, "main" | "guildsecret_economic") {
            return Err(Error::Storage);
        }
        let actual:(String,i64,String,u64,Option<u64>,u64,String)=db.query_row(&format!("SELECT identity,day,category,reserved,spent,income,state FROM {name}.entries WHERE id=?"),[&self.before.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).map_err(|_|Error::Storage)?;
        let (spent, income, state) = match self.state.as_str() {
            "complete" => (
                Some(self.before.plan.cost()),
                self.known.as_ref().ok_or(Error::Storage)?.facts["delivery"]["diamondIncome"]
                    .as_u64()
                    .ok_or(Error::Storage)?,
                "confirmed",
            ),
            "rejected" => (Some(0), 0, "confirmed"),
            "not_sent" => (None, 0, "cancelled"),
            _ => (None, 0, "pending"),
        };
        if actual
            != (
                self.before.identity.clone(),
                self.before.day,
                "other".into(),
                self.before.plan.cost(),
                spent,
                income,
                state.into(),
            )
        {
            return Err(Error::Storage);
        }
        Ok(())
    }
    fn pending(&self) -> bool {
        !matches!(self.state.as_str(), "complete" | "not_sent" | "rejected")
    }
    fn validate(&self) -> Result<(), Error> {
        self.before.validate()?;
        if !matches!(
            self.state.as_str(),
            "reserved" | "wire_entered" | "ack" | "complete" | "rejected" | "not_sent"
        ) || matches!(self.state.as_str(), "reserved" | "not_sent")
            && (!self.wire.is_empty() || !self.ack.is_empty() || self.known.is_some())
            || matches!(self.state.as_str(), "wire_entered" | "ack") && self.known.is_some()
            || matches!(self.state.as_str(), "complete" | "rejected") && self.known.is_none()
        {
            return Err(Error::Storage);
        }
        let codec = Codec::bundled().map_err(|_| Error::Storage)?;
        let task = self.before.task;
        let commands = self
            .before
            .plan
            .commands(task)
            .map_err(|_| Error::Storage)?;
        if self.wire.len() > commands.len() {
            return Err(Error::Storage);
        }
        let mut floor = self.before.native.last().ok_or(Error::Storage)?.sequence;
        let mut last_signature = self.before.reads.iter().rev().find_map(|r| {
            crate::usegift::outbound(codec, r.command, &r.wire, &r.body)
                .ok()
                .flatten()
                .map(|(index, _)| index)
        });
        for (index, w) in self.wire.iter().enumerate() {
            if w.command != commands[index]
                || w.floor < floor
                || index == 0 && w.floor != floor
                || w.body
                    != codec
                        .encode(
                            w.command,
                            &self
                                .before
                                .plan
                                .values(task, &self.before.parsed()?)
                                .map_err(|_| Error::Storage)?,
                        )
                        .map_err(|_| Error::Storage)?
                || w.wire.is_empty()
            {
                return Err(Error::Storage);
            }
            if let Some((signature, time)) =
                crate::usegift::outbound(codec, w.command, &w.wire, &w.body)
                    .map_err(|_| Error::Storage)?
            {
                if last_signature.is_some_and(|old: u32| old.checked_add(1) != Some(signature)) {
                    return Err(Error::Storage);
                }
                last_signature = Some(signature);
                let before = self.before.parsed()?;
                if time < before.now || u64::from(time) >= u64::from(before.now) + 9 {
                    return Err(Error::Storage);
                }
            }
            let acks = self
                .ack
                .iter()
                .filter(|a| a.command == w.command)
                .collect::<Vec<_>>();
            if acks.len() > 1 || false && !acks.is_empty() {
                return Err(Error::Storage);
            }
            if let Some(ack) = acks.first() {
                ack.packet()?;
                if ack.sequence <= w.floor {
                    return Err(Error::Storage);
                }
                floor = ack.sequence;
                if index + 1 < self.wire.len()
                    && domain::n(&ack.data, "code").map_err(|_| Error::Storage)? != 1
                {
                    return Err(Error::Storage);
                }
            } else if index + 1 < self.wire.len() {
                return Err(Error::Storage);
            }
        }
        if self
            .ack
            .iter()
            .any(|ack| !self.wire.iter().any(|w| w.command == ack.command))
        {
            return Err(Error::Storage);
        }
        if let Some(known) = &self.known {
            if known.after.last().map(|p| p.sequence) != known.history.last().map(|p| p.sequence)
                || known
                    .after
                    .iter()
                    .any(|p| known.history.iter().filter(|h| *h == p).count() != 1)
            {
                return Err(Error::Storage);
            }
            let before = self.before.parsed()?;
            let history = known
                .history
                .iter()
                .map(Fact::packet)
                .collect::<Result<Vec<_>, _>>()?;
            let after_packets = known
                .after
                .iter()
                .map(Fact::packet)
                .collect::<Result<Vec<_>, _>>()?;
            let after = domain::snapshot(
                codec,
                &self.before.role(),
                task,
                &after_packets,
                &known.reads,
            )
            .map_err(|_| Error::Storage)?;
            let ack = self.ack.last().map(Fact::packet).transpose()?;
            let resume = if let domain::Plan::Resume {
                resume_sequence, ..
            } = &self.before.plan
            {
                self.before
                    .native
                    .iter()
                    .find(|f| f.sequence == *resume_sequence)
                    .map(Fact::packet)
                    .transpose()?
            } else {
                None
            };
            let facts =
                if self.state == "rejected" {
                    if !known.battle_reads.is_empty() || !known.controls.is_empty() {
                        return Err(Error::Storage);
                    }
                    domain::battle::rejected(
                        codec,
                        &before,
                        &after,
                        &self.before.plan,
                        ack.as_ref().ok_or(Error::Storage)?,
                        &history,
                        &known.reads,
                    )
                    .map_err(|_| Error::Storage)?
                } else {
                    if self.wire.len() != commands.len()
                        || self.wire.iter().filter(|w| w.command != 20028).any(|w| {
                            self.ack.iter().filter(|a| a.command == w.command).count() != 1
                        })
                    {
                        return Err(Error::Storage);
                    }
                    domain::battle::verify_transcript(
                        codec,
                        &self.before.role(),
                        task,
                        &self.before.plan,
                        resume.as_ref(),
                        ack.as_ref(),
                        &history,
                        &known.battle_reads,
                        &known.controls,
                    )
                    .map_err(|_| Error::Storage)?;
                    domain::battle::settled(
                        codec,
                        &before,
                        &after,
                        &self.before.plan,
                        ack.as_ref(),
                        &history,
                        &known.reads,
                    )
                    .map_err(|_| Error::Storage)?
                };
            if facts != known.facts {
                return Err(Error::Storage);
            }
        }
        Ok(())
    }
}
fn encode(r: &Record) -> Result<String, Error> {
    let raw = serde_json::to_string(r).map_err(|_| Error::Storage)?;
    if raw.len() > 64 * 1024 * 1024 {
        return Err(Error::Storage);
    }
    Ok(raw)
}
fn schema(db: &Connection) -> Result<bool, Error> {
    schema_at(db, "main")
}
fn schema_at(db: &Connection, namespace: &str) -> Result<bool, Error> {
    if !matches!(namespace, "main" | "guildsecret_economic") {
        return Err(Error::Storage);
    }
    let names: Vec<(String, String)> = db
        .prepare(&format!(
            "SELECT type,name FROM {namespace}.sqlite_master WHERE name=? COLLATE NOCASE"
        ))
        .map_err(|_| Error::Storage)?
        .query_map([TABLE], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|_| Error::Storage)?
        .collect::<Result<_, _>>()
        .map_err(|_| Error::Storage)?;
    if names.is_empty() {
        return Ok(false);
    }
    if names != [("table".into(), TABLE.into())] {
        return Err(Error::Storage);
    }
    let mut query = db
        .prepare(&format!(
            "PRAGMA {namespace}.table_info(gemrealm_attempts_v1)"
        ))
        .map_err(|_| Error::Storage)?;
    let fields = query
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, u32>(5)?,
            ))
        })
        .map_err(|_| Error::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    if fields
        != [
            ("id".into(), "TEXT".into(), false, None, 1),
            ("identity".into(), "TEXT".into(), true, None, 0),
            ("role_key".into(), "TEXT".into(), true, None, 0),
            ("record_json".into(), "TEXT".into(), true, None, 0),
        ]
    {
        return Err(Error::Storage);
    }
    let triggers:u32=db.query_row(&format!("SELECT COUNT(*) FROM {namespace}.sqlite_master WHERE type='trigger' AND tbl_name=?"),[TABLE],|r|r.get(0)).map_err(|_|Error::Storage)?;
    if triggers != 0 {
        return Err(Error::Storage);
    }
    let indices = db
        .prepare(&format!(
            "PRAGMA {namespace}.index_list(gemrealm_attempts_v1)"
        ))
        .map_err(|_| Error::Storage)?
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
    if indices
        != [(
            "sqlite_autoindex_gemrealm_attempts_v1_1".into(),
            true,
            "pk".into(),
            false,
        )]
    {
        return Err(Error::Storage);
    }
    let hidden = db
        .prepare(&format!(
            "PRAGMA {namespace}.table_xinfo(gemrealm_attempts_v1)"
        ))
        .map_err(|_| Error::Storage)?
        .query_map([], |r| r.get::<_, u32>(6))
        .map_err(|_| Error::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    if hidden != [0, 0, 0, 0] {
        return Err(Error::Storage);
    }
    let declaration: String = db
        .query_row(
            &format!("SELECT sql FROM {namespace}.sqlite_master WHERE name=?"),
            [TABLE],
            |r| r.get(0),
        )
        .map_err(|_| Error::Storage)?;
    let compact = |s: &str| {
        s.chars()
            .filter(|c| !c.is_ascii_whitespace())
            .flat_map(char::to_lowercase)
            .collect::<String>()
            .trim_end_matches(';')
            .to_owned()
    };
    if compact(&declaration) != compact(SQL) {
        return Err(Error::Storage);
    }
    Ok(true)
}
fn rows(db: &Connection) -> Result<Vec<Record>, Error> {
    rows_at(db, "main")
}
fn rows_at(db: &Connection, namespace: &str) -> Result<Vec<Record>, Error> {
    if !schema_at(db, namespace)? {
        return Ok(vec![]);
    }
    let mut query=db.prepare(&format!("SELECT id,identity,role_key,record_json FROM {namespace}.gemrealm_attempts_v1 ORDER BY rowid")).map_err(|_|Error::Storage)?;
    let mut cursor = query.query([]).map_err(|_| Error::Storage)?;
    let mut result = vec![];
    let mut pending = BTreeSet::new();
    while let Some(row) = cursor.next().map_err(|_| Error::Storage)? {
        let raw: String = row.get(3).map_err(|_| Error::Storage)?;
        if raw.len() > 64 * 1024 * 1024 || result.len() >= 100000 {
            return Err(Error::Storage);
        }
        let record: Record = serde_json::from_str(&raw).map_err(|_| Error::Storage)?;
        crate::migration_lineage::with_record_at(db,namespace,&raw,||record.validate(),|_|Error::Storage)?;
        record.paid(db, namespace)?;
        let role = crate::legacy_giftcode::role_digest(record.before.rid, &record.before.server)
            .map_err(|_| Error::Storage)?;
        if raw != encode(&record)?
            || row.get::<_, String>(0).map_err(|_| Error::Storage)? != record.before.id
            || row.get::<_, String>(1).map_err(|_| Error::Storage)? != record.before.identity
            || row.get::<_, String>(2).map_err(|_| Error::Storage)? != role
            || record.pending() && !pending.insert(role)
        {
            return Err(Error::Storage);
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
        let role = crate::legacy_giftcode::role_digest(row.before.rid, &row.before.server)
            .map_err(|_| Error::Storage)?;
        if row.pending() && owner.includes(&row.before.identity, &role) {
            return Err(Error::Pending);
        }
    }
    Ok(())
}
#[cfg(all(test, windows))]
thread_local! {static ATTACHED_CHECKS:std::cell::RefCell<Vec<(String,bool)>>=const{std::cell::RefCell::new(Vec::new())};}
#[cfg(all(test, windows))]
pub(crate) fn take_attached_checks() -> Vec<(String, bool)> {
    ATTACHED_CHECKS.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}
pub(crate) fn check_role_pending_attached(
    db: &Connection,
    owner: &super::role_owner::RoleOwner,
) -> Result<(), Error> {
    if db.is_autocommit() {
        return Err(Error::Proof);
    }
    let mut pending = false;
    for row in rows_at(db, "guildsecret_economic")? {
        let role = crate::legacy_giftcode::role_digest(row.before.rid, &row.before.server)
            .map_err(|_| Error::Storage)?;
        if row.pending() && owner.includes(&row.before.identity, &role) {
            pending = true;
        }
    }
    #[cfg(all(test, windows))]
    ATTACHED_CHECKS.with(|slot| {
        slot.borrow_mut()
            .push((owner.identity().to_owned(), pending))
    });
    if pending {
        Err(Error::Pending)
    } else {
        Ok(())
    }
}
pub(crate) fn check_identity_pending(db: &Connection, identity: &str) -> Result<(), Error> {
    if rows(db)?
        .iter()
        .any(|r| r.pending() && r.before.identity == identity)
    {
        return Err(Error::Pending);
    }
    Ok(())
}
pub(crate) fn check_replacement_clear(db: &Connection) -> Result<(), Error> {
    if rows(db)?.iter().any(Record::pending) {
        return Err(Error::Pending);
    }
    Ok(())
}

/// Production always requires its real RoleOwner. Only the original cfg(test)
/// Journal::new compatibility entry may strictly replay one saved identity.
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
#[cfg(all(test, windows))]
pub(crate) fn legacy_equipment_fixture(db: &Connection, journal: &Journal) -> Result<(), Error> {
    super::equipment_daily_selected_foreign_in(db, journal)
}
pub(crate) struct Permit {
    journal: Journal,
    owner: Owner,
    record: Record,
}
impl Journal {
    pub(crate) fn recover_gemrealm(&self, owner: &Owner) -> Result<Option<Permit>, Error> {
        owner.original().map_err(|_| Error::Proof)?;
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(None);
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        let expected = Before::capture(owner)?;
        let actual = rows(&db)?.into_iter().find(|r| r.before.id == expected.id);
        if actual.as_ref().is_some_and(|r| r.before != expected) {
            return Err(Error::Changed);
        }
        drop(db);
        self.checked_paths()?;
        owner.original().map_err(|_| Error::Proof)?;
        Ok(actual.map(|record| Permit {
            journal: self.clone(),
            owner: owner.clone(),
            record,
        }))
    }
    pub(crate) fn gemrealm_pending(&self) -> Result<bool, Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(false);
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        let result = check_journal_pending(&db, self);
        self.checked_paths()?;
        result.map(|()| false).or_else(|e| {
            if e == Error::Pending {
                Ok(true)
            } else {
                Err(e)
            }
        })
    }
    pub(crate) fn reserve_gemrealm(&self, owner: &Owner) -> Result<Permit, Error> {
        owner.current().map_err(|_| Error::Proof)?;
        let before = Before::capture(owner)?;
        if self.identity != before.identity || self.path != owner.path() {
            return Err(Error::Proof);
        }
        self.check_bound_role(before.rid, &before.server)?;
        let record = Record {
            before,
            state: "reserved".into(),
            wire: vec![],
            ack: vec![],
            known: None,
        };
        self.recruit_database(
            TransactionBehavior::Immediate,
            || owner.current().map_err(|_| Error::Proof),
            |db| {
                super::recruit::foreign_gemrealm(db, self, None)?;
                check_role_pending(db, self.role_owner.as_ref().ok_or(Error::Proof)?)?;
                if record.before.plan.cost() > 0 {
                    let gate = crate::spending::Gate::new(
                        &self.path,
                        owner.admission().account(),
                        owner.admission().channel(),
                        owner.admission().role().rid,
                        &owner.admission().role().server_id,
                        record.before.policy.as_ref().ok_or(Error::Proof)?.clone(),
                    )
                    .map_err(|_| Error::Proof)?;
                    gate.with_full_approval(owner.admission().full_approval()).reserve_gemrealm_in(db, owner).map_err(|e| {
                        if e == crate::spending::Error::Pending {
                            Error::Pending
                        } else {
                            Error::Proof
                        }
                    })?;
                }
                if !schema(db)? {
                    db.execute_batch(SQL).map_err(|_| Error::Storage)?;
                }
                let role =
                    crate::legacy_giftcode::role_digest(record.before.rid, &record.before.server)
                        .map_err(|_| Error::Proof)?;
                db.execute(
                    "INSERT INTO gemrealm_attempts_v1 VALUES(?,?,?,?)",
                    params![record.before.id, self.identity, role, encode(&record)?],
                )
                .map_err(|_| Error::Storage)?;
                rows(db)?;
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
    pub(crate) fn battle_socket(&self) -> Result<Socket, Error> {
        self.owner.current().map_err(|_| Error::Proof)?;
        if !matches!(self.record.state.as_str(), "ack" | "wire_entered") {
            return Err(Error::Proof);
        }
        let reward = self.owner.reward_lease().map_err(|_| Error::Pending)?;
        let db = Connection::open_with_flags(&self.journal.path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        db.execute_batch("BEGIN IMMEDIATE")
            .map_err(|_| Error::Storage)?;
        let socket = Socket {
            db,
            _reward: reward,
        };
        self.owner.current().map_err(|_| Error::Proof)?;
        self.journal.checked_paths()?;
        super::recruit::foreign_gemrealm(&socket.db, &self.journal, Some(&self.owner))?;
        let expected = Before::capture(&self.owner)?;
        let all = rows(&socket.db)?;
        let own = all
            .iter()
            .find(|r| r.before.id == expected.id)
            .ok_or(Error::Changed)?;
        if own.before != expected || own != &self.record {
            return Err(Error::Changed);
        }
        let scope = self.journal.role_owner.as_ref().ok_or(Error::Proof)?;
        for r in all {
            let key = crate::legacy_giftcode::role_digest(r.before.rid, &r.before.server)
                .map_err(|_| Error::Storage)?;
            if r.before.id != expected.id && r.pending() && scope.includes(&r.before.identity, &key)
            {
                return Err(Error::Pending);
            }
        }
        self.owner.current().map_err(|_| Error::Proof)?;
        Ok(socket)
    }
    pub(crate) fn confirmed_original(&self) -> Result<Option<Value>, Error> {
        self.owner.original().map_err(|_| Error::Proof)?;
        let fresh = self
            .journal
            .recover_gemrealm(&self.owner)?
            .ok_or(Error::Changed)?;
        if fresh.record.state == "complete" {
            Ok(Some(
                fresh
                    .record
                    .known
                    .as_ref()
                    .ok_or(Error::Storage)?
                    .facts
                    .clone(),
            ))
        } else {
            Ok(None)
        }
    }
    fn change(
        &mut self,
        current: bool,
        apply: impl FnOnce(&mut Record) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let old = encode(&self.record)?;
        let mut next = self.record.clone();
        apply(&mut next)?;
        next.validate()?;
        let owner = self.owner.clone();
        self.journal.recruit_database(TransactionBehavior::Immediate,||if current{owner.current()}else{owner.original()}.map_err(|_|Error::Proof),|db|{
            rows(db)?;let actual:Option<String>=db.query_row("SELECT record_json FROM gemrealm_attempts_v1 WHERE id=? AND identity=?",params![owner.id().simple().to_string(),self.journal.identity],|r|r.get(0)).optional().map_err(|_|Error::Storage)?;if actual.as_deref()!=Some(old.as_str()){return Err(Error::Changed);}
            super::recruit::foreign_gemrealm(db,&self.journal,Some(&owner))?;if next.before.plan.cost()>0&&matches!(next.state.as_str(),"complete"|"rejected"|"not_sent"){let(spent,income,state)=if next.state=="not_sent"{(None,0,"cancelled")}else{(Some(if next.state=="complete"{next.before.plan.cost()}else{0}),next.known.as_ref().ok_or(Error::Proof)?.facts["delivery"]["diamondIncome"].as_u64().ok_or(Error::Proof)?,"confirmed")};let changed=db.execute("UPDATE entries SET spent=?,income=?,state=?,updated=? WHERE id=? AND identity=? AND day=? AND category='other' AND reserved=? AND spent IS NULL AND income=0 AND state='pending'",params![spent,income,state,chrono::Utc::now().timestamp(),next.before.id,&self.journal.identity,next.before.day,next.before.plan.cost()]).map_err(|_|Error::Storage)?;if changed!=1{return Err(Error::Changed);}}let changed=db.execute("UPDATE gemrealm_attempts_v1 SET record_json=? WHERE id=? AND identity=? AND record_json=?",params![encode(&next)?,next.before.id,self.journal.identity,old]).map_err(|_|Error::Storage)?;if changed!=1{return Err(Error::Changed);}rows(db)?;Ok(())})?;
        self.record = next;
        Ok(())
    }
    pub(crate) fn wire(
        &mut self,
        command: u16,
        floor: u64,
        body: &[u8],
        wire: &[u8],
    ) -> Result<(), Error> {
        self.change(true, |r| {
            if !matches!(r.state.as_str(), "reserved" | "wire_entered" | "ack") {
                return Err(Error::Changed);
            }
            r.state = "wire_entered".into();
            r.wire.push(Wire {
                command,
                floor,
                body: body.to_vec(),
                wire: wire.to_vec(),
            });
            Ok(())
        })
    }
    pub(crate) fn ack(&mut self, p: &Packet) -> Result<(), Error> {
        self.change(false, |r| {
            if r.state != "wire_entered"
                || r.wire.last().is_none_or(|w| w.command != p.command)
                || matches!(r.before.plan, domain::Plan::Resume { .. })
            {
                return Err(Error::Changed);
            }
            r.ack.push(Fact::capture(p)?);
            r.state = "ack".into();
            Ok(())
        })
    }
    pub(crate) fn complete(
        &mut self,
        history: &[Packet],
        after: &[Packet],
        reads: &[domain::Read],
        battle_reads: &[domain::Read],
        controls: &[domain::Control],
        facts: Value,
    ) -> Result<(), Error> {
        self.change(true, |r| {
            if r.state
                != if matches!(r.before.plan, domain::Plan::Resume { .. }) {
                    "wire_entered"
                } else {
                    "ack"
                }
            {
                return Err(Error::Changed);
            }
            r.known = Some(Known {
                history: history
                    .iter()
                    .map(Fact::capture)
                    .collect::<Result<_, _>>()?,
                after: after.iter().map(Fact::capture).collect::<Result<_, _>>()?,
                reads: reads.to_vec(),
                battle_reads: battle_reads.to_vec(),
                controls: controls.to_vec(),
                facts,
            });
            r.state = "complete".into();
            Ok(())
        })
    }
    pub(crate) fn reject(
        &mut self,
        history: &[Packet],
        after: &[Packet],
        reads: &[domain::Read],
        facts: Value,
    ) -> Result<(), Error> {
        self.change(true, |r| {
            if r.state != "ack" {
                return Err(Error::Changed);
            }
            r.known = Some(Known {
                history: history
                    .iter()
                    .map(Fact::capture)
                    .collect::<Result<_, _>>()?,
                after: after.iter().map(Fact::capture).collect::<Result<_, _>>()?,
                reads: reads.to_vec(),
                battle_reads: vec![],
                controls: vec![],
                facts,
            });
            r.state = "rejected".into();
            Ok(())
        })
    }
    pub(crate) fn not_sent(&mut self) -> Result<(), Error> {
        self.owner.never_entered().map_err(|_| Error::Proof)?;
        self.change(false, |r| {
            if !matches!(r.state.as_str(), "reserved" | "wire_entered") {
                return Err(Error::Changed);
            }
            r.state = "not_sent".into();
            r.wire.clear();
            r.ack.clear();
            Ok(())
        })
    }
    pub(crate) fn socket(&self, command: u16, floor: u64, body: &[u8]) -> Result<Socket, Error> {
        self.owner.current().map_err(|_| Error::Proof)?;
        let reward = self.owner.reward_lease().map_err(|_| Error::Pending)?;
        let db = Connection::open_with_flags(&self.journal.path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        db.execute_batch("BEGIN IMMEDIATE")
            .map_err(|_| Error::Storage)?;
        let socket = Socket {
            db,
            _reward: reward,
        };
        #[cfg(all(test, windows))]
        crate::transport::gemrealm_native::point("socket-after-lock", &self.owner);
        self.owner.current().map_err(|_| Error::Proof)?;
        self.journal.checked_paths()?;
        super::recruit::foreign_gemrealm(&socket.db, &self.journal, Some(&self.owner))?;
        let expected = Before::capture(&self.owner)?;
        let all = rows(&socket.db)?;
        let own = all
            .iter()
            .find(|r| r.before.id == expected.id)
            .ok_or(Error::Changed)?;
        if own.before != expected
            || own != &self.record
            || own.state != "wire_entered"
            || own
                .wire
                .last()
                .is_none_or(|w| w.command != command || w.floor != floor || w.body != body)
        {
            return Err(Error::Changed);
        }
        let role = self.journal.role_owner.as_ref().ok_or(Error::Proof)?;
        for other in &all {
            let key = crate::legacy_giftcode::role_digest(other.before.rid, &other.before.server)
                .map_err(|_| Error::Storage)?;
            if other.before.id != expected.id
                && other.pending()
                && role.includes(&other.before.identity, &key)
            {
                return Err(Error::Pending);
            }
        }
        self.owner.current().map_err(|_| Error::Proof)?;
        Ok(socket)
    }
}
pub(crate) struct Socket {
    db: Connection,
    _reward: crate::receipts::helper_boundary::FreeLease,
}
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = self.db.execute_batch("ROLLBACK");
    }
}

/// Only this retained live owner can exclude its exact original pending attempt.
/// A stored identity/day/body or a matching reconstructed DTO is insufficient.
pub(crate) fn check_owned_pending(
    db: &Connection,
    journal: &Journal,
    owner: &Owner,
) -> Result<(), Error> {
    owner.original().map_err(|_| Error::Proof)?;
    journal.checked_paths()?;
    let expected = Before::capture(owner)?;
    let role = journal.role_owner.as_ref().ok_or(Error::Proof)?;
    if journal.path != owner.path()
        || journal.identity != expected.identity
        || !role.matches_role(expected.rid, &expected.server)
    {
        return Err(Error::Proof);
    }
    let mut found = false;
    for record in rows(db)? {
        if record.before.id == expected.id {
            if found || record.before != expected || !record.pending() {
                return Err(Error::Changed);
            }
            found = true;
        } else {
            let key = crate::legacy_giftcode::role_digest(record.before.rid, &record.before.server)
                .map_err(|_| Error::Storage)?;
            if record.pending() && role.includes(&record.before.identity, &key) {
                return Err(Error::Pending);
            }
        }
    }
    if !found {
        return Err(Error::Changed);
    }
    owner.original().map_err(|_| Error::Proof)?;
    journal.checked_paths()
}

impl Journal {
    pub(crate) fn gemrealm_losses(&self, day: i64) -> Result<BTreeSet<(u32, u32, u32)>, Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(BTreeSet::new());
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        let owner = self.role_owner.as_ref().ok_or(Error::Proof)?;
        let mut out = BTreeSet::new();
        for r in rows(&db)? {
            let role = crate::legacy_giftcode::role_digest(r.before.rid, &r.before.server)
                .map_err(|_| Error::Storage)?;
            if r.before.day == day
                && owner.includes(&r.before.identity, &role)
                && r.state == "complete"
                && r.before.plan.battle()
                && r.known.as_ref().is_some_and(|k| k.facts["result"] != 1)
            {
                let t = match &r.before.plan {
                    domain::Plan::Challenge { target, .. }
                    | domain::Plan::Resume { target, .. } => target,
                    _ => return Err(Error::Storage),
                };
                out.insert((
                    domain::n(t, "rid").map_err(|_| Error::Storage)?,
                    domain::n(t, "page_id").map_err(|_| Error::Storage)?,
                    domain::n(t, "hole_id").map_err(|_| Error::Storage)?,
                ));
            }
        }
        self.checked_paths()?;
        Ok(out)
    }
}

pub(super) fn validate_transfer(db:&Connection)->Result<(),Error>{rows(db).map(|_|())}
