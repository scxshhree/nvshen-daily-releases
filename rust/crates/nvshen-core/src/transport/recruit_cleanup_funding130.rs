//! Child of the sealed native cleanup owner. No frontend or JSON constructor.
use super::*;
use crate::{recruit_domain::{Consumption,RecruitPlanner,RecruitProposal},
    settings::recruit_policy::PolicyOrigin};
use rusqlite::{Connection,OpenFlags,TransactionBehavior};

/// Retains an actual native owner, not a claimed account/role/attempt id.
pub(crate) struct CleanupBudgetQuote<'a> {owner:&'a CleanupOwner}
impl CleanupOwner {
    pub(super) fn check_intent_current(&self)->Result<(),String> {
        #[cfg(test)] let _cost=self.cost_span("funding.intent");
        let before=self.original_before();
        if !before.0.admission.same(&self.0.admission) {return Err("Foreign pending cleanup admission".into());}
        let wallet=self.replayed_wallet()?;
        let number=|key:&str|wallet.get(key).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok())
            .ok_or_else(||"Original cleanup wallet field invalid".to_string());
        #[cfg(test)]
        let deep_native_route=self.cost_span("funding.route-validation");
        self.0.intent.validate_native_route(before.pools(),self.0.admission.options(),number("friend_point")?,
            number("gold")?,number("red_gold")?,before.resources().observed_item_quantity(10401),
            before.resources().observed_item_quantity(10403),before.resources().high_unlocked()).map_err(|e|e.to_string())?;
        #[cfg(test)]
        drop(deep_native_route);
        if self.0.intent.consumption().paid_total()==Some(220) {
            let policy=self.0.funding_policy.as_ref().ok_or("Original explicit cleanup draw policy missing")?;
            #[cfg(test)] let _cost=self.cost_span("funding.policy-current");
            self.0.admission.check_policy(policy)?;
        }
        Ok(())
    }
    fn replayed_wallet(&self)->Result<Value,String> {
        #[cfg(test)] let _cost=self.cost_span("funding.wallet-replay");
        self.original()?;
        let before=self.original_before();
        let (base,updates)=before.resources().wallet_sources();
        let codec=Codec::bundled().map_err(|_|"Native codec unavailable")?;
        let value=state::native(codec,base).map_err(|_|"Original wallet baseline invalid")?;
        if base.command!=10302 {return Err("Original wallet baseline command invalid".into());}
        let mut wallet=crate::assets::Snapshot::full(base.sequence,Some(value.clone()));let mut cursor=base.sequence;
        for packet in updates {
            if packet.sequence<=cursor || packet.sequence>before.0.cursor {return Err("Original wallet update order invalid".into());}
            cursor=packet.sequence;
            let data=state::native(codec,packet).map_err(|_|"Original wallet update invalid")?;
            match packet.command {10302=>wallet=crate::assets::Snapshot::full(packet.sequence,Some(data.clone())),
                10305=>wallet.apply(packet.sequence,Some(data)),_=>return Err("Foreign original wallet source".into())}
        }
        let wallet=wallet.data.ok_or("Original wallet invalidated")?;
        if &wallet!=before.resources().wallet() {return Err("Original final wallet differs from its replay".into());}
        Ok(wallet)
    }
    pub(crate) fn budget_quote(&self)->CleanupBudgetQuote<'_> {CleanupBudgetQuote {owner:self}}
    pub(crate) fn bind_prepared_hash(&self,hash:&str)->Result<(),String> {
        if hash.len()!=64 || hash.bytes().any(|byte|!byte.is_ascii_hexdigit()||byte.is_ascii_lowercase()) {
            return Err("Original cleanup preparation digest invalid".into());
        }
        if let Some(held)=self.0.handed.get() {
            if held!=hash {return Err("Original cleanup preparation changed".into());}
            return Ok(());
        }
        self.0.handed.set(hash.into()).map_err(|_|"Original cleanup preparation already bound".into())
    }
    /// Read-only real SQLite snapshot; no schema, debit or attempt is created.
    pub(super) fn read_only_preflight(&self)->Result<(),String> {
        #[cfg(test)]
        let _deep_sync_context=self.cost_context();
        #[cfg(test)] let _cost=self.cost_span("preflight.read-only");
        self.current()?;
        #[cfg(test)]
        let deep_read_open=self.cost_span("preflight.sqlite-open");
        let mut db=Connection::open_with_flags(self.journal_path(),OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_|"Original cleanup budget database unavailable")?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|"Cleanup SQLite timeout unavailable")?;
        let read=db.transaction_with_behavior(TransactionBehavior::Deferred).map_err(|_|"Cleanup read snapshot unavailable")?;
        #[cfg(test)]
        drop(deep_read_open);
        crate::economic::recruit::preflight::check_read_in(&read,&self.budget_quote()).map_err(|e|e.to_string())?;
        self.current()?;self.0.journal.current()?;
        #[cfg(test)]
        let deep_read_rollback=self.cost_span("preflight.sqlite-rollback");
        read.rollback().map_err(|_|"Cleanup read snapshot close failed")?;
        #[cfg(test)]
        drop(deep_read_rollback);
        self.current()
    }
    /// Borrow only the original outer transaction; never create or close its snapshot.
    pub(super) fn preflight_in(&self,original_db:Option<&Connection>)->Result<(),String> {
        #[cfg(test)]
        let _deep_sync_context=self.cost_context();
        #[cfg(test)] let _cost=self.cost_span("preflight.borrowed-or-read-only");
        let Some(db)=original_db else {return self.read_only_preflight();};
        self.current()?;
        if db.is_autocommit() || db.path().map(Path::new)!=Some(self.journal_path()) {
            return Err("Original cleanup transaction database differs".into());
        }
        crate::economic::recruit::preflight::check_read_in(db,&self.budget_quote()).map_err(|e|e.to_string())?;
        self.current()?;
        self.0.journal.current()
    }
}
impl CleanupBudgetQuote<'_> {
    pub(crate) fn free_daily_day(&self)->Result<Option<i64>,String>{
        let admission=&self.owner.0.admission;
        if crate::spending::is_full_approval_active() && admission.daily()
            && admission.options().normalized_values()["allow_gold"]==false
            && matches!(self.owner.0.intent.consumption(),Consumption::Free{..}|Consumption::OwnedItem{..}) {
            return self.day().map(Some);
        }
        Ok(None)
    }
    pub(crate) fn validate(&self)->Result<(),String> {
        self.owner.current()?;self.owner.0.journal.current()
    }
    pub(crate) fn journal_path(&self)->&Path {self.owner.journal_path()}
    pub(crate) fn account(&self)->&str {self.owner.account()}
    pub(crate) fn channel(&self)->&str {self.owner.channel()}
    pub(crate) fn rid(&self)->u32 {self.owner.rid()}
    pub(crate) fn server(&self)->&str {self.owner.server()}
    pub(crate) fn identity(&self)->&str {self.owner.0.admission.identity()}
    pub(crate) fn run(&self)->String {self.owner.run_id().simple().to_string()}
    pub(crate) fn attempt(&self)->String {self.owner.attempt_id().simple().to_string()}
    pub(crate) fn prepared_hash(&self)->Option<&str> {self.owner.0.handed.get().map(String::as_str)}
    pub(crate) fn day(&self)->Result<i64,String> {self.owner.day()}
    pub(crate) fn timestamp(&self)->Result<i64,String> {self.owner.timestamp()}
    // Retained facts only; the complete preflight brackets its SQL with validate().
    pub(crate) fn retained_paid_policy(&self)->Result<Option<&PolicyOrigin>,String> {
        self.owner.original()?;
        match self.owner.0.intent.consumption() {
            paid if paid.paid_total()==Some(220)=>
                self.owner.0.funding_policy.as_ref().map(Some).ok_or_else(||"Original cleanup explicit policy missing".into()),
            Consumption::Free {..}|Consumption::OwnedItem {..}|Consumption::Friendship {..}=>Ok(None),
            _=>Err("Unsupported original cleanup route".into()),
        }
    }
    pub(crate) fn balance(&self)->Result<u32,String> {
        let wallet=self.owner.replayed_wallet()?;
        let amount=|key:&str|wallet[key].as_u64().and_then(|n|u32::try_from(n).ok())
            .ok_or_else(||"Original cleanup native wallet invalid".to_string());
        self.owner.0.intent.consumption().paid_balance(amount("gold")?,amount("red_gold")?)
            .ok_or_else(||"Original cleanup native diamond balance is insufficient".into())
    }
    pub(crate) fn current_request_hash(&self)->Result<String,String> {
        #[cfg(test)]
        let _deep_request_hash=self.owner.cost_span("preflight.own-request-hash");
        Ok(hash(&Codec::bundled().map_err(|_|"Native codec unavailable")?.encode(11076,&self.owner.values())
            .map_err(|_|"Original cleanup body invalid")?))
    }
    pub(crate) fn source_evidence(&self)->Result<Value,String> {
        #[cfg(test)]
        let _deep_source_snapshot=self.owner.cost_span("preflight.own-source-snapshot");
        self.owner.source_evidence()
    }
}
impl SlotUse {
    pub(crate) fn match_intended_proposal(&self,planner:&RecruitPlanner,proposal:&RecruitProposal,
        admission:&ReadAdmission,before:&RecruitBefore)->Result<(),String> {
        self.recheck(admission,before)?;
        self.credit.owner.0.intent.match_post_proposal(planner,proposal,before.pools(),admission.options())
            .map_err(|e|e.to_string())
    }
}
pub(in crate::transport::recruit_native_read) fn safe_cleanup_candidate(before:&RecruitBefore)->bool {
    let s=&before.0.passes[1].snapshot;
    facts::Selection::select(&before.0.passes[0].snapshot,s,1).map_err(|e|{
        let mut counts=std::collections::BTreeMap::<_,usize>::new();
        for (id,p) in &s.owned {
            if s.reasons.get(id).is_some_and(|r|r.is_empty()) {*counts.entry(p.camp).or_default()+=1;}
        }

    }).is_ok()
}
