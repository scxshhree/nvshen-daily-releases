//! Current endless2 wrapper: participation, one complete encounter, or resume.
use crate::{codec::Codec,login::gateway::Role,transport::Packet};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::collections::{BTreeMap,BTreeSet};
pub(crate) use crate::login::service::endless2_service::DailyEndlessFacts;
pub(crate) use crate::usegift::{Read,outbound};
type Result<T>=std::result::Result<T,String>;
fn bad()->String{"無盡試煉原生状态、进度或结算未确认".into()}
pub(crate) fn n(v:&Value,k:&str)->Result<u32>{v.get(k).and_then(Value::as_u64).and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)}
fn arr<'a>(v:&'a Value,k:&str)->Result<&'a Vec<Value>>{v.get(k).and_then(Value::as_array).ok_or_else(bad)}
pub(crate) fn native<'a>(codec:&Codec,p:&'a Packet)->Result<&'a Value>{let bundled=Codec::bundled().map_err(|_|bad())?;
 if codec.schema.recv.get(&p.command.to_string())!=bundled.schema.recv.get(&p.command.to_string()){return Err(bad());}
 crate::economic_resources::complete_native_packet(codec,p).map_err(|_|bad())}
// CPython3.9 int semantics needed by wrapper int+clamp. The retained raw
// option remains untouched; only its bounded operational value saturates.
fn python_int(v:&Value)->Result<i64>{match v{
 Value::Bool(v)=>Ok(i64::from(*v)),
 Value::Number(n)=>n.as_i64().or_else(||n.as_u64().map(|n|n.min(i64::MAX as u64)as i64)).or_else(||n.as_f64().filter(|v|v.is_finite()).map(|v|v.trunc()as i64)).ok_or_else(bad),
 Value::String(v)=>{
  let text=v.trim();let(negative,text)=if let Some(s)=text.strip_prefix('-'){(true,s)}else{(false,text.strip_prefix('+').unwrap_or(text))};
  if text.is_empty(){return Err(bad());}let mut total=0u64;let mut previous_digit=false;
  let ranges:&[(u32,u32)]=&[(0x30,0x39), (0x660,0x669), (0x6F0,0x6F9), (0x7C0,0x7C9), (0x966,0x96F), (0x9E6,0x9EF), (0xA66,0xA6F), (0xAE6,0xAEF), (0xB66,0xB6F), (0xBE6,0xBEF), (0xC66,0xC6F), (0xCE6,0xCEF), (0xD66,0xD6F), (0xDE6,0xDEF), (0xE50,0xE59), (0xED0,0xED9), (0xF20,0xF29), (0x1040,0x1049), (0x1090,0x1099), (0x17E0,0x17E9), (0x1810,0x1819), (0x1946,0x194F), (0x19D0,0x19D9), (0x1A80,0x1A89), (0x1A90,0x1A99), (0x1B50,0x1B59), (0x1BB0,0x1BB9), (0x1C40,0x1C49), (0x1C50,0x1C59), (0xA620,0xA629), (0xA8D0,0xA8D9), (0xA900,0xA909), (0xA9D0,0xA9D9), (0xA9F0,0xA9F9), (0xAA50,0xAA59), (0xABF0,0xABF9), (0xFF10,0xFF19), (0x104A0,0x104A9), (0x10D30,0x10D39), (0x11066,0x1106F), (0x110F0,0x110F9), (0x11136,0x1113F), (0x111D0,0x111D9), (0x112F0,0x112F9), (0x11450,0x11459), (0x114D0,0x114D9), (0x11650,0x11659), (0x116C0,0x116C9), (0x11730,0x11739), (0x118E0,0x118E9), (0x11950,0x11959), (0x11C50,0x11C59), (0x11D50,0x11D59), (0x11DA0,0x11DA9), (0x16A60,0x16A69), (0x16B50,0x16B59), (0x1D7CE,0x1D7FF), (0x1E140,0x1E149), (0x1E2F0,0x1E2F9), (0x1E950,0x1E959), (0x1FBF0,0x1FBF9)];
  for ch in text.chars(){if ch=='_'{if !previous_digit{return Err(bad());}previous_digit=false;continue;}
   let cp=u32::from(ch);let digit=ranges.iter().find(|(start,end)|(*start..=*end).contains(&cp)).map(|(start,_)|(cp-start)%10).ok_or_else(bad)?;
   total=total.saturating_mul(10).saturating_add(u64::from(digit));previous_digit=true;
  }
  if !previous_digit{return Err(bad());}if negative{Ok(if total>=1u64<<63{i64::MIN}else{-(total as i64)})}else{Ok(total.min(i64::MAX as u64)as i64)}
 },_=>Err(bad())}}

fn original_fields(saved:&Value)->Result<serde_json::Map<String,Value>>{let empty=match saved{Value::Null=>true,Value::Bool(value)=>!*value,Value::Number(value)=>value.as_f64()==Some(0.0),Value::String(value)=>value.is_empty(),Value::Array(value)=>value.is_empty(),Value::Object(_)=>false};if empty{Ok(serde_json::Map::new())}else{saved.as_object().cloned().ok_or_else(bad)}}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum Mode{Daily,Full,Resume}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Options{saved:Value,derived:Option<Value>,pub(crate) dry:bool,pub(crate) mode:Mode,pub(crate) formation:i64,pub(crate) want:i64,pub(crate) wait:u16,pub(crate) speed:u8}
impl Options{
 pub(crate) fn parse(saved:Option<&Value>)->Result<Self>{Self::replay(saved.unwrap_or(&Value::Null),None)}
 pub(crate) fn replay(saved:&Value,derived:Option<&Value>)->Result<Self>{let mut effective=original_fields(saved)?;
  if let Some(derived)=derived{effective.insert("daily_only".into(),json!(true));effective.insert("resume_only".into(),json!(false));if derived.as_object()!=Some(&effective){return Err(bad());}}
  let flag=|key:&str,default:bool|effective.get(key).map_or(Ok(default),|v|v.as_bool().ok_or_else(bad));
  let dry=flag("dry_run",false)?;let resume=flag("resume_only",false)?;let daily=flag("daily_only",true)?;
  let formation=effective.get("formation").map_or(Ok(1),python_int)?;let want=effective.get("want").map_or(Ok(5),python_int)?;
  if !resume&&(!daily||dry)&&(!(1..=6).contains(&formation)||!(1..=5).contains(&want)){return Err(bad());}
  let mode=if daily&&!dry&&!resume{Mode::Daily}else if resume{Mode::Resume}else{Mode::Full};
  let wait=if !dry&&mode!=Mode::Daily{effective.get("wait_seconds").map_or(Ok(180),python_int)?.clamp(1,7200)as u16}else{180};
  let speed=effective.get("battle_speed").map_or(3,|v|python_int(v).map_or(1,|v|v.clamp(1,3)))as u8;
  Ok(Self{saved:saved.clone(),derived:derived.cloned(),dry,mode,formation,want,wait,speed})}
 pub(crate) fn complete_daily(saved:&Value)->Result<Self>{let mut derived=Value::Object(original_fields(saved)?);derived["daily_only"]=json!(true);derived["resume_only"]=json!(false);Self::replay(saved,Some(&derived))}
 pub(crate) fn saved(&self)->&Value{&self.saved}pub(crate) fn derived(&self)->Option<&Value>{self.derived.as_ref()}
 pub(crate) fn writes(&self)->bool{!self.dry}
 pub(crate) fn check_selection(&self)->Result<()>{if self.mode!=Mode::Resume&&(!(1..=6).contains(&self.formation)||!(1..=5).contains(&self.want)){return Err(bad());}Ok(())}
 pub(crate) fn lifetime(&self)->u16{if self.mode==Mode::Daily||self.dry{90}else{self.wait.saturating_add(90)}}
}
#[derive(Clone)]pub(crate) struct Rules(Value);
impl Rules{
 pub(crate) fn bundled()->Result<Self>{let value:Value=serde_json::from_str(include_str!("../../../data/endless2-native-rules.json")).map_err(|_|bad())?;
  if value["formations"].as_object().is_none_or(|v|v.len()!=12)||value["speeds"].as_object().is_none_or(|v|v.len()!=3)||value["partnerCamps"].as_object().is_none_or(|v|v.is_empty())||value["dailyOverlay"]!=json!({"daily_only":true,"resume_only":false}){return Err(bad());}Ok(Self(value))}
 fn slots(&self,id:u32)->Result<u32>{n(self.0["formations"].get(id.to_string()).ok_or_else(bad)?,"slots")}
 fn camp(&self,id:u32)->Option<u64>{self.0["partnerCamps"][id.to_string()].as_u64()}
 pub(crate) fn speed(&self,role:&Value,requested:u8)->Result<u8>{let lev=n(role,"lev")?;let vip=n(role,"vip_lev")?;let mut result=1;for speed in 1..=requested{let rule=&self.0["speeds"][speed.to_string()];if lev>=n(rule,"level")?||vip>=n(rule,"vip")?{result=speed;}}Ok(result)}
}
pub(crate) fn daily_finish(value:&Value)->Result<u32>{let targets=arr(value,"quest_list")?.iter().filter(|r|r["id"]==90018).collect::<Vec<_>>();if targets.len()!=1{return Err(bad());}let finish=n(targets[0],"finish")?;if finish>2{return Err(bad());}Ok(finish)}
pub(crate) fn combat_status(value:&Value)->Result<u32>{let result=n(value,"type")?;if n(value,"combat_type")?!=11||result>1{return Err(bad());}Ok(result)}
pub(crate) fn selected(value:&Value)->Result<Option<u32>>{let select=n(value,"select_type")?;for key in ["type","next_type","next_time","current_round","max_round","day_pass_round","new_current_round","new_max_round","new_day_pass_round"]{n(value,key)?;}Ok((1..=4).contains(&select).then_some(select))}
pub(crate) fn saved_team(form:&Value,rid:u32,server:&str,select:u32)->Result<Vec<Value>>{let rules=Rules::bundled()?;if rid==0||server.is_empty()||n(form,"type")?!=33+select{return Err(bad());}let slots=rules.slots(n(form,"formation_type")?)?;if ![5,6].contains(&slots){return Err(bad());}n(form,"hallows_id")?;
 let rows=arr(form,"pos_info")?;if rows.len()>slots as usize{return Err(bad());}let mut ids=BTreeSet::new();let mut positions=BTreeSet::new();let mut result=Vec::new();for row in rows{let id=n(row,"id")?;let pos=n(row,"pos")?;if id==0||pos==0||pos>slots||!ids.insert(id)||!positions.insert(pos){return Err(bad());}result.push(json!({"pos":pos,"id":id,"owner_id":rid,"owner_srv_id":server}));}
 if rows.is_empty()&&slots==6{return Err("無盡試煉尚未保存六人阵容，未自动更换阵容".into());}Ok(result)}
fn fallback_team(value:&Value,rid:u32,server:&str,select:u32,want:i64,preview:bool)->Result<Vec<Value>>{let rules=Rules::bundled()?;let mut ids=BTreeSet::new();let mut rows=Vec::new();for row in arr(value,"partners")?{let id=n(row,"partner_id")?;let bid=n(row,"bid")?;if row.get("power").is_some(){n(row,"power")?;}if id==0||bid==0||!ids.insert(id){return Err(bad());}rows.push(row);}
 if !preview{let mut first=BTreeSet::new();rows.retain(|row|first.insert(row["bid"].as_u64().unwrap_or(0)));if select==4{rows.sort_by_key(|row|rules.camp(row["bid"].as_u64().unwrap_or(0)as u32).unwrap_or(0));}}
 rows.sort_by_key(|r|std::cmp::Reverse(r["power"].as_u64().unwrap_or(0)));let mut seen=BTreeSet::new();let pool=rows.into_iter().filter(|r|{let bid=r["bid"].as_u64().unwrap_or(0)as u32;rules.camp(bid).is_some_and(|camp|if select==4{camp==4||camp==5}else{camp==u64::from(select)})&&seen.insert(bid)}).take(want as usize).enumerate().map(|(i,row)|json!({"pos":i+1,"id":row["partner_id"],"owner_id":rid,"owner_srv_id":server})).collect::<Vec<_>>();if pool.is_empty(){return Err("没有阵营匹配且基础ID不同的伙伴".into());}Ok(pool)}
// Lua BackpackController binds10500/1/2/3 to storage1/3/4/5.
fn bag_push(codec:&Codec,value:&Value)->Result<(u16,Value)>{
 let mut object=value.as_object().cloned().ok_or_else(bad)?;
 let storage=object.remove("storage").and_then(|v|v.as_u64()).ok_or_else(bad)?;
 let command=match storage{1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())};
 if command!=10501{for field in ["gemstones","holy_eqm_attr"]{if object.remove(field).and_then(|v|v.as_array().cloned()).is_none_or(|v|!v.is_empty()){return Err(bad());}}}
 let item=Value::Object(object);let fields=&codec.schema.recv.get(&command.to_string()).ok_or_else(bad)?.iter().find(|f|f.name=="item_list"&&f.kind=="array").ok_or_else(bad)?.fields;
 crate::codec::encode_fields(fields,&item,0).map_err(|_|bad())?;
 if n(&item,"id")?==0||n(&item,"base_id")?==0||n(&item,"quantity")?==0{return Err(bad());}Ok((command,item))
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]#[serde(deny_unknown_fields)]
pub(crate) struct Bag{volume:u32,open_times:u32,items:BTreeMap<u32,Value>}
impl Bag{fn observe(codec:&Codec,command:u16,packets:&[Packet])->Result<Self>{let mut header=None;let mut items=BTreeMap::new();let mut supplements=BTreeSet::new();for p in packets{let value=native(codec,p)?;if p.command==command{if header.is_some(){return Err(bad());}header=Some((n(value,"volume")?,n(value,"open_times")?));}else if !matches!((command,p.command),(10500,10504)|(10501,10505))||header.is_none()||!supplements.insert(p.body.to_vec()){return Err(bad());}let mut local=BTreeSet::new();for row in arr(value,"item_list")?{let id=n(row,"id")?;if id==0||n(row,"base_id")?==0||!local.insert(id)||items.get(&id).is_some_and(|old|old!=row){return Err(bad());}n(row,"quantity")?;items.entry(id).or_insert_with(||row.clone());}}
 let(volume,open_times)=header.ok_or_else(bad)?;Ok(Self{volume,open_times,items})}
 fn totals(&self)->Result<BTreeMap<u32,u64>>{let mut out=BTreeMap::<u32,u64>::new();for row in self.items.values(){let total=out.entry(n(row,"base_id")?).or_default();*total=total.checked_add(u64::from(n(row,"quantity")?)).ok_or_else(bad)?;}out.retain(|_,v|*v>0);Ok(out)}}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot{pub(crate) daily:Option<Value>,pub(crate) status:Option<Value>,pub(crate) state:Option<Value>,pub(crate) form:Option<Value>,pub(crate) partners:Option<Value>,pub(crate) partner_command:Option<u16>,pub(crate) role:Value,pub(crate) assets:Value,bags:BTreeMap<u16,Bag>,pub(crate) now:u32}
#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq,Eq)]#[serde(deny_unknown_fields)]pub(crate) struct Progress{pub(crate) completed:u32}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]#[serde(deny_unknown_fields)]
pub(crate) struct Plan{pub(crate) phase:Mode,pub(crate) body:Value,pub(crate) cost:u32,pub(crate) progress:Progress,pub(crate) speed:u8}
impl Plan{pub(crate) fn command(&self)->u16{23901}pub(crate) fn values(&self)->Value{self.body.clone()}pub(crate) fn category(&self)->&'static str{"other"}pub(crate) fn clock_valid(&self,_:i64)->bool{self.cost==0}
 pub(crate) fn allowed(&self,before:&Snapshot,options:&Options)->Result<()>{if before.plan(options,&self.progress)?.as_ref()!=Some(self){return Err(bad());}Ok(())}}
impl Snapshot{
 pub(crate) fn evidence(&self)->Value{json!(self)}pub(crate) fn balance(&self,_:&Plan)->Result<u32>{n(&self.assets,"gold")}
 pub(crate) fn preview(&self,options:&Options)->Result<()>{if !options.dry{return Err(bad());}if options.mode==Mode::Resume{return Ok(());}options.check_selection()?;let state=self.state.as_ref().ok_or_else(bad)?;let Some(select)=selected(state)?else{return Err("当前轮换未开放，未发起挑战".into());};let rid=n(&self.role,"rid")?;let server=self.role["srv_id"].as_str().ok_or_else(bad)?;let team=saved_team(self.form.as_ref().ok_or_else(bad)?,rid,server,select)?;if team.is_empty(){fallback_team(self.partners.as_ref().ok_or_else(bad)?,rid,server,select,options.want,true)?;}Ok(())}
 pub(crate) fn plan(&self,options:&Options,progress:&Progress)->Result<Option<Plan>>{if !options.writes()||progress.completed>0{return Ok(None);}let rid=n(&self.role,"rid")?;let server=self.role["srv_id"].as_str().filter(|s|!s.is_empty()).ok_or_else(bad)?;
  if options.mode==Mode::Daily&&daily_finish(self.daily.as_ref().ok_or_else(bad)?)?>0{return Ok(None);}options.check_selection()?;let status=combat_status(self.status.as_ref().ok_or_else(bad)?)?;
  if options.mode==Mode::Resume{return if status==1{Ok(Some(Plan{phase:Mode::Resume,body:json!({}),cost:0,progress:progress.clone(),speed:Rules::bundled()?.speed(&self.role,options.speed)?}))}else{Err("未确认已有無盡試煉战斗，未发起新挑战".into())};}
  if status!=0{return Err("已有無盡試煉由服务端进行，未重复挑战".into());}let state=self.state.as_ref().ok_or_else(bad)?;let Some(select)=selected(state)?else{return Ok(None);};let form=self.form.as_ref().ok_or_else(bad)?;let mut team=saved_team(form,rid,server,select)?;let(formation,hallows)=if team.is_empty(){team=fallback_team(self.partners.as_ref().ok_or_else(bad)?,rid,server,select,options.want,false)?;(options.formation as u32,0)}else{(n(form,"formation_type")?,n(form,"hallows_id")?)};
  Ok(Some(Plan{phase:options.mode,body:json!({"type":select,"formation_type":formation,"pos_info":team,"hallows_id":hallows}),cost:0,progress:progress.clone(),speed:Rules::bundled()?.speed(&self.role,options.speed)?}))}
}
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)>{if packets.is_empty()||packets.len()>16384||reads.len()<7||reads.len()>15{return Err(bad());}let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let mut bytes=0usize;for p in packets{if cursor.checked_add(1)!=Some(p.sequence){return Err(bad());}native(codec,p)?;cursor=p.sequence;bytes=bytes.checked_add(p.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or_else(bad)?;}
 let commands=reads.iter().map(|r|r.command).collect::<Vec<_>>();if commands.first()!=Some(&1199){return Err(bad());}
 // Preserve historical exact layouts; new reads split the same material set
 // with two recorded native clocks. The signed-read bound below stays9s.
 let suffix=if commands.len()>=9&&commands[commands.len()-8..]==[1199,10500,10501,1199,10502,10503,10300,1199]{8}
 else if commands.len()<=13&&commands[commands.len()-6..]==[10500,10501,10502,10503,10300,1199]{6}else{return Err(bad());};
 let prefix=&commands[1..commands.len()-suffix];let mut stage=0;for command in prefix{let next=match *command{10400=>1,20060=>2,23900=>3,11211=>4,11025=>5,11000=>6,_=>return Err(bad())};if next<=stage{return Err(bad());}stage=next;}
 let mut out=Snapshot{daily:None,status:None,state:None,form:None,partners:None,partner_command:None,role:Value::Null,assets:Value::Null,bags:BTreeMap::new(),now:0};cursor=packets[0].sequence-1;let mut signed=None;
 for read in reads{
  if read.floor>cursor && read.command==1199 && out.now>0 && out.partners.is_none() {
   // The server may push a partner refresh during a clock wait. Keep its
   // native sequence, outside the read interval. No roster may depend on it.
   let mut next=cursor;
   for packet in packets.iter().filter(|p|p.sequence>cursor && p.sequence<=read.floor){
    if packet.command!=11007 {return Err("无尽查询之间出现其他状态变更".into());}
    arr(native(codec,packet)?,"ref_partners")?;
    next=packet.sequence;
   }
   cursor=next;
  }
  if read.floor!=cursor||read.through<=cursor{return Err("无尽查询区间不连续".into());}let values=match read.command{20060=>json!({"combat_type":11}),11211=>json!({"type":33+selected(out.state.as_ref().ok_or_else(bad)?)?.ok_or_else(bad)?}),_=>json!({})};if read.body!=codec.encode(read.command,&values).map_err(|_|bad())?{return Err(bad());}
  if let Some((index,time))=outbound(codec,read.command,&read.wire,&read.body)?{if signed.is_some_and(|previous:u32|previous.checked_add(1)!=Some(index))||out.now>0&&(time<out.now||time>=out.now.checked_add(9).ok_or_else(bad)?){return Err(bad());}signed=Some(index);}
  let rows=packets.iter().filter(|p|p.sequence>cursor&&p.sequence<=read.through).cloned().collect::<Vec<_>>();if rows.last().map(|p|p.sequence)!=Some(read.through){return Err(bad());}let related=|c|match read.command{10300=>matches!(c,10301|10302),10500=>matches!(c,10500|10504),10501=>matches!(c,10501|10505),_=>c==read.command};
  if rows.iter().any(|p|matches!(p.command,1199|10400|20060|23900|11211|11000|11025|10500..=10505|10301|10302)&&!related(p.command)||matches!(p.command,10102|10310)){return Err(bad());}let selected_rows=rows.iter().filter(|p|related(p.command)).cloned().collect::<Vec<_>>();
  match read.command{10500..=10503=>{out.bags.insert(read.command,Bag::observe(codec,read.command,&selected_rows).map_err(|_|format!("无尽背包 {} 读取不完整",read.command))?);},10300=>{if selected_rows.len()!=2{return Err(bad());}for p in selected_rows{let v=native(codec,&p)?;if p.command==10301{if !crate::login::gateway::valid_role_base(v)||v["rid"]!=role.rid||v["srv_id"]!=role.server_id||v["name"]!=role.name{return Err(bad());}out.role=v.clone();}else{if !crate::login::gateway::valid_assets(v){return Err(bad());}out.assets=v.clone();}}},_=>{if selected_rows.len()!=1{return Err(bad());}let v=native(codec,&selected_rows[0])?.clone();match read.command{1199=>{let now=n(&v,"time")?;if now<out.now{return Err(bad());}out.now=now;},10400=>{daily_finish(&v)?;out.daily=Some(v);},20060=>{combat_status(&v)?;out.status=Some(v);},23900=>{selected(&v)?;out.state=Some(v);},11211=>{saved_team(&v,role.rid,&role.server_id,selected(out.state.as_ref().ok_or_else(bad)?)?.ok_or_else(bad)?)?;out.form=Some(v);},11025|11000=>{if out.partners.as_ref().is_some_and(|old|old["partners"].as_array().is_none_or(|r|!r.is_empty())){return Err(bad());}arr(&v,"partners")?;out.partners=Some(v);out.partner_command=Some(read.command);},_=>return Err(bad())}}}cursor=read.through;}
 if out.now==0||cursor!=packets.last().ok_or_else(bad)?.sequence||out.role.is_null()||out.assets.is_null()||out.bags.len()!=4{return Err(bad());}
 let asset_anchor=packets.iter().find(|p|p.command==10302).ok_or_else(bad)?.sequence;if packets.iter().any(|p|p.command==10305&&p.sequence>asset_anchor||matches!(p.command,10510..=10512)&&out.bags.keys().any(|c|packets.iter().find(|b|b.command==*c).is_some_and(|b|p.sequence>b.sequence))){return Err(bad());}Ok((out.clone(),out.now))}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]#[serde(deny_unknown_fields)]
pub(crate) struct ControlWire{pub(crate) trigger:u64,pub(crate) trigger_command:u16,pub(crate) trigger_body:Vec<u8>,pub(crate) trigger_data:Value,pub(crate) clock_sequence:u64,pub(crate) clock_body:Vec<u8>,pub(crate) clock_data:Value,pub(crate) command:u16,pub(crate) values:Value,pub(crate) floor:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>,pub(crate) written:bool,pub(crate) read:Option<Read>}
#[path="endless2_settlement.rs"]mod settlement;
pub(crate) use settlement::{BattleReplay,ControlRequest,delivered,first_buff,validate_control};
#[cfg(test)]#[path="endless2_domain_tests.rs"]mod tests;

#[cfg(test)]#[path="endless2_review_tests.rs"]mod review_tests;

#[cfg(test)]#[path="endless2_combination_domain_tests.rs"]mod combination;

#[cfg(test)]#[path="endless2_c1_c2_domain_tests.rs"]mod c1_c2;

// select_type identifies the rotation. type is zero until the first choice.
fn same_rotation(old:&Value,new:&Value,activated:bool)->bool {
    old["select_type"]==new["select_type"] && (old["type"]==new["type"]
        || activated && old["type"]==0 && new["type"]==old["select_type"]
            && old["select_type"].as_u64().is_some_and(|id|(1..=4).contains(&id)))
}

/// A credited daily participation is distinct from a full battle settlement.
/// A reconnect cannot supply the original buff response or battle history.
pub(crate) fn recheck_participation(before:&Snapshot,after:&Snapshot)->Result<Value> {
    recheck_daily_result(before,after,false)
}

fn objective(snapshot:&Snapshot,id:u32)->Result<&Value>{
    let mut rows=arr(snapshot.daily.as_ref().ok_or_else(bad)?,"quest_list")?.iter().filter(|q|q["id"]==id);
    let row=rows.next().ok_or_else(bad)?;
    if rows.next().is_some(){return Err(bad());}
    Ok(row)
}

pub(crate) fn recheck_daily_result(before:&Snapshot,after:&Snapshot,uncredited:bool)->Result<Value> {
    if after.now < before.now || before.role["rid"]!=after.role["rid"] || before.role["srv_id"]!=after.role["srv_id"]
        || crate::spending::server_day(i64::from(before.now)).map_err(|_|bad())?!=crate::spending::server_day(i64::from(after.now)).map_err(|_|bad())? {
        return Err("无尽复核角色或服务日已变化".into());
    }
    let old=before.state.as_ref().ok_or_else(bad)?;
    let new=after.state.as_ref().ok_or_else(bad)?;
    if !same_rotation(old,new,true) || selected(old)?.is_none() || selected(old)?!=selected(new)? {
        return Err(format!("无尽轮换不符：模式 {} → {}，阵营 {} → {}",old["type"],new["type"],old["select_type"],new["select_type"]));
    }
    let previous=daily_finish(before.daily.as_ref().ok_or_else(bad)?)?;
    let finish=daily_finish(after.daily.as_ref().ok_or_else(bad)?)?;
    if previous!=0 || (finish==0)!=uncredited {return Err(format!("无尽日常 90018 未确认参与：{previous} → {finish}"));}
    if uncredited {
        if after.now.saturating_sub(before.now)<180 || old["next_type"]!=new["next_type"] ||
            ["day_pass_round","new_day_pass_round","max_round","new_max_round"].iter().any(|&key|old[key]!=new[key]){
            return Err("无尽轮次或等待时间不符，保留原操作".into());
        }
        for s in [before,after] {
            let [counter]=arr(objective(s,90018)?,"progress")?.as_slice() else {return Err(bad())};
            if counter["value"]!=0 || counter["target_val"]!=1 || counter["finish"]!=0 ||
                combat_status(s.status.as_ref().ok_or_else(bad)?)?!=0 {return Err("原战斗或任务进度仍待核实".into());}
        }
    }
    let submitted=|id| ->Result<bool>{
        Ok(objective(before,id)?["finish"]!=2 && objective(after,id)?["finish"]==2)
    };
    let gain=match (before.assets["activity"].as_u64(),after.assets["activity"].as_u64()) {
        (Some(45),Some(55)) if !uncredited && finish==2
            && n(&before.assets,"gold")?.checked_add(30)==Some(n(&after.assets,"gold")?) => 30,
        (Some(35),Some(50)) if submitted(90024)?=>30,
        // Arena (+15) and Endless (+10) submitted together cross the 75-point chest.
        (Some(start),Some(end)) if !uncredited && finish==2 && (50..75).contains(&start)
            && end==start+25 && submitted(90005)? && submitted(90018)? => 50,
        (Some(50),Some(80)) if submitted(90005)? && submitted(90013)?=>50,
        (Some(start),Some(end)) if !uncredited && finish==2 => crate::free_rewards::activity_chest_credit(
            before.daily.as_ref().ok_or_else(bad)?,after.daily.as_ref().ok_or_else(bad)?,
            u32::try_from(start).map_err(|_|bad())?,u32::try_from(end).map_err(|_|bad())?
        ).unwrap_or(0),
        _=>0,
    };
    if n(&before.assets,"gold")?.checked_add(gain)!=Some(n(&after.assets,"gold")?) ||
        n(&before.assets,"red_gold")?!=n(&after.assets,"red_gold")? {
        // A later dispatch reward can change the wallet long after the free
        // challenge. Record only credited participation, never a wallet delta
        // or a battle settlement. No such fallback for an uncredited attempt.
        if !uncredited && finish==2 && submitted(90018)?
            && n(&before.assets,"red_gold")?==n(&after.assets,"red_gold")?
            && n(&after.assets,"gold")?>n(&before.assets,"gold")?
            && crate::free_rewards::activity_chest_credit(before.daily.as_ref().ok_or_else(bad)?,
                after.daily.as_ref().ok_or_else(bad)?,n(&before.assets,"activity")?,n(&after.assets,"activity")?).is_some() {
            let [counter]=arr(objective(after,90018)?,"progress")?.as_slice() else {return Err(bad())};
            if counter["value"]==1 && counter["target_val"]==1 && counter["finish"]==1 {
                return Ok(json!({"participations":1,"settlements":0,"command":23901,"dailyFinish":finish,
                    "checkedAt":after.now,"beforeType":old["type"],"afterType":new["type"],"rotation":new["select_type"],
                    "participationOnly":true,"independentRead":true,"nativeSettlement":false,"grantsReplay":false}));
            }
        }
        return Err("无尽复核钻石变化与已提交任务不符".into());
    }
    if before.bags.len()!=4 || after.bags.len()!=4 {return Err(bad());}
    for (command,bag) in &before.bags {
        let current=after.bags.get(command).ok_or_else(bad)?;
        if bag.volume!=current.volume || bag.open_times!=current.open_times {return Err("无尽复核背包容量已变化".into());}
        let totals=current.totals()?;
        let prior=bag.totals()?;
        let mut recipe=None;
        for (&id,&count) in &prior {
            let remaining=totals.get(&id).copied().unwrap_or(0);
            if remaining>=count {continue;}
            let product=id.checked_add(1).ok_or_else(bad)?;
            if !uncredited || *command!=10501 || recipe.is_some() || count-remaining!=3
                || !crate::equipment_daily_selected::ROOTS.contains(&product)
                || !submitted(90024)? || prior.get(&product).copied().unwrap_or(0).checked_add(1)!=totals.get(&product).copied() {
                return Err(format!("无尽复核时背包 {command} 物品 {id} 数量变化未核实：{count} → {remaining}"));
            }
            recipe=Some(product);
        }
    }
    Ok(json!({"participations":u32::from(!uncredited),"settlements":0,"command":23901,"dailyFinish":finish,"checkedAt":after.now,"beforeType":old["type"],"afterType":new["type"],"rotation":new["select_type"],
        "goldSpent":0,"redGoldSpent":0,"independentRead":true,"nativeSettlement":false,"grantsReplay":false}))
}
