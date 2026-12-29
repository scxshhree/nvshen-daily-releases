use super::*;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Base{pub(crate) raw:Value,pub(crate) floor:u8,pub(crate) map:u8,pub(crate) start:u32,pub(crate) end:u32,pub(crate) pass:u8,pub(crate) count:u8,pub(crate) all:bool,pub(crate) boss:bool}
impl Base{
    pub(crate) fn parse(raw:Value)->Result<Self>{let expected=BTreeSet::from(["pass_id","pass_num","id","room","is_kill_boss","map_id","is_all_finish","start_time","end_time","current_id"]);if raw.as_object().ok_or_else(bad)?.keys().map(String::as_str).collect::<BTreeSet<_>>()!=expected{return Err(bad());}for key in expected{let value=uint(&raw,key)?;let max=if["start_time","end_time"].contains(&key){u32::MAX}else if["is_kill_boss","is_all_finish"].contains(&key){1}else{255};if value>max{return Err(bad());}}
        let start=uint(&raw,"start_time")?;let end=uint(&raw,"end_time")?;if start>0&&end>0&&end<start{return Err(bad());}Ok(Self{floor:uint(&raw,"id")? as u8,map:uint(&raw,"map_id")? as u8,pass:uint(&raw,"pass_id")? as u8,count:uint(&raw,"pass_num")? as u8,all:raw["is_all_finish"]==1,boss:raw["is_kill_boss"]==1,start,end,raw})}
    pub(crate) fn open(&self,now:i64)->bool{now>=0&&i64::from(self.start)<=now&&(self.end==0||now<i64::from(self.end))}
    pub(crate) fn same_cycle(&self,next:&Self,now:i64)->Result<()>{if self.start!=next.start||self.end!=next.end||!next.open(now)||next.pass<self.pass{return Err(bad());}Ok(())}
    pub(crate) fn same_floor(&self,next:&Self,now:i64)->Result<()>{self.same_cycle(next,now)?;if self.floor!=next.floor||self.map!=next.map||next.count<self.count{return Err(bad());}Ok(())}
    pub(crate) fn consumption_current(&self,now:i64)->bool{self.open(now)&&(self.start==0||self.end!=0)&&(self.end==0||now<i64::from(self.end)-60)}
    pub(crate) fn next_floor(&self)->Result<bool>{Ok(Rules::bundled()?.floor(u32::from(self.floor)+1).is_some())}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Room{pub(crate) id:u8,pub(crate) status:u8,pub(crate) event:u32,pub(crate) locked:bool,pub(crate) raw:Value}
impl Room{
    pub(crate) fn parse(raw:Value)->Result<Self>{let id=uint(&raw,"id")?;let status=uint(&raw,"status")?;let event=uint(&raw,"evt_id")?;let lock=uint(&raw,"lock")?;if id==0||id>255||status>3||lock>1{return Err(bad());}if status==2{Rules::bundled()?.event(event)?;}Ok(Self{id:id as u8,status:status as u8,event,locked:lock==1,raw})}
    pub(crate) fn optional_shop(&self) -> bool {
        self.status == 2 && Rules::bundled().and_then(|rules| rules.kind(self.event)).ok() == Some(14)
    }
    pub(crate) fn portal(&self)->bool{Rules::bundled().and_then(|rules|rules.kind(self.event)).ok()==Some(9)}
    pub(crate) fn completed(&self,next:&Self,before:&Base,after:&Base)->Result<()>{if self.id!=next.id||next.status!=3{return Err(bad());}if self.event!=next.event&&!(Rules::bundled()?.monster(self.event)?&&next.portal()&&!before.boss&&after.boss){return Err(bad());}Ok(())}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct RoomList{pub(crate) raw:Value,pub(crate) values:Vec<Room>}
impl RoomList{
    pub(crate) fn parse(raw:Value,allow_empty:bool)->Result<Self>{let mut seen=BTreeSet::new();let mut values=Vec::new();for row in rows(&raw,"room_list")?{let room=Room::parse(row.clone())?;if !seen.insert(room.id){return Err(bad());}values.push(room);}if values.len()>255||!allow_empty&&values.is_empty(){return Err(bad());}values.sort_by_key(|room|room.id);Ok(Self{raw,values})}
    pub(crate) fn find(&self,id:u8)->Result<&Room>{self.values.iter().find(|room|room.id==id).ok_or_else(bad)}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Team{pub(crate) raw:Value,pub(crate) current:u32,pub(crate) heroes:BTreeMap<u32,Value>}
impl Team{
    pub(crate) fn parse(raw:Value)->Result<Self>{let current=uint(&raw,"id")?;uint(&raw,"combat_num")?;let mut heroes=BTreeMap::new();let mut bids=BTreeSet::new();for row in rows(&raw,"partners")?{let id=uint(row,"partner_id")?;let bid=uint(row,"bid")?;if id==0||bid==0||heroes.insert(id,row.clone()).is_some()||!bids.insert(bid)||uint(row,"hp")?==0{return Err(bad());}uint(row,"now_hp")?;uint(row,"power")?;}
        if heroes.len()>5||!heroes.is_empty()&&current!=0&&!heroes.contains_key(&current){return Err(bad());}Ok(Self{raw,current,heroes})}
    pub(crate) fn fighter(&self)->Result<Option<u32>>{if self.heroes.is_empty(){return Err(bad());}if self.heroes.get(&self.current).is_some_and(|hero|hero["now_hp"].as_u64().is_some_and(|hp|hp>0)){return Ok(Some(self.current));}Ok(self.heroes.iter().filter(|(_,hero)|hero["now_hp"].as_u64().is_some_and(|hp|hp>0)).max_by_key(|(id,hero)|(hero["power"].as_u64(),hero["now_hp"].as_u64(),std::cmp::Reverse(**id))).map(|(id,_)|*id))}
    pub(crate) fn same_members(&self,next:&Self,allow_health:bool)->Result<()>{if self.heroes.keys().ne(next.heroes.keys()){return Err(bad());}for(id,hero)in &self.heroes{let mut wanted=hero.clone();if allow_health{wanted["now_hp"]=next.heroes[id]["now_hp"].clone();}if wanted!=next.heroes[id]{return Err(bad());}}Ok(())}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Chests{pub(crate) raw:Value,pub(crate) kills:u32,pub(crate) states:BTreeMap<u8,u8>}
impl Chests{
    pub(crate) fn parse(raw:Value)->Result<Self>{let kills=uint(&raw,"kill_mon")?;let mut states=BTreeMap::new();for row in rows(&raw,"list")?{let id=uint(row,"id")?;let status=uint(row,"status")?;if !(1..=5).contains(&id)||status>2||states.insert(id as u8,status as u8).is_some(){return Err(bad());}let(threshold,_)=Rules::bundled()?.chest(id)?;if status==1&&kills<threshold{return Err(bad());}}if states.len()!=5{return Err(bad());}Ok(Self{raw,kills,states})}
    pub(crate) fn next(&self)->Option<u8>{self.states.iter().find(|(_,status)|**status==1).map(|(id,_)|*id)}
    pub(crate) fn claimed(&self,next:&Self,id:u8)->Result<()>{if self.states.get(&id)!=Some(&1)||self.kills!=next.kills{return Err(bad());}let mut expected=self.states.clone();expected.insert(id,2);if next.states!=expected{return Err(bad());}Ok(())}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shop{pub(crate) raw:Value,pub(crate) catalog:BTreeMap<u32,Value>}
impl Shop{
    pub(crate) fn parse(raw:Value)->Result<Self>{let mut catalog=BTreeMap::new();for row in rows(&raw,"list")?{let id=uint(row,"id")?;let pay=uint(row,"pay_type")?;if id==0||pay==0||pay==15||uint(row,"bid")?==0||uint(row,"num")?==0||uint(row,"is_buy")?>1||uint(row,"discount")?>10||catalog.insert(id,row.clone()).is_some(){return Err(bad());}uint(row,"pay_val")?;}Ok(Self{raw,catalog})}
    pub(crate) fn target(&self,id:u32)->Result<&Value>{let row=self.catalog.get(&id).ok_or_else(bad)?;if id==0||id>255||row["is_buy"]!=0{return Err(bad());}Ok(row)}
    pub(crate) fn bought(&self,next:&Self,id:u32)->Result<()>{let _=self.target(id)?;let mut expected=self.catalog.clone();expected.get_mut(&id).ok_or_else(bad)?["is_buy"]=json!(1);if expected!=next.catalog{return Err(bad());}Ok(())}
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum DetailKind{Dialogue,Question,Shop}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Detail{pub(crate) kind:DetailKind,pub(crate) raw:Value,pub(crate) room:u8,pub(crate) floor:u8,pub(crate) event:u32,pub(crate) sequence:u64,pub(crate) body:Vec<u8>}
impl Detail{
    pub(crate) fn command(&self)->u16{match self.kind{DetailKind::Dialogue=>20627,DetailKind::Question=>20623,DetailKind::Shop=>20631}}
    pub(crate) fn current(&self,base:&Base,room:&Room)->Result<()>{if self.floor!=base.floor||self.room!=room.id||self.event!=room.event||self.sequence==0||self.body.is_empty(){return Err(bad());}match self.kind{DetailKind::Dialogue=>{if uint(&self.raw,"evt_id")?!=room.event{return Err(bad());}Rules::bundled()?.npc_free(room.event,uint(&self.raw,"id")?)?;},DetailKind::Question=>{let max=uint(&self.raw,"max")?;let num=uint(&self.raw,"num")?;let bid=uint(&self.raw,"bid")?;if !(1..=20).contains(&max)||num==0||num>max{return Err(bad());}if bid!=0{Rules::bundled()?.answer_choice(bid)?;}},DetailKind::Shop=>{if self.raw["type"]!=1{return Err(bad());}Shop::parse(self.raw.clone())?;}}Ok(())}
}
