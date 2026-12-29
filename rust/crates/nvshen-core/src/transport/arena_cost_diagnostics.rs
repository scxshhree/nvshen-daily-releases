//! Test-only inclusive cost totals for the original arena path; no clocks or guards are altered.
use std::{cell::RefCell,collections::BTreeMap,time::Instant};
thread_local! {static COSTS:RefCell<Option<BTreeMap<&'static str,[u128;3]>>>=RefCell::new(None);}
pub(crate) struct Span {label:&'static str,at:Option<Instant>}
pub(crate) fn begin() {COSTS.with(|costs|*costs.borrow_mut()=Some(BTreeMap::new()));}
pub(crate) fn span(label:&'static str)->Span {
    Span {label,at:COSTS.with(|costs|costs.borrow().is_some()).then(Instant::now)}
}
impl Drop for Span {
    fn drop(&mut self) {
        if let Some(at)=self.at {
            let micros=at.elapsed().as_micros();
            COSTS.with(|costs| {if let Some(costs)=costs.borrow_mut().as_mut() {
                let row=costs.entry(self.label).or_insert([0;3]);row[0]+=1;row[1]+=micros;row[2]=row[2].max(micros);
            }});
        }
    }
}
pub(crate) fn report() {
    COSTS.with(|costs| {if let Some(costs)=costs.borrow_mut().take() {
        eprintln!("[arena-cost] inclusive_count_total_us_max_us={costs:?}");
    }});
}
