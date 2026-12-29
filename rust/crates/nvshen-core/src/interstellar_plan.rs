use super::*;
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub(crate) enum Phase{Enter,SaveTeam,Offer,SelectShop,ChooseRelic,FreeHire,AbandonShop,Fight,Recover,Revive,Chest,Next,Order}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Offer{pub(crate) command:u16,pub(crate) sequence:u64,pub(crate) body:Vec<u8>,pub(crate) raw:Value,pub(crate) informational:bool}
impl Offer{
    pub(crate) fn capture(codec:&Codec,packet:&Packet,map:&MapState,tile:&Tile,informational:bool)->Result<Self>{
        let value=Self{command:packet.command,sequence:packet.sequence,body:packet.body.to_vec(),raw:native(codec,packet)?.clone(),informational};value.require(map,tile)?;Ok(value)
    }
    pub(crate) fn require(&self,map:&MapState,tile:&Tile)->Result<()>{
        let packet=Packet{command:self.command,sequence:self.sequence,body:self.body.clone().into(),data:Some(self.raw.clone()),tail:Vec::new().into()};
        if self.sequence==0||native(Codec::bundled().map_err(|_|bad())?,&packet)?!=&self.raw||number(&self.raw,"line")?!=tile.line||number(&self.raw,"index")?!=tile.index{return Err(bad());}match self.command{28614=>{if number(&self.raw,"floor")?!=map.floor{return Err(bad());}array(&self.raw,"ext_list")?;},28621=>{if number(&self.raw,"is_select")?>1{return Err(bad());}array(&self.raw,"item_list")?;},28622=>{array(&self.raw,"planes_load_partner")?;},_=>return Err(bad())}Ok(())}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress{pub(crate) entered_floor:Option<u32>,pub(crate) completed_floors:BTreeSet<u32>,pub(crate) rounds:u16,pub(crate) order_checks:u8,pub(crate) initial_order_done:bool,pub(crate) terminal:bool,pub(crate) exhausted:bool,pub(crate) confirmed:u32,pub(crate) battles:u32,pub(crate) wins:u32,pub(crate) losses:u32,pub(crate) chain:Vec<String>}
impl Progress{
    pub(crate) fn initial()->Self{Self{entered_floor:None,completed_floors:BTreeSet::new(),rounds:0,order_checks:0,initial_order_done:false,terminal:false,exhausted:false,confirmed:0,battles:0,wins:0,losses:0,chain:Vec::new()}}
    pub(crate) fn validate(&self,options:&Options)->Result<()>{if self.rounds>options.rounds||self.order_checks>2||self.completed_floors.len()>usize::from(options.floors)||self.completed_floors.iter().any(|floor|!(1..=3).contains(floor))||self.chain.len()!=self.confirmed as usize||self.battles!=self.wins.checked_add(self.losses).ok_or_else(bad)?||self.chain.iter().collect::<BTreeSet<_>>().len()!=self.chain.len(){return Err(bad());}Ok(())}
    pub(crate) fn observed(&self,snapshot:&Snapshot,options:&Options)->Result<Self>{
        self.validate(options)?;let mut next=self.clone();
        if snapshot.map.floor>0{let first=next.entered_floor.get_or_insert(snapshot.map.floor);if snapshot.map.floor<*first{return Err(bad());}}
        if snapshot.map.claimed{next.completed_floors.insert(snapshot.map.floor);}
        next.terminal=snapshot.map.floor==3&&snapshot.map.claimed;
        if snapshot.terminal_double{if snapshot.heroes.is_empty()||snapshot.heroes.iter().any(|hero|hero.hp>0)||snapshot.idle["is_in_combat"]!=0{return Err(bad());}next.exhausted=true;}
        if !next.initial_order_done&&order_targets(&snapshot.order)?.0.is_empty(){next.initial_order_done=true;}
        next.validate(options)?;Ok(next)
    }
    pub(crate) fn advance(&self,plan:&Plan,attempt:&str,loss:bool)->Result<Self>{if attempt.len()!=32||uuid::Uuid::parse_str(attempt).map_or(true,|id|id.is_nil()||id.simple().to_string()!=attempt)||self.chain.iter().any(|old|old==attempt){return Err(bad());}let mut next=self.clone();next.confirmed=next.confirmed.checked_add(1).ok_or_else(bad)?;next.chain.push(attempt.into());match plan.phase{Phase::Fight=>{next.rounds=next.rounds.checked_add(1).ok_or_else(bad)?;next.battles+=1;if loss{next.losses+=1;}else{next.wins+=1;}},Phase::ChooseRelic|Phase::FreeHire|Phase::AbandonShop|Phase::Recover|Phase::Revive|Phase::Next=>{next.rounds=next.rounds.checked_add(1).ok_or_else(bad)?;},Phase::Order=>{next.order_checks+=1;next.initial_order_done=true;},_=>{}}Ok(next)}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan{pub(crate) phase:Phase,pub(crate) cycle:u32,pub(crate) floor:u32,pub(crate) line:u32,pub(crate) index:u32,pub(crate) event:u32,pub(crate) body:Value,pub(crate) progress:Progress,pub(crate) rewards:BTreeMap<u32,u64>,pub(crate) expected_marks:Vec<(u32,String)>}
fn relic_event(event:u32)->bool {
    Rules::bundled().and_then(|rules|rules.kind(event)).ok()==Some(6)
}
#[test]
fn interstellar_relic_event_config() {
    for id in [3021,3022,3023] { assert!(relic_event(id),"{id}"); }
    for id in [811101,811004,u32::MAX] { assert!(!relic_event(id),"{id}"); }
}
impl Plan{
    pub(crate) fn is_relic_offer(&self)->bool {
        self.phase==Phase::Offer && self.body["action"]==0 && relic_event(self.event)
    }
    pub(crate) fn command(&self)->u16{match self.phase{Phase::Enter=>28601,Phase::SaveTeam=>28611,Phase::Chest=>28605,Phase::Next=>28604,Phase::Order=>28617,_=>28600}}
    pub(crate) fn clock_valid(&self,now:i64)->bool{now>=0&&now<i64::from(self.cycle)-600}
    pub(crate) fn is_fight(&self)->bool{self.phase==Phase::Fight}
    pub(crate) fn values(&self)->&Value{&self.body}
    pub(crate) fn tail_order(snapshot:&Snapshot,options:&Options,progress:&Progress)->Result<Option<Self>>{
        progress.validate(options)?;if !options.claim_order||progress.order_checks>=2||!options.writes()||Self::build(snapshot,options,progress)?.is_some(){return Ok(None);}
        let(expected,rewards)=order_targets(&snapshot.order)?;if expected.is_empty(){return Ok(None);}
        Ok(Some(Self{phase:Phase::Order,cycle:snapshot.cycle.reset,floor:snapshot.map.floor,line:0,index:0,event:0,body:json!({"id":0}),progress:progress.clone(),rewards,expected_marks:expected}))
    }
    pub(crate) fn build(snapshot:&super::snapshot::Snapshot,options:&Options,progress:&Progress)->Result<Option<Self>>{
        progress.validate(options)?;if !options.writes()||progress.terminal||progress.exhausted{return Ok(None);}
        let mut value=Self{phase:Phase::Enter,cycle:snapshot.cycle.reset,floor:snapshot.map.floor,line:0,index:0,event:0,body:json!({}),progress:progress.clone(),rewards:BTreeMap::new(),expected_marks:Vec::new()};
        // The actual registered engine claims the original unlocked order pool
        // before entering and once after the run; this pure recipe never buys.
        if options.claim_order&&progress.order_checks<2&&!progress.initial_order_done{
            let(expected,rewards)=order_targets(&snapshot.order)?;
            if !expected.is_empty(){value.phase=Phase::Order;value.body=json!({"id":0});value.expected_marks=expected;value.rewards=rewards;return Ok(Some(value));}
        }
        if snapshot.map.floor==0{return Ok(Some(value));}
        if snapshot.map.claimed&&snapshot.map.floor==3{return Ok(None);}
        if snapshot.heroes.is_empty(){return Err(bad());}
        let started=progress.entered_floor.unwrap_or(snapshot.map.floor);
        if snapshot.map.floor<started||snapshot.map.floor-started>=u32::from(options.floors)||progress.rounds>=options.rounds{return Ok(None);}
        let capacity=Rules::bundled()?.form(if snapshot.team.formation==0{11}else{snapshot.team.formation})?.0 as usize;
        let extra=choose_tile(&snapshot.map,false,&snapshot.heroes,capacity)?;
        let tile=if let Some(extra)=extra.filter(|tile|relic_event(tile.event)||snapshot.map.can_reward&&tile.line<=snapshot.map.line){Some(extra)}else{
            if snapshot.map.can_reward&&!snapshot.map.claimed{if !options.claim_box{return Ok(None);}value.phase=Phase::Chest;value.body=json!({"floor":snapshot.map.floor});return Ok(Some(value));}
            if snapshot.map.claimed{if !options.next||progress.completed_floors.len()>=usize::from(options.floors){return Ok(None);}value.phase=Phase::Next;value.body=json!({"floor":snapshot.map.floor+1,"difficulty":1});return Ok(Some(value));}
            choose_tile(&snapshot.map,options.fight,&snapshot.heroes,capacity)?};
        let Some(tile)=tile else{return Ok(None);};value.line=tile.line;value.index=tile.index;value.event=tile.event;
        let kind=Rules::bundled()?.kind(tile.event)?;let mut ext=Vec::<Value>::new();let mut action=1;
        value.phase=match kind{
            1|2=>{if !options.fight{return Ok(None);}if number(&snapshot.idle,"is_in_combat")?!=0{return Err(bad());}let team=snapshot.team.replacement_with_links(&snapshot.heroes,number(&snapshot.role,"lev")?,&snapshot.links)?;
                if team!=snapshot.team{value.phase=Phase::SaveTeam;value.body=team.raw;return Ok(Some(value));}
                Team::parse(snapshot.team.raw.clone(),Some(&snapshot.heroes))?;ext=team.fight_ext(options.skip,number(&snapshot.role,"lev")?)?;value.rewards=Rules::bundled()?.event_rewards(tile.event,snapshot.map.map,number(&snapshot.assets,"lev")?)?;Phase::Fight},
            3=>Phase::Recover,4=>Phase::Revive,
            5|6|7=>{let offer=snapshot.offer.as_ref().filter(|offer|offer.require(&snapshot.map,&tile).is_ok());
                if offer.is_none(){action=0;Phase::Offer}else{let offer=offer.unwrap();match kind{
                    6=>{if offer.command!=28614{return Err(bad());}let mut choices=BTreeSet::new();for row in array(&offer.raw,"ext_list")?{if number(row,"type")?!=1{continue;}let id=number(row,"val1")?;Rules::bundled()?.buff(id)?;if !choices.insert(id){return Err(bad());}}
                        let id=choices.into_iter().max_by_key(|id|{let(quality,empty)=Rules::bundled().and_then(|rules|rules.buff(*id)).unwrap_or((0,false));(quality,empty,std::cmp::Reverse(*id))}).ok_or_else(bad)?;ext.push(json!({"type":5,"val1":id,"val2":0}));Phase::ChooseRelic},
                    5=>{if offer.command!=28622{return Err(bad());}let mut positions=BTreeSet::new();let mut selected=None;for row in array(&offer.raw,"planes_load_partner")?{let pos=number(row,"pos")?;if pos==0||!positions.insert(pos){return Err(bad());}let power=number(row,"power")?;if selected.as_ref().is_none_or(|(_,old)|power>*old){selected=Some((pos,power));}}let(pos,_)=selected.ok_or_else(bad)?;ext.push(json!({"type":9,"val1":pos,"val2":0}));Phase::FreeHire},
                    _=>{if offer.command!=28621{return Err(bad());}if number(&offer.raw,"is_select")?==0{ext.push(json!({"type":6,"val1":0,"val2":0}));Phase::SelectShop}else if !offer.informational{action=0;Phase::Offer}else{ext.push(json!({"type":8,"val1":0,"val2":0}));Phase::AbandonShop}}}}
                },
            _=>return Err(bad()),};
        value.body=json!({"line":tile.line,"index":tile.index,"action":action,"ext_list":ext});Ok(Some(value))
    }
}
pub(crate) fn choose_tile(map:&MapState,fight:bool,heroes:&[Hero],capacity:usize)->Result<Option<Tile>>{
    let mut selected:Option<(u8,i128,u64,Tile)>=None;
    for tile in &map.tiles{if tile.hidden||!map.reachable(tile){continue;}let kind=Rules::bundled()?.kind(tile.event)?;if kind==0||!fight&&[1,2].contains(&kind){continue;}if !(1..=7).contains(&kind){return Err(bad());}
        let(gain,denominator)=if [3,4].contains(&kind){recovery_gain(tile,heroes,capacity)?}else{(0,1)};let rank=if kind==6{0}else if gain>0||tile.line<=map.line&&![1,2].contains(&kind){1}else if [1,2].contains(&kind){2}else if [3,4].contains(&kind){3}else{4};
        let replace=selected.as_ref().is_none_or(|(old_rank,old_gain,old_d,old)|rank<*old_rank||rank==*old_rank&&(gain*i128::from(*old_d)>*old_gain*i128::from(denominator)||gain*i128::from(*old_d)==*old_gain*i128::from(denominator)&&(std::cmp::Reverse(tile.line),tile.power,tile.index)<(std::cmp::Reverse(old.line),old.power,old.index)));
        if replace{selected=Some((rank,gain,denominator,tile.clone()));}}
    Ok(selected.map(|(_,_,_,tile)|tile))
}
pub(crate) fn order_targets(before:&Value)->Result<(Vec<(u32,String)>,BTreeMap<u32,u64>)>{
    let period=number(before,"period")?;let lev=number(before,"lev")?;let wins=number(before,"win_count")?;let rmb=number(before,"rmb_status")?;if rmb>1{return Err(bad());}let rules=Rules::bundled()?;
    let Some(tiers)=rules.order_period(period)else{if lev==0&&array(before,"list")?.is_empty(){return Ok((Vec::new(),BTreeMap::new()));}return Err(bad());};
    let mut states=BTreeMap::new();for row in array(before,"list")?{let id=number(row,"id")?;if !tiers.contains_key(&id.to_string())||states.insert(id,row).is_some()||number(row,"award_status")?>1||number(row,"rmb_award_status")?>1{return Err(bad());}}
    let mut wanted=Vec::new();let mut awards=BTreeMap::<u32,u64>::new();for(id,row)in tiers{let id=id.parse::<u32>().map_err(|_|bad())?;if id>lev||number(row,"win_count")?>wins{continue;}for(field,award)in[("award_status","reward"),("rmb_award_status","rmb_reward")]{if field=="rmb_award_status"&&rmb==0{continue;}if states.get(&id).map_or(Ok(0),|row|number(row,field))?==0{wanted.push((id,field.into()));for(bid,amount)in rewards(&row[award])?{let held=awards.entry(bid).or_default();*held=held.checked_add(amount).ok_or_else(bad)?;}}}}
    wanted.sort();Ok((wanted,awards))
}
