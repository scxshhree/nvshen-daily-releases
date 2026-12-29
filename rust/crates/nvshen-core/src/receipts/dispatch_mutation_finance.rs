//! Paired ownership across two existing databases, not a distributed transaction.
use super::*;
use crate::{
    spending::dispatch::LinkedDebit,
    transport::{dispatch_actor_read::NativeResources, Session},
};
use std::sync::Mutex;

#[derive(Clone)]
pub(crate) struct PaidDispatch {
    inner: Arc<PaidOwner>,
}
struct PaidOwner {
    receipt: ReceiptOrigin,
    original: Arc<Prerequisite>,
    binding: String,
    debit: Mutex<LinkedDebit>,
}

pub(super) fn binding(receipt: &ReceiptOrigin) -> Result<String, String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(
            serde_json::to_vec(&json!({
                "kind":"dispatch-original-debit-binding-v1",
                "journal":receipt.journal.path,"id":receipt.id,"role":receipt.role_key,
                "identity":receipt.identity,"cycle":receipt.cycle,"day":receipt.day,
                "before":receipt.before,
            }))
            .map_err(|_| error())?
        )
    ))
}

impl MutationPermit {
    pub(crate) fn reserve_diamonds(&self, session: &Session) -> Result<PaidDispatch, String> {
        self.reserve_diamonds_for_actor(session)
            .map_err(|failure| failure.detail)
    }
    pub(crate) fn reserve_diamonds_for_actor(
        &self,
        session: &Session,
    ) -> Result<PaidDispatch, FundingRefusal> {
        self.reserve_diamonds_checked(|before| before.check_current(session))
    }
    pub(crate) fn reserve_diamonds_for_action(
        &self,
        checked: &crate::transport::dispatch_actor_read::ActionCheck<'_>,
    ) -> Result<PaidDispatch, FundingRefusal> {
        self.reserve_diamonds_checked(|before| checked.recheck(before))
    }
    fn reserve_diamonds_checked(
        &self,
        check: impl Fn(&crate::transport::dispatch_actor_read::BeforeRead) -> Result<(), String>,
    ) -> Result<PaidDispatch, FundingRefusal> {
        let before_failure = |detail: String| FundingRefusal {
            detail,
            may_have_reserved: false,
        };
        let (gate, balance, unlimited, bind) = (|| -> Result<_, String> {
            if self.local != Local::Reserved {
                return Err(
                    "Dispatch money must be reserved before preparing the original operation"
                        .into(),
                );
            }
            self.execution.recheck()?;
            let original = &self.execution.original;
            let before = original
                .native
                .as_ref()
                .ok_or("Original Actor admission is required for money")?;
            check(before)?;
            storage::require_file(&self.receipt, "reserved")?;
            let (gate, balance, unlimited) =
                before.spending_gate(&original.selection, &original.wire)?;
            let bind = binding(&self.receipt)?;
            Ok((gate, balance, unlimited, bind))
        })()
        .map_err(before_failure)?;
        let original = &self.execution.original;
        let debit = gate
            .reserve_original_dispatch(
                &self.receipt.id,
                &self.receipt.identity,
                original.selection.draft(),
                balance,
                unlimited,
                bind.clone(),
            )
            .map_err(|error| FundingRefusal {
                may_have_reserved: !matches!(
                    error,
                    crate::spending::Error::Limit
                        | crate::spending::Error::Reserve
                        | crate::spending::Error::Pending
                        | crate::spending::Error::InvalidAmount
                        | crate::spending::Error::InvalidDay
                        | crate::spending::Error::InvalidPolicy
                ),
                detail: error.to_string(),
            })?;
        // Failure after the ledger commit keeps both reservations; there is no automatic undo.
        (|| -> Result<(), String> {
            storage::require_file(&self.receipt, "reserved")?;
            check(
                original
                    .native
                    .as_ref()
                    .ok_or("Original Actor admission was lost")?,
            )?;
            self.execution.recheck()
        })()
        .map_err(|detail| FundingRefusal {
            detail,
            may_have_reserved: true,
        })?;
        Ok(PaidDispatch {
            inner: Arc::new(PaidOwner {
                receipt: self.receipt.clone(),
                original: Arc::clone(original),
                binding: bind,
                debit: Mutex::new(debit),
            }),
        })
    }
}

pub(crate) struct FundingRefusal {
    pub(crate) detail: String,
    pub(crate) may_have_reserved: bool,
}

impl PaidDispatch {
    pub(super) fn confirmed_original(
        &self,
        permit: &MutationPermit,
        resources: &NativeResources,
    ) -> Result<crate::spending::dispatch::ConfirmedDispatchDebit, String> {
        self.require_permit(permit)?;
        resources.paid_fact(&self.inner.original.selection, &self.inner.original.wire)?;
        let confirmed = self
            .inner
            .debit
            .lock()
            .map_err(|_| error())?
            .confirmed_original()
            .map_err(|error| error.to_string())?;
        confirmed.validate(
            &permit.receipt.id,
            &permit.receipt.identity,
            permit.receipt.day,
            &self.inner.binding,
        )?;
        Ok(confirmed)
    }
    pub(super) fn require_permit(&self, permit: &MutationPermit) -> Result<(), String> {
        if !Arc::ptr_eq(&self.inner.original, &permit.execution.original)
            || self.inner.receipt.id != permit.receipt.id
            || self.inner.binding != binding(&permit.receipt)?
        {
            return Err("The original dispatch debit belongs to another receipt or owner".into());
        }
        Ok(())
    }
    pub(crate) fn handoff(&self, permit: &mut MutationPermit) -> Result<MutationHandoff, String> {
        self.require_permit(permit)?;
        self.require_pending()?;
        permit.handoff_with_finance(Some(self.clone()))
    }
    pub(crate) fn require_pending(&self) -> Result<(), String> {
        self.inner
            .debit
            .lock()
            .map_err(|_| error())?
            .require_pending()
            .map_err(|error| error.to_string())
    }
    pub(crate) fn record_native_charge(
        &self,
        permit: &MutationPermit,
        resources: &NativeResources,
    ) -> Result<(), String> {
        self.require_permit(permit)?;
        if permit.local != Local::Handed {
            return Err("A dispatch charge needs the original handed receipt".into());
        }
        let original = &self.inner.original;
        let (transition, diamonds) = resources.paid_fact(&original.selection, &original.wire)?;
        // Save already-known facts after cancellation/source drift; do not rerun pre-wire admission.
        storage::require_file(&self.inner.receipt, "attempted")?;
        let evidence = json!({
            "kind":"dispatch-original-native-debit-v1","binding":self.inner.binding,
            "receiptId":self.inner.receipt.id,"native":resources.evidence(),
            "receiptConfirmed":false,"grantsReplay":false,
        });
        self.inner
            .debit
            .lock()
            .map_err(|_| error())?
            .confirm_native(transition, diamonds, &self.inner.binding, &evidence)
            .map_err(|error| error.to_string())?;
        storage::require_file(&self.inner.receipt, "attempted")
    }
    pub(crate) fn cancel_not_sent(&self, permit: &MutationPermit) -> Result<(), String> {
        self.require_permit(permit)?;
        if permit.local != Local::Finished {
            return Err("Money cancellation requires a persisted original NotSent receipt".into());
        }
        let terminal = self.inner.receipt.database(|db| {
            storage::checked_path(&self.inner.receipt.journal.path, true)?;
            storage::schema(db, false)?;
            let raw:String = db.query_row(
                "SELECT after_json FROM dispatch_claim_receipts_v1 WHERE id=? AND state='not_sent'",
                [&self.inner.receipt.id], |r|r.get(0),
            ).map_err(|_|error())?;
            Ok(raw)
        })?;
        storage::require_terminal(&self.inner.receipt, "not_sent", &terminal)?;
        let evidence = serde_json::to_string(&json!({
            "kind":"dispatch-original-unsent-debit-v1","binding":self.inner.binding,
            "receiptId":self.inner.receipt.id,"terminal":terminal,
        }))
        .map_err(|_| error())?;
        self.inner
            .debit
            .lock()
            .map_err(|_| error())?
            .cancel_original_unsent(&self.inner.binding, &evidence)
            .map_err(|error| error.to_string())
    }
}
