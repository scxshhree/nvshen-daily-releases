//! One configured invocation on the original queued Actor, not repeated Session singles.
use super::*;
use crate::recruit_domain::{PreSendUnavailable,RecruitIdle};
use super::super::attempt193::Attempt193;
#[path="recruit_lifetime230.rs"]
mod lifetime230;

pub(super) struct Unavailable193 {decision:PreSendUnavailable,before:RecruitBefore}
impl Unavailable193 {
    pub(super) fn new(decision:PreSendUnavailable,before:RecruitBefore)->Self {Self {decision,before}}
}

pub(super) struct DrawContext180<'a> {
    pub(super) admission:ReadAdmission,
    pub(super) journal:Journal,
    pub(super) custody:JournalCustody,
    pub(super) legacy:Option<Arc<RecruitGuard>>,
    pub(super) policy:Option<PolicyOrigin>,
    pub(super) run:uuid::Uuid,
    pub(super) planner:&'a mut RecruitPlanner,
    pub(super) before:Option<RecruitBefore>,
}

// These native witnesses have no deserializer or public constructor. Display
// evidence below is deliberately not accepted in their place by any consumer.
pub(crate) struct CompletedDraw180 {
    known:NativeSettlement,
    publication:NativePublication,
}
impl CompletedDraw180 {
    pub(super) fn from_original(known:NativeSettlement,publication:NativePublication)->Self {
        Self {known,publication}
    }
    pub(super) fn evidence(&self)->Value {self.known.evidence()}
    fn require_original(&self,admission:&ReadAdmission,run:uuid::Uuid)->Result<(),String> {
        let owner=&self.known.owner;
        if !owner.same(&self.publication.owner) || !owner.0.admission.same(admission)
            || owner.run_id()!=run || owner.0.wire.load(Ordering::SeqCst)!=2 {
            return Err("Foreign configured native completion".into());
        }
        self.known.check()?;
        self.publication.check()
    }
    fn cleanup_evidence(&self)->Result<Option<Value>,String> {
        self.known.owner.0.slot_use.as_ref().map(|slot|slot.completed_evidence180()).transpose()
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum InvocationEnd180 {ConfiguredLimit,NoWork,Preview,Blocked,Pending,Cancelled,Deadline,Failed}

pub(crate) struct InvocationReport180 {
    admission:ReadAdmission,
    run:uuid::Uuid,
    configured:Value,
    schedule:Vec<u16>,
    cursor:u8,
    skipped:u8,
    end:InvocationEnd180,
    detail:String,
    pending:bool,
    unknown_write:bool,
    observation_uncertain193:bool,
    cleanup_sink_poisoned230:bool, read_interrupted:bool,
    cleanup_mutated:bool,
    attempts:Vec<Value>,
    pending_route:Option<Value>,
    native:Vec<CompletedDraw180>,
    cleanups:Vec<Arc<super::super::cleanup::CleanupPublication>>,
    original_daily:Option<DailyRecruitObservation>,
    acquired_at190:Option<i64>,
    progress:Value,
}
impl InvocationReport180 {
    fn new(admission:ReadAdmission,run:uuid::Uuid)->Self {
        Self {configured:admission.options().normalized_values(),admission,run,schedule:Vec::new(),
            cursor:0,skipped:0,end:InvocationEnd180::Failed,detail:String::new(),pending:false,
            unknown_write:false,observation_uncertain193:false,cleanup_sink_poisoned230:false,read_interrupted:false,cleanup_mutated:false,attempts:Vec::new(),pending_route:None,native:Vec::new(),cleanups:Vec::new(),
            original_daily:None,acquired_at190:None,progress:Value::Null}
    }
    pub(crate) fn end(&self)->InvocationEnd180 {self.end}
    pub(crate) fn confirmed_count(&self)->usize {self.native.len()}
    pub(crate) fn planned_count(&self)->usize {self.schedule.len()}
    pub(crate) fn must_stop(&self)->bool {
        if self.end==InvocationEnd180::Preview && !self.pending && !self.unknown_write {return false;}
        self.pending || self.unknown_write || self.skipped!=0 || self.cursor as usize!=self.schedule.len()
            || matches!(self.end,InvocationEnd180::Blocked|InvocationEnd180::Pending|InvocationEnd180::Cancelled
                |InvocationEnd180::Deadline|InvocationEnd180::Failed)
    }
    pub(crate) fn detail(&self)->&str {&self.detail}
    pub(crate) fn pending(&self)->bool {self.pending}
    pub(crate) fn mutated(&self)->bool {self.cleanup_mutated || !self.native.is_empty() || self.unknown_write}
    pub(crate) fn spent(&self)->u64 {self.native.iter().map(|row|u64::from(row.known.diamond_debit)).sum()}
    pub(crate) fn completed(&self)->bool {
        !self.must_stop() && matches!(self.end,InvocationEnd180::ConfiguredLimit|InvocationEnd180::NoWork)
    }
    pub(crate) fn daily_quest_complete(&self)->bool {
        self.admission.daily() && (self.original_daily.as_ref().is_some_and(DailyRecruitObservation::completed180)
            || self.native.last().is_some_and(|native|native.known.has_daily_progress()
                && native.known.facts["dailyProgress"]["after"]==3))
    }
    pub(crate) fn recorded_at190(&self)->Result<i64,String> {
        if let Some(native)=self.native.last() {
            native.known.facts.get("serverAfter").and_then(Value::as_i64).ok_or_else(||"Native final DAILY clock missing".into())
        } else {self.acquired_at190.ok_or_else(||"Original DAILY acquisition clock missing".into())}
    }
    pub(crate) fn original_result_owner(&self,admission:&ReadAdmission)->Result<(),String> {
        if !self.admission.same(admission) {return Err("Foreign configured recruit report".into());}
        self.admission.check_result_custody()?;
        for native in &self.native {native.require_original(admission,self.run)?;}
        for native in &self.cleanups {native.require_invocation180(admission,self.run)?;}
        Ok(())
    }
    pub(crate) fn evidence(&self)->Value {
        let mut routes=self.native.iter().map(|native| {
            let owner=&native.known.owner;
            json!({"attempt":owner.attempt_id().simple().to_string(),"run":owner.run_id().simple().to_string(),
                "pool":owner.proposal().pool(),"consumption":owner.proposal().consumption(),
                "cost":native.known.diamond_debit,"grossGoldIncome":native.known.gold_income,
                "grossReward":native.known.facts.get("gross"),
                "dailyProgress":native.known.facts.get("dailyProgress"),
                "cleanup":native.cleanup_evidence().unwrap_or_else(|error|Some(json!({"unavailable":error}))),
                "state":"complete","grantsReplay":false})
        }).collect::<Vec<_>>();
        if let Some(pending)=&self.pending_route {routes.push(pending.clone());}
        let cleanups=self.cleanups.iter().map(|native|native.evidence().unwrap_or_else(|error|json!({"unavailable":error})))
            .collect::<Vec<_>>();
        json!({"task":"recruit","kind":"original-configured-native-invocation",
            "run":self.run.simple().to_string(),"configured":self.configured,
            "plannedSchedule":self.schedule,"plannedDraws":self.schedule.len(),
            "configuredCursor":self.cursor,"settledDraws":self.native.len(),"skippedUnavailable":self.skipped,
            "perPoolRoute":routes,"realCost":self.spent(),
            "drawGrossGoldIncome":self.native.iter().map(|row|u64::from(row.known.gold_income)).sum::<u64>(),
            "grossReward":{"draws":self.native.iter().map(|row|row.known.facts.get("gross")).collect::<Vec<_>>(),
                "cleanups":self.cleanups.iter().map(|native|native.evidence().unwrap_or_else(|error|json!({"unavailable":error}))).collect::<Vec<_>>()},
            "cleanupRemoved":cleanups.len(),"cleanupNativeResults":cleanups,"cleanupMutated":self.cleanup_mutated,
            "dailyBefore":self.original_daily.as_ref().map(DailyRecruitObservation::evidence180),
            "dailyAfter":self.native.last().and_then(|native|native.known.facts.get("dailyProgress")),
            "dailyQuestComplete":self.daily_quest_complete(),
            "nativeAttemptStates":self.attempts,"end":format!("{:?}",self.end),"detail":self.detail,
            "UnknownWrite":self.unknown_write,"pending":self.pending,"must_stop":self.must_stop(),
            "attemptObservationUncertain":self.observation_uncertain193,
            "cleanupSinkPoisoned":self.cleanup_sink_poisoned230,"readInterrupted":self.read_interrupted,
            "confirmedPrefix":self.native.len(),"planner":self.progress,"dailyMode":self.admission.daily(),
            "grantsReplay":false,"grantsSpending":false,"executionAuthority":false})
    }
    fn fail(&mut self,error:&Error,deadline:bool) {
        self.end=if error.cause==Cause::Cancelled {InvocationEnd180::Cancelled}
            else if deadline {InvocationEnd180::Deadline}else{InvocationEnd180::Failed};
        self.detail=error.to_string();
    }
    fn retain_pending_route(&mut self,action:&ActionState) {
        let owner=&action.owner;
        self.pending_route=Some(json!({"attempt":owner.attempt_id().simple().to_string(),
            "run":owner.run_id().simple().to_string(),"pool":owner.proposal().pool(),
            "consumption":owner.proposal().consumption(),"wireMayHaveEntered":owner.0.wire.load(Ordering::SeqCst)!=0,
            "ackObserved":action.ack.is_some(),"independentlySettled":false,"grantsReplay":false}));
    }
    fn observe_attempts193(&mut self,attempts:Vec<Attempt193>) {
        let has_attempts=!attempts.is_empty();
        let mut pending=self.observation_uncertain193;
        let mut unknown=self.observation_uncertain193&&self.unknown_write;
        for attempt in attempts {
            let original=attempt.require_invocation(&self.admission,self.run);
            let completed=match attempt.native() {
                super::super::attempt193::NativeOwner193::Draw(owner)=>self.native.iter().any(|native|
                    native.known.owner.same(owner)&&native.publication.owner.same(owner)),
                super::super::attempt193::NativeOwner193::Cleanup(owner)=>self.cleanups.iter().any(|native|native.same_owner193(owner)),
            };
            if original.is_ok()&&completed {continue;}
            let observation=original.and_then(|()|attempt.reconcile());
            match observation {
                Ok(observed)=>{
                    pending|=observed.pending();
                    unknown|=observed.pending()&&observed.wire_possible();
                    self.attempts.push(attempt.evidence(Ok(&observed)));
                },
                Err(error)=>{
                    pending=true;self.observation_uncertain193=true;
                    unknown|=attempt.wire_possible();
                    self.attempts.push(attempt.evidence(Err(&error)));
                },
            }
        }
        if has_attempts {self.pending=pending;self.unknown_write=unknown;}
        if self.pending && matches!(self.end,InvocationEnd180::ConfiguredLimit|InvocationEnd180::NoWork|InvocationEnd180::Preview) {
            self.end=InvocationEnd180::Pending;
            self.detail="Original native attempt remains pending or its durable observation is unavailable; no replay".into();
        }
    }
}

pub(in crate::transport) struct ConfiguredMessage180 {
    admission:ReadAdmission,
    cancel:CancellationToken,
    reply:oneshot::Sender<Result<InvocationReport180,Error>>,
    call:CallLife,
}
impl ConfiguredMessage180 {
    pub(in crate::transport) fn disconnected(self) {
        let _=self.reply.send(Err(Error::before(Cause::Disconnected)));
    }
}
impl Session {
    pub(crate) async fn run_recruit_configured180(&self,admission:ReadAdmission,cancel:&CancellationToken)
        ->Result<InvocationReport180,Error> {
        admission.check_session(self).map_err(|_|Error::before(Cause::ScopeChanged))?;
        let reply_live=Arc::new(AtomicBool::new(true));
        let _life=ReplyLife(reply_live.clone());
        let call=CallLife {cancel:cancel.clone(),reply_live,cleanup_mutated:Arc::new(AtomicBool::new(false)),
            cleanup_results180:Some(Arc::new(Mutex::new(Vec::new()))),cleanup_uncertain180:Some(Arc::new(AtomicBool::new(false))),
            attempts193:Some(Arc::new(Mutex::new(Vec::new())))};
        let (reply,receive)=oneshot::channel();
        tokio::select! {biased;
            _=cancel.cancelled()=>return Err(Error::before(Cause::Cancelled)),
            _=self.stop.cancelled()=>return Err(Error::before(Cause::Disconnected)),
            sent=self.messages.send(Message::RecruitConfigured180(Box::new(ConfiguredMessage180 {
                admission,cancel:cancel.clone(),reply,call})))=>sent.map_err(|_|Error::before(Cause::Disconnected))?,
        }
        receive.await.unwrap_or_else(|_|Err(Error::after(Cause::Disconnected,Effect::Mutation)))
    }
}
impl Actor {
    pub(in crate::transport) async fn recruit_configured_message180(&mut self,message:ConfiguredMessage180)->bool {
        let ConfiguredMessage180 {admission,cancel,mut reply,call}=message;
        let sinks230=lifetime230::SinkGuard230::original(&call);
        let mut report=InvocationReport180::new(admission.clone(),uuid::Uuid::new_v4());
        let (mut attempt_reply,attempt_receive)=oneshot::channel();
        // Existing draw/cleanup helpers watch this same retained internal reply;
        // the outer original caller lifetime cancels the entire one Actor future.
        let result=tokio::select! {biased;
            _=reply.closed()=>Err(Error::before(Cause::Cancelled)),
            result=crate::economic::recruit::with_roster_reads(self.recruit_configured_owned180(&admission,&cancel,&call,&mut attempt_reply,&mut report))=>result,
        };
        drop(attempt_receive);
        report.cleanup_mutated=call.cleanup_mutated.load(Ordering::SeqCst);
        if call.cleanup_uncertain180.as_ref().is_some_and(|uncertain|uncertain.load(Ordering::SeqCst)) {
            report.pending=true;report.unknown_write=true;
        }
        #[cfg(all(test,windows))]
        test_before_sink_drain230(&call);
        let (cleanups230,cleanup_poisoned230)=sinks230.take_results();
        report.cleanups=cleanups230;
        report.cleanup_sink_poisoned230=cleanup_poisoned230;
        if let Err(error)=result {
            let error=call.after_cleanup_error(error);
            let deadline=admission.deadline().is_ok_and(|deadline|Instant::now()>=deadline);
            let prior_detail=std::mem::take(&mut report.detail);
            report.fail(&error,deadline);
            report.read_interrupted=error.outcome==crate::transport::Outcome::UnconfirmedRead && !deadline && self.recruit_action.is_none() && self.recruit_cleanup.is_none();
            if !report.schedule.is_empty() && self.recruit_action.is_none() && !report.pending {
                if let Some(collection)=self.recruit_reads.collection.as_ref().filter(|c|c.admission.same(&admission)) {
                    let detail=collection.protection_error.as_deref().unwrap_or_else(|| {
                        if !prior_detail.is_empty() {prior_detail.as_str()}
                        else if deadline {"招募准备超过执行期限"}
                        else if self.recruit_cleanup.is_some() {"伙伴清理阶段中断"}
                        else {"招募准备未完成"}
                    });
                    let owned=collection.frames.iter().filter(|r|r.packet.command==11025)
                        .filter_map(|r|r.packet.data.as_ref()?.get("partners")?.as_array()).flatten()
                        .filter_map(|p|p["partner_id"].as_u64()).collect::<std::collections::BTreeSet<_>>();
                    let capacity=collection.frames.iter().find(|r|r.packet.command==11025)
                        .and_then(|r|r.packet.data.as_ref()?.get("num")?.as_u64()).unwrap_or(0);
                    report.detail=if capacity==0 {
                        let request=collection.sends.last().map(|s|s.read.command().to_string()).unwrap_or_else(||"未知".into());
                        format!("{detail}；未读到伙伴槽位，最后请求 {request}；{error}")
                    } else {
                        let full=if owned.len() as u64>=capacity {"（槽位已满）"} else {""};
                        format!("{detail}；伙伴 {}/{capacity}{full}；{error}",owned.len())
                    };
                }
            }
            if report.schedule.is_empty() && self.recruit_action.is_none()
                && self.recruit_cleanup.is_none() && !report.mutated() && !report.pending
            {
                if let Some(collection)=self.recruit_reads.collection.as_ref().filter(|c| c.admission.same(&admission)) {
                    let stage=collection.sends.last().map(|send|send.read.command());
                    if stage==Some(10300) {
                        eprintln!("招募资源诊断：请求={:?}，最近应答={:?}", collection.sends.iter().map(|s|s.read.command()).collect::<Vec<_>>(), collection.frames.iter().rev().take(8).map(|f|f.packet.command).collect::<Vec<_>>());
                    }
                    let stage_name=match stage {
                        Some(1199)=>"服务器时间",Some(10300)=>"角色资源",Some(10905)=>"世界等级",
                        Some(13000)=>"关卡进度",Some(23200)=>"招募面板",Some(10400)=>"日常进度",
                        Some(10500)=>"背包",Some(11025)=>"伙伴名单",Some(11026)=>"伙伴详情",
                        Some(11213|24920|25605|27726)=>"伙伴布阵",Some(26425)=>"共鸣",Some(10353)=>"伙伴绑定",
                        _=>"招募准备",
                    };
                    report.detail=match &collection.protection_error {
                        Some(reason)=>format!("伙伴保护校验未通过，未发起招募：{reason}"),
                        None=>format!("读取{stage_name}未完成，未发起招募：{error}"),
                    };
                    report.acquired_at190=collection.frames.iter().rev().find(|row|row.packet.command==1199)
                        .and_then(|row|row.packet.data.as_ref()).and_then(|v|v["time"].as_i64())
                        .filter(|&at|crate::spending::server_day(at).ok()==admission.day().ok());
                }
            }
            if let Some(action)=&self.recruit_action {
                report.retain_pending_route(action);
                let entered=action.owner.0.wire.load(Ordering::SeqCst)!=0;
                report.pending=true;report.unknown_write|=entered;
                report.attempts.push(json!({"attempt":action.owner.attempt_id().simple().to_string(),
                    "run":action.owner.run_id().simple().to_string(),"state":if entered {"unknown"}else{"reserved"},
                    "beforeWire":!entered,"grantsReplay":false}));
            }
            if let Some(cleanup)=&self.recruit_cleanup {
                let (pending,unknown)=cleanup.unresolved180(&report.cleanups);
                report.pending|=pending;report.unknown_write|=unknown;
            }
        }
        // Drain the invocation-local owners even on cancellation/error; otherwise
        // their retained CallLife can keep the same sink alive as an Arc cycle.
        if call.attempts193.is_some() {
            let (attempts,poisoned230)=sinks230.take_attempts();
            if poisoned230 {report.pending=true;report.observation_uncertain193=true;}
            #[cfg(all(test,windows))]
            test_before_observe193();
            report.observe_attempts193(attempts);
        }
        if cleanup_poisoned230 {
            report.fail(&Error::after(Cause::ScopeChanged,Effect::Mutation),false);
            report.detail="Original cleanup result sink poisoned; native facts retained, no success or replay".into();
        }
        let fatal=report.unknown_write
            || report.observation_uncertain193
            || matches!(report.end,InvocationEnd180::Cancelled|InvocationEnd180::Deadline|InvocationEnd180::Failed);
        if fatal && self.diagnostic.get().is_none() {
            let _:Result<(),Error>=self.terminal_result(ClosePhase::Request,
                RequestSpec {command:23201,expected:23201,effect:Effect::Mutation,timeout:Duration::from_secs(6)},
                Err(TerminalFailure::after(Cause::ScopeChanged.into(),Effect::Mutation)));
        }
        self.recruit_action=None;
        self.recruit_cleanup=None;
        let _=reply.send(Ok(report));
        fatal
    }

    #[inline(never)]
    fn recruit_configured_owned180<'a>(&'a mut self,admission:&'a ReadAdmission,cancel:&'a CancellationToken,
        call:&'a CallLife,reply:&'a mut oneshot::Sender<Result<SingleReport,Error>>,report:&'a mut InvocationReport180)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=Result<(),Error>>+Send+'a>> {
        Box::pin(self.recruit_configured_owned_inner180(admission,cancel,call,reply,report))
    }

    async fn recruit_configured_owned_inner180(&mut self,admission:&ReadAdmission,cancel:&CancellationToken,
        call:&CallLife,reply:&mut oneshot::Sender<Result<SingleReport,Error>>,report:&mut InvocationReport180)
        ->Result<(),Error> {
        if self.bossrealm.is_some()||self.recruit_action.is_some() || self.recruit_cleanup.is_some() {return Err(Error::before(Cause::ScopeChanged));}
        call.check().map_err(Error::before)?;
        admission.recheck().map_err(|_|Error::before(Cause::ScopeChanged))?;
        let path=admission.journal_path().map_err(|_|Error::before(Cause::ScopeChanged))?;
        let legacy=admission.recruit_source_lock().map_err(|_|Error::before(Cause::ScopeChanged))?.map(Arc::new);
        let custody=JournalCustody::capture(&path).map_err(|_|Error::before(Cause::ScopeChanged))?;
        let journal=Journal::for_role(&path,admission.identity(),admission.role().rid,&admission.role().server_id)
            .map_err(|_|Error::before(Cause::ScopeChanged))?;
        if !journal.recruit_pending().map_err(|_|Error::before(Cause::ScopeChanged))?.is_empty() {
            report.end=InvocationEnd180::Pending;report.pending=true;
            report.detail="Original recruit attempt is unresolved; no replay".into();
            return Ok(());
        }
        let (mut read_reply,_read_receive)=oneshot::channel();
        if admission.daily() {
            if let Some((daily,at))=self.recruit_completed_daily(admission,cancel,&mut read_reply,call.clone()).await? {
                report.original_daily=Some(daily);
                report.acquired_at190=Some(at);
                report.end=InvocationEnd180::NoWork;
                report.detail="今日招募已达标（3/3），未再抽取".into();
                return Ok(());
            }
        }
        let free_day=(admission.daily() && admission.options().normalized_values()["allow_gold"]==false)
            .then(||admission.day()).transpose().map_err(Error::before)?;
        let conflict=admission.daily().then(||journal.recruit_history_preflight(free_day).err()).flatten();
        let before=self.recruit_before(admission.clone(),cancel,&mut read_reply,call.clone()).await?;
        report.acquired_at190=before.0.frames.iter().rev().find(|row|row.packet.command==1199)
            .and_then(|row|row.packet.data.as_ref()).and_then(|value|value.get("time")).and_then(Value::as_i64);
        let policy=admission.original_policy().map_err(|_|Error::before(Cause::ScopeChanged))?;
        report.original_daily=before.daily().cloned();
        let budget=if admission.daily() {
            let daily=before.daily().ok_or_else(||Error::before(Cause::InvalidPacket))?;
            if !daily.completed180() && admission.daily_owner190().is_some() &&
                journal.daily_high_observed(admission.day().map_err(Error::before)?).map_err(|_|Error::before(Cause::ScopeChanged))? {
                RecruitBudget::daily_after_high(admission.options(),daily)
            } else {RecruitBudget::daily(admission.options(),daily)}
        }else{RecruitBudget::manual(admission.options())};
        report.schedule=budget.schedule().to_vec();
        if let Some(reason)=conflict {
            report.end=InvocationEnd180::Blocked;
            report.detail=format!("招募前核对未结算记录失败：{reason:?}，未发送招募");
            return Ok(());
        }
        let mut planner=RecruitPlanner::new(RecruitRules::bundled().map_err(|_|Error::before(Cause::InvalidPacket))?,
            admission.options().clone(),budget).map_err(|_|Error::before(Cause::InvalidPacket))?;
        let mut first=Some(before);
        if report.schedule.is_empty() {
            report.end=InvocationEnd180::NoWork;
            report.detail="Original configured budget has no remaining draws".into();
            report.progress=planner.progress_evidence();
            return Ok(());
        }
        while usize::from(planner.position().configured_cursor())<report.schedule.len() {
            call.check().map_err(Error::before)?;
            admission.recheck().map_err(|_|Error::before(Cause::ScopeChanged))?;
            if Instant::now()>=admission.deadline().map_err(Error::before)? {
                return Err(Error::before(Cause::ScopeChanged));
            }
            let position=planner.position();
            let mut single=self.recruit_one_owned180(admission.clone(),cancel,reply,call.clone(),Some(DrawContext180 {
                admission:admission.clone(),journal:journal.clone(),custody:custody.clone(),legacy:legacy.clone(),
                policy:policy.clone(),run:report.run,planner:&mut planner,before:first.take(),
            })).await?;
            report.attempts.push(single.evidence());
            if let Some(native)=single.native180.take() {
                native.require_original(admission,report.run).map_err(|_|Error::after(Cause::ScopeChanged,Effect::Mutation))?;
                if !single.settled || single.pending || planner.position().configured_cursor()!=position.configured_cursor()+1
                    || planner.position().settled_draws()!=position.settled_draws()+1 {
                    return Err(Error::after(Cause::ScopeChanged,Effect::Mutation));
                }
                report.native.push(native);
                self.recruit_action=None;
                #[cfg(all(test,windows))]
                super::tests::configured180_tests::wait_original_deadline253(admission,report.native.len()).await;
            } else if let Some(unavailable)=single.unavailable180.take() {
                self.recruit_skip_checked180(admission,cancel,call,&mut planner,&unavailable)?;
                report.skipped=report.skipped.checked_add(1).ok_or_else(||Error::before(Cause::ScopeChanged))?;
            } else if single.pending {
                if let Some(action)=&self.recruit_action {report.retain_pending_route(action);}
                report.pending=true;
                report.unknown_write=!single.before_wire;
                report.end=InvocationEnd180::Pending;report.detail=single.detail;
                report.cursor=planner.position().configured_cursor();report.progress=planner.progress_evidence();
                return Ok(());
            } else if let Some(idle)=single.idle180.take() {
                report.end=if matches!(idle,RecruitIdle::DryRun {..}) {InvocationEnd180::Preview}else{InvocationEnd180::NoWork};
                report.detail=single.detail;report.cursor=planner.position().configured_cursor();
                report.progress=planner.progress_evidence();return Ok(());
            } else {
                report.end=InvocationEnd180::Blocked;report.detail=single.detail;
                report.cursor=planner.position().configured_cursor();report.progress=planner.progress_evidence();return Ok(());
            }
            report.cursor=planner.position().configured_cursor();
            report.progress=planner.progress_evidence();
        }
        report.end=if report.skipped==0 {InvocationEnd180::ConfiguredLimit}else{InvocationEnd180::Blocked};
        report.detail="Original configured schedule exhausted; confirmed native prefix retained".into();
        Ok(())
    }

    fn recruit_skip_checked180(&mut self,admission:&ReadAdmission,cancel:&CancellationToken,call:&CallLife,
        planner:&mut RecruitPlanner,unavailable:&Unavailable193)->Result<(),Error> {
        call.check().map_err(Error::before)?;
        self.recruit_boundary(admission,cancel,false,false,true).map_err(Error::before)?;
        let (control201,_)=admission.check_control_actor(&self.codec,self.session_nonce,self.latest_role.as_ref(),
            self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst)).map_err(Error::before)?;
        call.check().map_err(Error::before)?;
        admission.recheck().map_err(|_|Error::before(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]
        test_before_skip193(self);
        #[cfg(all(test,windows))]
        test_before_skip201(self,&unavailable.before);
        self.drain_recruit_input().map_err(|failure|Error::before(failure.cause))?;
        let before=&unavailable.before;
        if !before.0.admission.same(admission) || !self.buffer.is_empty() || self.sequence!=before.0.cursor
            || !Arc::ptr_eq(&self.recruit_reads.origin,&before.0.origin)
            || before.0.input!=before.0.origin.input.load(Ordering::SeqCst)
            || before.0.version!=before.0.origin.version.load(Ordering::SeqCst) {
            return Err(Error::before(Cause::ScopeChanged));
        }
        before.check_collection_age(Instant::now()).map_err(Error::before)?;
        call.check().map_err(Error::before)?;
        control201.server_time().map_err(Error::before)?;
        planner.skip_pre_send_unavailable(&unavailable.decision,before.pools().boundary()).map_err(|_|Error::before(Cause::ScopeChanged))?;
        call.check().map_err(Error::before)
    }
}

#[cfg(all(test,windows))]
pub(crate) fn test_after_commit193(path:&std::path::Path) {
    super::tests::configured180_tests::repairs193::after_commit193(path);
}
#[cfg(all(test,windows))]
fn test_before_skip193(actor:&mut Actor) {
    super::tests::configured180_tests::repairs193::before_skip193(actor);
}
#[cfg(all(test,windows))]
fn test_before_observe193() {
    super::tests::configured180_tests::repairs193::before_observe193();
}

#[cfg(all(test,windows))]
fn test_before_skip201(actor:&mut Actor,before:&RecruitBefore) {
    super::tests::configured180_tests::skip201::before_skip201(actor,before);
}
#[cfg(all(test,windows))]
fn test_before_sink_drain230(call:&CallLife) {
    super::tests::configured180_tests::lifetime230::before_sink_drain230(call);
}
#[cfg(all(test,windows))]
pub(crate) fn test_after_attempt_retained230(call:&CallLife) {
    super::tests::configured180_tests::lifetime230::after_attempt_retained230(call);
}
