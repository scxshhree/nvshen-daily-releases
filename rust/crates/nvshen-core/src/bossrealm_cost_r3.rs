//! Test-only physical-thread counters. Inclusive synchronous spans never cross await.
use std::{cell::RefCell,collections::{BTreeMap,VecDeque},fmt,marker::PhantomData,rc::Rc,
    sync::atomic::{AtomicU64,Ordering},thread::{self,ThreadId},time::Instant};
use serde::Serialize;
use serde_json::{json,Value};
const EVENTS:usize=64;
const NOTES:usize=16;
const REPORTS:u32=32;
static NEXT:AtomicU64=AtomicU64::new(1);
#[derive(Clone,Default,Serialize)]
struct Cost{calls:u64,micros:u64}
#[derive(Clone,Serialize)]
struct QueryEvent{id:u64,command:u16,run:Option<String>,phase:&'static str,micros:u64,
    start_thread:String,end_thread:String,floor:Option<u64>,through:u64,replies:Option<usize>,written:Option<bool>,returned:bool}
#[derive(Clone,Serialize)]
struct Note{id:u64,tag:&'static str,text:String}
#[derive(Default)]
struct Counters{costs:BTreeMap<&'static str,Cost>,events:VecDeque<QueryEvent>,notes:VecDeque<Note>,
    counts:BTreeMap<&'static str,u64>,next_event:u64,next_note:u64,reports:u32}
thread_local!{static COUNTERS:RefCell<Counters>=RefCell::new(Counters::default());}
fn micros(start:Instant)->u64{u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX)}
fn label()->String{format!("{:?}",thread::current().id())}
fn bounded(text:impl fmt::Display)->String{text.to_string().chars().take(512).collect()}
/// Rc marker makes this !Send/!Sync. Every insertion is in a synchronous function,
/// or has an explicit drop immediately after one synchronous expression.
pub(crate) struct SyncSpan{key:&'static str,started:Instant,owner:ThreadId,_thread:PhantomData<Rc<()>>}
pub(crate) fn span(key:&'static str)->SyncSpan{SyncSpan{key,started:Instant::now(),owner:thread::current().id(),_thread:PhantomData}}
impl Drop for SyncSpan{fn drop(&mut self){
    let elapsed=micros(self.started);
    if self.owner!=thread::current().id(){return;}
    let _=COUNTERS.try_with(|cell|{if let Ok(mut state)=cell.try_borrow_mut(){let cost=state.costs.entry(self.key).or_default();cost.calls=cost.calls.saturating_add(1);cost.micros=cost.micros.saturating_add(elapsed);}});
}}
pub(crate) fn count(tag:&'static str){let _=COUNTERS.try_with(|cell|{if let Ok(mut state)=cell.try_borrow_mut(){let value=state.counts.entry(tag).or_default();*value=value.saturating_add(1);}});}
pub(crate) fn note(tag:&'static str,args:fmt::Arguments<'_>){
    // Render only bounded metadata; callers pass no source/account bytes or packet JSON.
    let text=bounded(args);
    let _=COUNTERS.try_with(|cell|{if let Ok(mut state)=cell.try_borrow_mut(){let value=state.counts.entry(tag).or_default();*value=value.saturating_add(1);state.next_note=state.next_note.saturating_add(1);let id=state.next_note;if state.notes.len()==NOTES{state.notes.pop_front();}state.notes.push_back(Note{id,tag,text});}});
}
/// Async wall time is kept separately from synchronous costs. This object may
/// cross await; its output records both physical threads and never calls it CPU time.
pub(crate) struct Wall{kind:&'static str,id:u64,run:Option<String>,started:Instant,owner:ThreadId,
    start_thread:String,name:Option<String>,before:BTreeMap<&'static str,Cost>,before_counts:BTreeMap<&'static str,u64>,
    first_event:u64,first_note:u64,phase:&'static str,sequence:u64,returned:bool}
impl Wall{
    pub(crate) fn new(kind:&'static str,run:Option<uuid::Uuid>,sequence:u64)->Self{
        let(before,before_counts,first_event,first_note)=COUNTERS.with(|cell|{let state=cell.borrow();(state.costs.clone(),state.counts.clone(),state.next_event,state.next_note)});
        Self{kind,id:NEXT.fetch_add(1,Ordering::Relaxed),run:run.map(|id|id.simple().to_string()),started:Instant::now(),owner:thread::current().id(),start_thread:label(),name:thread::current().name().map(str::to_owned),before,before_counts,first_event,first_note,phase:"entry",sequence,returned:false}
    }
    pub(crate) fn phase(&mut self,phase:&'static str){self.phase=phase;}
    pub(crate) fn bind_run(&mut self,run:uuid::Uuid){self.run=Some(run.simple().to_string());}
    pub(crate) fn returned(&mut self,sequence:u64){self.returned=true;self.sequence=sequence;}
}
impl Drop for Wall{fn drop(&mut self){
    let wall=micros(self.started);let same=self.owner==thread::current().id();
    let report=COUNTERS.try_with(|cell|{let Ok(mut state)=cell.try_borrow_mut()else{return None;};
        if state.reports>=REPORTS{return None;}state.reports+=1;
        let costs=if same{state.costs.iter().map(|(key,now)|{let before=self.before.get(key).cloned().unwrap_or_default();(*key,Cost{calls:now.calls.saturating_sub(before.calls),micros:now.micros.saturating_sub(before.micros)})}).filter(|(_,cost)|cost.calls>0).collect::<BTreeMap<_,_>>()}else{BTreeMap::new()};
        let counts=if same{state.counts.iter().map(|(key,now)|(*key,now.saturating_sub(*self.before_counts.get(key).unwrap_or(&0)))).filter(|(_,count)|*count>0).collect::<BTreeMap<_,_>>()}else{BTreeMap::new()};
        let queries=if same{state.events.iter().filter(|event|event.id>self.first_event&&event.run==self.run).cloned().collect::<Vec<_>>()}else{Vec::new()};
        let notes=if same{state.notes.iter().filter(|note|note.id>self.first_note).cloned().collect::<Vec<_>>()}else{Vec::new()};
        Some(json!({"kind":self.kind,"id":self.id,"run":self.run,"wallMicros":wall,"phase":self.phase,"sequence":self.sequence,"returned":self.returned,
            "startThread":self.start_thread,"endThread":label(),"testThreadName":self.name,"samePhysicalThread":same,
            "threadIntervalCosts":costs,"costsAreNestedInclusive":true,"threadIntervalMayOverlapOtherTasks":true,"crossThreadDeltaOmitted":!same,
            "queryEvents":queries,"threadQueryEventsSinceStart":state.next_event.saturating_sub(self.first_event),"queryRingCapacity":EVENTS,
            "notes":notes,"noteCounts":counts,"threadNotesSinceStart":state.next_note.saturating_sub(self.first_note),"noteRingCapacity":NOTES,
            "reportOrdinalOnThread":state.reports,"threadReportLimit":REPORTS,"lastAllowedReport":state.reports==REPORTS,
            "compiledRulesBytes":include_bytes!("../../../data/bossrealm-native-rules.json").len()}))
    }).ok().flatten();
    if let Some(report)=report{eprintln!("BOSS_COST_R3 {}",report);}
}}
pub(crate) struct QueryWall{started:Instant,command:u16,run:Option<String>,start_thread:String,
    phase:&'static str,floor:Option<u64>,through:u64,replies:Option<usize>,written:Option<bool>,returned:bool}
impl QueryWall{
    pub(crate) fn new(command:u16,run:Option<uuid::Uuid>,sequence:u64)->Self{Self{started:Instant::now(),command,run:run.map(|id|id.simple().to_string()),start_thread:label(),phase:"entry",floor:None,through:sequence,replies:None,written:None,returned:false}}
    pub(crate) fn phase(&mut self,phase:&'static str){self.phase=phase;}
    pub(crate) fn began(&mut self,floor:u64){self.floor=Some(floor);}
    pub(crate) fn observed(&mut self,through:u64,replies:usize,written:bool){self.through=through;self.replies=Some(replies);self.written=Some(written);}
    pub(crate) fn returned(&mut self,through:u64,replies:usize,written:bool){self.observed(through,replies,written);self.returned=true;}
}
impl Drop for QueryWall{fn drop(&mut self){let elapsed=micros(self.started);let end_thread=label();let _=COUNTERS.try_with(|cell|{if let Ok(mut state)=cell.try_borrow_mut(){state.next_event=state.next_event.saturating_add(1);let id=state.next_event;if state.events.len()==EVENTS{state.events.pop_front();}state.events.push_back(QueryEvent{id,command:self.command,run:self.run.clone(),phase:self.phase,micros:elapsed,start_thread:self.start_thread.clone(),end_thread,floor:self.floor,through:self.through,replies:self.replies,written:self.written,returned:self.returned});}});}}

pub(crate) fn metadata(phase:&'static str,cause:impl fmt::Debug,sequence:u64,buffer:usize,
    query:Option<(u16,u64,usize,bool,u128)>,native_age:Option<u128>,extra:Value){
    note(phase,format_args!("cause={cause:?} sequence={sequence} buffer={buffer} query={query:?} native_age_us={native_age:?} extra={extra}"));
}

/// Focused missing refusal stage. Only original early return/? emits one bounded
/// note. It is !Send and used only inside a synchronous original validator.
pub(crate) struct FailurePhaseR4{context:&'static str,phase:&'static str,command:u16,done:bool,_thread:PhantomData<Rc<()>>}
pub(crate) fn failure_phase_r4(context:&'static str,command:u16)->FailurePhaseR4{FailurePhaseR4{context,phase:"entry",command,done:false,_thread:PhantomData}}
impl FailurePhaseR4{
 pub(crate) fn phase(&mut self,phase:&'static str){self.phase=phase;}
 pub(crate) fn success(&mut self){self.done=true;}
}
impl Drop for FailurePhaseR4{fn drop(&mut self){if !self.done{note("r4.validator-refusal",format_args!("context={} phase={} command={}",self.context,self.phase,self.command));}}}
