//! The original exploration owner alone supplies scheduler completion.
use super::*;
use crate::care::runtime_store::exploration::{Disposition, Report};

impl Completion {
    pub(in crate::care) fn from_exploration(plan: &Plan, reports: &[Report]) -> Result<Self> {
        plan.exploration_kind()?;
        let mut at = plan.captured_at();
        let mut roles = BTreeMap::new();
        for report in reports {
            if report.at < plan.captured_at() { return Err(invalid()); }
            at = at.max(report.at);
            let (reason, result) = if plan.exploration_kind()?=="gem"&&!matches!(report.disposition,Disposition::NotStarted){let gem=match &report.gem{Some(value)=>serde_json::from_value::<Gem>(value.clone()).map_err(|_|invalid())?,None=>Gem{ok:false,retryable:matches!(report.disposition,Disposition::Retryable),occupied:false,end_time:0,snapshot:Value::Null}};("宝石原生本轮结果",ResultKind::Gem(gem))}else{match report.disposition {
                Disposition::NotStarted => ("未开始探索业务，按原间隔重查", ResultKind::NotStarted),
                Disposition::Complete => ("原生探索末态已确认", ResultKind::Task(Task { ok: true, skipped: false, retryable: false })),
                Disposition::Retryable => ("探索未发送操作，按原间隔重查", ResultKind::Task(Task { ok: false, skipped: false, retryable: true })),
                Disposition::Blocked => ("探索结果未完整确认，保留原记录并阻断重发", ResultKind::Task(Task::default())),
            }};
            if roles.insert(report.identity.clone(), RoleReport { reason: reason.into(), result }).is_some() { return Err(invalid()); }
        }
        if roles.keys().cloned().collect::<BTreeSet<_>>() != plan.exploration_identities()?.into_iter().collect() { return Err(invalid()); }
        Ok(Self { binding: binding(plan)?, at, roles })
    }
}
