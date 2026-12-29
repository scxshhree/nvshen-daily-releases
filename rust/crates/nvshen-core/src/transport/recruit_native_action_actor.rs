use super::*;

pub(super) struct AfterRead {pub(super) role:Packet,pub(super) bag:Page,pub(super) wallet:Packet,pub(super) pools:Packet,pub(super) pool_updates:Vec<Packet>,
    pub(super) base:Vec<Packet>,pub(super) detail:Vec<Packet>,pub(super) requests:Vec<SolicitedDetail>,pub(super) daily:Option<Packet>,
    pub(super) clock:Packet,pub(super) postread_floor:u64}

impl Actor {
    pub(in crate::transport) fn drain_recruit_input(&mut self)->Result<(),Failure> {
        self.drain_scope_input().map_err(|failure|{
            #[cfg(all(test,windows))]{self.arena235_cw_event("drain-scope-original-refused",None);crate::transport::arena235::cw_diagnostics::note("scope-drain",&format!("{failure:?}"));}
            failure
        })?;
        #[cfg(windows)]
        let native={
            use std::os::windows::io::AsSocket;
            std::net::TcpStream::from(self.stream.as_socket().try_clone_to_owned()
                .map_err(|error|Failure::io(WireOperation::Read,&error,self.buffer.len()))?)
        };
        #[cfg(unix)]
        let native={
            use std::os::fd::AsFd;
            std::net::TcpStream::from(self.stream.as_fd().try_clone_to_owned()
                .map_err(|error|Failure::io(WireOperation::Read,&error,self.buffer.len()))?)
        };
        #[cfg(any(windows,unix))]
        {
            // A blocking SQL wait may outlast the async reactor's cached readiness.
            match native.peek(&mut [0u8;1]) {
                Ok(count)=>{
                    #[cfg(all(test,windows))]{self.arena235_cw_event("native-peek-original-refused",None);crate::transport::arena235::cw_diagnostics::note("native-peek",&format!("original_peek_count={count}; no complete Packet consumed here"));}
                    self.stonedun_reads.input_seen();
                    if count==0 {Err(Failure::eof(self.buffer.len()))}
                    else {Err(Cause::ScopeChanged.into())}
                },
                Err(error) if error.kind()==std::io::ErrorKind::WouldBlock=>Ok(()),
                Err(error)=>Err(Failure::io(WireOperation::Read,&error,self.buffer.len())),
            }
        }
        #[cfg(not(any(windows,unix)))]
        {Err(Cause::ScopeChanged.into())}
    }
    pub(in crate::transport) async fn recruit_single_message(&mut self,message:SingleMessage)->bool {
        let SingleMessage {admission,cancel,mut reply,call}=message;
        let mut result=self.recruit_single_owned(admission,&cancel,&mut reply,call.clone()).await
            .map_err(|error|call.after_cleanup_error(error));
        if let Ok(report)=&mut result {
            report.cleanup_mutated=call.cleanup_mutated.load(Ordering::SeqCst);
            if report.cleanup_mutated {report.before_wire=false;}
        }
        let fatal=matches!(&result,Err(error) if error.outcome!=Outcome::NotSent)
            || result.as_ref().is_ok_and(|report|report.pending && !report.before_wire);
        if fatal && self.diagnostic.get().is_none() {
            let cause=result.as_ref().err().map_or(Cause::ScopeChanged,|error|error.cause);
            let _:Result<(),Error>=self.terminal_result(ClosePhase::Request,
                RequestSpec {command:23201,expected:23201,effect:Effect::Mutation,timeout:Duration::from_secs(6)},
                Err(TerminalFailure::after(cause.into(),Effect::Mutation)));
        }
        self.recruit_action=None;
        let _=reply.send(result);fatal
    }

    async fn recruit_single_owned(&mut self,admission:ReadAdmission,cancel:&CancellationToken,
        reply:&mut oneshot::Sender<Result<SingleReport,Error>>,call:CallLife)->Result<SingleReport,Error> {
        self.recruit_one_owned180(admission,cancel,reply,call,None).await
    }

    #[inline(never)]
    pub(in crate::transport::recruit_native_read::action) fn recruit_one_owned180<'a>(
        &'a mut self,admission:ReadAdmission,cancel:&'a CancellationToken,
        reply:&'a mut oneshot::Sender<Result<SingleReport,Error>>,call:CallLife,
        shared:Option<configured180::DrawContext180<'a>>)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=Result<SingleReport,Error>>+Send+'a>> {
        Box::pin(self.recruit_one_owned_inner180(admission,cancel,reply,call,shared))
    }

    async fn recruit_one_owned_inner180(
        &mut self,admission:ReadAdmission,cancel:&CancellationToken,
        reply:&mut oneshot::Sender<Result<SingleReport,Error>>,call:CallLife,
        shared:Option<configured180::DrawContext180<'_>>)->Result<SingleReport,Error> {
        if self.bossrealm.is_some()||self.endless2.is_some()||self.pyramid.is_some()||self.element.is_some()||self.heaven.is_some()||self.recruit_action.is_some() {return Err(Error::before(Cause::ScopeChanged));}
        admission.recheck().map_err(|_|Error::before(Cause::ScopeChanged))?;
        let (journal,journal_custody,legacy,shared_policy,shared_run,shared_planner,supplied_before)=
            if let Some(shared)=shared {
                if !shared.admission.same(&admission) || shared.run.is_nil() {
                    return Err(Error::before(Cause::ScopeChanged));
                }
                shared.custody.current().map_err(|_|Error::before(Cause::ScopeChanged))?;
                if let Some(legacy)=&shared.legacy {legacy.current(admission.identity())
                    .map_err(|_|Error::before(Cause::ScopeChanged))?;}
                (shared.journal,shared.custody,shared.legacy,Some(shared.policy),Some(shared.run),
                    Some(shared.planner),shared.before)
            } else {
                let journal_path=admission.journal_path().map_err(|_|Error::before(Cause::ScopeChanged))?;
                let legacy=admission.recruit_source_lock().map_err(|_|Error::before(Cause::ScopeChanged))?.map(Arc::new);
                let custody=JournalCustody::capture(&journal_path).map_err(|_|Error::before(Cause::ScopeChanged))?;
                let journal=Journal::for_role(&journal_path,admission.identity(),admission.role().rid,&admission.role().server_id)
                    .map_err(|_|Error::before(Cause::ScopeChanged))?;
                (journal,custody,legacy,None,None,None,None)
            };
        if !journal.recruit_pending().map_err(|_|Error::before(Cause::ScopeChanged))?.is_empty() {
            return Ok(SingleReport {pending:true,before_wire:true,detail:"Original recruit attempt is unresolved; no replay".into(),..SingleReport::default()});
        }
        if supplied_before.is_none() && admission.daily() {
            let free_day=(admission.options().normalized_values()["allow_gold"]==false)
                .then(||admission.day()).transpose().map_err(Error::before)?;
            if let Err(reason)=journal.recruit_history_preflight(free_day) {
                return Ok(SingleReport {pending:true,before_wire:true,
                    detail:format!("招募前核对未结算记录失败：{reason:?}"),..SingleReport::default()});
            }
        }
        let (mut read_reply,_read_receive)=oneshot::channel();
        #[cfg(all(test,windows))]
        tests::edges127::before_acquisition(&admission);
        let before=if let Some(before)=supplied_before {
            if !before.0.admission.same(&admission) {return Err(Error::before(Cause::ScopeChanged));}
            before.check_collection_age(Instant::now()).map_err(Error::before)?;
            before
        } else {tokio::select! {biased;
            _=reply.closed()=>return Err(Error::before(Cause::Cancelled)),
            result=self.recruit_before(admission.clone(),cancel,&mut read_reply,call.clone())=>result?,
        }};
        call.check().map_err(Error::before)?;
        let policy=match shared_policy {Some(policy)=>policy,
            None=>admission.original_policy().map_err(|_|Error::before(Cause::ScopeChanged))?};
        let run=shared_run.unwrap_or_else(uuid::Uuid::new_v4);
        let mut local_planner;
        let planner=if let Some(planner)=shared_planner {planner} else {
            let budget=if admission.daily() {RecruitBudget::daily(admission.options(),before.daily().ok_or_else(||Error::before(Cause::InvalidPacket))?)}
                else{RecruitBudget::manual(admission.options())};
            local_planner=RecruitPlanner::new(RecruitRules::bundled().map_err(|_|Error::before(Cause::InvalidPacket))?,admission.options().clone(),budget)
                .map_err(|_|Error::before(Cause::InvalidPacket))?;
            &mut local_planner
        };
        let unavailable_before193=before.clone();
        let (before,proposal,slot_use)=match self.recruit_prepare_cleanup130(planner,&admission,before,policy.as_ref(),
            &journal_custody,&legacy,run,&call,reply).await? {
            cleanup_prepare::PreparedSingle::Ready {before,proposal,slot_use}=>(before,proposal,slot_use),
            cleanup_prepare::PreparedSingle::Nonconsuming(RecruitNext::Blocked(crate::recruit_domain::RecruitBlock::NeedProtectedCleanup(requirement)))=>
                return Ok(SingleReport {before_wire:true,detail:"CleanupRequired".into(),cleanup_required:Some(requirement),..SingleReport::default()}),
            cleanup_prepare::PreparedSingle::Nonconsuming(RecruitNext::Unavailable(unavailable))=>
                return Ok(SingleReport {before_wire:true,detail:format!("Unavailable({unavailable:?})"),
                    unavailable180:Some(configured180::Unavailable193::new(*unavailable,unavailable_before193)),..SingleReport::default()}),
            cleanup_prepare::PreparedSingle::Nonconsuming(RecruitNext::Idle(idle))=>
                return Ok(SingleReport {before_wire:true,detail:format!("Idle({idle:?})"),idle180:Some(idle),..SingleReport::default()}),
            cleanup_prepare::PreparedSingle::Nonconsuming(other)=>return Ok(SingleReport {before_wire:true,detail:format!("{other:?}"),..SingleReport::default()}),
        };
        if proposal.consumption().paid_total().is_some() {
            admission.check_policy(policy.as_ref().ok_or_else(||Error::before(Cause::ScopeChanged))?)
                .map_err(|_|Error::before(Cause::ScopeChanged))?;
        }
        let owner=ActionOwner(Arc::new(Original {admission,before,proposal,slot_use,policy,journal:journal_custody,legacy,
            run,attempt:uuid::Uuid::new_v4(),wire:AtomicU8::new(0),handed:OnceLock::new(),final_seal:Mutex::new(None)}));
        let mut check=ActionCheck {actor:self,owner:owner.clone(),failed_at:None};
        call.retain_attempt193(super::super::attempt193::Attempt193::draw(owner.clone(),journal.clone())).map_err(Error::before)?;
        let mut permit=match journal.reserve_recruit(&mut check) {
            Ok(permit)=>permit,
            Err(reason)=>{
                let changed=check.failed_at;
                if let Some(collection)=&mut check.actor.recruit_reads.collection {
                    let detail=match changed {
                        Some(stage)=>stage.to_owned(),
                        None=>format!("账本校验失败（{reason:?}）"),
                    };
                    collection.protection_error=Some(format!("登记招募前：{detail}"));
                }
                return Err(Error::before(Cause::ScopeChanged));
            }
        };
        #[cfg(all(test,windows))]
        tests::history146::reserved(owner.journal_path());
        let handoff=match permit.handoff(&mut check) {
            Ok(value)=>value,
            Err(reason)=>{
                let witness=NativeUnsent::before_handoff(owner.clone());
                if let Err(error)=permit.not_sent(&witness) {
                    eprintln!("招募交接中断 {reason:?}，取消登记失败：{error:?}");
                }
                return Err(Error::before(Cause::ScopeChanged));
            }
        };
        owner.0.handed.set(handoff.before_sha256().into()).map_err(|_|Error::before(Cause::ScopeChanged))?;
        let permit=Arc::new(Mutex::new(permit));
        self.recruit_action=Some(ActionState {owner:owner.clone(),call,frames:Vec::new(),bytes:0,serial:0,query:None,
            sends:Vec::new(),version:0,failure:None,permit:Some(permit.clone()),draw:None,ack:None});
        let mut report=SingleReport {attempt:Some(owner.attempt_id().simple().to_string()),pending:true,..SingleReport::default()};
        #[cfg(all(test,windows))]
        tests::edges127::prepared(&owner);
        let executed=async {
            let (ack_packets,_)=self.recruit_action_query(&owner,23201,owner.proposal().request_values(),&[23201],false,reply).await?;
            let outbound=self.recruit_action.as_ref().unwrap().draw.clone().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?;
            planner.record_handoff(owner.proposal(),outbound.floor,owner.0.before.pools().boundary())
                .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
            let ack=NativeAck {owner:owner.clone(),packet:ack_packets[0].clone(),outbound:outbound.clone()};
            ack.check().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
            #[cfg(all(test,windows))]
            tests::edges127::before_postreads(&owner);
            let after=self.recruit_action_after(&owner,reply).await?;
            let action=self.recruit_action.as_ref().unwrap();let history=action.frames.iter().map(|row|row.packet.clone()).collect::<Vec<_>>();
            let (pool_full,pool_updates)=owner.0.before.pools().native_sources();
            let (base,detail,requests)=persisted::before_owned(&owner.0.before)?;
            let input=settlement::DrawInput {codec:&self.codec,request_body:&outbound.body,consumption:owner.proposal().consumption(),
                before:settlement::BeforeResources {role:Some(owner.0.before.0.frames.iter().rev().find(|row|row.packet.command==10301)
                        .map(|row|&row.packet).ok_or_else(||Error::after(Cause::InvalidPacket,Effect::Mutation))?),
                    bag:owner.0.before.resources().ordinary_bag(),wallet_base:&owner.0.before.0.resources.baseline,
                    wallet_updates:&owner.0.before.0.resources.updates,wallet:owner.0.before.resources().wallet(),
                    pools:settlement::PoolRead {full:pool_full,updates:&pool_updates},
                    owned:settlement::OwnedRead {base:&base,detail:&detail,requests:&requests}},
                after:settlement::AfterResources {role:Some(&after.role),bag:&after.bag,wallet:&after.wallet,pools:settlement::PoolRead {full:&after.pools,updates:&after.pool_updates},
                    owned:settlement::OwnedRead {base:&after.base,detail:&after.detail,requests:&after.requests}},
                send_floor:outbound.floor,postread_floor:after.postread_floor,through:self.sequence,
                server_before:u32::try_from(owner.timestamp()).map_err(|_|Error::after(Cause::InvalidPacket,Effect::Mutation))?,
                server_after:after.clock.data.as_ref().unwrap()["time"].as_u64().and_then(|v|u32::try_from(v).ok())
                    .ok_or_else(||Error::after(Cause::InvalidPacket,Effect::Mutation))?,history:&history};
            let gross=settlement::validate(input).map_err(|reason|{
                report.detail=format!("结算核对失败：{reason:?}");
                Error::after(Cause::ScopeChanged,Effect::Mutation)
            })?;
            let mut facts=persisted::settlement(&owner,&after,&history,outbound.floor)?;
            facts["queries"]=json!(self.recruit_action.as_ref().unwrap().sends.iter().map(|send|json!({
                "command":send.command,"body":send.body.as_ref(),"wire":send.wire.as_ref(),
                "floor":send.floor,"serial":send.serial,"written":send.written_at.is_some()})).collect::<Vec<_>>());
            if let Some(original)=owner.0.before.daily() {
                let server_after=after.clock.data.as_ref().unwrap()["time"].as_u64().and_then(|time|u32::try_from(time).ok())
                    .ok_or_else(||Error::after(Cause::InvalidPacket,Effect::Mutation))?;
                let boundary=ReadBoundary::from_actor_read(self.session_nonce,after.postread_floor,self.sequence,server_after)
                    .map_err(|_|Error::after(Cause::InvalidPacket,Effect::Mutation))?;
                let after_daily=DailyRecruitObservation::from_native_read(&self.codec,after.daily.as_ref()
                    .ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?,boundary)
                    .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
                facts["dailyProgress"]=original.confirm_single_native_progress(&after_daily)
                    .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
            }
            facts.as_object_mut().expect("original settlement object")
                .extend(gross.phase_amounts().as_object().expect("gross amounts object").clone());
            facts["sendFloor"]=json!(outbound.floor);facts["postCursor"]=json!(self.sequence);facts["gross"]=gross.evidence();
            let known=NativeSettlement {owner:owner.clone(),facts:facts.clone(),gold_debit:gross.gross_gold_debit(),gold_income:gross.gross_gold_income(),diamond_debit:gross.diamonds_used(),diamond_income:gross.ledger_income()};
            self.recruit_action_live(&owner,reply.is_closed(),true).map_err(|cause|Error::after(cause,Effect::Mutation))?;
            permit.lock().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?.known(&known)
                .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
            let (_,clock)=owner.0.admission.original_result_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),
                self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst)).map_err(|cause|Error::after(cause,Effect::Mutation))?;
            let action=self.recruit_action.as_ref().unwrap();
            *owner.0.final_seal.lock().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?=Some(FinalSeal {cursor:self.sequence,
                input:self.stonedun_reads.input_counter().load(Ordering::SeqCst),version:action.version,
                at:action.frames.last().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?.at,clock});
            let publication=NativePublication {owner:owner.clone(),facts};
            let mut check=PublicationCheck {actor:self,owner:owner.clone()};
            permit.lock().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?.finish(&publication,&mut check)
                .map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
            #[cfg(all(test,windows))]
            let proposal127_clone=tests::edges127::proposal127::before_settle(planner,&owner,&known);
            #[cfg(all(test,windows))]
            let settlement_proposal=proposal127_clone.as_ref().unwrap_or_else(||owner.proposal());
            #[cfg(not(all(test,windows)))]
            let settlement_proposal=owner.proposal();
            planner.settle_from_native(settlement_proposal,&known).map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
            #[cfg(all(test,windows))]
            tests::edges127::proposal127::after_settle(planner,&owner,&known);
            Ok::<_,Error>(configured180::CompletedDraw180::from_original(known,publication))
        }.await;
        match executed {
            Ok(native)=>{report.settled=true;report.pending=false;report.facts=Some(native.evidence());
                report.native180=Some(native);report.detail="Independently settled original single draw".into();},
            Err(error)=>{
                if report.detail.is_empty(){report.detail=error.to_string();}
                report.before_wire=!owner.wire_possible193();
                if let Some(action)=&self.recruit_action {
                    let stage=action.query.as_ref().map(|q|q.command).or_else(||action.sends.last().map(|s|s.command));
                    let commands=action.frames.iter().rev().take(18).map(|p|p.packet.command).collect::<Vec<_>>();
                    report.detail=format!("招募校验中断：{}；写入完成 {}，阶段 {:?}，最近应答 {:?}",
                        report.detail,owner.0.wire.load(Ordering::SeqCst)==2,stage,commands);
                }
                if report.before_wire {let unsent=NativeUnsent {owner:owner.clone()};
                    if permit.lock().ok().is_some_and(|mut permit|permit.not_sent(&unsent).is_ok()) {
                        report.pending=false;
                        if unsent.socket_refused() {report.detail="招募发送前校验中断，已确认未发出".into();}
                    } else {report.before_wire=false;}}
            },
        }
        Ok(report)
    }

    fn recruit_action_live(&mut self,owner:&ActionOwner,closed:bool,drain:bool)->Result<(),Cause> {
        let action=self.recruit_action.as_ref().ok_or(Cause::ScopeChanged)?;
        action.live()?;
        if !action.owner.same(owner) || closed || self.stop.is_cancelled() {return Err(Cause::Cancelled);}
        owner.current().map_err(|_|Cause::ScopeChanged)?;
        if drain {self.drain_recruit_input().map_err(|error|error.cause)?;}
        self.recruit_action.as_ref().ok_or(Cause::ScopeChanged)?.live()?;
        if !self.buffer.is_empty() && drain {return Err(Cause::ScopeChanged);}
        let clock_query=self.recruit_action.as_ref().and_then(|action|action.query.as_ref())
            .is_some_and(|query|query.command==1199 && query.replies.is_empty());
        if clock_query {
            owner.0.admission.result_clock_precheck(&self.codec,self.session_nonce,self.latest_role.as_ref())?;
        } else {
            owner.0.admission.original_result_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),
                self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))?;
        }
        Ok(())
    }

    pub(in crate::transport) fn recruit_action_before_send(&mut self,command:u16,body:&[u8])
        ->Result<Option<crate::accounts::SendPermit>,Failure> {
        let Some(action)=&self.recruit_action else {return Ok(None);};
        let owner=action.owner.clone();
        action.live().map_err(Failure::from)?;
        let query=action.query.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command || query.body.as_ref()!=body || query.send.is_some() || query.floor!=self.sequence {
            return Err(Cause::ScopeChanged.into());
        }
        if command==23201 {
            let mut check=ActionCheck {actor:self,owner:owner.clone(),failed_at:None};
            check.recheck().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        } else {self.recruit_action_live(&owner,false,true).map_err(Failure::from)?;}
        let permit=owner.0.admission.account_send_permit().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        self.recruit_action.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.call.check().map_err(Failure::from)?;
        Ok(Some(permit))
    }
    pub(in crate::transport) fn recruit_action_sending(&mut self,command:u16,body:&[u8],wire:&[u8],floor:u64)
        ->Result<(),Failure> {
        let Some(action)=&mut self.recruit_action else {return Ok(());};
        action.live().map_err(Failure::from)?;action.owner.current().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let query=action.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command || query.body.as_ref()!=body || query.floor!=floor || query.send.is_some() {
            return Err(Cause::ScopeChanged.into());
        }
        action.serial=action.serial.checked_add(1).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let outbound=Outbound {command,body:Arc::from(body),wire:Arc::from(wire),floor,serial:action.serial,written_at:None};
        if command==23201 {
            if action.owner.0.wire.compare_exchange(0,1,Ordering::SeqCst,Ordering::SeqCst).is_err() {
                return Err(Cause::ScopeChanged.into());
            }
            #[cfg(all(test,windows))]
            tests::edges127::entered_query(&action.owner,query.began);
            let witness=NativeWireEntry {owner:action.owner.clone(),facts:json!({"floor":floor,"serial":action.serial,
                "command":command,"body":body,"wire":wire})};
            action.permit.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.lock()
                .map_err(|_|Failure::from(Cause::ScopeChanged))?.wire_entered(&witness)
                .map_err(|_|Failure::from(Cause::ScopeChanged))?;
            action.draw=Some(outbound.clone());
        }
        action.bytes=action.bytes.checked_add(wire.len()).filter(|bytes|*bytes<=MAX_BYTES)
            .ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if action.sends.len()>=MAX_FRAMES {return Err(Cause::ScopeChanged.into());}
        action.sends.push(outbound.clone());
        query.send=Some(outbound);
        if command==23201 {
            let owner=action.owner.clone();
            self.recruit_action_final_wire_check().map_err(|e|{
                owner.refused_before_socket();Failure::from(e)
            })?;
        }
        else {
            let owner=self.recruit_action.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.owner.clone();
            self.recruit_action_live(&owner,false,true).map_err(Failure::from)?;
            let query=self.recruit_action.as_ref().and_then(|action|action.query.as_ref()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            let deadline=owner.0.admission.deadline().map_err(Failure::from)?;
            if Instant::now()>=deadline {return Err(Cause::ScopeChanged.into());}
            if Instant::now()>=query.began+Duration::from_secs(6) {return Err(Cause::Timeout.into());}
        }
        Ok(())
    }
    fn recruit_action_final_wire_check(&mut self)->Result<(),Cause> {
        let action=self.recruit_action.as_ref().ok_or(Cause::ScopeChanged)?;
        let owner=action.owner.clone();action.live()?;
        if owner.0.wire.load(Ordering::SeqCst)!=1 {return Err(Cause::ScopeChanged);}
        owner.current().map_err(|_|Cause::ScopeChanged)?;
        self.drain_recruit_input().map_err(|failure|failure.cause)?;
        let action=self.recruit_action.as_ref().ok_or(Cause::ScopeChanged)?;action.live()?;
        if !self.buffer.is_empty() || self.sequence!=owner.0.before.0.cursor || !action.frames.is_empty() {
            return Err(Cause::ScopeChanged);
        }
        let began=action.query.as_ref().ok_or(Cause::ScopeChanged)?.began;
        let deadline=owner.0.admission.deadline()?;
        if Instant::now()>=deadline {return Err(Cause::ScopeChanged);}
        if Instant::now()>=began+Duration::from_secs(6) {return Err(Cause::Timeout);}
        owner.0.before.check_collection_age(Instant::now())?;
        if let Some(slot)=&owner.0.slot_use {
            if slot.run_id()!=owner.run_id() {return Err(Cause::ScopeChanged);}
            slot.recheck_after_owned_output(&owner.0.admission,&owner.0.before).map_err(|_|Cause::ScopeChanged)?;
        }
        owner.0.admission.check_control_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),
            self.activity_epoch.load(Ordering::SeqCst))?;
        action.call.check()?;owner.current().map_err(|_|Cause::ScopeChanged)
    }
    pub(in crate::transport) fn recruit_action_written(&mut self,command:u16)->Result<(),Failure> {
        let Some(action)=&mut self.recruit_action else {return Ok(());};
        let query=action.query.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let send=query.send.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let last=action.sends.last_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if query.command!=command || send.command!=command || send.floor!=self.sequence
            || send.serial!=last.serial || send.written_at.is_some() || last.written_at.is_some() {
            return Err(Cause::ScopeChanged.into());
        }
        if command==23201 && action.owner.0.wire.compare_exchange(1,2,Ordering::SeqCst,Ordering::SeqCst).is_err() {
            return Err(Cause::ScopeChanged.into());
        }
        let at=Instant::now();send.written_at=Some(at);last.written_at=Some(at);
        if command==23201 {
            let draw=action.draw.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
            if draw.serial!=send.serial || draw.written_at.is_some() {return Err(Cause::ScopeChanged.into());}
            draw.written_at=Some(at);
        }
        Ok(())
    }

    async fn recruit_action_query(&mut self,owner:&ActionOwner,command:u16,values:Value,responses:&[u16],multi:bool,
        reply:&mut oneshot::Sender<Result<SingleReport,Error>>)->Result<(Vec<Packet>,u64),Error> {
        if command==23201 {
            let mut check=ActionCheck {actor:self,owner:owner.clone(),failed_at:None};check.recheck().map_err(|_|Error::before(Cause::ScopeChanged))?;
        } else if command==1199 {
            self.recruit_action.as_ref().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?
                .live().map_err(|cause|Error::after(cause,Effect::Mutation))?;
            owner.current().map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
            owner.0.admission.result_clock_precheck(&self.codec,self.session_nonce,self.latest_role.as_ref())
                .map_err(|cause|Error::after(cause,Effect::Mutation))?;
            self.drain_recruit_input().map_err(|failure|Error::after(failure.cause,Effect::Mutation))?;
            if !self.buffer.is_empty() {return Err(Error::after(Cause::ScopeChanged,Effect::Mutation));}
        } else {self.recruit_action_live(owner,reply.is_closed(),true).map_err(|cause|Error::after(cause,Effect::Mutation))?;}
        let bundled=Codec::bundled().map_err(|_|Error::before(Cause::InvalidPacket))?;
        let key=command.to_string();
        if serde_json::to_value(self.codec.schema.send.get(&key)).ok()!=serde_json::to_value(bundled.schema.send.get(&key)).ok() {
            return Err(Error::before(Cause::InvalidPacket));
        }
        let body=self.codec.encode(command,&values).map_err(|_|Error::before(Cause::InvalidPacket))?;
        let floor=self.sequence;let began=Instant::now();
        self.recruit_action.as_mut().ok_or_else(||Error::before(Cause::ScopeChanged))?.query=
            Some(QueryOwner {command,body:body.clone().into(),responses:responses.to_vec(),multi,floor,began,
                replies:Vec::new(),send:None});
        let deadline=owner.0.admission.deadline().map_err(Error::before)?;
        let end=(began+Duration::from_secs(6)).min(deadline);
        let stop=self.stop.clone();let cancel=self.recruit_action.as_ref().unwrap().call.cancel.clone();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::after(Cause::Cancelled,Effect::Mutation)),
            _=stop.cancelled()=>return Err(Error::after(Cause::Disconnected,Effect::Mutation)),
            _=reply.closed()=>return Err(Error::after(Cause::Cancelled,Effect::Mutation)),
            sent=tokio::time::timeout_at(end,self.send(command,&body))=>match sent {
                Ok(Ok(()))=>{},Ok(Err(failure))=>return Err(Error::after(failure.cause,Effect::Mutation)),
                Err(_)=>return Err(Error::after(if Instant::now()>=deadline {Cause::ScopeChanged}else{Cause::Timeout},Effect::Mutation)),
            },
        }
        let mut quiet=None;
        loop {
            let deadline=owner.0.admission.deadline().map_err(|cause|Error::after(cause,Effect::Mutation))?;
            let end=end.min(deadline);
            if Instant::now()>=end {return Err(Error::after(if Instant::now()>=deadline {Cause::ScopeChanged}else{Cause::Timeout},Effect::Mutation));}
            let state=self.recruit_action.as_ref().unwrap();state.live().map_err(|cause|Error::after(cause,Effect::Mutation))?;
            let query=state.query.as_ref().unwrap();
            let ready=if multi {!query.replies.is_empty()} else {responses.iter().all(|command|query.replies.iter().any(|packet|packet.command==*command))};
            if ready {
                let last=state.frames.last().map_or(Instant::now(),|frame|frame.at);
                let due=*quiet.get_or_insert(last+QUIET);
                if Instant::now()>=due {
                    self.recruit_action_live(owner,reply.is_closed(),true).map_err(|cause|Error::after(cause,Effect::Mutation))?;
                    let query=self.recruit_action.as_mut().unwrap().query.take().unwrap();
                    return Ok((query.replies,floor));
                }
            }
            let input=self.stonedun_reads.input_counter();
            let due=quiet.unwrap_or(end).min(end);
            tokio::select! {biased;
                _=cancel.cancelled()=>return Err(Error::after(Cause::Cancelled,Effect::Mutation)),
                _=stop.cancelled()=>return Err(Error::after(Cause::Disconnected,Effect::Mutation)),
                _=reply.closed()=>return Err(Error::after(Cause::Cancelled,Effect::Mutation)),
                _=tokio::time::sleep_until(due)=>{},
                packet=self.read_actor_observed_packet(&input)=>{
                    let packet=packet.map_err(|failure|Error::after(failure.cause,Effect::Mutation))?;
                    self.remember(packet).map_err(|failure|Error::after(failure.cause,Effect::Mutation))?;
                    self.recruit_action.as_ref().unwrap().live().map_err(|cause|Error::after(cause,Effect::Mutation))?;
                    quiet=None;
                },
            }
        }
    }

    async fn recruit_action_after(&mut self,owner:&ActionOwner,reply:&mut oneshot::Sender<Result<SingleReport,Error>>)
        ->Result<AfterRead,Error> {
        let postread_floor=self.sequence;
        self.recruit_action_query(owner,1199,json!({}),&[1199],false,reply).await?;
        let initial=self.recruit_action_query(owner,10300,json!({}),&[10301,10302],false,reply).await?.0;
        let role=initial.iter().find(|packet|packet.command==10301).cloned().ok_or_else(||Error::after(Cause::InvalidPacket,Effect::Mutation))?;
        let wallet=initial.into_iter().find(|packet|packet.command==10302).ok_or_else(||Error::after(Cause::InvalidPacket,Effect::Mutation))?;
        let pools=self.recruit_action_query(owner,23200,json!({}),&[23200],false,reply).await?.0.remove(0);
        //Reuse the actual existing ordinary collector and parser, not dispatch authority.
        self.recruit_action_live(owner,reply.is_closed(),true).map_err(|cause|Error::after(cause,Effect::Mutation))?;
        let floor=self.sequence;let body=self.codec.encode(10500,&json!({})).map_err(|_|Error::before(Cause::InvalidPacket))?;
        self.recruit_action.as_mut().unwrap().query=Some(QueryOwner {command:10500,body:body.into(),responses:vec![10500,10504],
            multi:true,floor,began:Instant::now(),replies:Vec::new(),send:None});
        let end=(Instant::now()+Duration::from_secs(6)).min(owner.0.admission.deadline().map_err(Error::before)?);
        let cancel=self.recruit_action.as_ref().unwrap().call.cancel.clone();let stop=self.stop.clone();
        let packets=tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::after(Cause::Cancelled,Effect::Mutation)),
            _=stop.cancelled()=>return Err(Error::after(Cause::Disconnected,Effect::Mutation)),
            _=reply.closed()=>return Err(Error::after(Cause::Cancelled,Effect::Mutation)),
            result=tokio::time::timeout_at(end,self.collect_bag(10500))=>match result {
                Ok(Ok(packets))=>packets,Ok(Err(failure))=>return Err(Error::after(failure.cause,Effect::Mutation)),
                Err(_)=>return Err(Error::after(Cause::ScopeChanged,Effect::Mutation)),
            },
        };
        self.recruit_action.as_mut().unwrap().query=None;
        self.recruit_action_live(owner,reply.is_closed(),true).map_err(|cause|Error::after(cause,Effect::Mutation))?;
        let mut collection=crate::dispatch_execute::bag::PageCollection::new();
        for packet in &packets {collection.push(&self.codec,packet).map_err(|_|Error::after(Cause::InvalidPacket,Effect::Mutation))?;}
        let bag=collection.finish().map_err(|_|Error::after(Cause::InvalidPacket,Effect::Mutation))?;
        let base=self.recruit_action_query(owner,11025,json!({}),&[11025],true,reply).await?.0;
        let mut ids=BTreeSet::new();
        for packet in &base {
            for row in packet.data.as_ref().and_then(|value|value["partners"].as_array()).ok_or_else(||Error::after(Cause::InvalidPacket,Effect::Mutation))? {
                let id=row["partner_id"].as_u64().and_then(|id|u32::try_from(id).ok()).filter(|id|*id>0)
                    .ok_or_else(||Error::after(Cause::InvalidPacket,Effect::Mutation))?;
                if !ids.insert(id) || ids.len()>MAX_ROWS {return Err(Error::after(Cause::InvalidPacket,Effect::Mutation));}
            }
        }
        let ids=ids.into_iter().collect::<Vec<_>>();let mut detail=Vec::new();let mut requests=Vec::new();
        for chunk in ids.chunks(151) {
            let values=json!({"partner_ids":chunk.iter().map(|id|json!({"partner_id":id})).collect::<Vec<_>>()});
            let (packets,floor)=self.recruit_action_query(owner,11026,values,&[11026],false,reply).await?;
            let body=self.recruit_action.as_ref().unwrap().sends.last().filter(|send|send.command==11026 && send.floor==floor)
                .ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?.body.clone();
            requests.push(SolicitedDetail {request_floor:floor,through_sequence:self.sequence,body});detail.extend(packets);
        }
        let daily=if owner.0.admission.daily() {Some(self.recruit_action_query(owner,10400,json!({}),&[10400],false,reply).await?.0.remove(0))}else{None};
        let clock=self.recruit_action_query(owner,1199,json!({}),&[1199],false,reply).await?.0.remove(0);
        let pool_updates=self.recruit_action.as_ref().ok_or_else(||Error::after(Cause::ScopeChanged,Effect::Mutation))?
            .frames.iter().map(|row| &row.packet)
            .filter(|packet|packet.sequence>pools.sequence && matches!(packet.command,23202|23204))
            .cloned().collect();
        Ok(AfterRead {role,bag,wallet,pools,pool_updates,base,detail,requests,daily,clock,postread_floor})
    }
}
impl Actor {
    pub(in crate::transport) fn recruit_bossrealm_socket_guard(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::bossrealm::BossrealmSocketGuard>,Failure> {
        if command!=23201{return Ok(None);}let Some(state)=self.recruit_action.as_ref()else{return Ok(None);};let owner=state.owner.clone();
        let identity=crate::spending::identity(owner.account(),owner.channel(),owner.rid(),owner.server()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let journal=crate::economic::Journal::for_role(owner.journal_path(),&identity,owner.rid(),owner.server()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let permit=state.permit.clone().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let outbound=state.draw.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.clone();
        #[cfg(all(test,windows))]crate::transport::bossrealm_native::reverse_test_point("recruit-lease-before-lock",owner.journal_path());
        #[cfg(all(test,windows))]crate::transport::endless2_native::reverse_test_point("recruit-lease-before-lock",owner.journal_path());
        let guard=journal.bossrealm_foreign_socket_guard(||owner.current(),|db|permit.lock().map_err(|_|crate::economic::Error::Proof)?.socket_current_in(db,&owner,self.sequence,outbound.serial,body,&outbound.wire)).map_err(|e|{
            eprintln!("招募发送前账本检查：{e:?}");
            owner.refused_before_socket();Failure::from(Cause::ScopeChanged)
        })?;
        self.recruit_action_final_wire_check().map_err(|e|{
            owner.refused_before_socket();Failure::from(e)
        })?;Ok(Some(guard))
    }
}
