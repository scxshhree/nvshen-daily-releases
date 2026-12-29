//! Group entry points retain the original source and call the existing native producers.
use super::*;
use crate::{cycle_groups as domain,economic_callers::ExecutionAdmission,free_rewards::{Kind,ResultSummary},transport::{Effect,RequestSpec,Packet},run_scope::NativeClockUse};
use serde_json::{json,Value};use std::time::Duration;
pub(super) struct GroupRun{pub(super) summary:ResultSummary,pub(super) halt:bool,pub(super) incomplete:bool}

fn maze_floor_finished(
    base: &crate::labyrinth::Base,
    rooms: &crate::labyrinth::RoomList,
    team: &crate::labyrinth::Team,
    chests: &crate::labyrinth::Chests,
    options: &crate::labyrinth::Options,
) -> Result<bool, String> {
    let empty_new_cycle = team.heroes.is_empty() && rooms.values.is_empty()
        && chests.kills == 0 && chests.states.values().all(|status| *status == 0);
    if team.heroes.is_empty() && !rooms.values.is_empty() {
        return Err("隕落迷宮无队伍但仍有房间，未覆盖旧进度".into());
    }
    Ok(base.all && !base.next_floor()? && !empty_new_cycle
        && !rooms.values.iter().any(|room| matches!(room.status, 1 | 2) && !room.optional_shop())
        && (!options.claim || chests.next().is_none()))
}

impl LoginService{
 #[inline(never)]pub(super) fn cycle_groups_task_boxed<'a>(&'a self,context:&'a Context,operation:&'a Operation,execution:&'a ExecutionAdmission,key:&'static str)->std::pin::Pin<Box<dyn std::future::Future<Output=GroupRun>+Send+'a>>{Box::pin(self.cycle_groups_context(context,operation,execution,key))}
 async fn group_read(&self,context:&Context,operation:&Operation,origin:&crate::settings::cycle_groups::Original,command:u16,values:Value,day:&mut Option<i64>)->Result<Packet,String>{
  self.active(operation)?;origin.current()?;let session=context.session.as_ref().ok_or("原周期连接缺失")?;let role=context.selected.as_ref().ok_or("原周期角色缺失")?;
  let account=context.account_guard.as_ref().ok_or("原周期已保存账号缺失")?;account.require_original(&context.account,context.channel.id(),role).map_err(|e|e.to_string())?;
  let codec=crate::codec::Codec::bundled().map_err(|e|e.to_string())?;let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
  let actual=crate::spending::server_day(now).map_err(|e|e.to_string())?;if day.is_some_and(|old|old!=actual){return Err("周期查询已跨日".into());}*day=Some(actual);
  let observed=session.request(codec,RequestSpec{command:10300,expected:10301,effect:Effect::ReadOnly,timeout:Duration::from_secs(6)},&json!({}),&operation.cancel).await.map_err(|e|e.to_string())?;
  let actual=crate::economic_resources::complete_native_packet(codec,&observed).map_err(|e|e.to_string())?;if actual["rid"]!=role.rid||actual["srv_id"]!=role.server_id||actual["name"]!=role.name{return Err("周期查询角色已变化".into());}
  origin.current()?;self.active(operation)?;
  let packet=session.request(codec,RequestSpec{command,expected:command,effect:Effect::ReadOnly,timeout:Duration::from_secs(6)},&values,&operation.cancel).await.map_err(|e|e.to_string())?;
  crate::economic_resources::complete_native_packet(codec,&packet).map_err(|e|e.to_string())?;origin.current()?;self.active(operation)?;
  let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;if crate::spending::server_day(clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?!=day.ok_or_else(domain::bad)?{return Err("周期回包已跨日".into());}Ok(packet)
 }
 async fn group_maze_state(
     &self, context: &Context, operation: &Operation, execution: &ExecutionAdmission,
     original: &crate::settings::cycle_groups::Original, day: &mut Option<i64>,
 ) -> Result<(Value, bool, bool), String> {
     use crate::labyrinth::{Base, Chests, RoomList, Team};
     let options = execution.labyrinth_options()?;
     // Use the same role and server-day checks for every observation.
     macro_rules! read {
         ($command:expr) => {
             Box::pin(self.group_read(context, operation, original, $command, json!({}), day))
                 .await?.data.ok_or_else(domain::bad)?
         };
     }
     let base = Base::parse(read!(20600))?;
     let session = context.session.as_ref().ok_or_else(domain::bad)?;
     let clock = session.observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
         .await.map_err(|error| error.to_string())?;
     let now = clock.server_time_for(session, NativeClockUse::MutationPreparation).map_err(|error| error.to_string())?;
     let open = base.open(now);
     if !open || !base.all || options.max_rooms == 0 {
         return Ok((json!({"base":base.raw,"open":open}), false, open));
     }
     let team = Team::parse(read!(20604))?;
     let rooms = RoomList::parse(read!(20602), team.heroes.is_empty())?;
     let chests = Chests::parse(read!(20634))?;
     let last_base = Base::parse(read!(20600))?;
     let last_team = Team::parse(read!(20604))?;
     let clock = session.observe_clock_for(&operation.cancel, NativeClockUse::MutationPreparation)
         .await.map_err(|error| error.to_string())?;
     let now = clock.server_time_for(session, NativeClockUse::MutationPreparation).map_err(|error| error.to_string())?;
     if base != last_base || team != last_team || !last_base.open(now) {
         return Err("隕落迷宮周期或队伍在复核时变化".into());
     }
     let finished = maze_floor_finished(&base, &rooms, &team, &chests, &options)?;
     Ok((json!({"base":base.raw,"open":true,"nextFloor":base.next_floor()?,
         "teamSize":team.heroes.len(),"rooms":rooms.values.len(),"claimableChest":chests.next()}), finished, true))
 }
 async fn cycle_groups_context(&self,context:&Context,operation:&Operation,execution:&ExecutionAdmission,key:&'static str)->GroupRun{
  let mut summary=ResultSummary{task:key,kind:Kind::Queried,done:0,remaining_rewards:0,detail:String::new(),evidence:vec![],observations:vec![]};let mut halt=false;let mut incomplete=false;let mut pending=false;
  let work=async{self.active(operation)?;let original=execution.cycle_groups_original()?;let options=original.options(key)?;let role=context.selected.as_ref().ok_or("原周期角色缺失")?;let guard=context.account_guard.as_ref().ok_or("周期分组需要原已保存账号")?;execution.cycle_groups_public_preflight(guard,&context.account,context.channel.id(),role,key)?;let mut day=None;
   if domain::activity(key){
    let session=context.session.as_ref().ok_or_else(domain::bad)?;
    let observer=session.observer();
    let epoch=observer.activity_epoch();
    let catalog=self.group_read(context,operation,&original,16601,json!({}),&mut day).await?;let parsed=crate::festivalclaim::Catalog::parse(catalog.data.as_ref().ok_or_else(domain::bad)?)?;let mut ends=vec![];
    for bids in parsed.order.chunks(20){ends.push(self.group_read(context,operation,&original,16605,json!({"bid_list":bids.iter().map(|bid|json!({"bid":bid})).collect::<Vec<_>>()}),&mut day).await?);}
    let overview=self.group_read(context,operation,&original,16602,json!({}),&mut day).await?;parsed.advertised(overview.data.as_ref().ok_or_else(domain::bad)?)?;
    let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let at=u32::try_from(clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?).map_err(|_|domain::bad())?;
    let scope=domain::ActivityScope::capture(options.clone(),original.cadence().clone(),&catalog,&ends,at)?;summary.evidence.push(json!({"group":scope}));
    // Discovery is local history; a cache failure must not alter the reward result.
    let discovery = (|| {
        self.active(operation)?;
        original.current()?;
        guard.recheck().map_err(|error| error.to_string())?;
        if observer.activity_epoch() != epoch || !observer.is_connected()
            || Some(crate::spending::server_day(i64::from(at)).map_err(|error| error.to_string())?) != day
        {
            return Err("活动目录、连接或服务日期已变化，原发现记录已保留".into());
        }
        let base = original.base();
        crate::activities::discovery::record_category(
            base.settings_folder(), base.source().filter(|_| !base.is_local_workspace()),
            context.channel, role, at, &catalog, &ends,
        )
    })();
    summary.evidence.push(match discovery {
        Ok(report) => json!({"discovery":report}),
        Err(error) => json!({"discoveryError":error}),
    });
    if scope.selected.is_empty(){summary.kind=if options.preview{Kind::Skipped}else{Kind::Ready};summary.detail=format!("{}：当前无此分类活动",domain::title(key));return Ok::<(),String>(());}
    let binding=super::cycle_groups_binding::Binding::new(original.clone(),scope)?;let run=self.festivalclaim_group_boxed(context,operation,execution,binding).await;
    summary.kind=run.summary.kind;summary.done=run.summary.done;summary.remaining_rewards=run.summary.remaining_rewards;summary.detail=format!("{}：{}",domain::title(key),run.summary.detail);summary.evidence.extend(run.summary.evidence);summary.observations.extend(run.summary.observations);halt=run.halt;incomplete=run.incomplete;return Ok(());
   }
   if key=="reset_2day"{let mut festival_tail=false;let mut failed=false;
    // Do not let a terminal map hide an unresolved attempt from either child.
    super::super::legacy_process::ensure_absent()?;
    let (_star_prior, _maze_prior) = if options.preview {(None,None)} else {
     let star = if execution.interstellar_options()?.writes() {
      pending=true;
      let prior=Self::interstellar_check_prior(context,execution)?;
      pending=false;
      Some(prior)
     } else {None};
     let maze = if execution.labyrinth_options()?.writes() {
      pending=true;
      let prior=Self::labyrinth_check_prior(context,execution)?;
      pending=false;
      Some(prior)
     } else {None};
     (star,maze)
    };
    for child in["interstellar","labyrinth"]{
     original.current()?;
     let (state, finished, open) = if child == "interstellar" {
      let base=self.group_read(context,operation,&original,28602,json!({}),&mut day).await?.data.ok_or_else(domain::bad)?;
      let map=crate::interstellar::MapState::parse(self.group_read(context,operation,&original,28603,json!({}),&mut day).await?.data.ok_or_else(domain::bad)?)?;
      let rules=crate::interstellar::Rules::bundled()?;
      let relic=map.tiles.iter().any(|tile|!tile.hidden&&rules.kind(tile.event).ok()==Some(6));
      let finished=map.floor==3&&map.claimed&&!relic;
      if finished {
       let second=self.group_read(context,operation,&original,28602,json!({}),&mut day).await?.data.ok_or_else(domain::bad)?;
       let session=context.session.as_ref().ok_or_else(domain::bad)?;
       let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
       let now=clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
       let first=crate::interstellar::Cycle::parse(base.clone(),now)?;
       first.current(&crate::interstellar::Cycle::parse(second,now)?,now)?;
      }
      (json!({"base":base,"map":map.raw}), finished, true)
     } else {
      Box::pin(self.group_maze_state(context,operation,execution,&original,&mut day)).await?
     };
     summary.evidence.push(json!({"key":child,"currentCycle":state,"finished":finished,"open":open}));
     let child_dry=original.base().tasks().get(child).and_then(|v|v.get("dry_run")).is_some_and(|v|v==&json!(true));
     if finished || !open {
      // The legacy last-floor maze reward check still qualifies for the festival tail.
      festival_tail|=child=="labyrinth"&&finished&&!options.preview&&!child_dry;
      summary.observations.push(crate::free_rewards::Observation {
       label: if child=="interstellar"{"星際開拓".into()}else{"隕落迷宮".into()},
       state: crate::free_rewards::ObservationState::Info,
       detail: if finished{"已核实本轮完成，未重复执行".into()}else{"本轮尚未开放或已经结束，未执行".into()},
      });
      continue;
     }
     let row=if child=="interstellar"{let run=self.interstellar_group_boxed(context,operation,execution,original.clone()).await;halt|=run.halt;incomplete|=run.incomplete;run.summary}else{let run=self.labyrinth_group_boxed(context,operation,execution,original.clone()).await;halt|=run.halt;incomplete|=run.incomplete;run.summary};
     pending|=row.kind==Kind::Pending;
     failed|=row.kind==Kind::Failed;
     festival_tail|=!options.preview&&!child_dry&&!matches!(row.kind,Kind::Skipped)&&(row.done>0||!matches!(row.kind,Kind::Failed|Kind::Pending|Kind::Deferred));
     summary.done=summary.done.checked_add(row.done).ok_or_else(domain::bad)?;
     summary.remaining_rewards+=row.remaining_rewards;
     summary.observations.extend(row.observations.iter().cloned());
     summary.evidence.push(json!({"key":child,"summary":row}));
     if halt {
      if child=="interstellar" {
       incomplete=true;
       summary.observations.push(crate::free_rewards::Observation {
        label:"隕落迷宮".into(),state:crate::free_rewards::ObservationState::Info,
        detail:"星际开拓中断，未检查或执行本轮迷宫".into(),
       });
      }
      break;
     }
    }
    if festival_tail&&!halt&&original.base().tasks().get("actchain").and_then(|v|v.get("claim_festival")).map_or(true,|v|v!=&json!(false)){
     let catalog=self.group_read(context,operation,&original,16601,json!({}),&mut day).await?;let parsed=crate::festivalclaim::Catalog::parse(catalog.data.as_ref().ok_or_else(domain::bad)?)?;let raw=original.base().tasks().get("festival").cloned().unwrap_or_else(||json!({}));let row=raw.as_object().ok_or_else(domain::bad)?;let closed=row.get("allow_closed").map_or(Ok(true),|v|v.as_bool().ok_or_else(domain::bad))?;
     if parsed.events.contains_key(&93018){
      let mut ends=vec![];for bids in parsed.order.chunks(20){ends.push(self.group_read(context,operation,&original,16605,json!({"bid_list":bids.iter().map(|bid|json!({"bid":bid})).collect::<Vec<_>>()}),&mut day).await?);}
      let session=context.session.as_ref().ok_or_else(domain::bad)?;let clock=session.observe_clock_for(&operation.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;let at=u32::try_from(clock.server_time_for(session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?).map_err(|_|domain::bad())?;
      let selected=domain::ActivityScope::capture(options.clone(),original.cadence().clone(),&catalog,&ends,at)?;let binding=super::cycle_groups_binding::Binding::new(original.clone(),selected)?;
      let run=self.festivalclaim_group_boxed(context,operation,execution,binding).await;halt|=run.halt;incomplete|=run.incomplete;summary.remaining_rewards+=run.summary.remaining_rewards;
      pending|=run.summary.kind==Kind::Pending;
      failed|=run.summary.kind==Kind::Failed;
      summary.done=summary.done.checked_add(run.summary.done).ok_or_else(domain::bad)?;
      summary.observations.push(crate::free_rewards::Observation {
       label:"盛典活躍挑戰".into(),
       state:crate::free_rewards::ObservationState::Info,
       detail:run.summary.detail.clone(),
      });
      summary.observations.extend(run.summary.observations.iter().cloned());
      summary.evidence.push(json!({"rewardKey":"festival","summary":run.summary}));
     }else if !closed{return Err("盛典活躍挑戰当前未开放".into());}
     else{summary.observations.push(crate::free_rewards::Observation{
      label:"盛典活躍挑戰".into(),state:crate::free_rewards::ObservationState::Info,
      detail:"当前未开放，未领取".into(),
     });}
    }
    summary.kind=if pending{Kind::Pending}else if failed{Kind::Failed}else if options.preview{Kind::Skipped}else if incomplete{Kind::Deferred}else if summary.done>0{Kind::Completed}else{Kind::Ready};summary.detail=if halt || failed || pending || incomplete {
     let reason=summary.evidence.iter().rev().find_map(|entry| {
      let row=entry.get("summary")?;
      if !matches!(row.get("kind")?.as_str()?,"failed"|"pending"|"deferred"){return None;}
      row.get("detail")?.as_str()
     }).unwrap_or("仍有未完成项目");
     let suffix=if halt && !summary.evidence.iter().any(|entry|entry["key"]=="labyrinth"){"；迷宫未执行"}else{""};
     format!("每2天探索：已确认{}项，{}{}",summary.done,reason,suffix)
    }else{format!("每2天探索：已确认{}项，按两个单项的原设置执行",summary.done)};
    return Ok(());
   }
   let mut rows=domain::reset_rows(key,original.reset())?;let mut commands=vec![];for row in &rows{for command in row["queries"].as_array().ok_or_else(domain::bad)?{let command=command.as_u64().and_then(|n|u16::try_from(n).ok()).ok_or_else(domain::bad)?;if !commands.contains(&command){commands.push(command);}}}let mut values=serde_json::Map::new();
   for command in &commands{let packet=self.group_read(context,operation,&original,*command,json!({}),&mut day).await?;let value=packet.data.ok_or_else(domain::bad)?;if *command==11320&&value["result"]!=1||*command==24312&&!matches!(value["code"].as_u64(),Some(0|1)){return Err("原重置只读查询被拒绝".into());}values.insert(command.to_string(),value);}
   for row in &mut rows{if !row["queries"].as_array().ok_or_else(domain::bad)?.is_empty(){row["status"]=json!("query-confirmed");}}
   summary.evidence.push(json!({"kind":"reset-query","category":domain::kind(key)?,"systems":rows,"queryCommands":commands,"confirmedQueries":values.len(),"values":values,"mutations":0,"liveResetTransitionVerified":false}));summary.detail=format!("{}：确认{}个只读查询，目录周期仅作参考",domain::title(key),commands.len());if commands.is_empty(){summary.kind=Kind::Skipped;}original.current()?;self.active(operation)?;Ok(())
  }.await;
  if let Err(reason)=work{summary.kind=if pending{Kind::Pending}else{Kind::Failed};summary.detail=format!("{}未完成：{}",domain::title(key),reason);summary.remaining_rewards=summary.remaining_rewards.max(1);halt=true;incomplete=true;}
  GroupRun{summary,halt,incomplete}
 }
}
