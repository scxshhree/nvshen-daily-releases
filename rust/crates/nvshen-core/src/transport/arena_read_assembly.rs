//! Only the original Actor may close this fixed read sequence.
use super::*;

pub(super) const READS235:[u16;10]=[1199,10300,20030,20200,20208,20201,20222,10400,10500,1199];
pub(super) const ASSEMBLY235:&str="arena_fixed_reads_v1";

pub(super) struct ReadAssembly235 {next:usize}
impl ReadAssembly235 {
    pub(super) fn new()->Self {Self {next:0}}
    pub(super) fn complete(&self)->bool {self.next==READS235.len()}
    pub(super) fn fast(&self,command:u16)->Result<bool,Cause> {
        if READS235.get(self.next)!=Some(&command) {return Err(Cause::ScopeChanged);}
        // Both clocks, the incremental opponent list and the unframed bag retain
        // their original250ms collection windows. Only unique fixed replies close early.
        Ok(matches!(command,10300|20030|20200|20208|20222|10400))
    }
    pub(super) fn finish(&mut self,command:u16)->Result<(),Cause> {
        self.fast(command)?;self.next+=1;Ok(())
    }
    pub(super) fn packet(&self,query:Option<&Query235>,packet:&Packet)->Result<(),Cause> {
        if self.complete()||packet.command==10102 {return Err(Cause::ScopeChanged);}
        let owner=match packet.command {
            10301|10302=>Some(10300),10504=>Some(10500),
            1199|20030|20060|20200|20208|20201|20222|10400|10500=>Some(packet.command),
            _=>None,
        };
        let Some(owner)=owner else{return Ok(());};
        let query=query.filter(|query|query.command==owner&&query.written&&packet.sequence>query.floor)
            .ok_or(Cause::ScopeChanged)?;
        if READS235.get(self.next)!=Some(&owner) {return Err(Cause::ScopeChanged);}
        if packet.command==10504&&!query.replies.iter().any(|packet|packet.command==10500) {
            return Err(Cause::ScopeChanged);
        }
        Ok(())
    }
}

impl Actor {
    pub(super) async fn arena235_clock_turn(&mut self)->Result<(),Cause> {
        #[cfg(all(test,windows))] let deep_deadline_r1_clock_turn=crate::transport::arena235::cost235_test("phase.clock-turn");
        let invocation=self.arena235.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        if invocation.recheck_only || invocation.admission.daily_owner315().is_some() {
            self.arena235_check(false,true,false).inspect_err(|e|eprintln!("arena pre-clock guard {e:?}"))?;
            self.wait_daily_clock(sampled,invocation.admission.deadline()?,&invocation.cancel).await
                .inspect_err(|e|eprintln!("arena pre-clock drain {e:?}"))?;
            return self.arena235_check(false,true,true).inspect_err(|e|eprintln!("arena post-clock guard {e:?}, frames {:?}",
                self.arena235.as_ref().map(|s|s.frames.iter().rev().take(6).map(|p|p.command).collect::<Vec<_>>())));
        }
        // Preserve original sample/lineage. The existing equal-time plateau
        // guard can then distinguish an old1199 duplicate from this next reply.
        let until=(sampled+Duration::from_secs(1)).min(invocation.admission.deadline()?);
        while Instant::now()<until {
            self.arena235_check(false,true,true)?;
            tokio::select! {biased;
                _=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=self.stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(until.min(Instant::now()+Duration::from_millis(100)))=>{},
            }
        }
        self.arena235_check(false,true,true)
    }
}
