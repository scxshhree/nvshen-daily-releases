//! The existing Actor checks this started DAILY owner at every wire edge.
use super::*;
use crate::daily_complete::DailyStep;
pub(in crate::transport) enum Parent{Daily(Arc<DailyStep>),Gold(Arc<crate::login::service::periodic_gold::Scope>)}
pub(in crate::transport) struct Input{pub(in crate::transport) step:Option<Parent>,pub(in crate::transport) reply:oneshot::Sender<Result<(),Error>>}
impl Session{
    pub(crate) async fn complete_four_scope(&self,step:Option<Arc<DailyStep>>)->Result<(),Error>{
        if let Some(step)=&step{step.read_current(self.scope_nonce()).map_err(|_|Error::before(Cause::ScopeChanged))?;}
        let(reply,received)=oneshot::channel();self.messages.send(Message::CompleteFourScope(Box::new(Input{step:step.map(Parent::Daily),reply}))).await.map_err(|_|Error::before(Cause::Disconnected))?;
        received.await.unwrap_or_else(|_|Err(Error::before(Cause::Disconnected)))
    }
    pub(crate) async fn periodic_gold_scope(&self,scope:Option<Arc<crate::login::service::periodic_gold::Scope>>)->Result<(),Error>{if let Some(scope)=&scope{scope.current().map_err(|_|Error::before(Cause::ScopeChanged))?;if scope.nonce()!=self.scope_nonce(){return Err(Error::before(Cause::ScopeChanged));}}let(reply,received)=oneshot::channel();self.messages.send(Message::CompleteFourScope(Box::new(Input{step:scope.map(Parent::Gold),reply}))).await.map_err(|_|Error::before(Cause::Disconnected))?;received.await.unwrap_or_else(|_|Err(Error::before(Cause::Disconnected)))}
}
impl Actor{
    pub(in crate::transport) fn complete_four_scope_message(&mut self,input:Input){
        let result=if input.step.is_some()&&self.complete_four_scope.is_some(){Err(Error::before(Cause::ScopeChanged))}else{self.complete_four_scope=input.step;Ok(())};let _=input.reply.send(result);
    }
    pub(in crate::transport) fn complete_four_before_send(&self)->Result<(),Failure>{
        if let Some(Parent::Gold(scope))=&self.complete_four_scope{scope.check_actor(self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref()).map_err(Failure::from)?;}
        if let Some(Parent::Daily(step))=&self.complete_four_scope{
            step.read_current(self.session_nonce).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            let packet=self.latest_role.as_ref().ok_or(Cause::ScopeChanged)?;
            let role=crate::economic_resources::complete_native_packet(&self.codec,packet).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            step.check_actor_role(self.session_nonce,role["rid"].as_u64().and_then(|v|u32::try_from(v).ok()).ok_or(Cause::ScopeChanged)?,role["srv_id"].as_str().ok_or(Cause::ScopeChanged)?,role["name"].as_str().ok_or(Cause::ScopeChanged)?,false).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            if let Some(now)=self.native_clock.as_ref().and_then(|clock|clock.server_time()){step.check_native_time(now).map_err(|_|Failure::from(Cause::ScopeChanged))?;}
        }Ok(())
    }
}
