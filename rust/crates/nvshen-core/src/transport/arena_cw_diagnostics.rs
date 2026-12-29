//! cfg(test,windows) bounded observation of original Arena boundaries only.
//! Stores no permission, source result, native Packet, Step or SQL guard.
use super::*;
use std::{cell::RefCell,collections::VecDeque};

#[derive(Debug)]
pub(in crate::transport) struct Event {
    pub(in crate::transport) stage:&'static str,
    pub(in crate::transport) command:Option<u16>,
    pub(in crate::transport) query_age_us:Option<u128>,
    pub(in crate::transport) anchor_from_query_us:Option<u128>,
    pub(in crate::transport) quiet_age_us:Option<u128>,
    pub(in crate::transport) fixed_end_left_us:Option<i128>,
    pub(in crate::transport) sequence:u64,
    pub(in crate::transport) state_cursor:u64,
    pub(in crate::transport) anchor_sequence:Option<u64>,
    pub(in crate::transport) reply_count:Option<usize>,
    pub(in crate::transport) buffered:usize,
    pub(in crate::transport) queued_controls:usize,
    pub(in crate::transport) state_failure:Option<Cause>,
    pub(in crate::transport) native_age_us:Option<u128>,
    pub(in crate::transport) progress_age_us:Option<u128>,
    pub(in crate::transport) battle_end_left_us:Option<i128>,
}
#[derive(Debug)]
struct Trace {started:Instant,seen:u64,events:VecDeque<Event>,notes:VecDeque<(&'static str,String)>}
thread_local! {static TRACE:RefCell<Option<Trace>>=const{RefCell::new(None)};}
pub(super) fn begin(){TRACE.with(|slot|*slot.borrow_mut()=Some(Trace{started:Instant::now(),seen:0,events:VecDeque::new(),notes:VecDeque::new()}));}
pub(in crate::transport) fn event(value:Event){TRACE.with(|slot|{
    if let Some(trace)=slot.borrow_mut().as_mut(){trace.seen=trace.seen.saturating_add(1);if trace.events.len()==32{trace.events.pop_front();}trace.events.push_back(value);}
});}
pub(in crate::transport) fn note(stage:&'static str,text:&str){TRACE.with(|slot|{
    if let Some(trace)=slot.borrow_mut().as_mut(){if trace.notes.len()==12{trace.notes.pop_front();}trace.notes.push_back((stage,text.chars().take(240).collect()));}
});}
pub(super) fn report(result:&Result<(),Cause>){TRACE.with(|slot|{
    if let Some(trace)=slot.borrow_mut().take(){
        if result.is_err(){eprintln!("ARENA_CW_BOUNDARY result={result:?}; elapsed_us={}; seen={}; event_capacity=32; note_capacity=12; events={:?}; notes={:?}",trace.started.elapsed().as_micros(),trace.seen,trace.events,trace.notes);}
    }
});}
