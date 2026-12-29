//! Nested child of ORIGINAL dispatch_claim: one Journal and one role-wide table.
use super::super::{error, identity_valid, proof as original_proof, Journal};
use super::{check_role, schema as original_schema, ReceiptOrigin};
use crate::{
    assets::SessionNonce,
    codec::Codec,
    dispatch_execute::{receipt_binding::StoredDraft, ActionKind, Draft, ListTransition},
    economic_callers::dispatch_plan::receipts::{ReceiptSelection, StoredSelection},
    run_scope::dispatch_execute_wire::{receipt_lineage::StoredScope, WireBinding},
    transport::Packet,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::VecDeque, path::Path, sync::Arc};
use thiserror::Error;

#[path = "dispatch_mutation_finance.rs"]
mod finance;
#[path = "dispatch_mutation_storage.rs"]
mod storage;
pub(crate) use finance::PaidDispatch;
#[path = "dispatch_mutation_progress.rs"]
mod progress;
#[path = "dispatch_mutation_completion.rs"]
mod completion;
#[path = "dispatch_refresh_recheck.rs"]
mod refresh_recheck;
pub(crate) use completion::{CommittedAction,ConfirmedActionTerminal};

const KIND: &str = "dispatch-mutation-original-v1";
const LIMIT: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub(crate) enum MissingFact {
    FullDispatchActorAdmission,
    CurrentGenerationLease,
    ActorRequestedContextAndList,
    OriginalActorPostSqlDrain,
    ProtocolCompleteOrdinaryBag,
    OriginalPaidDispatchDebit,
}

#[derive(Debug, Error)]
pub(crate) enum ReceiptError {
    #[error("dispatch receipt prerequisite is not implemented: {0:?}")]
    Prerequisite(Vec<MissingFact>),
    #[error("{0}")]
    Refused(String),
}
impl From<String> for ReceiptError {
    fn from(value: String) -> Self {
        Self::Refused(value)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", deny_unknown_fields)]
enum Action {
    Assignment23802 {
        order_id: u32,
        order_bid: u32,
        partner_ids: Vec<u32>,
        intelligence: u32,
    },
    FreeRefresh23804,
    TicketRefresh23804 {
        base_id: u32,
        quantity: u32,
    },
    DiamondRefresh23804 {
        gold: u32,
    },
}
impl Action {
    fn capture(draft: &Draft) -> Result<Self, String> {
        Ok(match draft.kind() {
            ActionKind::Assignment => {
                let selected = draft
                    .selection()
                    .ok_or("The selected assignment is missing")?;
                Self::Assignment23802 {
                    order_id: selected.order_id(),
                    order_bid: selected.order_bid(),
                    partner_ids: selected.partner_ids().to_vec(),
                    intelligence: selected.intelligence(),
                }
            }
            ActionKind::FreeRefresh => Self::FreeRefresh23804,
            ActionKind::TicketRefresh => Self::TicketRefresh23804 {
                base_id: 10002,
                quantity: 1,
            },
            ActionKind::DiamondRefresh30 => Self::DiamondRefresh23804 { gold: 30 },
        })
    }
    fn validate(&self, draft: &Value) -> Result<(), String> {
        let (kind, command, gold) = match self {
            Self::Assignment23802 {
                order_id,
                order_bid,
                partner_ids,
                intelligence,
            } => {
                if *order_id == 0
                    || *order_bid == 0
                    || partner_ids.is_empty()
                    || partner_ids.iter().any(|value| *value == 0)
                    || partner_ids
                        .iter()
                        .copied()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        != partner_ids.len()
                    || ![1800, 2000].contains(intelligence)
                    || draft["selection"]["orderId"] != *order_id
                    || draft["selection"]["orderBid"] != *order_bid
                    || draft["selection"]["partnerIds"] != json!(partner_ids)
                    || draft["selection"]["intelligence"] != *intelligence
                {
                    return Err("Stored assignment target/team/intelligence changed".into());
                }
                ("Assignment", 23802, 0)
            }
            Self::FreeRefresh23804 => ("FreeRefresh", 23804, 0),
            Self::TicketRefresh23804 {
                base_id: 10002,
                quantity: 1,
            } => ("TicketRefresh", 23804, 0),
            Self::DiamondRefresh23804 { gold: 30 } => ("DiamondRefresh30", 23804, 30),
            _ => return Err("Stored refresh ticket or fixed thirty-diamond cost changed".into()),
        };
        if draft["action"] != kind
            || draft["command"] != command
            || draft["configuredDiamonds"] != gold
            || command == 23804 && !draft["selection"].is_null()
        {
            return Err("Stored dispatch action kind/command is inconsistent".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Before {
    kind: String,
    selection: StoredSelection,
    action: Action,
    native: StoredDraft,
    scope: StoredScope,
}
impl Before {
    fn validate(&self) -> Result<(), String> {
        self.selection.validate()?;
        self.native.validate(&self.selection.settings)?;
        self.scope.validate(
            &self.native.evidence()["native"],
            self.native.day(),
            self.native.time(),
        )?;
        if self.kind != KIND
            || self.native.plan() != &self.selection.plan
            || self.native.evidence()["native"]["identity"] != self.selection.identity
            || self.native.evidence()["native"]["role"]["rid"] != self.selection.rid
            || self.native.evidence()["native"]["role"]["serverId"] != self.selection.server
            || self.native.evidence()["native"]["role"]["name"] != self.selection.name
            || self.scope.role_anchor() != self.native.role_anchor()?
        {
            return Err("Stored whole dispatch source/native/scope pairing changed".into());
        }
        self.action.validate(self.native.evidence())
    }
    fn role_key(&self) -> Result<String, String> {
        crate::legacy_giftcode::role_digest(self.selection.rid, &self.selection.server)
    }
    fn cycle(&self) -> Result<String, String> {
        let key = self.role_key()?;
        let raw = serde_json::to_vec(&json!([
            "dispatch-mutation-v1",
            key,
            self.action,
            self.native.state()
        ]))
        .map_err(|_| error())?;
        Ok(format!("{:x}", Sha256::digest(raw)))
    }
    fn raw(&self) -> Result<String, String> {
        self.validate()?;
        let raw = serde_json::to_string(self).map_err(|_| error())?;
        if raw.len() > LIMIT {
            return Err("Dispatch receipt evidence is too large".into());
        }
        Ok(raw)
    }
}

// The proof owns a deep copy; only this child can construct its private field.
// It certifies stored structure, never current source, SQL, clock or Actor authority.
mod validated_before {
    use super::Before;

    pub(super) struct ValidatedBefore {
        before: Before,
    }
    impl ValidatedBefore {
        pub(super) fn capture(before: &Before) -> Result<Self, String> {
            before.validate()?;
            Ok(Self {
                before: before.clone(),
            })
        }
        pub(super) fn require(&self, before: &Before) -> Result<(), String> {
            if &self.before != before {
                return Err(
                    "Dispatch prerequisite no longer retains its exact original captures".into(),
                );
            }
            // JSON number equality merges signed zero; retain its exact representation too.
            match (
                serde_json::to_vec(&self.before),
                serde_json::to_vec(before),
            ) {
                (Ok(original), Ok(current)) if original == current => Ok(()),
                (Ok(_), Ok(_)) => Err(
                    "Dispatch prerequisite no longer retains its exact original captures".into(),
                ),
                // Path serialization was not required by capture. Preserve that old path.
                _ => before.validate(),
            }
        }
    }
}

/// Retains actual saved selection/draft/guard Arcs but cannot yet grant actor authority.
pub(crate) struct Prerequisite {
    selection: ReceiptSelection,
    wire: WireBinding,
    before: Before,
    validated_before: validated_before::ValidatedBefore,
    native: Option<crate::transport::dispatch_actor_read::BeforeRead>,
    custody:Option<Arc<crate::settings::daily_complete::FreeJournalCustody>>,
}
impl Prerequisite {
    pub(crate) fn capture(
        selection: &ReceiptSelection,
        wire: &WireBinding,
    ) -> Result<Self, ReceiptError> {
        selection.recheck()?;
        let input = Self::capture_checked_selection(selection, wire)?;
        input.recheck()?;
        Ok(input)
    }

    fn capture_checked_selection(
        selection: &ReceiptSelection,
        wire: &WireBinding,
    ) -> Result<Self, ReceiptError> {
        let draft = selection.draft();
        let before = Before {
            kind: KIND.into(),
            selection: selection.stored().clone(),
            action: Action::capture(draft)?,
            native: StoredDraft::capture(draft)?,
            scope: wire.receipt_scope(draft)?,
        };
        let validated_before = validated_before::ValidatedBefore::capture(&before)?;
        Ok(Self {
            selection: selection.clone(),
            wire: wire.clone(),
            before,
            validated_before,
            native: None,
            custody:selection.complete_daily_custody()?,
        })
    }
    fn recheck(&self) -> Result<(), String> {
        if let Some(native) = &self.native {
            // Checking the original actor's owners includes the selection check.
            native.require_receipt_owners(&self.selection, &self.wire)?;
        } else {
            self.selection.recheck()?;
        }
        let current = Before {
            kind: KIND.into(),
            selection: self.selection.stored().clone(),
            action: Action::capture(self.selection.draft())?,
            native: StoredDraft::capture(self.selection.draft())?,
            scope: self.wire.receipt_scope(self.selection.draft())?,
        };
        if current != self.before {
            return Err(
                "Dispatch prerequisite no longer retains its exact original captures".into(),
            );
        }
        self.validated_before.require(&self.before)
    }
    pub(crate) fn missing(&self) -> Vec<MissingFact> {
        let mut missing = vec![
            MissingFact::FullDispatchActorAdmission,
            MissingFact::CurrentGenerationLease,
            MissingFact::ActorRequestedContextAndList,
            MissingFact::OriginalActorPostSqlDrain,
            MissingFact::ProtocolCompleteOrdinaryBag,
        ];
        if self.selection.draft().kind() == ActionKind::DiamondRefresh30 {
            missing.push(MissingFact::OriginalPaidDispatchDebit);
        }
        missing
    }
    pub(crate) fn require_execution(self) -> Result<Execution, ReceiptError> {
        Err(ReceiptError::Prerequisite(self.missing()))
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"kind":"dispatch-receipt-prerequisite","before":self.before,
            "missing":self.missing(),"grantsWireAuthority":false,"grantsPaidAuthority":false})
    }
}

/// Original read admission is retained; this alone grants no gameplay send authority.
pub(crate) struct Execution {
    original: Arc<Prerequisite>,
}
impl Execution {
    fn recheck(&self) -> Result<(), String> {
        self.original.recheck()
    }
    pub(crate) fn from_actor(
        before: &crate::transport::dispatch_actor_read::BeforeRead,
        session: &crate::transport::Session,
        draft: &Draft,
        wire: &WireBinding,
    ) -> Result<Self, String> {
        before.check_current(session)?;
        let selection = before.saved().receipt_selection(draft)?;
        Self::capture_original(before, &selection, wire)
    }
    pub(crate) fn from_original_action(
        checked: &crate::transport::dispatch_actor_read::ActionCheck<'_>,
        selection: &ReceiptSelection,
        wire: &WireBinding,
    ) -> Result<Self, String> {
        let before = checked.before();
        checked.recheck(before)?;
        Self::capture_original(before, selection, wire)
    }
    fn capture_original(
        before: &crate::transport::dispatch_actor_read::BeforeRead,
        selection: &ReceiptSelection,
        wire: &WireBinding,
    ) -> Result<Self, String> {
        before.require_receipt_owners(selection, wire)?;
        let mut original = Prerequisite::capture_checked_selection(selection, wire)
            .map_err(|e| e.to_string())?;
        original.native = Some(before.clone());
        original.recheck()?;
        Ok(Self {
            original: Arc::new(original),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Local {
    Reserved,
    Prepared,
    Handed,
    Finished,
    Failed,
}

pub(crate) struct MutationPermit {
    receipt: ReceiptOrigin,
    execution: Execution,
    local: Local,
    knowledge: NativeKnowledge,
    progress: Option<progress::Progress>,
}

pub(crate) struct MutationHandoff {
    receipt: ReceiptOrigin,
    original: Arc<Prerequisite>,
    wire: WireBinding,
    take: bool,
    finance: Option<PaidDispatch>,
    #[cfg(all(test, windows))]
    sql_wait: Option<std::sync::mpsc::Sender<()>>,
    #[cfg(all(test, windows))]
    finance_wait: Option<std::sync::mpsc::Sender<()>>,
}

pub(crate) struct AfterSqlCheck {
    receipt: ReceiptOrigin,
    original: Arc<Prerequisite>,
    wire: WireBinding,
    observed: bool,
}
pub(crate) struct StructuralPostSqlWindow {
    evidence: Value,
}
impl StructuralPostSqlWindow {
    pub(crate) fn evidence(&self) -> &Value {
        &self.evidence
    }
    pub(crate) fn require_actor_drain(self) -> Result<(), ReceiptError> {
        Err(ReceiptError::Prerequisite(vec![
            MissingFact::OriginalActorPostSqlDrain,
        ]))
    }
}

/// Tokens have no production constructor. Only a future ORIGINAL typed actor may issue them.
pub(crate) struct ActorBeforeWire {
    original: Arc<Prerequisite>,
    receipt_id: String,
    wire: WireBinding,
    reason: String,
}
pub(crate) struct ActorNativeList {
    original: Arc<Prerequisite>,
    receipt_id: String,
    wire: WireBinding,
    list: ListTransition,
}
pub(crate) struct ActorResourceSettlement {
    original: Arc<Prerequisite>,
    receipt_id: String,
    wire: WireBinding,
    list: ListTransition,
}

#[derive(Clone, Default)]
pub(crate) struct NativeKnowledge {
    assignment_count: u32,
    fact: Option<Value>,
}
impl NativeKnowledge {
    pub(crate) fn assignment_count(&self) -> u32 {
        self.assignment_count
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"kind":"dispatch-native-known-not-terminal",
            "assignmentCount":self.assignment_count,"fact":self.fact,
            "receiptConfirmed":false,"financeSettled":false,"statisticsCommitted":false})
    }
}

impl Journal {
    pub(crate) fn reserve_dispatch_mutation(
        &self,
        execution: Execution,
    ) -> Result<MutationPermit, String> {
        execution.recheck()?;
        let input = &execution.original;
        if let Some(custody)=&input.custody{custody.current()?;custody.ensure_present()?;custody.current()?;}
        if self.path.as_path() != input.selection.journal_path() {
            return Err("Dispatch mutation is not using its original reward Journal".into());
        }
        storage::checked_path(&self.path, false)?;
        let before = input.before.raw()?;
        let role_key = input.before.role_key()?;
        let cycle = input.before.cycle()?;
        let identity = input.before.selection.identity.clone();
        let day = input.before.native.day();
        let id = uuid::Uuid::new_v4().simple().to_string();
        self.database(|db| {
            execution.recheck()?;
            storage::checked_path(&self.path, true)?;
            Journal::check(db, &identity, "dispatch")?;
            storage::schema(db, true)?;
            storage::role_fence(db, &role_key, None)?;
            let confirmed: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM dispatch_claim_receipts_v1
                 WHERE role_key=? AND cycle=? AND state='confirmed'",
                    params![role_key, cycle],
                    |row| row.get(0),
                )
                .map_err(|_| error())?;
            if confirmed != 0 {
                return Err("This exact native dispatch action is settled".into());
            }
            let now = chrono::Utc::now().timestamp();
            if db
                .execute(
                    "INSERT INTO dispatch_claim_receipts_v1
                 (id,role_key,identity,cycle,day,state,before_json,after_json,created,updated)
                 VALUES (?,?,?,?,?,'reserved',?,NULL,?,?)",
                    params![id, role_key, identity, cycle, day, before, now, now],
                )
                .map_err(|_| error())?
                != 1
            {
                return Err("Original dispatch mutation insert did not create one row".into());
            }
            storage::role_fence(db, &role_key, Some(&id))?;
            execution.recheck()
        })?;
        let receipt = ReceiptOrigin {
            journal: self.clone(),
            id,
            role_key,
            identity,
            cycle,
            day,
            before,
        };
        storage::require_file(&receipt, "reserved")?;
        execution.recheck()?;
        Ok(MutationPermit {
            receipt,
            execution,
            local: Local::Reserved,
            knowledge: NativeKnowledge::default(),
            progress: None,
        })
    }
}

impl MutationPermit {
    pub(crate) fn id(&self) -> &str {
        &self.receipt.id
    }
    pub(crate) fn original_actor_not_sent(
        &mut self,
        proof: crate::transport::dispatch_actor_read::OriginalActorUnsent,
    ) -> Result<(), String> {
        let (saved, draft, wire, reason) = proof.into_original_inputs();
        if !self.execution.original.selection.uses_saved(&saved)
            || !self.execution.original.selection.draft().same(&draft)
            || !self.execution.original.wire.receipt_same_lineage(&wire)
        {
            return Err("Original Actor refusal belongs to another saved operation".into());
        }
        self.actor_not_sent(ActorBeforeWire {
            original: Arc::clone(&self.execution.original),
            receipt_id: self.receipt.id.clone(),
            wire,
            reason,
        })
    }
    pub(crate) fn same_selection(&self, selection: &ReceiptSelection) -> bool {
        self.execution.original.selection.same(selection)
    }
    fn update(&self, from: &str, to: &str, terminal: Option<&str>) -> Result<(), String> {
        self.receipt.database(|db| {
            storage::checked_path(&self.receipt.journal.path, true)?;
            Journal::check(db, &self.receipt.identity, "dispatch")?;
            storage::schema(db, false)?;
            storage::role_fence(db, &self.receipt.role_key, Some(&self.receipt.id))?;
            self.receipt.require_row(db, from)?;
            if to == "attempted" {
                self.execution.recheck()?;
            }
            let changed = db.execute(
                "UPDATE dispatch_claim_receipts_v1 SET state=?,after_json=?,updated=MAX(updated,?)
                 WHERE id=? AND role_key=? AND identity=? AND cycle=? AND day=?
                 AND before_json=? AND state=? AND after_json IS NULL",
                params![to,terminal,chrono::Utc::now().timestamp(),self.receipt.id,
                    self.receipt.role_key,self.receipt.identity,self.receipt.cycle,
                    self.receipt.day,self.receipt.before,from]).map_err(|_|error())?;
            if changed != 1 {
                return Err("Original dispatch mutation row changed".into());
            }
            storage::validate_role_rows(db, &self.receipt.role_key, Some(&self.receipt.id))?;
            if to == "attempted" {
                self.execution.recheck()?;
            }
            Ok(())
        })
    }
    pub(crate) fn prepare(&mut self) -> Result<(), String> {
        if self.local != Local::Reserved {
            return Err("Dispatch mutation cannot be prepared again".into());
        }
        storage::require_file(&self.receipt, "reserved")?;
        self.execution.recheck()?;
        if let Err(error) = self.update("reserved", "attempted", None) {
            self.local = Local::Failed;
            return Err(error);
        }
        self.local = Local::Prepared;
        storage::require_file(&self.receipt, "attempted")
    }
    pub(crate) fn handoff(&mut self) -> Result<MutationHandoff, String> {
        self.handoff_with_finance(None)
    }
    fn handoff_with_finance(
        &mut self,
        finance: Option<PaidDispatch>,
    ) -> Result<MutationHandoff, String> {
        if self.local != Local::Prepared {
            return Err("Dispatch mutation has no unused prepared handoff".into());
        }
        if self.execution.original.native.is_some()
            && self.execution.original.selection.draft().kind() == ActionKind::DiamondRefresh30
            && finance.is_none()
        {
            return Err("Original paid dispatch requires its matching financial handoff".into());
        }
        if let Some(finance) = &finance {
            finance.require_permit(self)?;
        }
        // Consume the local handoff before any SQL wait or fallible reread.
        self.local = Local::Handed;
        storage::require_file(&self.receipt, "attempted")?;
        self.execution.recheck()?;
        Ok(MutationHandoff {
            receipt: self.receipt.clone(),
            original: Arc::clone(&self.execution.original),
            wire: self.execution.original.wire.clone(),
            take: false,
            finance,
            #[cfg(all(test, windows))]
            sql_wait: None,
            #[cfg(all(test, windows))]
            finance_wait: None,
        })
    }
    pub(crate) fn cancel_unhanded(&mut self) -> Result<(), String> {
        let from = match self.local {
            Local::Reserved => "reserved",
            Local::Prepared => "attempted",
            _ => {
                return Err("A handed or failed dispatch attempt cannot be called unhanded".into())
            }
        };
        let terminal = storage::Terminal::UnhandedV1.raw()?;
        self.local = Local::Failed;
        self.update(from, "not_sent", Some(&terminal))?;
        self.local = Local::Finished;
        storage::require_terminal(&self.receipt, "not_sent", &terminal)
    }
    pub(crate) fn actor_not_sent(&mut self, proof: ActorBeforeWire) -> Result<(), String> {
        if self.local != Local::Handed
            || !Arc::ptr_eq(&proof.original, &self.execution.original)
            || proof.receipt_id != self.receipt.id
            || !proof
                .wire
                .receipt_same_lineage(&self.execution.original.wire)
            || proof.reason.is_empty()
            || proof.reason.len() > 1024
        {
            return Err("NotSent is not this original typed actor's before-wire branch".into());
        }
        let terminal = storage::Terminal::ActorBeforeWireV1 {
            reason: proof.reason,
        }
        .raw()?;
        self.local = Local::Failed;
        self.update("attempted", "not_sent", Some(&terminal))?;
        self.local = Local::Finished;
        storage::require_terminal(&self.receipt, "not_sent", &terminal)
    }
    pub(crate) fn note_native_list(&mut self, fact: &ActorNativeList) -> Result<(), String> {
        if self.local != Local::Handed
            || !Arc::ptr_eq(&fact.original, &self.execution.original)
            || fact.receipt_id != self.receipt.id
            || !fact
                .wire
                .receipt_same_lineage(&self.execution.original.wire)
            || !fact
                .list
                .belongs_to(self.execution.original.selection.draft())
            || self.knowledge.fact.is_some()
        {
            return Err("Native-known dispatch fact is foreign or repeated".into());
        }
        // Keep native-known work even if a subsequent storage/resource operation fails.
        self.knowledge.assignment_count = fact.list.assignment_count();
        self.knowledge.fact = Some(fact.list.proof().clone());
        storage::require_file(&self.receipt, "attempted")
    }
    pub(crate) fn native_knowledge(&self) -> NativeKnowledge {
        self.knowledge.clone()
    }
    pub(crate) fn require_terminal_settlement(
        &self,
        proof: ActorResourceSettlement,
    ) -> Result<(), ReceiptError> {
        if self.local != Local::Handed
            || !Arc::ptr_eq(&proof.original, &self.execution.original)
            || proof.receipt_id != self.receipt.id
            || !proof
                .wire
                .receipt_same_lineage(&self.execution.original.wire)
            || !proof
                .list
                .belongs_to(self.execution.original.selection.draft())
        {
            return Err(
                "Resource settlement is not this original typed actor's operation"
                    .to_string()
                    .into(),
            );
        }
        Err(ReceiptError::Prerequisite(vec![
            MissingFact::ProtocolCompleteOrdinaryBag,
        ]))
    }
}

impl MutationHandoff {
    #[cfg(all(test, windows))]
    pub(crate) fn observe_sql_wait(&mut self, sender: std::sync::mpsc::Sender<()>) {
        assert!(self.sql_wait.replace(sender).is_none());
    }
    #[cfg(all(test, windows))]
    pub(crate) fn observe_finance_sql_wait(&mut self, sender: std::sync::mpsc::Sender<()>) {
        assert!(self.finance_wait.replace(sender).is_none());
    }

    pub(crate) fn require_read_owners(
        &self,
        saved: &crate::economic_callers::dispatch_plan::SavedDispatchPlan,
        draft: &Draft,
        binding: &WireBinding,
    ) -> Result<(), String> {
        if self.take {
            return Err("Dispatch receipt handoff was already checked".into());
        }
        self.require_native_pair(saved, draft, binding)?;
        self.original.recheck()
    }

    pub(crate) fn require_native_pair(
        &self,
        saved: &crate::economic_callers::dispatch_plan::SavedDispatchPlan,
        draft: &Draft,
        binding: &WireBinding,
    ) -> Result<(), String> {
        if !self.original.selection.uses_saved(saved)
            || !self.original.selection.draft().same(draft)
            || !self.original.wire.receipt_same_lineage(binding)
            || !self.wire.receipt_same_lineage(binding)
        {
            return Err(
                "Dispatch receipt handoff does not own this native read and wire binding".into(),
            );
        }
        Ok(())
    }

    pub(crate) fn native_not_sent(
        self,
        proof: crate::transport::dispatch_actor_read::OriginalActorUnsent,
    ) -> Result<ActorBeforeWire, String> {
        let (saved, draft, binding, reason) = proof.into_original_inputs();
        self.require_native_pair(&saved, &draft, &binding)?;
        if reason.is_empty() || reason.len() > 1024 {
            return Err("Original Actor refusal reason is invalid".into());
        }
        Ok(ActorBeforeWire {
            original: self.original,
            receipt_id: self.receipt.id,
            wire: self.wire,
            reason,
        })
    }

    pub(crate) fn recheck_attempted_after_queue(&mut self) -> Result<AfterSqlCheck, String> {
        if self.take {
            return Err("This dispatch mutation handoff was already attempted".into());
        }
        self.take = true;
        #[cfg(all(test, windows))]
        if let Some(sender) = self.sql_wait.take() {
            super::schema_boundary::sql_wait_probe::observe_next_existing_open(sender)?;
        }
        #[cfg(all(test, windows))]
        let finance_wait = self.finance_wait.take();
        self.receipt.database(|db| {
            storage::checked_path(&self.receipt.journal.path, true)?;
            Journal::check(db, &self.receipt.identity, "dispatch")?;
            storage::schema(db, false)?;
            storage::role_fence(db, &self.receipt.role_key, Some(&self.receipt.id))?;
            self.receipt.require_row(db, "attempted")?;
            self.original.recheck()?;
            if !self.wire.receipt_same_lineage(&self.original.wire) {
                return Err("Dispatch final handoff lost its original guard lineage".into());
            }
            // Retain the receipt's write lock across the second database's lock wait.
            if let Some(finance) = &self.finance {
                #[cfg(all(test, windows))]
                if let Some(sender) = finance_wait {
                    super::schema_boundary::sql_wait_probe::observe_next_existing_open(sender)?;
                }
                finance.require_pending()?;
            }
            self.receipt.require_row(db, "attempted")?;
            self.original.recheck()
        })?;
        // The Actor's actual socket drain follows both original database checks.
        self.original.recheck()?;
        Ok(AfterSqlCheck {
            receipt: self.receipt.clone(),
            original: Arc::clone(&self.original),
            wire: self.wire.clone(),
            observed: false,
        })
    }
}

#[cfg(all(test, windows))]
pub(crate) fn native_gate_fixture(
    selection: &ReceiptSelection,
    wire: &WireBinding,
) -> (MutationPermit, MutationHandoff) {
    // Only the test build bypasses the still-missing complete execution admission.
    let execution = Execution {
        original: Arc::new(Prerequisite::capture(selection, wire).unwrap()),
    };
    let journal = Journal::new(selection.journal_path());
    let mut permit = journal.reserve_dispatch_mutation(execution).unwrap();
    permit.prepare().unwrap();
    let handoff = permit.handoff().unwrap();
    (permit, handoff)
}

impl AfterSqlCheck {
    pub(crate) fn recheck_observed(&self) -> Result<(), String> {
        if !self.observed || !self.wire.receipt_same_lineage(&self.original.wire) {
            return Err(
                "Dispatch post-SQL capture has not retained its original observation".into(),
            );
        }
        self.original.recheck()
    }

    /// A structural check ONLY. A future original Actor must first drain actual queued input.
    pub(crate) fn observe_structural_window(
        &mut self,
        codec: &Codec,
        nonce: SessionNonce,
        cache: &VecDeque<Packet>,
        cursor: u64,
        now: i64,
    ) -> Result<StructuralPostSqlWindow, String> {
        if self.observed {
            return Err("The post-SQL structural observation was consumed".into());
        }
        self.observed = true;
        self.original.recheck()?;
        if self.receipt.journal.path.as_path() != self.original.selection.journal_path()
            || !self.wire.receipt_same_lineage(&self.original.wire)
        {
            return Err("The post-SQL observation lost its original receipt/guard owner".into());
        }
        self.wire.receipt_scope(self.original.selection.draft())?;
        self.original
            .selection
            .draft()
            .check_before_wire(codec, nonce, cache, cursor, now)?;
        Ok(StructuralPostSqlWindow {
            evidence: json!({
                "kind":"dispatch-post-sql-structural-window","receiptId":self.receipt.id,
                "cursor":cursor,"nativeTime":now,"originalActorDrainEstablished":false,
                "grantsWireAuthority":false,
            }),
        })
    }
}

/// FUTURE single additive call at the end of ORIGINAL check_role, before its Ok(()).
/// This validator does not call check_role and therefore cannot recurse.
pub(super) fn retire_previous_ticket(db:&rusqlite::Transaction<'_>,role:&str,identity:&str,day:i64)->Result<(),String>{
    use rusqlite::OptionalExtension;
    let previous=day.checked_sub(1).ok_or_else(error)?;
    let candidate=db.query_row("SELECT id,before_json FROM dispatch_claim_receipts_v1
        WHERE role_key=? AND identity=? AND day=? AND state='reserved' AND after_json IS NULL",
        rusqlite::params![role,identity,previous],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))
        .optional().map_err(|_|error())?;
    let Some((id,raw))=candidate else{return Ok(())};
    let value:Value=serde_json::from_str(&raw).map_err(|_|error())?;
    if value["kind"]!=KIND || value["action"]!=json!({"kind":"TicketRefresh23804","base_id":10002,"quantity":1}) {
        return Ok(());
    }
    // prepare() durably transitions reserved -> attempted before any handoff.
    // A racing prepare must lose its conditional update if this transaction wins.
    storage::validate_role_rows(db,role,Some(&id))?;
    let terminal=storage::Terminal::UnhandedV1.raw()?;
    let changed=db.execute("UPDATE dispatch_claim_receipts_v1 SET state='not_sent',after_json=?,
        updated=max(updated,?) WHERE id=? AND role_key=? AND identity=? AND day=? AND before_json=?
        AND state='reserved' AND after_json IS NULL",
        rusqlite::params![terminal,chrono::Utc::now().timestamp(),id,role,identity,previous,raw]).map_err(|_|error())?;
    if changed!=1{return Err(error());}
    storage::validate_role_rows(db,role,None)
}

pub(super) fn validate_existing_mutations(
    db: &Connection,
    role: &str,
    live: Option<&str>,
) -> Result<(), String> {
    storage::validate_role_rows(db, role, live)
}

pub(super) fn valid_pending_progress(before: &str, after: &str) -> bool {
    progress::validate_pending(before, after).is_ok()
}

#[cfg(all(test, windows))]
#[path = "dispatch_mutation_guard_tests.rs"]
mod guard_tests;
#[cfg(all(test, windows))]
#[path = "dispatch_mutation_receipt_tests.rs"]
mod tests;

pub(super) fn replacement_clear(db:&Connection)->Result<(),String>{storage::replacement_clear(db)}
