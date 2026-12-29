//! Read windows owned by the original composite scope on the sole Actor.
use super::*;
use crate::login::service::festivalclaim_scope::StageScope;
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
/// Only the actual Actor creates this at successful quiet-completed return.
#[derive(Clone,Debug)]
pub(crate) struct CompletedReadWindow{command:u16,floor:u64,through:u64,packets:Vec<Packet>,owner:Arc<()>,claimed:Arc<AtomicBool>}
impl CompletedReadWindow{
    pub(crate) fn command(&self)->u16{self.command}pub(crate) fn floor(&self)->u64{self.floor}pub(crate) fn through(&self)->u64{self.through}pub(crate) fn packets(&self)->&[Packet]{&self.packets}
    pub(crate) fn evidence(&self)->Value{serde_json::json!({"command":self.command,"floor":self.floor,"through":self.through,"packets":self.packets.iter().map(|packet|serde_json::json!({"sequence":packet.sequence,"command":packet.command,"body":packet.body.as_ref(),"data":packet.data})).collect::<Vec<_>>()})}
    pub(crate) fn require(&self,history:&[Packet])->Result<(),String>{
        if self.floor>=self.through||self.packets.is_empty()||self.packets.iter().any(|p|p.sequence<=self.floor||p.sequence>self.through){return Err("原完整collection窗口无效".into());}
        let actual=history.iter().filter(|packet|self.floor<packet.sequence&&packet.sequence<=self.through).collect::<Vec<_>>();
        if u64::try_from(actual.len()).ok()!=Some(self.through-self.floor)||actual.iter().enumerate().any(|(index,packet)|packet.sequence!=self.floor+1+index as u64){return Err("原collection尾部历史缺失或不连续".into());}
        let required=if self.command==10300{vec![10301,10302]}else{vec![self.command]};
        if required.iter().any(|command|self.packets.iter().filter(|packet|packet.command==*command).count()!=1){return Err("原collection唯一选中回包不符".into());}
        if self.packets.iter().any(|packet|!required.contains(&packet.command)&&!matches!((self.command,packet.command),(10500,10504)|(10501,10505))){return Err("原collection选中回包类型变化".into());}
        for packet in &self.packets{if history.iter().filter(|p|p.sequence==packet.sequence&&p.command==packet.command&&p.body==packet.body&&p.data==packet.data).count()!=1{return Err("原collection回包不属于同一实际历史".into());}}Ok(())
    }
    pub(crate) fn require_scope(&self,scope:&StageScope)->Result<(),String>{
        if !Arc::ptr_eq(&self.owner,&scope.collection_identity()?){return Err("外来活动完成collection窗口".into());}Ok(())
    }
    pub(crate) fn claim_inventory(&self,scope:&StageScope)->Result<(),String>{
        self.require_scope(scope)?;self.claimed.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|"原collection窗口已用于资源捕获".to_owned())?;Ok(())
    }
    pub(crate) fn same(&self,other:&Self)->bool{Arc::ptr_eq(&self.claimed,&other.claimed)&&Arc::ptr_eq(&self.owner,&other.owner)&&self.command==other.command&&self.floor==other.floor&&self.through==other.through&&self.packets.len()==other.packets.len()&&self.packets.iter().zip(&other.packets).all(|(a,b)|a.sequence==b.sequence&&a.command==b.command&&a.body==b.body&&a.data==b.data)}
}
pub(in crate::transport) struct CompositeRead{
    scope:StageScope,command:u16,body:Vec<u8>,cancel:CancellationToken,live:Arc<AtomicBool>,reply:oneshot::Sender<Result<Option<CompletedReadWindow>,Error>>,
}
impl CompositeRead{pub(in crate::transport) fn disconnected(self){let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct ReadCaller(Arc<AtomicBool>);
impl Drop for ReadCaller{fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
impl Session{
    pub(crate) async fn composite_read(&self,scope:StageScope,command:u16,values:&Value,cancel:&CancellationToken)->Result<Vec<Packet>,Error>{
        Ok(self.composite_read_result(scope,command,values,cancel).await?.map(|window|window.packets).unwrap_or_default())
    }
    pub(crate) async fn composite_collection(&self,scope:StageScope,command:u16,values:&Value,cancel:&CancellationToken)->Result<CompletedReadWindow,Error>{
        self.composite_read_result(scope,command,values,cancel).await?.ok_or_else(||Error::after(Cause::ScopeChanged,Effect::ReadOnly))
    }
    async fn composite_read_result(&self,scope:StageScope,command:u16,values:&Value,cancel:&CancellationToken)->Result<Option<CompletedReadWindow>,Error>{
        super::festivalclaim_wire::observed("read-session-stage-current",scope.current(self)).map_err(|_|Error::before(Cause::ScopeChanged))?;super::festivalclaim_wire::observed("read-session-allow",scope.allow_read(command,values)).map_err(|_|Error::before(Cause::ScopeChanged))?;
        let codec=Codec::bundled().map_err(|_|Error::before(Cause::InvalidPacket))?;let body=codec.encode(command,values).map_err(|_|Error::before(Cause::InvalidPacket))?;
        let live=Arc::new(AtomicBool::new(true));let _caller=ReadCaller(live.clone());let(reply,receive)=oneshot::channel();
        tokio::select!{biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::CompositeRead(Box::new(CompositeRead{scope,command,body,cancel:cancel.clone(),live,reply})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }receive.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::ReadOnly)))
    }
}
impl Actor{
    fn composite_read_current(&self,input:&CompositeRead)->Result<(),Cause>{
        if input.cancel.is_cancelled()||self.stop.is_cancelled()||!input.live.load(Ordering::SeqCst){return Err(Cause::Cancelled);}
        // check_actor_clock begins with this same scope's current_owner check.
        // check_actor_role below retains the final current check in this call.
        super::festivalclaim_wire::observed("read-actor-clock",input.scope.check_actor_clock(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),input.command==1199))?;
        let packet=self.latest_role.as_ref().ok_or(Cause::ScopeChanged)?;
        let role=super::festivalclaim_wire::observed("read-actor-role-packet",crate::economic_resources::complete_native_packet(&self.codec,packet)).map_err(|_|Cause::InvalidPacket)?;
        let rid=role["rid"].as_u64().and_then(|rid|u32::try_from(rid).ok()).ok_or(Cause::InvalidPacket)?;
        super::festivalclaim_wire::observed("read-actor-role",input.scope.check_actor_role(self.session_nonce,rid,role["srv_id"].as_str().ok_or(Cause::InvalidPacket)?,role["name"].as_str().ok_or(Cause::InvalidPacket)?)).map_err(|_|Cause::ScopeChanged)
    }
    async fn composite_read_owned(&mut self,input:&CompositeRead)->Result<Option<CompletedReadWindow>,Cause>{
        #[cfg(all(test,windows))]if input.command==1199{crate::receipts::festivalclaim::test_hooks::credit_actual_read_nonce(&mut self.session_nonce);}
        self.composite_read_current(input)?;
        if self.bossrealm.is_some()||self.endless2.is_some()||self.stonedun_battle.is_active()||self.stargod_send.is_some()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.festivalclaim_pass_active()||self.recruit_action.is_some()||self.recruit_cleanup.is_some()||self.arena235.is_some()||self.guildboss.is_some()||self.usegift.is_some()||self.guildbox.is_some()||self.story_sweep.is_some()||self.festivalclaim_send.is_some(){return super::festivalclaim_wire::observed("read-other-active-owner",Err(Cause::ScopeChanged));}
        super::festivalclaim_wire::observed("read-drain",self.drain_scope_input().map_err(|error|error.cause))?;if !self.buffer.is_empty(){return super::festivalclaim_wire::observed("read-initial-partial-buffer",Err(Cause::ScopeChanged));}
        let pinned=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;
        if self.codec.schema.send.get(&input.command.to_string())!=pinned.schema.send.get(&input.command.to_string())||self.codec.schema.recv.get(&input.command.to_string())!=pinned.schema.recv.get(&input.command.to_string()){return super::festivalclaim_wire::observed("read-pinned-schema",Err(Cause::InvalidPacket));}
        let floor=self.sequence;let began=Instant::now();let end=began+if input.command==16603{Duration::from_millis(2500)}else{Duration::from_secs(6)};
        let stop=self.stop.clone();tokio::select!{biased;
            _=input.cancel.cancelled()=>return Err(Cause::Cancelled),
            _=stop.cancelled()=>return Err(Cause::Disconnected),
            sent=tokio::time::timeout_at(end,self.send(input.command,&input.body))=>sent.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?,
        }
        let required=if input.command==10300{vec![10301,10302]}else{vec![input.command]};let mut packets=Vec::<Packet>::new();let mut quiet=None;
        loop{
            self.composite_read_current(input)?;let ready=required.iter().all(|command|packets.iter().any(|packet|packet.command==*command));
            let completed=ready&&self.buffer.is_empty()&&quiet.is_some_and(|at:Instant|Instant::now()>=at+Duration::from_millis(250)&&at+Duration::from_millis(250)<=end);
            if completed||Instant::now()>=end{
                let previous=self.sequence;super::festivalclaim_wire::observed("read-drain",self.drain_scope_input().map_err(|error|error.cause))?;
                if self.sequence!=previous||!self.buffer.is_empty(){return super::festivalclaim_wire::observed("read-completed-tail",Err(Cause::ScopeChanged));}self.composite_read_current(input)?;
                if completed{
                    // Only the pending 1199 read may cross the old sample age.
                    // Consume its actual reply before returning: another read
                    // must never replace invalid time or restart its lineage.
                    if input.command==1199{super::festivalclaim_wire::observed("read-clock-reply",input.scope.check_actor_clock(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),false))?;}
                    let window=CompletedReadWindow{command:input.command,floor,through:self.sequence,packets,owner:super::festivalclaim_wire::observed("read-window-identity",input.scope.collection_identity()).map_err(|_|Cause::ScopeChanged)?,claimed:Arc::new(AtomicBool::new(false))};super::festivalclaim_wire::observed("read-window-complete",input.scope.actor_complete_read(window.clone())).map_err(|_|Cause::ScopeChanged)?;return Ok(Some(window));}
                // Only this original 2.5s generic-detail read can finish as a
                // complete absence. No partial frame/failure/cancellation may
                // become an empty page or a second mutation.
                if input.command==16603&&packets.is_empty(){return Ok(None);}return super::festivalclaim_wire::observed("read-incomplete-window-timeout",Err(Cause::Timeout));
            }
            let due=quiet.map_or(end,|at|at+Duration::from_millis(250)).min(end);let counter=self.stonedun_reads.input_counter();
            tokio::select!{biased;
                _=input.cancel.cancelled()=>return Err(Cause::Cancelled),
                _=stop.cancelled()=>return Err(Cause::Disconnected),
                _=tokio::time::sleep_until(due)=>{},
                received=self.read_actor_observed_packet(&counter)=>{
                    let packet=super::festivalclaim_wire::observed("read-socket-packet",received.map_err(|error|error.cause))?;
                    super::festivalclaim_wire::observed("read-complete-packet",crate::economic_resources::complete_native_packet(&self.codec,&packet)).map_err(|_|Cause::InvalidPacket)?;
                    super::festivalclaim_wire::observed("read-remember-packet",self.remember(packet.clone()).map_err(|error|error.cause))?;
                    let supplement=matches!((input.command,packet.command),(10500,10504)|(10501,10505));
                    if required.contains(&packet.command)||supplement{
                        if !supplement&&packets.iter().any(|old|old.command==packet.command)||supplement&&!packets.iter().any(|old|old.command==input.command){return super::festivalclaim_wire::observed("read-duplicate-or-supplement",Err(Cause::ScopeChanged));}
                        if input.command==16603{let bid=match input.scope.stage().route{crate::festivalclaim::Route::Generic{bid}=>bid,_=>return Err(Cause::ScopeChanged)};
                            if packet.data.as_ref().and_then(|data|data.get("bid")).and_then(Value::as_u64)!=Some(u64::from(bid)){return Err(Cause::ScopeChanged);}}
                        packets.push(packet);
                    }
                    if required.iter().all(|command|packets.iter().any(|packet|packet.command==*command)){quiet=Some(Instant::now());}
                },
            }
        }
    }
    pub(in crate::transport) async fn composite_read_message(&mut self,input:CompositeRead)->bool{
        let result=self.composite_read_owned(&input).await;
        #[cfg(all(test,windows))]
        if let Err(error)=&result{eprintln!("[festivalclaim-read-refusal] point=actual-owned-result rid={} command={} cursor={} error={:?}",input.scope.admission().role().rid,input.command,self.sequence,error);}
        let failed=result.is_err();
        let _=input.reply.send(result.map_err(|cause|Error::after(cause,Effect::ReadOnly)));failed
    }
}
