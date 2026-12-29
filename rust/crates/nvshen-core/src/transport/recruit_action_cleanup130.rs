//! Child of actual draw action: preserve one planner, run and custody through cleanup.
use super::*;
use crate::transport::recruit_native_read::cleanup::{self,SlotUse};

pub(super) enum PreparedSingle {
    Ready {before:RecruitBefore,proposal:RecruitProposal,slot_use:Option<SlotUse>},
    Nonconsuming(RecruitNext),
}
fn candidate(planner:&mut RecruitPlanner,admission:&ReadAdmission,before:&RecruitBefore,
    policy:Option<&PolicyOrigin>,slot:Option<&SlotUse>)->Result<RecruitNext,Error> {
    let boundary=before.pools().boundary();
    let number=|key:&str|before.resources().wallet().get(key).and_then(Value::as_u64).and_then(|v|u32::try_from(v).ok())
        .ok_or_else(||Error::before(Cause::InvalidPacket));
    let mut resources=RecruitResources {wallet:Some(RecruitWallet::from_actor_wallet(boundary,
        before.resources().friendship().ok_or_else(||Error::before(Cause::InvalidPacket))?,number("gold")?,number("red_gold")?)),
        high_unlock:Some((boundary,before.resources().high_unlocked())),daily_current:before.daily().cloned(),..RecruitResources::default()};
    resources.diamond_policy=policy.map(|policy|RecruitDiamondPolicy {role_allows_diamonds:policy.policy().categories["other"]>=220,
        remaining_budget:u32::try_from(policy.policy().categories["other"].min(policy.policy().day_limit)).ok()});
    let roster=BoundedSingleRoster::observed(boundary,before.protection().capacity,
        u32::try_from(before.protection().owned.len()).map_err(|_|Error::before(Cause::InvalidPacket))?,before.protection().buy_count)
        .and_then(|roster|roster.with_positive_items(before.resources().observed_item_quantity(10401).map(u64::from),
            before.resources().observed_item_quantity(10403).map(u64::from),before.resources().observed_item_quantity(10409).map(u64::from)))
        .map_err(|_|Error::before(Cause::InvalidPacket))?.allow_explicit_diamond_mode_with_unproven_ticket_absence();
    let result=if let Some(slot)=slot {
        slot.recheck(admission,before).map_err(|_|Error::before(Cause::ScopeChanged))?;
        planner.propose_released_single(planner.position().configured_cursor(),Some(before.pools()),&resources,Some(boundary),&roster,slot)
    } else {planner.propose_bounded_single(planner.position().configured_cursor(),Some(before.pools()),&resources,Some(boundary),&roster)};
    result.map_err(|_|Error::before(Cause::InvalidPacket))
}
impl Actor {
    pub(in crate::transport::recruit_native_read::action) async fn recruit_prepare_cleanup130(&mut self,
        planner:&mut RecruitPlanner,admission:&ReadAdmission,before:RecruitBefore,policy:Option<&PolicyOrigin>,
        journal:&JournalCustody,legacy:&Option<Arc<RecruitGuard>>,run:uuid::Uuid,call:&CallLife,
        reply:&mut oneshot::Sender<Result<SingleReport,Error>>)->Result<PreparedSingle,Error> {
        match candidate(planner,admission,&before,policy,None)? {
            RecruitNext::Proposal(proposal)=>Ok(PreparedSingle::Ready {before,proposal:*proposal,slot_use:None}),
            RecruitNext::Blocked(crate::recruit_domain::RecruitBlock::NeedProtectedCleanup(requirement))=>{
                if !cleanup::funding::safe_cleanup_candidate(&before) {
                    return Ok(PreparedSingle::Nonconsuming(RecruitNext::Blocked(
                        crate::recruit_domain::RecruitBlock::NeedProtectedCleanup(requirement))));
                }
                let result=self.recruit_cleanup_single(admission.clone(),before,requirement,planner,
                    journal.clone(),legacy.clone(),run,call.clone(),reply).await?;
                let slot=result.credit.consume(admission,&result.before).map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
                let next=candidate(planner,admission,&result.before,policy,Some(&slot)).map_err(|error|call.after_cleanup_error(error))?;
                let RecruitNext::Proposal(proposal)=next else {return Err(Error::after(Cause::ScopeChanged,Effect::Mutation));};
                slot.match_intended_proposal(planner,&proposal,admission,&result.before)
                    .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
                Ok(PreparedSingle::Ready {before:result.before,proposal:*proposal,slot_use:Some(slot)})
            },
            other=>Ok(PreparedSingle::Nonconsuming(other)),
        }
    }
}
