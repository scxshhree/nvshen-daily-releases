use super::*;

type Reply = oneshot::Sender<Result<action::SingleReport,Error>>;
fn failed(cause:Cause,wire:bool)->Error {
    if wire {Error::after(cause,Effect::Mutation)}else{Error::before(cause)}
}
impl Actor {
    #[cfg(all(test,windows))]
    fn cleanup_query_timing145(&self,owner:&CleanupOwner,phase:&'static str,command:u16) {
        if !tests::edges145::timing_enabled145() {return;}
        let query=self.recruit_cleanup.as_ref().and_then(|state|state.query.as_ref());
        let original_clock_age=owner.original_before().0.frames.iter().rev()
            .find(|row|row.packet.command==1199).map(|row|row.original_at.elapsed().as_millis());
        eprintln!("[cleanup145-query-time] phase={phase} command={command} query_age_ms={:?} written_age_ms={:?} reply={} retained_clock_age_ms={:?} actor_clock_age_ms={:?}",
            query.map(|query|query.began.elapsed().as_millis()),
            query.and_then(|query|query.send.as_ref()).and_then(|send|send.written_at)
                .map(|at|at.elapsed().as_millis()),
            query.is_some_and(|query|query.reply.is_some()),original_clock_age,
            self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_millis()));
    }
    /// Called only by the original planner's positive NeedProtectedCleanup branch.
    pub(in crate::transport::recruit_native_read) async fn recruit_cleanup_single(&mut self,admission:ReadAdmission,
        initial:RecruitBefore,requirement:CleanupRequirement,planner:&crate::recruit_domain::RecruitPlanner,journal_custody:JournalCustody,
        legacy:Option<Arc<RecruitGuard>>,run:uuid::Uuid,call:CallLife,reply:&mut Reply)
        ->Result<CleanupCompleted,Error> {
        let options=admission.options().normalized_values();
        let budget=if admission.daily() {
            crate::recruit_domain::RecruitBudget::daily(admission.options(),initial.daily()
                .ok_or_else(||Error::before(Cause::InvalidPacket))?)
        } else {crate::recruit_domain::RecruitBudget::manual(admission.options())};
        if self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.recruit_action.is_some() || self.recruit_cleanup.is_some() || run.is_nil()
            || !initial.0.admission.same(&admission) || options["dry_run"]!=false
            || budget.schedule().is_empty()
            || !(1..=3).contains(&requirement.required_free_slots)
            || requirement.observed_capacity!=Some(initial.protection().capacity)
            || requirement.observed_occupancy!=Some(initial.protection().capacity)
            || requirement.observed_buy_count!=Some(initial.protection().buy_count)
        {return Err(Error::before(Cause::ScopeChanged));}
        call.check().map_err(Error::before)?;
        admission.recheck().map_err(|_|Error::before(Cause::ScopeChanged))?;
        initial.check_collection_age(Instant::now()).map_err(Error::before)?;
        let selection=(1..=requirement.required_free_slots).rev().find_map(|n|facts::Selection::select(&initial.0.passes[0].snapshot,&initial.0.passes[1].snapshot,n).ok()).ok_or(())
            .map_err(|_|Error::before(Cause::ScopeChanged))?;
        let intent=requirement.take_original_intent(planner,initial.pools(),admission.options())
            .map_err(|_|Error::before(Cause::ScopeChanged))?;
        let funding_policy=admission.original_policy().map_err(|_|Error::before(Cause::ScopeChanged))?;
        let owner=CleanupOwner(Arc::new(Original {admission,initial,selection,journal:journal_custody,
            intent,funding_policy,
            legacy,run,attempt:uuid::Uuid::new_v4(),call,selected_at:Instant::now(),preview:OnceLock::new(),
            rechecked:OnceLock::new(),post:OnceLock::new(),handed:OnceLock::new(),wire:AtomicU8::new(0),
            final_seal:Mutex::new(None),#[cfg(test)] cost:Arc::new(CleanupCostStats::default())}));
        owner.read_only_preflight().map_err(|e|{Error::before(Cause::ScopeChanged)})?;
        let journal=Journal::for_role(owner.journal_path(),owner.0.admission.identity(),owner.rid(),owner.server())
            .map_err(|_|Error::before(Cause::ScopeChanged))?;
        if !journal.recruit_pending().map_err(|_|Error::before(Cause::ScopeChanged))?.is_empty() {
            return Err(Error::before(Cause::ScopeChanged));
        }
        self.recruit_cleanup=Some(CleanupState {owner:owner.clone(),frames:Vec::new(),bytes:0,version:0,serial:0,
            query:None,reading:false,failure:None,permit:None,deletion:None,ack:None,fixed_clock_refresh:false});
        let result=self.cleanup_owned(&owner,&journal,reply).await;
        #[cfg(test)] owner.cost_report(if result.is_ok() {"cleanup-ok"}else{"cleanup-error"});
        #[cfg(test)]
        if let Err(error)=&result {
            owner.failure_age296("cleanup-return",Instant::now());
            eprintln!("[cleanup296] cause={:?} outcome={:?}",error.cause,error.outcome);
        }
        if result.is_err() && owner.0.wire.load(Ordering::SeqCst)==0 {
            if let Some(permit)=self.recruit_cleanup.as_ref().and_then(|state|state.permit.clone()) {
                if let Ok(mut permit)=permit.lock() {let _=permit.not_sent(&CleanupUnsent {owner:owner.clone()});}
            }
        }
        if result.is_err() && owner.0.wire.load(Ordering::SeqCst)!=0 {
            if let Some(uncertain)=&owner.0.call.cleanup_uncertain180 {uncertain.store(true,Ordering::SeqCst);}
        }
        self.recruit_cleanup=None;
        result
    }

    async fn cleanup_owned(&mut self,owner:&CleanupOwner,journal:&Journal,reply:&mut Reply)
        ->Result<CleanupCompleted,Error> {
        #[cfg(test)] let preview_cost=owner.cost_span("phase.preview");
        let preview_packet=self.cleanup_query(owner,11075,reply).await
            .inspect_err(|_|eprintln!("伙伴清理：预览查询失败"))?;
        let outbound=self.recruit_cleanup.as_ref().and_then(|state|state.query.as_ref())
            .and_then(|query|query.send.clone()).ok_or_else(||Error::before(Cause::ScopeChanged))?;
        let preview=facts::Preview::parse(&self.codec,&preview_packet,&outbound.body,&owner.0.selection)
            .map_err(|_|Error::before(Cause::InvalidPacket))?;
        let history=self.recruit_cleanup.as_ref().ok_or_else(||Error::before(Cause::ScopeChanged))?
            .frames.iter().map(|row|row.packet.clone()).collect();
        owner.0.preview.set(PreviewSeal {preview,outbound,history}).map_err(|_|Error::before(Cause::ScopeChanged))?;
        self.recruit_cleanup.as_mut().ok_or_else(||Error::before(Cause::ScopeChanged))?.query=None;
        #[cfg(test)] drop(preview_cost);
        // No deletion can be reserved until two new passes validate the selection.
        if owner.0.selected_at.elapsed() > Duration::from_secs(45) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        #[cfg(test)] let read_cost=owner.cost_span("phase.recheck-read");
        let mut rechecked=self.cleanup_read(owner,reply).await.inspect_err(|e|eprintln!("伙伴清理：预览后重新采集失败 {:?}",e.cause))?;
        // Retry only an expired read, before reserving any destructive action.
        // Keep the original preview, selection deadline and full roster comparison.
        let now=Instant::now();
        if rechecked.0.passes.iter().any(|pass|
            now.checked_duration_since(pass.ended).is_some_and(|age|age>super::MAX_WINDOW))
        {
            owner.0.call.check().map_err(Error::before)?;
            rechecked=self.cleanup_read(owner,reply).await?;
        }
        rechecked.check_collection_age(Instant::now()).map_err(Error::before)?;
        owner.0.selection.recheck(&rechecked.0.passes[0].snapshot,&rechecked.0.passes[1].snapshot)
            .map_err(|_|Error::before(Cause::ScopeChanged))?;
        // Every known row and protection remains original, not merely the selected IDs.
        for (&id,_) in &owner.0.initial.protection().owned {
            if !facts::same_row(owner.0.initial.protection(),rechecked.protection(),id)
                .map_err(|_|Error::before(Cause::InvalidPacket))?
                || owner.0.initial.protection().reasons.get(&id)!=rechecked.protection().reasons.get(&id) {
                return Err(Error::before(Cause::ScopeChanged));
            }
        }
        owner.0.rechecked.set(rechecked).map_err(|_|Error::before(Cause::ScopeChanged))?;
        owner.selection_age().map_err(Error::before)?;
        #[cfg(test)] drop(read_cost);
        #[cfg(test)] let reserve_cost=owner.cost_span("phase.reserve");
        let mut check=CleanupCheck {actor:self,owner:owner.clone()};
        owner.0.call.retain_attempt193(super::super::attempt193::Attempt193::cleanup(owner.clone(),journal.clone())).map_err(Error::before)?;
        let permit=journal.reserve_recruit_cleanup(&mut check,&CleanupUnsent {owner:owner.clone()}).map_err(|e|{eprintln!("伙伴清理：登记失败 {e}");Error::before(Cause::ScopeChanged)})?;
        #[cfg(test)] drop(reserve_cost);
        // Set the immutable reservation hash before a later no-wire failure may need not_sent.
        owner.bind_prepared_hash(&permit.before_sha256().map_err(|_|Error::before(Cause::ScopeChanged))?)
            .map_err(|_|Error::before(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        tests::intent130::history146::reserved(owner.journal_path());
        let permit=Arc::new(Mutex::new(permit));
        check.actor.recruit_cleanup.as_mut().ok_or_else(||Error::before(Cause::ScopeChanged))?.permit=Some(permit.clone());
        #[cfg(test)] let handoff_cost=owner.cost_span("phase.handoff");
        permit.lock().map_err(|_|Error::before(Cause::ScopeChanged))?.handoff(&mut check)
            .inspect_err(|err| {
                let now=Instant::now();
                let [first,last]=&owner.original_before().0.passes;
                eprintln!("伙伴清理：提交前复核失败 {err:?}，两轮结束间隔 {:?}，末轮后等待 {:?}，选定至今 {:?}",
                    last.ended.checked_duration_since(first.ended),
                    now.checked_duration_since(last.ended),
                    now.checked_duration_since(owner.0.selected_at));
            })
            .map_err(|_|Error::before(Cause::ScopeChanged))?;
        #[cfg(test)] drop(handoff_cost);
        #[cfg(test)] let delete_cost=owner.cost_span("phase.delete-query");
        let ack=self.cleanup_query(owner,11076,reply).await
            .inspect_err(|_|eprintln!("伙伴清理：分解请求未确认"))?;
        let deletion=self.recruit_cleanup.as_ref().and_then(|state|state.deletion.clone())
            .ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?;
        facts::ack(&self.codec,&ack,&deletion.body,&owner.0.selection)
            .map_err(|_|Error::after(Cause::InvalidPacket,Effect::Mutation))?;
        self.recruit_cleanup.as_mut().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?.query=None;
        #[cfg(test)] drop(delete_cost);
        let postread_floor=self.sequence;
        #[cfg(test)] let post_cost=owner.cost_span("phase.post-read");
        let post=self.cleanup_read(owner,reply).await?;
        #[cfg(test)] drop(post_cost);
        let history=self.recruit_cleanup.as_ref().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?
            .frames.iter().filter(|row|row.packet.sequence>deletion.floor).map(|row|row.packet.clone()).collect::<Vec<_>>();
        let post_packets=post.0.frames.iter().map(|row|row.packet.clone()).collect::<Vec<_>>();
        let before=owner.original_before();
        let gross=facts::settle(facts::Settlement {codec:&self.codec,selection:&owner.0.selection,
            preview:&owner.0.preview.get().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?.preview,
            ack:&ack,request_body:&deletion.body,before:before.protection(),after:post.protection(),
            before_resources:facts::Resources {bag:before.resources().ordinary_bag(),wallet:before.resources().wallet()},
            after_resources:facts::Resources {bag:post.resources().ordinary_bag(),wallet:post.resources().wallet()},
            send_floor:deletion.floor,postread_floor,through:self.sequence,history:&history,postread_packets:&post_packets})
            .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
        owner.0.post.set(post.clone()).map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
        let facts=persisted::known(owner,&history,postread_floor,gross.evidence())
            .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
        let native=CleanupKnown {owner:owner.clone(),facts:facts.clone()};
        self.cleanup_live(owner,reply.is_closed(),true).map_err(|cause|Error::after(cause,Effect::Mutation))?;
        permit.lock().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?.known(&native)
            .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
        let state=self.recruit_cleanup.as_ref().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?;
        *owner.0.final_seal.lock().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?=Some(FinalSeal {
            cursor:self.sequence,input:self.stonedun_reads.input_counter().load(Ordering::SeqCst),version:state.version,
            at:state.frames.last().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?.at});
        let publication=CleanupPublication {owner:owner.clone(),facts};
        let mut check=CleanupPublicationCheck {actor:self,owner:owner.clone()};
        permit.lock().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?.finish(&publication,&mut check)
            .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
        let publication180=Arc::new(publication);
        if let Some(sink)=&owner.0.call.cleanup_results180 {
            let mut rows=sink.lock().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
            if rows.len()>=30 || rows.iter().any(|row|row.owner.same(&owner)) {
                return Err(Error::after(Cause::ScopeChanged,Effect::Mutation));
            }
            rows.push(publication180.clone());
        }
        let credit=ReleasedSlotCredit(Arc::new(Credit {owner:owner.clone(),before:post.clone(),used:AtomicBool::new(false),
            publication180}));
        #[cfg(all(test,windows))]
        if let Some(hook)=CREDIT_HOOK.with(|slot|slot.borrow_mut().take()) {hook(&credit,&owner.0.admission,&post);}
        Ok(CleanupCompleted {before:post,credit})
    }

    async fn cleanup_read(&mut self,owner:&CleanupOwner,reply:&mut Reply)->Result<RecruitBefore,Error> {
        self.cleanup_clock_precheck145(owner).map_err(|cause|failed(cause,owner.0.wire.load(Ordering::SeqCst)!=0))?;
        self.cleanup_live(owner,reply.is_closed(),true).map_err(|cause|failed(cause,owner.0.wire.load(Ordering::SeqCst)!=0))?;
        let state=self.recruit_cleanup.as_mut().ok_or_else(||Error::before(Cause::ScopeChanged))?;
        state.query=None;state.reading=true;
        let cancel=owner.0.call.cancel.clone();
        let (mut read_reply,_read_receive)=oneshot::channel();
        let result=tokio::select! {biased;
            _=reply.closed()=>Err(failed(Cause::Cancelled,owner.0.wire.load(Ordering::SeqCst)!=0)),
            result=self.recruit_before(owner.0.admission.clone(),&cancel,&mut read_reply,owner.0.call.clone())=>result,
        };
        if let Some(state)=&mut self.recruit_cleanup {state.reading=false;}
        let before=result.map_err(|error|failed(error.cause,owner.0.wire.load(Ordering::SeqCst)!=0))?;
        self.cleanup_live(owner,reply.is_closed(),true).map_err(|cause|failed(cause,owner.0.wire.load(Ordering::SeqCst)!=0))?;
        Ok(before)
    }

    pub(super) fn cleanup_live(&mut self,owner:&CleanupOwner,closed:bool,drain:bool)->Result<(),Cause> {
        let state=self.recruit_cleanup.as_ref().ok_or(Cause::ScopeChanged)?;
        state.live()?;
        if !state.owner.same(owner) || closed || self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        owner.current().map_err(|_|Cause::ScopeChanged)?;
        if drain {self.drain_recruit_input().map_err(|e|{eprintln!("分解读取新输入：{}",line!());e.cause})?;}
        let state=self.recruit_cleanup.as_ref().ok_or(Cause::ScopeChanged)?;
        state.live()?;
        if drain && !self.buffer.is_empty() {return Err(Cause::ScopeChanged);}
        if state.fixed_clock_refresh {self.cleanup_clock_precheck145(owner)?;}
        else {owner.0.admission.original_result_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),
            self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;}
        Ok(())
    }

    pub(super) fn cleanup_final_input(&mut self,owner:&CleanupOwner,own_output:bool)->Result<(),Cause> {
        owner.current().map_err(|_|Cause::ScopeChanged)?;
        self.cleanup_final_input_after_current(owner,own_output)
    }

    // Only entered immediately after the same owner's full current check.
    pub(super) fn cleanup_final_input_after_current(&mut self,owner:&CleanupOwner,own_output:bool)->Result<(),Cause> {
        self.cleanup_final_input_after_current_in(owner,own_output,None)
    }
    pub(super) fn cleanup_final_input_after_current_in(&mut self,owner:&CleanupOwner,own_output:bool,
        original_db:Option<&rusqlite::Connection>)->Result<(),Cause> {
        owner.selection_age().inspect_err(|_|eprintln!("cleanup expired line {}",line!()))?;
        self.drain_recruit_input().map_err(|e|{eprintln!("分解读取新输入：{}",line!());e.cause})?;
        let before=owner.original_before();
        if !self.buffer.is_empty() || self.sequence!=before.0.cursor
            || !Arc::ptr_eq(&self.recruit_reads.origin,&before.0.origin)
            || before.0.input!=before.0.origin.input.load(Ordering::SeqCst)
            || (!own_output && before.0.version!=before.0.origin.version.load(Ordering::SeqCst)) {
            eprintln!("cleanup input changed line {}",line!());return Err(Cause::ScopeChanged);
        }
        owner.0.admission.check_control_actor_buffered(&self.codec,self.session_nonce,self.latest_role.as_ref(),
            self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst)).map_err(|error| {
                eprintln!("[cleanup296] final-control-before-sql refused {error:?}");
                error
            })?;
        let state=self.recruit_cleanup.as_ref().ok_or(Cause::ScopeChanged)?;
        state.live()?;
        if let Some(query)=&state.query {
            if Instant::now()>=query.began+crate::run_scope::live_window(6, 12) {return Err(Cause::Timeout);}
            if query.floor!=self.sequence {eprintln!("cleanup input changed line {}",line!());return Err(Cause::ScopeChanged);}
        }
        if Instant::now()>=owner.0.admission.deadline()? {eprintln!("cleanup input changed line {}",line!());return Err(Cause::ScopeChanged);}
        // Ticket-only DAILY validates its budget in every reservation, handoff and
        // wire transaction and again in socket_current_in under the final lock.
        // Its intermediate cursor checks do not need another database scan.
        let free_daily=owner.budget_quote().free_daily_day().map_err(|_|Cause::ScopeChanged)?.is_some();
        let preview_only=original_db.is_none() && !state.reading
            && state.query.as_ref().is_some_and(|q| q.command==11075)
            && owner.0.preview.get().is_none() && owner.0.wire.load(Ordering::SeqCst)==0;
        if !preview_only && !free_daily {
            owner.preflight_in(original_db).map_err(|_|Cause::ScopeChanged)?;
        }
        self.drain_recruit_input().map_err(|failure|{eprintln!("分解查账后有新输入：{}",line!());failure.cause})?;
        let before=owner.original_before();
        if !self.buffer.is_empty() || self.sequence!=before.0.cursor
            || before.0.input!=before.0.origin.input.load(Ordering::SeqCst)
            || (!own_output&&before.0.version!=before.0.origin.version.load(Ordering::SeqCst)) {
            eprintln!("cleanup input changed line {}",line!());return Err(Cause::ScopeChanged);
        }
        owner.selection_age().inspect_err(|_|eprintln!("cleanup expired line {}",line!()))?;
        if let Some(query)=self.recruit_cleanup.as_ref().and_then(|state|state.query.as_ref()) {
            if Instant::now()>=query.began+crate::run_scope::live_window(6, 12) {return Err(Cause::Timeout);}
        }
        owner.0.admission.check_control_actor_buffered(&self.codec,self.session_nonce,self.latest_role.as_ref(),
            self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst)).map_err(|error| {
                eprintln!("[cleanup296] final-control-after-sql refused {error:?}");
                error
            })?;
        owner.current().map_err(|_|Cause::ScopeChanged)
    }

    pub(in crate::transport) fn recruit_cleanup_before_send(&mut self,command:u16,body:&[u8])
        ->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(state)=&self.recruit_cleanup else {return Ok(None);};
        state.live().map_err(Failure::from)?;
        let owner=state.owner.clone();
        #[cfg(test)]
        let _deep_send_context=owner.cost_context();
        #[cfg(test)]
        let _deep_before_send=owner.cost_span("send.before-owner");
        #[cfg(test)]
        let _deep_before_kind=owner.cost_span(match command {11076=>"send.before-delete",11075=>"send.before-preview",_=>"send.before-read"});
        if state.reading {
            self.cleanup_fixed_clock_send145(command,body).map_err(Failure::from)?;
            self.recruit_reads.check_owner(&owner.0.admission).map_err(Failure::from)?;
            let pending=self.recruit_reads.pending.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if pending.read.command()!=command || pending.body.as_ref()!=body || pending.floor!=self.sequence {
                return Err(Cause::ScopeChanged.into());
            }
            owner.current().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        } else {
            let query=state.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if query.command!=command || query.body.as_ref()!=body || query.send.is_some() || query.floor!=self.sequence {
                return Err(Cause::ScopeChanged.into());
            }
            #[cfg(test)]
            let deep_before_final=owner.cost_span(match command {11076=>"send.delete-before-final-input",_=>"send.preview-before-final-input"});
            self.cleanup_final_input(&owner,false).map_err(Failure::from)?;
            #[cfg(test)]
            drop(deep_before_final);
        }
        #[cfg(test)]
        let _deep_account_permit=owner.cost_span(match command {11076=>"send.delete-account-permit",11075=>"send.preview-account-permit",_=>"send.read-account-permit"});
        let permit=owner.0.admission.cleanup_account_permit_after_current213().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        owner.0.call.check().map_err(Failure::from)?;
        Ok(Some(permit))
    }

    pub(in crate::transport) fn recruit_cleanup_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)
        ->Result<(),Failure> {
        let Some(state)=&self.recruit_cleanup else {return Ok(());};
        let owner=state.owner.clone();
        #[cfg(test)]
        let _deep_send_context=owner.cost_context();
        #[cfg(test)]
        let _deep_sending=owner.cost_span("send.sending-owner");
        #[cfg(test)]
        let _deep_sending_kind=owner.cost_span(match command {11076=>"send.sending-delete",11075=>"send.sending-preview",_=>"send.sending-read"});
        state.live().map_err(Failure::from)?;
        if state.reading {
            owner.current().map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.cleanup_fixed_clock_send145(command,body).map_err(Failure::from)?;
            self.recruit_reads.check_owner(&owner.0.admission).map_err(Failure::from)?;
            return Ok(());
        }
        let state=self.recruit_cleanup.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command || query.body.as_ref()!=body || query.floor!=floor || query.send.is_some() {
            return Err(Cause::ScopeChanged.into());
        }
        state.serial=state.serial.checked_add(1).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let outbound=Outbound {body:Arc::from(body),wire:Arc::from(wire),floor,serial:state.serial,written_at:None};
        query.send=Some(outbound.clone());
        if command==11076 {
            let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let sampled=owner.timestamp().map_err(|_|Failure::from(Cause::ScopeChanged))?;
            if !persisted::current_cleanup_packet(wire,body,sampled) {
                eprintln!("伙伴清理：发送前校验失败，未发送分解");
                return Err(Cause::ScopeChanged.into());
            }
            if owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {
                return Err(Cause::ScopeChanged.into());
            }
            owner.0.call.cleanup_mutated.store(true,Ordering::SeqCst);
            #[cfg(test)]
            let deep_wire_witness=owner.cost_span("send.wire-witness");
            let witness=CleanupWire {owner:owner.clone(),facts:json!({"floor":floor,"serial":outbound.serial,
                "command":command,"body":body,"wire":wire})};
            #[cfg(test)]
            drop(deep_wire_witness);
            #[cfg(test)]
            let deep_wire_durable=owner.cost_span("send.wire-durable");
            permit.lock().map_err(|_|Failure::from(Cause::ScopeChanged))?.wire_entered(&witness)
                .map_err(|_|Failure::from(Cause::ScopeChanged))?;
            self.recruit_cleanup.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?.deletion=Some(outbound);
            #[cfg(test)]
            drop(deep_wire_durable);
        }
        // This runs AFTER actual SQLite lock waits, immediately before Actor writes bytes.
        #[cfg(test)]
        let deep_after_wire=owner.cost_span(match command {11076=>"send.delete-after-durable-final-input",_=>"send.preview-sending-final-input"});
        let checked=self.cleanup_final_input(&owner,true);
        #[cfg(test)]
        drop(deep_after_wire);
        checked.map_err(Failure::from)
    }
    pub(in crate::transport) fn recruit_cleanup_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(state)=&mut self.recruit_cleanup else {return Ok(());};
        if !state.reading {
            let query=state.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let send=query.send.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if query.command!=command || send.written_at.is_some() {return Err(Cause::ScopeChanged.into());}
            send.written_at=Some(Instant::now());
            if command==11076 {state.deletion=Some(send.clone());}
        }
        if !state.reading && command==11076 && state.owner.0.wire.compare_exchange(1,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {
            return Err(Cause::ScopeChanged.into());
        }
        Ok(())
    }

    async fn cleanup_query(&mut self,owner:&CleanupOwner,command:u16,reply:&mut Reply)->Result<Packet,Error> {
        if !matches!(command,11075|11076) {return Err(Error::before(Cause::ScopeChanged));}
        #[cfg(all(test,windows))]
        self.cleanup_query_timing145(owner,"before-fixture-age",command);
        #[cfg(all(test,windows))]
        tests::edges145::before_query(owner,command);
        #[cfg(all(test,windows))]
        self.cleanup_query_timing145(owner,"after-fixture-age",command);
        if command==11076 {self.cleanup_final_input(owner,false).map_err(Error::before)?;}
        let body=self.codec.encode(command,&owner.values()).map_err(|_|Error::before(Cause::InvalidPacket))?;
        facts::request(&self.codec,command,&body).map_err(|_|Error::before(Cause::InvalidPacket))?;
        let began=Instant::now();let floor=self.sequence;
        self.recruit_cleanup.as_mut().ok_or_else(||Error::before(Cause::ScopeChanged))?.query=
            Some(QueryOwner {command,body:body.clone().into(),floor,began,reply:None,send:None});
        if command==11075 {self.cleanup_final_input(owner,false).map_err(Error::before)?;}
        let deadline=owner.0.admission.deadline().map_err(Error::before)?;
        let end=(began+crate::run_scope::live_window(6, 12)).min(deadline);
        #[cfg(all(test,windows))]
        self.cleanup_query_timing145(owner,"query-created",command);
        let stop=self.stop.clone();let cancel=owner.0.call.cancel.clone();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(failed(Cause::Cancelled,owner.0.wire.load(Ordering::SeqCst)!=0)),
            _=stop.cancelled()=>return Err(failed(Cause::Disconnected,owner.0.wire.load(Ordering::SeqCst)!=0)),
            _=reply.closed()=>return Err(failed(Cause::Cancelled,owner.0.wire.load(Ordering::SeqCst)!=0)),
            result=tokio::time::timeout_at(end,self.send(command,&body))=>match result {
                Ok(Ok(()))=>{},Ok(Err(error))=>return Err(failed(error.cause,owner.0.wire.load(Ordering::SeqCst)!=0)),
                Err(_)=>return Err(failed(if Instant::now()>=deadline {Cause::ScopeChanged}else{Cause::Timeout},owner.0.wire.load(Ordering::SeqCst)!=0)),
            }
        }
        #[cfg(all(test,windows))]
        self.cleanup_query_timing145(owner,"send-complete",command);
        let mut quiet=None;
        loop {
            let wire=owner.0.wire.load(Ordering::SeqCst)!=0;
            if Instant::now()>=end {
                #[cfg(all(test,windows))]
                self.cleanup_query_timing145(owner,"query-deadline",command);
                return Err(failed(if Instant::now()>=deadline {Cause::ScopeChanged}else{Cause::Timeout},wire));
            }
            let state=self.recruit_cleanup.as_ref().ok_or_else(||failed(Cause::ScopeChanged,wire))?;
            state.live().map_err(|cause|failed(cause,wire))?;
            let query=state.query.as_ref().ok_or_else(||failed(Cause::ScopeChanged,wire))?;
            if query.reply.is_some() {
                let last=state.frames.last().map_or(began,|row|row.at);
                let due=*quiet.get_or_insert(last+QUIET);
                if Instant::now()>=due {
                    #[cfg(all(test,windows))]
                    self.cleanup_query_timing145(owner,"quiet-complete-before-clock-transition",command);
                    self.cleanup_result_to_clock145(owner).map_err(|cause|failed(cause,wire))?;
                    self.cleanup_live(owner,reply.is_closed(),true).map_err(|cause|failed(cause,wire))?;
                    return self.recruit_cleanup.as_ref().and_then(|state|state.query.as_ref())
                        .and_then(|query|query.reply.clone()).ok_or_else(||failed(Cause::ScopeChanged,wire));
                }
            }
            let due=quiet.unwrap_or(end).min(end);let input=self.stonedun_reads.input_counter();
            tokio::select! {biased;
                _=cancel.cancelled()=>return Err(failed(Cause::Cancelled,wire)),
                _=stop.cancelled()=>return Err(failed(Cause::Disconnected,wire)),
                _=reply.closed()=>return Err(failed(Cause::Cancelled,wire)),
                _=tokio::time::sleep_until(due)=>{},
                packet=self.read_actor_observed_packet(&input)=>{
                    let packet=packet.map_err(|e|failed(e.cause,wire))?;
                    #[cfg(all(test,windows))]
                    self.cleanup_query_timing145(owner,"packet-decoded-before-remember",command);
                    self.remember(packet).map_err(|e|failed(e.cause,wire))?;
                    #[cfg(all(test,windows))]
                    self.cleanup_query_timing145(owner,"packet-remembered",command);
                    quiet=None;
                }
            }
        }
    }
}
impl Actor {
    pub(in crate::transport) fn cleanup_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure> {
        if command!=11076{return Ok(None);}let Some(state)=self.recruit_cleanup.as_ref()else{return Ok(None);};let owner=state.owner.clone();
        let identity=crate::spending::identity(owner.account(),owner.channel(),owner.rid(),owner.server()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let journal=crate::economic::Journal::for_role(owner.journal_path(),&identity,owner.rid(),owner.server()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let outbound=state.deletion.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("cleanup-lease-before-lock",owner.journal_path());
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("cleanup-lease-before-lock",owner.journal_path());
        let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,&owner,self.sequence,outbound.serial,body,&outbound.wire)).map_err(|e|{
            eprintln!("伙伴清理发送前交叉复核：{e:?}");
            Failure::from(Cause::ScopeChanged)
        })?;
        self.cleanup_final_input_after_current_in(&owner,true,Some(guard.connection())).map_err(Failure::from)?;Ok(Some(guard))
    }
}
