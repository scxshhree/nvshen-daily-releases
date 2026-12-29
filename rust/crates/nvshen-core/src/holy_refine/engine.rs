use super::{*,admission::Admission,public::{Partner,ResultSummary},receipts::Store};
use crate::{codec::Codec,login::gateway::Role,run_scope::{Constraints,RunScope,NativeClockUse},transport::{Session,RequestSpec,Effect,Outcome}};
use serde_json::{json,Value};
use std::{collections::BTreeMap,sync::Arc,time::Duration};
use tokio_util::sync::CancellationToken;

pub(crate) struct Engine<'a>{pub session:&'a Session,pub codec:&'static Codec,pub admission:Admission,pub role:Role,pub cancel:CancellationToken,pub rules:Rules}
impl Engine<'_>{
 pub(crate) fn verify_protocols(&self)->Result<()>{let expected=Codec::new(include_str!("../../../../data/holy-refine-protocols.json")).map_err(|_|bad())?;for command in [11000,11090,11092,11094]{let key=command.to_string();if self.codec.schema.send.get(&key)!=expected.schema.send.get(&key)||self.codec.schema.recv.get(&key)!=expected.schema.recv.get(&key){return Err("戰體洗練协议字段已变化，未查询或执行".into());}}Ok(())}
 pub(crate) async fn read(&self,command:u16,values:Value)->Result<Value>{
  if !matches!(command,11000|11092|10300){return Err(bad());}self.admission.current()?;
  let packet=self.session.request(&self.codec,RequestSpec{command,expected:if command==10300{10302}else{command},effect:Effect::ReadOnly,timeout:Duration::from_secs(8)},&values,&self.cancel).await.map_err(|e|e.to_string())?;
  self.admission.current()?;if !packet.tail.is_empty(){return Err(bad());}let decoded=self.codec.decode(packet.command,&packet.body).map_err(|_|bad())?;
  if !decoded.tail.is_empty()||packet.data.as_ref()!=Some(&decoded.data){return Err(bad());}
  if command==11092{self.admission.observe(packet.sequence)?;}Ok(decoded.data)
 }
 pub(crate) async fn partners(&self)->Result<Vec<Partner>>{
  let before=self.session.cached().await;let floor=before.last().map_or(0,|p|p.sequence);self.read(11000,json!({})).await?;
  let begin=tokio::time::Instant::now();let mut changed=begin;let mut last=0;
  let frames=loop{tokio::select!{biased;_=self.cancel.cancelled()=>return Err("戰體查询已停止".into()),_=tokio::time::sleep(Duration::from_millis(50))=>{}}
   self.admission.current()?;let frames=self.session.cached().await;
   if frames.first().is_some_and(|p|p.sequence>floor+1){return Err("伙伴分包窗口不完整".into());}
   let latest=frames.iter().filter(|p|p.sequence>floor&&p.command==11000).map(|p|p.sequence).max().ok_or_else(bad)?;
   if latest!=last{last=latest;changed=tokio::time::Instant::now();}if changed.elapsed()>=Duration::from_millis(250){break frames;}if begin.elapsed()>Duration::from_secs(8){return Err(bad());}
  };
  let mut output=BTreeMap::new();let mut header=None;
  for packet in frames.iter().filter(|p|p.sequence>floor&&p.command==11000){
   if !packet.tail.is_empty(){return Err(bad());}let value=packet.data.as_ref().ok_or_else(bad)?;let decoded=self.codec.decode(11000,&packet.body).map_err(|_|bad())?;
   if !decoded.tail.is_empty()||decoded.data!=*value{return Err(bad());}
   let next=(uint(value,"num")?,uint(value,"buy_num")?);if header.replace(next).is_some_and(|old|old!=next){return Err(bad());}
   for row in value["partners"].as_array().ok_or_else(bad)?{let id=uint(row,"partner_id")?;if id==0{return Err(bad());}let partner=Partner{partner_id:id,star:u8::try_from(uint(row,"star")?).map_err(|_|bad())?,power:u64::from(uint(row,"power")?)};
    if output.insert(id,partner.clone()).is_some_and(|old:Partner|old.star!=partner.star||old.power!=partner.power){return Err(bad());}
   }
  }Ok(output.into_values().collect())
 }
 pub(crate) async fn equipment(&self,partner:u32)->Result<Vec<Value>>{
  if partner==0{return Err(bad());}let value=self.read(11092,json!({"partner_ids":[{"partner_id":partner}]})).await?;
  let rows=value["partner_ids"].as_array().ok_or_else(bad)?;if rows.len()!=1||uint(&rows[0],"partner_id")?!=partner{return Err(bad());}
  let items=rows[0]["holy_eqm"].as_array().ok_or_else(bad)?;let mut seen=std::collections::BTreeSet::new();for item in items{self.rules.item(item)?;if !seen.insert(uint(item,"id")?){return Err(bad());}}Ok(items.clone())
 }
 async fn item(&self,partner:u32,ident:u32)->Result<Value>{let items=self.equipment(partner).await?;let mut matches=items.into_iter().filter(|row|row["id"].as_u64()==Some(u64::from(ident)));let row=matches.next().ok_or("戰體已变更或未穿戴")?;if matches.next().is_some(){return Err(bad());}Ok(row)}
 async fn assets(&self)->Result<Value>{let value=self.read(10300,json!({})).await?;if !crate::login::gateway::valid_assets(&value)||["gold","coin","red_gold"].iter().any(|key|value[key].as_u64().is_none()){return Err("鑽石或金幣余额未确认".into());}Ok(value)}
 async fn scope(&self)->Result<(RunScope,Constraints,i64)>{
  let native=self.session.observe_clock_for(&self.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;self.admission.current()?;
  let now=native.server_time_for(self.session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
  let scope=RunScope::from_native(self.session,&self.role,now,&native)?;let bounds=Constraints::role_day();bounds.hold_holy_refine(self.admission.clone())?;Ok((scope,bounds,now))
 }
 pub(crate) async fn execute(&self,store:Arc<Store>,gate:&crate::spending::Gate,input:&Input,partner:u32,ident:u32,original:Value)->ResultSummary{
  let mut result=ResultSummary{detail:String::new(),rolls:0,saves:0,spent:0,item:original.clone(),receipts:vec![],stopped:false,pending:false,success:false,history_id:None,history_error:None};
  let work=async{
   input.validate()?;let mut row=self.item(partner,ident).await?;if row!=original{return Err("戰體状态已变化，请重新读取".into());}
   let(scope,bounds,day_started)=self.scope().await?;let expected_day=crate::spending::server_day(day_started).map_err(|e|e.to_string())?;
   for _ in 0..1001{
    self.admission.current()?;store.current()?;let(info,old,max)=self.rules.item(&row)?;let decision=decide(&old,input,max)?;
    if decision==Decision::Done{result.detail=format!("目标属性已满值；本次洗練{}次，消耗鑽石{}",result.rolls,result.spent);return Ok(());}
    let(action,command,locks)=match decision{Decision::Roll(locks)=>("roll",11094,locks),Decision::Save=>("save",11090,vec![]),Decision::Done=>unreachable!()};
    if command==11094&&result.rolls>=input.limit{result.detail=format!("已到本次上限：洗練{}次，消耗鑽石{}",result.rolls,result.spent);return Ok(());}
    let cost=if command==11094{*self.rules.lock_gold.get(&(locks.len() as u8)).ok_or_else(bad)?}else{0};
    if !input.unlimited&&result.spent.checked_add(cost).ok_or_else(bad)?>input.diamonds{result.detail=format!("鑽石上限不足：已洗練{}次，消耗鑽石{}",result.rolls,result.spent);return Ok(());}
    let money=if command==11094{Some(self.assets().await?)}else{None};
    if let Some(money)=&money{if uint(money,"gold")?<cost||uint(money,"red_gold")?!=0||info.cost.iter().any(|(id,num)|*id==1&&money["coin"].as_u64().is_none_or(|coin|coin<u64::from(*num))){return Err("鑽石或金幣不足，或存在紅鑽未确认扣款顺序".into());}}
    let fresh=self.item(partner,ident).await?;if fresh!=row{return Err("戰體状态已变化，未继续".into());}
    let native=self.session.observe_clock_for(&self.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
    let now=native.server_time_for(self.session,NativeClockUse::MutationPreparation).map_err(|e|e.to_string())?;
    if crate::spending::server_day(now).map_err(|e|e.to_string())?!=expected_day{return Err("洗練已跨服务日，原收据保留".into());}
    let mut debit=if cost>0{Some(gate.begin("other",u64::from(cost),u64::from(uint(money.as_ref().ok_or_else(bad)?,"gold")?),now,crate::spending::Options{unlimited:input.unlimited || gate.full_approval(),allow_accounted_quickbattle:true,full_approval:gate.full_approval()}).map_err(|e|e.to_string())?)}else{None};
    self.admission.hold_debit(debit.as_ref().map(|d|d.entry_id()))?;
    let name=match store.prepare(partner,ident,action,&locks,&row,money.as_ref(),cost){Ok(name)=>name,Err(cause)=>{if let Some(debit)=&mut debit{let _=debit.cancel_unsent();}return Err(cause);}};
    result.receipts.push(name.clone());result.pending=true;
    let values=if command==11094{json!({"partner_id":partner,"holy_eqm_id":ident,"pos":locks.iter().map(|pos|json!({"pos":pos})).collect::<Vec<_>>()})}else{json!({"partner_id":partner,"holy_eqm_id":ident,"type":1})};
    let send:std::result::Result<crate::transport::Packet,String>=async{
     self.admission.arm(command,self.codec.encode(command,&values).map_err(|_|bad())?)?;
     let guard=scope.prepare(self.session,&bounds,&self.cancel).await.map_err(|e|e.to_string())?;
     self.session.request_guarded(&self.codec,RequestSpec{command,expected:command,effect:Effect::Mutation,timeout:Duration::from_secs(8)},&values,&guard,&self.cancel).await.map_err(|e|{
      if e.outcome==Outcome::NotSent{(true,e.to_string())}else{(false,e.to_string())}
     }).map_err(|(not_sent,cause)|format!("{}{}",if not_sent{"NOT_SENT:"}else{"UNKNOWN:"},cause))
    }.await;
    self.admission.disarm();
    let packet=match send{Ok(packet)=>packet,Err(cause)=>{
     if cause.starts_with("NOT_SENT:"){self.admission.debit_original()?;if let Some(debit)=&mut debit{debit.cancel_unsent().map_err(|e|e.to_string())?;}store.finish(&name,None,true)?;result.pending=false;}
     return Err(cause);
    }};
    if let Some(debit)=&mut debit{debit.mark_sent(now).map_err(|e|e.to_string())?;}
    if !packet.tail.is_empty()||packet.data.as_ref().is_none_or(|v|v["result"]!=1){return Err("洗練或保存应答未确认，原pending保留且未重发".into());}
    let after=self.item(partner,ident).await?;let(_,new,_)=self.rules.item(&after)?;
    if command==11094{
     let after_money=self.assets().await?;let before_money=money.as_ref().ok_or_else(bad)?;
     if new.saved!=old.saved||new.count!=old.count.checked_add(1).ok_or_else(bad)?||new.pending.keys().ne(old.saved.keys())||locks.iter().any(|pos|new.pending[pos].0!=old.saved[pos].0)
      ||uint(before_money,"gold")?.checked_sub(uint(&after_money,"gold")?)!=Some(cost)||uint(before_money,"red_gold")?!=uint(&after_money,"red_gold")?{return Err("洗練状态或扣鑽未确认，已停止且未重发".into());}
    }else if new.saved!=old.pending||!new.pending.is_empty()||new.count!=old.count{return Err("保存后属性未确认，已停止且未重发".into());}
    self.session.observe_clock_for(&self.cancel,NativeClockUse::MutationPreparation).await.map_err(|e|e.to_string())?;
    scope.prepare(self.session,&bounds,&self.cancel).await.map_err(|e|e.to_string())?;
    if command==11094{if let Some(debit)=&mut debit{debit.confirm(u64::from(cost),0).map_err(|e|e.to_string())?;}result.spent=result.spent.checked_add(cost).ok_or_else(bad)?;result.rolls+=1;}else{result.saves+=1;}
    store.finish(&name,Some(&after),false)?;self.admission.hold_debit(None)?;result.pending=false;result.item=after.clone();
    if command==11094&&old.count>=36&&new.pending.values().any(|(id,n)|max.get(id)!=Some(n)){return Err("36次后洗出属性未达到配置满值，已停止".into());}
    row=after;
   }Err("洗練步骤超出本轮上限，原记录保留".into())
  }.await;
  match work{Ok(())=>result.success=true,Err(cause)=>{result.stopped=self.cancel.is_cancelled();result.detail=cause;}}result
 }
}
