//! Fresh maintenance observations from the same original Actor, never execution authority.
use super::*;

pub(crate) struct MonitorSnapshot {
    admission: ReadAdmission,
    saved: SavedDispatchPlan,
    _owners: crate::login::service::dispatch_actor_read::HeldSelection,
    current: Current,
    clock: NativeTime,
    queries: Vec<ReadStamp>,
    energy: u32,
    capacity: u32,
    pool: crate::legacy_idle::Pool,
    orders: crate::free_rewards::dispatch_claim_native::State,
    now: i64,
    cursor: u64,
}

impl MonitorSnapshot {
    pub(crate) fn check_read_commit(
        &self,
        check: &crate::care::runtime_store::recovery::ReadCheck,
        session: &Session,
    ) -> Result<(), String> {
        check.recheck_receipts()?;
        self.current.check().map_err(|error| error.to_string())?;
        self.admission.check_read_commit(check, session)?;
        self.clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        Ok(())
    }
    pub(crate) fn recovery_evidence(&self) -> Value {
        let mut evidence = self.evidence();
        evidence["account"] = json!(self.admission.account());
        evidence["channel"] = json!(self.admission.channel());
        evidence["role"] = json!(crate::accounts::Binding::from(self.admission.role()));
        evidence
    }
    pub(crate) fn check_read_case(
        &self,
        check: &crate::care::runtime_store::recovery::ReadCheck,
        session: &Session,
    ) -> Result<(), String> {
        let bound = self
            .admission
            .read_check()
            .ok_or("末态不是原只读核查取得")?;
        if !std::ptr::eq(check, bound.as_ref()) {
            return Err("末态只读核查属于其他选择".into());
        }
        self.check_current(session)
    }
    pub(crate) fn caretaker_facts(
        &self,
        session: &Session,
    ) -> Result<(u32, u32, u64, Option<i64>, i64), String> {
        self.check_current(session)?;
        let pending = self.pool.rewards()?.get(&7).copied().unwrap_or(0);
        let next = self
            .orders
            .order_list
            .iter()
            .filter(|row| row.status == 2 && i64::from(row.end_time) > self.now)
            .map(|row| i64::from(row.end_time))
            .min();
        Ok((
            self.energy,
            self.capacity,
            u64::from(pending),
            next,
            self.now,
        ))
    }

    pub(crate) fn check_current(&self, session: &Session) -> Result<(), String> {
        self.current.check().map_err(|error| error.to_string())?;
        self.admission.check_session(session)?;
        self.admission.recheck_plan(&self.saved)?;
        self.clock
            .server_time(session)
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub(crate) fn evidence(&self) -> Value {
        let next = self
            .orders
            .order_list
            .iter()
            .filter(|row| row.status == 2 && i64::from(row.end_time) > self.now)
            .map(|row| row.end_time)
            .min()
            .unwrap_or(0);
        let due = self
            .orders
            .order_list
            .iter()
            .filter(|row| row.status == 2 && i64::from(row.end_time) <= self.now)
            .count();
        json!({
            "kind":"dispatch-original-actor-maintenance-monitor",
            "energy":self.energy,"capacity":self.capacity,
            "pendingEnergy":self.pool.rewards().expect("validated original idle pool").get(&7).copied().unwrap_or(0),
            "nextOrderAt":next,"serverNow":self.now,"dueOrders":due,
            "orders":self.orders,"idlePool":self.pool,
            "captureCursor":self.cursor,
            "queries":self.queries.iter().map(|stamp|json!({
                "command":stamp.sent.command,"requestCursor":stamp.sent.cursor,
                "responses":stamp.responses.iter().map(|packet|packet.sequence).collect::<Vec<_>>()
            })).collect::<Vec<_>>(),
            "originalActorCustody":true,"independentlyRequested":true,
            "grantsExecution":false,"grantsReplay":false
        })
    }
}

impl Session {
    pub(crate) async fn read_dispatch_monitor(
        &self,
        admission: ReadAdmission,
        rules: Arc<Rules>,
        cancel: &CancellationToken,
    ) -> Result<MonitorSnapshot, Error> {
        if admission.read_check().is_none() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        admission
            .check_session(self)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let saved = admission
            .selected_plan(None)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        match self
            .dispatch_read_message(
                ReadQuery::Monitor {
                    admission,
                    saved,
                    rules,
                },
                cancel,
            )
            .await?
        {
            ReadReply::Monitor(snapshot) => {
                snapshot
                    .check_current(self)
                    .map_err(|_| Error::after(Cause::ScopeChanged, Effect::ReadOnly))?;
                Ok(*snapshot)
            }
            _ => Err(Error::after(Cause::InvalidPacket, Effect::ReadOnly)),
        }
    }
}
impl Actor {
    pub(super) async fn dispatch_monitor(
        &mut self,
        admission: ReadAdmission,
        saved: SavedDispatchPlan,
        rules: &Rules,
        cancel: &CancellationToken,
        reply: &mut oneshot::Sender<Result<ReadReply, Error>>,
    ) -> Result<MonitorSnapshot, Error> {
        let invalid = || Error::after(Cause::InvalidPacket, Effect::ReadOnly);
        let changed = || Error::after(Cause::ScopeChanged, Effect::ReadOnly);
        admission
            .recheck_plan(&saved)
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        if saved.plan().mode() != crate::dispatch_plan::Mode::Maintenance
            || saved.plan().options().dry
        {
            return Err(Error::before(Cause::ScopeChanged));
        }
        let owners = admission
            .retain_owners()
            .map_err(|_| Error::before(Cause::ScopeChanged))?;
        let clock = self
            .dispatch_new_read(&admission, Read::Clock, cancel, reply)
            .await?;
        let full = self
            .dispatch_new_read(&admission, Read::Initial, cancel, reply)
            .await?;
        let list = self
            .dispatch_new_read(&admission, Read::List, cancel, reply)
            .await?;
        let idle = self
            .dispatch_new_read(&admission, Read::IdlePool, cancel, reply)
            .await?;
        let last_clock = self
            .dispatch_new_read(&admission, Read::Clock, cancel, reply)
            .await?;
        let role = full
            .responses
            .iter()
            .find(|packet| packet.command == 10301)
            .ok_or_else(invalid)?;
        let assets = full
            .responses
            .iter()
            .find(|packet| packet.command == 10302)
            .ok_or_else(invalid)?;
        let data = crate::economic_resources::complete_native_packet(&self.codec, assets)
            .map_err(|_| invalid())?;
        if !crate::login::gateway::valid_assets(data) {
            return Err(invalid());
        }
        let integer = |key| {
            data.get(key)
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(invalid)
        };
        let energy = integer("energy")?;
        let capacity = integer("energy_max")?;
        if capacity == 0 || energy > capacity {
            return Err(invalid());
        }
        let orders = OrderList::observe(&self.codec, self.session_nonce, &list.responses[0])
            .map_err(|_| invalid())?;
        orders.validate(rules).map_err(|_| invalid())?;
        let pool = crate::legacy_idle::Pool::parse(
            crate::economic_resources::complete_native_packet(&self.codec, &idle.responses[0])
                .map_err(|_| invalid())?
                .clone(),
        )
        .map_err(|_| invalid())?;
        let (guard, native_clock) = self
            .dispatch_read_context(&admission, cancel, reply.is_closed(), false)
            .map_err(|_| changed())?
            .ok_or_else(changed)?;
        let history = self
            .dispatch_reads
            .history_from(clock.sent.cursor.checked_add(1).ok_or_else(changed)?)
            .map_err(|_| changed())?;
        for packet in &history {
            if packet.sequence > role.sequence && packet.command == 10301
                || packet.sequence > assets.sequence && matches!(packet.command, 10302 | 10305)
                || packet.sequence > list.end_cursor
                    && matches!(packet.command, 23800 | 23801 | 23802 | 23804 | 23806)
                || packet.sequence > idle.end_cursor && matches!(packet.command, 13017 | 13018)
            {
                return Err(changed());
            }
        }
        if self
            .latest_role
            .as_ref()
            .is_none_or(|latest| !state::original(role, latest))
        {
            return Err(changed());
        }
        let queries = vec![clock, full, list, idle, last_clock];
        let mut previous = None;
        for stamp in &queries {
            if !Arc::ptr_eq(&stamp.actor, &self.dispatch_reads.origin)
                || !stamp.admission.same(&admission)
                || !self
                    .dispatch_reads
                    .sends
                    .iter()
                    .any(|sent| Arc::ptr_eq(sent, &stamp.sent))
                || previous.is_some_and(|cursor| stamp.sent.cursor < cursor)
            {
                return Err(changed());
            }
            for packet in &stamp.responses {
                self.dispatch_reads
                    .require_original(packet)
                    .map_err(|_| changed())?;
            }
            previous = Some(stamp.end_cursor);
        }
        admission.recheck_plan(&saved).map_err(|_| changed())?;
        Ok(MonitorSnapshot {
            admission,
            saved,
            _owners: owners,
            current: self.dispatch_reads.current().map_err(|_| changed())?,
            clock: native_clock,
            queries,
            energy,
            capacity,
            pool,
            orders: orders.state().clone(),
            now: guard.server_time(),
            cursor: self.sequence,
        })
    }
}
