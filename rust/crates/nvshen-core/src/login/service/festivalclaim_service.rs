//! Complete original saved-account composite; no Summary can complete a stage.
use super::*;
use crate::{economic_callers::ExecutionAdmission,festivalclaim::Route,
    free_rewards::{Engine,Kind,ResultSummary},run_scope::{NativeClockUse,RunScope,Constraints},
    transport::{Effect,Packet,RequestSpec},receipts::Journal};
use serde_json::{json,Value};
use std::time::Duration;
pub(super) struct FestivalclaimRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}
impl LoginService{
    #[inline(never)]
    pub(super) fn festivalclaim_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission)
        ->std::pin::Pin<Box<dyn std::future::Future<Output=FestivalclaimRun>+Send+'a>>{
        Box::pin(self.run_festivalclaim_context(context,operation,execution))
    }
    async fn festivalclaim_catalog_read(&self,context:&Context,operation:&Operation,admission:&super::festivalclaim_scope::FestivalclaimAdmission,command:u16)->Result<Packet,String>{
        self.active(operation)?;admission.current()?;if !matches!(command,16601|16602){return Err("原活动目录只读命令不符".into());}
        let session=context.session.as_ref().ok_or("原活动连接缺失")?;let codec=crate::codec::Codec::bundled().map_err(|_|"原生协议缺失")?;
        let packet=session.request(codec,RequestSpec{command,expected:command,effect:Effect::ReadOnly,timeout:Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|error|error.to_string())?;
        self.active(operation)?;admission.current()?;
        crate::economic_resources::complete_native_packet(codec,&packet).map_err(|error|error.to_string())?;Ok(packet)
    }
    async fn run_festivalclaim_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission)->FestivalclaimRun{
        self.run_festivalclaim_selected(context,operation,execution,None).await
    }
    #[inline(never)]pub(super) fn festivalclaim_group_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,group:super::cycle_groups_binding::Binding)->std::pin::Pin<Box<dyn std::future::Future<Output=FestivalclaimRun>+Send+'a>>{Box::pin(self.run_festivalclaim_selected(context,operation,execution,Some(group)))}
    async fn run_festivalclaim_selected(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,group:Option<super::cycle_groups_binding::Binding>)->FestivalclaimRun{
        self.run_festivalclaim_factories(context,operation,execution,group,None,None).await
    }
    #[inline(never)]pub(super) fn festivalclaim_entry_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,entry:super::activity_entries_binding::Binding)->std::pin::Pin<Box<dyn std::future::Future<Output=FestivalclaimRun>+Send+'a>>{Box::pin(self.run_festivalclaim_factories(context,operation,execution,None,Some(entry),None))}
    pub(super) async fn run_festivalclaim_factories(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,group:Option<super::cycle_groups_binding::Binding>,entry:Option<super::activity_entries_binding::Binding>,mut preview:Option<&mut super::activity_claim_preview::PreviewRows>)->FestivalclaimRun{
        let mut summary=ResultSummary{task:"festivalclaim",kind:Kind::Ready,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};
        let mut typed_confirmed=0usize;let mut possibly_pending=false;
        let work=async{
            let admission=self.bind_festivalclaim_factories(context,operation,execution,group,entry)?;
            let session=context.session.as_ref().ok_or("活动总领奖原连接缺失")?;let role=context.selected.as_ref().ok_or("原活动角色缺失")?;
            let identity=admission.identity()?;
            let journal=Journal::new(&execution.reward_admission().journal_path).with_role_aliases(admission.aliases().clone())?.with_helper_source(execution.reward_admission().legacy_source.as_deref())?;
            // Keep all prior StageScope objects alive while later stages check
            // their original ordinal. A new phase obtains a fresh catalog only
            // after the previous top-level producer actually returned.
            let mut held_stages=Vec::new();
            for phase in 0..3u8{
                let enabled=match phase{0=>admission.options().festival,1=>admission.options().holiday,_=>admission.options().hook};
                if !enabled{admission.skip_phase(phase)?;continue;}
                self.active(operation)?;admission.current()?;
                let selected_clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|error|error.to_string())?;
                let catalog=if phase<2&&!admission.options().independent.as_ref().is_some_and(|entry|entry.key=="starup"){Some(self.festivalclaim_catalog_read(context,operation,&admission,16601).await?)}else{None};
                let needs_overview=if phase==1&&!admission.options().independent.as_ref().is_some_and(|entry|entry.key=="starup"||entry.manual_tier.is_some()){let parsed=crate::festivalclaim::Catalog::parse(catalog.as_ref().and_then(|packet|packet.data.as_ref()).ok_or("原活动目录数据缺失")?)?;
                    let child=admission.options().holiday_options(&parsed)?;parsed.order.iter().any(|bid|*bid!=93018)&&child["pyramid_only"]!=true}else{false};
                let overview=if needs_overview{Some(self.festivalclaim_catalog_read(context,operation,&admission,16602).await?)}else{None};
                let stages=admission.select_stages(phase,catalog,overview,&selected_clock,session)?;
                let mut dynamic_errors=Vec::<String>::new();
                let from=held_stages.len();held_stages.extend(stages);
                for stage in &held_stages[from..]{
                    self.active(operation)?;stage.current(session)?;
                    if !admission.options().dry{
                        let source=admission.source().ok_or("原活动来源缺失")?.to_path_buf();let identities=admission.aliases().identities()?.iter().cloned().collect::<Vec<_>>();let key=stage.legacy_task();
                        let workspace=admission.workspace_source();
                        let guards=tokio::task::spawn_blocking(move||{identities.into_iter().map(|identity|{
                            let guard=crate::legacy_admission::FestivalGuard::acquire(&source,&identity,key,workspace.as_ref())?;
                            Ok((identity,std::sync::Arc::new(guard)))
                        }).collect::<Result<Vec<_>,String>>()}).await.map_err(|_|"原活动旧围栏核验未结束")??;
                        stage.hold_legacy(guards)?;
                    }
                    // Legacy/source preparation can consume a reused sample.
                    // Refresh before this same stage activates its clock; the
                    // original catalog expiry and stage identity stay fixed.
                    let codec=crate::codec::Codec::bundled().map_err(|error|error.to_string())?;
                    let refreshed=session.request(codec,RequestSpec{command:1199,expected:1199,effect:Effect::ReadOnly,timeout:Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|error|error.to_string())?;
                    crate::economic_resources::complete_native_packet(codec,&refreshed).map_err(|error|error.to_string())?;
                    self.active(operation)?;stage.current(session)?;
                    let sampled=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|error|error.to_string())?;
                    stage.activate_clock(&sampled,session)?;
                    session.begin_composite_trace(stage.clone(),&operation.cancel).await?;
                    let at=sampled.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|error|error.to_string())?;
                    if stage.stage().route==Route::Pyramid{
                        let options=stage.stage().pyramid_options()?;
                        if options.no_query(){stage.report_pyramid_no_query()?;session.finish_composite_trace(stage.clone()).await?;summary.evidence.push(json!({"stage":stage.stage(),"configuredNoAction":true,"gameplayQueries":0}));continue;}
                        let scope=RunScope::from_native(session,role,at,&sampled)?;let constraints=Constraints::role_day();constraints.hold_festivalclaim(stage.clone())?;
                        let owner=self.bind_pyramid_composite(context,operation,execution,&scope,&sampled,&constraints,stage.clone())?;
                        let mut report=session.run_pyramid(owner.clone(),&operation.cancel).await.map_err(|error|error.to_string())?;
                        if let Some(preview)=preview.as_deref_mut(){
                            let available=usize::from(report.before.as_ref().is_some_and(|row|row["cnt"]==0&&row["end_time"].as_u64().is_some_and(|end|end>0)));
                            preview.record(stage,available)?;
                        }
                        let conclusion=report.conclusion.take();
                        summary.evidence.push(json!({"stage":stage.stage(),"pyramid":report.facts,"pending":report.pending,"stopped":report.stopped}));
                        possibly_pending|=report.pending;
                        let conclusion=conclusion.ok_or("首次免费祈願没有原生封闭结论，保留原待核实记录")?;
                        conclusion.require(&owner)?;let prefix=conclusion.confirmed_count();typed_confirmed=typed_confirmed.checked_add(prefix).ok_or("原活动确认计数溢出")?;
                        if report.pending||report.stopped.is_some(){return Err("首次免费祈願未完成，停止活动总领奖后阶段".into());}
                        let recorded=stage.report_pyramid(&owner,&conclusion)?;if recorded!=prefix{return Err("祈願同一结论计数变化".into());}session.finish_composite_trace(stage.clone()).await?;continue;
                    }
                    if stage.stage().route==Route::BattlePass{
                        let scope=RunScope::from_native(session,role,at,&sampled)?;
                        let origin=execution.festivalclaim_pass_origin(stage.clone(),&context.account,context.channel.id(),role,session,&scope,&sampled)?;
                        let run=session.run_composite_battlepass(origin,&operation.cancel).await?;
                        run.facts.require(stage)?;let prefix=run.facts.confirmed_count();typed_confirmed=typed_confirmed.checked_add(prefix).ok_or("原活动确认计数溢出")?;
                        if let Some(preview)=preview.as_deref_mut(){preview.record(stage,run.facts.remaining())?;}
                        summary.remaining_rewards+=run.facts.remaining();summary.evidence.push(json!({"stage":stage.stage(),"summary":run.summary}));
                        if !run.facts.may_continue(){possibly_pending=true;return Err("招募战令原生操作未结清，停止活动总领奖后阶段".into());}
                        let recorded=stage.report_battlepass(&run.facts)?;if recorded!=prefix{return Err("战令同一终态计数变化".into());}session.finish_composite_trace(stage.clone()).await?;continue;
                    }
                    // A prior original Pyramid/Pass stage may have created its
                    // own economic DB. Bind this free producer's physical pair
                    // at its real stage boundary, before its first reservation.
                    let journal=journal.with_guildsecret_cross(execution.reward_admission().legacy_source.as_deref())?;
                    if stage.stage().route==Route::Idle&&!admission.options().dry{
                        let source=admission.source().ok_or("原挂机来源缺失")?.to_path_buf();let selected=role.clone();let guarded_journal=journal.clone();let selected_identity=identity.clone();
                        let guard=tokio::task::spawn_blocking(move||crate::legacy_idle::Guard::acquire(&source,selected.rid,&selected.server_id,guarded_journal,&selected_identity)).await.map_err(|_|"原挂机锁核验未结束")??;
                        stage.hold_idle(guard)?;
                    }
                    let engine=Engine::new(session,&journal,&identity,&operation.cancel)?.with_composite(stage.clone(),&sampled)?;
                    let run=if matches!(stage.stage().route,Route::Festival|Route::Theme{..}|Route::Idle){engine.composite_existing(stage,role,context.channel).await}else{engine.composite_native(stage,role).await};
                    if stage.stage().phase!=crate::festivalclaim::Phase::GenericScan{
                        if let Some(preview)=preview.as_deref_mut(){preview.record_native(stage,run.summary.remaining_rewards,run.manual_level)?;}
                    }
                    if let Ok(prefix)=&run.prefix{typed_confirmed=typed_confirmed.checked_add(prefix.count(stage)?).ok_or("原活动确认计数溢出")?;}
                    let detail=run.summary.detail.clone();summary.remaining_rewards+=run.summary.remaining_rewards;summary.evidence.push(json!({"stage":stage.stage(),"summary":run.summary}));
                    let facts=match run.native{Ok(facts)=>facts,Err(reason)=>{possibly_pending=true;return Err(reason);}};
                    if !facts.may_continue(){if facts.may_finish_dynamic(){dynamic_errors.push(detail);}else{return Err(detail);}}
                    summary.evidence.push(json!({"stageKey":stage.stage().key(),"nativeRecordedAt":facts.recorded_at()}));stage.report_terminal(&facts)?;session.finish_composite_trace(stage.clone()).await?;
                }
                if !dynamic_errors.is_empty(){return Err(dynamic_errors.join("；"));}
            }
            admission.current()?;Ok::<_,String>(admission.options().dry)
        }.await;
        summary.done=typed_confirmed;
        match work{Ok(dry)=>{summary.kind=if dry{Kind::Skipped}else if typed_confirmed>0{Kind::Completed}else{Kind::Ready};summary.detail=format!("活動總領獎：原同库收据独立确认{typed_confirmed}项");FestivalclaimRun{summary,halt:false,incomplete:false}},Err(reason)=>{
            summary.kind=if possibly_pending{Kind::Pending}else{Kind::Failed};summary.detail=format!("活動總領獎未完成：{reason}；已确认{typed_confirmed}项保留");summary.remaining_rewards=summary.remaining_rewards.max(1);FestivalclaimRun{summary,halt:true,incomplete:true}
        }}
    }
}
