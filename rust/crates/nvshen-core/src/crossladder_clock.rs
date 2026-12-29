//! Day/season binding for an original invocation. No native send authority.
use super::*;
#[cfg(test)]
macro_rules! observe_clock_check {
    ($this:expr, $result:expr, $reason:literal, $nonce:expr, $role:expr, $clock:expr, $epoch:expr) => {{
        let result = $result;
        if result.is_err() {
            $this.scope.diagnose_refusal(
                $reason,
                &$this.bounds,
                ScopeRefusalInput::new($nonce, $role, $clock, $epoch),
            );
        }
        result
    }};
}
#[cfg(not(test))]
macro_rules! observe_clock_check {
    ($this:expr, $result:expr, $reason:literal, $nonce:expr, $role:expr, $clock:expr, $epoch:expr) => { $result };
}
// Leave room for a read to finish before mutation preparation's freshness limit.
pub(crate) fn read_needs_clock_refresh(clock: Option<&NativeClock>, at: Instant) -> bool {
    clock.is_none_or(|clock| {
        !clock.valid()
            || at.checked_duration_since(clock.original_sampled_at())
                .is_none_or(|age| age >= crate::run_scope::live_window(4, 30))
    })
}
pub(crate) struct CrossladderClock{scope:RunScope,sample:NativeTime,bounds:Constraints,deadline:Instant,started:i64,at:Instant}
impl CrossladderClock{
    pub(crate) fn capture(scope:&RunScope,sample:&NativeTime,session:&Session,role:&Role)->Result<Self,Cause>{
        scope.selected_start(session,role)?;let started=sample.server_time_for(session,NativeClockUse::MutationPreparation)?;
        let midnight=scope.day.checked_add(1).and_then(|n|n.checked_mul(86400)).and_then(|n|n.checked_sub(28800)).ok_or(Cause::ScopeChanged)?;
        let seconds=u64::try_from(midnight.checked_sub(started).ok_or(Cause::ScopeChanged)?).map_err(|_|Cause::ScopeChanged)?;
        let deadline=Instant::now().checked_add(Duration::from_secs(seconds)).ok_or(Cause::ScopeChanged)?;let mut bounds=Constraints::role_day();bounds.bound_deadline(deadline);bounds.pin_catalog(session.activity_epoch()).map_err(|_|Cause::ScopeChanged)?;
        Ok(Self{scope:scope.clone(),sample:sample.clone(),bounds,deadline,started,at:Instant::now()})
    }
    pub(crate) fn bind_season(&mut self,end:u32)->Result<(),Cause>{self.bounds.bound_absolute_expiry(end).map_err(|_|Cause::ScopeChanged)}
    pub(crate) fn day(&self)->i64{self.scope.day}
    pub(crate) fn deadline(&self)->Instant{self.deadline}
    pub(crate) fn projected(&self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,epoch:u64)->Result<i64,Cause>{
        if nonce!=self.scope.nonce||Instant::now()>=self.deadline{return Err(Cause::ScopeChanged);}
        let packet=role.filter(|p|p.command==10301&&p.sequence>0).ok_or(Cause::ScopeChanged)?;
        let v=crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|Cause::ScopeChanged)?;
        if v["rid"]!=self.scope.rid||v["srv_id"]!=self.scope.server||v["name"]!=self.scope.name{return Err(Cause::ScopeChanged);}
        let now=self.started.checked_add(i64::try_from(self.at.elapsed().as_secs()).map_err(|_|Cause::ScopeChanged)?).ok_or(Cause::ScopeChanged)?;
        let bounds=self.bounds.inner.lock().map_err(|_|Cause::ScopeChanged)?;
        if crate::spending::server_day(now).ok()!=Some(self.scope.day)||bounds.absolute_expiry.is_some_and(|end|now>=i64::from(end))||bounds.epoch.is_some_and(|old|old!=epoch){return Err(Cause::ScopeChanged);}Ok(now)
    }
    pub(crate) fn check(&mut self,codec:&Codec,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64,refresh:bool,battle:bool)->Result<i64,Cause>{
        let projected=observe_clock_check!(self,self.projected(codec,nonce,role,epoch),"duel-projection",nonce,role,clock,epoch)?;
        // Actual retained Battle bounds are checked by the sole Actor before
        // this observation-only branch. It cannot select/revive a challenge.
        if battle{return observe_clock_check!(self,self.battle_observation(nonce,role,clock,epoch),"duel-battle-observation",nonce,role,clock,epoch);}
        if refresh{return Ok(projected);}
        let clock=observe_clock_check!(self,clock.filter(|c|c.recent_for(NativeClockUse::MutationPreparation)).ok_or(Cause::ScopeChanged),"duel-sample-absent-or-stale",nonce,role,clock,epoch)?;
        let continued=clock.observation(nonce)?.continue_from(&self.sample)?;
        self.scope.check(codec,nonce,role,Some(clock),epoch,&self.bounds)?;self.sample=continued;Ok(projected)
    }
    // A retained accepted battle may outlive nine seconds. It still consumes
    // every real new clock sample under the original day, earliest expiry,
    // NativeTime lineage and the original RunScope shared high water.
    fn battle_observation(&mut self,nonce:SessionNonce,role:Option<&Packet>,clock:Option<&NativeClock>,epoch:u64)->Result<i64,Cause>{
        let at=Instant::now();let role=role.ok_or(Cause::ScopeChanged)?;let native=clock.ok_or(Cause::ScopeChanged)?;
        if nonce!=self.scope.nonce||!native.valid(){return Err(Cause::ScopeChanged);}
        let continued=if native.sequence==self.sample.sequence{
            if native.time!=Some(self.sample.time)||native.at!=self.sample.at{return Err(Cause::ScopeChanged);}
            self.sample.clone()
        }else{native.observation(nonce)?.continue_from(&self.sample)?};
        let observed=continued.time_at(at)?;let native_base=continued.time;
        if native_base<self.scope.started||crate::spending::server_day(observed).ok()!=Some(self.scope.day){return Err(Cause::ScopeChanged);}
        let mut water=self.scope.high_water.lock().map_err(|_|Cause::ScopeChanged)?;
        let floor=water.time.checked_add(i64::try_from(at.checked_duration_since(water.at).ok_or(Cause::ScopeChanged)?.as_secs()).map_err(|_|Cause::ScopeChanged)?).ok_or(Cause::ScopeChanged)?;
        let sample_floor=if let Some(elapsed)=native.at.checked_duration_since(water.at){
            i64::try_from(elapsed.as_secs()).ok().and_then(|elapsed|water.time.checked_add(elapsed))
        }else{water.at.checked_duration_since(native.at).and_then(|elapsed|elapsed.as_secs().checked_add(u64::from(elapsed.subsec_nanos()!=0)))
            .and_then(|elapsed|i64::try_from(elapsed).ok()).and_then(|elapsed|water.time.checked_sub(elapsed))}.ok_or(Cause::ScopeChanged)?;
        if role.sequence<water.role_sequence||native.sequence<water.clock_sequence
            ||water.native_time.is_some_and(|old|native_base<old)
            ||native_base.checked_add(1).ok_or(Cause::ScopeChanged)?<sample_floor
            ||native.sequence>water.clock_sequence&&native_base==water.native_time.unwrap_or(self.scope.started)
                &&(water.native_time.is_some()||native.at>=water.at)
                &&native.at.checked_duration_since(water.native_at).ok_or(Cause::ScopeChanged)?>=Duration::from_secs(1){return Err(Cause::ScopeChanged);}
        let time=observed.max(floor);
        if crate::spending::server_day(time).ok()!=Some(self.scope.day){return Err(Cause::ScopeChanged);}
        let mut bounds=self.bounds.inner.lock().map_err(|_|Cause::ScopeChanged)?;
        if bounds.epoch.is_some_and(|old|old!=epoch){return Err(Cause::ScopeChanged);}
        if let Some(end)=bounds.absolute_expiry{
            let remaining=i64::from(end).checked_sub(native_base).filter(|remaining|*remaining>0).ok_or(Cause::ScopeChanged)?;
            let deadline=native.at.checked_add(Duration::from_secs(u64::try_from(remaining).map_err(|_|Cause::ScopeChanged)?)).ok_or(Cause::ScopeChanged)?;
            bounds.deadline=Some(bounds.deadline.map_or(deadline,|old|old.min(deadline)));
            if time>=i64::from(end){return Err(Cause::ScopeChanged);}
        }
        if bounds.deadline.is_some_and(|deadline|at>=deadline){return Err(Cause::ScopeChanged);}
        if time>floor{water.time=native_base;water.at=native.at;}
        if water.native_time.is_none_or(|old|native_base>old){water.native_time=Some(native_base);water.native_at=native.at;}
        water.role_sequence=role.sequence;water.clock_sequence=native.sequence;
        drop(bounds);drop(water);self.sample=continued;Ok(time)
    }
}
