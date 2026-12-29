use super::*;
use crate::{codec::Codec,transport::Packet,login::gateway::Role};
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
    fn parse(codec:&Codec,command:u16,packets:&[&Packet])->Result<Self>{let mut header=None;let mut items=BTreeMap::new();let mut supplements=BTreeSet::new();for packet in packets{let value=native(codec,packet)?;if packet.command==command{if header.replace((uint(value,"volume")?,uint(value,"open_times")?)).is_some(){return Err(bad());}}
        else if !matches!((command,packet.command),(10500,10504)|(10501,10505))||header.is_none()||!supplements.insert(packet.body.to_vec()){return Err(bad());}
        let mut seen=BTreeSet::new();for row in rows(value,"item_list")?{let id=uint(row,"id")?;if id==0||uint(row,"base_id")?==0||!seen.insert(id)||items.get(&id).is_some_and(|old|old!=row){return Err(bad());}uint(row,"quantity")?;items.entry(id).or_insert_with(||row.clone());}}
        let(volume,open_times)=header.ok_or_else(bad)?;Ok(Self{volume,open_times,items})}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot{pub(crate) base:Base,pub(crate) rooms:RoomList,pub(crate) team:Team,pub(crate) chests:Chests,pub(crate) shop:Shop,pub(crate) buffs:Value,pub(crate) skills:Value,pub(crate) idle:Value,pub(crate) role:Value,pub(crate) assets:Value,pub(crate) bags:BTreeMap<u16,Bag>,pub(crate) roster:Value,pub(crate) time:u32,pub(crate) cursor:u64}
impl Snapshot{
    pub(crate) fn evidence(&self)->Value{json!(self)}
    pub(crate) fn money(&self,bid:u32)->Result<u64>{let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;if let Some(label)=labels.get(&bid){return self.assets[label].as_u64().ok_or_else(bad);}self.bags.values().flat_map(|bag|bag.items.values()).filter(|row|row["base_id"]==bid).try_fold(0u64,|sum,row|sum.checked_add(u64::from(uint(row,"quantity")?)).ok_or_else(bad))}
    pub(crate) fn plan(&self, options: &Options, progress: &Progress, detail: Option<&Detail>) -> Result<Selection> {
        if !self.base.open(i64::from(self.time)) { return Ok(Selection::Finished); }
        let selection = choose(&self.base, &self.rooms, &self.team, &self.chests, &self.roster, options, progress, detail)?;
        if let Selection::Action(plan) = &selection {
            for (&bid, &cost) in &plan.costs {
                let held = self.money(bid)?;
                if held < cost {
                    let reason = match (plan.phase, bid) {
                        (Phase::ItemChest, 10152) => super::plan::KEY_MISSING.to_owned(),
                        (Phase::Guess, 3) => format!("猜拳需要{cost}钻石，当前{held}"),
                        (Phase::Guess, 1) => format!("猜拳需要{cost}金币，当前{held}"),
                        _ => format!("道具{bid}需要{cost}，当前{held}，未补购"),
                    };
                    return Ok(Selection::Deferred(plan.room, reason));
                }
            }
        }
        Ok(selection)
    }

    pub(crate) fn incomplete_reason(&self, progress: &Progress, options: &Options) -> Result<Option<String>> {
        for (key, reason) in &progress.deferred {
            let (floor, id) = key.split_once(':').ok_or_else(bad)?;
            if floor.parse::<u8>().map_err(|_| bad())? == self.base.floor {
                let id = id.parse().map_err(|_| bad())?;
                if self.rooms.find(id).is_ok_and(|room| progress.optional_guess(&self.base, room, options)) {
                    continue;
                }
            }
            return Ok(Some(format!("第{floor}层第{id}房：{reason}")));
        }
        let open = self.rooms.values.iter().find(|room| {
            [1, 2].contains(&room.status) && !room.portal()
                && !(progress.skip_shop && room.optional_shop())
                && !progress.browsed.contains(&(self.base.floor, room.id))
                && !progress.optional_guess(&self.base, room, options)
        });
        if self.base.all && !self.base.next_floor()? && open.is_none() { return Ok(None); }
        let reason = if progress.rooms >= options.max_rooms {
            format!("已达到本次{}房上限", options.max_rooms)
        } else if let Some(room) = open {
            format!("第{}层第{}房仍未完成", self.base.floor, room.id)
        } else {
            format!("第{}层尚未收到全程完成标记", self.base.floor)
        };
        Ok(Some(reason))
    }
}
pub(crate) fn native<'a>(codec:&Codec,packet:&'a Packet)->Result<&'a Value>{let expected=Codec::bundled().map_err(|_|bad())?;if codec.schema.recv.get(&packet.command.to_string())!=expected.schema.recv.get(&packet.command.to_string()){return Err(bad());}crate::economic_resources::complete_native_packet(codec,packet).map_err(|_|bad())}
pub(crate) const READ_COMMANDS:[u16;20]=[1199,10300,10500,10501,10502,1199,10503,20600,20602,20604,1199,20601,20609,20632,20634,1199,11000,20030,20600,1199];
pub(crate) const MERCHANT_READ_COMMANDS:[u16;11]=[1199,10300,10500,10501,10502,1199,10503,20600,20632,20600,1199];
pub(crate) fn snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read])->Result<Snapshot>{
    read_snapshot(codec,role,packets,reads,&READ_COMMANDS)
}
pub(crate) fn merchant_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read])->Result<Snapshot>{
    read_snapshot(codec,role,packets,reads,&MERCHANT_READ_COMMANDS)
}
fn read_snapshot(codec:&Codec,role:&Role,packets:&[Packet],reads:&[Read],commands:&[u16])->Result<Snapshot>{
    let merchant=commands==MERCHANT_READ_COMMANDS;
    if reads.len()!=commands.len()||packets.is_empty()||packets.len()>8192{return Err(bad());}let mut floor=reads[0].floor;let mut previous=None;let mut values=BTreeMap::new();let mut bags=BTreeMap::new();let mut bases=vec![];let mut roster=BTreeMap::<u32,Value>::new();let mut roster_header=None;let mut stamps=BTreeMap::<u16,u64>::new();let mut passive=vec![];let mut clock=None;
    for(read,&command)in reads.iter().zip(commands){if read.command!=command||read.floor!=floor||read.through<=floor||read.body!=codec.encode(command,&json!({})).map_err(|_|bad())?{return Err(bad());}
        if let Some(next)=crate::usegift::outbound(codec,command,&read.wire,&read.body)?{if previous.is_some_and(|(index,time):(u32,u32)|next.0!=index+1||next.1<time){return Err(bad());}previous=Some(next);}
        let mut related=vec![];let mut cursor=floor;for packet in packets.iter().filter(|packet|packet.sequence>floor&&packet.sequence<=read.through){if cursor.checked_add(1)!=Some(packet.sequence){return Err(bad());}cursor=packet.sequence;native(codec,packet)?;
            if packet.command==command||command==10300&&[10301,10302].contains(&packet.command)||matches!((command,packet.command),(10500,10504)|(10501,10505)){related.push(packet);}
            // Presence, arena notifications, chat and achievement notices
            // can arrive mid-read. None can substitute for a required reply.
            else if matches!(packet.command,13301|12741|12761|27222|27227|25811){continue;}
            // A full roster supersedes preceding attribute changes. A change
            // after the first roster chunk still invalidates the read.
            else if packet.command==11007 && !merchant && !stamps.contains_key(&11000)
                && (command!=11000 || related.is_empty()){continue;}
            else if matches!(packet.command,10305|10510..=10512)||!merchant&&matches!(packet.command,20603|20606|20624|20625){passive.push(packet);}else{return Err(bad());}}
        if cursor!=read.through||related.is_empty(){return Err(bad());}
        if [10500,10501,10502,10503].contains(&command){bags.insert(command,Bag::parse(codec,command,&related)?);stamps.insert(command,related.last().ok_or_else(bad)?.sequence);}
        else if command==10300{if related.len()!=2||related[0].command!=10301||related[1].command!=10302{return Err(bad());}let actual=native(codec,related[0])?;if !crate::login::gateway::valid_role_base(actual)||actual["rid"]!=role.rid||actual["srv_id"]!=role.server_id||actual["name"]!=role.name{return Err(bad());}let money=native(codec,related[1])?;if !crate::login::gateway::valid_assets(money){return Err(bad());}values.insert(10301,actual.clone());values.insert(10302,money.clone());stamps.insert(10301,related[0].sequence);stamps.insert(10302,related[1].sequence);}
        else if command==11000{let mut full=BTreeSet::new();for packet in related{let value=native(codec,packet)?;let header=(uint(value,"num")?,uint(value,"buy_num")?);if header.0==0||roster_header.is_some_and(|old|old!=header)||!full.insert(packet.body.to_vec()){return Err(bad());}roster_header=Some(header);uint(value,"sort_type")?;let mut seen=BTreeSet::new();for row in rows(value,"partners")?{let id=uint(row,"partner_id")?;if id==0||uint(row,"bid")?==0||!seen.insert(id)||roster.get(&id).is_some_and(|old|old!=row){return Err(bad());}roster.insert(id,row.clone());}stamps.insert(11000,packet.sequence);}if roster.len()>roster_header.ok_or_else(bad)?.0 as usize{return Err(bad());}}
        else{if related.len()!=1||related[0].command!=command{return Err(bad());}let value=native(codec,related[0])?.clone();if command==20600{bases.push(Base::parse(value.clone())?);}if command==1199{let now=uint(&value,"time")?;if clock.is_some_and(|old|now<old){return Err(bad());}clock=Some(now);}else{values.insert(command,value);}stamps.insert(command,related[0].sequence);}
        floor=read.through;
    }
    if packets.last().map(|packet|packet.sequence)!=Some(floor)||packets.first().map(|packet|packet.sequence)!=Some(reads[0].floor+1)||bases.len()!=2||bases[0]!=bases[1]{return Err(bad());}
    let time=clock.ok_or_else(bad)?;let base=bases.pop().ok_or_else(bad)?;values.remove(&20600);
    if merchant {
        if !base.consumption_current(i64::from(time)){return Err(bad());}
        // The merchant has no room, team or battle observations. These empty
        // placeholders never grant a general exploration plan.
        let snapshot=Snapshot {
            base, shop:Shop::parse(values.remove(&20632).ok_or_else(bad)?)?,
            role:values.remove(&10301).ok_or_else(bad)?,assets:values.remove(&10302).ok_or_else(bad)?,
            bags,time,cursor:floor,
            rooms:RoomList{raw:Value::Null,values:vec![]},team:Team{raw:Value::Null,current:0,heroes:BTreeMap::new()},
            chests:Chests{raw:Value::Null,kills:0,states:BTreeMap::new()},
            buffs:Value::Null,skills:Value::Null,idle:Value::Null,roster:Value::Null,
        };
        if !values.is_empty(){return Err(bad());}
        close_passive(codec,&snapshot,&stamps,&passive)?;
        return Ok(snapshot);
    }
    let room_raw=values.remove(&20602).ok_or_else(bad)?;let team=Team::parse(values.remove(&20604).ok_or_else(bad)?)?;let rooms=RoomList::parse(room_raw,team.heroes.is_empty())?;
    let chests=Chests::parse(values.remove(&20634).ok_or_else(bad)?)?;let shop=Shop::parse(values.remove(&20632).ok_or_else(bad)?)?;let buffs=values.remove(&20601).ok_or_else(bad)?;for key in["buff_list","holiday_buff_list"]{let mut ids=BTreeSet::new();for row in rows(&buffs,key)?{if !ids.insert(uint(row,"bid")?){return Err(bad());}uint(row,"time")?;}}
    let skills=values.remove(&20609).ok_or_else(bad)?;let mut ids=BTreeSet::new();for row in rows(&skills,"skill_list")?{if uint(row,"bid")?==0||!ids.insert(uint(row,"bid")?){return Err(bad());}uint(row,"num")?;uint(row,"use_count")?;}
    let idle=values.remove(&20030).ok_or_else(bad)?;if uint(&idle,"is_in_combat")?>1{return Err(bad());}let(cap,bought)=roster_header.ok_or_else(bad)?;let roster=json!({"num":cap,"buy_num":bought,"sort_type":0,"partners":roster.into_values().collect::<Vec<_>>()});
    let snapshot=Snapshot{base,rooms,team,chests,shop,buffs,skills,idle,role:values.remove(&10301).ok_or_else(bad)?,assets:values.remove(&10302).ok_or_else(bad)?,bags,roster,time,cursor:floor};if !values.is_empty(){return Err(bad());}
    close_passive(codec,&snapshot,&stamps,&passive)?;Ok(snapshot)
}
fn close_passive(codec:&Codec,snapshot:&Snapshot,stamps:&BTreeMap<u16,u64>,packets:&[&Packet])->Result<()>{let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;for packet in packets{let value=native(codec,packet)?;let after=|command|stamps.get(&command).is_some_and(|sequence|packet.sequence>*sequence);match packet.command{
    20603 if after(20602)=>for row in rows(value,"room_list")?{if &snapshot.rooms.find(uint(row,"id")? as u8)?.raw!=row{return Err(bad());}},
    10305 if after(10302)=>for row in rows(value,"assets")?{if snapshot.assets.get(labels.get(&uint(row,"label")?).ok_or_else(bad)?)!=row.get("val"){return Err(bad());}},
    10510|10512=>for row in rows(value,"item_list")?{let command=match uint(row,"storage")?{1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())};if after(command){let actual=snapshot.bags.get(&command).and_then(|bag|bag.items.get(&uint(row,"id").ok()?)).ok_or_else(bad)?;for field in &codec.schema.recv[&command.to_string()].iter().find(|field|field.name=="item_list").ok_or_else(bad)?.fields{if actual.get(&field.name)!=row.get(&field.name){return Err(bad());}}}},
    10511=>for row in rows(value,"item_list")?{let command=match uint(row,"storage")?{1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())};if after(command)&&snapshot.bags.get(&command).is_none_or(|bag|bag.items.contains_key(&uint(row,"id").unwrap_or(0))){return Err(bad());}},
    _=>{},
}}Ok(())}
