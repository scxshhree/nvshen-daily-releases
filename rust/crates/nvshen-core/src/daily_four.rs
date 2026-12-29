//! Private terminals emitted by four existing native producers.
use crate::daily_complete::{DailyStep,StepDisposition};
pub(crate) const KEYS:&[&str]=&["date","tower","stonedun","fastcombat"];
pub(crate) fn tower_options(value:&serde_json::Value)->Result<crate::tower::TowerOptions,String>{crate::tower::TowerOptions::parse(Some(value)).map_err(|e|e.to_string())}

pub(crate) enum Facts{
    Tower(crate::tower::engine::DailyTowerFacts),
    Quick(crate::transport::quickbattle::DailyQuickFacts),
    Date(crate::free_rewards::hotel_date::DailyDateFacts),
    Stone(crate::transport::stonedun_native_read::action::looping::daily::DailyStoneFacts),
    Before(crate::login::service::complete_four::BeforeFacts),
}
impl Facts{
    pub(crate) fn require_step(&self,step:&DailyStep)->Result<(),String>{match self{Self::Tower(f)=>f.require_step(step),Self::Quick(f)=>f.require_step(step),Self::Date(f)=>f.require_step(step),Self::Stone(f)=>f.require_step(step),Self::Before(f)=>f.require_step(step)}}
    pub(crate) fn recheck_original(&self)->Result<(),String>{match self{Self::Tower(f)=>f.recheck_original(),Self::Quick(f)=>f.recheck_original(),Self::Date(f)=>f.recheck_original(),Self::Stone(f)=>f.recheck_original(),Self::Before(f)=>f.recheck_original()}}
    pub(crate) fn recorded_at(&self)->i64{match self{Self::Tower(f)=>f.recorded_at(),Self::Quick(f)=>f.recorded_at(),Self::Date(f)=>f.recorded_at(),Self::Stone(f)=>f.recorded_at(),Self::Before(f)=>f.recorded_at()}}
    pub(crate) fn outcome(&self)->StepDisposition{match self{Self::Tower(f)=>f.outcome(),Self::Quick(f)=>f.outcome(),Self::Date(f)=>f.outcome(),Self::Stone(f)=>f.outcome(),Self::Before(_)=>StepDisposition::ReadFailed}}
    pub(crate) fn remaining(&self)->u32{u32::from(!matches!(self.outcome(),StepDisposition::Confirmed|StepDisposition::AlreadySatisfied|StepDisposition::ConfiguredNoAction|StepDisposition::Preview))}
    pub(crate) fn tail_may_continue(&self)->bool{match self{Self::Tower(f)=>f.tail_may_continue(),Self::Quick(f)=>f.tail_may_continue(),Self::Date(f)=>f.tail_may_continue(),Self::Stone(f)=>f.tail_may_continue(),Self::Before(_)=>true}}
}
