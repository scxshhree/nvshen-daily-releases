//! Sole original Actor owns all reads, battle controls and durable mutations.
use super::*;
use crate::{crossladder as domain,login::service::crossladder::CrossladderAdmission,economic::{Journal,crossladder::Permit},settings::recruit::DeferredJournalCustody};
use std::{sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}},path::Path};
use serde_json::{json,Value};
macro_rules! ladder_observed {
    ($point:literal, $result:expr) => {{
        let result = $result;
        #[cfg(test)]
        if let Err(error) = &result {
            eprintln!("[crossladder-refusal] point={} error={error:?}", $point);
        }
        result
    }};
}
struct Invocation{admission:CrossladderAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,run:uuid::Uuid,journal:DeferredJournalCustody}
impl Invocation{fn current(&self)->Result<(),String>{if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst){return Err(domain::bad());}self.admission.current()?;self.journal.current()?;Ok(())}}
struct Attempt{invocation:Arc<Invocation>,id:uuid::Uuid,before:domain::Snapshot,plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,selected:Instant,wire:AtomicU8}
#[derive(Clone)]pub(crate) struct Owner(Arc<Attempt>);
impl Owner{
    pub(crate) fn admission(&self)->&CrossladderAdmission{&self.0.invocation.admission}
    pub(crate) fn current(&self)->Result<(),String>{self.0.invocation.current()}
    pub(crate) fn original(&self)->Result<(),String>{self.admission().original()?;self.0.invocation.journal.original()}
    pub(crate) fn reward_lease(&self)->Result<crate::receipts::helper_boundary::FreeLease,String>{self.admission().reward_lease(&self.0.invocation.journal)}
    pub(crate) fn never_entered(&self)->Result<(),String>{self.original()?;if self.0.wire.load(Ordering::SeqCst)>1{return Err(domain::bad());}Ok(())}
    pub(crate) fn id(&self)->uuid::Uuid{self.0.id}pub(crate) fn run(&self)->uuid::Uuid{self.0.invocation.run}
    pub(crate) fn before(&self)->&domain::Snapshot{&self.0.before}pub(crate) fn plan(&self)->&domain::Plan{&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet]{&self.0.packets}pub(crate) fn reads(&self)->&[domain::Read]{&self.0.reads}
    pub(crate) fn path(&self)->&Path{self.0.invocation.journal.path()}
}
#[cfg(all(test,windows))]thread_local!{static PARTIAL:std::cell::Cell<Option<u16>>=const{std::cell::Cell::new(None)};}
#[cfg(all(test,windows))]pub(crate) fn partial_next(command:u16){assert!([24303].contains(&command));PARTIAL.with(|s|assert!(s.replace(Some(command)).is_none()));}
#[cfg(all(test,windows))]pub(in crate::transport) fn take_partial(command:u16,wire:&[u8])->Option<usize>{PARTIAL.with(|s|if s.get()==Some(command){s.set(None);let first=u32::from_be_bytes(wire[..4].try_into().unwrap())as usize;let offset=if u16::from_be_bytes(wire[4..6].try_into().unwrap())==1197{first+4}else{0};let end=offset+7;assert!(end<wire.len());Some(end)}else{None})}
#[cfg(all(test,windows))]thread_local!{static BATTLE_CLOCKS:std::cell::RefCell<Vec<(u64,u16,Value)>>=const{std::cell::RefCell::new(Vec::new())};}
#[cfg(all(test,windows))]pub(crate) fn take_battle_clocks()->Vec<(u64,u16,Value)>{BATTLE_CLOCKS.with(|slot|std::mem::take(&mut *slot.borrow_mut()))}
#[cfg(all(test,windows))]type Hook=(&'static str,Box<dyn FnOnce(&Owner)>);
#[cfg(all(test,windows))]thread_local!{static HOOK:std::cell::RefCell<Option<Hook>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]pub(crate) fn set_hook(point:&'static str,hook:Box<dyn FnOnce(&Owner)>){HOOK.with(|slot|assert!(slot.borrow_mut().replace((point,hook)).is_none()));}
#[cfg(all(test,windows))]pub(crate) fn point(point:&'static str,owner:&Owner){let hook=HOOK.with(|slot|{let mut held=slot.borrow_mut();if held.as_ref().is_some_and(|(p,_)|*p==point){held.take()}else{None}});if let Some((_,hook))=hook{hook(owner);}}
#[cfg(all(test,windows))]pub(crate) struct HookReset;
#[cfg(all(test,windows))]impl Drop for HookReset{fn drop(&mut self){HOOK.with(|slot|*slot.borrow_mut()=None);PARTIAL.with(|slot|slot.set(None));BATTLE_CLOCKS.with(|slot|slot.borrow_mut().clear());}}
struct Query{command:u16,body:Vec<u8>,floor:u64,began:Instant,written:bool,wire:Option<Vec<u8>>,packets:Vec<Packet>,last:Option<Instant>}
pub(in crate::transport) struct State{invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,reads:Vec<domain::Read>,query:Option<Query>,owner:Option<Owner>,permit:Option<Arc<Mutex<Permit>>>,failure:Option<Cause>,battle:Option<domain::battle::Battle>,control:Option<(u16,Vec<u8>,u64)>,controls:Vec<domain::Control>}
impl State{
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet,at:Instant){let result=(||{
        if packet.sequence!=self.cursor+1||self.frames.len()>=16384{return Err(Cause::ScopeChanged);}self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|v|*v<=64*1024*1024).ok_or(Cause::ScopeChanged)?;
        domain::native(codec,packet).map_err(|_|Cause::InvalidPacket)?;self.frames.push(packet.clone());
        #[cfg(all(test,windows))]if matches!(packet.command,1199|20001|20028|20002)&&self.battle.is_some(){BATTLE_CLOCKS.with(|slot|slot.borrow_mut().push((packet.sequence,packet.command,packet.data.clone().expect("complete actual battle frame"))));}
        if matches!(packet.command,10310|10102){return Err(Cause::ScopeChanged);}
        if self.owner.is_none()&&self.query.is_none()&&matches!(packet.command,20027|20020|20013|20002|20004|20006|24307|24303){return Err(Cause::ScopeChanged);}
        if packet.command==24312&&self.owner.is_some()&&packet.data.as_ref().is_none_or(|v|v["code"]!=1){return Err(Cause::ScopeChanged);}
        if let Some(query)=&mut self.query{if !query.written||packet.sequence<=query.floor{return Err(Cause::ScopeChanged);}query.last=Some(at);
            let belongs=packet.command==query.command||query.command==10300&&matches!(packet.command,10301|10302)||matches!((query.command,packet.command),(10500,10504)|(10501,10505));
            if belongs{if !matches!(packet.command,10504|10505)&&query.packets.iter().any(|p|p.command==packet.command){return Err(Cause::ScopeChanged);}query.packets.push(packet.clone());}
        }
        if matches!(packet.command,24303){let owner=self.owner.as_ref().ok_or(Cause::ScopeChanged)?;if owner.0.wire.load(Ordering::SeqCst)!=2||owner.plan().command()!=packet.command{return Err(Cause::ScopeChanged);}
            self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
            if packet.command==24303&&packet.data.as_ref().is_some_and(|v|v["code"]==1){self.battle=Some(domain::battle::Battle::challenge(owner.plan(),owner.admission().role(),owner.before().cursor,at).map_err(|_|Cause::ScopeChanged)?);}
        }else if let Some(battle)=&mut self.battle{
            // A continuation probe validates its fresh resume/round set after
            // its own complete six-second quiet window. Never consume twice.
            if self.query.as_ref().is_none_or(|q|q.command!=20060)||!matches!(packet.command,20013|20002){battle.observe(codec,packet,at).map_err(|_|Cause::ScopeChanged)?;}
        }
        Ok(())})();if let Err(e)=result{self.failure.get_or_insert(e);}
    }
}
pub(in crate::transport) struct Input{admission:CrossladderAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,reply:oneshot::Sender<Result<Report,Error>>}
impl Input{pub(in crate::transport) fn disconnected(self){let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct Caller(Arc<AtomicBool>);impl Drop for Caller{fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]pub(crate) struct Report{pub(crate) fights:u32,pub(crate) resumed:u32,pub(crate) wins:u32,pub(crate) losses:u32,pub(crate) pending:bool,pub(crate) stopped:Option<String>,pub(crate) last:Option<Value>,pub(crate) facts:Vec<Value>,pub(crate) closed:bool,pub(crate) idle:bool,pub(crate) reason:Option<String>,pub(crate) preview:bool,pub(crate) satisfied:bool}
impl Session{
    pub(crate) async fn run_crossladder(&self,admission:CrossladderAdmission,cancel:&CancellationToken)->Result<Report,Error>{admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;if self.scope_nonce()!=admission.nonce(){return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=Caller(live.clone());let(reply,receive)=oneshot::channel();
        tokio::select!{biased;_=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),_=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),sent=self.messages.send(Message::Crossladder(Box::new(Input{admission,cancel:cancel.clone(),live,reply})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,}
        receive.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor{
    fn ladder_check(&mut self,refresh:bool,battle:bool,drain:bool)->Result<(),Cause>{let state=self.crossladder.as_ref().ok_or(Cause::ScopeChanged)?;if let Some(e)=state.failure{return Err(e);}let invocation=state.invocation.clone();invocation.current().map_err(|_|Cause::ScopeChanged)?;
        if self.stop.is_cancelled(){return Err(Cause::Disconnected);}if drain{self.drain_recruit_input().map_err(|e|e.cause)?;if !self.buffer.is_empty(){return Err(Cause::ScopeChanged);}}
        let state=self.crossladder.as_ref().ok_or(Cause::ScopeChanged)?;if state.cursor!=self.sequence{return Err(Cause::ScopeChanged);}if let Some(e)=state.failure{return Err(e);}
        if battle{let b=state.battle.as_ref().ok_or(Cause::ScopeChanged)?;if Instant::now()>=b.end{return Err(Cause::Timeout);}}
        ladder_observed!("actor-admission",invocation.admission.check_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),battle,refresh))?;invocation.current().map_err(|_|Cause::ScopeChanged)
    }
    fn ladder_final(&mut self,owner:&Owner)->Result<(),Cause>{self.ladder_check(false,false,true)?;owner.current().map_err(|_|Cause::ScopeChanged)?;
        let state=self.crossladder.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))||self.sequence!=owner.before().cursor||owner.0.selected.elapsed()>=Duration::from_secs(10)||owner.0.wire.load(Ordering::SeqCst)>1||!self.buffer.is_empty(){return Err(Cause::ScopeChanged);}Ok(())
    }
    pub(in crate::transport) fn crossladder_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure>{
        let Some(state)=&self.crossladder else{return if matches!(command,24303){Err(Cause::ScopeChanged.into())}else{Ok(None)};};let admission=state.invocation.admission.clone();
        if let Some((held,bytes,_))=&state.control{if command!=*held||body!=bytes{return Err(Cause::ScopeChanged.into());}state.battle.as_ref().ok_or(Cause::ScopeChanged)?.live(Instant::now()).map_err(|_|Cause::Timeout)?;self.ladder_check(false,true,false).map_err(Failure::from)?;}
        else{let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;if query.command!=command||query.body!=body||query.written{return Err(Cause::ScopeChanged.into());}
            if matches!(command,24303){let owner=state.owner.as_ref().ok_or(Cause::ScopeChanged)?.clone();self.ladder_final(&owner).map_err(Failure::from)?;}else{let battle=state.battle.is_some();self.ladder_check(command==1199,battle,false).map_err(Failure::from)?;}}
        admission.send_permit().map(Some).map_err(|_|Cause::ScopeChanged.into())
    }
    pub(in crate::transport) fn crossladder_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure>{let Some(state)=&self.crossladder else{return Ok(());};
        let initial=state.owner.as_ref().is_some_and(|owner|owner.plan().command()==command&&owner.0.wire.load(Ordering::SeqCst)==0);
        if initial{let owner=state.owner.as_ref().ok_or(Cause::ScopeChanged)?.clone();
            if !matches!(owner.plan(),domain::Plan::Resume{..}){self.ladder_final(&owner).map_err(Failure::from)?;}else{self.ladder_check(false,true,false).map_err(Failure::from)?;if owner.0.selected.elapsed()>=Duration::from_secs(10)||self.sequence!=owner.before().cursor{return Err(Cause::ScopeChanged.into());}}
            owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|Cause::ScopeChanged)?;
            self.crossladder.as_ref().and_then(|s|s.permit.as_ref()).ok_or(Cause::ScopeChanged)?.lock().map_err(|_|Cause::ScopeChanged)?.wire(command,floor,body,wire).map_err(|_|Cause::ScopeChanged)?;
        }
        if let Some(state)=&mut self.crossladder{if let Some((held,bytes,token))=&state.control{if command!=*held||body!=bytes{return Err(Cause::ScopeChanged.into());}state.controls.push(domain::Control{command,token:*token,floor,body:body.to_vec(),wire:wire.to_vec()});}if let Some(query)=&mut state.query{if query.command==command{query.wire=Some(wire.to_vec());}}}Ok(())
    }
    pub(in crate::transport) fn crossladder_socket(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::crossladder::Socket>,Failure>{let Some(state)=&self.crossladder else{return Ok(None);};let Some(owner)=state.owner.clone()else{return Ok(None);};
        if owner.0.wire.load(Ordering::SeqCst)>=2&&state.control.is_some(){let(held,bytes,token)=state.control.as_ref().ok_or(Cause::ScopeChanged)?;if command!=*held||body!=bytes||*token>self.sequence{return Err(Cause::ScopeChanged.into());}
            let permit=state.permit.clone().ok_or(Cause::ScopeChanged)?;let socket=permit.lock().map_err(|_|Cause::ScopeChanged)?.battle_socket().map_err(|_|Cause::ScopeChanged)?;self.ladder_check(false,true,true).map_err(Failure::from)?;
            self.crossladder.as_ref().and_then(|s|s.battle.as_ref()).ok_or(Cause::ScopeChanged)?.live(Instant::now()).map_err(|_|Cause::Timeout)?;return Ok(Some(socket));
        }
        if command!=owner.plan().command()||owner.0.wire.load(Ordering::SeqCst)!=1{return Ok(None);}
        #[cfg(all(test,windows))]point("socket-before-lock",&owner);
        let permit=state.permit.clone().ok_or(Cause::ScopeChanged)?;let socket=permit.lock().map_err(|_|Cause::ScopeChanged)?.socket(command,self.sequence,body).map_err(|_|Cause::ScopeChanged)?;
        if matches!(owner.plan(),domain::Plan::Resume{..}){self.ladder_check(false,true,true).map_err(Failure::from)?;if owner.0.selected.elapsed()>=Duration::from_secs(10)||self.sequence!=owner.before().cursor{return Err(Cause::ScopeChanged.into());}}else{self.ladder_final(&owner).map_err(Failure::from)?;}
        owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).map_err(|_|Cause::ScopeChanged)?;Ok(Some(socket))
    }
    pub(in crate::transport) fn crossladder_written(&mut self,command:u16)->Result<(),Failure>{if let Some(state)=&mut self.crossladder{
        if let Some(query)=&mut state.query{if query.command==command{if query.written{return Err(Cause::ScopeChanged.into());}query.written=true;}}
        if let Some(owner)=&state.owner{if owner.plan().command()==command&&owner.0.wire.load(Ordering::SeqCst)==3{owner.0.wire.store(2,Ordering::SeqCst);}}
    }Ok(())}
    async fn ladder_query(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause>{
        if !matches!(command,1199|24303)
            && self.crossladder.as_ref().is_some_and(|s|s.battle.is_none())
            && crate::run_scope::crossladder_clock::read_needs_clock_refresh(self.native_clock.as_ref(),Instant::now())
        {
            self.ladder_query_once(1199,json!({})).await?;
        }
        self.ladder_query_once(command,values).await
    }
    async fn ladder_query_once(&mut self,command:u16,values:Value)->Result<Vec<Packet>,Cause>{let mutation=matches!(command,24303);if !mutation&&domain::query_values(command).map_err(|_|Cause::InvalidPacket)?!=values{return Err(Cause::ScopeChanged);}
        let battle=self.crossladder.as_ref().is_some_and(|s|s.battle.is_some());let check=self.ladder_check(command==1199,battle,true);
        #[cfg(test)] if check.is_err(){eprintln!("[crossladder-refusal] query={command} battle={battle}");}
        check?;
        let began=Instant::now();let end=(began+Duration::from_secs(6)).min(self.crossladder.as_ref().and_then(|s|s.battle.as_ref()).map_or(began+Duration::from_secs(6),|b|b.end));let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?;if state.query.is_some(){return Err(Cause::ScopeChanged);}let invocation=state.invocation.clone();state.query=Some(Query{command,body:body.clone(),floor:self.sequence,began,written:false,wire:None,packets:vec![],last:None});
        let stop=self.stop.clone();tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),sent=tokio::time::timeout_at(end,self.send(command,&body))=>sent.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?,}
        let wanted=if command==10300{vec![10301,10302]}else{vec![command]};
        loop{self.ladder_check(command==1199,battle,false)?;let query=self.crossladder.as_ref().and_then(|s|s.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            let ready=wanted.iter().all(|c|query.packets.iter().any(|p|p.command==*c));let last=query.last;let due=if ready{last.ok_or(Cause::ScopeChanged)?+Duration::from_millis(250)}else{end};
            if ready&&Instant::now()>=due{let previous=self.sequence;self.ladder_check(command==1199,battle,true)?;
                let fresh=self.crossladder.as_ref().and_then(|s|s.query.as_ref()).ok_or(Cause::ScopeChanged)?;
                if previous==self.sequence&&fresh.last==last&&Instant::now()<end{break;}
                if Instant::now()>=end{return Err(Cause::Timeout);}continue;
            }if Instant::now()>=end{return Err(Cause::Timeout);}let counter=self.stonedun_reads.input_counter();
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(due.min(end))=>{},packet=self.read_actor_observed_packet(&counter)=>{self.remember(packet.map_err(|e|e.cause)?).map_err(|e|e.cause)?;}}
        }
        let state=self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if !mutation{state.reads.push(domain::Read{command,floor:query.floor,through:self.sequence,body:query.body,wire:query.wire.ok_or(Cause::ScopeChanged)?});}Ok(query.packets)
    }
    async fn ladder_snapshot(&mut self,full:bool)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>),Cause>{
        let floor=self.sequence;let start=self.crossladder.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        for command in [1199,24312,24300,10500,10501,10502,10503,10300]{self.ladder_query(command,domain::query_values(command).map_err(|_|Cause::InvalidPacket)?).await?;}
        if full{
            let status=self.ladder_query(20060,json!({"combat_type":18})).await?;
            if status.iter().find(|p|p.command==20060).and_then(|p|p.data.as_ref()).is_none_or(|v|v!=&json!({"combat_type":18,"type":1})){
                for command in [24301]{self.ladder_query(command,domain::query_values(command).map_err(|_|Cause::InvalidPacket)?).await?;}
            }
            for command in [24300,1199]{self.ladder_query(command,domain::query_values(command).map_err(|_|Cause::InvalidPacket)?).await?;}
        }
        let state=self.crossladder.as_ref().ok_or(Cause::ScopeChanged)?;let packets=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let before=ladder_observed!("snapshot",domain::snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads)).map_err(|_|Cause::ScopeChanged)?;Ok((before,packets,reads))
    }
    async fn ladder_battle(&mut self)->Result<(),Cause>{
        loop{self.ladder_check(false,true,false)?;
            let state=self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?;let battle=state.battle.as_mut().ok_or(Cause::ScopeChanged)?;
            if battle.settlement.is_some(){return Ok(());}if let Some((command,values,token))=battle.controls.pop_front(){let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
                let end=(Instant::now()+Duration::from_secs(6)).min(battle.end);state.control=Some((command,body.clone(),token));tokio::time::timeout_at(end,self.send(command,&body)).await.map_err(|_|Cause::Timeout)?.map_err(|e|e.cause)?;self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?.control=None;continue;
            }
            let idle=battle.progress+Duration::from_secs(20);let end=battle.end;let invocation=state.invocation.clone();
            if Instant::now()>=idle{let round=battle.begin_probe().map_err(|_|Cause::Timeout)?;let floor=self.sequence;
                self.ladder_query(20060,json!({"combat_type":18})).await?;let state=self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?;
                let packets=state.frames.iter().filter(|p|p.sequence>floor).cloned().collect::<Vec<_>>();state.battle.as_mut().ok_or(Cause::ScopeChanged)?.resume_probe(&self.codec,&packets,round,Instant::now()).map_err(|_|Cause::ScopeChanged)?;continue;
            }
            let counter=self.stonedun_reads.input_counter();let stop=self.stop.clone();tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(idle.min(end))=>{},packet=self.read_actor_observed_packet(&counter)=>{self.remember(packet.map_err(|e|e.cause)?).map_err(|e|e.cause)?;}}
        }
    }
    async fn ladder_owned(&mut self,invocation:&Arc<Invocation>,report:&mut Report)->Result<(),Cause>{
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        if !invocation.admission.options().dry&&journal.crossladder_pending().map_err(|_|Cause::ScopeChanged)?{report.pending=true;return Ok(());}
        let opened=self.ladder_query(24312,json!({})).await?;let code=domain::n(opened[0].data.as_ref().ok_or(Cause::ScopeChanged)?,"code").map_err(|_|Cause::InvalidPacket)?;if code>1{return Err(Cause::InvalidPacket);}if code!=1{report.closed=true;report.satisfied=true;return Ok(());}
        let mut previous:Option<domain::Snapshot>=None;let mut count=0;let mut attempted=std::collections::BTreeSet::new();
        loop{if count>20{return Err(Cause::ScopeChanged);}let(before,packets,reads)=self.ladder_snapshot(true).await?;
            if let Some(old)=&previous{if !before.info.same_season(&old.info)||before.info.can!=old.info.can||before.resources!=old.resources{return Err(Cause::ScopeChanged);}}
            report.last=Some(serde_json::to_value(&before).map_err(|_|Cause::InvalidPacket)?);
            if invocation.admission.options().dry{report.facts.push(json!({"previewInventory":before.resources,"writes":0}));report.preview=true;return Ok(());}
            if report.fights+report.resumed>=invocation.admission.options().times{report.satisfied=true;return Ok(());}if before.info.can==0&&before.busy.as_ref().is_none_or(|v|v["type"]!=1){report.satisfied=true;report.idle=true;report.reason=Some("跨服天梯现有次数已用完，未购买".into());return Ok(());}
            let plan=if before.busy.as_ref().is_some_and(|v|v["type"]==1){let status=reads.iter().rev().find(|r|r.command==20060).ok_or(Cause::ScopeChanged)?;let fresh=packets.iter().filter(|p|p.command==20013&&p.sequence>status.floor&&p.sequence<=status.through).collect::<Vec<_>>();if fresh.len()!=1{return Err(Cause::ScopeChanged);}let v=domain::native(&self.codec,fresh[0]).map_err(|_|Cause::ScopeChanged)?;
                let target=domain::resumed_target(role,v).map_err(|_|Cause::ScopeChanged)?;Some(domain::Plan::Resume{status_floor:status.floor,resume_sequence:fresh[0].sequence,remaining:before.info.can,target})
            }else{before.select_challenge(&attempted,|target|invocation.admission.allowed(target)).map_err(|_|Cause::ScopeChanged)?};
            if plan.is_none(){report.satisfied=true;report.idle=true;report.reason=Some("没有可挑战的更高排名非本人对手，未刷新或购买".into());return Ok(());}
            let Some(plan)=plan else{return Ok(());};let owner=Owner(Arc::new(Attempt{invocation:invocation.clone(),id:uuid::Uuid::new_v4(),before,plan,packets,reads,selected:Instant::now(),wire:AtomicU8::new(0)}));
            ladder_observed!("prepare-journal",invocation.admission.prepare_journal(&invocation.journal)).map_err(|_|Cause::ScopeChanged)?;let permit=Arc::new(Mutex::new(ladder_observed!("reserve",journal.reserve_crossladder(&owner)).map_err(|_|Cause::ScopeChanged)?));
            {let state=self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=Some(owner.clone());state.permit=Some(permit.clone());}
            let ack=if let domain::Plan::Resume{resume_sequence,..}=owner.plan(){let p=owner.packets().iter().find(|p|p.sequence==*resume_sequence).ok_or(Cause::ScopeChanged)?;self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?.battle=Some(domain::battle::Battle::resumed(owner.plan(),role,p,Instant::now()).map_err(|_|Cause::ScopeChanged)?);None}else{
                let packets=ladder_observed!("challenge",self.ladder_query(owner.plan().command(),owner.plan().values()).await)?;let ack=packets.iter().find(|p|p.command==owner.plan().command()).ok_or(Cause::ScopeChanged)?.clone();let code=domain::n(domain::native(&self.codec,&ack).map_err(|_|Cause::InvalidPacket)?,"code").map_err(|_|Cause::InvalidPacket)?;
                if code==0{
                    let(after,after_packets,after_reads)=self.ladder_snapshot(matches!(owner.plan(),domain::Plan::Challenge{..})).await?;let state=self.crossladder.as_ref().ok_or(Cause::ScopeChanged)?;let history=state.frames.iter().filter(|p|p.sequence>owner.before().cursor&&p.sequence<=after.cursor).cloned().collect::<Vec<_>>();
                    let facts=domain::battle::rejected(&self.codec,owner.before(),&after,owner.plan(),&ack,&history,&after_reads).map_err(|_|Cause::ScopeChanged)?;
                    permit.lock().map_err(|_|Cause::ScopeChanged)?.reject(&history,&after_packets,&after_reads,facts).map_err(|_|Cause::ScopeChanged)?;
                    let state=self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;return Err(Cause::ScopeChanged);
                }
                if code!=1{return Err(Cause::ScopeChanged);}Some(ack)
            };
            ladder_observed!("battle",self.ladder_battle().await)?;self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?.battle=None;
            let(after,after_packets,after_reads)=self.ladder_snapshot(matches!(owner.plan(),domain::Plan::Challenge{..})).await?;
            let state=self.crossladder.as_ref().ok_or(Cause::ScopeChanged)?;let history=state.frames.iter().filter(|p|p.sequence>owner.before().cursor&&p.sequence<=after.cursor).cloned().collect::<Vec<_>>();
            let facts=ladder_observed!("settlement",domain::battle::settled(&self.codec,owner.before(),&after,owner.plan(),ack.as_ref(),&history,&after_reads)).map_err(|_|Cause::ScopeChanged)?;
            let original_state=self.crossladder.as_ref().ok_or(Cause::ScopeChanged)?;let controls=original_state.controls.clone();let battle_reads=original_state.reads.iter().filter(|r|r.command==20060&&r.floor>=owner.before().cursor).cloned().collect::<Vec<_>>();
            ladder_observed!("complete",permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after_packets,&after_reads,&battle_reads,&controls,facts.clone())).map_err(|_|Cause::ScopeChanged)?;
            match owner.plan(){domain::Plan::Challenge{..}=>report.fights+=1,domain::Plan::Resume{..}=>report.resumed+=1}
            if facts["result"]==1{report.wins+=1;}else{report.losses+=1;}
            attempted.insert((domain::n(owner.plan().target(),"rid").map_err(|_|Cause::ScopeChanged)?,owner.plan().target()["srv_id"].as_str().ok_or(Cause::ScopeChanged)?.into()));
            report.facts.push(facts);report.last=Some(serde_json::to_value(&after).map_err(|_|Cause::InvalidPacket)?);previous=Some(after);count+=1;
            let state=self.crossladder.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;state.controls.clear();
        }
    }
    pub(in crate::transport) async fn crossladder_message(&mut self,input:Input)->bool{let Input{admission,cancel,live,reply}=input;
        let initialized=(||{self.combined_socket_owner_exclusive(0).map_err(|e|e.cause)?;
            if self.crossarena.is_some()||self.interstellar.is_some()||self.crossladder.is_some()||self.pass_native_active()||self.stonedun_battle.is_active()||self.stargod_send.is_some()||self.arena235.is_some()||self.guildboss.is_some()||self.guildbox.is_some()||self.usegift.is_some()||self.helper.is_some()||self.story_sweep.is_some()||self.heaven.is_some()||self.element.is_some()||self.pyramid.is_some()||self.bossrealm.is_some()||self.endless2.is_some()||self.festivalclaim_send.is_some()||self.ordinary_free_send.is_some()||self.blackshop.is_some()||self.guildsecret.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some(){return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation{admission,cancel,live,run:uuid::Uuid::new_v4(),journal}))})();
        let invocation=match initialized{Ok(v)=>v,Err(e)=>{let _=reply.send(Err(Error::before(e)));return false;}};
        self.crossladder=Some(State{invocation:invocation.clone(),cursor:self.sequence,frames:vec![],bytes:0,reads:vec![],query:None,owner:None,permit:None,failure:None,battle:None,control:None,controls:vec![]});
        let mut report=Report::default();let result=Box::pin(self.ladder_owned(&invocation,&mut report)).await;
        if let Err(cause)=result{report.stopped=Some(cause.to_string());if let Some(state)=&self.crossladder{if let(Some(owner),Some(permit))=(&state.owner,&state.permit){
            let original=permit.lock().map_err(|_|Cause::ScopeChanged).and_then(|p|p.confirmed_original().map_err(|_|Cause::ScopeChanged));
            if let Ok(Some(facts))=original{
                match owner.plan(){domain::Plan::Challenge{..}=>report.fights+=1,domain::Plan::Resume{..}=>report.resumed+=1}report.facts.push(facts);
            }else if owner.0.wire.load(Ordering::SeqCst)<2{if permit.lock().map_or(true,|mut p|p.not_sent().is_err()){report.pending=true;}}else{report.pending=true;}
        }}}
        let fatal=result.is_err()||!self.buffer.is_empty();self.crossladder=None;let _=reply.send(Ok(report));fatal
    }
}
