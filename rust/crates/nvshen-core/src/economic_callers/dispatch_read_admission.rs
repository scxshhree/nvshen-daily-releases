//! Child of the SAME private economic_callers::dispatch_plan saved selection.
use super::*;
use crate::{
    assets::SessionNonce,
    login::service::dispatch_actor_read::LiveSelection,
    run_scope::{dispatch_actor_read::DispatchReadScope, NativeTime, RunScope},
    transport::{dispatch_actor_read::NativeDaily, Session},
};

#[path = "dispatch_public_preflight.rs"]
mod public;

#[derive(Clone)]
pub(crate) struct PreparedRead {
    owner: Arc<()>,
    execution: ExecutionAdmission,
    account: String,
    channel: String,
    role: Role,
    entry: Entry,
    // Daily validates its saved options before native I/O, without inventing native progress.
    preflight_saved: SavedDispatchPlan,
    read_check: Option<Arc<crate::care::runtime_store::recovery::ReadCheck>>,
    account_guard: Option<crate::accounts::AccountGuard>,
}

impl ExecutionAdmission {
    pub(crate) fn preflight_all_dispatch_reads(
        &self,
        roles: &[(String, String, Role)],
        entry: Entry,
    ) -> Result<AllRolesReadPreflight, String> {
        if roles.is_empty() || roles.len() > 1000 {
            return Err("The complete dispatch role selection is missing or too large".into());
        }
        let mut prepared = Vec::with_capacity(roles.len());
        let mut identities = std::collections::BTreeSet::new();
        let mut native_roles = std::collections::BTreeSet::new();
        for (account, channel, role) in roles {
            let next = self.preflight_dispatch_read(account, channel, role, entry)?;
            if !identities.insert(next.preflight_saved.identity().to_owned())
                || !native_roles.insert((role.rid, role.server_id.clone()))
            {
                return Err("The same dispatch role was selected twice".into());
            }
            prepared.push(next);
        }
        let all = AllRolesReadPreflight {
            execution: self.clone(),
            prepared,
        };
        all.recheck()?;
        Ok(all)
    }

    pub(crate) fn preflight_dispatch_read(
        &self,
        account: &str,
        channel: &str,
        role: &Role,
        entry: Entry,
    ) -> Result<PreparedRead, String> {
        if role.rid == 0
            || !crate::login::directory::valid_server_id(&role.server_id)
            || role.name.trim().is_empty()
            || role.name.len() > 512
            || role.name.chars().any(char::is_control)
        {
            return Err("The original dispatch role binding is incomplete".into());
        }
        self.recheck_settings()?;
        let preflight_saved = match entry {
            Entry::Manual | Entry::Daily => self.saved_dispatch_manual(account, channel, role)?,
            Entry::Maintenance => self.saved_dispatch_maintenance(account, channel, role)?,
            Entry::ManualDaily | Entry::CompleteDailyV8 =>
                return Err("Daily maintenance dispatch requires its original joint Step owner".into()),
        };
        let prepared = PreparedRead {
            owner: Arc::new(()),
            execution: self.clone(),
            account: account.to_owned(),
            channel: channel.to_owned(),
            role: role.clone(),
            entry,
            preflight_saved,
            read_check: None,
            account_guard: None,
        };
        prepared.recheck()?;
        Ok(prepared)
    }
}

#[derive(Clone)]
pub(crate) struct AllRolesReadPreflight {
    execution: ExecutionAdmission,
    prepared: Vec<PreparedRead>,
}

impl AllRolesReadPreflight {
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.execution.recheck_settings()?;
        for prepared in &self.prepared {
            if !Arc::ptr_eq(&prepared.execution.origin, &self.execution.origin) {
                return Err("The all-role dispatch preflight has another initial admission".into());
            }
            prepared.recheck()?;
        }
        Ok(())
    }

    pub(crate) fn selected(
        &self,
        execution: &ExecutionAdmission,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<PreparedRead, String> {
        self.recheck()?;
        if !Arc::ptr_eq(&execution.origin, &self.execution.origin) {
            return Err(
                "The all-role dispatch preflight cannot be replaced by another load".into(),
            );
        }
        self.prepared
            .iter()
            .find(|prepared| {
                prepared.account == account
                    && prepared.channel == channel
                    && prepared.role.rid == role.rid
                    && prepared.role.server_id == role.server_id
                    && prepared.role.name == role.name
            })
            .cloned()
            .ok_or("The dispatch role was not in the complete original preflight".into())
    }
}

impl PreparedRead {
    fn check_result_custody(&self) -> Result<(), String> {
        if self.read_check.is_some() {
            return Err("Read recovery cannot become an original business result".into());
        }
        if let Some(guard) = &self.account_guard {
            guard.require_original(&self.account, &self.channel, &self.role)
                .map_err(|error| error.to_string())?;
        }
        self.preflight_saved.check_result_for(
            &self.execution, &self.account, &self.channel, &self.role,
        )?;
        let expected = match self.entry {
            Entry::Manual | Entry::Daily => Entry::Manual,
            Entry::ManualDaily => Entry::ManualDaily,
            Entry::Maintenance => Entry::Maintenance,
            Entry::CompleteDailyV8=>Entry::CompleteDailyV8,
        };
        if self.preflight_saved.entry != expected {
            return Err("Original result entry differs from its initial preflight".into());
        }
        Ok(())
    }
    pub(crate) fn account_guard(&self) -> Option<&crate::accounts::AccountGuard> {
        self.account_guard.as_ref()
    }
    pub(crate) fn bind_account_guard(
        mut self,
        guard: Option<crate::accounts::AccountGuard>,
    ) -> Result<Self, String> {
        if self.account_guard.is_some() {
            return Err("原账号选择已绑定，不能替换".into());
        }
        if let Some(guard) = &guard {
            guard.require_original(&self.account, &self.channel, &self.role)
                .map_err(|error| error.to_string())?;
            guard.recheck().map_err(|error| error.to_string())?;
        }
        self.account_guard = guard;
        self.owner = Arc::new(());
        self.check_new_work()?;
        Ok(self)
    }
    pub(crate) fn check_new_work(&self) -> Result<(), String> {
        self.recheck()?;
        self.check_account_source()
    }
    fn check_account_source(&self) -> Result<(), String> {
        if let Some(guard) = &self.account_guard {
            guard.recheck().map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    pub(crate) fn read_check(
        &self,
    ) -> Option<&Arc<crate::care::runtime_store::recovery::ReadCheck>> {
        self.read_check.as_ref()
    }
    pub(crate) fn renew_read_check(&self, expected: &str) -> Result<Self, String> {
        self.check_account_source()?;
        self.recheck_selection()?;
        let check = self.read_check.as_ref().ok_or("缺少原末态核查选择")?;
        let mut renewed = self.clone();
        renewed.read_check = Some(Arc::new(check.renew_at(expected)?));
        renewed.owner = Arc::new(());
        renewed.recheck()?;
        Ok(renewed)
    }
    pub(crate) fn bind_read_check(
        mut self,
        check: crate::care::runtime_store::recovery::ReadCheck,
    ) -> Result<Self, String> {
        self.recheck()?;
        if self.entry != Entry::Maintenance
            || self.preflight_saved.caretaker.is_some()
            || self.read_check.is_some()
        {
            return Err("末态只读核查不能复用业务执行选择".into());
        }
        check.check_role(&self.account, &self.channel, &self.role)?;
        check.check_journal(&self.execution.reward.journal_path)?;
        self.read_check = Some(Arc::new(check));
        self.owner = Arc::new(());
        self.recheck()?;
        Ok(self)
    }
    pub(crate) fn bind_caretaker(
        mut self,
        bound: crate::care::runtime_store::execution::RoleExecution,
    ) -> Result<Self, String> {
        self.recheck()?;
        if self.entry != Entry::Maintenance
            || self.preflight_saved.caretaker.is_some()
            || self.read_check.is_some()
        {
            return Err("A caretaker reservation requires its original maintenance entry".into());
        }
        bound.recheck(
            self.preflight_saved.identity(),
            self.preflight_saved
                .revision()
                .ok_or("Original saved revision is missing")?,
            self.preflight_saved.plan().resolved_profile(),
        )?;
        self.preflight_saved.plan = self
            .preflight_saved
            .plan
            .clone()
            .with_caretaker_reservation(bound.evidence().clone())?;
        self.preflight_saved.caretaker = Some(Arc::new(bound));
        self.preflight_saved.owner = Arc::new(());
        self.owner = Arc::new(());
        self.recheck()?;
        Ok(self)
    }
    pub(crate) fn recheck_for(
        &self,
        execution: &ExecutionAdmission,
        account: &str,
        channel: &str,
        role: &Role,
    ) -> Result<(), String> {
        self.recheck()?;
        if self.account != account || self.channel != channel || self.role.name != role.name {
            return Err("Caretaker preflight does not belong to this original account".into());
        }
        self.preflight_saved
            .recheck_for(execution, account, channel, role)
    }
    pub(crate) fn start_caretaker(&self) -> Result<(), String> {
        if self.read_check.is_some() {
            return Err("只读核查不能启动业务执行".into());
        }
        self.check_new_work()?;
        self.preflight_saved
            .caretaker
            .as_ref()
            .ok_or("Original caretaker role execution is missing")?
            .start()
    }
    pub(crate) fn retained_plan(&self) -> &SavedDispatchPlan {
        &self.preflight_saved
    }
    pub(crate) fn preflight_plan(&self) -> &crate::dispatch_plan::Plan {
        self.preflight_saved.plan()
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        if let Some(check) = &self.read_check {
            check.check_role(&self.account, &self.channel, &self.role)?;
        }
        self.recheck_selection()
    }
    fn recheck_selection(&self) -> Result<(), String> {
        if let Some(guard) = &self.account_guard {
            guard.require_original(&self.account, &self.channel, &self.role)
                .map_err(|error| error.to_string())?;
        }
        if let Some(bound) = &self.preflight_saved.caretaker {
            bound.recheck(
                self.preflight_saved.identity(),
                self.preflight_saved
                    .revision()
                    .ok_or("Original settings revision missing")?,
                self.preflight_saved.plan().resolved_profile(),
            )?;
        }
        self.preflight_saved.recheck_for(
            &self.execution,
            &self.account,
            &self.channel,
            &self.role,
        )?;
        let expected = match self.entry {
            Entry::Manual | Entry::Daily => Entry::Manual,
            Entry::ManualDaily => Entry::ManualDaily,
            Entry::Maintenance => Entry::Maintenance,
            Entry::CompleteDailyV8=>Entry::CompleteDailyV8,
        };
        if self.preflight_saved.entry != expected {
            return Err("The dispatch entry no longer matches its original preflight".into());
        }
        Ok(())
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && Arc::ptr_eq(&self.execution.origin, &other.execution.origin)
            && self.preflight_saved.same(&other.preflight_saved)
            && match (&self.account_guard, &other.account_guard) {
                (None, None) => true,
                (Some(one), Some(two)) => one.same(two),
                _ => false,
            }
            && self.entry == other.entry
    }

    pub(crate) fn account(&self) -> &str {
        &self.account
    }
    pub(crate) fn channel(&self) -> &str {
        &self.channel
    }
    pub(crate) fn role(&self) -> &Role {
        &self.role
    }
    pub(crate) fn entry(&self) -> Entry {
        self.entry
    }

    pub(crate) fn bind_selected(
        &self,
        live: LiveSelection,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
    ) -> Result<ReadAdmission, String> {
        self.check_new_work()?;
        match (&self.account_guard, live.account_guard()) {
            (Some(original), Some(selected)) if original.same(selected) => {}
            (None, None) => {}
            _ => return Err("派遣读取没有保留原账号库选择".into()),
        }
        live.check_new_work()?;
        if let Some(bound) = &self.preflight_saved.caretaker {
            bound.require_started()?;
            bound.check_server_time(
                clock
                    .server_time(session)
                    .map_err(|error| error.to_string())?,
            )?;
        }
        if let Some(joint)=self.preflight_saved.complete_daily_owner_v8(){
            joint.require_native_started()?;
            joint.current(session.scope_nonce())?;
            joint.check_native_time(clock.server_time(session).map_err(|error|error.to_string())?)?;
        }
        live.check_selected(
            &self.account,
            &self.channel,
            &self.role,
            session.scope_nonce(),
        )?;
        let admission = ReadAdmission {
            owner: Arc::new(()),
            prepared: self.clone(),
            live,
            scope: DispatchReadScope::capture(scope, clock, session, &self.role)?,
            legacy: None,
        };
        admission.check_session(session)?;
        Ok(admission)
    }
}

#[derive(Clone)]
pub(crate) struct ReadAdmission {
    owner: Arc<()>,
    prepared: PreparedRead,
    live: LiveSelection,
    scope: DispatchReadScope,
    legacy: Option<Arc<ComposedLegacy>>,
}

struct ComposedLegacy {
    guard: crate::legacy_admission::dispatch_claim::DispatchSourceGuard,
    idle: Option<Arc<crate::legacy_idle::Guard>>,
    saved: SavedDispatchPlan,
    keys: Vec<&'static str>,
    claim: bool,
}
impl ComposedLegacy {
    fn check(&self) -> Result<(), String> {
        self.saved.recheck()?;
        self.check_ownership()
    }
    fn check_result_custody(&self) -> Result<(), String> {
        self.saved.check_result_custody()?;
        self.check_ownership()
    }
    fn check_ownership(&self) -> Result<(), String> {
        for key in &self.keys {
            self.guard.check_task(self.saved.identity(), key)?;
        }
        if self.claim {
            self.guard
                .check_dispatch_claim_alias(self.saved.identity())?;
        }
        if let Some(idle) = &self.idle {
            idle.check_ownership(self.saved.role().rid, &self.saved.role().server_id)?;
        }
        Ok(())
    }
}

impl ReadAdmission {
    pub(crate) fn check_result_custody(&self) -> Result<(), String> {
        self.prepared.check_result_custody()?;
        if let Some(legacy) = &self.legacy {
            legacy.check_result_custody()?;
        }
        self.recheck_live()
    }
    pub(crate) fn check_result_session(&self, session: &Session) -> Result<(), String> {
        self.check_result_custody()?;
        self.scope.check_session(session, self.prepared.role())
    }
    pub(crate) fn retain_result_owners(
        &self,
    ) -> Result<crate::login::service::dispatch_actor_read::HeldSelection, String> {
        self.check_result_custody()?;
        self.live.retain_owners()
    }
    pub(crate) fn check_result_plan(&self, saved: &SavedDispatchPlan) -> Result<(), String> {
        self.check_result_custody()?;
        saved.check_result_for(
            &self.prepared.execution,
            self.prepared.account(),
            self.prepared.channel(),
            self.prepared.role(),
        )?;
        if saved.entry != self.prepared.entry
            || self.prepared.entry != Entry::Daily && !saved.same(&self.prepared.preflight_saved)
        {
            return Err("Original result plan lost its retained selection owner".into());
        }
        Ok(())
    }
    #[cfg(all(test, windows))]
    pub(crate) fn bind_recovery_fixture(
        &self,
        prepared: &PreparedRead,
        session: &Session,
        scope: &RunScope,
        clock: &NativeTime,
    ) -> Self {
        prepared
            .bind_selected(self.live.clone(), session, scope, clock)
            .unwrap()
    }
    pub(crate) fn check_read_commit(
        &self,
        check: &crate::care::runtime_store::recovery::ReadCheck,
        session: &Session,
    ) -> Result<(), String> {
        if self
            .read_check()
            .is_none_or(|bound| !std::ptr::eq(bound.as_ref(), check))
        {
            return Err("末态核查提交不属于原选择".into());
        }
        // The caretaker head is already locked and compared by the caller; do not reopen that DB here.
        self.prepared.recheck_selection()?;
        self.prepared.check_account_source()?;
        if let Some(legacy) = &self.legacy {
            legacy.check()?;
        }
        self.recheck_live()?;
        self.scope.check_session(session, self.prepared.role())
    }
    pub(crate) fn read_check(
        &self,
    ) -> Option<&Arc<crate::care::runtime_store::recovery::ReadCheck>> {
        self.prepared.read_check.as_ref()
    }
    pub(crate) fn require_execution(&self) -> Result<(), String> {
        if self.read_check().is_some() {
            return Err("末态核查只允许读取，不允许执行业务".into());
        }
        Ok(())
    }
    pub(crate) fn hold_legacy(mut self, saved: &SavedDispatchPlan) -> Result<Self, String> {
        self.recheck_plan(saved)?;
        if self.legacy.is_some() {
            return Err("The original dispatch invocation already owns its legacy guards".into());
        }
        let plan = saved.plan();
        let phases = plan.phases();
        if plan.options().dry
            || !(phases.prepare_idle
                || phases.maintenance_idle
                || phases.claim
                || phases.assign
                || phases.refresh)
        {
            return Ok(self);
        }
        let dispatch = phases.claim || phases.assign || phases.refresh;
        let idle = phases.prepare_idle || phases.maintenance_idle;
        let mut keys = Vec::new();
        if dispatch {
            keys.push("dispatch");
        }
        if idle {
            keys.push("hangji");
        }
        let original = saved.execution.dispatch_plan_original()?;
        let runtime = self.prepared.execution.reward.journal_path.with_file_name("caretaker.protected");
        let guard = crate::legacy_admission::dispatch_claim::DispatchSourceGuard::acquire_with_runtime(
            original.source(), saved.identity(), keys[0], original.workspace_origin(),
            Some(&runtime),
        )?;
        for key in &keys {
            guard.check_task(saved.identity(), key)?;
        }
        if phases.claim {
            guard.check_dispatch_claim_alias(saved.identity())?;
        }
        let idle = if idle {
            Some(if let Some(joint)=saved.complete_daily_owner_v8(){joint.dispatch_idle_lock()?}else{
                Arc::new(crate::legacy_idle::Guard::acquire(
                    saved.source()?,saved.role().rid,&saved.role().server_id,
                    crate::receipts::Journal::new(&self.prepared.execution.reward.journal_path),saved.identity(),
                )?)
            })
        } else {
            None
        };
        self.legacy = Some(Arc::new(ComposedLegacy {
            guard,
            idle,
            saved: saved.clone(),
            keys,
            claim: phases.claim,
        }));
        self.recheck()?;
        Ok(self)
    }
    pub(crate) fn retain_owners(
        &self,
    ) -> Result<crate::login::service::dispatch_actor_read::HeldSelection, String> {
        self.recheck()?;
        self.live.retain_owners()
    }
    pub(crate) fn recheck_live(&self) -> Result<(), String> {
        self.live.check_selected(
            self.prepared.account(),
            self.prepared.channel(),
            self.prepared.role(),
            self.scope.nonce(),
        )
    }

    pub(crate) fn check_new_work(&self) -> Result<(), String> {
        self.recheck()?;
        self.prepared.check_account_source()?;
        self.live.check_new_work()
    }
    pub(crate) fn account_send_permit(
        &self,
    ) -> Result<Option<crate::accounts::SendPermit>, String> {
        self.check_new_work()?;
        self.prepared.account_guard.as_ref()
            .map(|guard| guard.send_permit().map_err(|error| error.to_string()))
            .transpose()
    }

    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.prepared.recheck()?;
        if let Some(legacy) = &self.legacy {
            // prepared just checked this exact immutable saved owner in this
            // synchronous call. Its legacy lock still needs a fresh check.
            if legacy.saved.same(&self.prepared.preflight_saved) {
                legacy.check_ownership()?;
            } else {
                legacy.check()?;
            }
        }
        self.recheck_live()
    }

    pub(crate) fn check_session(&self, session: &Session) -> Result<(), String> {
        self.recheck()?;
        self.scope.check_session(session, self.prepared.role())
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
            && match (&self.legacy, &other.legacy) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
            && self.prepared.same(&other.prepared)
            && self.live.same(&other.live)
            && self.scope.same(&other.scope)
    }

    pub(crate) fn selected_plan(
        &self,
        daily: Option<&NativeDaily>,
    ) -> Result<SavedDispatchPlan, String> {
        self.recheck()?;
        let saved = match (self.prepared.entry, daily) {
            (Entry::Daily, Some(daily)) => {
                daily.check_admission(self)?;
                self.prepared.execution.saved_dispatch_daily(
                    self.prepared.account(),
                    self.prepared.channel(),
                    self.prepared.role(),
                    daily.planner_row(),
                )?
            }
            (Entry::Daily, None) => {
                return Err("Actual original-actor daily progress is required".into())
            }
            (Entry::Manual | Entry::ManualDaily | Entry::Maintenance, None) => self.prepared.preflight_saved.clone(),
            (Entry::CompleteDailyV8,None)=>self.prepared.preflight_saved.clone(),
            (_, Some(_)) => {
                return Err("A native daily observation cannot change another entry".into())
            }
        };
        saved.recheck_for(
            &self.prepared.execution,
            self.prepared.account(),
            self.prepared.channel(),
            self.prepared.role(),
        )?;
        if saved.entry != self.prepared.entry {
            return Err("The selected saved dispatch plan belongs to another entry".into());
        }
        self.recheck()?;
        Ok(saved)
    }

    pub(crate) fn continue_plan(
        &self,
        original: &SavedDispatchPlan,
        daily: Option<&NativeDaily>,
    ) -> Result<SavedDispatchPlan, String> {
        self.recheck_plan(original)?;
        match (self.entry(), daily) {
            (Entry::Daily, Some(daily)) => {
                daily.check_admission(self)?;
                let old = &original.plan().evidence()["daily"];
                let new = daily.planner_row();
                if new["progress"][0]["target"] != old["progress"][0]["target"]
                    || new["progress"][0]["value"].as_u64() < old["progress"][0]["value"].as_u64()
                    || new["finish"].as_u64() < old["finish"].as_u64()
                {
                    return Err(
                        "Native daily progress regressed or changed its original target".into(),
                    );
                }
            }
            (Entry::Daily, None) | (_, Some(_)) => {
                return Err("Later daily observation belongs to another original entry".into())
            }
            (_, None) => {}
        }
        Ok(original.clone())
    }

    pub(crate) fn recheck_plan(&self, saved: &SavedDispatchPlan) -> Result<(), String> {
        self.recheck()?;
        // A distinct native-daily selection must replay independently. The
        // same saved owner was fully checked by prepared above, without a wait.
        if !saved.same(&self.prepared.preflight_saved) {
            saved.recheck_for(
                &self.prepared.execution,
                self.prepared.account(),
                self.prepared.channel(),
                self.prepared.role(),
            )?;
        }
        if saved.entry != self.prepared.entry {
            return Err("The observed dispatch plan uses another invocation entry".into());
        }
        if self.prepared.entry != Entry::Daily && !saved.same(&self.prepared.preflight_saved) {
            return Err("The selected saved dispatch owner was replaced".into());
        }
        Ok(())
    }

    pub(crate) fn role(&self) -> &Role {
        self.prepared.role()
    }
    pub(crate) fn account(&self) -> &str {
        self.prepared.account()
    }
    pub(crate) fn channel(&self) -> &str {
        self.prepared.channel()
    }
    pub(crate) fn entry(&self) -> Entry {
        self.prepared.entry()
    }
    pub(crate) fn nonce(&self) -> SessionNonce {
        self.scope.nonce()
    }
    pub(crate) fn day(&self) -> i64 {
        self.scope.day()
    }
    pub(crate) fn scope(&self) -> &DispatchReadScope {
        &self.scope
    }
}

#[cfg(all(test, windows))]
#[path = "dispatch_read_admission_tests.rs"]
mod tests;

#[path="dispatch_daily_v8_read.rs"]
mod complete_daily_v8;
