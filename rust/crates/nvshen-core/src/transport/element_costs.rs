//! Test-only inclusive synchronous cost intervals; never saves a guard or result.
use std::{sync::{Arc,Mutex},collections::BTreeMap,time::Instant};
#[derive(Default)]pub(crate) struct Stats{rows:Mutex<BTreeMap<&'static str,(u64,u128,u128)>>}
thread_local!{static ACTIVE:std::cell::RefCell<Option<Arc<Stats>>>=const{std::cell::RefCell::new(None)};}
pub(crate) struct Scope{prior:Option<Arc<Stats>>}
impl Scope{pub(crate) fn enter(stats:Arc<Stats>)->Self{Self{prior:ACTIVE.with(|slot|slot.replace(Some(stats)))}}}
impl Drop for Scope{fn drop(&mut self){let _=ACTIVE.with(|slot|slot.replace(self.prior.take()));}}
pub(crate) struct Span{stats:Arc<Stats>,label:&'static str,began:Instant}
impl Drop for Span{fn drop(&mut self){let elapsed=self.began.elapsed().as_micros();if let Ok(mut rows)=self.stats.rows.lock(){let row=rows.entry(self.label).or_default();row.0+=1;row.1+=elapsed;row.2=row.2.max(elapsed);}}}
pub(crate) fn span(label:&'static str)->Option<Span>{ACTIVE.with(|slot|slot.borrow().as_ref().map(|stats|Span{stats:stats.clone(),label,began:Instant::now()}))}
impl Stats{pub(crate) fn report(&self){if let Ok(rows)=self.rows.lock(){eprintln!("[element-costs-r2] inclusive_us={}",serde_json::to_string(&*rows).unwrap_or_else(|_|"{}".into()));}}}
