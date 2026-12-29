//! Scope-bound read tracing attaches to the existing Actor, never to a new socket.
use super::*;
use crate::login::service::festivalclaim_scope::StageScope;
pub(in crate::transport) struct Begin{scope:StageScope,end:bool,reply:oneshot::Sender<Result<(),Error>>}
impl Begin{pub(in crate::transport) fn disconnected(self){let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
impl Session{
    pub(crate) async fn begin_composite_trace(&self,scope:StageScope,cancel:&CancellationToken)->Result<(),String>{
        scope.current(self)?;let(reply,receive)=oneshot::channel();tokio::select!{biased;
            _=cancel.cancelled()=>return Err("原活动总领奖已停止".into()),
            sent=self.messages.send(Message::CompositeTrace(Box::new(Begin{scope,end:false,reply})))=>sent.map_err(|_|"原活动Actor不可用")?,}
        receive.await.map_err(|_|"原活动历史接线未完成")?.map_err(|error|error.to_string())
    }
    pub(crate) async fn finish_composite_trace(&self,scope:StageScope)->Result<(),String>{
        scope.original()?;let(reply,receive)=oneshot::channel();self.messages.send(Message::CompositeTrace(Box::new(Begin{scope,end:true,reply}))).await.map_err(|_|"原活动Actor不可用")?;
        receive.await.map_err(|_|"原活动历史结束未完成")?.map_err(|error|error.to_string())
    }
}
impl Actor{
    pub(in crate::transport) fn composite_trace_message(&mut self,message:Begin){
        let result=(||{
            if message.end{
                message.scope.original().map_err(|_|Cause::ScopeChanged)?;
                if !message.scope.reported()||self.festivalclaim_send.is_some()||self.festivalclaim_stage.as_ref().is_none_or(|old|!old.same(&message.scope)){return Err(Cause::ScopeChanged);}
                self.festivalclaim_stage=None;return Ok(());
            }
            message.scope.current_owner().map_err(|_|Cause::ScopeChanged)?;
            if self.bossrealm.is_some()||self.endless2.is_some()||self.festivalclaim_stage.as_ref().is_some_and(|stage|!stage.reported())||self.festivalclaim_send.is_some(){return Err(Cause::ScopeChanged);}
            self.drain_scope_input().map_err(|error|error.cause)?;if !self.buffer.is_empty(){return Err(Cause::ScopeChanged);}
            message.scope.check_actor_clock(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),false)?;
            let holiday=self.pass_read.festivalclaim_holiday(self.session_nonce,self.sequence)?;message.scope.actor_begin(&self.codec,&holiday,self.sequence).map_err(|_|Cause::ScopeChanged)?;self.festivalclaim_stage=Some(message.scope.clone());Ok::<(),Cause>(())
        })();let _=message.reply.send(result.map_err(Error::before));
    }
}
