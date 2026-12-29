//! cfg(test,windows) inclusive costs only. No stored or synthesized permission.
use std::{cell::RefCell,collections::BTreeMap,time::Instant};
thread_local!{static COSTS:RefCell<BTreeMap<&'static str,(u64,u128,u128)>>=const{RefCell::new(BTreeMap::new())};}
pub(super) fn begin(){COSTS.with(|rows|rows.borrow_mut().clear());}
pub(super) struct Span(&'static str,Instant);
pub(super) fn span(label:&'static str)->Span{Span(label,Instant::now())}
impl Drop for Span{fn drop(&mut self){let elapsed=self.1.elapsed().as_micros();COSTS.with(|rows|{
    let mut rows=rows.borrow_mut();let row=rows.entry(self.0).or_default();row.0+=1;row.1+=elapsed;row.2=row.2.max(elapsed);
});}}
pub(super) fn report(){COSTS.with(|rows|eprintln!("ENDLESS_CT_COST inclusive_count_total_us_max_us={:?}",rows.borrow()));}
