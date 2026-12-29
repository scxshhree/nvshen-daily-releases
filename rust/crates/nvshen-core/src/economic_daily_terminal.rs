//! A retained original Permit after its actual terminal SQL commit. No DTO input.
use super::*;
use std::sync::Arc;
pub(crate) struct DailyEconomicTerminal{step:Arc<crate::daily_complete::DailyStep>,permit:Permit,state:State,after:String,resolutions:String}
impl Permit{
    pub(crate) fn into_daily_terminal(self,step:Arc<crate::daily_complete::DailyStep>)->Result<DailyEconomicTerminal,Error>{
        step.read_original(step.nonce()).map_err(|_|Error::Changed)?;
        let task=match &self.quote.action{Action::DonateCoin{..}|Action::DonationBox{..}=>"donate",_=>return Err(Error::Invalid)};
        if self.local!=Local::Finished||step.key()!=task||step.identity()!=self.journal.identity||step.rid()!=self.quote.role.rid||step.server()!=self.quote.role.server||step.day().ok()!=Some(self.quote.day){return Err(Error::Changed);}
        let(state,after,resolutions)=self.journal.database(|db|{
            let record=self.journal.records(db)?.into_iter().find(|row|row.id==self.id).ok_or(Error::Changed)?;
            if record.state.pending(){return Err(Error::Pending);}self.original(db,record.state)?;
            let(after,resolutions)=db.query_row("SELECT after_json,resolution_json FROM economic_actions WHERE id=? AND identity=?",params![self.id,self.journal.identity],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).map_err(|_|Error::Storage)?;
            Ok((record.state,after,resolutions))
        })?;
        Ok(DailyEconomicTerminal{step,permit:self,state,after,resolutions})
    }
}
impl DailyEconomicTerminal{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step){return Err("Foreign DAILY economic terminal".into());}step.read_original(step.nonce())?;
        self.permit.journal.database(|db|{
            self.permit.original(db,self.state)?;
            let current=db.query_row("SELECT after_json,resolution_json FROM economic_actions WHERE id=? AND identity=?",params![self.permit.id,self.permit.journal.identity],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).map_err(|_|Error::Storage)?;
            if current!=(self.after.clone(),self.resolutions.clone()){return Err(Error::Changed);}Ok(())
        }).map_err(|e|e.to_string())
    }
    pub(crate) fn confirmed(&self)->bool{self.state==State::Confirmed}
    pub(crate) fn rejected(&self)->bool{self.state==State::Rejected}
}
