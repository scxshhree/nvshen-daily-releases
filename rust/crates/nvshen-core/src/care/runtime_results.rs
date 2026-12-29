//! Only original role executions produce results; collectors never accept display summaries.
use super::*;
use crate::care::planner::finish::Observation;
use crate::login::service::DispatchFacts;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::care) enum Disposition {
    NotStarted,
    Confirmed,
    ReadCheckRequired,
    Blocked,
}
pub(in crate::care) struct ReportData {
    pub(in crate::care) identity: String,
    pub(in crate::care) at: i64,
    pub(in crate::care) disposition: Disposition,
    pub(in crate::care) spent: u64,
    pub(in crate::care) observed: Observation,
    pub(in crate::care) evidence: Value,
}
pub(crate) struct RoleResult {
    owner: Arc<()>,
    data: ReportData,
}
impl RoleResult {
    pub(in crate::care) fn data(&self) -> &ReportData {
        &self.data
    }
}
impl RoleExecution {
    pub(crate) fn not_started(&self) -> Result<RoleResult> {
        let mut state = self.state.lock().map_err(|_| error())?;
        if !matches!(*state, RoleState::Selected) {
            return Err("已启动的托管角色不能记为未开始".into());
        }
        let (_, plan) = self.inner.evidence.pending()?.plan()?;
        if !plan.maintenance_identities()?.contains(&self.identity) {
            return Err(error());
        }
        let data = ReportData {
            identity: self.identity.clone(),
            at: plan.captured_at(),
            disposition: Disposition::NotStarted,
            spent: 0,
            observed: Observation::default(),
            evidence: json!({"kind":"caretaker-original-not-started","lastObservedAt":plan.captured_at()}),
        };
        *state = RoleState::Reported;
        Ok(RoleResult {
            owner: self.inner.result_owner.clone(),
            data,
        })
    }
    pub(crate) fn report_dispatch(&self, facts: &DispatchFacts) -> Result<RoleResult> {
        let saved = facts.saved().ok_or("托管原执行方案缺失，预约保留")?;
        let owner = saved.caretaker_owner().ok_or("托管原结果绑定缺失")?;
        if !self.same(&owner)
            || saved.identity() != self.identity
            || saved.plan().mode() != crate::dispatch_plan::Mode::Maintenance
        {
            return Err("托管原生结果属于其他角色或批次".into());
        }
        let (_, plan) = self.inner.evidence.pending()?.plan()?;
        let at = facts.recorded_at().unwrap_or(plan.captured_at());
        if at < plan.captured_at() {
            return Err(error());
        }
        let (assignments, refreshes, spent) = facts.confirmed_quantities()?;
        let mut state = self.state.lock().map_err(|_| error())?;
        if matches!(*state, RoleState::Reported) {
            return Err("托管角色结果已经返回".into());
        }
        // Only the original service records the boundary before any business phase.
        let not_started =
            matches!(*state, RoleState::Selected) || facts.no_phases() || !facts.phase_started();
        if not_started
            && (assignments != 0
                || refreshes != 0
                || spent != 0
                || !facts.rewards().is_empty()
                || facts.unresolved())
        {
            return Err(error());
        }
        let disposition = if not_started {
            Disposition::NotStarted
        } else if facts.completed() && !facts.dry() && facts.observation().is_some() {
            Disposition::Confirmed
        } else if facts.monitor_failed()
            && !facts.unresolved()
            && facts
                .native_failure()
                .is_some_and(|error| error.outcome == crate::transport::Outcome::UnconfirmedRead)
        {
            Disposition::ReadCheckRequired
        } else {
            Disposition::Blocked
        };
        let data = ReportData {
            identity: self.identity.clone(),
            at,
            disposition,
            spent,
            observed: facts.observation().cloned().unwrap_or_default(),
            evidence: json!({"kind":"caretaker-original-native-maintenance",
                "reservation":self.inner.evidence,"lastObservedAt":at,
                "disposition":disposition,"assignmentsConfirmed":assignments,
                "refreshesConfirmed":refreshes,"diamondsConfirmed":spent,
                "unresolved":facts.unresolved(),"dry":facts.dry(),
                "phaseStarted":facts.phase_started(),
                "rewards":facts.rewards().iter().map(|(command,phase)| json!({
                    "command":command,"outcome":format!("{:?}",phase.outcome()),
                    "confirmedCount":phase.confirmed_count()
                })).collect::<Vec<_>>(),"grantsReplay":false}),
        };
        *state = RoleState::Reported;
        Ok(RoleResult {
            owner: self.inner.result_owner.clone(),
            data,
        })
    }
}
impl Execution {
    pub(crate) fn record(&self, result: RoleResult) -> Result<()> {
        if !Arc::ptr_eq(&self.inner.result_owner, &result.owner) {
            return Err("托管结果不属于原批次".into());
        }
        let (_, plan) = self.inner.evidence.pending()?.plan()?;
        if !plan
            .maintenance_identities()?
            .contains(&result.data.identity)
        {
            return Err(error());
        }
        let mut rows = self.inner.results.lock().map_err(|_| error())?;
        if rows.contains_key(&result.data.identity) {
            return Err("托管角色结果重复，未覆盖原结果".into());
        }
        rows.insert(result.data.identity.clone(), result);
        Ok(())
    }
    pub(crate) fn settle(&self, reservation: &Reservation) -> Result<Snapshot> {
        if !Arc::ptr_eq(&reservation.owner, &self.inner.store.owner)
            || reservation.id != self.inner.evidence.batch
            || reservation.pending_digest != self.inner.evidence.pending_digest
        {
            return Err("托管结算不属于原预约".into());
        }
        let (_, plan) = self.inner.evidence.pending()?.plan()?;
        let rows = self.inner.results.lock().map_err(|_| error())?;
        let expected = plan.maintenance_identities()?;
        if rows.len() != expected.len()
            || expected.iter().any(|identity| !rows.contains_key(identity))
        {
            return Err("托管尚有角色未返回原生结果，预约保留".into());
        }
        let completion =
            Completion::from_native_maintenance(&plan, rows.values().map(RoleResult::data))?;
        let current = self.inner.store.snapshot()?;
        self.inner.store.finish_tracked(
            current.revision.as_deref(),
            reservation,
            completion,
            &self.inner.evidence.settings_revision,
        )
    }
}
