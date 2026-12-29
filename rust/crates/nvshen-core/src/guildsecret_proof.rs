//! Complete read closure and independent terminal evidence. No ACK-only success.
use super::*;
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)>{
 let commands=reads.iter().map(|read|read.command).collect::<Vec<_>>();
 let common=[1199,26800,13518,13519,26810];let tail=[20030,10500,10501,10502,10503,10300,1199,26800,26810];
 if reads.len()<common.len()+tail.len()||commands[..common.len()]!=common||commands[commands.len()-tail.len()..]!=tail||packets.is_empty()||packets.len()>8192{return Err(bad());}
 let extra=&commands[common.len()..commands.len()-tail.len()];if !extra.is_empty()&&extra!=[11211,11025]&&extra!=[11211,11025,1199,11000]{return Err(bad());}
 let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let initial=cursor;let mut bytes=0usize;
 for packet in packets{if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}exact_native(codec,packet)?;cursor=packet.sequence;bytes=bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or_else(bad)?;}
 let mut time=0;let mut index=None;let mut silent_primary=false;cursor=initial;let mut state=None::<State>;let mut state_start=None;let mut state_start_native=None;let mut state_native=None;let mut assets=None;let mut current_role=None;let mut guild=None;let mut members=None;let mut vitality=None;let mut formation=None;let mut roster=BTreeMap::new();let mut idle=None;let mut bags=BTreeMap::new();
 for read in reads{
  let primary_empty=read.command==11025&&extra.last()==Some(&11000);
  if read.floor!=cursor||read.through<cursor||read.through==cursor&&!primary_empty{return Err(bad());}
  let values=if read.command==11211{json!({"type":27})}else{json!({})};if read.body!=codec.encode(read.command,&values).map_err(|_|bad())?{return Err(bad());}
  if let Some((next,stamp))=outbound(codec,read.command,&read.wire,&read.body)?{
   let refresh=read.command==1199&&silent_primary;
   if refresh{let primary=reads.iter().find(|read|read.command==11025).ok_or_else(bad)?;let(_,sent)=outbound(codec,11025,&primary.wire,&primary.body)?.ok_or_else(bad)?;
    if primary.floor!=primary.through||stamp<sent.checked_add(10).ok_or_else(bad)?{return Err(bad());}}
   if index.is_some_and(|old:u32|old.checked_add(1)!=Some(next))||time>0&&(stamp<time||!refresh&&stamp>=time.checked_add(9).ok_or_else(bad)?){return Err(bad());}index=Some(next);
  }
  let rows=packets.iter().filter(|packet|packet.sequence>cursor&&packet.sequence<=read.through).cloned().collect::<Vec<_>>();
  if rows.is_empty()&&!primary_empty||rows.last().is_some_and(|packet|packet.sequence!=read.through){return Err(bad());}
  let related=|command|match read.command{10300=>matches!(command,10301|10302),10500=>matches!(command,10500|10504),10501=>matches!(command,10501|10505),_=>command==read.command};
  if rows.iter().any(|packet|matches!(packet.command,1199|26800|26810|13518|13519|11211|11025|11000|20030|10500..=10505|10301|10302)&&!related(packet.command)||matches!(packet.command,10102|10310)){return Err(bad());}
  let selected=rows.iter().filter(|packet|related(packet.command)).cloned().collect::<Vec<_>>();
  match read.command{
   1199=>{if selected.len()!=1{return Err(bad());}let now=n(exact_native(codec,&selected[0])?,"time")?;if now<time{return Err(bad());}time=now;silent_primary=false;},
   26800=>{if selected.len()!=1{return Err(bad());}let next=State::parse(codec,&selected[0],Rules::bundled()?)?;
    let raw=exact_native(codec,&selected[0])?.clone();if state_start_native.is_none(){state_start_native=Some(raw.clone());}state_native=Some(raw);
    if let Some(old)=&state{old.same_cycle(&next)?;if old.count!=next.count||old.dps!=next.dps||old.last_buy_time!=next.last_buy_time||old.progress_reward!=next.progress_reward||old.hp<next.hp{return Err(bad());}}else{state_start=Some(next.clone());}state=Some(next);},
   10500..=10503=>{bags.insert(read.command,Bag::observe(codec,read.command,&selected)?);},
   10300=>{if selected.len()!=2{return Err(bad());}for packet in selected{let data=exact_native(codec,&packet)?;
    if packet.command==10301{if !crate::login::gateway::valid_role_base(data)||data["rid"]!=role.rid||data["srv_id"]!=role.server_id||data["name"]!=role.name{return Err(bad());}current_role=Some(data.clone());}
    else{if !crate::login::gateway::valid_assets(data){return Err(bad());}assets=Some(data.clone());}}},
   11025 if primary_empty=>{if !selected.is_empty()||read.floor!=read.through{return Err(bad());}silent_primary=true;},
   11025|11000=>{if selected.is_empty(){return Err(bad());}for packet in selected{let data=exact_native(codec,&packet)?;let mut seen=BTreeSet::new();for hero in array(data,"partners")?{let id=n(hero,"partner_id")?;
    if id==0||n(hero,"bid")?==0||!seen.insert(id)||roster.get(&id).is_some_and(|old|old!=hero){return Err(bad());}roster.insert(id,hero.clone());}}},
   command=>{if selected.len()!=1{return Err(bad());}let data=exact_native(codec,&selected[0])?.clone();match command{
    13518=>{guild=Some(data);},13519=>{let mut identities=BTreeSet::new();for row in array(&data,"members")?{if !identities.insert((n(row,"rid")?,row["srv_id"].as_str().ok_or_else(bad)?.to_string())){return Err(bad());}}members=Some(data);},
    26810=>{let next=n(&data,"vitality")?;if vitality.is_some_and(|old|old!=next){return Err(bad());}vitality=Some(next);},
    11211=>{if data["type"]!=27{return Err(bad());}formation=Some(data);},20030=>{n(&data,"is_in_combat")?;idle=Some(data);},_=>return Err(bad())}}
  }cursor=read.through;
 }
 if cursor!=packets.last().ok_or_else(bad)?.sequence||time==0||bags.len()!=4{return Err(bad());}
 let result=Snapshot{state:state.ok_or_else(bad)?,state_start:state_start.ok_or_else(bad)?,state_native:state_native.ok_or_else(bad)?,state_start_native:state_start_native.ok_or_else(bad)?,role:current_role.ok_or_else(bad)?,assets:assets.ok_or_else(bad)?,guild:guild.ok_or_else(bad)?,members:members.ok_or_else(bad)?,vitality:vitality.ok_or_else(bad)?,formation,roster,idle:idle.ok_or_else(bad)?,time,cursor,bags};
 let asset_at=packets.iter().find(|packet|packet.command==10302).ok_or_else(bad)?.sequence;
 if packets.iter().any(|packet|packet.command==10305&&packet.sequence>asset_at||matches!(packet.command,10510..=10512)&&result.bags.keys().any(|cmd|packets.iter().find(|base|base.command==*cmd).is_some_and(|base|packet.sequence>base.sequence))){return Err(bad());}
 Ok((result,time))
}

pub(crate) fn control_body(codec:&Codec,command:u16)->Result<Vec<u8>>{
 let values=if command==10958{json!({"combat_msg":"[fight_type:34]"})}else{json!({})};codec.encode(command,&values).map_err(|_|bad())
}
pub(crate) fn validate_owned_control(codec:&Codec,before:&Snapshot,control:&Control,packet:&Packet)->Result<()>{
 let data=exact_native(codec,packet)?;let command=match packet.command{10957=>10958,20013=>20028,20020|20027=>20001,20002=>20019,20004=>20005,_=>return Err(bad())};
 if packet.command!=10957&&data["combat_type"]!=34||control.command!=command||control.trigger!=packet.sequence||control.floor<packet.sequence||control.through!=control.floor||control.body!=control_body(codec,command)?{return Err(bad());}
 outbound(codec,command,&control.wire,&control.body)?;
 if matches!(packet.command,20013|20020|20027){let selected=before.team(Rules::bundled()?)?;let ids=array(&selected,"pos_info")?.iter().map(|row|n(row,"id")).collect::<Result<BTreeSet<_>>>()?;
  let owned=array(data,"objects")?.iter().filter(|row|row["group"]==1&&row["owner_id"]==before.role["rid"]&&row["owner_srv_id"]==before.role["srv_id"]).map(|row|n(row,"object_id")).collect::<Result<BTreeSet<_>>>()?;
  if !ids.is_subset(&owned){return Err(bad());}}
 Ok(())
}
pub(crate) fn delivered(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet],floor:u64,controls:&[Control],_skip:bool,after_reads:&[Read],before_reads:&[Read])->Result<Value>{
 let role=Role{rid:n(&before.role,"rid")?,server_id:before.role["srv_id"].as_str().ok_or_else(bad)?.into(),name:before.role["name"].as_str().ok_or_else(bad)?.into(),level:u16::try_from(n(&before.role,"lev")?).map_err(|_|bad())?};
 if floor!=before.cursor{return Err(bad());}let selected=native_snapshot(codec,&role,&history.iter().filter(|packet|after_reads.first().is_some_and(|read|packet.sequence>read.floor)).cloned().collect::<Vec<_>>(),after_reads)?;
 if selected.0!=*after||before.time>after.time||before.guild["gid"]!=after.guild["gid"]||before.guild["gsrv_id"]!=after.guild["gsrv_id"]||before.role["rid"]!=after.role["rid"]||before.role["srv_id"]!=after.role["srv_id"]{return Err(bad());}
 let mut sequence=before.cursor;for packet in history{if sequence.checked_add(1)!=Some(packet.sequence){return Err(bad());}exact_native(codec,packet)?;sequence=packet.sequence;}
 if sequence!=after.cursor||ack.command!=plan.command()||ack.sequence<=before.cursor||history.iter().filter(|packet|packet.command==ack.command).count()!=1||!history.iter().any(|packet|packet.sequence==ack.sequence&&packet.body==ack.body){return Err(bad());}
 let response=exact_native(codec,ack)?;let flag=n(response,"flag")?;if flag>1{return Err(bad());}let accepted=flag==1;
 if !accepted{if before.state!=after.state||before.assets!=after.assets||before.bags!=after.bags||before.vitality!=after.vitality{return Err(bad());}}
 if plan.phase==Phase::Claim&&n(response,"number")?!=plan.number{return Err(bad());}
 let rules=Rules::bundled()?;let mut rewards=BTreeMap::<u32,u64>::new();let mut settlement=None;
 if accepted{match plan.phase{
  Phase::Open=>{before.require_open_unchanged()?;before.require_guild(true)?;if before.state_start!=before.state||before.state.phase(rules,before.time)?!=Status::Ready||after.state.bid!=plan.boss||after.state.phase(rules,after.time)?!=Status::Active||after.vitality!=before.vitality.checked_sub(rules.bosses[&plan.boss.to_string()].active_cost).ok_or_else(bad)?{return Err(bad());}},
  Phase::Claim=>{before.state.same_cycle(&after.state)?;let award=before.state.awards(rules)?.into_iter().find(|award|award.number==plan.number).ok_or_else(bad)?;
   if n(response,"number")?!=plan.number||before.state.count!=after.state.count{return Err(bad());}let mut wanted=before.state.progress_reward.clone();wanted.push(json!({"order":plan.number}));wanted.sort_by_key(|row|row["order"].as_u64().unwrap());if wanted!=after.state.progress_reward{return Err(bad());}
   for(label,count)in award.reward{*rewards.entry(label).or_default()+=u64::from(count);}},
  Phase::Fight|Phase::Sweep=>{before.state.same_cycle(&after.state)?;if after.state.count.checked_add(1)!=Some(before.state.count)||before.state.last_buy_time!=after.state.last_buy_time||after.state.hp>before.state.hp||after.state.dps==0||plan.phase==Phase::Sweep&&after.state.dps!=before.state.dps||n(&after.idle,"is_in_combat")?!=0{return Err(bad());}
   if plan.phase==Phase::Fight{if response["combat_type"]!=34{return Err(bad());}let rows=history.iter().filter(|packet|packet.command==26809).collect::<Vec<_>>();if rows.len()!=1||rows[0].sequence<=ack.sequence{return Err(bad());}let data=exact_native(codec,rows[0])?;if n(data,"result")?>2{return Err(bad());}settlement=Some(data.clone());
    for row in array(data,"reward")?{let label=n(row,"bid")?;let count=u64::from(n(row,"num")?);if label==0||count==0{return Err(bad());}let sum=rewards.entry(label).or_default();*sum=sum.checked_add(count).ok_or_else(bad)?;}
    let mut used=BTreeSet::new();for packet in history.iter().filter(|packet|packet.sequence>ack.sequence&&packet.sequence<rows[0].sequence&&matches!(packet.command,10957|20013|20020|20027|20002|20004)){
     let matches=controls.iter().filter(|control|control.trigger==packet.sequence).collect::<Vec<_>>();if matches.len()!=1{return Err(bad());}validate_owned_control(codec,before,matches[0],packet)?;used.insert((matches[0].trigger,matches[0].command));}
    if controls.iter().filter(|control|control.trigger>0).any(|control|!used.contains(&(control.trigger,control.command))){return Err(bad());}
   }else if history.iter().any(|packet|packet.command==26809){return Err(bad());}
  }
 }}
 if plan.phase!=Phase::Open&&before.vitality!=after.vitality{return Err(bad());}
 let previous=before_reads.iter().rev().find(|read|crate::transport::needs_signature(read.command)).ok_or_else(bad)?;
 let(mut index,mut stamp)=outbound(codec,previous.command,&previous.wire,&previous.body)?.ok_or_else(bad)?;index=index.checked_add(1).ok_or_else(bad)?;
 let mut signed=BTreeMap::new();let mut prior_floor=before.cursor;
 for control in controls{if control.floor<before.cursor||control.through<control.floor{return Err(bad());}
  if let Some((next,time))=outbound(codec,control.command,&control.wire,&control.body)?{if signed.insert(next,(control.floor,time)).is_some(){return Err(bad());}}}
 for(next,(at,time))in signed{if index.checked_add(1)!=Some(next)||at<prior_floor||time<stamp{return Err(bad());}index=next;prior_floor=at;stamp=time;}
 for read in after_reads{if controls.iter().filter(|control|control.trigger==0&&control.command==read.command&&control.floor==read.floor&&control.through==read.through&&control.body==read.body&&control.wire==read.wire).count()!=1{return Err(bad());}}
 replay_resources(codec,before,after,ack,history,&rewards)?;
 Ok(json!({"command":plan.command(),"phase":plan.phase,"boss_id":plan.boss,"number":plan.number,"done":u32::from(accepted),"fights":u32::from(accepted&&plan.phase==Phase::Fight),
  "sweeps":u32::from(accepted&&plan.phase==Phase::Sweep),"opens":u32::from(accepted&&plan.phase==Phase::Open),"claims":u32::from(accepted&&plan.phase==Phase::Claim),"rejected":!accepted,"partial":false,
  "rewards":rewards,"settlement":settlement,"before":before,"after":after,"sharedVitalitySpent":if accepted&&plan.phase==Phase::Open{1500}else{0},"diamondSpent":0,"goldSpent":0,"redGoldSpent":0,"grantsReplay":false}))
}

pub(crate) fn readonly_snapshot(codec:&Codec,packets:&[Packet],reads:&[Read])->Result<(State,u32)>{
 if reads.len()!=2||reads[0].command!=1199||reads[1].command!=26800||packets.len()!=2{return Err(bad());}let mut floor=packets[0].sequence.checked_sub(1).ok_or_else(bad)?;let mut time=0;let mut state=None;
 for(read,packet)in reads.iter().zip(packets){if read.floor!=floor||read.through!=packet.sequence||floor.checked_add(1)!=Some(packet.sequence)||packet.command!=read.command||read.body!=codec.encode(read.command,&json!({})).map_err(|_|bad())?{return Err(bad());}outbound(codec,read.command,&read.wire,&read.body)?;
  if packet.command==1199{time=n(exact_native(codec,packet)?,"time")?;}else{state=Some(State::parse(codec,packet,Rules::bundled()?)?);}floor=packet.sequence;
 }if time==0{return Err(bad());}Ok((state.ok_or_else(bad)?,time))
}

fn updated_item(codec:&Codec,command:u16,value:&Value)->Result<Value>{
 let fields=&codec.schema.recv.get(&command.to_string()).ok_or_else(bad)?.iter().find(|field|field.name=="item_list").ok_or_else(bad)?.fields;
 let mut item=serde_json::Map::new();for field in fields{item.insert(field.name.clone(),value.get(&field.name).ok_or_else(bad)?.clone());}
 for(key,value)in value.as_object().ok_or_else(bad)?{if key=="storage"||item.contains_key(key){continue;}if !matches!(key.as_str(),"gemstones"|"holy_eqm_attr")||value.as_array().is_none_or(|rows|!rows.is_empty()){return Err(bad());}}
 Ok(Value::Object(item))
}
fn replay_resources(codec:&Codec,before:&Snapshot,after:&Snapshot,ack:&Packet,history:&[Packet],awards:&BTreeMap<u32,u64>)->Result<()>{
 let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;
 let mut wallet=before.assets.clone();let mut bags=before.bags.clone();let mut gains=BTreeMap::<u32,u64>::new();
 let mut gain=|bid:u32,amount:u64|->Result<()>{let sum=gains.entry(bid).or_default();*sum=sum.checked_add(amount).ok_or_else(bad)?;if *sum>awards.get(&bid).copied().unwrap_or(0){return Err(bad());}Ok(())};
 for packet in history{let value=exact_native(codec,packet)?;match packet.command{
  10301=>if value!=&after.role{return Err(bad());},
  10302|10305=>{let updates=if packet.command==10302{value.as_object().ok_or_else(bad)?.iter().map(|(key,value)|(key.clone(),value.clone())).collect::<Vec<_>>()}
   else{let mut seen=BTreeSet::new();array(value,"assets")?.iter().map(|row|{let label=n(row,"label")?;if !seen.insert(label){return Err(bad());}Ok((labels.get(&label).ok_or_else(bad)?.clone(),row["val"].clone()))}).collect::<Result<Vec<_>>>()?};
   for(key,next)in updates{let old=wallet.get(&key).and_then(Value::as_u64).ok_or_else(bad)?;let next=next.as_u64().ok_or_else(bad)?;if next<old{return Err(bad());}if next>old{gain(*labels.iter().find(|(_,name)|**name==key).ok_or_else(bad)?.0,next-old)?;}wallet[&key]=json!(next);}},
  10510|10512=>{let mut ids=BTreeSet::new();for row in array(value,"item_list")?{let command=match n(row,"storage")?{1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())};let id=n(row,"id")?;if id==0||!ids.insert((command,id)){return Err(bad());}
   let next=updated_item(codec,command,row)?;let bag=bags.get_mut(&command).ok_or_else(bad)?;if let Some(old)=bag.items.get(&id){let quantity=n(&next,"quantity")?;let prior=n(old,"quantity")?;let mut expected=old.clone();expected["quantity"]=json!(quantity);if quantity<prior||next!=expected{return Err(bad());}gain(n(old,"base_id")?,u64::from(quantity-prior))?;}
   else{if packet.command!=10510||n(&next,"quantity")?==0{return Err(bad());}gain(n(&next,"base_id")?,u64::from(n(&next,"quantity")?))?;}bag.items.insert(id,next);}},
  10511|10350|10351|10102|10310|26803=>return Err(bad()),_=>{}
 }}
 if !history.iter().any(|packet|packet.sequence==ack.sequence)||wallet!=after.assets{return Err(bad());}
 for(command,bag)in &bags{let next=after.bags.get(command).ok_or_else(bad)?;if bag.volume!=next.volume||bag.open_times!=next.open_times{return Err(bad());}
  for(id,old)in &bag.items{let row=next.items.get(id).ok_or_else(bad)?;let prior=n(old,"quantity")?;let quantity=n(row,"quantity")?;let mut expected=old.clone();expected["quantity"]=json!(quantity);if quantity<prior||row!=&expected{return Err(bad());}gain(n(old,"base_id")?,u64::from(quantity-prior))?;}
  for(id,row)in &next.items{if !bag.items.contains_key(id){gain(n(row,"base_id")?,u64::from(n(row,"quantity")?))?;}}
 }
 for(label,count)in awards{if gains.get(label).copied().unwrap_or(0)!=*count{return Err(bad());}}Ok(())
}
