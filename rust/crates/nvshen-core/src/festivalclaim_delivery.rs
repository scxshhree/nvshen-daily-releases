//! Complete bag and wallet observations for a free activity claim.
use super::*;
use crate::pyramid::{Bag,Frame};
#[derive(Clone,Debug,Serialize)]
pub(crate) struct Inventory{bags:BTreeMap<u16,Bag>,assets:Value,role:Value,holiday:Vec<Frame>,cursor:u64,floor:u64,#[serde(skip)]packets:Vec<Packet>}
impl Inventory{
    pub(crate) fn capture_completed(codec:&Codec,role:&crate::login::gateway::Role,scope:&crate::login::service::festivalclaim_scope::StageScope,collections:Vec<crate::transport::festivalclaim_read::CompletedReadWindow>)->Result<Self>{
        #[cfg(all(test,windows))]crate::receipts::festivalclaim::test_hooks::point("inventory-before-claim",scope);
        scope.claim_inventory_collections(&collections)?;
        let floor=collections.first().ok_or_else(bad)?.floor();let through=collections.last().ok_or_else(bad)?.through();
        let mut history=scope.holiday_prefix(through)?;history.extend(scope.native_history(floor,through)?);history.sort_by_key(|packet|packet.sequence);history.dedup_by_key(|packet|packet.sequence);
        let windows=collections.iter().map(|window|(window.command(),window.packets().to_vec())).collect::<Vec<_>>();
        Self::capture_boundaries(codec,role,&windows,&history,(floor,through))
    }
    fn capture_boundaries(codec:&Codec,role:&crate::login::gateway::Role,windows:&[(u16,Vec<Packet>)],cache:&[Packet],completed:(u64,u64))->Result<Self>{
        if windows.iter().map(|(c,_)|*c).collect::<Vec<_>>()!=[10500,10501,10502,10503,10300]{return Err(bad());}
        let mut bags=BTreeMap::new();let mut assets=None;let mut observed=None;let mut cursor=0;
        for(command,packets)in windows{
            for packet in packets{if packet.sequence<=cursor{return Err(bad());}cursor=packet.sequence;crate::economic_resources::complete_native_packet(codec,packet).map_err(|e|e.to_string())?;}
            if *command==10300{
                for wanted in [10301,10302]{let matches=packets.iter().filter(|p|p.command==wanted).collect::<Vec<_>>();if matches.len()!=1{return Err(bad());}
                    if wanted==10301{observed=matches[0].data.clone();}else{assets=matches[0].data.clone();}}
            }else{bags.insert(*command,Bag::observe(codec,*command,packets)?);}
        }
        let assets=assets.ok_or_else(bad)?;let observed=observed.ok_or_else(bad)?;
        if !crate::login::gateway::valid_assets(&assets)||observed["rid"]!=role.rid||observed["srv_id"]!=role.server_id||observed["name"]!=role.name{return Err(bad());}
        let packets=windows.iter().flat_map(|(_,packets)|packets.iter().cloned()).collect::<Vec<_>>();let selected_floor=packets.first().ok_or_else(bad)?.sequence.checked_sub(1).ok_or_else(bad)?;
        let(floor,through)=completed;
        if floor>selected_floor||through<cursor||cache.iter().filter(|packet|floor<packet.sequence&&packet.sequence<=through).count()as u64!=through-floor{return Err("原collection闭合历史不完整".into());}cursor=through;
        let start=cache.iter().rposition(|p|p.command==10350&&p.sequence<=cursor).ok_or("活动奖励缺少完整原生货币目录")?;
        let holiday=cache[start..].iter().filter(|p|matches!(p.command,10350|10351)&&p.sequence<=cursor).map(Frame::capture).collect::<Result<Vec<_>>>()?;
        if cache.iter().any(|packet|floor<packet.sequence&&packet.sequence<=cursor&&matches!(packet.command,10305|10510..=10512)){return Err("完整资源快照采集中发生推送变化，未使用混合基线".into());}
        crate::pyramid::holiday(codec,&holiday)?;let result=Self{bags,assets,role:observed,holiday,cursor,floor,packets};result.balances()?;Ok(result)
    }
    fn balances(&self)->Result<BTreeMap<u32,u64>>{
        let mut out=BTreeMap::<u32,u64>::new();for bag in self.bags.values(){for row in bag.items.values(){let sum=out.entry(number(row,"base_id")?).or_default();*sum=sum.checked_add(u64::from(number(row,"quantity")?)).ok_or_else(bad)?;}}
        for(bid,label)in crate::pyramid::Rules::bundled()?.asset_labels{if let Some(value)=self.assets.get(&label){if out.contains_key(&bid){return Err(bad());}out.insert(bid,value.as_u64().ok_or_else(bad)?);}}
        for(bid,value)in crate::pyramid::holiday(Codec::bundled().map_err(|_|bad())?,&self.holiday)?{if out.insert(bid,u64::from(value)).is_some(){return Err(bad());}}Ok(out)
    }
    pub(crate) fn cursor(&self)->u64{self.cursor}
    pub(crate) fn packets(&self)->&[Packet]{&self.packets}
    pub(crate) fn require_cached(&self,codec:&Codec,cache:&std::collections::VecDeque<Packet>)->Result<()>{
        for command in [10301,10302]{let packet=cache.iter().rev().find(|packet|packet.command==command).ok_or_else(bad)?;
            let expected=if command==10301{&self.role}else{&self.assets};if crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?!=expected{return Err("原活动资源在最终SQL等待期间变化".into());}}
        if cache.iter().any(|packet|packet.sequence>self.cursor&&matches!(packet.command,10305|10500..=10505|10510..=10512|10350|10351)){return Err("原活动资源在发送前收到晚到变化".into());}
        for(command,expected)in &self.bags{let header=cache.iter().rev().find(|packet|packet.command==*command).ok_or_else(bad)?;
            let packets=cache.iter().filter(|packet|packet.sequence>=header.sequence&&(packet.command==*command||*command==10500&&packet.command==10504||*command==10501&&packet.command==10505)).cloned().collect::<Vec<_>>();
            if Bag::observe(codec,*command,&packets)?!=*expected{return Err("原活动完整背包在最终SQL等待期间变化".into());}}
        Ok(())
    }
    pub(crate) fn confirmed(&self,codec:&Codec,after:&Self,ack:&Packet,history:&[Packet],awards:&BTreeMap<u32,u64>)->Result<Value>{self.confirmed_windows(codec,after,ack,history,awards,&[])}
    pub(crate) fn confirmed_windows(&self,codec:&Codec,after:&Self,ack:&Packet,history:&[Packet],awards:&BTreeMap<u32,u64>,windows:&[crate::transport::festivalclaim_read::CompletedReadWindow])->Result<Value>{
        if self.role!=after.role||history.is_empty()||history.last().map(|p|p.sequence)!=Some(after.cursor){return Err(bad());}
        let mut cursor=self.cursor;let mut acknowledgements=0;
        for packet in history{if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}cursor=packet.sequence;
            crate::economic_resources::complete_native_packet(codec,packet).map_err(|e|e.to_string())?;
            if packet.command==ack.command{if packet.sequence!=ack.sequence||packet.body!=ack.body{ return Err("活动有重复或外来应答，未结清".into());}acknowledgements+=1;}
            if matches!(packet.command,10102|10310|10511){return Err("活动领取期间身份或物品发生冲突，保留待核实".into());}
        }
        if acknowledgements!=1{return Err(bad());}
        let before=self.balances()?;let next=after.balances()?;
        for id in before.keys().chain(next.keys()).chain(awards.keys()).copied().collect::<BTreeSet<_>>(){
            if before.get(&id).copied().unwrap_or(0).checked_add(awards.get(&id).copied().unwrap_or(0))!=Some(next.get(&id).copied().unwrap_or(0)){return Err("活动完整背包或货币到账不等于实际交付奖励".into());}
        }
        for(command,bag)in &self.bags{let fresh=after.bags.get(command).ok_or_else(bad)?;
            if bag.volume!=fresh.volume||bag.open_times!=fresh.open_times{return Err(bad());}
            for(id,row)in &bag.items{let new=fresh.items.get(id).ok_or_else(bad)?;let count=number(new,"quantity")?;if count<number(row,"quantity")?{return Err(bad());}
                let mut expected=row.clone();expected["quantity"]=json!(count);if new!=&expected{return Err(bad());}}
        }
        let labels=crate::pyramid::Rules::bundled()?.asset_labels;
        for(key,value)in object(&self.assets)?{let gain=labels.iter().find(|(_,label)|label.as_str()==key).and_then(|(bid,_)|awards.get(bid)).copied().unwrap_or(0);
            if value.as_u64().ok_or_else(bad)?.checked_add(gain)!=after.assets.get(key).and_then(Value::as_u64){return Err(bad());}}
        self.replay(codec,after,history,awards,windows)?;
        Ok(json!({"allLootVerified":true,"rewards":awards,"before":self,"after":after,"ackSequence":ack.sequence,"through":after.cursor,"completedReadWindows":windows.iter().map(|window|window.evidence()).collect::<Vec<_>>()}))
    }
    fn replay(&self,codec:&Codec,after:&Self,history:&[Packet],awards:&BTreeMap<u32,u64>,windows:&[crate::transport::festivalclaim_read::CompletedReadWindow])->Result<()>{
        let labels=crate::pyramid::Rules::bundled()?.asset_labels;let mut wallet=self.assets.clone();let mut bags=self.bags.clone();
        let mut holiday=crate::pyramid::holiday(codec,&self.holiday)?;let mut gains=BTreeMap::<u32,u64>::new();
        let mut gain=|bid:u32,count:u64|->Result<()>{if count==0{return Ok(());}let total=gains.entry(bid).or_default();*total=total.checked_add(count).ok_or_else(bad)?;
            if *total>awards.get(&bid).copied().unwrap_or(0){return Err("活动领取期间出现额外收入，不能归因于本次奖励".into());}Ok(())};
        let mut supplements=BTreeSet::new();
        for(index,packet)in history.iter().enumerate(){let value=crate::economic_resources::complete_native_packet(codec,packet).map_err(|error|error.to_string())?;
            match packet.command{
                10301=>if value!=&after.role{return Err(bad());},
                10302|10305=>{
                    let updates:Vec<(String,Value)>=if packet.command==10302{object(value)?.iter().map(|(key,value)|(key.clone(),value.clone())).collect()}else{
                        let mut ids=BTreeSet::new();array(value,"assets")?.iter().map(|row|{let id=number(row,"label")?;if !ids.insert(id){return Err(bad());}Ok((labels.get(&id).ok_or_else(bad)?.clone(),row["val"].clone()))}).collect::<Result<_>>()?
                    };
                    for(key,next)in updates{let was=wallet.get(&key).and_then(Value::as_u64).ok_or_else(bad)?;let now=next.as_u64().ok_or_else(bad)?;if now<was{return Err("免费活动领取期间有货币减少，未以净增掩盖消耗".into());}
                        if now>was{let bid=*labels.iter().find(|(_,label)|**label==key).ok_or_else(bad)?.0;gain(bid,now-was)?;}wallet[&key]=next;}
                },
                10350|10351=>{let mut ids=BTreeSet::new();for row in array(value,"holiday_assets")?{let id=number(row,"id")?;let now=number(row,"val")?;
                    if id==0||!ids.insert(id){return Err(bad());}let was=holiday.get(&id).copied().unwrap_or(0);if now<was{return Err(bad());}gain(id,u64::from(now-was))?;holiday.insert(id,now);}
                    if packet.command==10350{if holiday.iter().any(|(id,amount)|*amount>0&&!ids.contains(id)){return Err("活动完整货币目录暂时丢失原余额，未以随后返还结清".into());}holiday.retain(|id,_|ids.contains(id));}
                },
                10500..=10503=>{
                    let command=packet.command;let supplement=match command{10500=>Some(10504),10501=>Some(10505),_=>None};
                    let mut page=vec![packet.clone()];
                    let matched=windows.iter().filter(|window|window.command()==command&&window.packets().iter().any(|header|header.command==command&&header.sequence==packet.sequence&&header.body==packet.body)).collect::<Vec<_>>();
                    if matched.len()>1{return Err(bad());}
                    if let Some(window)=matched.first(){
                        window.require(history)?;
                        for later in window.packets().iter().filter(|later|Some(later.command)==supplement){
                            if later.sequence<=packet.sequence||!supplements.insert(later.sequence){return Err(bad());}page.push(later.clone());
                        }
                    }
                    // An unsolicited full header is a complete snapshot at
                    // that point. Future packets cannot repair its old state.

                    let next=Bag::observe(codec,command,&page)?;let old=bags.get(&command).ok_or_else(bad)?;
                    if old.volume!=next.volume||old.open_times!=next.open_times{return Err(bad());}
                    for(id,previous)in &old.items{
                        let current=next.items.get(id).ok_or("活动完整背包暂时丢失原物品，未以随后返还结清")?;
                        let was=number(previous,"quantity")?;let now=number(current,"quantity")?;if now<was{return Err(bad());}
                        let mut expected=previous.clone();expected["quantity"]=json!(now);if current!=&expected{return Err(bad());}gain(number(previous,"base_id")?,u64::from(now-was))?;
                    }
                    for(id,row)in &next.items{if !old.items.contains_key(id){let count=number(row,"quantity")?;if count==0{return Err(bad());}gain(number(row,"base_id")?,u64::from(count))?;}}
                    bags.insert(command,next);
                },
                10504|10505=>{if !supplements.contains(&packet.sequence){return Err("活动收到未绑定完整背包头的补包".into());}},
                10510|10512=>{
                    let mut ids=BTreeSet::new();for row in array(value,"item_list")?{
                        let command=if matches!(packet.command,10510|10512){match number(row,"storage")?{1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())}}else{match packet.command{10504=>10500,10505=>10501,command=>command}};
                        let id=number(row,"id")?;if id==0||!ids.insert((command,id)){return Err(bad());}
                        let fields=&codec.schema.recv.get(&command.to_string()).ok_or_else(bad)?.iter().find(|field|field.name=="item_list").ok_or_else(bad)?.fields;
                        let mut projected=serde_json::Map::new();for field in fields{projected.insert(field.name.clone(),row.get(&field.name).ok_or_else(bad)?.clone());}
                        for(key,value)in object(row)?{if key=="storage"||projected.contains_key(key){continue;}if !matches!(key.as_str(),"gemstones"|"holy_eqm_attr")||value.as_array().is_none_or(|items|!items.is_empty()){return Err(bad());}}
                        let next=Value::Object(projected);let bag=bags.get_mut(&command).ok_or_else(bad)?;let now=number(&next,"quantity")?;
                        if let Some(previous)=bag.items.get(&id){let was=number(previous,"quantity")?;if now<was{return Err(bad());}let mut expected=previous.clone();expected["quantity"]=json!(now);if next!=expected{return Err(bad());}gain(number(previous,"base_id")?,u64::from(now-was))?;}
                        else{if now==0{return Err(bad());}gain(number(&next,"base_id")?,u64::from(now))?;}bag.items.insert(id,next);
                    }
                },
                10511|10102|10310=>return Err(bad()),
                _=>{},
            }
        }
        if wallet!=after.assets||bags!=after.bags||holiday!=crate::pyramid::holiday(codec,&after.holiday)?{return Err("活动到账重放末态不等于独立完整快照".into());}
        drop(gain);for(bid,count)in awards{if gains.get(bid).copied().unwrap_or(0)!=*count{return Err("活动实际到账未覆盖全部交付奖励".into());}}Ok(())
    }
}
