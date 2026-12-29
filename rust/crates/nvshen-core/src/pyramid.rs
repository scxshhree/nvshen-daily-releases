//! Only the original camp993105 first-free30112 branch; no generic16604 sender.
use crate::{codec::Codec,economic_resources::complete_native_packet,login::gateway::Role,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
type Result<T>=std::result::Result<T,String>;
fn bad()->String {"首次免费祈願原生批次、资源或到账证据未确认".into()}
pub(crate) fn n(value:&Value,key:&str)->Result<u32>{value.get(key).and_then(Value::as_u64).and_then(|v|u32::try_from(v).ok()).ok_or_else(bad)}
fn rows<'a>(value:&'a Value,key:&str)->Result<&'a Vec<Value>>{value.get(key).and_then(Value::as_array).ok_or_else(bad)}
pub(crate) const BID:u32=993105;
/// Exact original simple_daily_profile transformation; hidden and unknown keys
/// stay in the original row, and explicit false remains false.
pub(crate) fn daily_options(original:&Value)->Result<Value>{
 let mut value=if original.is_null(){json!({})}else{original.clone()};let map=value.as_object_mut().ok_or_else(bad)?;
 for(key,default)in [("dry_run",false),("free_pyramid",true)]{if let Some(v)=map.get(key){if !v.is_boolean(){return Err(bad());}}else{map.insert(key.into(),json!(default));}}
 map.insert("pyramid_only".into(),json!(true));map.insert("bids".into(),json!([BID]));map.insert("generic_only".into(),json!(false));Ok(value)
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options {saved:Value,pub(crate) enabled:bool,pub(crate) dry:bool,pub(crate) empty:bool}
impl Options {
 pub(crate) fn parse(value:Option<&Value>)->Result<Self>{
  let saved=value.cloned().unwrap_or(Value::Null);let empty=serde_json::Map::new();let map=if saved.is_null(){&empty}else{saved.as_object().ok_or_else(bad)?};
  let flag=|key:&str,default:bool|map.get(key).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad));
  let enabled=flag("free_pyramid",true)?;let dry=flag("dry_run",false)?;let only=flag("pyramid_only",false)?;
  let generic=flag("generic_only",false)?;let charge=flag("native_charge_only",false)?;
  let bids=map.get("bids").map(|v|->Result<Vec<u32>>{let mut seen=BTreeSet::new();v.as_array().ok_or_else(bad)?.iter().map(|v|{
   let id=v.as_u64().and_then(|v|u32::try_from(v).ok()).filter(|v|*v>0).ok_or_else(bad)?;if !seen.insert(id){return Err(bad());}Ok(id)}).collect()}).transpose()?;
  let is_empty=bids.as_ref().is_some_and(Vec::is_empty);
  // An ordinary unscoped actclaim row also owns other activity routes. It is
  // never silently narrowed into this independent first-free branch.
  if generic||charge||!is_empty&&(!only&&bids.as_deref()!=Some(&[BID])||bids.as_ref().is_some_and(|v|v!=&[BID])){return Err("活動未領獎勵需要原始pyramid_only或单一993105范围；未改领其它活动".into());}
  Ok(Self{saved,enabled,dry,empty:is_empty})
 }
 pub(crate) fn saved(&self)->&Value{&self.saved}
 pub(crate) fn writes(&self)->bool{self.enabled&&!self.dry&&!self.empty}
 pub(crate) fn no_query(&self)->bool{!self.enabled||self.empty}
}
#[derive(Clone,Debug,Deserialize)]
pub(crate) struct Rules {pub(crate) pools:BTreeMap<u32,BTreeMap<u32,Vec<Vec<u32>>>>,pub(crate) asset_labels:BTreeMap<u32,String>}
impl Rules {
 // Only compile-time rules are retained. All observed balances and live
 // source, role, socket and SQL checks continue to run for each operation.
 pub(crate) fn asset_labels()->Result<&'static BTreeMap<u32,String>>{
  static LABELS:std::sync::OnceLock<Result<BTreeMap<u32,String>>>=std::sync::OnceLock::new();
  LABELS.get_or_init(||Self::bundled().map(|rules|rules.asset_labels)).as_ref().map_err(Clone::clone)
 }

 pub(crate) fn bundled()->Result<Self>{
  let value:Value=serde_json::from_str(include_str!("../../../data/pyramid-rules.json")).map_err(|_|bad())?;
  if value["schema"]!=1||value["bid"]!=BID||value["panel"]!=207||value["cli"]!=55||value["ticket"]!=720009||value["paidCost"]!=100||value["slots"]!=10{return Err(bad());}
  let pools:BTreeMap<u32,BTreeMap<u32,Vec<Vec<u32>>>>=serde_json::from_value(value["pools"].clone()).map_err(|_|bad())?;
  let asset_labels:BTreeMap<u32,String>=serde_json::from_value(value["assetLabels"].clone()).map_err(|_|bad())?;
  if pools.len()!=69||pools.iter().any(|(camp,slots)|*camp==0||slots.keys().copied().collect::<Vec<_>>()!=(1..=10).collect::<Vec<_>>()||slots.values().any(|loot|loot.is_empty()||loot.iter().any(|v|v.len()!=2||v[0]==0||v[1]==0)))
   ||asset_labels.get(&3).map(String::as_str)!=Some("gold")||asset_labels.get(&4).map(String::as_str)!=Some("red_gold"){return Err(bad());}
  Ok(Self{pools,asset_labels})
 }
 pub(crate) fn rewards(&self,camp:u32,slot:u32)->Result<BTreeMap<u32,u64>>{
  let mut result=BTreeMap::<u32,u64>::new();for row in self.pools.get(&camp).and_then(|v|v.get(&slot)).ok_or_else(bad)?{
   let current=result.entry(row[0]).or_default();*current=current.checked_add(u64::from(row[1])).ok_or_else(bad)?;
  }Ok(result)
 }
}
pub(crate) fn native<'a>(codec:&Codec,packet:&'a Packet)->Result<&'a Value>{
 let pinned=Codec::bundled().map_err(|_|bad())?;if codec.schema.recv.get(&packet.command.to_string())!=pinned.schema.recv.get(&packet.command.to_string()){return Err(bad());}
 complete_native_packet(codec,packet).map_err(|_|bad())
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Frame {pub(crate) sequence:u64,pub(crate) command:u16,pub(crate) body:Vec<u8>,pub(crate) data:Value}
impl Frame {
 pub(crate) fn capture(packet:&Packet)->Result<Self>{native(Codec::bundled().map_err(|_|bad())?,packet)?;Ok(Self{sequence:packet.sequence,command:packet.command,body:packet.body.to_vec(),data:packet.data.clone().ok_or_else(bad)?})}
 pub(crate) fn packet(&self)->Result<Packet>{let packet=Packet{sequence:self.sequence,command:self.command,body:self.body.clone().into(),tail:vec![].into(),data:Some(self.data.clone())};native(Codec::bundled().map_err(|_|bad())?,&packet)?;Ok(packet)}
}
pub(crate) use crate::story_sweep::{Read,outbound};
pub(crate) fn catalog(value:&Value)->Result<Option<Value>>{
 let entries=rows(value,"holiday_list")?;if entries.len()>65535{return Err(bad());}let mut ids=BTreeSet::new();
 for row in entries {let bid=n(row,"bid")?;if bid==0||!ids.insert(bid){return Err(bad());}n(row,"remain_sec")?;n(row,"panel_type")?;n(row,"cli_type")?;}
 let Some(entry)=entries.iter().find(|row|row["bid"]==BID&&row["remain_sec"].as_u64().is_some_and(|v|v>0))else{return Ok(None);};
 if entry["panel_type"]!=207||entry["cli_type"]!=55||n(entry,"camp_id")?==0||entries.iter().filter(|row|row["panel_type"]==207&&row["remain_sec"].as_u64().is_some_and(|v|v>0)).count()!=1{return Err(bad());}Ok(Some(entry.clone()))
}
pub(crate) fn deadline(value:&Value,now:u32)->Result<u32>{let list=rows(value,"status")?;if list.len()!=1||list[0]["bid"]!=BID||list[0]["code"]!=1{return Err(bad());}let end=n(&list[0],"end_time")?;if end<=now{return Err(bad());}Ok(end)}
pub(crate) fn state(value:&Value)->Result<Value>{let count=n(value,"cnt")?;let list=rows(value,"list")?;n(value,"end_time")?;
 let mut ids=BTreeSet::new();if count>10||list.len()!=count as usize||list.iter().any(|v|n(v,"id").map_or(true,|id|!(1..=10).contains(&id)||!ids.insert(id))){return Err(bad());}let mut value=value.clone();value["list"].as_array_mut().ok_or_else(bad)?.sort_by_key(|v|v["id"].as_u64());Ok(value)}
pub(crate) fn event_same(a:&Value,b:&Value)->bool{["bid","camp_id","panel_type","cli_type"].into_iter().all(|key|a.get(key)==b.get(key))}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bag {pub(crate) command:u16,pub(crate) volume:u32,pub(crate) open_times:u8,pub(crate) items:BTreeMap<u32,Value>}
impl Bag {
 pub(crate) fn observe(codec:&Codec,command:u16,packets:&[Packet])->Result<Self>{
  let supplement=match command{10500=>Some(10504),10501=>Some(10505),10502|10503=>None,_=>return Err(bad())};
  let mut header=None;let mut items=BTreeMap::new();let mut cursor=0;let mut supplements=BTreeSet::new();let mut bytes=0usize;
  if packets.is_empty()||packets.len()>1024{return Err(bad());}
  for packet in packets{if packet.sequence<=cursor||packet.command!=command&&Some(packet.command)!=supplement{return Err(bad());}cursor=packet.sequence;
   bytes=bytes.checked_add(packet.body.len()).filter(|v|*v<=8*1024*1024).ok_or_else(bad)?;let value=native(codec,packet)?;
   if packet.command==command{if header.is_some(){return Err(bad());}header=Some((n(value,"volume")?,u8::try_from(n(value,"open_times")?).map_err(|_|bad())?));}
   else if header.is_none()||!supplements.insert(packet.body.clone()){return Err(bad());}
   let mut page=BTreeSet::new();for row in rows(value,"item_list")?{let id=n(row,"id")?;let bid=n(row,"base_id")?;n(row,"quantity")?;
    if id==0||bid==0||!page.insert(id)||items.get(&id).is_some_and(|old|old!=row){return Err(bad());}items.entry(id).or_insert_with(||row.clone());}
  }let(volume,open_times)=header.ok_or_else(bad)?;Ok(Self{command,volume,open_times,items})
 }
 pub(crate) fn evidence(&self)->Value{json!({"volume":self.volume,"open_times":self.open_times,"item_list":self.items.values().collect::<Vec<_>>()})}
}
pub(crate) fn holiday(codec:&Codec,prefix:&[Frame])->Result<BTreeMap<u32,u32>>{
 if prefix.is_empty()||prefix.len()>4096{return Err(bad());}let mut balances=None;let mut cursor=0;let mut bytes=0usize;
 for frame in prefix{let packet=frame.packet()?;if frame.sequence<=cursor||!matches!(frame.command,10350|10351){return Err(bad());}cursor=frame.sequence;
  bytes=bytes.checked_add(frame.body.len()).filter(|v|*v<=8*1024*1024).ok_or_else(bad)?;let value=native(codec,&packet)?;
  if frame.command==10350{balances=Some(BTreeMap::new());}let balances=balances.as_mut().ok_or_else(bad)?;let mut ids=BTreeSet::new();
  for row in rows(value,"holiday_assets")?{let id=n(row,"id")?;let val=n(row,"val")?;if id==0||!ids.insert(id){return Err(bad());}balances.insert(id,val);}
 }balances.ok_or_else(bad)
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {pub(crate) event:Value,pub(crate) end:u32,pub(crate) state:Value,pub(crate) bags:BTreeMap<u16,Bag>,pub(crate) assets:Value,pub(crate) role:Value,pub(crate) holiday:Vec<Frame>,pub(crate) now:u32,pub(crate) cursor:u64}
impl Snapshot {
 pub(crate) fn evidence(&self)->Value{json!(self)}
 pub(crate) fn balances(&self,rules:&Rules)->Result<BTreeMap<u32,u64>>{
  if self.bags.keys().copied().collect::<Vec<_>>()!=[10500,10501,10502,10503]||!crate::login::gateway::valid_assets(&self.assets){return Err(bad());}
  let mut result=BTreeMap::<u32,u64>::new();
  for bag in self.bags.values(){for row in bag.items.values(){let sum=result.entry(n(row,"base_id")?).or_default();*sum=sum.checked_add(u64::from(n(row,"quantity")?)).ok_or_else(bad)?;}}
  for(bid,label)in &rules.asset_labels{if let Some(value)=self.assets.get(label){result.insert(*bid,value.as_u64().ok_or_else(bad)?);}}
  for(bid,value)in holiday(Codec::bundled().map_err(|_|bad())?,&self.holiday)?{if result.contains_key(&bid){return Err(bad());}result.insert(bid,u64::from(value));}Ok(result)
 }
 pub(crate) fn plan(&self,options:&Options,rules:&Rules)->Result<Option<Plan>>{
  if !options.writes()||self.state["cnt"]!=0||!rows(&self.state,"list")?.is_empty()||self.state["end_time"]==0{return Ok(None);}
  let camp=n(&self.event,"camp_id")?;if self.end<=self.now||!rules.pools.contains_key(&camp){return Err(bad());}self.balances(rules)?;
  Ok(Some(Plan{camp,end:self.end}))
 }
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {pub(crate) camp:u32,pub(crate) end:u32}
impl Plan{pub(crate) fn values(&self)->Value{json!({})}}
// Keep old canonical snapshots readable. New collections refresh actual native
// time between dedicated-page reads, inventory and the final page recheck.
// Each clock reply remains part of this exact same snapshot and signature chain.
const LEGACY_SNAPSHOT_COMMANDS:[u16;13]=[1199,16601,16605,30111,10500,10501,10502,10503,10300,16601,16605,30111,1199];
pub(crate) const SNAPSHOT_COMMANDS:[u16;15]=[1199,16601,16605,30111,1199,10500,10501,10502,10503,10300,1199,16601,16605,30111,1199];
pub(crate) fn ack(codec:&Codec,_plan:&Plan,packet:&Packet)->Result<bool>{
 if packet.command!=30112{return Err(bad());}match n(native(codec,packet)?,"code")?{0=>Ok(false),1=>Ok(true),_=>Err(bad())}
}
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read],holiday_prefix:&[Frame])->Result<Snapshot>{
 let commands:&[u16]=match reads.len(){15=>&SNAPSHOT_COMMANDS,13=>&LEGACY_SNAPSHOT_COMMANDS,_=>return Err(bad())};
 if packets.is_empty()||packets.len()>8192{return Err(bad());}
 let pinned=Codec::bundled().map_err(|_|bad())?;let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let mut bytes=0usize;
 for packet in packets{if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}cursor=packet.sequence;native(codec,packet)?;bytes=bytes.checked_add(packet.body.len()).filter(|v|*v<=32*1024*1024).ok_or_else(bad)?;}
 cursor=packets[0].sequence-1;let mut signed=None;let mut now=0;let mut first_event=None;let mut end=None;let mut selected_state=None;let mut bags=BTreeMap::new();let mut assets=None;let mut observed_role=None;let mut bag_at=0;let mut assets_at=0;
 for(read,command)in reads.iter().zip(commands.iter().copied()){
  let values=if command==16605{json!({"bid_list":[{"bid":BID}]})}else{json!({})};
  if read.command!=command||read.floor!=cursor||read.through<=cursor||read.body!=codec.encode(command,&values).map_err(|_|bad())?||codec.schema.send.get(&command.to_string())!=pinned.schema.send.get(&command.to_string()){return Err(bad());}
  let outbound_signature=outbound(codec,command,&read.wire,&read.body)?;
  if let Some((index,time))=outbound_signature{if signed.is_some_and(|old:u32|old.checked_add(1)!=Some(index))||now>0&&(time<now||!(reads.len()==15&&command==1199)&&u64::from(time)>=u64::from(now)+9){return Err(bad());}signed=Some(index);}
  let window=packets.iter().filter(|p|cursor<p.sequence&&p.sequence<=read.through).collect::<Vec<_>>();if window.len()!=usize::try_from(read.through-cursor).map_err(|_|bad())?{return Err(bad());}
  let expected=if command==10300{vec![10301,10302]}else{vec![command]};
  for required in expected{if window.iter().filter(|p|p.command==required).count()!=1{return Err(bad());}}
  for packet in &window{if matches!(packet.command,1199|16601|16605|30111|30112|10301|10302|10500..=10505){let allowed=packet.command==command||command==10300&&matches!(packet.command,10301|10302)||command==10500&&packet.command==10504||command==10501&&packet.command==10505;if !allowed{return Err(bad());}}}
  let one=|c|window.iter().find(|p|p.command==c).and_then(|p|p.data.clone()).ok_or_else(bad);
  match command{
   1199=>{let time=n(&one(1199)?,"time")?;if time==0||time<now||now>0&&crate::spending::server_day(i64::from(time)).ok()!=crate::spending::server_day(i64::from(now)).ok(){return Err(bad());}
    // New exact15-read transcripts refresh an aged sample. Bind1199 to its
    // unique actual reply and six-second query window; old13 and every other
    // command keep their original nine-second signature limits.
    if reads.len()==15 {let(_,sent)=outbound_signature.ok_or_else(bad)?;if u64::from(sent)>u64::from(time)+1||u64::from(time)>u64::from(sent)+6||now>0&&crate::spending::server_day(i64::from(sent)).ok()!=crate::spending::server_day(i64::from(now)).ok(){return Err(bad());}}
    now=time;},
   16601=>{let event=catalog(&one(command)?)?.ok_or_else(bad)?;if first_event.as_ref().is_some_and(|old|!event_same(old,&event)){return Err(bad());}first_event=Some(event);},
   16605=>{let fresh=deadline(&one(command)?,now)?;if end.is_some_and(|old|old!=fresh){return Err(bad());}end=Some(fresh);},
   30111=>{let fresh=state(&one(command)?)?;if fresh["end_time"]==0{return Err(bad());}if selected_state.as_ref().is_some_and(|old:&Value|old["cnt"]!=fresh["cnt"]||old["list"]!=fresh["list"]){return Err(bad());}selected_state=Some(fresh);},
   10500..=10503=>{let page=window.into_iter().filter(|p|p.command==command||command==10500&&p.command==10504||command==10501&&p.command==10505).cloned().collect::<Vec<_>>();if bag_at==0{bag_at=read.floor;}bags.insert(command,Bag::observe(codec,command,&page)?);},
   10300=>{let r=one(10301)?;if n(&r,"rid")?!=role.rid||r["srv_id"]!=role.server_id||r["name"]!=role.name{return Err(bad());}observed_role=Some(r);assets=Some(one(10302)?);assets_at=window.iter().find(|p|p.command==10302).ok_or_else(bad)?.sequence;},
   _=>return Err(bad()),
  }cursor=read.through;
 }
 if packets.last().map(|p|p.sequence)!=Some(cursor)||packets.iter().any(|p|matches!(p.command,10102|10310)| (matches!(p.command,10510..=10512)&&p.sequence>bag_at)|(p.command==10305&&p.sequence>assets_at)){return Err(bad());}
 let snapshot=Snapshot{event:first_event.ok_or_else(bad)?,end:end.ok_or_else(bad)?,state:selected_state.ok_or_else(bad)?,bags,assets:assets.ok_or_else(bad)?,role:observed_role.ok_or_else(bad)?,holiday:holiday_prefix.to_vec(),now,cursor};
 if snapshot.role["lev"]!=snapshot.assets["lev"]||snapshot.holiday.last().is_none_or(|p|p.sequence>cursor){return Err(bad());}snapshot.balances(&Rules::bundled()?)?;Ok(snapshot)
}
fn item_transition(before:&BTreeMap<u16,Bag>,after:&BTreeMap<u16,Bag>,awards:&BTreeMap<u32,u64>)->Result<()> {
 let mut gains=BTreeMap::<u32,u64>::new();
 for(command,old)in before{
  let new=after.get(command).ok_or_else(bad)?;if old.volume!=new.volume||old.open_times!=new.open_times||old.command!=new.command{return Err(bad());}
  for(id,row)in &old.items{let next=new.items.get(id).ok_or_else(bad)?;let quantity=n(next,"quantity")?;let prior=n(row,"quantity")?;
   if quantity<prior{return Err(bad());}let mut expected=row.clone();expected["quantity"]=json!(quantity);if next!=&expected{return Err(bad());}
   if quantity>prior{let sum=gains.entry(n(row,"base_id")?).or_default();*sum=sum.checked_add(u64::from(quantity-prior)).ok_or_else(bad)?;}
  }
  for(id,row)in &new.items{if !old.items.contains_key(id){let quantity=n(row,"quantity")?;if quantity==0{return Err(bad());}
   let sum=gains.entry(n(row,"base_id")?).or_default();*sum=sum.checked_add(u64::from(quantity)).ok_or_else(bad)?;}}
 }
 for(bid,gain)in gains{if awards.get(&bid).is_none_or(|expected|gain>*expected){return Err(bad());}}Ok(())
}
pub(crate) fn confirmed(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet])->Result<Value>{
 let rules=Rules::bundled()?;let accepted=n(native(codec,ack)?,"code")?;
 if ack.command!=30112||accepted!=1||before.state["cnt"]!=0||!rows(&before.state,"list")?.is_empty()
  ||after.state["cnt"]!=1||rows(&after.state,"list")?.len()!=1||after.state["end_time"]==0
  ||before.role!=after.role||!event_same(&before.event,&after.event)||before.end!=plan.end||after.end!=plan.end
  ||n(&before.event,"camp_id")?!=plan.camp||before.now>after.now||after.now>=plan.end
  ||crate::spending::server_day(i64::from(before.now)).ok()!=crate::spending::server_day(i64::from(after.now)).ok()
  ||!after.holiday.starts_with(&before.holiday){return Err(bad());}
 let slot=n(&rows(&after.state,"list")?[0],"id")?;let awards=rules.rewards(plan.camp,slot)?;
 let old=before.balances(&rules)?;let new=after.balances(&rules)?;let ids=old.keys().chain(new.keys()).chain(awards.keys()).copied().collect::<BTreeSet<_>>();
 for id in ids{if old.get(&id).copied().unwrap_or(0).checked_add(awards.get(&id).copied().unwrap_or(0))!=Some(new.get(&id).copied().unwrap_or(0)){return Err(bad());}}
 // Free means every native asset and holiday balance is unchanged except the
 // exact configured reward. No wallet/net-only "no spend observed" shortcut.
 for(key,value)in before.assets.as_object().ok_or_else(bad)?{
  let award=rules.asset_labels.iter().find(|(_,label)|label.as_str()==key).and_then(|(bid,_)|awards.get(bid)).copied().unwrap_or(0);
  if value.as_u64().ok_or_else(bad)?.checked_add(award)!=after.assets.get(key).and_then(Value::as_u64){return Err(bad());}
 }
 if holiday(codec,&before.holiday)?!=holiday(codec,&after.holiday)?{return Err(bad());}item_transition(&before.bags,&after.bags,&awards)?;
 replay_delivery(codec,before,after,ack,history,&awards,&rules)?;
 Ok(json!({"kind":"pyramid-first-free-native","draws":1,"campId":plan.camp,"endTime":plan.end,"slot":slot,"rewards":awards,
  "goldSpent":0,"redGoldSpent":0,"diamondSpent":0,"ticketSpent":0,"allLootVerified":true,"before":before,"after":after,"grantsReplay":false}))
}
fn update_row(codec:&Codec,command:u16,value:&Value)->Result<Value>{
 let fields=&codec.schema.recv.get(&command.to_string()).ok_or_else(bad)?.iter().find(|f|f.name=="item_list").ok_or_else(bad)?.fields;
 let mut row=serde_json::Map::new();for field in fields{row.insert(field.name.clone(),value.get(&field.name).ok_or_else(bad)?.clone());}
 for(key,value)in value.as_object().ok_or_else(bad)?{if key=="storage"||row.contains_key(key){continue;}if !matches!(key.as_str(),"gemstones"|"holy_eqm_attr")||value.as_array().is_none_or(|v|!v.is_empty()){return Err(bad());}}
 Ok(Value::Object(row))
}
fn replay_delivery(codec:&Codec,before:&Snapshot,after:&Snapshot,ack:&Packet,history:&[Packet],awards:&BTreeMap<u32,u64>,rules:&Rules)->Result<()>{
 if history.is_empty()||history.len()>8192{return Err(bad());}let mut cursor=before.cursor;let mut acknowledgements=0;let mut wallet=before.assets.clone();let mut bags=before.bags.clone();let mut gains=BTreeMap::<u32,u64>::new();
 let mut observe_gain=|bid:u32,amount:u64|->Result<()>{let current=gains.entry(bid).or_default();*current=current.checked_add(amount).ok_or_else(bad)?;if *current>awards.get(&bid).copied().unwrap_or(0){return Err(bad());}Ok(())};
 for packet in history{
  if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}cursor=packet.sequence;let value=native(codec,packet)?;
  if packet.command==30112{acknowledgements+=1;if packet.sequence!=ack.sequence||packet.body!=ack.body{return Err(bad());}}
  match packet.command{
   10301=>if value!=&after.role{return Err(bad());},
   10302|10305=>{
    let updates:Vec<(String,Value)>=if packet.command==10302{value.as_object().ok_or_else(bad)?.iter().map(|(k,v)|(k.clone(),v.clone())).collect()}else{
     let mut ids=BTreeSet::new();rows(value,"assets")?.iter().map(|row|{let id=n(row,"label")?;if !ids.insert(id){return Err(bad());}Ok((rules.asset_labels.get(&id).ok_or_else(bad)?.clone(),row["val"].clone()))}).collect::<Result<_>>()?
    };
    for(key,next)in updates{let old=wallet.get(&key).and_then(Value::as_u64).ok_or_else(bad)?;let count=next.as_u64().ok_or_else(bad)?;if count<old{return Err(bad());}
     if count>old{let bid=*rules.asset_labels.iter().find(|(_,label)|**label==key).ok_or_else(bad)?.0;observe_gain(bid,count-old)?;}wallet[&key]=next;}
   },
   10350|10351=>{let old=holiday(codec,&before.holiday)?;let mut ids=BTreeSet::new();for row in rows(value,"holiday_assets")?{let id=n(row,"id")?;if !ids.insert(id)||old.get(&id).copied().unwrap_or(0)!=n(row,"val")?{return Err(bad());}}},
   10510|10512=>{let mut ids=BTreeSet::new();for row in rows(value,"item_list")?{
    let command=match n(row,"storage")?{1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())};let id=n(row,"id")?;if id==0||!ids.insert((command,id)){return Err(bad());}
    let next=update_row(codec,command,row)?;let bag=bags.get_mut(&command).ok_or_else(bad)?;
    if let Some(old)=bag.items.get(&id){let old_count=n(old,"quantity")?;let next_count=n(&next,"quantity")?;if next_count<old_count{return Err(bad());}let mut expected=old.clone();expected["quantity"]=json!(next_count);if expected!=next{return Err(bad());}observe_gain(n(old,"base_id")?,u64::from(next_count-old_count))?;}
    else{if packet.command!=10510||n(&next,"quantity")?==0{return Err(bad());}observe_gain(n(&next,"base_id")?,u64::from(n(&next,"quantity")?))?;}bag.items.insert(id,next);
   }},
   10511=>return Err(bad()),
   30111=>{let current=state(value)?;if current["cnt"]!=after.state["cnt"]||current["list"]!=after.state["list"]||current["end_time"]==0{return Err(bad());}},
   16601=>if catalog(value)?.is_none_or(|event|!event_same(&event,&after.event)){return Err(bad());},
   16605=>if deadline(value,after.now)?!=after.end{return Err(bad());},
   10102|10310=>return Err(bad()),
   _=>{},
  }
 }
 if cursor!=after.cursor||acknowledgements!=1||wallet!=after.assets{return Err(bad());}
 // A final independently requested full page may be the first delivery notice;
 // reconcile its remaining gains after preserving every intermediate push.
 for(command,old_bag)in &bags{let new=after.bags.get(command).ok_or_else(bad)?;if old_bag.volume!=new.volume||old_bag.open_times!=new.open_times{return Err(bad());}
  for(id,old)in &old_bag.items{let next=new.items.get(id).ok_or_else(bad)?;let count=n(next,"quantity")?;let prior=n(old,"quantity")?;if count<prior{return Err(bad());}let mut expected=old.clone();expected["quantity"]=json!(count);if next!=&expected{return Err(bad());}observe_gain(n(old,"base_id")?,u64::from(count-prior))?;}
  for(id,row)in &new.items{if !old_bag.items.contains_key(id){observe_gain(n(row,"base_id")?,u64::from(n(row,"quantity")?))?;}}
 }
 for(bid,expected)in awards{if gains.get(bid).copied().unwrap_or(0)!=*expected{return Err(bad());}}Ok(())
}

#[cfg(test)]
#[path="pyramid_domain_tests.rs"]
mod tests;
