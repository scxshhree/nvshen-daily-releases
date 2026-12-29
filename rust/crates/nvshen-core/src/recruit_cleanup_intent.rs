//! Child of recruit_domain. Pure original lineage, never execution authority.
use super::*;
#[cfg(all(test,windows))]
thread_local! {static CORRUPT_NEXT:std::cell::Cell<u8>=const {std::cell::Cell::new(0)};}
#[cfg(all(test,windows))]
pub(crate) fn corrupt_next_for_test(kind:u8) {CORRUPT_NEXT.with(|value|value.set(kind));}

/// No Deserialize/Serialize or caller constructor. Clone preserves one original
/// planner key; the native Actor/journal still owns every actual side effect.
#[derive(Clone,Debug)]
pub(crate) struct CleanupIntent {
    resumed_after_high: Option<u32>,
    key:ProposalKey,
    settled_before:u8,
    origin:RecruitObservation,
    options:RecruitOptions,
    consumption:Consumption,
    resources:RecruitResources,
    bounded:BoundedSingleRoster,
    rule:PoolRule,
}
impl RecruitPlanner {
    pub(super) fn cleanup_slots(&self, intent:&CleanupIntent)->u32 {
        if self.budget.daily.is_none() || self.options.allow_gold || self.options.counts!=[1,2,0] {return 1;}
        let tickets=intent.bounded.normal_observed.unwrap_or(0);
        let available=match &intent.consumption {
            Consumption::Free{..}|Consumption::OwnedItem{base_id:10403,..}=>tickets,
            Consumption::OwnedItem{base_id:10401,quantity}=>tickets.saturating_sub(u64::from(*quantity)),
            _=>return 1,
        };
        let next=self.budget.schedule.iter().skip(usize::from(self.position.configured_cursor)+1)
            .take_while(|&&pool|pool==100).count();
        1+available.min(next as u64) as u32
    }
    pub(super) fn original_cleanup_intent(&self,pool:u16,observation:&RecruitObservation,
        resources:&RecruitResources,current:ReadBoundary,bounded:&BoundedSingleRoster,
        consumption:&Consumption)->Result<CleanupIntent,RecruitError> {
        if self.options.dry_run || !matches!(self.phase,PlannerPhase::Ready)
            || self.budget.schedule.get(usize::from(self.position.configured_cursor))!=Some(&pool)
            || bounded.observed!=bounded.capacity || bounded.capacity==0 {
            return Err(RecruitError::Progress);
        }
        observation.boundary.require_current(current)?;
        bounded.boundary.require_current(current)?;
        let resumed_after_high=self.budget.daily.as_ref().and_then(|daily|daily.counter)
            .and_then(|(done,target)|(target==3 && (1..=2).contains(&done)
                && self.options.counts==[1,2,0] && !self.options.allow_gold
                && self.budget.schedule==vec![100;(3-done) as usize]).then_some(done));
        let intent=CleanupIntent {resumed_after_high,key:ProposalKey {planner:self.identity,session:current.session,
            configured_cursor:self.position.configured_cursor,pool,full_sequence:observation.full.packet.sequence},
            settled_before:self.position.settled_draws,origin:observation.clone(),options:self.options.clone(),
            consumption:consumption.clone(),resources:resources.clone(),bounded:bounded.clone(),
            rule:self.rules.pools.get(&pool).ok_or(RecruitError::Contract)?.clone()};
        intent.match_original(self,observation,&self.options)?;
        Ok(intent)
    }
}
impl CleanupRequirement {
    pub(crate) fn take_original_intent(self,planner:&RecruitPlanner,observation:&RecruitObservation,
        options:&RecruitOptions)->Result<CleanupIntent,RecruitError> {
        let intent=self.original_intent.ok_or(RecruitError::Progress)?;
        #[cfg(all(test,windows))]
        let intent={
            let mut intent=intent;
            match CORRUPT_NEXT.with(|value|value.replace(0)) {
                1=>intent.key.planner=SessionNonce::generate(),
                2=>intent.key.configured_cursor=intent.key.configured_cursor.checked_add(1).ok_or(RecruitError::Progress)?,
                3=>intent.key.full_sequence=intent.key.full_sequence.checked_add(1).ok_or(RecruitError::Progress)?,
                4=>intent.key.session=SessionNonce::generate(),
                5=>intent.key.pool=if intent.key.pool==100 {300}else{100},
                6=>intent.settled_before=intent.settled_before.checked_add(1).ok_or(RecruitError::Progress)?,
                7=>intent.options.dry_run=true,
                0=>{},_=>return Err(RecruitError::Progress),
            }
            intent
        };
        if self.required_free_slots!=planner.cleanup_slots(&intent) || self.observed_capacity!=Some(intent.bounded.capacity)
            || self.observed_occupancy!=Some(intent.bounded.observed)
            || self.observed_buy_count!=Some(intent.bounded.buy_count) {return Err(RecruitError::Progress);}
        intent.match_original(planner,observation,options)?;
        Ok(intent)
    }
}
impl CleanupIntent {
    fn match_original(&self,planner:&RecruitPlanner,observation:&RecruitObservation,
        options:&RecruitOptions)->Result<(),RecruitError> {
        let packet=&observation.full.packet;let held=&self.origin.full.packet;
        if planner.identity!=self.key.planner || planner.position.configured_cursor!=self.key.configured_cursor
            || planner.position.settled_draws!=self.settled_before || !matches!(planner.phase,PlannerPhase::Ready)
            || planner.budget.schedule.get(usize::from(self.key.configured_cursor))!=Some(&self.key.pool)
            || planner.options!=self.options || options!=&self.options || self.options.dry_run
            || packet.sequence!=self.key.full_sequence || packet.command!=held.command
            || packet.data!=held.data || !std::sync::Arc::ptr_eq(&packet.body,&held.body)
            || !std::sync::Arc::ptr_eq(&packet.tail,&held.tail) {
            return Err(RecruitError::Progress);
        }
        self.origin.boundary.require_current(observation.boundary)?;
        if observation.boundary.session!=self.key.session {return Err(RecruitError::Window);}
        self.validate_route(observation,self.resources.wallet.as_ref(),
            self.bounded.normal_observed,self.bounded.high_observed,
            self.resources.high_unlock.map(|(_,unlocked)|unlocked).unwrap_or(false))
    }
    pub(crate) fn consumption(&self)->&Consumption {&self.consumption}
    /// Borrowed positive facts; only a sealed native owner may supply them to a sender.
    pub(crate) fn validate_native_route(&self,observation:&RecruitObservation,options:&RecruitOptions,
        friendship:u32,gold:u32,red_gold:u32,normal:Option<u32>,high:Option<u32>,high_unlocked:bool)
        ->Result<(),RecruitError> {
        if options!=&self.options || observation.boundary.session!=self.key.session
            || observation.full.packet.sequence<self.key.full_sequence {return Err(RecruitError::Window);}
        let wallet=RecruitWallet {boundary:observation.boundary,friendship,gold,red_gold};
        self.validate_route(observation,Some(&wallet),normal.map(u64::from),high.map(u64::from),high_unlocked)
    }
    fn validate_route(&self,observation:&RecruitObservation,wallet:Option<&RecruitWallet>,
        normal:Option<u64>,high:Option<u64>,high_unlocked:bool)->Result<(),RecruitError> {
        if let Some(wallet)=wallet {wallet.boundary.require_current(observation.boundary)?;}
        if self.rule.id!=self.key.pool || self.rule.unlock_dungeon.is_some()&&!high_unlocked {
            return Err(RecruitError::Resources);
        }
        let quota=observation.pools.get(&self.key.pool).and_then(|pool|pool.single_quota()).ok_or(RecruitError::Resources)?;
        let free=self.rule.supports_free&&quota.remaining>0;
        match &self.consumption {
            Consumption::Free {remaining_before,next_free_at} if free
                && *remaining_before==quota.remaining && *next_free_at==quota.next_free_at=>Ok(()),
            Consumption::OwnedItem {base_id,quantity} if !free && *base_id==self.rule.owned.id
                && *quantity==self.rule.owned.quantity && matches!(*base_id,10401|10403)
                && (if *base_id==10401 {normal}else{high}).is_some_and(|count|count>=u64::from(*quantity))=>Ok(()),
            Consumption::Friendship {asset_id:14,quantity:100} if !free && self.key.pool==200
                && wallet.is_some_and(|wallet|wallet.friendship>=100)=>Ok(()),
            paid if paid.paid_total()==Some(220) && !free && self.key.pool==300
                && self.options.allow_gold && high.is_none()
                && wallet.is_some_and(|wallet|paid.paid_balance(wallet.gold,wallet.red_gold).is_some())=>Ok(()),
            _=>Err(RecruitError::Resources),
        }
    }
    pub(crate) fn match_post_proposal(&self,planner:&RecruitPlanner,proposal:&RecruitProposal,
        current:&RecruitObservation,options:&RecruitOptions)->Result<(),RecruitError> {
        let PlannerPhase::InFlight {key,state:RecruitAttemptState::Prepared,send_cursor:None}=&planner.phase else {
            return Err(RecruitError::Progress);
        };
        let held=&proposal.origin.full.packet;let actual=&current.full.packet;
        if planner.identity!=self.key.planner || *key!=proposal.key || proposal.key.planner!=self.key.planner
            || proposal.key.session!=self.key.session || proposal.configured_cursor!=self.key.configured_cursor
            || proposal.settled_before!=self.settled_before || proposal.pool!=self.key.pool
            || proposal.consumption!=self.consumption || proposal.original_options!=self.options || options!=&self.options
            || proposal.key.full_sequence<=self.key.full_sequence || held.sequence!=actual.sequence
            || !std::sync::Arc::ptr_eq(&held.body,&actual.body) || !std::sync::Arc::ptr_eq(&held.tail,&actual.tail) {
            return Err(RecruitError::Progress);
        }
        proposal.origin.boundary.require_current(current.boundary)
    }
    pub(crate) fn evidence(&self)->Value {
        let mut evidence=json!({"kind":"original-planner-pending-single","planner":format!("{:?}",self.key.planner),
            "session":format!("{:?}",self.key.session),"configuredCursor":self.key.configured_cursor,
            "settledBefore":self.settled_before,"pool":self.key.pool,"fullSequence":self.key.full_sequence,
            "consumption":self.consumption,"options":self.options.original_values(),
            "sourcePool":self.origin.evidence(),"executionAuthority":false,"spendingAuthority":false});
        if let Some(done)=self.resumed_after_high {evidence["afterHigh"]=json!(done);}
        evidence
    }
}
