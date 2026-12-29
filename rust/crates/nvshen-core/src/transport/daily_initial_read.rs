//! Fixed read-only 10400 for the actual V8 step. It cannot carry a caller
//! command/body/effect, and does not relax ordinary guarded mutation requests.
use super::*;
use crate::daily_complete::DailyStep;
fn initial_before(cause:Cause)->TerminalFailure{let failure=Failure::from(cause);TerminalFailure{error:Error::before(cause),reason:failure.reason(),wire_fault:failure.wire_fault}}
pub(super) struct InitialMessage{step:Arc<DailyStep>,guard:SendGuard,cancel:CancellationToken,reply:oneshot::Sender<Result<Packet,Error>>}
impl InitialMessage{pub(super) fn disconnected(self){let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
impl Session{
    pub(crate) async fn read_complete_daily_initial(&self,step:Arc<DailyStep>,cancel:&CancellationToken)->Result<Packet,Error>{
        step.read_current(self.scope_nonce()).map_err(|_|Error::before(Cause::ScopeChanged))?;
        let guard=step.prepare_read_observation(self,cancel).await.map_err(|_|Error::before(Cause::ScopeChanged))?;
        let(reply,received)=oneshot::channel();
        tokio::select!{biased;_ = cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            sent=self.messages.send(Message::DailyInitial(Box::new(InitialMessage{step,guard,cancel:cancel.clone(),reply})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,}
        received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::ReadOnly)))
    }
}
impl Actor{
    pub(super) async fn daily_initial_message(&mut self,message:InitialMessage)->bool{
        let InitialMessage{step,guard,cancel,reply}=message;
        let spec=RequestSpec{command:10400,expected:10400,effect:Effect::ReadOnly,timeout:Duration::from_secs(8)};
        let mut entered=false;let work=async{
            if cancel.is_cancelled()||self.stop.is_cancelled()||reply.is_closed(){return Err(initial_before(Cause::Cancelled));}
            self.trace.begin(ClosePhase::Request,CloseStage::Draining);
            self.drain_scope_input().map_err(|failure|TerminalFailure{error:Error::before(failure.cause),reason:failure.reason(),wire_fault:failure.wire_fault})?;
            step.read_current(self.session_nonce).map_err(|_|initial_before(Cause::ScopeChanged))?;
            guard.recheck(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst)).map_err(initial_before)?;
            let permit=step.account_read_permit().map_err(|_|initial_before(Cause::ScopeChanged))?;
            let body=self.codec.encode(10400,&json!({})).map_err(|_|initial_before(Cause::InvalidPacket))?;
            let stop=self.stop.clone();entered=true;
            let packet=tokio::select!{biased;
                _=stop.cancelled()=>Err(TerminalFailure::cancelled(self.diagnostic.stop_reason(),Effect::ReadOnly)),
                _=cancel.cancelled()=>Err(TerminalFailure::cancelled(CloseReason::RequestCancelled,Effect::ReadOnly)),
                response=tokio::time::timeout(spec.timeout,self.perform_with_account_permit(10400,&body,10400,None,Some(permit)))=>match response{
                    Ok(Ok(packet))=>Ok(packet),Ok(Err(failure))=>Err(TerminalFailure::after(failure,Effect::ReadOnly)),Err(_)=>Err(TerminalFailure::timeout(Effect::ReadOnly)),
                },
            }?;
            self.drain_scope_input().map_err(|failure|TerminalFailure::after(failure,Effect::ReadOnly))?;
            step.read_current(self.session_nonce).map_err(|_|TerminalFailure::after(Failure::from(Cause::ScopeChanged),Effect::ReadOnly))?;
            crate::economic_resources::complete_native_packet(&self.codec,&packet).map_err(|_|TerminalFailure::after(Failure::from(Cause::InvalidPacket),Effect::ReadOnly))?;
            // Keep the original 10400 reply; only renew the clock used to validate it.
            if self.native_clock.as_ref().is_some_and(|clock| clock.valid() && !clock.recent()) {
                self.observe_native_clock(&cancel).await.map_err(|error|TerminalFailure::after(Failure::from(error.cause),Effect::ReadOnly))?;
                step.read_current(self.session_nonce).map_err(|_|TerminalFailure::after(Failure::from(Cause::ScopeChanged),Effect::ReadOnly))?;
            }
            guard.recheck(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst)).map_err(|cause|TerminalFailure::after(Failure::from(cause),Effect::ReadOnly))?;
            Ok::<_,TerminalFailure>(packet)
        }.await;
        let fatal=entered&&work.is_err()||work.as_ref().is_err_and(|failure|matches!(failure.error.cause,Cause::InvalidPacket|Cause::Disconnected));
        let result=if fatal{self.terminal_result(ClosePhase::Request,spec,work)}else{work.map_err(|failure|failure.error)};
        let _=reply.send(result);fatal
    }
}
