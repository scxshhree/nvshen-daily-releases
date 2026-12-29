//! Closed reward phase: one server-selected batch, no assignment/refresh/idle preparation.
use super::{dispatch_claim_native as native, dispatch_claim_statistics as statistics};
use super::{Engine, Kind, ResultSummary};
use crate::{
    economic_callers::dispatch_claim::DispatchAdmission,
    legacy_admission::dispatch_claim::DispatchLegacy,
    run_scope::{Constraints, RunScope, SendGuard},
    settings::dispatch_claim::Admission,
};
use serde_json::json;
use std::collections::VecDeque;

impl Engine<'_> {
    async fn dispatch_preflight(
        &self,
        scope: &RunScope,
        constraints: &Constraints,
        original: &native::Quote,
        admission: &Admission,
        legacy: &DispatchLegacy,
    ) -> Result<SendGuard, String> {
        self.check()?;
        admission.recheck()?;
        legacy.check()?;
        self.mutation_guard(scope, constraints).await?;
        let fresh = native::read(self.session, self.cancel).await?;
        if !original.same(&fresh) {
            return Err("Dispatch original normalized list/counters changed".into());
        }
        let guard = self.mutation_guard(scope, constraints).await?;
        let cache: VecDeque<_> = self.session.cached().await.into();
        original.check_window(
            &self.codec,
            &cache,
            cache.back().map_or(0, |packet| packet.sequence),
            guard.server_time(),
        )?;
        admission.recheck()?;
        legacy.check()?;
        Ok(guard)
    }
    pub(crate) async fn dispatch_claim(&self, caller: &DispatchAdmission) -> ResultSummary {
        self.dispatch_claim_observed(caller).await.0
    }
    pub(crate) async fn dispatch_claim_observed(
        &self,
        caller: &DispatchAdmission,
    ) -> (ResultSummary, super::phase_facts::PhaseFacts) {
        let mut facts = super::phase_facts::PhaseFacts::new();
        let mut result = ResultSummary::new("dispatch-claim");
        let work = async {
            self.check()?;
            caller.check_session(self.session)?;
            if self.identity!=caller.identity() { return Err("Dispatch engine account identity differs".into()); }
            let admission=caller.row();
            admission.recheck()?;
            let options = admission.options();
            if !options.enabled {
                facts.observed_claim_disabled(caller.clone());
                result.kind = Kind::Skipped;
                result.detail = "Original dispatch reward option is disabled or its phase budget is zero".into();
                return Ok::<(),String>(());
            }
            self.retain_clock(caller.clock().clone())?;
            let scope = caller.scope().clone();
            let mut constraints = Constraints::role_day();
            let first_guard = self.mutation_guard(&scope,&constraints).await?;
            let quote = native::read(self.session,self.cancel).await?;
            quote.state().check_maturation(first_guard.server_time())?;
            facts.observed_claim(caller.clone(),quote.clone());
            result.evidence.push(quote.evidence());
            result.remaining_rewards = quote.state().finished().len();
            if result.remaining_rewards == 0 || options.dry {
                result.kind = if options.dry { Kind::Queried } else { Kind::Ready };
                result.detail = format!("Finished dispatch orders: {}; no claim sent",result.remaining_rewards);
                return Ok(());
            }
            if let Some(expiry) = quote.state().order_list.iter().filter(|order| order.status == 2)
                .map(|order| order.end_time).min() {
                constraints.bound_absolute_expiry(expiry)?;
            }
            let legacy = DispatchLegacy::acquire(admission,self.identity)?;
            let guard = self.dispatch_preflight(&scope,&constraints,&quote,admission,&legacy).await?;
            self.prepare_dispatch_phase_receipts()?;
            let mut permit = self.journal.reserve_dispatch_claim(
                caller,&quote,admission,&legacy,&guard)?;
            facts.reserved();
            if !permit.same_caller(caller) { return Err("Dispatch receipt admission origin differs".into()); }
            let preflight = self.dispatch_preflight(&scope,&constraints,&quote,admission,&legacy).await;
            if let Err(cause) = preflight {
                return Err(match permit.cancel_unsent(&cause) {
                    Ok(()) => { facts.unsent_saved(); cause }, Err(saved) => format!("{cause}; unsent receipt failed: {saved}"),
                });
            }
            let mut statistics_warning = None;
            let prepared = match statistics::prepare(admission,self.identity,&quote,guard.service_day()) {
                Ok(prepared) => Some(prepared),
                Err(cause) => { statistics_warning = Some(cause); None }
            };
            let protected = self.dispatch_preflight(&scope,&constraints,&quote,admission,&legacy).await;
            if let Err(cause) = protected {
                return Err(match permit.cancel_unsent(&cause) {
                    Ok(()) => { facts.unsent_saved(); cause }, Err(saved) => format!("{cause}; unsent receipt failed: {saved}"),
                });
            }
            permit.prepare()?;
            let guard = match self.dispatch_preflight(&scope,&constraints,&quote,admission,&legacy).await {
                Ok(guard) => guard,
                Err(cause) => return Err(match permit.cancel_unsent(&cause) {
                    Ok(()) => { facts.unsent_saved(); cause }, Err(saved) => format!("{cause}; unsent receipt failed: {saved}"),
                }),
            };
            result.evidence.push(json!({"command":23806,"request":{},"prepared":true,
                "serverSelectedBatch":true,"confirmed":false}));
            let evidence = result.evidence.len()-1;
            let ack = match permit.send_once(self.session,guard,self.cancel).await {
                Ok(ack) => ack,
                Err(cause) => {
                    if permit.terminal_saved() { facts.unsent_saved(); }
                    return Err(cause);
                }
            };
            if ack.command != 23806 || !ack.tail.is_empty()
                || ack.data.as_ref().and_then(|value| value["flag"].as_u64()) != Some(1)
            {
                return Err("Original dispatch claim ACK is not accepted; receipt retained".into());
            }
            let reader=super::dispatch_result::ResultReader::after_ack(self,&scope,&constraints)?;
            reader.guard().await?;
            let after = reader.dispatch_list().await?;
            let final_guard = reader.guard().await?;
            let cache:VecDeque<_> = self.session.cached().await.into();
            let settlement = native::settle(&quote,&ack,&after,&cache)?;
            admission.check_result_custody()?;
            legacy.check()?;
            final_guard.publication_time(self.session,
                &self.last_clock.lock().map_err(|_| "Dispatch native clock unavailable")?
                    .clone().ok_or("Dispatch native clock missing")?,self.cancel)
                .map_err(|cause| cause.to_string())?;
            result.done = settlement.claimed().len();
            result.remaining_rewards -= result.done;
            result.evidence[evidence]["confirmed"] = json!(true);
            result.evidence[evidence]["proof"] = settlement.proof().clone();
            result.evidence[evidence]["receiptPersisted"] = json!(false);
            if let Err(cause) = permit.confirm(&settlement) {
                result.evidence.push(json!({"kind":"dispatch-receipt-warning","detail":cause,
                    "nativeClaimRemainsKnown":true,"receiptRemainsUnresolved":true,"orders":result.done}));
                return Err(format!("Independently confirmed {} dispatch orders; terminal receipt persistence failed: {cause}",result.done));
            }
            result.evidence[evidence]["receiptPersisted"] = json!(true);
            facts.confirmed(result.done);
            if let Some(custody)=&self.dispatch_receipts{facts.retain_claim(permit.confirmed_terminal_original(&settlement,custody.clone())?)?;}
            if let Err(cause)=async {
                caller.check_result_session(self.session)?;
                legacy.check()?;
                reader.guard().await?;
                Ok::<(),String>(())
            }.await {
                result.evidence.push(json!({"kind":"dispatch-statistics-warning",
                    "detail":"Statistics were not finalized because post-settlement context changed",
                    "nativeClaimRemainsSettled":true,"orders":result.done}));
                return Err(cause);
            }
            if let Some(prepared) = prepared {
                match prepared.confirm_original(&settlement) {
                    Ok(proof) => result.evidence.push(proof),
                    Err(cause) => statistics_warning = Some(cause),
                }
            }
            if let Some(warning) = statistics_warning {
                result.evidence.push(json!({"kind":"dispatch-statistics-warning","detail":warning,
                    "nativeClaimRemainsSettled":true,"orders":result.done}));
            }
            caller.check_result_session(self.session)?;
            legacy.check()?;
            reader.guard().await?;
            result.kind = if result.remaining_rewards == 0 { Kind::Completed } else { Kind::Failed };
            result.detail = if result.remaining_rewards == 0 {
                format!("Independently confirmed {} dispatch orders",result.done)
            } else {
                format!("Only {} of the original {} dispatch orders were confirmed; no second batch",
                    result.done,result.done+result.remaining_rewards)
            };
            if result.remaining_rewards != 0 {
                return Err(result.detail.clone());
            }
            Ok(())
        }.await;
        match work {
            Ok(()) => {
                facts.succeeded();
                (result, facts)
            }
            Err(cause) => (result.failed(cause), facts),
        }
    }
}

#[cfg(test)]
#[path = "dispatch_claim_tests.rs"]
mod tests;
