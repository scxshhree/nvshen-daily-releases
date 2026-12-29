//! One original Interstellar invocation on the existing selected Actor/socket.
use super::*;
use crate::{interstellar as domain,economic::{Journal,interstellar::InterstellarPermit},
    login::service::interstellar::InterstellarAdmission,settings::recruit::DeferredJournalCustody};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};
macro_rules! interstellar_phase {($phase:literal,$result:expr)=>{{
    let result=$result;
    #[cfg(all(test,windows))]if let Err(error)=&result{eprintln!("[interstellar-phase-refusal] phase={} error={error:?}",$phase);}
    result
}};}

fn mutation(command:u16)->bool{matches!(command,28600|28601|28604|28605|28611|28617)}
#[cfg(all(test,windows))]
thread_local!{static HOOK:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce(&InterstellarOwner)>)>>=const{std::cell::RefCell::new(None)};static PARTIAL:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(&InterstellarOwner)>){HOOK.with(|slot|assert!(slot.borrow_mut().replace((point,hook)).is_none()));}
#[cfg(all(test,windows))]
fn test_point(point:&'static str,owner:&InterstellarOwner){let hook=HOOK.with(|slot|{let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(expected,_)|*expected==point){slot.take()}else{None}});if let Some((_,hook))=hook{hook(owner);}}
#[cfg(all(test,windows))]
pub(crate) fn partial_next(){PARTIAL.with(|slot|assert!(!slot.replace(true)));}
#[cfg(all(test,windows))]
pub(in crate::transport) fn take_partial(command:u16,bytes:&[u8])->Option<usize>{if mutation(command)&&PARTIAL.with(|slot|slot.replace(false)){Some(bytes.len()-1)}else{None}}
#[cfg(all(test,windows))]
pub(crate) struct HookReset;
#[cfg(all(test,windows))]
impl Drop for HookReset{fn drop(&mut self){HOOK.with(|slot|{slot.borrow_mut().take();});PARTIAL.with(|slot|slot.set(false));}}
struct Invocation{admission:InterstellarAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,run:uuid::Uuid,journal:DeferredJournalCustody}
impl Invocation{
    fn original(&self)->Result<(),String>{self.admission.original()?;self.journal.original()}
    fn current(&self)->Result<(),String>{
        self.original()?;if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst){return Err("星際開拓原调用已结束".into());}
        self.admission.current()?;self.journal.current()
    }
}
struct OriginalInterstellar{invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,
    plan:domain::Plan,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct InterstellarOwner(Arc<OriginalInterstellar>);
impl InterstellarOwner{
    pub(crate) fn original(&self)->Result<(),String>{self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String>{self.original()?;self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String>{self.original()?;if self.0.wire.load(Ordering::SeqCst)>1{return Err("星際開拓原写入可能已经进入socket".into());}Ok(())}
    pub(crate) fn attempt(&self)->uuid::Uuid{self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid{self.0.invocation.run}
    pub(crate) fn admission(&self)->&InterstellarAdmission{&self.0.invocation.admission}
    pub(crate) fn snapshot(&self)->&domain::Snapshot{&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan{&self.0.plan}
    pub(crate) fn packets(&self)->&[Packet]{&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read]{&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path{self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String>{self.original()?;self.0.invocation.journal.current()}
}
struct Query{command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>,last_received:Option<(u64,Instant)>,battle_read:bool}
pub(in crate::transport) struct InterstellarState{invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<InterstellarOwner>,permit:Option<Arc<Mutex<InterstellarPermit>>>,
    controls:std::collections::VecDeque<(u64,u16)>,control:Option<(u64,u16,Instant,Option<domain::Control>)>,
    pending:std::collections::BTreeMap<u16,u64>,initialized:Option<u64>,settlement:Option<Packet>,offer:Option<Packet>,
    battle_window:Option<BattleWindow>,ack_at:Option<Instant>,progress_at:Option<Instant>,control_records:Vec<domain::Control>,attempts:Vec<u16>}
impl InterstellarState{
    fn control_ready(&self,command:u16)->bool{
        !matches!(command,20019|20005)||self.initialized.is_some()&&self.pending.is_empty()
            &&!self.controls.iter().any(|(_,held)|matches!(held,20001|20028))
            &&self.control.as_ref().is_none_or(|(_,held,_,_)|!matches!(held,20001|20028))
    }
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet,observed_at:Instant){
        let result=(||{
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192{return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|bytes|*bytes<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            let value=domain::native(codec,packet).map_err(|_|Cause::InvalidPacket)?;self.frames.push(packet.clone());
            if let Some(query)=self.query.as_mut().filter(|query|query.written&&packet.sequence>query.floor){query.last_received=Some((packet.sequence,observed_at));}
            if matches!(packet.command,10310|10102){return Err(Cause::ScopeChanged);}
            let related=match packet.command{
                // A fight may push a wallet before 28608. Keep it in history
                // for resource verification, never as a solicited wallet read.
                28613 if self.owner.as_ref().is_some_and(|o|o.plan().phase==domain::Phase::FreeHire) && self.query.as_ref().is_some_and(|q|q.command==28600 && q.written && packet.sequence>q.floor)=>None,
                10302 if self.owner.as_ref().is_some_and(|o|o.plan().phase==domain::Phase::Chest) && self.query.as_ref().is_some_and(|q|q.command==28605 && q.written && packet.sequence>q.floor) && crate::login::gateway::valid_assets(value)=>None,
                10302 if self.battle_window.is_some()
                    && self.owner.as_ref().is_some_and(|o|o.plan().is_fight())
                    && self.query.as_ref().is_some_and(|q|q.command==28600 && q.written
                        && q.replies.iter().any(|p|p.command==28600 && p.sequence<packet.sequence))
                    && crate::login::gateway::valid_assets(value)=>None,
                10301|10302=>Some(10300),10504=>Some(10500),10505=>Some(10501),
                28625 if self.query.as_ref().is_some_and(|q|q.command==28600 && q.written)
                    && self.settlement.is_some() && self.owner.as_ref().is_some_and(|o|o.plan().is_fight())=>None,
                1199|11025|10500..=10503|28602|28603|28612|28613|28616|28620|28625|20030|28600|28601|28604|28605|28611|28617=>Some(packet.command),_=>None};
            if let Some(command)=related{
                let query=self.query.as_mut().filter(|query|query.command==command&&query.written&&packet.sequence>query.floor).ok_or(Cause::ScopeChanged)?;
                if !matches!(packet.command,10504|10505|11025)&&query.replies.iter().any(|old|old.command==packet.command)
                    ||matches!(packet.command,10504|10505)&&!query.replies.iter().any(|old|old.command==command){return Err(Cause::ScopeChanged);}
                query.replies.push(packet.clone());
            }
            if mutation(packet.command){
                let owner=self.owner.as_ref().filter(|owner|owner.plan().command()==packet.command&&owner.0.wire.load(Ordering::SeqCst)==2).ok_or(Cause::ScopeChanged)?;
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
                self.ack_at=Some(observed_at);
                let accepted=value[if packet.command==28600{"code"}else{"flag"}].as_u64().filter(|value|*value<=1).ok_or(Cause::InvalidPacket)?;
                if packet.command==28600&&(value["line"]!=owner.plan().line||value["index"]!=owner.plan().index||value["action"]!=owner.plan().body["action"]){return Err(Cause::ScopeChanged);}
                if owner.plan().is_fight()&&accepted==1{
                    if self.battle_window.is_some(){return Err(Cause::ScopeChanged);}
                    self.battle_window=Some(BattleWindow::accepted(owner.attempt(),packet.sequence,observed_at)?);self.progress_at=Some(observed_at);
                }
            }
            if matches!(packet.command,28614|28621|28622){
                let owner=self.owner.as_ref().filter(|owner|owner.0.wire.load(Ordering::SeqCst)==2&&matches!(owner.plan().phase,domain::Phase::Offer|domain::Phase::SelectShop)).ok_or(Cause::ScopeChanged)?;
                let expected=if owner.plan().phase==domain::Phase::SelectShop{28621}else{match domain::Rules::bundled().and_then(|rules|rules.kind(owner.plan().event)).map_err(|_|Cause::InvalidPacket)?{5=>28622,6=>28614,7=>28621,_=>return Err(Cause::ScopeChanged)}};
                if packet.command!=expected||self.offer.is_some()||value["line"]!=owner.plan().line||value["index"]!=owner.plan().index{return Err(Cause::ScopeChanged);}
                self.offer=Some(packet.clone());
            }
            if packet.command==28608{
                let owner=self.owner.as_ref().filter(|owner|owner.0.wire.load(Ordering::SeqCst)==2&&owner.plan().is_fight()).ok_or(Cause::ScopeChanged)?;
                if self.battle_window.is_none()||self.settlement.is_some()||!self.pending.is_empty()||!self.controls.is_empty()||self.control.is_some()
                    ||value["line"]!=owner.plan().line||value["index"]!=owner.plan().index{return Err(Cause::ScopeChanged);}
                self.settlement=Some(packet.clone());return Ok(());
            }
            if matches!(packet.command,10957|20001|20028|20013|20027|20020|20002|20004|20006){
                let owner=self.owner.as_ref().filter(|owner|owner.0.wire.load(Ordering::SeqCst)==2&&owner.plan().is_fight()).ok_or(Cause::ScopeChanged)?;
                if let Some(done)=&self.settlement {
                    if packet.command==20006 && value["combat_type"]==40
                        && done.data.as_ref().is_some_and(|d|d["result"]==value["result"])
                        && self.frames.iter().filter(|p|p.command==20006 && p.sequence>owner.snapshot().cursor).count()==1 {
                        return Ok(());
                    }
                    return Err(Cause::ScopeChanged);
                }
                if self.battle_window.is_none(){return Err(Cause::ScopeChanged);}
                if packet.command==20006&&![1,2].contains(&value["result"].as_u64().ok_or(Cause::InvalidPacket)?){return Err(Cause::ScopeChanged);}
                if matches!(packet.command,20001|20028){
                    let floor=self.pending.remove(&packet.command).ok_or(Cause::ScopeChanged)?;
                    if packet.sequence<=floor||value["code"]!=1{return Err(Cause::ScopeChanged);}
                }else if packet.command==10957{self.controls.push_back((packet.sequence,10958));}
                else{
                    if value["combat_type"]!=40{return Err(Cause::ScopeChanged);}
                    if matches!(packet.command,20013|20020|20027|20002|20004){domain::validate_battle_input(codec,owner.snapshot(),packet).map_err(|_|Cause::ScopeChanged)?;}
                    if matches!(packet.command,20013|20027|20020|20002|20004){self.progress_at=Some(observed_at);}
                    if !owner.admission().options().skip{
                        let command=match packet.command{
                            20013|20027|20020=>{if !self.pending.is_empty()||self.controls.iter().any(|(_,command)|*command!=10958)||self.control.as_ref().is_some_and(|(_,command,_,_)|*command!=10958){return Err(Cause::ScopeChanged);}self.initialized=Some(packet.sequence);Some(if packet.command==20013{20028}else{20001})},
                            20002=>{if !self.control_ready(20019){return Err(Cause::ScopeChanged);}Some(20019)},
                            20004=>{if !self.control_ready(20005){return Err(Cause::ScopeChanged);}Some(20005)},_=>None};
                        if let Some(command)=command{self.controls.push_back((packet.sequence,command));}
                    }
                }
                if self.controls.len()>256{return Err(Cause::ScopeChanged);}
            }Ok(())
        })();if let Err(cause)=result{
            #[cfg(all(test,windows))]eprintln!("[interstellar-observe-refusal] cause={cause:?} command={} sequence={} owner_phase={:?} query={:?}",packet.command,packet.sequence,self.owner.as_ref().map(|o|o.plan().phase),self.query.as_ref().map(|q|q.command));
            self.failure.get_or_insert(cause);
        }
    }
}
pub(in crate::transport) struct InterstellarMessage{admission:InterstellarAdmission,cancel:CancellationToken,reply:oneshot::Sender<Result<InterstellarReport,Error>>,live:Arc<AtomicBool>}
impl InterstellarMessage{pub(in crate::transport) fn disconnected(self){let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife{fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct InterstellarReport{pub(crate) battles:u32,pub(crate) wins:u32,pub(crate) losses:u32,pub(crate) moves:u32,pub(crate) events:u32,pub(crate) relics:u32,pub(crate) chests:u32,pub(crate) floors:u32,pub(crate) order_rewards:u32,
    pub(crate) preview:bool,pub(crate) exhausted:bool,pub(crate) all_finished:bool,pub(crate) pending:bool,pub(crate) stopped:Option<String>,before:Option<Value>,after:Option<Value>,terminal_evidence:Option<Value>,facts:Vec<Value>,attempted:Vec<u16>,
    unverified_team:Option<Value>}
impl InterstellarReport{
    pub(crate) fn caretaker_attempted(&self)->bool{!self.attempted.is_empty()}
    pub(crate) fn detail(&self)->String{if self.preview{return "只查询本轮地图，未进入、布阵或探索".into();}
        format!("星際開拓获胜{}场、战败{}场、遗物{}个、通关宝箱{}个；{}",self.wins,self.losses,self.relics,self.chests,
            if self.all_finished{"本轮全部完成"}else if self.exhausted{"全员阵亡，本轮结束"}else{"保留本次已确认进度"})}
    pub(crate) fn evidence(&self)->Value{json!({"kind":"interstellar-native-full-v1","before":self.before,"after":self.after,"unverifiedTeam":self.unverified_team,"attemptedCommands":self.attempted,"facts":self.facts,
        "battles":self.battles,"wins":self.wins,"losses":self.losses,"moves":self.moves,"events":self.events,"relics":self.relics,"chests":self.chests,"floors":self.floors,"orderRewards":self.order_rewards,
        "preview":self.preview,"pending":self.pending,"exhausted":self.exhausted,"allFinished":self.all_finished,"terminalObservation":self.terminal_evidence,"grantsReplay":false})}
}
impl Session{
    pub(crate) async fn run_interstellar(&self,admission:InterstellarAdmission,cancel:&CancellationToken)->Result<InterstellarReport,Error>{
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected(){return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let(reply,received)=oneshot::channel();
        tokio::select!{biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Interstellar(Box::new(InterstellarMessage{admission,cancel:cancel.clone(),reply,live})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }received.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
// The actual accepted ACK creates one wait; it renews no mutation selection.
struct BattleWindow{attempt:uuid::Uuid,ack_sequence:u64,accepted_at:Instant,end:Instant}
impl BattleWindow{
    fn accepted(attempt:uuid::Uuid,ack_sequence:u64,accepted_at:Instant)->Result<Self,Cause>{if attempt.is_nil()||ack_sequence==0{return Err(Cause::ScopeChanged);}let end=accepted_at.checked_add(Duration::from_secs(90)).ok_or(Cause::ScopeChanged)?;Ok(Self{attempt,ack_sequence,accepted_at,end})}
    fn deadline(&self,attempt:uuid::Uuid,ack_sequence:u64)->Result<Instant,Cause>{if self.attempt!=attempt||self.ack_sequence!=ack_sequence{return Err(Cause::ScopeChanged);}Ok(self.end)}
}

impl Actor{
    fn interstellar_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause>{
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;
        for command in[1197u16,1199,10300,10301,10302,10305,10500,10501,10502,10503,10504,10505,10510,10511,10512,
            10957,10958,20001,20002,20004,20005,20006,20013,20019,20020,20027,20028,20030,
            28600,28601,28602,28603,28604,28605,28606,28607,28608,28609,28610,28611,28612,28613,28614,28615,28616,28617,28618,28619,28620,28621,28622,28623,28624,28625,28626]{
            if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string())
                ||self.codec.schema.recv.get(&command.to_string())!=bundled.schema.recv.get(&command.to_string()){return Err(Cause::InvalidPacket);}
        }
        let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure{return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled(){return Err(Cause::Cancelled);}
        invocation.current().map_err(|_|Cause::ScopeChanged)?;
        if drain{self.drain_recruit_input().map_err(|error|error.cause)?;}
        let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure{return Err(cause);}
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty(){return Err(Cause::ScopeChanged);}
        invocation.admission.clock_after_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),control,refresh)?;
        if Instant::now()>=invocation.admission.deadline()?{return Err(Cause::ScopeChanged);}
        invocation.current().map_err(|_|Cause::ScopeChanged)
    }
    fn interstellar_final(&mut self,owner:&InterstellarOwner,own_output:bool)->Result<(),Cause>{
        owner.current().map_err(|_|Cause::ScopeChanged)?;self.interstellar_check(true,false,true)?;
        let now=owner.admission().native_now(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;
        if !owner.plan().clock_valid(now){return Err(Cause::ScopeChanged);}
        let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0{return Err(Cause::ScopeChanged);}
        if let Some(query)=&state.query{if query.command!=owner.plan().command()||query.floor!=self.sequence
            ||query.body!=self.codec.encode(owner.plan().command(),owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+crate::run_scope::live_window(6,15){return Err(Cause::ScopeChanged);}}
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn interstellar_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure>{
        let Some(state)=&self.interstellar else{if mutation(command)&&!(command==28617&&self.additional_play.is_some()){return Err(Cause::ScopeChanged.into());}return Ok(None);};
        if let Some((_,held,end,_))=&state.control{
            if !state.control_ready(command)||*held!=command||body!=domain::control_body(&self.codec,command).map_err(|_|Failure::from(Cause::InvalidPacket))?||Instant::now()>=*end{return Err(Cause::ScopeChanged.into());}
            let admission=state.invocation.admission.clone();self.interstellar_check(true,false,true).map_err(Failure::from)?;
            return admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged));
        }
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written{return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if mutation(command){let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.interstellar_final(&owner,false).map_err(Failure::from)?;}
        else{self.interstellar_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn interstellar_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure>{
        let Some(state)=&self.interstellar else{return Ok(());};
        if let Some((trigger,held,end,record))=&state.control{
            if !state.control_ready(command)||*held!=command||body!=domain::control_body(&self.codec,command).map_err(|_|Failure::from(Cause::InvalidPacket))?||Instant::now()>=*end||record.is_some(){return Err(Cause::ScopeChanged.into());}
            let trigger=*trigger;self.interstellar_check(true,false,true).map_err(Failure::from)?;
            let proof=domain::Control{trigger,command,floor,through:floor,body:body.to_vec(),wire:wire.to_vec()};
            let state=self.interstellar.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let packet=state.frames.iter().find(|packet|packet.sequence==trigger).cloned().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_wire(&proof,&packet,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.interstellar.as_mut().and_then(|state|state.control.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?.3=Some(proof);return Ok(());
        }
        if mutation(command){
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}
            interstellar_phase!("wire-original-sql",permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.interstellar_final(&owner,true).map_err(Failure::from)?;
        }else{self.interstellar_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.interstellar.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some(){return Err(Cause::ScopeChanged.into());}query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn interstellar_written(&mut self,command:u16)->Result<(),Failure>{
        let Some(state)=&mut self.interstellar else{return Ok(());};
        if let Some((_,held,end,record))=state.control.take(){
            if held!=command||Instant::now()>=end{return Err(Cause::ScopeChanged.into());}let record=record.ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let owner=state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();let permit=state.permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_written(&record,||owner.original()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            if matches!(command,20001|20028)&&state.pending.insert(command,record.floor).is_some(){return Err(Cause::ScopeChanged.into());}state.control_records.push(record);return Ok(());
        }
        let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.written{return Err(Cause::ScopeChanged.into());}query.written=true;
        if mutation(command)&&state.owner.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.0.wire.compare_exchange(3,2,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}Ok(())
    }
    pub(in crate::transport) fn interstellar_signing_time(&self,command:u16,body:&[u8])->Result<Option<u32>,Failure>{
        let Some(state)=&self.interstellar else{return Ok(None);};
        let control=if let Some((_,held,_,_))=&state.control{if *held!=command{return Err(Cause::ScopeChanged.into());}true}else{
            let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
            if query.command!=command||query.body!=body||query.written||query.floor!=self.sequence{return Err(Cause::ScopeChanged.into());}mutation(command)
        };
        state.invocation.admission.signing_time(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),command==1199,control).map(Some).map_err(Failure::from)
    }
    fn interstellar_query_limit(&self,end:Instant,bound:Option<Instant>)->Result<Instant,Cause>{
        let mut end=bound.map_or(end,|bound|bound.min(end));let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(window)=state.battle_window.as_ref().filter(|_|state.settlement.is_none()){
            end=end.min(window.end).min(state.progress_at.unwrap_or(window.accepted_at)+Duration::from_secs(20));
        }Ok(end)
    }
    async fn interstellar_clock_turn(&mut self)->Result<(),Cause>{
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let invocation=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
        let deadline=invocation.admission.deadline()?;
        let end=(sampled+Duration::from_secs(1)).min(deadline);
        while Instant::now()<end{
            self.interstellar_check(false,true,false)?;
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=self.stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{}}
        }
        self.drain_resource_clock_input(&invocation.cancel,deadline).await.map_err(|e|e.cause)?;
        self.interstellar_check(false,true,false)
    }
    async fn interstellar_query(&mut self,command:u16,values:Value,bound:Option<Instant>)->Result<Vec<Packet>,Cause>{
        if !matches!(command,1199|10300|11025|10500..=10503|20030|28602|28603|28612|28613|28616|28620|28625|28600|28601|28604|28605|28611|28617){return Err(Cause::ScopeChanged);}
        if !mutation(command)&&values!=json!({}){return Err(Cause::ScopeChanged);}
        let writing=mutation(command);
        if !writing {
            let invocation=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            let deadline=self.interstellar_query_limit(invocation.admission.deadline()?,bound)?;
            self.drain_resource_clock_input(&invocation.cancel,deadline).await.map_err(|e|e.cause)?;
        }
        self.interstellar_check(writing,command==1199,writing)?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.interstellar.as_mut().ok_or(Cause::ScopeChanged)?;if state.query.is_some(){return Err(Cause::ScopeChanged);}
        if state.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)==2)&&state.battle_window.is_none(){state.progress_at=None;}
        let invocation=state.invocation.clone();let send_budget=if mutation(command){crate::run_scope::live_window(6,15)}else{Duration::from_secs(6)};
        let end=(began+send_budget).min(invocation.admission.deadline()?);
        let battle_read=state.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)==2);
        state.query=Some(Query{command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,wire:None,last_received:None,battle_read});
        let send_end=self.interstellar_query_limit(end,bound)?;if began>=send_end{return Err(Cause::Timeout);}let stop=self.stop.clone();
        if matches!(command,10500..=10503){
            let packets=tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(send_end,self.collect_bag(command))=>value.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?,};
            self.interstellar_check(false,false,true)?;
            let query=self.interstellar.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body){return Err(Cause::ScopeChanged);}
        }else{
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(send_end,self.send(command,&body))=>value.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?,}
            // Local journal checks precede the write. Start the reply budget after sending.
            let end=if mutation(command){(Instant::now()+Duration::from_secs(6)).min(invocation.admission.deadline()?)}else{end};
            let expected=if command==10300{vec![10301,10302]}else{vec![command]};let quiet=Duration::from_millis(if command==11025{600}else{250});let mut clock_precheck=true;
            loop{
                let query=self.interstellar.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
                let ready=expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command));
                let receive_end=self.interstellar_query_limit(end,bound)?;let original_last=query.last_received;
                let complete=ready&&self.buffer.is_empty()&&original_last.is_some_and(|(_,at)|Instant::now()>=at+quiet&&at+quiet<=receive_end);
                if Instant::now()>=receive_end||complete{
                    if !complete{return Err(Cause::Timeout);}let through=self.sequence;
                    self.interstellar_check(false,false,true)?;self.drain_recruit_input().map_err(|error|error.cause)?;
                    let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;if let Some(cause)=state.failure{return Err(cause);}
                    let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
                    if self.sequence!=through||query.last_received!=original_last{if Instant::now()>=receive_end{return Err(Cause::Timeout);}continue;}
                    if !self.buffer.is_empty()||Instant::now()>=self.interstellar_query_limit(end,bound)?{return Err(Cause::Timeout);}break;
                }
                self.interstellar_check(false,command==1199&&clock_precheck,false)?;if ready{clock_precheck=false;}
                let due=if ready&&self.buffer.is_empty(){original_last.ok_or(Cause::ScopeChanged)?.1+quiet}else{receive_end};let input=self.stonedun_reads.input_counter();
                tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(due.min(receive_end))=>{},
                    value=self.read_actor_observed_packet(&input)=>{
                        let packet=value.map_err(|error|error.cause)?;let received_at=Instant::now();self.remember_received_at(packet,received_at).map_err(|error|error.cause)?;clock_precheck=!ready;
                    },}
            }
        }
        let state=self.interstellar.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if !mutation(command){let wire=query.wire.ok_or(Cause::ScopeChanged)?;
            if query.battle_read{state.control_records.push(domain::Control{trigger:0,command,floor:query.floor,through:self.sequence,body:query.body.clone(),wire:wire.clone()});}
            state.reads.push(domain::Read{command,floor:query.floor,through:self.sequence,body:query.body,wire});}
        Ok(query.replies)
    }
    async fn interstellar_snapshot(&mut self)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause>{
        let first=self.interstellar.as_ref().is_some_and(|s|s.reads.is_empty() && s.owner.is_none());
        let result=self.interstellar_read_snapshot().await;
        if first && matches!(result,Err(Cause::InvalidPacket)) && self.interstellar.as_ref().is_some_and(|s|
            s.query.is_none() && s.failure.is_none() && s.owner.is_none() && s.reads.len()==domain::READ_COMMANDS.len()
            && s.frames.iter().any(|p|matches!(p.command,27004|27912|21024|16606|10991|11007))) {
            return self.interstellar_read_snapshot().await;
        }
        result
    }
    async fn interstellar_read_snapshot(&mut self)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause>{
        self.interstellar_clock_turn().await?;let began=Instant::now();let end=began+crate::run_scope::live_window(15, 60);
        let floor=self.sequence;let start=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        for command in domain::READ_COMMANDS{self.interstellar_query(command,json!({}),Some(end)).await?;}
        self.interstellar_check(false,false,true)?;if Instant::now()>=end{return Err(Cause::Timeout);}
        let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let(snapshot,time)=domain::native_snapshot(&self.codec,state.invocation.admission.role(),&packets,&reads).map_err(|_|Cause::InvalidPacket)?;
        if crate::spending::server_day(i64::from(time)).ok()!=Some(state.invocation.admission.day()?){return Err(Cause::ScopeChanged);}
        Ok((snapshot,packets,reads,Instant::now()))
    }
    async fn interstellar_preview(&mut self)->Result<domain::Preview,Cause>{
        self.interstellar_clock_turn().await?;let end=Instant::now()+crate::run_scope::live_window(15, 60);
        let floor=self.sequence;let start=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        for command in domain::PREVIEW_COMMANDS{self.interstellar_query(command,json!({}),Some(end)).await?;}
        self.interstellar_check(false,false,true)?;
        let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();
        domain::preview(&self.codec,&packets,&state.reads[start..]).map_err(|_|Cause::InvalidPacket)
    }
    pub(in crate::transport) fn interstellar_socket_entering(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::interstellar::InterstellarSocketGuard>,Failure>{
        let Some(state)=self.interstellar.as_ref()else{return Ok(None);};
        let mutation=mutation(command);if !mutation&&state.control.is_none(){return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]test_point("before-socket",&owner);
        if mutation{self.interstellar_final(&owner,true).map_err(Failure::from)?;}else{self.interstellar_check(true,false,true).map_err(Failure::from)?;}
        let control=if mutation{None}else{
            let(_,held,end,record)=self.interstellar.as_ref().and_then(|state|state.control.as_ref()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if !self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?.control_ready(command)||*held!=command||Instant::now()>=*end||record.as_ref().is_none_or(|record|record.floor!=self.sequence)||owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged.into());}
            Some(record.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?)
        };
        let guard=interstellar_phase!("socket-original-sql",permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.socket_guard(command,self.sequence,body,control.as_ref(),||owner.current())).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]test_point("after-sql",&owner);
        // Recheck the original current source/actor/clock after actual BEGIN
        // wait, while this same Connection remains held through socket write.
        if mutation{
            self.interstellar_final(&owner,true).map_err(Failure::from)?;
            if owner.plan().command()!=command||owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}
            self.interstellar.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?.attempts.push(command);
        }else{
            self.interstellar_check(true,false,true).map_err(Failure::from)?;
            let(_,held,end,record)=self.interstellar.as_ref().and_then(|state|state.control.as_ref()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if !self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?.control_ready(command)||*held!=command||Instant::now()>=*end||record.as_ref()!=control.as_ref()||record.as_ref().is_none_or(|record|record.floor!=self.sequence)||owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged.into());}
        }Ok(Some(guard))
    }
    async fn interstellar_battle(&mut self)->Result<(),Cause>{
        let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;
        let owner=state.owner.as_ref().filter(|owner|owner.plan().is_fight()).ok_or(Cause::ScopeChanged)?;
        let ack=state.frames.iter().rev().find(|packet|packet.command==28600&&packet.data.as_ref().is_some_and(|value|value["code"]==1)).ok_or(Cause::ScopeChanged)?;
        let window=state.battle_window.as_ref().ok_or(Cause::ScopeChanged)?;let began=window.accepted_at;
        let absolute=window.deadline(owner.attempt(),ack.sequence)?.min(state.invocation.admission.deadline()?);
        loop{
            self.interstellar_check(false,false,true)?;let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;
            if Instant::now()>=absolute{return Err(Cause::Timeout);}
            if state.settlement.is_some()&&state.pending.is_empty()&&state.controls.is_empty()&&state.control.is_none(){return Ok(());}
            let end=absolute.min(state.progress_at.unwrap_or(began)+Duration::from_secs(20));if Instant::now()>=end{return Err(Cause::Timeout);}
            let refresh=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at()+Duration::from_secs(6);
            if Instant::now()>=refresh{self.interstellar_query(1199,json!({}),Some(end)).await?;continue;}
            if let Some((trigger,command))=self.interstellar.as_mut().ok_or(Cause::ScopeChanged)?.controls.pop_front(){
                if !matches!(command,10958|20001|20028|20019|20005){return Err(Cause::ScopeChanged);}
                self.interstellar.as_mut().ok_or(Cause::ScopeChanged)?.control=Some((trigger,command,end.min(Instant::now()+Duration::from_secs(10)),None));
                let invocation=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();let body=domain::control_body(&self.codec,command).map_err(|_|Cause::InvalidPacket)?;
                tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),
                    sent=tokio::time::timeout_at(end,self.send(command,&body))=>sent.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?,}continue;
            }
            let invocation=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();let input=self.stonedun_reads.input_counter();
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(refresh.min(end))=>{},
                packet=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                    let packet=packet.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?;let received_at=Instant::now();self.remember_received_at(packet,received_at).map_err(|error|error.cause)?;
                },}
        }
    }
    async fn interstellar_offer(&mut self)->Result<(),Cause>{
        let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;let invocation=state.invocation.clone();
        let received=state.ack_at.ok_or(Cause::ScopeChanged)?;
        let end=(received+Duration::from_secs(20)).min(invocation.admission.deadline()?);
        loop{
            self.interstellar_check(false,false,true)?;
            if self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?.offer.is_some(){return Ok(());}
            if Instant::now()>=end{return Err(Cause::Timeout);}
            let refresh=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at()+Duration::from_secs(6);
            if Instant::now()>=refresh{self.interstellar_query(1199,json!({}),Some(end)).await?;continue;}
            let stop=self.stop.clone();let input=self.stonedun_reads.input_counter();
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(refresh.min(end))=>{},
                packet=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                    let packet=packet.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?;let at=Instant::now();self.remember_received_at(packet,at).map_err(|error|error.cause)?;
                },}
        }
    }
    async fn interstellar_owned(&mut self,invocation:&Arc<Invocation>,report:&mut InterstellarReport)->Result<(),Cause>{
        if invocation.admission.options().dry{
            let value=self.interstellar_preview().await?;report.preview=true;report.before=Some(json!(value));report.after=report.before.clone();return Ok(());
        }
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        let reconcile_only=invocation.admission.reconcile_only();
        let mut team_attempt=None;
        if journal.interstellar_pending().map_err(|_|Cause::ScopeChanged)?{
            report.pending=true;
            team_attempt=journal.pending_star_team().map_err(|_|Cause::ScopeChanged)?;
            if team_attempt.is_none(){return Ok(());}
        }
        let options=invocation.admission.options();let mut progress=domain::Progress::initial();
        tokio::task::yield_now().await;
        let deadline=invocation.admission.deadline()?;
        self.drain_resource_clock_input(&invocation.cancel,deadline).await.map_err(|e|e.cause)?;
        let mut terminal=self.interstellar_snapshot().await.map_err(|cause|{
            #[cfg(all(test,windows))]eprintln!("[interstellar-caretaker-initial-snapshot] cause={cause:?} query={:?} clock_age={:?} cursor={} sequence={}",
                self.interstellar.as_ref().and_then(|state|state.query.as_ref()).map(|query|query.command),
                self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed()),
                self.interstellar.as_ref().map(|state|state.cursor).unwrap_or(0),self.sequence);
            cause
        })?;interstellar_phase!("pin-cycle",invocation.admission.pin_cycle(terminal.0.time,terminal.0.cycle.reset))?;
        if reconcile_only && team_attempt.is_none(){report.preview=true;return Ok(());}
        if let Some(id)=team_attempt {
            report.unverified_team=Some(json!({"observed":terminal.0.team.raw,
                "map":terminal.0.map.raw,"buffs":terminal.0.buffs,"claimed":terminal.0.claimed,
                "heroes":terminal.0.heroes.iter().map(|h|&h.raw).collect::<Vec<_>>(),
                "idle":terminal.0.idle,"time":terminal.0.time,"grantsReplay":false}));
            invocation.current().map_err(|_|Cause::ScopeChanged)?;
            journal.confirm_star_team(&id,&terminal.1,&terminal.2).map_err(|_|Cause::ScopeChanged)?;
            report.pending=false;
            report.unverified_team=None;
            if reconcile_only {
                report.before=Some(terminal.0.evidence());
                report.after=report.before.clone();
                return Ok(());
            }
            terminal=self.interstellar_snapshot().await?;
            invocation.admission.pin_cycle(terminal.0.time,terminal.0.cycle.reset)?;
        }
        progress=interstellar_phase!("first-progress",progress.observed(&terminal.0,options)).map_err(|_|Cause::ScopeChanged)?;
        report.before=Some(terminal.0.evidence());report.after=report.before.clone();
        loop{
            let(before,packets,reads,collected)=terminal;
            progress=interstellar_phase!("progress",progress.observed(&before,options)).map_err(|_|Cause::ScopeChanged)?;
            report.floors=progress.completed_floors.len() as u32;report.all_finished=progress.terminal;report.exhausted=progress.exhausted;
            if !progress.terminal&&!progress.exhausted&&options.fight&&(!before.map.can_reward||before.map.claimed)&&!before.heroes.is_empty()&&before.heroes.iter().all(|hero|hero.hp==0){
                // A second native bag/map/idle/cycle observation proves the
                // terminal. Empty heroes can never enter this branch.
                let second=self.interstellar_snapshot().await?;
                if second.0.map!=before.map||second.0.heroes!=before.heroes||second.0.cycle.reset!=before.cycle.reset
                    ||second.0.idle["is_in_combat"]!=0{return Err(Cause::ScopeChanged);}
                let mut combined_packets=packets;combined_packets.extend_from_slice(&second.1);let mut combined_reads=reads;combined_reads.extend_from_slice(&second.2);
                let(snapshot,_)=domain::native_snapshot(&self.codec,invocation.admission.role(),&combined_packets,&combined_reads).map_err(|_|Cause::ScopeChanged)?;
                if !snapshot.terminal_double{return Err(Cause::ScopeChanged);}
                report.terminal_evidence=Some(json!({"kind":"interstellar-native-all-fallen-double-v1","snapshot":snapshot.evidence(),"reads":combined_reads,
                    "native":combined_packets.iter().map(|packet|json!({"sequence":packet.sequence,"command":packet.command,"body":packet.body.to_vec(),"data":packet.data})).collect::<Vec<_>>(),"grantsReplay":false}));
                report.after=Some(snapshot.evidence());
                terminal=(snapshot,combined_packets,combined_reads,second.3);
                continue;
            }
            let plan=if let Some(plan)=interstellar_phase!("build-plan",domain::Plan::build(&before,options,&progress)).map_err(|_|{report.stopped=Some("星際開拓路线规划失败".into());Cause::ScopeChanged})?{Some(plan)}
                else{domain::Plan::tail_order(&before,options,&progress).map_err(|_|Cause::ScopeChanged)?};
            let Some(plan)=plan else{
                if !progress.terminal&&!progress.exhausted&&options.fight&&before.map.floor>0&&!before.map.claimed{
                    report.stopped=Some(if progress.rounds>=options.rounds{"本次探索预算已用完，下次从新状态继续"}else{"星際開拓无可确认路线，未当作通关"}.into());
                }break;
            };
            let owner=InterstellarOwner(Arc::new(OriginalInterstellar{invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,plan,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
            {let state=self.interstellar.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=Some(owner.clone());state.permit=None;state.controls.clear();state.control_records.clear();state.pending.clear();state.initialized=None;state.settlement=None;state.offer=None;state.battle_window=None;state.ack_at=None;state.progress_at=None;}
            {let pair=interstellar_phase!("create-pair",invocation.admission.cross().lock()).map_err(|_|Cause::ScopeChanged)?;interstellar_phase!("create-journal",invocation.journal.ensure_present()).map_err(|_|Cause::ScopeChanged)?;interstellar_phase!("adopt-journal",pair.adopt_economic_after_original_create(&invocation.journal)).map_err(|_|Cause::ScopeChanged)?;}
            interstellar_phase!("owner-before-reserve",owner.current()).map_err(|_|Cause::ScopeChanged)?;
            let permit=match journal.reserve_interstellar(&owner,||self.interstellar_final(&owner,false).map_err(|cause|cause.to_string())){
                Ok(permit)=>permit,Err(crate::economic::Error::Pending)=>{report.pending=true;return Err(Cause::ScopeChanged);},Err(error)=>{
                    #[cfg(all(test,windows))]eprintln!("[interstellar-caretaker-first-reservation] error={error:?} clock_age={:?}",self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed()));
                    report.stopped=Some(match error {crate::economic::Error::Proof=>"星際開拓登记前的状态核验未通过",crate::economic::Error::Storage=>"星際開拓账本不可用",_=>"星際開拓操作登记失败"}.into());return Err(Cause::ScopeChanged);
                },
            };
            let permit=Arc::new(Mutex::new(permit));self.interstellar.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());
            interstellar_phase!("handed",permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.interstellar_final(&owner,false).map_err(|cause|cause.to_string()))).map_err(|_|{report.stopped=Some("星际操作登记后交接校验失败，未发送".into());Cause::ScopeChanged})?;
            #[cfg(all(test,windows))]test_point("after-handed",&owner);
            let replies=self.interstellar_query(owner.plan().command(),owner.plan().values().clone(),None).await.map_err(|cause|{
                if matches!(cause,Cause::ScopeChanged) && owner.0.wire.load(Ordering::SeqCst)<=1 {
                    report.stopped=Some(if self.sequence!=owner.snapshot().cursor || !self.buffer.is_empty(){
                        "星际发送前收到新数据，未发送"
                    }else if owner.0.collected.elapsed()>=crate::run_scope::live_window(15,60) || owner.0.selected.elapsed()>=crate::run_scope::live_window(10,45){
                        "星际发送前快照已过期，未发送"
                    }else{"星际操作交接后发送校验未通过，未发送"}.into());
                }
                #[cfg(all(test,windows))]eprintln!("[interstellar-first-write-refusal] cause={cause:?} command={} phase={:?} wire={} selected_age={:?} clock_age={:?} cursor={} owner_cursor={} query_written={:?}",owner.plan().command(),owner.plan().phase,owner.0.wire.load(Ordering::SeqCst),owner.0.selected.elapsed(),self.native_clock.as_ref().map(|c|c.original_sampled_at().elapsed()),self.sequence,owner.snapshot().cursor,self.interstellar.as_ref().and_then(|s|s.query.as_ref()).map(|q|q.written));cause
            })?;
            if replies.len()!=1{return Err(Cause::ScopeChanged);}let ack=&replies[0];
            let accepted=ack.data.as_ref().and_then(|value|value[if ack.command==28600{"code"}else{"flag"}].as_u64()).filter(|value|*value<=1).ok_or(Cause::InvalidPacket)?==1;
            if accepted{
                if owner.plan().is_fight(){self.interstellar_battle().await?;}
                else if matches!(owner.plan().phase,domain::Phase::Offer|domain::Phase::SelectShop){self.interstellar_offer().await?;}
            }
            let mut after_tuple=self.interstellar_snapshot().await.map_err(|cause|{
                #[cfg(all(test,windows))]eprintln!("[interstellar-post-snapshot-refusal] cause={cause:?} phase={:?} floor={} query={:?} clock_age={:?}",owner.plan().phase,owner.snapshot().map.floor,self.interstellar.as_ref().and_then(|s|s.query.as_ref()).map(|q|q.command),self.native_clock.as_ref().map(|c|c.original_sampled_at().elapsed()));cause
            })?;
            let state=self.interstellar.as_ref().ok_or(Cause::ScopeChanged)?;let controls=state.control_records.clone();
            let floor=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence;
            let history=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();
            let facts=domain::delivered(&self.codec,owner.snapshot(),&after_tuple.0,owner.plan(),ack,&history,&controls).map_err(|error|{
                if owner.plan().phase==domain::Phase::SaveTeam {
                    let observed=&after_tuple.0;
                    report.unverified_team=Some(json!({
                        "requested":owner.plan().body,
                        "observed":observed.team.raw,
                        "mapChanged":owner.snapshot().map!=observed.map,
                        "heroesChanged":owner.snapshot().heroes!=observed.heroes,
                        "time":observed.time,"grantsReplay":false
                    }));
                }
                #[cfg(all(test,windows))]eprintln!("[interstellar-delivery-refusal] phase={:?} floor={} error={error}",owner.plan().phase,owner.snapshot().map.floor);Cause::ScopeChanged
            })?;
            let cursor=self.sequence;
            #[cfg(all(test,windows))]test_point("before-complete",&owner);
            permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after_tuple.1,&after_tuple.2,&controls,facts.clone(),||{
                self.interstellar_check(false,false,true).map_err(|cause|cause.to_string())?;
                if self.sequence!=cursor||after_tuple.3.elapsed()>=crate::run_scope::live_window(15, 60){return Err("星際開拓原完整后读窗口变化".into());}owner.current()
            }).map_err(|_|Cause::ScopeChanged)?;
            #[cfg(all(test,windows))]test_point("after-complete",&owner);
            report.retain(owner.plan(),&facts);report.after=Some(after_tuple.0.evidence());report.facts.push(facts.clone());
            if !accepted{report.stopped=Some("星際開拓请求被明确拒绝，原状态已独立核实，未重发".into());break;}
            let loss=facts["loss"].as_bool().ok_or(Cause::ScopeChanged)?;
            progress=progress.advance(owner.plan(),&owner.attempt().simple().to_string(),loss).map_err(|_|Cause::ScopeChanged)?;
            if matches!(owner.plan().phase,domain::Phase::Offer|domain::Phase::SelectShop){
                let packet=self.interstellar.as_ref().and_then(|state|state.offer.as_ref()).ok_or(Cause::ScopeChanged)?;
                let offer=domain::Offer::capture(&self.codec,packet,&after_tuple.0.map,after_tuple.0.map.tile(owner.plan().line,owner.plan().index).map_err(|_|Cause::ScopeChanged)?,owner.plan().phase==domain::Phase::Offer).map_err(|_|Cause::ScopeChanged)?;
                if serde_json::to_value(&offer).map_err(|_|Cause::ScopeChanged)?!=facts["offer"]{return Err(Cause::ScopeChanged);}
                after_tuple.0.offer=Some(offer);
            }
            {let state=self.interstellar.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;
                // Only a committed complete prefix leaves memory. Its full
                // original history remains in the unchanged canonical row.
                state.frames=after_tuple.1.clone();state.reads=after_tuple.2.clone();state.bytes=state.frames.iter().map(|packet|packet.body.len()+6).sum();
            }terminal=after_tuple;
        }Ok(())
    }
    pub(in crate::transport) async fn interstellar_message(&mut self,message:InterstellarMessage)->bool{
        let InterstellarMessage{admission,cancel,reply,live}=message;
        let initialized=(||{
            if self.festivalclaim_stage.as_ref().is_some_and(|stage|!stage.reported())||self.festivalclaim_send.is_some()||self.endless2.is_some()||self.pass_native_active()||self.stonedun_battle.is_active()||self.stargod_send.is_some()
                ||self.crossarena.is_some()||self.guildsecret.is_some()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.interstellar.is_some()||self.blackshop.is_some()||self.bossrealm.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()
                ||self.guildboss.is_some()||self.arena235.is_some()||self.guildbox.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some(){return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation{admission,cancel,live,run:uuid::Uuid::new_v4(),journal}))
        })();
        let invocation=match initialized{Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        self.interstellar=Some(InterstellarState{invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None,controls:std::collections::VecDeque::new(),control:None,pending:std::collections::BTreeMap::new(),initialized:None,settlement:None,offer:None,battle_window:None,ack_at:None,progress_at:None,control_records:Vec::new(),attempts:Vec::new()});
        let mut report=InterstellarReport::default();let result=Box::pin(self.interstellar_owned(&invocation,&mut report)).await;let mut entered=false;
        if let Some(owner)=self.interstellar.as_ref().and_then(|state|state.owner.clone()){
            entered=owner.0.wire.load(Ordering::SeqCst)>1;
            if result.is_err(){
                let recovered=(||{
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_interstellar(&owner).map_err(|_|Cause::ScopeChanged)
                })();
                match recovered{
                    Ok(Some(mut original))=>match original.confirmed_original(){
                        Ok(Some((facts,last)))=>{if !report.facts.iter().any(|known|known==&facts){report.retain(owner.plan(),&facts);report.facts.push(facts);}report.after=Some(last);},
                        Ok(None) if !entered=>if original.not_sent().is_err(){report.pending=true;},
                        _=>report.pending=true,
                    },
                    Ok(None) if !entered=>{},_=>report.pending=true,
                }
            }
        }
        if let Err(cause)=result{
            if entered && report.pending {
                report.stopped=Some("星际操作已进入发送流程，结算待核实，未重发".into());
            } else {
                report.stopped.get_or_insert_with(||cause.to_string());
            }
        }
        report.attempted=self.interstellar.as_ref().map(|state|state.attempts.clone()).unwrap_or_default();
        let unfinished=self.interstellar.as_ref().is_some_and(|state|state.query.is_some());let polluted=!self.buffer.is_empty()||(entered&&self.interstellar.as_ref().is_some_and(|state|state.failure.is_some()));
        let fatal=entered&&report.stopped.is_some()||unfinished||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));
        self.interstellar=None;let _=reply.send(Ok(report));fatal
    }
}
impl InterstellarReport{
    fn retain(&mut self,plan:&domain::Plan,facts:&Value){
        if facts["accepted"]!=true{return;}
        let get=|value:&Value|value.as_u64().and_then(|value|u32::try_from(value).ok()).unwrap_or(0);
        match plan.phase{
            domain::Phase::Fight=>{self.battles+=1;if facts["loss"]==true{self.losses+=1;}else{self.wins+=1;}},
            domain::Phase::ChooseRelic=>self.relics+=1,domain::Phase::Chest=>self.chests+=1,
            domain::Phase::Order=>self.order_rewards+=plan.expected_marks.len() as u32,
            domain::Phase::Recover|domain::Phase::Revive|domain::Phase::FreeHire|domain::Phase::AbandonShop=>self.events+=1,_=>{},
        }
        let before=&facts["before"]["map"];let after=&facts["after"]["map"];
        if before["line"]!=after["line"]||before["index"]!=after["index"]{self.moves+=1;}
        if after["is_reward"]==1&&before["is_reward"]!=1{self.floors+=1;}
        self.all_finished=after["floor"]==3&&after["is_reward"]==1;
    }
}
