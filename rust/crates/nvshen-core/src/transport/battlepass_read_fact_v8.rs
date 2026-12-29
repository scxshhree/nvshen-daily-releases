//! Retained actual owning observation, parsed again without minting a sender.
use super::*;
use crate::pass_receipt_model::{self as stored,Frame};
use crate::inventory::battlepass::receipt_record::ResourceRecord;
pub(crate) struct DailyPassReadFactV8{step:Arc<crate::daily_complete::DailyStep>,query:u16,frame:Frame,resources:ResourceRecord,role:Packet,at:i64,cursor:u64}
impl PassObservation{
    pub(crate) fn retain_daily_v8(&self,step:Arc<crate::daily_complete::DailyStep>,query:u16)->Result<DailyPassReadFactV8,String>{
        step.read_current(step.nonce())?;let native=self.state(query).map_err(|e|e.to_string())?;
        let value=DailyPassReadFactV8{step,query,frame:Frame::capture(Codec::bundled().map_err(|e|e.to_string())?,native.packet())?,resources:ResourceRecord::capture(self.native().resources()),role:self.context.role.clone(),at:self.server_time(),cursor:self.native().actor_cursor()};value.recheck_original()?;Ok(value)
    }
}
impl DailyPassReadFactV8{
    pub(crate) fn require_step(&self,step:&crate::daily_complete::DailyStep)->Result<(),String>{
        if !self.step.same(step)||step.key()!="battlepass"||self.frame.command!=self.query||self.frame.sequence==0||self.frame.sequence>=self.cursor{return Err(stored::invalid());}
        step.read_original(step.nonce())?;step.check_native_time(self.at)?;let codec=Codec::bundled().map_err(|e|e.to_string())?;
        let role=crate::economic_resources::complete_native_packet(codec,&self.role).map_err(|e|e.to_string())?;
        if self.role.command!=10301||role["rid"].as_u64()!=Some(u64::from(step.rid()))||role["srv_id"].as_str()!=Some(step.server())||role["name"].as_str()!=Some(step.role_name()){return Err(stored::invalid());}
        self.frame.validate(codec)?;self.resources.validate(codec)?;
        if self.resources.nonce_sha256!=format!("{:x}",Sha256::digest(format!("{:?}",step.nonce()).as_bytes())){return Err(stored::invalid());}
        let(rules,_)=stored::rules()?;crate::battlepass::State::parse(self.query,self.frame.data.clone(),&rules)?;Ok(())
    }
    pub(crate) fn recheck_original(&self)->Result<(),String>{self.require_step(&self.step)}
    pub(crate) fn recorded_at(&self)->i64{self.at}
    pub(crate) fn query(&self)->u16{self.query}
    pub(crate) fn ready_count(&self)->Result<usize,String>{
        self.recheck_original()?;let(rules,_)=stored::rules()?;let state=crate::battlepass::State::parse(self.query,self.frame.data.clone(),&rules)?;
        Ok(state.ready(&rules,u64::try_from(self.at).map_err(|_|stored::invalid())?)?.len())
    }
}
