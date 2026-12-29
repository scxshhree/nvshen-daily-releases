//! Operation-specific terminal truth; expected rewards never stand in for wallet income.
use super::*;
use crate::{
    free_rewards::dispatch_claim_native::Order, spending::dispatch::ConfirmedDispatchDebit,
    transport::dispatch_actor_read::OriginalActorCompletion,
};

/// Only a committed original receipt issues this consumable budget result.
pub(crate) struct CommittedAction {
    original: Arc<Prerequisite>,
    receipt_id: String,
    statistics: Statistics,
    costs: crate::dispatch_execute::receipt_binding::costs::CostTotals,
    terminal:String,receipt:ReceiptOrigin,
}
impl CommittedAction {
    pub(crate) fn evidence(&self) -> Value {
        json!({"kind":"dispatch-original-action-terminal","receiptId":self.receipt_id,
            "operationConfirmed":true,
            "statisticsCommitted":matches!(self.statistics,Statistics::Recorded{..}),
            "statisticsWarning":matches!(self.statistics,Statistics::Warning{..}),
            "walletCreditProven":false,"grantsReplay":false})
    }
    pub(crate) fn quantities(&self) -> (u32, u32, u32) {
        let assignment = self.original.selection.draft().kind() == ActionKind::Assignment;
        (
            u32::from(assignment),
            u32::from(!assignment),
            self.costs.diamonds,
        )
    }
    pub(crate) fn consume(
        self,
        saved: &crate::economic_callers::dispatch_plan::SavedDispatchPlan,
        before: &crate::dispatch_plan::Remaining,
    ) -> Result<crate::dispatch_plan::Remaining, String> {
        if !self.original.selection.uses_saved(saved)
            || self.original.selection.draft().remaining() != before
        {
            return Err(
                "Committed dispatch result belongs to another saved owner or budget".into(),
            );
        }
        let (assignments, refreshes, gold) = self.quantities();
        before.after_confirmed(assignments, refreshes, gold)
    }
}

/// Immutable history only. It cannot replenish Remaining or authorize a sender.
pub(crate) struct ConfirmedActionTerminal{
    original:Arc<Prerequisite>,receipt:ReceiptOrigin,terminal:String,
    before:crate::dispatch_plan::Remaining,after:crate::dispatch_plan::Remaining,
    quantities:(u32,u32,u32),
}
impl ConfirmedActionTerminal{
    pub(crate) fn require_original(&self,saved:&crate::economic_callers::dispatch_plan::SavedDispatchPlan)->Result<(),String>{
        if !self.original.selection.uses_saved(saved)||self.original.selection.draft().remaining()!=&self.before{return Err("Foreign dispatch terminal saved selection/budget".into());}
        self.original.selection.check_result_custody()?;self.original.before.validate()?;
        if let Some(custody)=&self.original.custody{custody.current()?;}
        let parsed=Completed::parse(&self.terminal,&self.original.before,&self.receipt.id)?;
        let expected=self.before.after_confirmed(self.quantities.0,self.quantities.1,self.quantities.2)?;
        if expected!=self.after||parsed.receipt_id!=self.receipt.id{return Err("Original dispatch terminal budget/row differs".into());}
        storage::require_terminal(&self.receipt,"confirmed",&self.terminal)?;
        if let Some(custody)=&self.original.custody{custody.current()?;}
        self.original.selection.check_result_custody()
    }
    pub(crate) fn quantities(&self)->(u32,u32,u32){self.quantities}
    pub(crate) fn receipt_id(&self)->&str{&self.receipt.id}
    pub(crate) fn before(&self)->&crate::dispatch_plan::Remaining{&self.before}
    pub(crate) fn after(&self)->&crate::dispatch_plan::Remaining{&self.after}
}
impl CommittedAction{
    pub(crate) fn consume_with_terminal(self,saved:&crate::economic_callers::dispatch_plan::SavedDispatchPlan,before:&crate::dispatch_plan::Remaining)
        ->Result<(crate::dispatch_plan::Remaining,Arc<ConfirmedActionTerminal>),String>{
        if !self.original.selection.uses_saved(saved)||self.original.selection.draft().remaining()!=before{return Err("Foreign committed dispatch selection/budget".into());}
        let quantities=self.quantities();let after=before.after_confirmed(quantities.0,quantities.1,quantities.2)?;
        let fact=Arc::new(ConfirmedActionTerminal{original:self.original,receipt:self.receipt,terminal:self.terminal,before:before.clone(),after:after.clone(),quantities});
        // The real completion already crossed its exact terminal CAS and
        // require_terminal. Retain that sealed history even if a later current
        // check fails; the DAILY receiver rechecks the whole row before report.
        Ok((after,fact))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct RewardRow {
    day: i64,
    diamonds: Option<i64>,
    state: String,
}
impl RewardRow {
    fn validate(&self) -> Result<(), String> {
        if !(18518..=47482).contains(&self.day)
            || self.diamonds.is_some_and(|n| n < 0)
            || !["pending", "assigned", "confirmed"].contains(&self.state.as_str())
        {
            return Err("Original dispatch reward statistics row is malformed".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", deny_unknown_fields)]
enum Statistics {
    NotApplicable,
    Recorded {
        order_key: String,
        before: Option<RewardRow>,
        after: RewardRow,
    },
    Warning {
        order_key: String,
        message: String,
    },
}

fn assignment(before: &Before, progress: &progress::Progress) -> Result<Option<Order>, String> {
    let Action::Assignment23802 { order_id, .. } = before.action else {
        return Ok(None);
    };
    let transition = progress
        .costs
        .as_ref()
        .ok_or("Original action costs are missing")?
        .list()
        .replay(&before.native, &before.selection.settings)?;
    transition
        .after_state()
        .order_list
        .iter()
        .find(|order| order.order_id == order_id)
        .cloned()
        .map(Some)
        .ok_or_else(|| "Original confirmed assignment is missing".into())
}
fn key(order: &Order) -> Result<String, String> {
    let raw = serde_json::to_vec(&(order.order_id, order.order_bid, order.end_time))
        .map_err(|_| error())?;
    Ok(format!("{:x}", Sha256::digest(raw)))
}
fn expected(order: &Order) -> Result<i64, String> {
    let rules = crate::dispatch_plan::rules::Rules::from_pinned(include_bytes!(
        "../../../../bot/dispatch_cfg.json"
    ))?;
    rules
        .order(order.order_bid)?
        .expected_award()
        .iter()
        .filter(|award| award[0] == 3)
        .try_fold(0i64, |total, award| {
            total
                .checked_add(i64::from(award[1]))
                .ok_or_else(|| "Expected dispatch diamonds overflowed".into())
        })
}

pub(super) fn record_rechecked(before: &Before, order:&Order) -> Result<(),String> {
    record(before,order).map(|_|())
}
fn record(before: &Before, order: &Order) -> Result<Statistics, String> {
    let path = before.selection.source.join("diamond_spending.sqlite3");
    crate::accounts::no_redirect(&path).map_err(|_| error())?;
    for suffix in ["-wal", "-shm", "-journal"] {
        crate::accounts::no_redirect(
            &before
                .selection
                .source
                .join(format!("diamond_spending.sqlite3{suffix}")),
        )
        .map_err(|_| error())?;
    }
    // Statistics may be absent on an old installation. It is not a prerequisite for game truth.
    let mut connection =
        Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| error())?;
    connection
        .busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| error())?;
    connection
        .pragma_update(None, "synchronous", "FULL")
        .map_err(|_| error())?;
    let db = connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|_| error())?;
    let object: Option<(String, String)> = db
        .query_row(
            "SELECT type,sql FROM sqlite_master WHERE name='dispatch_rewards'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| error())?;
    if object.is_none() {
        db.execute_batch(
            "CREATE TABLE dispatch_rewards (
            identity TEXT NOT NULL, order_key TEXT NOT NULL, day INTEGER NOT NULL,
            diamonds INTEGER, state TEXT NOT NULL, PRIMARY KEY(identity, order_key))",
        )
        .map_err(|_| error())?;
    }
    let kind: String = db
        .query_row(
            "SELECT type FROM sqlite_master WHERE name='dispatch_rewards'",
            [],
            |row| row.get(0),
        )
        .map_err(|_| error())?;
    let columns = db
        .prepare("PRAGMA table_xinfo(dispatch_rewards)")
        .map_err(|_| error())?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })
        .map_err(|_| error())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| error())?;
    let wanted = [
        ("identity", "TEXT", 1, 1, 0),
        ("order_key", "TEXT", 1, 2, 0),
        ("day", "INTEGER", 1, 0, 0),
        ("diamonds", "INTEGER", 0, 0, 0),
        ("state", "TEXT", 1, 0, 0),
    ]
    .map(|(n, t, nn, pk, h)| (n.to_owned(), t.to_owned(), nn, pk, h));
    let triggers: i64 = db.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='dispatch_rewards'",
        [], |row|row.get(0)).map_err(|_| error())?;
    if kind != "table" || columns != wanted || triggers != 0 {
        return Err("Original dispatch reward statistics schema changed".into());
    }
    let order_key = key(order)?;
    let original: Option<RewardRow> = db
        .query_row(
            "SELECT day,diamonds,state FROM dispatch_rewards WHERE identity=? AND order_key=?",
            params![before.selection.identity, order_key],
            |row| {
                Ok(RewardRow {
                    day: row.get(0)?,
                    diamonds: row.get(1)?,
                    state: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|_| error())?;
    let mut after = original.clone().unwrap_or(RewardRow {
        day: before.native.day(),
        diamonds: Some(expected(order)?),
        state: "pending".into(),
    });
    after.validate()?;
    if original.is_none() {
        db.execute(
            "INSERT INTO dispatch_rewards VALUES (?,?,?,?,'pending')",
            params![
                before.selection.identity,
                order_key,
                after.day,
                after.diamonds
            ],
        )
        .map_err(|_| error())?;
    }
    if after.state == "pending" {
        if db
            .execute(
                "UPDATE dispatch_rewards SET state='assigned'
            WHERE identity=? AND order_key=? AND day=? AND diamonds IS ? AND state='pending'",
                params![
                    before.selection.identity,
                    order_key,
                    after.day,
                    after.diamonds
                ],
            )
            .map_err(|_| error())?
            != 1
        {
            return Err("Original dispatch statistics changed during assignment".into());
        }
        after.state = "assigned".into();
    }
    db.commit().map_err(|_| error())?;
    Ok(Statistics::Recorded {
        order_key,
        before: original,
        after,
    })
}
impl Statistics {
    fn capture(before: &Before, progress: &progress::Progress) -> Result<Self, String> {
        let Some(order) = assignment(before, progress)? else {
            return Ok(Self::NotApplicable);
        };
        Ok(match record(before, &order) {
            Ok(saved) => saved,
            Err(_) => Self::Warning {
                order_key: key(&order)?,
                message: "Original expected-reward statistics were not committed".into(),
            },
        })
    }
    fn validate(&self, before: &Before, progress: &progress::Progress) -> Result<(), String> {
        let order = assignment(before, progress)?;
        match (self, order) {
            (Self::NotApplicable, None) => Ok(()),
            (Self::Warning { order_key, message }, Some(order))
                if *order_key == key(&order)? && !message.is_empty() && message.len() <= 1024 =>
            {
                Ok(())
            }
            (
                Self::Recorded {
                    order_key,
                    before: old,
                    after,
                },
                Some(order),
            ) => {
                after.validate()?;
                let mut original = match old {
                    Some(row) => {
                        row.validate()?;
                        row.clone()
                    }
                    None => RewardRow {
                        day: before.native.day(),
                        diamonds: Some(expected(&order)?),
                        state: "pending".into(),
                    },
                };
                if original.state == "pending" {
                    original.state = "assigned".into();
                }
                if *order_key != key(&order)? || &original != after {
                    return Err("Original assigned reward row or order identity changed".into());
                }
                Ok(())
            }
            _ => Err("Dispatch statistics do not match the original action".into()),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Completed {
    kind: String,
    receipt_id: String,
    progress: progress::Progress,
    debit: Option<ConfirmedDispatchDebit>,
    statistics: Statistics,
}
impl Completed {
    pub(super) fn recovered_nonpaid(before:&Before,id:&str,progress:progress::Progress)->Result<String,String>{
        if matches!(before.action,Action::DiamondRefresh23804{..}) || progress.costs.is_none() {
            return Err("派遣缺少完整的非钻石结算资料".into());
        }
        progress.validate(before)?;
        let statistics=Statistics::capture(before,&progress)?;
        Self{kind:"dispatch-original-action-completed-v1".into(),receipt_id:id.into(),
            progress,debit:None,statistics}.raw(before,id)
    }
    fn validate(&self, before: &Before, id: &str) -> Result<(), String> {
        self.progress.validate(before)?;
        if self.kind != "dispatch-original-action-completed-v1"
            || self.receipt_id != id
            || self.progress.costs.is_none()
        {
            return Err(
                "Original dispatch completion lacks its exact action costs or receipt".into(),
            );
        }
        let receipt = ReceiptOrigin {
            journal: Journal::new(&before.selection.journal),
            id: id.into(),
            role_key: before.role_key()?,
            identity: before.selection.identity.clone(),
            cycle: before.cycle()?,
            day: before.native.day(),
            before: before.raw()?,
        };
        match (&before.action, &self.debit) {
            (Action::DiamondRefresh23804 { gold: 30 }, Some(debit)) => {
                debit.validate(
                    id,
                    &receipt.identity,
                    receipt.day,
                    &finance::binding(&receipt)?,
                )?;
                debit.validate_action(before.native.evidence())?;
            }
            (Action::DiamondRefresh23804 { .. }, _) | (_, Some(_)) => {
                return Err("Original dispatch completion lost its exact paid/free debit".into())
            }
            (_, None) => {}
        }
        self.statistics.validate(before, &self.progress)
    }
    fn raw(&self, before: &Before, id: &str) -> Result<String, String> {
        self.validate(before, id)?;
        let raw = serde_json::to_string(self).map_err(|_| error())?;
        if raw.len() > LIMIT {
            return Err("Original action completion is oversized".into());
        }
        Ok(raw)
    }
    pub(super) fn parse(raw: &str, before: &Before, id: &str) -> Result<Self, String> {
        if raw.len() > LIMIT {
            return Err("Stored action completion is oversized".into());
        }
        let parsed: Self = serde_json::from_str(raw).map_err(|_| error())?;
        if parsed.raw(before, id)? != raw {
            return Err("Stored action completion is noncanonical".into());
        }
        Ok(parsed)
    }
}

impl MutationPermit {
    pub(crate) fn complete_original_action(
        &mut self,
        completion: OriginalActorCompletion,
        money: Option<&PaidDispatch>,
    ) -> Result<CommittedAction, String> {
        if self.local != Local::Handed {
            return Err("The original action was already finished".into());
        }
        self.require_finish_money(money)?;
        let resources = completion.into_resources();
        let original = &self.execution.original;
        let native = original
            .native
            .as_ref()
            .ok_or("Original Actor admission is missing")?;
        resources.require_action_pair(
            native.saved(),
            original.selection.draft(),
            &original.wire,
        )?;
        let progress = self
            .progress
            .clone()
            .ok_or("Original action costs were not saved")?;
        let (_, _, _, inputs) = resources.original_costs()?.into_inputs();
        let retained = crate::dispatch_execute::receipt_binding::costs::StoredCosts::capture(
            &original.before.native,
            &original.before.selection.settings,
            inputs,
        )?;
        if progress.costs.as_deref() != Some(&retained) {
            return Err("Original Actor completion differs from its saved costs".into());
        }
        let debit = money
            .map(|money| money.confirmed_original(self, &resources))
            .transpose()?;
        let expected = progress.raw(&original.before)?;
        storage::require_file(&self.receipt, "attempted")?;
        let statistics = Statistics::capture(&original.before, &progress)?;
        let committed_statistics = statistics.clone();
        let committed_costs = retained.totals().clone();
        let terminal = Completed {
            kind: "dispatch-original-action-completed-v1".into(),
            receipt_id: self.receipt.id.clone(),
            progress,
            debit,
            statistics,
        }
        .raw(&original.before, &self.receipt.id)?;
        // The native owner (including original OS locks) remains held across this entire CAS.
        self.receipt.database(|db| {
            storage::checked_path(&self.receipt.journal.path, true)?;
            Journal::check(db, &self.receipt.identity, "dispatch")?;
            storage::role_fence(db, &self.receipt.role_key, Some(&self.receipt.id))?;
            storage::require_progress_row(db, &self.receipt, "attempted", Some(&expected))?;
            if let Some(money) = money { money.confirmed_original(self, &resources)?; }
            resources.require_action_pair(native.saved(), original.selection.draft(), &original.wire)?;
            if db.execute("UPDATE dispatch_claim_receipts_v1 SET state='confirmed',
                after_json=?,updated=MAX(updated,?) WHERE id=? AND state='attempted' AND after_json=?",
                params![terminal, chrono::Utc::now().timestamp(), self.receipt.id, expected])
                .map_err(|_| error())? != 1
            {
                return Err("Original action completion lost its compare-and-set".into());
            }
            storage::require_progress_row(db, &self.receipt, "confirmed", Some(&terminal))?;
            storage::validate_role_rows(db, &self.receipt.role_key, None)
        })?;
        self.local = Local::Finished;
        storage::require_terminal(&self.receipt, "confirmed", &terminal)?;
        Ok(CommittedAction {
            original: Arc::clone(&self.execution.original),
            receipt_id: self.receipt.id.clone(),
            statistics: committed_statistics,
            costs: committed_costs,
            terminal,receipt:self.receipt.clone(),
        })
    }
}
