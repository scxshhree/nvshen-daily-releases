use super::*;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Read{pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Control{pub(crate) trigger:u64,pub(crate) command:u16,pub(crate) floor:u64,pub(crate) through:u64,pub(crate) body:Vec<u8>,pub(crate) wire:Vec<u8>}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Bag{pub(crate) volume:u32,pub(crate) open_times:u32,pub(crate) items:BTreeMap<u32,Value>}
impl Bag{
    pub(crate) fn parse(codec:&Codec,command:u16,packets:&[Packet])->Result<Self>{let mut header=None;let mut items=BTreeMap::new();let mut supplements=BTreeSet::new();for packet in packets{let value=native(codec,packet)?;
        if packet.command==command{if header.is_some(){return Err(bad());}header=Some((number(value,"volume")?,number(value,"open_times")?));}
        else if !matches!((command,packet.command),(10500,10504)|(10501,10505))||header.is_none()||!supplements.insert(packet.body.to_vec()){return Err(bad());}
        let mut seen=BTreeSet::new();for row in array(value,"item_list")?{let id=number(row,"id")?;if id==0||number(row,"base_id")?==0||!seen.insert(id)||items.get(&id).is_some_and(|old|old!=row){return Err(bad());}number(row,"quantity")?;items.entry(id).or_insert_with(||row.clone());}}
        let(volume,open_times)=header.ok_or_else(bad)?;Ok(Self{volume,open_times,items})}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot{#[serde(default,skip_serializing_if="BTreeMap::is_empty")] pub(crate) links:BTreeMap<u32,u32>,pub(crate) cursor:u64,pub(crate) time:u32,pub(crate) cycle:Cycle,pub(crate) map:MapState,pub(crate) team:Team,pub(crate) heroes:Vec<Hero>,pub(crate) order:Value,pub(crate) buffs:Value,pub(crate) claimed:Value,pub(crate) idle:Value,pub(crate) role:Value,pub(crate) assets:Value,pub(crate) bags:BTreeMap<u16,Bag>,pub(crate) offer:Option<Offer>,pub(crate) terminal_double:bool}
impl Snapshot{
    pub(crate) fn evidence(&self)->Value{json!({"cycle":self.cycle.raw,"map":self.map.raw,"team":self.team.raw,"heroes":self.heroes.iter().map(|hero|hero.raw.clone()).collect::<Vec<_>>(),"order":self.order,"buffs":self.buffs,"claimed":self.claimed,"role":self.role,"assets":self.assets,"cursor":self.cursor,"time":self.time,"grantsReplay":false})}
    pub(crate) fn require_role(&self,role:&crate::login::gateway::Role)->Result<()>{if self.role["rid"]!=role.rid||self.role["srv_id"]!=role.server_id||self.role["name"]!=role.name||number(&self.role,"lev")?<30{return Err(bad());}Ok(())}
}
pub(crate) const READ_COMMANDS:[u16;17]=[1199,10300,10500,10501,10502,10503,11025,28602,28603,28612,28613,28616,28620,28625,20030,28602,1199];
const LEGACY:[u16;16]=[1199,10300,10500,10501,10502,10503,28602,28603,28612,28613,28616,28620,28625,20030,28602,1199];
pub(crate) fn native_snapshot(codec:&Codec,role:&crate::login::gateway::Role,packets:&[Packet],reads:&[Read])->Result<(Snapshot,u32)>{
    let commands:&[u16]=if reads.get(6).is_some_and(|r|r.command==11025){&READ_COMMANDS}else{&LEGACY};
    let mut bindings=BTreeMap::new();
    if reads.len()==commands.len()*2{
        let boundary=reads[commands.len()-1].through;let at=packets.partition_point(|packet|packet.sequence<=boundary);
        let(first,_)=native_snapshot(codec,role,&packets[..at],&reads[..commands.len()])?;
        let(mut second,time)=native_snapshot(codec,role,&packets[at..],&reads[commands.len()..])?;
        if reads[commands.len()].floor!=boundary||first.heroes.is_empty()||first.heroes.iter().any(|hero|hero.hp>0)||first.idle["is_in_combat"]!=0||time<first.time{return Err(bad());}
        let mut expected=first;expected.cursor=second.cursor;expected.time=second.time;
        if expected!=second{return Err(bad());}second.terminal_double=true;return Ok((second,time));
    }
    if reads.len()!=commands.len()||packets.is_empty()||packets.len()>8192{return Err(bad());}let mut floor=reads[0].floor;let mut values=BTreeMap::<u16,Value>::new();let mut bags=BTreeMap::new();let mut cycle=None;let mut previous_signed=None;let mut stamps=BTreeMap::new();let mut passive=Vec::new();let mut previous_time=None;
    for(read,command)in reads.iter().zip(commands.iter().copied()){if read.command!=command||read.floor!=floor||read.through<=floor||read.body!=codec.encode(command,&json!({})).map_err(|_|bad())?{return Err(bad());}
        if let Some(signed)=outbound(codec,command,&read.wire,&read.body)?{if let Some((index,time))=previous_signed{if index+1!=signed.0||signed.1<time{return Err(bad());}}previous_signed=Some(signed);}
        let selected=packets.iter().filter(|packet|packet.sequence>floor&&packet.sequence<=read.through).collect::<Vec<_>>();if selected.is_empty(){return Err(bad());}
        let mut expected=floor;for packet in &selected{if expected.checked_add(1)!=Some(packet.sequence){return Err(bad());}native(codec,packet)?;expected=packet.sequence;}if expected!=read.through{return Err(bad());}
        let mut reply=Vec::new();for packet in &selected{
            if packet.command==command||command==10300&&matches!(packet.command,10301|10302)||matches!((command,packet.command),(10500,10504)|(10501,10505)){reply.push(*packet);}
            else if matches!(packet.command,13301|12741|12761|27222|27227|25811|13017){continue;}
            else if packet.command==11007 && !stamps.contains_key(&28613) && (command!=28613 || reply.is_empty()) {array(native(codec,packet)?,"ref_partners")?;}
            else if matches!(packet.command,10305|10510..=10512|28606|28609|28618|28624|28626){passive.push(*packet);}
            else{return Err(bad());}
        }
        if (10500..=10503).contains(&command){bags.insert(command,Bag::parse(codec,command,&reply.iter().map(|packet|(*packet).clone()).collect::<Vec<_>>())?);stamps.insert(command,reply.last().ok_or_else(bad)?.sequence);}
        else if command==11025{
            if reply.is_empty(){return Err(bad());}
            for packet in reply {for row in array(native(codec,packet)?,"partners")? {
                let id=number(row,"partner_id")?;let other=number(row,"sp_bind")?;
                if id==0 || id==other || bindings.insert(id,other).is_some_and(|old|old!=other){return Err(bad());}
            }}
        }
        else if command==10300{if reply.len()!=2||reply[0].command!=10301||reply[1].command!=10302||!crate::login::gateway::valid_assets(reply[1].data.as_ref().ok_or_else(bad)?){return Err(bad());}values.insert(10301,native(codec,reply[0])?.clone());values.insert(10302,native(codec,reply[1])?.clone());stamps.insert(10301,reply[0].sequence);stamps.insert(10302,reply[1].sequence);}
        else{if reply.len()!=1||reply[0].command!=command{return Err(bad());}let value=native(codec,reply[0])?.clone();if command==1199{let observed=number(&value,"time")?;if previous_time.is_some_and(|previous|observed<previous){return Err(bad());}previous_time=Some(observed);}if command==28602{if let Some(first)=&cycle{if first!=&value{return Err(bad());}}else{cycle=Some(value.clone());}}values.insert(command,value);stamps.insert(command,reply[0].sequence);}
        floor=read.through;
    }
    if packets.last().map(|p|p.sequence)!=Some(floor)||packets.first().map(|p|p.sequence)!=reads.first().map(|r|r.floor+1){return Err(bad());}
    let time=number(&values.remove(&1199).ok_or_else(bad)?,"time")?;let cycle=Cycle::parse(values.remove(&28602).ok_or_else(bad)?,i64::from(time))?;
    let map=MapState::parse(values.remove(&28603).ok_or_else(bad)?)?;let team=Team::parse(values.remove(&28612).ok_or_else(bad)?,None)?;let heroes=Hero::parse(&values.remove(&28613).ok_or_else(bad)?)?;
    // Original initial order claim and Enter precede the first hero lookup.
    // Empty data grants no exhaustion or exploration plan.
    let order=values.remove(&28616).ok_or_else(bad)?;plan::order_targets(&order)?;let buffs=values.remove(&28620).ok_or_else(bad)?;for row in array(&buffs,"buffs")?{let id=number(row,"buff_id")?;Rules::bundled()?.buff(id)?;}
    let claimed=values.remove(&28625).ok_or_else(bad)?;let mut ids=BTreeSet::new();for row in array(&claimed,"item_list")?{if number(row,"base_id")?==0||!ids.insert(number(row,"base_id")?){return Err(bad());}number(row,"num")?;}
    let idle=values.remove(&20030).ok_or_else(bad)?;if number(&idle,"is_in_combat")?>1{return Err(bad());}
    let links=bindings.iter().filter_map(|(&id,&other)|(other!=0 && bindings.get(&other)==Some(&id)).then_some((id,other))).collect();
    let value=Snapshot{links,cursor:floor,time,cycle,map,team,heroes,order,buffs,claimed,idle,role:values.remove(&10301).ok_or_else(bad)?,assets:values.remove(&10302).ok_or_else(bad)?,bags,offer:None,terminal_double:false};value.require_role(role)?;if !values.is_empty(){return Err(bad());}
    close_passive(codec,&value,&stamps,&passive)?;Ok((value,time))
}

fn close_passive(codec:&Codec,snapshot:&Snapshot,stamps:&BTreeMap<u16,u64>,packets:&[&Packet])->Result<()>{
    let after=|packet:&Packet,command:u16|stamps.get(&command).is_some_and(|sequence|packet.sequence>*sequence);
    let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;
    for packet in packets{let value=native(codec,packet)?;match packet.command{
        10305 if after(packet,10302)=>{let mut seen=BTreeSet::new();for row in array(value,"assets")?{let id=number(row,"label")?;if !seen.insert(id)||snapshot.assets.get(labels.get(&id).ok_or_else(bad)?)!=row.get("val"){return Err(bad());}}},
        10510|10512=>{for row in array(value,"item_list")?{let command=storage(number(row,"storage")?)?;if after(packet,command){let actual=snapshot.bags.get(&command).and_then(|bag|bag.items.get(&number(row,"id").ok()?)).ok_or_else(bad)?;
            let fields=&codec.schema.recv.get(&command.to_string()).ok_or_else(bad)?.iter().find(|field|field.name=="item_list").ok_or_else(bad)?.fields;
            for field in fields{if actual.get(&field.name)!=row.get(&field.name){return Err(bad());}}}}},
        10511=>{for row in array(value,"item_list")?{let command=storage(number(row,"storage")?)?;if after(packet,command)&&snapshot.bags.get(&command).is_none_or(|bag|bag.items.contains_key(&number(row,"id").unwrap_or(0))){return Err(bad());}}},
        28606 if after(packet,28603)=>{if number(value,"floor")?!=snapshot.map.floor||number(value,"line")?!=snapshot.map.line||number(value,"index")?!=snapshot.map.index{return Err(bad());}for row in array(value,"tile_list")?{let tile=snapshot.map.tile(number(row,"line")?,number(row,"index")?)?;if &tile.raw!=row{return Err(bad());}}},
        28609 if after(packet,28613)=>{let mut seen=BTreeSet::new();for row in array(value,"partners")?{let key=(number(row,"flag")?,number(row,"partner_id")?);if !seen.insert(key)||snapshot.heroes.iter().find(|hero|u32::from(hero.flag)==key.0&&hero.id==key.1).is_none_or(|hero|row["hp_per"]!=hero.hp){return Err(bad());}}},
        28624 if after(packet,28603)=>if value["is_can_reward"]!=snapshot.map.can_reward as u8||value["is_reward"]!=snapshot.map.claimed as u8{return Err(bad());},
        _=>{},
    }}Ok(())
}
fn storage(value:u32)->Result<u16>{match value{1=>Ok(10500),3=>Ok(10501),4=>Ok(10502),5=>Ok(10503),_=>Err(bad())}}
