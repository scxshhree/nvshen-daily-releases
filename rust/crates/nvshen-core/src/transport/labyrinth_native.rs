//! One original Labyrinth invocation on the existing selected Actor/socket.
use super::*;
use crate::{labyrinth as domain,economic::{Journal,labyrinth::LabyrinthPermit},
    login::service::labyrinth::LabyrinthAdmission,settings::recruit::DeferredJournalCustody};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8}};

fn mutation(command:u16)->bool{matches!(command,20605|20608|20610|20620|20633|20635)}
fn observed<T,E:std::fmt::Debug>(point:&'static str,value:Result<T,E>)->Result<T,E>{
    #[cfg(all(test,windows))]
    if let Err(error)=&value{eprintln!("[labyrinth-refusal] point={point} error={error:?}");}

    value
}
#[cfg(all(test,windows))]
thread_local!{static HOOK:std::cell::RefCell<Option<(&'static str,Box<dyn FnOnce(&LabyrinthOwner)>)>>=const{std::cell::RefCell::new(None)};static PARTIAL:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
#[cfg(all(test,windows))]
pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(&LabyrinthOwner)>){HOOK.with(|slot|assert!(slot.borrow_mut().replace((point,hook)).is_none()));}
#[cfg(all(test,windows))]
fn test_point(point:&'static str,owner:&LabyrinthOwner){let hook=HOOK.with(|slot|{let mut slot=slot.borrow_mut();if slot.as_ref().is_some_and(|(expected,_)|*expected==point){slot.take()}else{None}});if let Some((_,hook))=hook{hook(owner);}}
#[cfg(all(test,windows))]
pub(crate) fn partial_next(){PARTIAL.with(|slot|assert!(!slot.replace(true)));}
#[cfg(all(test,windows))]
pub(in crate::transport) fn take_partial(command:u16,bytes:&[u8])->Option<usize>{if mutation(command)&&PARTIAL.with(|slot|slot.replace(false)){Some(bytes.len()-1)}else{None}}
#[cfg(all(test,windows))]
pub(crate) struct HookReset;
#[cfg(all(test,windows))]
impl Drop for HookReset{fn drop(&mut self){HOOK.with(|slot|{slot.borrow_mut().take();});PARTIAL.with(|slot|slot.set(false));}}
#[derive(Clone,Debug)]
pub(crate) struct MerchantShelf {
    pub(crate) start:u32,pub(crate) end:u32,pub(crate) day:i64,pub(crate) shop:domain::Shop,
}
impl MerchantShelf {
    fn observed(snapshot:&domain::Snapshot,day:i64)->Self{
        Self{start:snapshot.base.start,end:snapshot.base.end,day,shop:snapshot.shop.clone()}
    }
    fn matches(&self,current:&Self)->bool{
        (self.start,self.end,self.day)==(current.start,current.end,current.day)
            &&self.shop.catalog==current.shop.catalog
    }
}
pub(crate) enum LabyrinthRoute {
    Exploration,
    MerchantRead,
    MerchantBuy{offer:MerchantShelf,row_id:u32},
}
struct Invocation{admission:LabyrinthAdmission,cancel:CancellationToken,live:Arc<AtomicBool>,run:uuid::Uuid,journal:DeferredJournalCustody,route:LabyrinthRoute}
impl Invocation{
    fn original(&self)->Result<(),String>{self.admission.original()?;self.journal.original()}
    fn current(&self)->Result<(),String>{
        self.original()?;if self.cancel.is_cancelled()||!self.live.load(Ordering::SeqCst){return Err("隕落迷宮原调用已结束".into());}
        self.admission.current()?;self.journal.current()
    }
}
struct OriginalLabyrinth{invocation:Arc<Invocation>,attempt:uuid::Uuid,snapshot:domain::Snapshot,
    plan:domain::Plan,policy:Option<crate::spending::Policy>,packets:Vec<Packet>,reads:Vec<domain::Read>,collected:Instant,selected:Instant,wire:AtomicU8}
#[derive(Clone)]
pub(crate) struct LabyrinthOwner(Arc<OriginalLabyrinth>);
impl LabyrinthOwner{
    pub(crate) fn original(&self)->Result<(),String>{self.0.invocation.original()}
    pub(crate) fn current(&self)->Result<(),String>{self.original()?;self.0.invocation.current()}
    pub(crate) fn never_entered(&self)->Result<(),String>{self.original()?;if self.0.wire.load(Ordering::SeqCst)>1{return Err("隕落迷宮原写入可能已经进入socket".into());}Ok(())}
    pub(crate) fn attempt(&self)->uuid::Uuid{self.0.attempt}
    pub(crate) fn run(&self)->uuid::Uuid{self.0.invocation.run}
    pub(crate) fn admission(&self)->&LabyrinthAdmission{&self.0.invocation.admission}
    pub(crate) fn snapshot(&self)->&domain::Snapshot{&self.0.snapshot}
    pub(crate) fn plan(&self)->&domain::Plan{&self.0.plan}
    pub(crate) fn policy(&self)->Option<&crate::spending::Policy>{self.0.policy.as_ref()}
    pub(crate) fn policy_current_in(&self,db:&rusqlite::Connection)->Result<(),crate::economic::Error>{
        use crate::economic::Error as E;self.current().map_err(|_|E::Proof)?;let amount=self.plan().costs_diamonds();if amount==0{return Ok(());}let original=self.policy().ok_or(E::Proof)?;let current=self.admission().policy().map_err(|_|E::Proof)?;
        if serde_json::to_value(original).ok()!=serde_json::to_value(&current).ok(){return Err(E::Changed);}let identity=self.admission().identity().map_err(|_|E::Proof)?;let day=self.admission().day().map_err(|_|E::Proof)?;
        let(total,category):(u64,u64)=db.query_row("SELECT COALESCE(SUM(spent),0),COALESCE(SUM(CASE WHEN category=? THEN spent ELSE 0 END),0) FROM entries WHERE identity=? AND day=? AND state IN ('confirmed','accounted')",rusqlite::params![self.plan().category(),identity,day],|row|Ok((row.get(0)?,row.get(1)?))).map_err(|_|E::Storage)?;
        if total.checked_add(amount).is_none_or(|sum|sum>current.day_limit)||category.checked_add(amount).is_none_or(|sum|sum>current.categories.get(self.plan().category()).copied().unwrap_or(0)){return Err(E::Changed);}self.current().map_err(|_|E::Proof)
    }
    pub(crate) fn packets(&self)->&[Packet]{&self.0.packets}
    pub(crate) fn reads(&self)->&[domain::Read]{&self.0.reads}
    pub(crate) fn path(&self)->&std::path::Path{self.0.invocation.journal.path()}
    pub(crate) fn journal_current(&self)->Result<(),String>{self.original()?;self.0.invocation.journal.current()}
}
struct Query{command:u16,body:Vec<u8>,floor:u64,began:Instant,replies:Vec<Packet>,written:bool,wire:Option<Vec<u8>>,last_received:Option<(u64,Instant)>,battle_read:bool}
pub(in crate::transport) struct LabyrinthState{invocation:Arc<Invocation>,cursor:u64,frames:Vec<Packet>,bytes:usize,
    failure:Option<Cause>,query:Option<Query>,reads:Vec<domain::Read>,owner:Option<LabyrinthOwner>,permit:Option<Arc<Mutex<LabyrinthPermit>>>,
    controls:std::collections::VecDeque<(u64,u16)>,control:Option<(u64,u16,Instant,Option<domain::Control>)>,
    pending:std::collections::BTreeMap<u16,u64>,initialized:Option<u64>,settlement:Option<Packet>,offer:Option<Packet>,
    battle_window:Option<BattleWindow>,ack_at:Option<Instant>,progress_at:Option<Instant>,control_records:Vec<domain::Control>,attempts:Vec<u16>}
impl LabyrinthState{
    pub(in crate::transport) fn remember(&mut self,codec:&Codec,packet:&Packet,observed_at:Instant){
        let result=(||{
            self.invocation.original().map_err(|_|Cause::ScopeChanged)?;
            if self.cursor.checked_add(1)!=Some(packet.sequence)||self.frames.len()>=8192{return Err(Cause::ScopeChanged);}
            self.cursor=packet.sequence;self.bytes=self.bytes.checked_add(packet.body.len()+6).filter(|bytes|*bytes<=32*1024*1024).ok_or(Cause::ScopeChanged)?;
            let value=domain::native(codec,packet).map_err(|_|Cause::InvalidPacket)?;self.frames.push(packet.clone());
            if let Some(query)=self.query.as_mut().filter(|query|query.written&&packet.sequence>query.floor){query.last_received=Some((packet.sequence,observed_at));}
            if matches!(packet.command,10310|10102){return Err(Cause::ScopeChanged);}
            // A room action can push its new state before the acknowledgement.
            // Retain the pushes in history; only the independent post-action
            // requests may supply the wallet, floor, room and team snapshots.
            let during_action = self.owner.as_ref().is_some_and(|owner|
                owner.0.wire.load(Ordering::SeqCst)==2 && self.query.as_ref()
                    .is_none_or(|query|query.command==owner.plan().command() && query.written));
            let related=match packet.command{
                10302 if during_action => {
                    if !crate::login::gateway::valid_assets(value){return Err(Cause::InvalidPacket);}
                    None
                }
                20600|20601|20602|20604|20609|20632|20634 if during_action => None,
                10301|10302=>Some(10300),10504=>Some(10500),10505=>Some(10501),
                1199|10500..=10503|11000|20600|20601|20602|20604|20609|20632|20634|20030|20605|20608|20610|20620|20633|20635=>Some(packet.command),_=>None};
            if let Some(command)=related{
                let query=self.query.as_mut().filter(|query|query.command==command&&query.written&&packet.sequence>query.floor).ok_or(Cause::ScopeChanged)?;
                if !matches!(packet.command,10504|10505|11000)&&query.replies.iter().any(|old|old.command==packet.command)
                    ||matches!(packet.command,10504|10505)&&!query.replies.iter().any(|old|old.command==command)
                    ||packet.command==11000&&query.replies.iter().any(|old|old.body==packet.body){return Err(Cause::ScopeChanged);}query.replies.push(packet.clone());
            }
            if mutation(packet.command){
                let owner=self.owner.as_ref().filter(|owner|owner.plan().command()==packet.command&&owner.0.wire.load(Ordering::SeqCst)==2).ok_or(Cause::ScopeChanged)?;
                self.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?.ack(packet).map_err(|_|Cause::ScopeChanged)?;
                self.ack_at=Some(observed_at);let accepted=value["code"].as_u64().filter(|code|*code<=if packet.command==20620{2}else{1}).ok_or(Cause::InvalidPacket)?;
                if packet.command==20620&&(value["room_id"]!=owner.plan().room||value["action"]!=owner.plan().body["action"]){return Err(Cause::ScopeChanged);}
                if owner.plan().is_battle()&&accepted>0{if self.battle_window.is_some(){return Err(Cause::ScopeChanged);}self.battle_window=Some(BattleWindow::accepted(owner.attempt(),packet.sequence,observed_at)?);self.progress_at=Some(observed_at);}
            }
            if matches!(packet.command,20621|20623|20627|20628|20630|20631){
                let owner=self.owner.as_ref().filter(|owner|owner.0.wire.load(Ordering::SeqCst)==2&&owner.plan().needs_detail()==Some(packet.command)).ok_or(Cause::ScopeChanged)?;
                if self.offer.is_some(){return Err(Cause::ScopeChanged);}if packet.command==20627&&value["evt_id"]!=owner.plan().event{return Err(Cause::ScopeChanged);}self.offer=Some(packet.clone());
            }
            if packet.command==20006{
                let owner=self.owner.as_ref().filter(|owner|owner.0.wire.load(Ordering::SeqCst)==2&&owner.plan().is_battle()).ok_or(Cause::ScopeChanged)?;
                if self.battle_window.is_none()||self.settlement.is_some()||!self.pending.is_empty()||!self.controls.is_empty()||self.control.is_some()
                    ||value["combat_type"]!=6||value["room_id"]!=0&&value["room_id"]!=owner.plan().room{return Err(Cause::ScopeChanged);}self.settlement=Some(packet.clone());return Ok(());
            }
            if matches!(packet.command,10957|20001|20028|20013|20027|20020|20002|20004){
                let owner=self.owner.as_ref().filter(|owner|owner.0.wire.load(Ordering::SeqCst)==2&&owner.plan().is_battle()).ok_or(Cause::ScopeChanged)?;
                if self.battle_window.is_none()||self.settlement.is_some(){return Err(Cause::ScopeChanged);}
                if matches!(packet.command,20001|20028){let floor=self.pending.remove(&packet.command).ok_or(Cause::ScopeChanged)?;if packet.sequence<=floor||value["code"]!=1{return Err(Cause::ScopeChanged);}}
                else{let command=match packet.command{10957=>10958,20013=>20028,20027|20020=>20001,20002=>20019,20004=>20005,_=>return Err(Cause::ScopeChanged)};
                    if packet.command!=10957&&value["combat_type"]!=6{return Err(Cause::ScopeChanged);}if matches!(packet.command,20013|20027|20020){if !self.pending.is_empty()||self.controls.iter().any(|(_,command)|*command!=10958)||self.control.as_ref().is_some_and(|(_,command,_,_)|*command!=10958){return Err(Cause::ScopeChanged);}self.initialized=Some(packet.sequence);}
                    if matches!(packet.command,20002|20004)&&self.initialized.is_none(){return Err(Cause::ScopeChanged);}self.progress_at=Some(observed_at);self.controls.push_back((packet.sequence,command));}
                if self.controls.len()>256{return Err(Cause::ScopeChanged);}
            }Ok(())
        })();if let Err(cause)=result{
            #[cfg(all(test,windows))]
            eprintln!("[labyrinth-refusal] point=remember command={} sequence={} query={:?} wire={:?} error={cause:?}",packet.command,packet.sequence,self.query.as_ref().map(|q|(q.command,q.floor,q.written)),self.owner.as_ref().map(|owner|owner.0.wire.load(Ordering::SeqCst)));
            self.failure.get_or_insert(cause);
        }
    }
}
pub(in crate::transport) struct LabyrinthMessage{admission:LabyrinthAdmission,cancel:CancellationToken,reply:oneshot::Sender<Result<LabyrinthReport,Error>>,live:Arc<AtomicBool>,route:LabyrinthRoute}
impl LabyrinthMessage{pub(in crate::transport) fn disconnected(self){let _=self.reply.send(Err(Error::before(Cause::Disconnected)));}}
struct CallerLife(Arc<AtomicBool>);
impl Drop for CallerLife{fn drop(&mut self){self.0.store(false,Ordering::SeqCst);}}
#[derive(Default)]
pub(crate) struct LabyrinthReport{team_delta:Option<String>,stage:&'static str,pub(crate) rooms:u32,pub(crate) fights:u32,pub(crate) events:u32,pub(crate) floors:u32,pub(crate) claims:Vec<u32>,pub(crate) preview:bool,pub(crate) idle:bool,pub(crate) all_finished:bool,pub(crate) pending:bool,pub(crate) stopped:Option<String>,incomplete_reason:Option<String>,pub(crate) merchant_shelf:Option<(MerchantShelf,bool)>,pub(crate) merchant_bought:bool,before:Option<Value>,after:Option<Value>,facts:Vec<Value>,attempted:Vec<u16>,recovered:Option<(u8,u8,domain::Phase)>}
impl LabyrinthReport{
    pub(crate) fn caretaker_attempted(&self)->bool{!self.attempted.is_empty()}
    pub(crate) fn merchant_attempted(&self)->bool{self.attempted.contains(&20633)}
    pub(crate) fn merchant_spending_summary(&self)->Option<Value>{
        let facts=self.facts.iter().find(|fact|fact["phase"]=="MerchantBuy"&&fact["accepted"]==true)?;
        Some(json!({"diamondSpent":facts["resources"]["diamondSpent"],"diamondIncome":facts["resources"]["diamondIncome"]}))
    }
    pub(crate) fn detail(&self) -> String {
        let mut text = format!("隕落迷宮确认完成{}房、获胜{}场、领取{}档宝箱", self.rooms, self.fights, self.claims.len());
        if let Some((floor,room,phase))=self.recovered { let task=match phase {domain::Phase::Fight=>"上次战斗",domain::Phase::Guess=>"旧猜拳，未重发",domain::Phase::QuestionDetail=>"上次查看题目，未计作答题",domain::Phase::DialogueDetail=>"上次查看对话，未计作选择",_=>"免费事件，未重发"};
            text.push_str(&format!("；已回读核对第{floor}层第{room}房{task}"));
        }
        if self.floors>0 {
            text.push_str(&format!("；已进入下一层{}次",self.floors));
        }
        let mut net = 0i128;
        let mut guesses = 0;
        for fact in &self.facts {
            if fact["phase"] != "Guess" || fact["accepted"] != true { continue; }
            let resources = &fact["resources"];
            if let (Some(spent), Some(income)) = (resources["diamondSpent"].as_u64(), resources["diamondIncome"].as_u64()) {
                if spent > 0 {
                    net += i128::from(income) - i128::from(spent);
                    guesses += 1;
                }
            }
        }
        if guesses > 0 { text.push_str(&format!("；猜拳{guesses}次，钻石净变动{net:+}")); }
        if self.idle { text.push_str("；本轮尚未开放或已经结束"); }
        else if self.preview { text.push_str("；仅预览"); }
        else if self.all_finished { text.push_str("；本轮全部完成"); }
        text
    }
    pub(crate) fn incomplete_reason(&self) -> &str {
        self.incomplete_reason.as_deref().unwrap_or("本轮尚未全部完成，已保留确认进度")
    }
    pub(crate) fn done(&self)->usize{self.rooms as usize+self.claims.len()}
    pub(crate) fn evidence(&self)->Value{json!({"kind":"labyrinth-native-full-v1","before":self.before,"after":self.after,"attemptedCommands":self.attempted,"facts":self.facts,"rooms":self.rooms,"fights":self.fights,"events":self.events,"floors":self.floors,"claimed":self.claims,"preview":self.preview,"idle":self.idle,"pending":self.pending,"complete":self.all_finished,"grantsReplay":false})}
}
impl Session{
    pub(crate) async fn run_labyrinth(&self,admission:LabyrinthAdmission,cancel:&CancellationToken)->Result<LabyrinthReport,Error>{
        self.run_labyrinth_route(admission,cancel,LabyrinthRoute::Exploration).await
    }
    pub(crate) async fn run_labyrinth_route(&self,admission:LabyrinthAdmission,cancel:&CancellationToken,route:LabyrinthRoute)->Result<LabyrinthReport,Error>{
        admission.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
        if cancel.is_cancelled()||self.scope_nonce()!=admission.nonce()||!self.is_connected(){return Err(Error::before(Cause::ScopeChanged));}
        let live=Arc::new(AtomicBool::new(true));let _caller=CallerLife(live.clone());let(reply,received)=oneshot::channel();
        tokio::select!{biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::Labyrinth(Box::new(LabyrinthMessage{admission,cancel:cancel.clone(),reply,live,route})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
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
    fn labyrinth_check(&mut self,control:bool,refresh:bool,drain:bool)->Result<(),Cause>{
        let bundled=Codec::bundled().map_err(|_|Cause::InvalidPacket)?;
        for command in[1197u16,1199,10300,10301,10302,10305,10500,10501,10502,10503,10504,10505,10510,10511,10512,11000,
            10957,10958,20001,20002,20004,20005,20006,20013,20019,20020,20027,20028,20030,
            20600,20601,20602,20603,20604,20605,20606,20608,20609,20610,20620,20621,20623,20624,20625,20627,20628,20630,20631,20632,20633,20634,20635]{
            if self.codec.schema.send.get(&command.to_string())!=bundled.schema.send.get(&command.to_string())
                ||self.codec.schema.recv.get(&command.to_string())!=bundled.schema.recv.get(&command.to_string()){return Err(Cause::InvalidPacket);}
        }
        let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure{return Err(cause);}
        let invocation=state.invocation.clone();
        if invocation.cancel.is_cancelled()||invocation.admission.cancel().is_cancelled()||!invocation.live.load(Ordering::SeqCst)||self.stop.is_cancelled(){return Err(Cause::Cancelled);}
        observed("check-original-current",invocation.current()).map_err(|_|Cause::ScopeChanged)?;
        if drain{self.drain_recruit_input().map_err(|error|{error.cause})?;}
        let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(cause)=state.failure{return Err(cause);}
        if state.cursor!=self.sequence||drain&&!self.buffer.is_empty(){return Err(Cause::ScopeChanged);}
        observed("check-actor",invocation.admission.check_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),control,refresh)).map_err(|cause|{
            #[cfg(all(test,windows))]
            eprintln!("[labyrinth-clock-context] control={control} refresh={refresh} cursor={} sample_age={:?} query={:?}",self.sequence,self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed()),self.labyrinth.as_ref().and_then(|state|state.query.as_ref()).map(|query|(query.command,query.began.elapsed(),query.written)));
            cause
        })?;
        if Instant::now()>=invocation.admission.deadline()?{return Err(Cause::ScopeChanged);}
        observed("check-final-current",invocation.current()).map_err(|_|Cause::ScopeChanged)
    }
    fn labyrinth_final(&mut self,owner:&LabyrinthOwner,own_output:bool)->Result<(),Cause>{
        observed("final-owner",owner.current()).map_err(|_|Cause::ScopeChanged)?;observed("final-actor",self.labyrinth_check(true,false,true))?;
        let now=owner.admission().native_now(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;
        if !owner.plan().original_time(now){return observed("final-plan-time",Err(Cause::ScopeChanged));}
        let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;
        if state.owner.as_ref().is_none_or(|held|!Arc::ptr_eq(&held.0,&owner.0))
            ||!state.invocation.admission.same(owner.admission())||self.sequence!=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence
            ||!self.buffer.is_empty()||owner.0.collected.elapsed()>=crate::run_scope::live_window(15, 60)||owner.0.selected.elapsed()>=crate::run_scope::live_window(10, 45)
            ||!own_output&&owner.0.wire.load(Ordering::SeqCst)!=0{
            #[cfg(all(test,windows))]eprintln!("[labyrinth-final-context] cursor={} expected={:?} buffered={} collected_age={:?} selected_age={:?} wire={} own_output={own_output}",self.sequence,owner.packets().last().map(|p|p.sequence),self.buffer.len(),owner.0.collected.elapsed(),owner.0.selected.elapsed(),owner.0.wire.load(Ordering::SeqCst));
            return observed("final-original-window",Err(Cause::ScopeChanged));
        }
        if let Some(query)=&state.query{if query.command!=owner.plan().command()||query.floor!=self.sequence
            ||query.body!=self.codec.encode(owner.plan().command(),owner.plan().values()).map_err(|_|Cause::InvalidPacket)?
            ||Instant::now()>=query.began+crate::run_scope::live_window(6,15){return Err(Cause::ScopeChanged);}}
        owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn labyrinth_before_send(&mut self,command:u16,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure>{
        let Some(state)=&self.labyrinth else{if mutation(command){return Err(Cause::ScopeChanged.into());}return Ok(None);};
        if let Some((_,held,end,_))=&state.control{
            if *held!=command||body!=domain::control_body(&self.codec,command).map_err(|_|Failure::from(Cause::InvalidPacket))?||Instant::now()>=*end{return Err(Cause::ScopeChanged.into());}
            let admission=state.invocation.admission.clone();self.labyrinth_check(true,false,true).map_err(Failure::from)?;
            return admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged));
        }
        let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command||query.body!=body||query.floor!=self.sequence||query.written{return Err(Cause::ScopeChanged.into());}
        let admission=state.invocation.admission.clone();
        if mutation(command){let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;self.labyrinth_final(&owner,false).map_err(Failure::from)?;}
        else{self.labyrinth_check(false,command==1199,false).map_err(Failure::from)?;}
        admission.send_permit().map(Some).map_err(|_|Failure::from(Cause::ScopeChanged))
    }
    pub(in crate::transport) fn labyrinth_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure>{
        let Some(state)=&self.labyrinth else{return Ok(());};
        if let Some((trigger,held,end,record))=&state.control{
            if *held!=command||body!=domain::control_body(&self.codec,command).map_err(|_|Failure::from(Cause::InvalidPacket))?||Instant::now()>=*end||record.is_some(){return Err(Cause::ScopeChanged.into());}
            let trigger=*trigger;self.labyrinth_check(true,false,true).map_err(Failure::from)?;
            let proof=domain::Control{trigger,command,floor,through:floor,body:body.to_vec(),wire:wire.to_vec()};
            let state=self.labyrinth.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let packet=state.frames.iter().find(|packet|packet.sequence==trigger).cloned().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.control_wire(&proof,&packet,||owner.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.labyrinth.as_mut().and_then(|state|state.control.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?.3=Some(proof);return Ok(());
        }
        if mutation(command){
            let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire(floor,body,wire).map_err(|e|{Failure::from(Cause::ScopeChanged)})?;
            self.labyrinth_final(&owner,true).map_err(Failure::from)?;
        }else{self.labyrinth_check(false,command==1199,false).map_err(Failure::from)?;}
        let query=self.labyrinth.as_mut().and_then(|state|state.query.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.floor!=floor||query.body!=body||query.wire.is_some(){return Err(Cause::ScopeChanged.into());}query.wire=Some(wire.to_vec());Ok(())
    }
    pub(in crate::transport) fn labyrinth_written(&mut self,command:u16)->Result<(),Failure>{
        let Some(state)=&mut self.labyrinth else{return Ok(());};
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
    pub(in crate::transport) fn labyrinth_signing_time(&self,command:u16,body:&[u8])->Result<Option<u32>,Failure>{
        let Some(state)=&self.labyrinth else{return Ok(None);};
        let control=if let Some((_,held,_,_))=&state.control{if *held!=command{return Err(Cause::ScopeChanged.into());}true}else{
            let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
            if query.command!=command||query.body!=body||query.written||query.floor!=self.sequence{return Err(Cause::ScopeChanged.into());}mutation(command)
        };
        state.invocation.admission.signing_time(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst),command==1199,control).map(Some).map_err(Failure::from)
    }
    fn labyrinth_query_limit(&self,end:Instant,bound:Option<Instant>)->Result<Instant,Cause>{
        let mut end=bound.map_or(end,|bound|bound.min(end));let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;
        if let Some(window)=state.battle_window.as_ref().filter(|_|state.settlement.is_none()){
            end=end.min(window.end).min(state.progress_at.unwrap_or(window.accepted_at)+Duration::from_secs(20));
        }Ok(end)
    }
    async fn labyrinth_clock_turn(&mut self)->Result<(),Cause>{
        let sampled=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at();
        let end=(sampled+Duration::from_secs(1)).min(self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.deadline()?);
        while Instant::now()<end{
            self.labyrinth_check(false,true,true)?;let invocation=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=self.stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(end.min(Instant::now()+Duration::from_millis(100)))=>{}}
        }self.labyrinth_check(false,true,true)
    }
    async fn labyrinth_query(&mut self,command:u16,values:Value,bound:Option<Instant>)->Result<Vec<Packet>,Cause>{
        if !matches!(command,1199|10300|10500..=10503|11000|20030|20600|20601|20602|20604|20605|20608|20609|20610|20620|20632|20633|20634|20635){return Err(Cause::ScopeChanged);}
        let route=&self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.invocation.route;
        match route {
            LabyrinthRoute::Exploration if command==20633=>return Err(Cause::ScopeChanged),
            LabyrinthRoute::Exploration=>{},
            LabyrinthRoute::MerchantBuy{row_id,..} if command==20633&&values==json!({"id":row_id})=>{},
            _ if !domain::MERCHANT_READ_COMMANDS.contains(&command)=>return Err(Cause::ScopeChanged),
            _=>{},
        }
        if !mutation(command)&&values!=json!({}){return Err(Cause::ScopeChanged);}
        if !mutation(command) {
            let invocation=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();
            let deadline=self.labyrinth_query_limit(invocation.admission.deadline()?,bound)?;
            self.drain_resource_clock_input(&invocation.cancel,deadline).await.map_err(|e|e.cause)?;
        }
        // Read-only queries already drained partial frames asynchronously above.
        // Keep the synchronous final input guard for mutations.
        let writing=mutation(command);
        observed("query-precheck",self.labyrinth_check(writing,command==1199,writing))?;
        let began=Instant::now();let body=self.codec.encode(command,&values).map_err(|_|Cause::InvalidPacket)?;
        let state=self.labyrinth.as_mut().ok_or(Cause::ScopeChanged)?;if state.query.is_some(){return Err(Cause::ScopeChanged);}
        if state.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)==2)&&state.battle_window.is_none(){state.progress_at=None;}
        let invocation=state.invocation.clone();let send_budget=if mutation(command){crate::run_scope::live_window(6,15)}else{Duration::from_secs(6)};
        let end=(began+send_budget).min(invocation.admission.deadline()?);
        let battle_read=state.owner.as_ref().is_some_and(|owner|owner.0.wire.load(Ordering::SeqCst)==2);
        state.query=Some(Query{command,body:body.clone(),floor:self.sequence,began,replies:Vec::new(),written:false,wire:None,last_received:None,battle_read});
        let send_end=self.labyrinth_query_limit(end,bound)?;if began>=send_end{return Err(Cause::Timeout);}let stop=self.stop.clone();
        if matches!(command,10500..=10503){
            let packets=tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(send_end,self.collect_bag(command))=>value.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?,};
            self.labyrinth_check(false,false,true)?;
            let query=self.labyrinth.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
            if query.replies.len()!=packets.len()||query.replies.iter().zip(&packets).any(|(a,b)|a.sequence!=b.sequence||a.command!=b.command||a.body!=b.body){return Err(Cause::ScopeChanged);}
        }else{
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),
                value=tokio::time::timeout_at(send_end,self.send(command,&body))=>observed("query-write",value.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause))?,}
            // Journal validation happens before the write. Give the reply its own window.
            let end=if mutation(command){(Instant::now()+Duration::from_secs(6)).min(invocation.admission.deadline()?)}else{end};
            let expected=if command==10300{vec![10301,10302]}else{vec![command]};let quiet=Duration::from_millis(250);let mut clock_precheck=true;
            loop{
                let query=self.labyrinth.as_ref().and_then(|state|state.query.as_ref()).ok_or(Cause::ScopeChanged)?;
                // Some servers return the native guess result and room update
                // without a separate event ack. Prefer an explicit ack when present.
                let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;
                let has_guess_result=command==20620 && query.written && state.offer.as_ref().is_some_and(|push|
                    push.sequence>query.floor && state.owner.as_ref().is_some_and(|owner|owner.plan().result_push(push.command)));
                let ready=has_guess_result || expected.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command));
                // Once the exact battle has a durable, positive response it
                // owns subsequent playback. Do not wait for a quiet socket:
                // the server is waiting for our ready response at this point.
                if command==20620 && ready && state.battle_window.is_some() {
                    if let Some(cause)=state.failure{return Err(cause);}
                    break;
                }
                let receive_end=self.labyrinth_query_limit(end,bound)?;let original_last=query.last_received;
                let complete=ready&&self.buffer.is_empty()&&original_last.is_some_and(|(_,at)|Instant::now()>=at+quiet&&at+quiet<=receive_end);
                if Instant::now()>=receive_end||complete{
                    if !complete{return Err(Cause::Timeout);}let through=self.sequence;
                    self.labyrinth_check(false,false,true)?;self.drain_recruit_input().map_err(|error|error.cause)?;
                    let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;if let Some(cause)=state.failure{return Err(cause);}
                    let query=state.query.as_ref().ok_or(Cause::ScopeChanged)?;
                    if self.sequence!=through||query.last_received!=original_last{if Instant::now()>=receive_end{return Err(Cause::Timeout);}continue;}
                    if !self.buffer.is_empty()||Instant::now()>=self.labyrinth_query_limit(end,bound)?{return Err(Cause::Timeout);}break;
                }
                self.labyrinth_check(false,command==1199&&clock_precheck,false)?;if ready{clock_precheck=false;}
                let due=if ready&&self.buffer.is_empty(){original_last.ok_or(Cause::ScopeChanged)?.1+quiet}else{receive_end};let input=self.stonedun_reads.input_counter();
                tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(due.min(receive_end))=>{},
                    value=self.read_actor_observed_packet(&input)=>{
                        let packet=value.map_err(|error|error.cause)?;let received_at=Instant::now();self.remember_received_at(packet,received_at).map_err(|error|error.cause)?;clock_precheck=!ready;
                    },}
            }
        }
        let state=self.labyrinth.as_mut().ok_or(Cause::ScopeChanged)?;let query=state.query.take().ok_or(Cause::ScopeChanged)?;
        if !mutation(command){let wire=query.wire.ok_or(Cause::ScopeChanged)?;
            if query.battle_read{state.control_records.push(domain::Control{trigger:0,command,floor:query.floor,through:self.sequence,body:query.body.clone(),wire:wire.clone()});}
            state.reads.push(domain::Read{command,floor:query.floor,through:self.sequence,body:query.body,wire});}
        if command==20620 && query.replies.is_empty() {
            let push=state.offer.as_ref().filter(|push|push.sequence>query.floor &&
                state.owner.as_ref().is_some_and(|owner|owner.plan().result_push(push.command)))
                .ok_or(Cause::ScopeChanged)?;
            // Persist the actual result, never a synthetic event acknowledgement.
            state.permit.as_ref().ok_or(Cause::ScopeChanged)?.try_lock().map_err(|_|Cause::ScopeChanged)?
                .ack(push).map_err(|_|Cause::ScopeChanged)?;
            return Ok(vec![push.clone()]);
        }
        Ok(query.replies)
    }
    async fn labyrinth_snapshot(&mut self)->Result<(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Cause>{
        self.labyrinth_clock_turn().await?;
        let floor=self.sequence;let start=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.reads.len();
        let merchant=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.invocation.admission.merchant();
        let commands:&[u16]=if merchant{&domain::MERCHANT_READ_COMMANDS}else{&domain::READ_COMMANDS};
        // Every original query retains its own bound; actual 1199 reads refresh
        // the same lineage between groups, without a whole-snapshot timeout.
        for &command in commands{self.labyrinth_query(command,json!({}),None).await?;}
        self.labyrinth_check(false,false,true)?;
        let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;
        let packets=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();let reads=state.reads[start..].to_vec();
        let read=if merchant{domain::merchant_snapshot}else{domain::snapshot};
        let snapshot=read(&self.codec,state.invocation.admission.role(),&packets,&reads).map_err(|_|Cause::InvalidPacket)?;
        if crate::spending::server_day(i64::from(snapshot.time)).ok()!=Some(state.invocation.admission.day()?){return Err(Cause::ScopeChanged);}
        Ok((snapshot,packets,reads,Instant::now()))
    }
    pub(in crate::transport) fn labyrinth_socket_entering(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::labyrinth::LabyrinthSocketGuard>,Failure>{
        let Some(state)=self.labyrinth.as_ref()else{return Ok(None);};
        let mutation=mutation(command);if !mutation&&state.control.is_none(){return Ok(None);}
        let owner=state.owner.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]test_point("before-socket",&owner);
        if mutation{self.labyrinth_final(&owner,true).map_err(Failure::from)?;}else{self.labyrinth_check(true,false,true).map_err(Failure::from)?;}
        let control=if mutation{None}else{
            let(_,held,end,record)=self.labyrinth.as_ref().and_then(|state|state.control.as_ref()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if *held!=command||Instant::now()>=*end||record.as_ref().is_none_or(|record|record.floor!=self.sequence)||owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged.into());}
            Some(record.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?)
        };
        let guard=permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.socket_guard(command,self.sequence,body,control.as_ref(),||owner.current()).map_err(|e|{Failure::from(Cause::ScopeChanged)})?;
        #[cfg(all(test,windows))]test_point("after-sql",&owner);
        // Recheck the original current source/actor/clock after actual BEGIN
        // wait, while this same Connection remains held through socket write.
        if mutation{
            self.labyrinth_final(&owner,true).map_err(Failure::from)?;
            if owner.plan().command()!=command||owner.0.wire.compare_exchange(1,3,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err(Cause::ScopeChanged.into());}
            self.labyrinth.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?.attempts.push(command);
        }else{
            self.labyrinth_check(true,false,true).map_err(Failure::from)?;
            let(_,held,end,record)=self.labyrinth.as_ref().and_then(|state|state.control.as_ref()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if *held!=command||Instant::now()>=*end||record.as_ref()!=control.as_ref()||record.as_ref().is_none_or(|record|record.floor!=self.sequence)||owner.0.wire.load(Ordering::SeqCst)!=2{return Err(Cause::ScopeChanged.into());}
        }Ok(Some(guard))
    }
    async fn labyrinth_battle(&mut self)->Result<(),Cause>{
        let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;
        let owner=state.owner.as_ref().filter(|owner|owner.plan().is_battle()).ok_or(Cause::ScopeChanged)?;
        let ack=state.frames.iter().rev().find(|packet|packet.command==20620&&packet.data.as_ref().is_some_and(|value|value["code"]==1||value["code"]==2)).ok_or(Cause::ScopeChanged)?;
        let window=state.battle_window.as_ref().ok_or(Cause::ScopeChanged)?;let began=window.accepted_at;
        let absolute=window.deadline(owner.attempt(),ack.sequence)?.min(state.invocation.admission.deadline()?);
        let cancel=state.invocation.cancel.clone();
        loop{
            let progress=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.progress_at.unwrap_or(began);
            let until=absolute.min(progress+Duration::from_secs(20));
            if Instant::now()>=until{return Err(Cause::Timeout);}
            self.drain_resource_clock_input(&cancel,until).await.map_err(|e|e.cause)?;
            self.labyrinth_check(false,false,false)?;let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;
            if Instant::now()>=absolute{return Err(Cause::Timeout);}
            if state.settlement.is_some()&&state.pending.is_empty()&&state.controls.is_empty()&&state.control.is_none(){return Ok(());}
            let end=absolute.min(state.progress_at.unwrap_or(began)+Duration::from_secs(20));if Instant::now()>=end{return Err(Cause::Timeout);}
            let refresh=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at()+Duration::from_secs(6);
            if Instant::now()>=refresh{self.labyrinth_query(1199,json!({}),Some(end)).await?;continue;}
            if let Some((trigger,command))=self.labyrinth.as_mut().ok_or(Cause::ScopeChanged)?.controls.pop_front(){
                if !matches!(command,10958|20001|20028|20019|20005){return Err(Cause::ScopeChanged);}
                self.labyrinth.as_mut().ok_or(Cause::ScopeChanged)?.control=Some((trigger,command,end.min(Instant::now()+Duration::from_secs(10)),None));
                let invocation=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();let body=domain::control_body(&self.codec,command).map_err(|_|Cause::InvalidPacket)?;
                tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),
                    sent=tokio::time::timeout_at(end,self.send(command,&body))=>sent.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?,}continue;
            }
            let invocation=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.invocation.clone();let stop=self.stop.clone();let input=self.stonedun_reads.input_counter();
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(refresh.min(end))=>{},
                packet=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                    let packet=packet.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?;let received_at=Instant::now();self.remember_received_at(packet,received_at).map_err(|error|error.cause)?;
                },}
        }
    }
    async fn labyrinth_offer(&mut self)->Result<(),Cause>{
        let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;let invocation=state.invocation.clone();
        let received=state.ack_at.ok_or(Cause::ScopeChanged)?;
        let end=(received+Duration::from_secs(8)).min(invocation.admission.deadline()?);
        loop{
            self.labyrinth_check(false,false,true)?;
            if self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?.offer.is_some(){return Ok(());}
            if Instant::now()>=end{return Err(Cause::Timeout);}
            let refresh=self.native_clock.as_ref().ok_or(Cause::ScopeChanged)?.original_sampled_at()+Duration::from_secs(6);
            if Instant::now()>=refresh{self.labyrinth_query(1199,json!({}),Some(end)).await?;continue;}
            let stop=self.stop.clone();let input=self.stonedun_reads.input_counter();
            tokio::select!{biased;_=invocation.cancel.cancelled()=>return Err(Cause::Cancelled),_=stop.cancelled()=>return Err(Cause::Disconnected),_=tokio::time::sleep_until(refresh.min(end))=>{},
                packet=tokio::time::timeout_at(end,self.read_actor_observed_packet(&input))=>{
                    let packet=packet.map_err(|_|Cause::Timeout)?.map_err(|error|error.cause)?;let at=Instant::now();self.remember_received_at(packet,at).map_err(|error|error.cause)?;
                },}
        }
    }
    async fn labyrinth_apply_one(
        &mut self,invocation:&Arc<Invocation>,journal:&Journal,report:&mut LabyrinthReport,
        terminal:(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),plan:domain::Plan,
    )->Result<(LabyrinthOwner,(domain::Snapshot,Vec<Packet>,Vec<domain::Read>,Instant),Value),Cause>{
        let(before,packets,reads,collected)=terminal;
        invocation.admission.require_legacy_plan(&plan).map_err(|_|Cause::ScopeChanged)?;
        let policy=if plan.costs_diamonds()>0{Some(invocation.admission.policy().map_err(|_|Cause::ScopeChanged)?)}else{None};
        let owner=LabyrinthOwner(Arc::new(OriginalLabyrinth{invocation:invocation.clone(),attempt:uuid::Uuid::new_v4(),snapshot:before,plan,policy,packets,reads,collected,selected:Instant::now(),wire:AtomicU8::new(0)}));
        {let state=self.labyrinth.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=Some(owner.clone());state.permit=None;state.controls.clear();state.control_records.clear();state.pending.clear();state.initialized=None;state.settlement=None;state.offer=None;state.battle_window=None;state.ack_at=None;state.progress_at=None;}
        {let pair=invocation.admission.cross().lock().map_err(|_|Cause::ScopeChanged)?;invocation.journal.ensure_present().map_err(|_|Cause::ScopeChanged)?;pair.adopt_economic_after_original_create(&invocation.journal).map_err(|_|Cause::ScopeChanged)?;}
        owner.current().map_err(|_|Cause::ScopeChanged)?;
         report.stage="登记操作";let permit=match journal.reserve_labyrinth(&owner,||self.labyrinth_final(&owner,false).map_err(|cause|cause.to_string())){Ok(permit)=>permit,Err(crate::economic::Error::Pending)=>{report.pending=true;return Err(Cause::ScopeChanged);},Err(_)=>return Err(Cause::ScopeChanged)};
        let permit=Arc::new(Mutex::new(permit));self.labyrinth.as_mut().ok_or(Cause::ScopeChanged)?.permit=Some(permit.clone());report.stage="交接操作";permit.lock().map_err(|_|Cause::ScopeChanged)?.handed(||self.labyrinth_final(&owner,false).map_err(|cause|cause.to_string())).map_err(|_|Cause::ScopeChanged)?;
        #[cfg(all(test,windows))]test_point("after-handed",&owner);
        report.stage="发送操作";let replies=self.labyrinth_query(owner.plan().command(),owner.plan().body.clone(),None).await?;if replies.len()!=1{return Err(Cause::ScopeChanged);}let ack=&replies[0];
        let result_push=owner.plan().result_push(ack.command);
        let accepted=result_push || ack.data.as_ref().and_then(|value|value["code"].as_u64()).ok_or(Cause::InvalidPacket)?>0;
        if accepted{if owner.plan().is_battle(){self.labyrinth_battle().await?;}else if !result_push && owner.plan().needs_detail().is_some(){self.labyrinth_offer().await?;}}
        report.stage="重新读取房间";let after=observed("snapshot-after",self.labyrinth_snapshot().await)?;let state=self.labyrinth.as_ref().ok_or(Cause::ScopeChanged)?;let controls=state.control_records.clone();let floor=owner.packets().last().ok_or(Cause::ScopeChanged)?.sequence;
        let history=state.frames.iter().filter(|packet|packet.sequence>floor).cloned().collect::<Vec<_>>();report.stage="核对结算结果";let facts=observed("delivered-proof",domain::delivered(&self.codec,owner.snapshot(),&after.0,owner.plan(),ack,&history,&controls)).map_err(|_|{
            let prior=owner.snapshot();
            if owner.plan().phase==domain::Phase::QuestionDetail {
                report.team_delta=Some(format!("出战位 {}→{}，战斗次数 {}→{}",prior.team.current,after.0.team.current,prior.team.raw["combat_num"],after.0.team.raw["combat_num"]));report.stage=if prior.base!=after.0.base {"核对楼层状态"}
                    else if prior.rooms.values!=after.0.rooms.values {"核对房间状态"}
                    else if prior.rooms!=after.0.rooms {"核对房间列表顺序"}
                    else if prior.team.heroes!=after.0.team.heroes {"核对伙伴属性"}
                    else if prior.team.current!=after.0.team.current || prior.team.raw["combat_num"]!=after.0.team.raw["combat_num"] {"核对队伍和出战状态"}
                    else if history.iter().filter(|p|p.command==20623).count()!=1 {"核对题目回包数量"}
                    else if prior.assets!=after.0.assets || prior.bags!=after.0.bags {"核对资产变化"}
                    else {"核对题目内容和回包顺序"};
            }
            Cause::ScopeChanged
        })?;let cursor=self.sequence;
        #[cfg(all(test,windows))]test_point("before-complete",&owner);
        report.stage="保存结算记录";permit.lock().map_err(|_|Cause::ScopeChanged)?.complete(&history,&after.1,&after.2,&controls,facts.clone(),||{self.labyrinth_check(false,false,true).map_err(|cause|cause.to_string())?;if self.sequence!=cursor||after.3.elapsed()>=crate::run_scope::live_window(15, 60){return Err("隕落迷宮原完整后读窗口变化".into());}owner.current()}).map_err(|_|Cause::ScopeChanged)?;
        #[cfg(all(test,windows))]test_point("after-complete",&owner);
        report.retain(owner.plan(),&facts);report.after=Some(after.0.evidence());report.facts.push(facts.clone());
        Ok((owner,after,facts))
    }
    async fn labyrinth_merchant_owned(&mut self,invocation:&Arc<Invocation>,report:&mut LabyrinthReport,journal:&Journal)->Result<(),Cause>{
        let terminal=self.labyrinth_snapshot().await?;
        let day=invocation.admission.day()?;
        let current=MerchantShelf::observed(&terminal.0,day);
        match &invocation.route{
            LabyrinthRoute::MerchantRead=>{
                let clear=!journal.labyrinth_pending().map_err(|_|Cause::ScopeChanged)?;
                report.merchant_shelf=Some((current,clear));
                Ok(())
            }
            LabyrinthRoute::MerchantBuy{offer,row_id}=>{
                if !offer.matches(&current){return Err(Cause::ScopeChanged);}
                let target=current.shop.target(*row_id).map_err(|_|Cause::ScopeChanged)?;
                let currency=domain::uint(target,"pay_type").map_err(|_|Cause::InvalidPacket)?;
                let price=u64::from(domain::uint(target,"pay_val").map_err(|_|Cause::InvalidPacket)?);
                if terminal.0.money(currency).map_err(|_|Cause::ScopeChanged)?<price{
                    report.stopped=Some("购买余额不足，未发送".into());return Ok(());
                }
                let plan=domain::Plan::merchant(&terminal.0.base,&current.shop,*row_id,&domain::Progress::initial()).map_err(|_|Cause::ScopeChanged)?;
                report.before=Some(terminal.0.evidence());
                Box::pin(self.labyrinth_apply_one(invocation,journal,report,terminal,plan)).await.map(|_|())
            }
            LabyrinthRoute::Exploration=>Err(Cause::ScopeChanged),
        }
    }
    async fn labyrinth_owned(&mut self,invocation:&Arc<Invocation>,report:&mut LabyrinthReport)->Result<(),Cause>{
        let role=invocation.admission.role();let identity=invocation.admission.identity().map_err(|_|Cause::ScopeChanged)?;
        let journal=Journal::for_role(invocation.journal.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
        if matches!(&invocation.route,LabyrinthRoute::MerchantRead){
            return Box::pin(self.labyrinth_merchant_owned(invocation,report,&journal)).await;
        }
        if matches!(&invocation.route,LabyrinthRoute::MerchantBuy{..}){
            if journal.labyrinth_pending().map_err(|_|Cause::ScopeChanged)?{report.pending=true;return Ok(());}
            return Box::pin(self.labyrinth_merchant_owned(invocation,report,&journal)).await;
        }
        match journal.labyrinth_preflight() {
            Ok(needs_read)=>report.pending=needs_read,
            Err(crate::economic::Error::Pending)=>{report.pending=true;return Ok(());},
            Err(_)=>return Err(Cause::ScopeChanged),
        }
        // Preflight may hold the executor while a push is already arriving.
        // Let the reactor refresh its readiness before the first guarded read.
        tokio::task::yield_now().await;
        let deadline=invocation.admission.deadline()?;
        self.drain_resource_clock_input(&invocation.cancel,deadline).await.map_err(|e|e.cause)?;
        let options=invocation.admission.options();let mut progress=domain::Progress::initial();let mut terminal=self.labyrinth_snapshot().await?;
        report.before=Some(terminal.0.evidence());report.after=report.before.clone();
        if options.dry{report.preview=true;return Ok(());}
        if report.pending {
            if !invocation.admission.writes(){return Ok(());}
            let _lock=invocation.admission.cross().lock().map_err(|_|Cause::ScopeChanged)?;
            match journal.reconcile_room(&terminal.0,&terminal.1,&terminal.2,||{
                invocation.current().map_err(|_|crate::economic::Error::Changed)
            }){
                Ok(location)=>{report.recovered=Some(location);report.pending=false;},
                Err(crate::economic::Error::Pending)=>{
                    report.stopped=Some("上次操作的周期、房间或结算未核实，未重发".into());
                    return Ok(());
                },
                Err(_)=>return Err(Cause::ScopeChanged),
            }
        }
        if invocation.admission.reconcile_only(){return Ok(());}
        if report.recovered.is_some() {
            // The reconciliation transaction may span a server update. Start
            // the next selection from an independent read after releasing its lock.
            let fresh=self.labyrinth_snapshot().await?;
            terminal.0.base.same_floor(&fresh.0.base,i64::from(fresh.0.time))
                .map_err(|_|Cause::ScopeChanged)?;
            if fresh.0.time<terminal.0.time {return Err(Cause::ScopeChanged);}
            report.after=Some(fresh.0.evidence());
            terminal=fresh;
        }
        if !terminal.0.base.open(i64::from(terminal.0.time)){report.idle=true;return Ok(());}let mut detail=None;
        loop{
            let(before,packets,reads,collected)=terminal;
            let plan=match before.plan(options,&progress,detail.as_ref()).map_err(|_|Cause::ScopeChanged)?{
                domain::Selection::Finished => {
                    report.incomplete_reason = before.incomplete_reason(&progress, options)
                        .map_err(|_| Cause::ScopeChanged)?;
                    report.all_finished = report.incomplete_reason.is_none();
                    report.after = Some(before.evidence());
                    break;
                }
                domain::Selection::Deferred(id,reason)=>{let room=before.rooms.find(id).map_err(|_|Cause::ScopeChanged)?;progress.defer(&before.base,room,&reason).map_err(|_|Cause::ScopeChanged)?;terminal=(before,packets,reads,collected);continue;},
                domain::Selection::Action(plan)=>plan,
            };
            if before.idle["is_in_combat"]!=0&&plan.is_battle(){return Err(Cause::ScopeChanged);}
            let(owner,after_tuple,facts)=Box::pin(self.labyrinth_apply_one(invocation,&journal,report,(before,packets,reads,collected),plan)).await?;
            if facts["accepted"]!=true{report.stopped=Some("隕落迷宮请求被明确拒绝，原状态独立核实，未重发".into());break;}
            progress=progress.advance(owner.plan(),&owner.attempt().simple().to_string(),facts["roomCompleted"].as_bool().ok_or(Cause::ScopeChanged)?,facts["fightWon"].as_bool().ok_or(Cause::ScopeChanged)?,facts["stopAfterLoss"].as_bool().ok_or(Cause::ScopeChanged)?).map_err(|_|Cause::ScopeChanged)?;
            detail=if facts["detail"].is_null(){None}else{Some(serde_json::from_value(facts["detail"].clone()).map_err(|_|Cause::ScopeChanged)?)};
            {let state=self.labyrinth.as_mut().ok_or(Cause::ScopeChanged)?;state.owner=None;state.permit=None;state.frames=after_tuple.1.clone();state.reads=after_tuple.2.clone();state.bytes=state.frames.iter().map(|packet|packet.body.len()+6).sum();}terminal=after_tuple;
            if progress.stop_after_loss {
                let plan = owner.plan();
                let cause = if plan.is_battle() { "战斗未获胜" } else { "猜拳返还少于投入" };
                report.stopped = Some(format!("第{}层第{}房：{cause}，已停止", plan.floor, plan.room));
                break;
            }
        }Ok(())
    }
    pub(in crate::transport) async fn labyrinth_message(&mut self,message:LabyrinthMessage)->bool{
        let LabyrinthMessage{admission,cancel,reply,live,route}=message;
        let initialized=(||{
            if self.interstellar.is_some()||self.crossarena.is_some()||self.guildsecret.is_some()||self.festivalclaim_stage.as_ref().is_some_and(|stage|!stage.reported())||self.festivalclaim_send.is_some()||self.endless2.is_some()||self.pass_native_active()||self.stonedun_battle.is_active()||self.stargod_send.is_some()
                ||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.labyrinth.is_some()||self.blackshop.is_some()||self.bossrealm.is_some()||self.story_sweep.is_some()||self.helper.is_some()||self.usegift.is_some()
                ||self.guildboss.is_some()||self.arena235.is_some()||self.guildbox.is_some()||self.recruit_action.is_some()||self.recruit_cleanup.is_some(){return Err(Cause::ScopeChanged);}
            if admission.merchant()!=!matches!(&route,LabyrinthRoute::Exploration)
                ||admission.merchant()&&admission.writes()!=matches!(&route,LabyrinthRoute::MerchantBuy{..}){return Err(Cause::ScopeChanged);}
            admission.current().map_err(|_|Cause::ScopeChanged)?;
            let journal=DeferredJournalCustody::capture(&admission.journal_path()).map_err(|_|Cause::ScopeChanged)?;
            Ok(Arc::new(Invocation{admission,cancel,live,run:uuid::Uuid::new_v4(),journal,route}))
        })();
        let invocation=match initialized{Ok(value)=>value,Err(cause)=>{let _=reply.send(Err(Error::before(cause)));return false;}};
        let merchant_purchase=matches!(&invocation.route,LabyrinthRoute::MerchantBuy{..});
        self.labyrinth=Some(LabyrinthState{invocation:invocation.clone(),cursor:self.sequence,frames:Vec::new(),bytes:0,failure:None,query:None,reads:Vec::new(),owner:None,permit:None,controls:std::collections::VecDeque::new(),control:None,pending:std::collections::BTreeMap::new(),initialized:None,settlement:None,offer:None,battle_window:None,ack_at:None,progress_at:None,control_records:Vec::new(),attempts:Vec::new()});
        let mut report=LabyrinthReport::default();let result=Box::pin(self.labyrinth_owned(&invocation,&mut report)).await;let mut entered=false;
        let recovery_started=Instant::now();
        if let Some(owner)=self.labyrinth.as_ref().and_then(|state|state.owner.clone()){
            entered=owner.0.wire.load(Ordering::SeqCst)>1;
            if result.is_err(){
                let recovered=(||{
                    let role=owner.admission().role();let identity=owner.admission().identity().map_err(|_|Cause::ScopeChanged)?;
                    let journal=Journal::for_role(owner.path(),&identity,role.rid,&role.server_id).map_err(|_|Cause::ScopeChanged)?;
                    journal.recover_labyrinth(&owner).map_err(|_|Cause::ScopeChanged)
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
            if let Some(st)=&self.labyrinth {}
            let action=self.labyrinth.as_ref().and_then(|state| state.owner.as_ref());
            report.stopped=Some(if let Some(owner)=action.filter(|_|report.pending && entered) {
                let plan=owner.plan();
                let place=if plan.room==0 {format!("第{}层",plan.floor)} else {format!("第{}层第{}房",plan.floor,plan.room)};
                let task=match plan.phase {
                    domain::Phase::Guess=>"猜拳",domain::Phase::Portal=>"进入下一层",
                    domain::Phase::Fight=>"战斗",domain::Phase::MerchantBuy=>"商店购买",
                    _=>"操作",
                };
                let stage=if owner.0.wire.load(Ordering::SeqCst)==2 {"已发送"} else {"发送状态不明"};
                if matches!(plan.phase,domain::Phase::QuestionDetail|domain::Phase::QuestionAnswer) {
                    let task=if plan.phase==domain::Phase::QuestionDetail {"查看题目"} else {"提交答案"};
                    let seen=|cmd:u16|self.labyrinth.as_ref().is_some_and(|state|state.frames.iter().any(|p|p.sequence>owner.snapshot().cursor && p.command==cmd));
                    let status=match (seen(20620),seen(20623)) {
                        (true,true)=>"已收到应答和题目数据",
                        (true,false)=>"仅收到应答",
                        (false,true)=>"仅收到题目数据",
                        (false,false)=>"未收到应答或题目数据",
                    };
                    format!("{place}：{task}{stage}，{status}，中断于{}，{}结算待核实，未重发",report.stage,report.team_delta.as_ref().map(|d|format!("{d}，")).unwrap_or_default())
                } else {format!("{place}：{task}{stage}，结算待核实，未重发")}
            } else if merchant_purchase&&!entered&&cause==Cause::ScopeChanged{
                "迷宫货架、余额或消费条件已变化，未发送购买".into()
            } else if action.is_some() && !entered && !report.pending {
                let elapsed=action.map(|o|recovery_started.saturating_duration_since(o.0.selected).as_millis()).unwrap_or_default();
                format!("本次操作未发送：{}，选定操作至中断 {elapsed} 毫秒，核账 {} 毫秒；{cause}",report.stage,recovery_started.elapsed().as_millis())
            } else {cause.to_string()});
        }
        report.attempted=self.labyrinth.as_ref().map(|state|state.attempts.clone()).unwrap_or_default();
        let unfinished=self.labyrinth.as_ref().is_some_and(|state|state.query.is_some());let polluted=!self.buffer.is_empty()||(entered&&self.labyrinth.as_ref().is_some_and(|state|state.failure.is_some()));
        let fatal=entered&&report.stopped.is_some()||unfinished||polluted||matches!(result,Err(Cause::InvalidPacket|Cause::Disconnected));
        self.labyrinth=None;let _=reply.send(Ok(report));fatal
    }
}
impl LabyrinthReport{
    fn retain(&mut self,plan:&domain::Plan,facts:&Value){if facts["accepted"]!=true{return;}if plan.phase==domain::Phase::MerchantBuy{self.merchant_bought=true;return;}if facts["roomCompleted"]==true{self.rooms+=1;if facts["fightWon"]==true{self.fights+=1;}else{self.events+=1;}}if plan.phase==domain::Phase::Portal{self.floors+=1;}if plan.phase==domain::Phase::RoundChest{if let Some(id)=plan.body["id"].as_u64().and_then(|id|u32::try_from(id).ok()){if !self.claims.contains(&id){self.claims.push(id);}}}}
}
