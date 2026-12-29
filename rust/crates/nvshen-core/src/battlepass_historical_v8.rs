//! Owning original old receipt custody for the precise zero-task-I/O exception.
use super::*;
pub(crate) struct HistoricalPassFenceV8{step:Arc<crate::daily_complete::DailyStep>,guard:PassGuard,at:i64}
impl HistoricalPassFenceV8{
    pub(crate) fn capture(step:Arc<crate::daily_complete::DailyStep>,folder:&Path)->Result<Option<Self>>{
        if step.key()!="battlepass"{return Err(error());}step.read_current(step.nonce())?;
        let guard=PassGuard::acquire(folder,step.identity(),step.rid(),step.server(),Mode::Preview,Entry::Canonical)?;
        if guard.receipt.pending.is_none(){return Ok(None);}
        let at=step.started_at();let value=Self{step,guard,at};value.require_step(&value.step)?;Ok(Some(value))
    }
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<()>{
        if !self.step.same(step)||step.key()!="battlepass"||self.guard.mode!=Mode::Preview||self.guard.receipt.pending.is_none()||self.guard.receipt.role!=(step.rid(),step.server().into()){return Err(error());}
        step.read_original(step.nonce())?;step.check_native_time(self.at)?;self.guard.check()
    }
    pub(crate) fn recheck_original(&self)->Result<()>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn summary(&self)->crate::free_rewards::ResultSummary{
        crate::free_rewards::ResultSummary{task:"battlepass",kind:crate::free_rewards::Kind::Failed,done:0,remaining_rewards:0,detail:"初級戰令存在原历史未确认操作，本任务未查询、购买或重领；独立后续免费尾链保留".into(),evidence:vec![self.guard.evidence()],observations:vec![]}
    }
}
