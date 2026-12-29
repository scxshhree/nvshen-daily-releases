//! Test-only inclusive measurements, scoped to one original actor invocation.
use std::{cell::RefCell, collections::BTreeMap, marker::PhantomData, rc::Rc,
    sync::{Arc, Mutex}, time::Instant};
type Rows = BTreeMap<&'static str, [u128; 3]>;
#[derive(Clone, Default)]
pub(crate) struct Costs(Arc<Mutex<Rows>>);
thread_local! { static ACTIVE: RefCell<Option<Costs>> = const { RefCell::new(None) }; }
pub(crate) struct Context { previous: Option<Costs>, _thread: PhantomData<Rc<()>> }
pub(crate) struct Span { costs: Option<Costs>, label: &'static str, at: Option<Instant> }
pub(crate) struct InvocationReport { costs: Costs, at: Instant }
impl Costs {
    pub(crate) fn enter(&self) -> Context {
        Context { previous: ACTIVE.with(|slot| slot.replace(Some(self.clone()))), _thread: PhantomData }
    }
    pub(crate) fn span(&self, label: &'static str) -> Span {
        Span { costs: Some(self.clone()), label, at: Some(Instant::now()) }
    }
    fn record(&self, label: &'static str, micros: u128) {
        let mut rows = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        let row = rows.entry(label).or_insert([0; 3]);
        row[0] += 1; row[1] += micros; row[2] = row[2].max(micros);
    }
}
impl Drop for Context {
    fn drop(&mut self) { ACTIVE.with(|slot| { slot.replace(self.previous.take()); }); }
}
pub(crate) fn span(label: &'static str) -> Span {
    ACTIVE.with(|slot| match slot.borrow().as_ref() {
        Some(costs) => costs.span(label),
        None => Span { costs: None, label, at: None },
    })
}
impl Drop for Span {
    fn drop(&mut self) {
        if let (Some(costs), Some(at)) = (&self.costs, self.at) {
            costs.record(self.label, at.elapsed().as_micros());
        }
    }
}
impl InvocationReport {
    pub(crate) fn new() -> Self { Self { costs: Costs::default(), at: Instant::now() } }
    pub(crate) fn costs(&self) -> Costs { self.costs.clone() }
}
impl Drop for InvocationReport {
    fn drop(&mut self) {
        self.costs.record("invocation.total", self.at.elapsed().as_micros());
        let rows = std::mem::take(&mut *self.costs.0.lock().unwrap_or_else(|poison| poison.into_inner()));
        eprintln!("[guildboss-cost] inclusive_count_total_us_max_us={rows:?}");
    }
}
