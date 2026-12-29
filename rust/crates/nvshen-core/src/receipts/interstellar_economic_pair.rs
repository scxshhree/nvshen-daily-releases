//! Original free owner and full economic exclusion share one final Connection.
use super::*;
pub(crate) struct FreeEconomicPair{fence:std::sync::Arc<EconomicFence>,pair:crate::settings::InterstellarCrossLock}
impl EconomicFence{
    pub(in crate::receipts) fn interstellar_pair(self:&std::sync::Arc<Self>,free:&Path)->Result<FreeEconomicPair,String>{
        self.current()?;
        let origin=crate::settings::InterstellarCrossOrigin::capture(self.custody.path(),free)?;
        let pair=origin.lock()?;
        self.custody.ensure_present()?;pair.adopt_economic_after_original_create(&self.custody)?;
        self.current()?;let value=FreeEconomicPair{fence:self.clone(),pair};value.pair.current()?;Ok(value)
    }
}
impl FreeEconomicPair{
    pub(in crate::receipts) fn attach(&self,db:&Connection)->Result<(),String>{
        if !self.pair.attach(db,false)?{return Err(error());}self.pair.current()
    }
    pub(in crate::receipts) fn current(&self,db:&Connection)->Result<(),String>{
        self.pair.current()?;self.fence.current()?;
        for role in &self.fence.roles{
            crate::economic::helper::check_interstellar_attached_role(db,role).map_err(|error|error.to_string())?;
            crate::economic::blackshop::check_interstellar_attached_role(db,role).map_err(|error|error.to_string())?;
            crate::economic::interstellar::check_attached_role(db,role).map_err(|error|error.to_string())?;
        }
        self.fence.current()?;self.pair.current()
    }
    pub(in crate::receipts) fn remaining(&self)->Result<Duration,String>{self.pair.remaining_sql()}
}
