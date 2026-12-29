//! Free sweep journal, with no synthetic diamond entry or income.
use super::*;
use crate::{
    run_scope::NativeTime,
    tower::native::sweep::{
        ObservedSweep, StoredSweep, StoredSweepTerminal, SweepGuard, TowerPublication, TowerSweep,
    },
    transport::TowerSweepReceipt,
};
use std::collections::BTreeSet;

const SWEEPS: &str = "tower_sweeps";

pub(super) fn schema(db: &Connection) -> Result<(), Error> {
    let kind: Option<String> = db
        .query_row(
            "SELECT type FROM sqlite_master WHERE name='tower_sweeps'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|_| Error::Storage)?;
    let Some(kind) = kind else {
        return Ok(());
    };
    if kind != "table" || !Journal::exists(db, "economic_actions")? {
        return Err(Error::Storage);
    }
    let mut statement = db
        .prepare("PRAGMA table_info(tower_sweeps)")
        .map_err(|_| Error::Storage)?;
    let fields = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, u32>(5)?,
            ))
        })
        .map_err(|_| Error::Storage)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Storage)?;
    let names = [
        "id",
        "identity",
        "day",
        "quote_json",
        "state",
        "terminal_json",
        "created",
        "updated",
    ];
    if fields.len() != names.len()
        || fields.iter().enumerate().any(|(index, row)| {
            let integer = ["day", "created", "updated"].contains(&row.0.as_str());
            let nullable = index == 0 || row.0 == "terminal_json";
            row.0 != names[index]
                || row.1 != if integer { "INTEGER" } else { "TEXT" }
                || row.2 == nullable
                || row.3 != u32::from(index == 0)
        })
    {
        return Err(Error::Storage);
    }
    Ok(())
}

fn create(db: &Connection) -> Result<(), Error> {
    schema(db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS tower_sweeps (
        id TEXT PRIMARY KEY,identity TEXT NOT NULL,day INTEGER NOT NULL,
        quote_json TEXT NOT NULL,state TEXT NOT NULL,terminal_json TEXT,
        created INTEGER NOT NULL,updated INTEGER NOT NULL);",
    )
    .map_err(|_| Error::Storage)?;
    schema(db)
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum SweepTerminal {
    Rechecked { proof: ObservedSweep },
    Observed { proof: StoredSweepTerminal },
    NotSent { reason: SweepUnsent },
}
#[derive(Serialize, Deserialize)]
enum SweepUnsent {
    Unhanded,
    ActorBeforeWire,
}

struct SweepRow {
    id: String,
    quote: StoredSweep,
    quote_json: String,
    state: String,
}
impl SweepRow {
    fn pending(&self) -> bool {
        ["reserved", "attempted"].contains(&self.state.as_str())
    }
}

fn rows(db: &Connection, identity: &str) -> Result<Vec<SweepRow>, Error> {
    rows_for_owner295(db, identity, None)
}

fn rows_for_owner295(
    db: &Connection,
    identity: &str,
    owner: Option<&role_owner::RoleOwner>,
) -> Result<Vec<SweepRow>, Error> {
    schema(db)?;
    if !Journal::exists(db, SWEEPS)? {
        return Ok(vec![]);
    }
    let mut statement = db
        .prepare(
            if owner.is_some() {
                "SELECT id,day,quote_json,state,terminal_json,created,updated,identity
                 FROM tower_sweeps WHERE ? IS NOT NULL ORDER BY rowid"
            } else {
                "SELECT id,day,quote_json,state,terminal_json,created,updated,identity
                 FROM tower_sweeps WHERE identity=? ORDER BY rowid"
            },
        )
        .map_err(|_| Error::Storage)?;
    let mut query = statement.query([identity]).map_err(|_| Error::Storage)?;
    let mut output = Vec::new();
    let mut identifiers = BTreeSet::new();
    let mut confirmed = BTreeSet::new();
    let mut scanned300 = 0usize;
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
        scanned300 += 1;
        if scanned300 > 100_000 {
            return Err(Error::Storage);
        }
        let id: String = row.get(0).map_err(|_| Error::Storage)?;
        let day: i64 = row.get(1).map_err(|_| Error::Storage)?;
        let raw: String = row.get(2).map_err(|_| Error::Storage)?;
        if raw.len() > LIMIT {
            return Err(Error::Storage);
        }
        let quote: StoredSweep = serde_json::from_str(&raw).map_err(|_| Error::Storage)?;
        let stored_identity: String = row.get(7).map_err(|_| Error::Storage)?;
        if owner.is_some() && !digest_valid(&stored_identity) {
            return Err(Error::Storage);
        }
        quote.validate().map_err(|_| Error::Storage)?;
        let state: String = row.get(3).map_err(|_| Error::Storage)?;
        let terminal: Option<String> = row.get(4).map_err(|_| Error::Storage)?;
        let created: i64 = row.get(5).map_err(|_| Error::Storage)?;
        let updated: i64 = row.get(6).map_err(|_| Error::Storage)?;
        if id.len() != 32
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            || !identifiers.insert(id.clone())
            || day != quote.day()
            || serde_json::to_string(&quote).map_err(|_| Error::Storage)? != raw
            || created <= 0
            || updated < created
            || !["reserved", "attempted", "confirmed", "rejected", "not_sent"]
                .contains(&state.as_str())
        {
            return Err(Error::Storage);
        }
        if ["reserved", "attempted"].contains(&state.as_str()) {
            if terminal.is_some() {
                return Err(Error::Storage);
            }
        } else {
            let terminal = terminal.ok_or(Error::Storage)?;
            if terminal.len() > LIMIT {
                return Err(Error::Storage);
            }
            let terminal: SweepTerminal =
                serde_json::from_str(&terminal).map_err(|_| Error::Storage)?;
            match terminal {
                SweepTerminal::Observed { proof } => {
                    let positive = proof.validate(&quote).map_err(|_| Error::Storage)?;
                    if state != if positive { "confirmed" } else { "rejected" } {
                        return Err(Error::Storage);
                    }
                }
                SweepTerminal::Rechecked { proof } if state == "confirmed" => proof.validate(&quote)?,
                SweepTerminal::NotSent { .. } if state == "not_sent" => {}
                _ => return Err(Error::Storage),
            }
        }
        if state == "confirmed"
            && !confirmed.insert((stored_identity.clone(), day, quote.daily_before()))
        {
            return Err(Error::Storage);
        }
        let role = quote.role();
        if owner.is_some_and(|owner| {
            stored_identity != identity && !owner.matches_role(role.rid, &role.server_id)
        }) {
            continue;
        }
        output.push(SweepRow {
            id,
            quote,
            quote_json: raw,
            state,
        });
    }
    Ok(output)
}

pub(super) fn blocks_recruit(db:&Connection,identity:&str,free_day:Option<i64>)->Result<bool,Error>{
    Ok(rows(db,identity)?.iter().any(|r| r.pending() && !(r.state=="attempted" && free_day.is_some_and(|day| r.quote.day()<day))))
}

pub(super) fn validate_storage(db: &Connection, identity: &str) -> Result<bool, Error> {
    Ok(rows(db, identity)?.iter().any(SweepRow::pending))
}

pub(super) fn check_native_role_reservation295(
    db: &Connection,
    owner: &role_owner::RoleOwner,
) -> Result<(), Error> {
    if !crate::spending::is_full_approval_active() && rows_for_owner295(db, owner.identity(), Some(owner))?
        .iter()
        .any(SweepRow::pending)
    {
        return Err(Error::Pending);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingTowerOwner {
    id: String,
    quote_json: String,
    debit: Option<String>,
}
impl PendingTowerOwner {
    pub(super) fn buy(id: &str, debit: &str, quote_json: &str) -> Self {
        Self {
            id: id.into(),
            quote_json: quote_json.into(),
            debit: Some(debit.into()),
        }
    }
    fn sweep(id: &str, quote_json: &str) -> Self {
        Self {
            id: id.into(),
            quote_json: quote_json.into(),
            debit: None,
        }
    }
}

fn diamond_fence(db: &Connection, identity: &str, allowed: Option<&str>) -> Result<(), Error> {
    if !Journal::exists(db, "entries")? {
        return if allowed.is_none() {
            Ok(())
        } else {
            Err(Error::Storage)
        };
    }
    let mut statement = db
        .prepare(
            "SELECT id,day,category,reserved,spent,income,state,created,updated
         FROM entries WHERE identity=? ORDER BY rowid",
        )
        .map_err(|_| Error::Storage)?;
    let mut query = statement.query([identity]).map_err(|_| Error::Storage)?;
    let mut count = 0usize;
    let mut found = false;
    while let Some(row) = query.next().map_err(|_| Error::Storage)? {
        count += 1;
        if count > 100_000 {
            return Err(Error::Storage);
        }
        let id: String = row.get(0).map_err(|_| Error::Storage)?;
        let day: i64 = row.get(1).map_err(|_| Error::Storage)?;
        let category: String = row.get(2).map_err(|_| Error::Storage)?;
        let reserved: i64 = row.get(3).map_err(|_| Error::Storage)?;
        let spent: Option<i64> = row.get(4).map_err(|_| Error::Storage)?;
        let income: i64 = row.get(5).map_err(|_| Error::Storage)?;
        let state: String = row.get(6).map_err(|_| Error::Storage)?;
        let created: i64 = row.get(7).map_err(|_| Error::Storage)?;
        let updated: i64 = row.get(8).map_err(|_| Error::Storage)?;
        if id.is_empty()
            || day <= 0
            || reserved < 0
            || income < 0
            || spent.is_some_and(|value| value < 0)
            || !crate::spending::CATEGORIES.contains(&category.as_str())
            || !["pending", "confirmed", "accounted", "cancelled"].contains(&state.as_str())
            || ["confirmed", "accounted"].contains(&state.as_str()) && spent.is_none()
            || state == "pending" && spent.is_some()
            || created <= 0
            || updated < created
        {
            return Err(Error::Storage);
        }
        if allowed == Some(id.as_str()) {
            if found || state != "pending" {
                return Err(Error::Changed);
            }
            found = true;
        } else if !crate::spending::is_full_approval_active() && (state == "pending"
            || state == "accounted" && (reserved > 50 || category == "tower"))
        {
            return Err(Error::Pending);
        }
    }
    if allowed.is_some() && !found {
        return Err(Error::Changed);
    }
    Ok(())
}

fn check_owner_rows(
    journal: &Journal,
    db: &Connection,
    owner: Option<&PendingTowerOwner>,
) -> Result<(), Error> {
    if !crate::spending::is_full_approval_active() { crate::economic::stonedun::check_journal_reservation(db, journal)?;
    crate::economic::battlepass::check_foreign_reservation(db, &journal.identity)?;
    if crate::economic::equipment_daily_selected::validate_storage(db, &journal.identity)?
        || crate::economic::quickbattle::validate_storage(db, &journal.identity)?
    {
        return Err(Error::Pending);
    }
    if journal.records(db)?.iter().any(|row| row.state.pending()) {
        return Err(Error::Pending);
    }
    } let mut found = owner.is_none();
    for row in super::rows(db, &journal.identity)? { if crate::spending::is_full_approval_active() && !owner.is_some_and(|o| o.id == row.id && o.quote_json == row.quote_json && o.debit.as_deref() == Some(row.debit.as_str())) { continue; }
        if !["reserved", "attempted"].contains(&row.state.as_str()) {
            continue;
        }
        if !owner.is_some_and(|owner| {
            owner.id == row.id
                && owner.quote_json == row.quote_json
                && owner.debit.as_deref() == Some(row.debit.as_str())
        }) {
            return Err(Error::Pending);
        }
        if found {
            return Err(Error::Storage);
        }
        found = true;
    }
    for row in rows(db, &journal.identity)? {
        if !row.pending() || (crate::spending::is_full_approval_active() && !owner.is_some_and(|o| o.id == row.id && o.quote_json == row.quote_json && o.debit.is_none())) {
            continue;
        }
        if !owner.is_some_and(|owner| {
            owner.id == row.id && owner.quote_json == row.quote_json && owner.debit.is_none()
        }) {
            return Err(Error::Pending);
        }
        if found {
            return Err(Error::Storage);
        }
        found = true;
    }
    if !found {
        return Err(Error::Changed);
    }
    Ok(())
}
pub(super) fn check_owner_in(
    journal: &Journal,
    db: &Connection,
    owner: Option<&PendingTowerOwner>,
) -> Result<(), Error> {
    check_owner_rows(journal, db, owner)?;
    diamond_fence(
        db,
        &journal.identity,
        owner.and_then(|owner| owner.debit.as_deref()),
    )
}

impl Journal {
    pub(crate) fn check_tower_owner(&self, owner: Option<&PendingTowerOwner>) -> Result<(), Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return if owner.is_none() {
                Ok(())
            } else {
                Err(Error::Changed)
            };
        }
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        Self::schema(&db)?;
        check_owner_rows(self, &db, owner)?;
        if owner.is_some() {
            diamond_fence(
                &db,
                &self.identity,
                owner.and_then(|owner| owner.debit.as_deref()),
            )?;
        }
        Ok(())
    }

    pub(crate) fn check_tower_release(&self) -> Result<(), Error> {
        self.check_tower_owner(None)?;
        if !self.path.try_exists().map_err(|_| Error::Storage)? {
            return Ok(());
        }
        self.checked_paths()?;
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5))
            .map_err(|_| Error::Storage)?;
        Journal::schema(&db)?;
        check_owner_in(self, &db, None)
    }

    pub(crate) fn reserve_tower_sweep(
        &self,
        original: TowerSweep,
    ) -> Result<TowerSweepPermit, Error> {
        #[cfg(all(test, windows))]
        crate::transport::recruit_native_read::action::reverse127_writer(
            "tower-sweep", &self.path, &self.identity,
        );
        original.recheck()?;
        if self.path != original.admission().journal().path
            || self.identity != original.admission().identity()
        {
            return Err(Error::Changed);
        }
        self.check_bound_role(
            original.admission().role().rid, &original.admission().role().server_id,
        )?;
        original.stored().validate()?;
        let quote_json = serde_json::to_string(original.stored()).map_err(|_| Error::Invalid)?;
        if quote_json.len() > LIMIT {
            return Err(Error::Invalid);
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let owner = PendingTowerOwner::sweep(&id, &quote_json);
        self.database(|db| {
            check_owner_in(self, db, None)?;
            create(db)?;
            if rows(db, &self.identity)?.iter().any(|row| {
                row.state == "confirmed"
                    && row.quote.day() == original.stored().day()
                    && row.quote.daily_before() == original.stored().daily_before()
            }) {
                return Err(Error::Confirmed);
            }
            let now = chrono::Utc::now().timestamp();
            db.execute(
                "INSERT INTO tower_sweeps VALUES (?,?,?,?,'reserved',NULL,?,?)",
                params![
                    id,
                    self.identity,
                    original.stored().day(),
                    quote_json,
                    now,
                    now
                ],
            )
            .map_err(|_| Error::Storage)?;
            rows(db, &self.identity)?;
            Ok(())
        })?;
        original.admission().claim(owner.clone())?;
        Ok(TowerSweepPermit {
            journal: self.clone(),
            id,
            original,
            quote_json,
            owner,
            local: Local::Reserved,
        })
    }
}

pub(crate) fn check_spending_reservation(db: &Connection, identity: &str) -> Result<(), Error> { if crate::spending::is_full_approval_active() { return Ok(()); }
    crate::economic::battlepass::check_foreign_reservation(db, identity)?;
    crate::economic::equipment_daily_selected::check_spending_reservation(db, identity)?;
    let records = Journal::records_in(db, identity)?;
    if super::validate_storage(db, identity)?
        || records.iter().any(|row| row.state.pending())
        || crate::economic::quickbattle::validate_storage(db, identity)?
    {
        return Err(Error::Pending);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommittedTowerKind {
    Sweep,
    BuyFirst,
}

// No constructor is visible outside this module and its paid parent adapter.
#[derive(Clone)]
pub(crate) struct CommittedTowerStep {
    run: uuid::Uuid,
    kind: CommittedTowerKind,
    before: TowerObservation,
    after: TowerObservation,
    evidence: Value,
}
impl CommittedTowerStep {
    pub(crate) fn into_parts(
        self,
    ) -> (
        uuid::Uuid,
        CommittedTowerKind,
        TowerObservation,
        TowerObservation,
        Value,
    ) {
        (self.run, self.kind, self.before, self.after, self.evidence)
    }
}
pub(super) fn committed_buy(
    original: &TowerFirstBuy,
    after: TowerObservation,
) -> Result<CommittedTowerStep, Error> {
    Ok(CommittedTowerStep {
        run: original.admission()?.run().stamp(),
        kind: CommittedTowerKind::BuyFirst,
        before: original.before().clone(),
        after,
        evidence: json!({
            "kind":"closed-first20-linked-commit","quoteSha256":original.stored().digest()?,
            "grossGoldDebit":20,"dailyProgressAdvanced":false,"exactItemLootEstablished":false,
        }),
    })
}

#[expect(
    clippy::large_enum_variant,
    reason = "Retain the original owned committed-step payload and its sealed transaction API."
)]
pub(crate) enum TowerSweepOutcome {
    Swept(CommittedTowerStep),
    Rejected,
}
pub(crate) struct TowerSweepHandoff {
    guard: SweepGuard,
}
impl TowerSweepHandoff {
    pub(crate) fn guard(&self) -> &SweepGuard {
        &self.guard
    }
}
pub(crate) struct TowerSweepPermit {
    journal: Journal,
    id: String,
    original: TowerSweep,
    quote_json: String,
    owner: PendingTowerOwner,
    local: Local,
}
impl TowerSweepPermit {
    fn original_row(&self, db: &Connection, expected: &str) -> Result<(), Error> {
        check_owner_in(&self.journal, db, Some(&self.owner))?;
        let row = rows(db, &self.journal.identity)?
            .into_iter()
            .find(|row| row.id == self.id)
            .ok_or(Error::Changed)?;
        if row.quote_json != self.quote_json || row.state != expected {
            return Err(Error::Changed);
        }
        Ok(())
    }
    fn prepare_durable(&mut self) -> Result<(), Error> {
        if self.local != Local::Reserved {
            return Err(Error::Changed);
        }
        self.original.recheck()?;
        self.journal.database(|db| {
            self.original_row(db, "reserved")?;
            let changed = db
                .execute(
                    "UPDATE tower_sweeps SET state='attempted',updated=MAX(updated,?)
                 WHERE id=? AND identity=? AND state='reserved' AND quote_json=?",
                    params![
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        self.quote_json
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            rows(db, &self.journal.identity)?;
            Ok(())
        })?;
        self.local = Local::Prepared;
        Ok(())
    }
    fn settle(
        &mut self,
        terminal: SweepTerminal,
        publication: Option<&TowerPublication<'_>>,
    ) -> Result<bool, Error> {
        let positive = match &terminal {
            SweepTerminal::Observed { proof } => proof.validate(self.original.stored())?,
            SweepTerminal::Rechecked { .. } => return Err(Error::Proof),
            SweepTerminal::NotSent { .. } => false,
        };
        let state = match &terminal {
            SweepTerminal::Rechecked { .. } => return Err(Error::Proof),
            SweepTerminal::Observed { .. } if positive => "confirmed",
            SweepTerminal::Observed { .. } => "rejected",
            SweepTerminal::NotSent { .. } => "not_sent",
        };
        let from = match self.local {
            Local::Reserved => "reserved",
            Local::Prepared | Local::Handed => "attempted",
            _ => return Err(Error::Changed),
        };
        let raw = serde_json::to_string(&terminal).map_err(|_| Error::Proof)?;
        if raw.len() > LIMIT {
            return Err(Error::Proof);
        }
        let check_publication = || -> Result<(), Error> {
            if let Some(publication) = publication {
                self.original.recheck()?;
                publication.check(
                    self.original.admission().stamp(),
                    &self.original.stored().digest()?,
                )?;
            } else if matches!(terminal, SweepTerminal::Observed { .. }) {
                return Err(Error::Proof);
            }
            Ok(())
        };
        let saved = self.journal.database(|db| {
            self.original_row(db, from)?;
            check_publication()?;
            let changed = db
                .execute(
                    "UPDATE tower_sweeps SET state=?,terminal_json=?,updated=MAX(updated,?)
                 WHERE id=? AND identity=? AND state=? AND quote_json=?",
                    params![
                        state,
                        raw,
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.journal.identity,
                        from,
                        self.quote_json
                    ],
                )
                .map_err(|_| Error::Storage)?;
            if changed != 1 {
                return Err(Error::Changed);
            }
            rows(db, &self.journal.identity)?;
            if let Some(publication) = publication {
                #[cfg(test)]
                terminal_testing::checkpoint();
                self.original.recheck()?;
                publication.check(
                    self.original.admission().stamp(),
                    &self.original.stored().digest()?,
                )?;
            }
            Ok(())
        });
        if let Err(error) = saved {
            self.local = Local::Failed;
            return Err(error);
        }
        self.original.admission().release_step(&self.owner)?;
        self.local = Local::Finished;
        Ok(positive)
    }
    pub(crate) fn cancel_unhanded(&mut self) -> Result<(), Error> {
        if !matches!(self.local, Local::Reserved | Local::Prepared) {
            return Err(Error::Changed);
        }
        self.settle(
            SweepTerminal::NotSent {
                reason: SweepUnsent::Unhanded,
            },
            None,
        )?;
        Ok(())
    }
    pub(crate) async fn send_once(
        &mut self,
        session: &Session,
        cancel: &CancellationToken,
    ) -> Result<TowerSweepReceipt, Error> {
        if self.local != Local::Reserved {
            return Err(Error::Changed);
        }
        let guard = match self.original.prepare(session, cancel).await {
            Ok(guard) => guard,
            Err(_) => {
                self.cancel_unhanded()?;
                return Err(Error::Changed);
            }
        };
        if let Err(error) = self.prepare_durable() {
            self.cancel_unhanded()?;
            return Err(error);
        }
        if guard.quote_hash()? != self.original.stored().digest()? {
            self.cancel_unhanded()?;
            return Err(Error::Changed);
        }
        if let Err(error) = self.original.recheck() {
            self.cancel_unhanded()?;
            return Err(error);
        }
        self.local = Local::Handed;
        match session
            .request_tower_sweep(TowerSweepHandoff { guard }, cancel)
            .await
        {
            Ok(receipt) => Ok(receipt),
            Err(error) => {
                if error.outcome == Outcome::NotSent {
                    self.settle(
                        SweepTerminal::NotSent {
                            reason: SweepUnsent::ActorBeforeWire,
                        },
                        None,
                    )?;
                }
                Err(Error::Changed)
            }
        }
    }
    pub(crate) async fn publication<'a>(
        &self,
        session: &'a Session,
        clock: &'a NativeTime,
        cancel: &'a CancellationToken,
    ) -> Result<TowerPublication<'a>, Error> {
        self.original.publication(session, clock, cancel).await
    }
    pub(crate) fn finish(
        &mut self,
        receipt: TowerSweepReceipt,
        after: TowerObservation,
        publication: &TowerPublication<'_>,
    ) -> Result<TowerSweepOutcome, Error> {
        if self.local != Local::Handed {
            return Err(Error::Changed);
        }
        self.original.recheck()?;
        publication.check(
            self.original.admission().stamp(),
            &self.original.stored().digest()?,
        )?;
        if receipt.quote_hash()? != self.original.stored().digest()? {
            return Err(Error::Proof);
        }
        let (proof, evidence) = receipt.prove(&self.original, &after)?.into_parts();
        if self.settle(SweepTerminal::Observed { proof }, Some(publication))? {
            Ok(TowerSweepOutcome::Swept(CommittedTowerStep {
                run: self.original.admission().stamp(),
                kind: CommittedTowerKind::Sweep,
                before: self.original.before().clone(),
                after,
                evidence,
            }))
        } else {
            Ok(TowerSweepOutcome::Rejected)
        }
    }
}

#[cfg(test)]
pub(crate) mod terminal_testing {
    use std::cell::RefCell;
    type Hook = Box<dyn FnOnce()>;
    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }
    pub(crate) struct Registration;
    pub(crate) fn install(callback: impl FnOnce() + 'static) -> Registration {
        HOOK.with(|slot| {
            assert!(slot.borrow_mut().replace(Box::new(callback)).is_none());
        });
        Registration
    }
    pub(crate) fn checkpoint() {
        if let Some(callback) = HOOK.with(|slot| slot.borrow_mut().take()) {
            callback();
        }
    }
    impl Drop for Registration {
        fn drop(&mut self) {
            HOOK.with(|slot| {
                slot.borrow_mut().take();
            });
        }
    }
}

#[cfg(test)]
#[path = "economic_tower_sweep_tests.rs"]
mod tests;
impl CommittedTowerStep{pub(crate) fn require_daily(&self,run:uuid::Uuid,step:&crate::daily_complete::DailyStep)->Result<(),String>{step.read_original(step.nonce())?;if self.run!=run||step.key()!="tower"||!self.before.same_actor(&self.after){return Err("Foreign original DAILY Tower commit".into());}let role=crate::login::gateway::Role{rid:step.rid(),server_id:step.server().into(),name:step.role_name().into(),level:0};let codec=Codec::bundled().map_err(|e|e.to_string())?;self.before.inspection(codec,&role,step.day()?).map_err(|e|e.to_string())?;self.after.inspection(codec,&role,step.day()?).map_err(|e|e.to_string())?;Ok(())}}

impl Journal {
    pub(crate) fn pending_daily_sweep(&self,day:i64)->Result<bool,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        Ok(rows(&db,&self.identity)?.iter().any(|r|r.quote.day()==day && r.pending() && r.state=="attempted"))
    }
    pub(crate) fn recheck_tower_sweep(&self,day:i64,observation:&TowerObservation,check:impl Fn()->Result<(),String>)->Result<bool,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        let pending=rows(&db,&self.identity)?.into_iter().filter(|r|r.quote.day()==day && r.pending()).collect::<Vec<_>>();
        drop(db);
        if pending.is_empty(){return Ok(false);}
        let [row]=pending.as_slice() else{return Err(Error::Pending)};
        if row.state!="attempted" {return Err(Error::Pending);}
        let role=row.quote.role();
        self.check_bound_role(role.rid,&role.server_id)?;
        check().map_err(|_|Error::Changed)?;
        let proof=ObservedSweep::capture(&row.quote,observation)?;
        let raw=serde_json::to_string(&SweepTerminal::Rechecked{proof}).map_err(|_|Error::Proof)?;
        self.database(|db|{
            if rows(db,&self.identity)?.iter().any(|v|v.quote.day()==day && v.id!=row.id && v.pending()){return Err(Error::Pending);}
            if db.execute("UPDATE tower_sweeps SET state='confirmed',terminal_json=?,updated=MAX(updated,?) WHERE id=? AND identity=? AND day=? AND state='attempted' AND terminal_json IS NULL AND quote_json=?",params![raw,chrono::Utc::now().timestamp(),row.id,self.identity,day,row.quote_json]).map_err(|_|Error::Storage)?!=1{return Err(Error::Changed);}
            rows(db,&self.identity)?;
            check().map_err(|_|Error::Changed)?;
            Ok(true)
        })
    }
}