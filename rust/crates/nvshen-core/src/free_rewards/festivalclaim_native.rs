//! Actual native producers for the previously unported activity pages.
use super::*;
use crate::transport::Packet;
use crate::{festivalclaim::{self as domain,Route,Phase,Proposal,ClaimTarget},
    login::service::festivalclaim_scope::StageScope,receipts::festivalclaim::{CompositeReceiptFacts,CompositeOutcome}};
// Borrow only the original error; do not inspect successful native objects.
pub(super) fn observed<T,E:std::fmt::Debug>(point:&'static str,result:Result<T,E>)->Result<T,E>{
    #[cfg(all(test,windows))]
    if let Err(error)=&result{eprintln!("[festivalclaim-producer-refusal] point={point} error={error:?}");}
    #[cfg(not(all(test,windows)))]let _=point;
    result
}

pub(crate) struct CompositeFreeRun{pub(crate) summary:ResultSummary,pub(crate) native:Result<CompositeReceiptFacts,String>,pub(crate) prefix:Result<crate::receipts::festivalclaim::CompositePrefix,String>,pub(crate) manual_level:Option<u32>}
impl Engine<'_>{
    pub(super) async fn composite_baseline(&self,role:&Role)->Result<Option<domain::Inventory>,String>{
        match self.composite.as_ref(){Some(track)=>{let inventory=observed("baseline-inventory",self.composite_inventory(track.scope(),role).await)?;observed("baseline-select-inventory",track.select_inventory(inventory.clone()))?;Ok(Some(inventory))},None=>Ok(None)}
    }
    pub(super) async fn composite_credit(&self,before:&Option<domain::Inventory>,role:&Role,ack:&Packet,awards:&std::collections::BTreeMap<u32,u64>)->Result<Option<Value>,String>{
        let(Some(before),Some(track))=(before,self.composite.as_ref())else{return Ok(None);};
        // The mutation and matching page have already returned. Sample actual server time for resource reads; do not rebuild the old target or resend it.
        #[cfg(all(test,windows))]crate::receipts::festivalclaim::test_hooks::credit_boundary(track.scope(),before,ack);
        self.composite_page(track.scope(),1199,&json!({})).await?.ok_or("Original post-claim clock reply missing")?;
        let after=observed("credit-after-inventory",self.composite_inventory(track.scope(),role).await)?;
        let history=observed("credit-native-history",track.scope().native_history(before.cursor(),after.cursor()))?;
        let windows=observed("credit-completed-windows",track.scope().completed_read_windows(before.cursor(),after.cursor()))?;
        #[cfg(all(test,windows))]crate::receipts::festivalclaim::test_hooks::credit_delivery(track.scope(),before,&after,ack,&history,&windows);
        observed("credit-resource-proof",before.confirmed_windows(&self.codec,&after,ack,&history,awards,&windows)).map(Some)
    }
    async fn composite_page(&self,scope:&StageScope,command:u16,values:&Value)->Result<Option<Packet>,String>{
        observed("page-current-before",scope.current(self.session))?;let packets=observed("page-original-read",self.session.composite_read(scope.clone(),command,values,self.cancel).await).map_err(|e|e.to_string())?;
        let track=self.composite.as_ref().ok_or("原活动producer没有canonical track")?;
        for packet in &packets{observed("page-track-packet",track.observe(&self.codec,packet))?;}
        observed("page-current-after",scope.current(self.session))?;let selected=packets.into_iter().filter(|p|p.command==command).collect::<Vec<_>>();
        if selected.len()>1||selected.is_empty()&&command!=16603{return Err("活动原生只读窗口缺少唯一完整回包".into());}Ok(selected.into_iter().next())
    }
    pub(super) async fn composite_catalog(&self,scope:&StageScope)->Result<(),String>{
        let Some(expected)=&scope.stage().event else{return Ok(());};
        // A complete inventory and SQL confirmation can outlive the sample.
        // Refresh on this same trace before catalog revalidation; the Actor
        // retains original lineage, role, day and absolute-expiry checks.
        self.composite_page(scope,1199,&json!({})).await?.ok_or("Original catalog recheck clock missing")?;
        let packet=self.composite_page(scope,16601,&json!({})).await?.ok_or("活动目录缺失")?;
        let catalog=domain::Catalog::parse(packet.data.as_ref().ok_or("活动目录缺失")?)?;
        scope.recheck_catalog(&catalog)?;
        let fresh=catalog.events.get(&expected.bid).ok_or("原活动已经消失")?;
        if !fresh.same_identity(expected)||fresh.remain>expected.remain||expected.remain>0&&fresh.remain==0{return Err("原活动页面、批次或倒计时已变化".into());}Ok(())
    }
    pub(super) async fn composite_inventory(&self,scope:&StageScope,role:&Role)->Result<domain::Inventory,String>{
        // Dedicated pages can consume the retained sample before their first
        // five resource reads. Observe the actual current clock on this same
        // StageScope; all original lineage/day/expiry checks remain active.
        self.composite_page(scope,1199,&json!({})).await?.ok_or("原活动资源采集前服务时间缺失")?;
        let mut windows=Vec::new();for command in [10500,10501,10502,10503,10300]{
            observed("inventory-allow-read",scope.allow_read(command,&json!({})))?;
            let window=observed("inventory-original-collection",self.session.composite_collection(scope.clone(),command,&json!({}),self.cancel).await).map_err(|e|e.to_string())?;
            let track=self.composite.as_ref().ok_or("原活动track缺失")?;observed("inventory-track-window",track.observe_collection(&self.codec,&window))?;windows.push(window);
        }
        observed("inventory-capture-resource-proof",domain::Inventory::capture_completed(&self.codec,role,scope,windows))
    }
    pub(crate) async fn composite_existing(&self,scope:&StageScope,role:&Role,channel:crate::login::Channel)->CompositeFreeRun{
        let dry=scope.admission().options().dry;let mut configured=false;let mut deferred=false;
        let result=async{
            scope.current(self.session)?;
            self.composite_catalog(scope).await?;
            let summary=match scope.stage().route{
                Route::Festival=>{let maximum=scope.admission().options().festival_maximum()?;configured=maximum==0;
                    let options=festival::Options::from_saved(&json!({"max_claim":maximum,"dry_run":dry}))?;self.festival(options,role).await},
                Route::Theme{..}=>self.theme_rewards(dry,role,channel).await,
                Route::Idle=>{let(headroom,defer)=(scope.admission().options().idle_headroom()?,true);
                    let(summary,facts)=self.idle_observed(dry,defer,headroom,role).await;deferred=facts.outcome()==super::phase_facts::PhaseOutcome::Deferred;summary},
                _=>return Err("复合入口需要原活动专用生产者".into()),
            };
            if self.composite.as_ref().ok_or("原复合producer track缺失")?.work_succeeded()?{self.composite_catalog(scope).await?;}
            Ok::<_,String>(summary)
        }.await;
        let track=self.composite.as_ref().ok_or("原复合producer track缺失".to_owned());
        let mut summary=match result{Ok(summary)=>summary,Err(reason)=>{if let Some(track)=&self.composite{track.fail_closed();}ResultSummary::failure("festivalclaim",reason)}};
        let prefix=match self.composite.as_ref(){Some(track)=>track.confirmed_prefix(),None=>Err("原复合producer track缺失".into())};
        let native=track.and_then(|track|track.close(dry,configured,deferred));
        if let Ok(facts)=&native{summary.done=facts.confirmed_count();summary.remaining_rewards=facts.remaining()as usize;}
        else{summary.kind=Kind::Pending;summary.remaining_rewards=summary.remaining_rewards.max(1);}
        if let Ok(prefix)=&prefix{if let Ok(count)=prefix.count(scope){summary.done=count;}}
        CompositeFreeRun{summary,native,prefix,manual_level:None}
    }
    fn composite_proposals(&self,scope:&StageScope,before:&Value,now:u32,choices:Option<&Value>)->Result<(Vec<Proposal>,Vec<String>),String>{
        let rules=domain::Rules::bundled()?;let stage=scope.stage();
        match stage.route{
            Route::Generic{..}=>Ok((domain::generic_proposals(stage.event.as_ref().ok_or("活动身份缺失")?,before)?,vec![])),
            Route::ManualTier{..}=>Ok((stage.manual_proposals(before)?,vec![])),
            Route::Starup if stage.child["standalone_starup"]==true=>crate::activity_entries::star_plans(before,&stage.child,choices,now),
            Route::Starup|Route::FixedStarup=>{let(plans,note)=domain::star_proposals(stage.route,before,now)?;Ok((plans,note.into_iter().collect()))},
            Route::Monday=>Ok((domain::monday_proposals(before)?,vec![])),
            Route::Myth|Route::Honor|Route::Victory=>Ok((domain::stage_proposals(stage.route,before)?,vec![])),
            Route::Diy=>{let(plan,note)=domain::diy_proposal(before)?;Ok((plan.into_iter().collect(),note.into_iter().collect()))},
            Route::SelfSelect=>rules.self_select_proposals(before,&rules.self_choices(&stage.child)?),
            _=>Err("该活动必须复用真实专有producer".into()),
        }
    }
    pub(crate) async fn composite_native(&self,scope:&StageScope,role:&Role)->CompositeFreeRun{
        let mut summary=ResultSummary::new("festivalclaim");let dry=scope.admission().options().dry;
        let track=match self.composite.as_ref(){Some(track)=>track.clone(),None=>return CompositeFreeRun{summary:summary.failed("活动原生producer没有track".into()),native:Err("活动原生producer没有track".into()),prefix:Err("活动原生producer没有track".into()),manual_level:None}};
        let mut configured=false;let deferred=false;let mut manual_notes=std::collections::BTreeSet::<String>::new();let mut original_stars=None::<std::collections::BTreeSet<u32>>;let mut original_page=None::<Value>;let mut stage_count=0usize;let mut maximum=None::<usize>;
        let mut manual_level=None;
        let work=async{
            if !dry{self.receipt_journal().ensure_clear_with_approval(self.identity,"festivalclaim",self.full_approval)?;}
            if scope.stage().phase==Phase::GenericClaims&&scope.generic_aims()?.is_empty(){configured=true;return Ok::<(),String>(());}
            self.composite_catalog(scope).await?;
            if let Route::NativeReadonly{command,..}=scope.stage().route{
                let(_,values)=scope.stage().reads().into_iter().find(|(cmd,_)|*cmd==command).ok_or("原只读活动路由缺失")?;
                let packet=self.composite_page(scope,command,&values).await?.ok_or("原只读活动页面缺失")?;
                let now=u32::try_from(self.clock().await?).map_err(|_|"原服务时间超范围")?;scope.stage().verify_readonly(packet.data.as_ref().ok_or("原活动数据缺失")?,now)?;
                configured=true;summary.detail="伙伴选择或兑换状态已确认，保留手动".into();return Ok::<(),String>(());
            }
            if scope.stage().route==Route::Monday{
                let icons=self.composite_page(scope,10924,&json!({})).await?.ok_or("原个人活动入口缺失")?;
                let value=icons.data.as_ref().ok_or("原个人活动入口数据缺失")?;
                let rows=domain::unique_native_rows(value,"act_list","id")?;
                if rows.get(&621).is_none_or(|row|row["status"]==0){configured=true;summary.detail="週一補給个人入口未开放".into();return Ok(());}
            }
            let(query,values)=scope.stage().reads().last().cloned().ok_or("活动页面路由缺失")?;
            let started=self.clock().await?;let wire_scope=self.mutation_scope(role,started)?;
            loop{
                self.check()?;self.composite_catalog(scope).await?;
                let first=self.composite_page(scope,query,&values).await?;
                let packet=if query==16603&&first.is_none(){self.composite_page(scope,query,&values).await?}else{first};
                let Some(packet)=packet else{
                    if scope.stage().phase==Phase::GenericScan{scope.record_generic(&[])?;}
                    return Err("原活动详情两次只读均未确认，未当作无可领奖励".into());
                };
                let before=packet.data.as_ref().ok_or("活动原生页面数据缺失")?;
                let now=u32::try_from(self.clock().await?).map_err(|_|"原服务时间超范围")?;
                let choice_packet=if scope.stage().route==Route::Starup&&scope.stage().child["standalone_starup"]==true&&before["choose_partner_bid"]==0&&before["end_time"].as_u64().is_some_and(|end|end>u64::from(now)){Some(self.composite_page(scope,29201,&json!({})).await?.ok_or("原可选伙伴列表缺失")?)}else{None};
                let(mut plans,notes)=self.composite_proposals(scope,before,now,choice_packet.as_ref().and_then(|p|p.data.as_ref()))?;
                if scope.stage().child["standalone_starup"]==true&&choice_packet.as_ref().and_then(|p|p.data.as_ref()).and_then(|v|v["partner_list"].as_array()).is_some_and(Vec::is_empty){configured=true;summary.detail="没有可选伙伴，未选择或锁定".into();}
                if let Some(original)=&original_page{
                    let same_structure=match scope.stage().route{
                        Route::Starup|Route::FixedStarup=>original["end_time"]==before["end_time"]&&original.get("choose_partner_bid")==before.get("choose_partner_bid")&&original.get("islock")==before.get("islock")&&original.get("partner_bid")==before.get("partner_bid"),
                        Route::SelfSelect=>original["end_time"]==before["end_time"]&&original["gift_list"].as_array().map(Vec::len)==before["gift_list"].as_array().map(Vec::len),_=>true,
                    };if !same_structure{return Err("原活动处理期间期次、已选伙伴或原礼包目录变化".into());}
                }else{original_page=Some(before.clone());}
                if matches!(scope.stage().route,Route::Starup|Route::FixedStarup)&&scope.stage().child["standalone_starup"]!=true{
                    let ids=original_stars.get_or_insert_with(||plans.iter().filter_map(|plan|plan.values["partner_star"].as_u64().and_then(|id|u32::try_from(id).ok())).collect());
                    plans.retain(|plan|plan.values["partner_star"].as_u64().and_then(|id|u32::try_from(id).ok()).is_some_and(|id|ids.contains(&id)));
                }
                let cap=if let Some(cap)=maximum{cap}else{
                    let cap=match scope.stage().route{
                        Route::Monday=>before["reward_list"].as_array().map_or(0,Vec::len),
                        Route::Myth=>before["gift_list"].as_array().ok_or("原首充礼包目录缺失")?.iter().try_fold(0usize,|count,gift|count.checked_add(gift["reward_list"].as_array().ok_or("原首充奖励目录缺失")?.len()).ok_or("原奖励数溢出"))?,
                        Route::Honor|Route::Victory=>before["reward_list"].as_array().map_or(0,Vec::len),
                        Route::SelfSelect=>before["gift_list"].as_array().ok_or("原自选目录缺失")?.iter().try_fold(0usize,|count,gift|{let limit=gift["limit_buy"].as_u64().ok_or("原自选上限缺失")?;let count= count.checked_add(usize::try_from(limit).map_err(|_|"原自选上限无效")?).ok_or("原自选上限溢出")?;count.checked_add(256).ok_or("原自选配置上限溢出")})?,
                        Route::Starup if scope.stage().child["standalone_starup"]==true=>before["award_list"].as_array().ok_or("原升星奖励列表缺失")?.len().checked_add(2).ok_or("原升星动作上限溢出")?,Route::Diy=>1,_=>plans.len(),
                    };maximum=Some(cap);cap
                };
                if scope.stage().phase==Phase::GenericScan{scope.record_generic(&plans)?;configured=true;summary.evidence.push(json!({"scanned":plans}));break;}
                if scope.stage().phase==Phase::GenericClaims{let aims=scope.generic_aims()?;plans.retain(|plan|plan.values["aim"].as_u64().and_then(|aim|u32::try_from(aim).ok()).is_some_and(|aim|aims.contains(&aim)));}
                if !notes.is_empty(){summary.evidence.push(json!({"manualPending":notes}));manual_notes.extend(notes.iter().cloned());}
                self.daily_remaining("festivalclaim",plans.iter().filter(|plan|!plan.setup).count())?;
                if dry{
                    if let Some(tier)=scope.stage().route.manual_tier().filter(|_|!plans.is_empty()){
                        manual_level=tier.level(before)?;
                    }
                    summary.evidence.push(json!({"route":scope.stage().route,"plans":plans,"manualPending":notes}));break;
                }
                let Some(proposal)=plans.into_iter().next()else{break;};
                if stage_count>=cap{return Err("原活动本轮复查上限已到，仍有待领奖励，未继续发送".into());}
                let selected_at=std::time::Instant::now();
                let inventory=self.composite_inventory(scope,role).await?;
                observed("baseline-select-inventory",track.select_inventory(inventory.clone()))?;
                self.composite_catalog(scope).await?;
                let fresh=self.composite_page(scope,query,&values).await?.ok_or("活动原选中页面消失")?;
                let fresh_data=fresh.data.as_ref().ok_or("原活动页面数据缺失")?;proposal.same_before(fresh_data,u32::try_from(selected_at.elapsed().as_secs()).unwrap_or(u32::MAX))?;
                let refreshed_at=u32::try_from(self.clock().await?).map_err(|_|"原服务时间超范围")?;
                let proposal=self.composite_proposals(scope,fresh_data,refreshed_at,choice_packet.as_ref().and_then(|p|p.data.as_ref()))?.0.into_iter().find(|candidate|candidate.command==proposal.command&&candidate.values==proposal.values).ok_or("原活动选中计划已变化，未改领其它档位")?;
                let before=fresh_data;
                let boundary=self.composite_page(scope,1199,&json!({})).await?.ok_or("原活动选中时间缺失")?;
                let target=if scope.stage().child["standalone_starup"]==true{ClaimTarget::capture_starup(scope.stage(),&proposal,&fresh,&boundary,choice_packet.as_ref())?}else{ClaimTarget::capture(scope.stage(),&proposal,&fresh,&boundary)?};
                track.select_target(target.clone())?;
                let action=FreeAction::FestivalClaim(target.canonical()?);
                let proof=json!({"choices":choice_packet.as_ref().map(|p|json!({"sequence":p.sequence,"body":p.body.as_ref(),"data":p.data})),"stage":scope.stage(),"nativeBefore":before,"querySequence":fresh.sequence,"boundary":boundary.data,"inventory":inventory});
                let at=self.clock_for(NativeClockUse::MutationPreparation).await?;
                let mut permit=self.receipt_journal().reserve(self.identity,action,&target.cycle()?,at,&proof)?;
                permit.prepare_send(at)?;
                let preflight=async{
                    self.composite_catalog(scope).await?;
                    let checked=self.composite_page(scope,query,&values).await?.ok_or("原活动准备页面消失")?;
                    proposal.same_before(checked.data.as_ref().ok_or("原活动准备数据缺失")?,u32::try_from(selected_at.elapsed().as_secs()).unwrap_or(u32::MAX))?;
                    if choice_packet.is_some(){self.composite_page(scope,29201,&json!({})).await?.ok_or("最后发送前可选伙伴消失")?;}
                    let mut constraints=crate::run_scope::Constraints::role_day();
                    constraints.pin_catalog(self.session.activity_epoch())?;
                    if let Some(end)=proposal.absolute_end{constraints.bound_absolute_expiry(end)?;}
                    self.mutation_guard(&wire_scope,&constraints).await
                }.await;
                let guard=match preflight{Ok(guard)=>guard,Err(cause)=>{let saved=permit.cancel_prepared_unsent();return Err(match saved{Ok(())=>cause,Err(save)=>format!("{cause}；原未发送凭据未结清：{save}")});}};
                let acknowledged=permit.send_prepared_guarded(self.session,&guard,self.cancel).await.map_err(|error|error.detail)?;
                let accepted=proposal.verify_ack(&self.codec,&acknowledged)?;
                // Explicit rejection is durable only after original source,
                // role, clock and the unchanged complete page are rechecked.
                let after=self.composite_page(scope,query,&values).await?.ok_or("活动领取后原页面缺失")?;
                self.composite_catalog(scope).await?;
                let actual=after.data.as_ref().ok_or("活动领取后数据缺失")?;
                if !accepted{
                    let unchanged=proposal.route.manual_tier()
                        .map_or_else(||actual==before,|tier|tier.same_page(actual,before).is_ok());
                    if !unchanged{return Err("活动拒绝应答与完整状态冲突，保持待核实".into());}
                    permit.reject(&json!({"ack":acknowledged.data,"after":actual}))?;return Err("活动领取被明确拒绝".into());}
                let after_at=u32::try_from(self.clock().await?).map_err(|_|"原服务时间超范围")?;
                let awards=proposal.settled_awards(actual,after_at.saturating_sub(target.selected_at()))?;
                // Continue the original lineage after the actual ACK/page, before the independent five resource reads.
                #[cfg(all(test,windows))]crate::receipts::festivalclaim::test_hooks::credit_boundary(scope,&inventory,&acknowledged);
                self.composite_page(scope,1199,&json!({})).await?.ok_or("Original post-claim clock reply missing")?;
                let fresh_inventory=self.composite_inventory(scope,role).await?;
                let history=scope.native_history(inventory.cursor(),fresh_inventory.cursor())?;
                let windows=scope.completed_read_windows(inventory.cursor(),fresh_inventory.cursor())?;
                #[cfg(all(test,windows))]crate::receipts::festivalclaim::test_hooks::credit_delivery(scope,&inventory,&fresh_inventory,&acknowledged,&history,&windows);
                let delivery=inventory.confirmed_windows(&self.codec,&fresh_inventory,&acknowledged,&history,&awards,&windows)?;
                permit.confirm(&json!({"before":proof,"ack":acknowledged.data,"after":actual,"delivery":delivery}))?;
                stage_count+=1;
                if scope.stage().child["standalone_starup"]==true{original_page=Some(actual.clone());}
                if !proposal.setup{summary.done+=1;}
                summary.evidence.push(json!({"command":proposal.command,"confirmed":true,"setup":proposal.setup,"after":actual,"delivery":delivery}));
                if scope.stage().route.manual_tier().is_some(){break;}
            }
            if !dry{self.daily_remaining("festivalclaim",0)?;if !manual_notes.is_empty(){return Err(manual_notes.into_iter().collect::<Vec<_>>().join("；"));}}
            Ok(())
        }.await;
        self.daily_end("festivalclaim",work.is_ok());
        let prefix=track.confirmed_prefix();let native=track.close(dry,configured,deferred);
        if let Ok(facts)=&native{summary.done=facts.confirmed_count();summary.remaining_rewards=facts.remaining()as usize;
            summary.kind=match facts.outcome(){CompositeOutcome::Preview=>Kind::Skipped,CompositeOutcome::ConfiguredNoAction=>Kind::Skipped,CompositeOutcome::Deferred=>Kind::Deferred,CompositeOutcome::Complete if summary.done>0=>Kind::Completed,CompositeOutcome::Complete=>Kind::Ready,_=>Kind::Failed};}
        if let Err(cause)=work{summary=summary.failed(cause);}if let Err(cause)=&native{summary.kind=Kind::Pending;summary.detail=format!("活动总领奖原收据保持待核实：{cause}");summary.remaining_rewards=summary.remaining_rewards.max(1);}
        if summary.detail.is_empty(){summary.detail=format!("活动页面已检查，原同库收据独立确认{}项",summary.done);}
        if let Ok(prefix)=&prefix{if let Ok(count)=prefix.count(scope){summary.done=count;}}
        CompositeFreeRun{summary,native,prefix,manual_level}
    }
}
