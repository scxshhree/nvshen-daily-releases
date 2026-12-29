//! Original full Guildbox task: war reward, dungeon options, voyage reward.
//! Each phase retains its own typed sender/receipt; no new generic mutation route.
use super::*;
use crate::{economic_callers::ExecutionAdmission,free_rewards::{Kind,Observation,ObservationState,ResultSummary},
    run_scope::{Constraints,NativeClockUse,RunScope}};
use serde_json::json;
pub(super) struct GuildboxTaskRun {pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService {
    #[inline(never)]
    pub(super) fn guildbox_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=GuildboxTaskRun>+Send+'a>> {Box::pin(self.run_guildbox_context(context,operation,execution))}
    async fn run_guildbox_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->GuildboxTaskRun {
        let mut result=ResultSummary {task:"guildbox",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};let mut pending=false;let mut dry=false;
        let mut war=0usize;let mut buff=0u32;let mut bought=0u32;let mut voyage=0usize;
        let work=async {
            self.active(operation)?;super::super::legacy_process::ensure_absent()?;
            let session=context.session.as_ref().ok_or("公會寶箱原始连接缺失")?;
            let role=context.selected.as_ref().ok_or("公會寶箱原始角色缺失")?;
            let guard=context.account_guard.as_ref().ok_or("公會寶箱需要原始已保存账号")?;
            execution.guildbox_public_preflight(guard,&context.account,context.channel.id(),role)?;
            let options=execution.guildbox_options()?;dry=options.dry;
            let identity=crate::spending::identity(&context.account,context.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            let receipts=crate::receipts::Journal::new(&execution.reward_admission().journal_path);
            if options.writes() {
                let original=execution.guildbox_original()?;let folder=original.source().ok_or("Original guildbox source missing")?;
                let paid=crate::economic::Journal::for_role(&folder.join("diamond_spending.sqlite3"),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if paid.guildbox_pending().map_err(|e|e.to_string())? {pending=true;return Err("公會寶箱原生尝试待核实，未查询或继续任何阶段".into());}
                if receipts.guildbox_whole_pending(&identity,role.rid,&role.server_id)? {pending=true;return Err("旧公会战宝箱结果待核实，未继续混合任务".into());}
                if let Err(reason)=receipts.dispatch_public_preflight(&identity,role.rid,&role.server_id,false) {pending=true;return Err(reason);}
                let root=crate::settings::guildbox::PaidRoot::capture(folder)?;root.current()?;
                let old=crate::settings::guildboss::PaidReceipt::capture(folder,role.rid,&role.server_id)?;old.current()?;
                if old.pending() {pending=true;return Err("原公会副本消费记录待核实，未查询或继续".into());}
                original.current()?;
            }
            session.request(crate::codec::Codec::bundled().map_err(|e|e.to_string())?,crate::transport::RequestSpec {
                command:10300,expected:10301,effect:crate::transport::Effect::ReadOnly,timeout:std::time::Duration::from_secs(6),
            },&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
            let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
            let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
            let scope=RunScope::from_native(session,role,now,&clock)?;
            let admission=self.bind_guildbox(context,operation,execution,&scope,&clock,&Constraints::role_day())?;
            if options.writes() {
                let identity=admission.identity()?;
                let paid=crate::economic::Journal::for_role(&admission.journal_path(),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
                if paid.guildbox_pending().map_err(|e|e.to_string())? {pending=true;return Err("公會寶箱原生消费尝试待核实，未继续任何阶段".into());}
            }
            if options.writes() {
                if receipts.guildbox_whole_pending(&identity,role.rid,&role.server_id)? {pending=true;return Err("旧公会战宝箱结果待核实，未继续混合任务".into());}
                if let Err(reason)=receipts.dispatch_public_preflight(&identity,role.rid,&role.server_id,false) {pending=true;return Err(reason);}
            }
            let report=session.run_guildbox(admission.clone(),&operation.cancel).await.map_err(|e|e.to_string())?;
            war=report.war as usize;buff=report.buff;bought=report.bought;voyage=report.voyage as usize;result.done=report.used as usize;pending=report.pending;
            result.evidence.push(json!({"kind":"guildbox-original-composition","war":war,"buff":buff,"bought":bought,"voyage":voyage,
                "goldSpent":report.gold,"redGoldSpent":report.red_gold,"nativeFacts":report.facts,"lastState":report.last,"pending":report.pending,
                "source":admission.evidence().ok(),"sameContext":true,"sameNativeJournal":true,"separateTypedActions":true,"actualIncomeProven":false,"grantsReplay":false}));
            if let Some(reason)=report.stopped {return Err(reason);}
            if pending {return Err("公會寶箱原生尝试待核实，未继续或重发".into());}
            admission.current()?;self.active(operation)?;
            Ok::<(),String>(())
        }.await;
        let incomplete=work.is_err()||pending;result.remaining_rewards=usize::from(incomplete);
        result.kind=if pending {Kind::Pending}else if work.is_err() {Kind::Failed}else if dry {Kind::Queried}else if result.done==0 {Kind::Ready}else{Kind::Completed};
        result.detail=if let Err(reason)=work {format!("公會寶箱确认宝箱{war}个、增益{buff}次、购买{bought}次、派遣{voyage}单；{reason}")}
            else {format!("公會寶箱确认宝箱{war}个、增益{buff}次、购买{bought}次、派遣{voyage}单")};
        result.observations.push(Observation {label:"公會寶箱".into(),state:if pending {ObservationState::Pending}else if incomplete {ObservationState::Failed}else{ObservationState::Info},detail:result.detail.clone()});
        GuildboxTaskRun {summary:result,halt:incomplete,incomplete}
    }
}
