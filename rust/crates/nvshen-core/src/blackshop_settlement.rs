//! Replay complete native query windows and actual push history before settlement.
use super::*;
fn diagnostic_bad(line:u32)->String{#[cfg(all(test,windows))]eprintln!("[blackshop-settlement-refusal] original_line={line}");#[cfg(not(all(test,windows)))]let _=line;super::bad()}
fn native<'a>(codec:&Codec,packet:&'a Packet)->Result<&'a Value> {
 let bundled=Codec::bundled().map_err(|_|diagnostic_bad(4))?;
 if codec.schema.recv.get(&packet.command.to_string())!=bundled.schema.recv.get(&packet.command.to_string()){return Err(diagnostic_bad(5));}
 crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|diagnostic_bad(6))
}
pub(crate) fn native_snapshot(codec:&Codec,role:&Role,_options:&Options,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)> {
 if packets.is_empty()||packets.len()>8192||reads.len()!=READ_COMMANDS.len(){return Err(diagnostic_bad(9));}
 let mut cursor=packets[0].sequence.checked_sub(1).ok_or_else(||diagnostic_bad(10))?;let mut bytes=0usize;
 for packet in packets {if cursor.checked_add(1)!=Some(packet.sequence){return Err(diagnostic_bad(11));}cursor=packet.sequence;
  bytes=bytes.checked_add(packet.body.len()+6).filter(|n|*n<=32*1024*1024).ok_or_else(||diagnostic_bad(12))?;native(codec,packet)?;}
 cursor=packets[0].sequence-1;let mut index:Option<u32>=None;let mut time=0u32;let mut selected=BTreeMap::new();let mut bag=vec![];let mut shelf=None;
 for (read,command) in reads.iter().zip(READ_COMMANDS) {
  if read.command!=command||read.floor!=cursor||read.through<=cursor||read.body!=codec.encode(command,&query_values(command)).map_err(|_|diagnostic_bad(15))?{return Err(diagnostic_bad(15));}
  if let Some((next,at))=outbound(codec,command,&read.wire,&read.body)? {
   if index.is_some_and(|old|old.checked_add(1)!=Some(next))||time>0&&(at<time||u64::from(at)>=u64::from(time)+9){return Err(diagnostic_bad(17));}index=Some(next);
  }
  let window=packets.iter().filter(|p|p.sequence>cursor&&p.sequence<=read.through).collect::<Vec<_>>();
  if window.last().is_none_or(|p|p.sequence!=read.through){return Err(diagnostic_bad(20));}
  let expected=if command==10300{vec![10301,10302]}else{vec![command]};
  for code in expected {let matches=window.iter().filter(|p|p.command==code).collect::<Vec<_>>();if matches.len()!=1{return Err(diagnostic_bad(22));}selected.insert(code,(**matches[0]).clone());}
  for packet in &window {
   if READ_COMMANDS.contains(&packet.command)||matches!(packet.command,10301|10302|10504) {
    if !match command{10300=>matches!(packet.command,10301|10302),10500=>matches!(packet.command,10500|10504),_=>packet.command==command}{return Err(diagnostic_bad(25));}
   }
   if matches!(packet.command,13405|13407|10310|10102){return Err(diagnostic_bad(27));}
  }
  if command==10500{bag=window.iter().filter(|p|matches!(p.command,10500|10504)).map(|p|(**p).clone()).collect();}
  if command==13403 {let next=Shelf::parse(selected[&13403].data.as_ref().ok_or_else(||diagnostic_bad(30))?)?;if shelf.as_ref().is_some_and(|old|old!=&next){return Err(diagnostic_bad(30));}shelf=Some(next);}
  if command==1199 {let next=n(selected[&1199].data.as_ref().ok_or_else(||diagnostic_bad(31))?,"time")?;
   if next==0||next<time||time>0&&crate::spending::server_day(i64::from(next)).ok()!=crate::spending::server_day(i64::from(time)).ok(){return Err(diagnostic_bad(32));}time=next;}
  cursor=read.through;
 }
 if cursor!=packets.last().ok_or_else(||diagnostic_bad(35))?.sequence{return Err(diagnostic_bad(35));}
 let value=|command|selected.get(&command).and_then(|p|p.data.clone()).ok_or_else(||diagnostic_bad(36));
 let native_role=value(10301)?;if n(&native_role,"rid")?!=role.rid||native_role["srv_id"]!=role.server_id||native_role["name"]!=role.name{return Err(diagnostic_bad(37));}
 let bag_anchor=selected[&10500].sequence;let asset_anchor=selected[&10302].sequence;
 if packets.iter().any(|p|matches!(p.command,10510..=10512)&&p.sequence>bag_anchor||p.command==10305&&p.sequence>asset_anchor){return Err(diagnostic_bad(39));}
 let assets=value(10302)?;if !crate::login::gateway::valid_assets(&assets){return Err(diagnostic_bad(40));}
 let shelf=shelf.ok_or_else(||diagnostic_bad(41))?;shelf.valid_at(time)?;
 let snapshot=Snapshot {shelf,role:native_role,assets,bag:crate::usegift::Bag::observe(codec,&bag)?,now:time};Ok((snapshot,time))
}
fn bag_items(bag:&crate::usegift::Bag)->Result<BTreeMap<u32,Value>> {
 let mut result=BTreeMap::new();for row in bag.evidence()["item_list"].as_array().ok_or_else(||diagnostic_bad(45))?{if result.insert(n(row,"id")?,row.clone()).is_some(){return Err(diagnostic_bad(45));}}Ok(result)
}
fn bag_total(items:&BTreeMap<u32,Value>,bid:u32)->Result<u64>{items.values().filter(|row|row["base_id"]==bid).try_fold(0u64,|sum,row|sum.checked_add(u64::from(n(row,"quantity")?)).ok_or_else(||diagnostic_bad(47)))}
pub(crate) fn delivered(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet],floor:u64,reads:&[Read])->Result<Value> {
 if ack.command!=plan.command()||ack.sequence<=floor||history.is_empty()||history.iter().filter(|p|p.command==plan.command()).count()!=1
  ||!history.iter().any(|p|p.sequence==ack.sequence&&p.command==ack.command&&p.body==ack.body){return Err(diagnostic_bad(50));}
 let mut cursor=floor;for packet in history{if cursor.checked_add(1)!=Some(packet.sequence){return Err(diagnostic_bad(51));}cursor=packet.sequence;native(codec,packet)?;}
 let reply=native(codec,ack)?;if n(reply,"code")?!=1||n(reply,"type")?!=4{return Err(diagnostic_bad(52));}
 if before.role["rid"]!=after.role["rid"]||before.role["srv_id"]!=after.role["srv_id"]||before.role["name"]!=after.role["name"]
  ||before.role["gid"]!=after.role["gid"]||before.role["gsrv_id"]!=after.role["gsrv_id"]||after.now<before.now
  ||crate::spending::server_day(i64::from(before.now)).ok()!=crate::spending::server_day(i64::from(after.now)).ok(){return Err(diagnostic_bad(55));}
 let (reward,quantity)=if let Some(target)=&plan.target {
  if n(reply,"order")?!=n(target,"order")?||n(reply,"num")?!=1{return Err(diagnostic_bad(57));}
  let mut expected=before.shelf.clone();let rows=expected.raw["item_list"].as_array_mut().ok_or_else(||diagnostic_bad(58))?;
  let row=rows.iter_mut().find(|row|row["order"]==target["order"]).ok_or_else(||diagnostic_bad(59))?;if &*row!=target{return Err(diagnostic_bad(59));}row["has_buy"]=json!(n(target,"has_buy")?+1);
  if expected!=after.shelf{return Err(diagnostic_bad(60));}(n(target,"item_id")?,n(target,"item_num")?)
 }else{
  if Shelf::parse(reply)?!=after.shelf{return Err(diagnostic_bad(62));}let paid=n(&before.shelf.raw,"free_count")?==0;
  if n(&after.shelf.raw,"free_count")?!=n(&before.shelf.raw,"free_count")?.checked_sub(u32::from(!paid)).ok_or_else(||diagnostic_bad(63))?
   ||n(&after.shelf.raw,"count")?!=n(&before.shelf.raw,"count")?.checked_add(u32::from(paid)).ok_or_else(||diagnostic_bad(64))?{return Err(diagnostic_bad(64));}(0,0)
 };
 for packet in history.iter().filter(|packet|packet.command==13420) {
  let value=native(codec,packet)?;
  if n(value,"type")?==4&&["count","free_count","refresh_time"].iter().any(|key|value.get(*key)!=after.shelf.raw.get(*key)){return Err(diagnostic_bad(68));}
 }
 // Replay all observed quantity changes, including pushes before/after ACK and
 // every postread tail. A dip followed by a refund cannot hide in a final net.
 let fields=asset_fields();let asset_ids=fields.values().copied().collect::<BTreeSet<_>>();let mut observed=BTreeMap::<u32,u64>::new();
 for bid in [1,3,4,plan.currency,reward] {if bid>0 {observed.insert(bid,before.money(bid)?);}}
 let mut debit=BTreeMap::<u32,u64>::new();let mut credit=BTreeMap::<u32,u64>::new();let mut items=bag_items(&before.bag)?;
 let mut update=|bid:u32,value:u64|->Result<()> {let Some(old)=observed.get_mut(&bid) else{return Ok(());};let (map,amount)=if value<*old{(&mut debit,*old-value)}else{(&mut credit,value-*old)};
  let entry=map.entry(bid).or_default();*entry=entry.checked_add(amount).ok_or_else(||diagnostic_bad(76))?;*old=value;Ok(())};
 for packet in history {let value=native(codec,packet)?;
  match packet.command {
   10305=>{let mut labels=BTreeSet::new();for row in value["assets"].as_array().ok_or_else(||diagnostic_bad(79))?{let bid=n(row,"label")?;if !labels.insert(bid){return Err(diagnostic_bad(79));}update(bid,u64::from(n(row,"val")?))?;}},
   10302=>{for (field,bid) in &fields {if value.get(*field).is_some(){update(*bid,u64::from(n(value,field)?))?;}}},
   10500=>{
    // Only the actual separately requested bag's original closed read can
    // attach its supplements. An unsolicited full snapshot is complete here.
    let windows=reads.iter().filter(|read|read.command==10500&&read.floor<packet.sequence&&packet.sequence<=read.through).collect::<Vec<_>>();if windows.len()>1{return Err(diagnostic_bad(84));}
    let mut pages=vec![packet.clone()];if let Some(read)=windows.first(){
     if history.iter().filter(|p|read.floor<p.sequence&&p.sequence<=read.through).count()as u64!=read.through-read.floor{return Err(diagnostic_bad(86));}
     pages.extend(history.iter().filter(|p|packet.sequence<p.sequence&&p.sequence<=read.through&&p.command==10504).cloned());
    }
    let completed=crate::usegift::Bag::observe(codec,&pages)?;items=bag_items(&completed)?;
    for bid in [plan.currency,reward]{if bid>0&&!asset_ids.contains(&bid){update(bid,bag_total(&items,bid)?)?;}}
   },
   10504=>{if !reads.iter().any(|read|read.command==10500&&read.floor<packet.sequence&&packet.sequence<=read.through){return Err(diagnostic_bad(92));}},
   10510|10512=>{for row in value["item_list"].as_array().ok_or_else(||diagnostic_bad(93))? {if n(row,"storage")?==1{items.insert(n(row,"id")?,row.clone());}}
    for bid in [plan.currency,reward]{if bid>0&&!asset_ids.contains(&bid){update(bid,bag_total(&items,bid)?)?;}}},
   10511=>{for row in value["item_list"].as_array().ok_or_else(||diagnostic_bad(95))?{if n(row,"storage")?==1{items.remove(&n(row,"id")?);}}
    for bid in [plan.currency,reward]{if bid>0&&!asset_ids.contains(&bid){update(bid,bag_total(&items,bid)?)?;}}},_=>{}
  }
 }
 // The complete separately requested bag includes every supplement. Reconcile
 // its final total once, after retaining every observed intermediate change.
 for bid in [1,3,4,plan.currency,reward]{if bid>0{update(bid,after.money(bid)?)?;}}drop(update);
 for bid in observed.keys(){let expected_debit=if *bid==plan.currency{u64::from(plan.amount)}else{0};let expected_credit=if *bid==reward{u64::from(quantity)}else{0};
  let actual_debit=debit.get(bid).copied().unwrap_or(0);let actual_credit=credit.get(bid).copied().unwrap_or(0);
  if *bid==reward&&*bid==plan.currency {
   let atomic=(expected_debit.saturating_sub(expected_credit),expected_credit.saturating_sub(expected_debit));
   if (actual_debit,actual_credit)!=(expected_debit,expected_credit)&&(actual_debit,actual_credit)!=atomic{return Err(diagnostic_bad(106));}
  }else if actual_debit!=expected_debit||actual_credit!=expected_credit{return Err(diagnostic_bad(107));}}
 Ok(json!({"command":plan.command(),"target":plan.target,"currency":plan.currency,"cost":plan.amount,"costByCategory":plan.cost,
  "coinSpent":if plan.currency==1{plan.amount}else{0},"diamondSpent":plan.total,"deliveredBid":reward,"deliveredQuantity":quantity,
  "purchase":plan.target.is_some(),"refresh":plan.target.is_none(),"paymentVerified":true,"grossDebits":debit,"grossCredits":credit,"grantsReplay":false}))
}
