use super::*;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Hero{pub(crate) flag:u8,pub(crate) id:u32,pub(crate) bid:u32,pub(crate) power:u32,pub(crate) hp:u8,pub(crate) raw:Value}
impl Hero{
    pub(crate) fn parse(value:&Value)->Result<Vec<Self>>{let mut seen=BTreeSet::new();let mut result=Vec::new();for row in array(value,"partners")?{let flag=number(row,"flag")?;let id=number(row,"partner_id")?;let bid=number(row,"bid")?;let hp=number(row,"hp_per")?;if flag>1||id==0||bid==0||hp>100||!seen.insert((flag,id))||result.len()>=10000{return Err(bad());}let _=number(row,"lev")?;let _=number(row,"star")?;array(row,"ext_data")?;result.push(Self{flag:flag as u8,id,bid,power:number(row,"power")?,hp:hp as u8,raw:row.clone()});}Ok(result)}
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Team{pub(crate) formation:u32,pub(crate) hallows:u32,pub(crate) positions:Vec<(u8,u32,u8)>,pub(crate) raw:Value}
impl Team{
    pub(crate) fn matches_after_fight(&self,after:&Self,heroes:&[Hero])->bool {
        let mut expected=self.clone();
        let mut removed=BTreeSet::new();
        for &(pos,id,flag) in &self.positions {
            let Some(hero)=heroes.iter().find(|h|h.id==id && h.flag==flag) else{return false};
            if hero.hp==0 {removed.insert(u64::from(pos));}
        }
        expected.positions.retain(|(pos,_,_)|!removed.contains(&u64::from(*pos)));
        if let Some(rows)=expected.raw["pos_info"].as_array_mut(){
            rows.retain(|row|!row["pos"].as_u64().is_some_and(|pos|removed.contains(&pos)));
        }
        expected.same_deployment(after)
    }
    pub(crate) fn same_deployment(&self,other:&Self)->bool {
        if self==other {return true;}
        if self.formation!=other.formation || self.hallows!=other.hallows {return false;}
        fn ordered(team:&Team)->Team {
            let mut copy=team.clone();
            copy.positions.sort_unstable();
            if let Some(rows)=copy.raw["pos_info"].as_array_mut(){
                rows.sort_by_key(|row|row["pos"].as_u64());
            }
            copy
        }
        ordered(self)==ordered(other)
    }
    pub(crate) fn parse(value:Value,heroes:Option<&[Hero]>)->Result<Self>{let formation=number(&value,"formation_type")?;let hallows=number(&value,"hallows_id")?;let rows=array(&value,"pos_info")?;let mut positions=Vec::new();let mut ids=BTreeSet::new();let mut places=BTreeSet::new();let mut bids=BTreeSet::new();
        let capacity=if rows.is_empty(){if formation!=0{Rules::bundled()?.form(formation)?;}6}else{Rules::bundled()?.form(formation)?.0};if rows.len()>usize::from(capacity){return Err(bad());}
        for row in rows{let pos=number(row,"pos")?;let id=number(row,"id")?;let flag=number(row,"flag")?;if pos==0||pos>u32::from(capacity)||id==0||flag>1||!ids.insert((flag,id))||!places.insert(pos){return Err(bad());}
            if let Some(heroes)=heroes{let hero=heroes.iter().find(|hero|hero.id==id&&u32::from(hero.flag)==flag).ok_or_else(bad)?;if hero.hp==0||!bids.insert(hero.bid){return Err(bad());}}
            positions.push((pos as u8,id,flag as u8));}
        Ok(Self{formation,hallows,positions,raw:value})}
    pub(crate) fn replacement(&self,heroes:&[Hero],level:u32)->Result<Self>{self.replacement_with_links(heroes,level,&BTreeMap::new())}
    pub(crate) fn replacement_with_links(&self,heroes:&[Hero],level:u32,links:&BTreeMap<u32,u32>)->Result<Self>{
        let formation=if self.formation==0{11}else{self.formation};let(capacity,minimum)=Rules::bundled()?.form(formation)?;if level<minimum{return Err(bad());}
        let mut chosen=Vec::new();let mut species=BTreeSet::new();let mut occupied=BTreeSet::new();
        for(pos,id,flag)in &self.positions{let hero=heroes.iter().find(|hero|hero.id==*id&&hero.flag==*flag).ok_or_else(bad)?;if !species.insert(hero.bid){return Err(bad());}if hero.hp>0{chosen.push((*pos,*id,*flag));occupied.insert(*pos);}}
        if chosen.len()==usize::from(capacity){return Self::parse(self.raw.clone(),Some(heroes));}
        // Dead members do not occupy a fallback slot or reserve their species.
        species=chosen.iter().map(|(_,id,flag)|heroes.iter().find(|hero|hero.id==*id&&hero.flag==*flag).map(|hero|hero.bid).ok_or_else(bad)).collect::<Result<_>>()?;
        let mut ordered=heroes.iter().collect::<Vec<_>>();ordered.sort_by_key(|hero|std::cmp::Reverse(hero.power));
        for hero in ordered{if chosen.len()==usize::from(capacity){break;}if hero.hp==0||hero.power==0 || (hero.flag==0 && chosen.iter().any(|&(_,id,flag)|flag==0 && (links.get(&id)==Some(&hero.id)||links.get(&hero.id)==Some(&id)))) || !species.insert(hero.bid){continue;}let pos=(1..=capacity).find(|pos|!occupied.contains(pos)).ok_or_else(bad)?;occupied.insert(pos);chosen.push((pos,hero.id,hero.flag));}
        if chosen.is_empty(){return Err("星際開拓没有存活伙伴，未使用复活道具".into());}chosen.sort_by_key(|row|row.0);
        Self::parse(json!({"formation_type":formation,"hallows_id":self.hallows,"pos_info":chosen.iter().map(|(pos,id,flag)|json!({"pos":pos,"id":id,"flag":flag})).collect::<Vec<_>>()}),Some(heroes))
    }
    pub(crate) fn fight_ext(&self,skip:bool,level:u32)->Result<Vec<Value>>{if self.positions.is_empty()||skip&&level<Rules::bundled()?.skip_level(){return Err(bad());}let mut ext=vec![json!({"type":1,"val1":self.formation,"val2":0}),json!({"type":2,"val1":self.hallows,"val2":0})];ext.extend(self.positions.iter().map(|(pos,id,flag)|json!({"type":if *flag==1{4}else{3},"val1":pos,"val2":id})));if skip{ext.push(json!({"type":10,"val1":0,"val2":0}));}Ok(ext)}
}
fn strength(heroes:&[Hero],capacity:usize)->u64{let mut by=BTreeMap::<u32,u64>::new();for hero in heroes{let score=u64::from(hero.power)*u64::from(hero.hp);let old=by.entry(hero.bid).or_default();*old=(*old).max(score);}let mut scores=by.into_values().collect::<Vec<_>>();scores.sort_by(|a,b|b.cmp(a));scores.into_iter().take(capacity).sum()}
pub(crate) fn recovery_gain(tile:&Tile,heroes:&[Hero],capacity:usize)->Result<(i128,u64)>{let config=Rules::bundled()?.event(tile.event)?;let kind=number(config,"type")?;let ext=array(config,"ext")?;if ext.len()!=1{return Err(bad());}let data=ext[0].as_array().ok_or_else(bad)?;let before=strength(heroes,capacity);
    if kind==3{if data.len()!=2||data[0]!="all_add_hp"{return Err(bad());}let add=data[1].as_u64().filter(|v|*v>0&&*v<=100).ok_or_else(bad)? as u8;let mut next=heroes.to_vec();for hero in &mut next{if hero.hp>0{hero.hp=hero.hp.saturating_add(add).min(100);}}return Ok((i128::from(strength(&next,capacity))-i128::from(before),1));}
    if kind!=4||data.len()!=3||data[0]!="revive"{return Err(bad());}let dead=heroes.iter().enumerate().filter(|(_,hero)|hero.hp==0).map(|(at,_)|at).collect::<Vec<_>>();let minimum=heroes.iter().map(|hero|hero.hp).min().ok_or_else(bad)?;let choices=if dead.is_empty(){heroes.iter().enumerate().filter(|(_,hero)|hero.hp==minimum).map(|(at,_)|at).collect::<Vec<_>>()}else{dead};let hp=data[if minimum==0{1}else{2}].as_u64().filter(|n|*n>0&&*n<=100).ok_or_else(bad)? as u8;let mut gains=0i128;for at in &choices{let mut next=heroes.to_vec();next[*at].hp=hp;gains+=i128::from(strength(&next,capacity))-i128::from(before);}Ok((gains,choices.len() as u64))}
pub(crate) fn verify_health(before:&[Hero],after:&[Hero],tile:&Tile,team:Option<&Team>,loss:bool)->Result<()>{
    let key=|hero:&Hero|(hero.flag,hero.id);let old=before.iter().map(|hero|(key(hero),hero)).collect::<BTreeMap<_,_>>();let new=after.iter().map(|hero|(key(hero),hero)).collect::<BTreeMap<_,_>>();if old.keys().ne(new.keys()){return Err(bad());}
    for(id,hero)in &old{let mut expected=hero.raw.clone();expected["hp_per"]=new[id].raw["hp_per"].clone();if expected!=new[id].raw{return Err(bad());}}
    let kind=Rules::bundled()?.kind(tile.event)?;
    if loss{let active=team.ok_or_else(bad)?.positions.iter().map(|(_,id,flag)|(*flag,*id)).collect::<BTreeSet<_>>();if active.is_empty()||!active.iter().all(|key|old.contains_key(key))||!active.iter().any(|key|new[key].hp!=old[key].hp)||old.iter().any(|(key,hero)|!active.contains(key)&&hero.hp!=new[key].hp||hero.hp==0&&new[key].hp>0){return Err(bad());}return Ok(());}
    if [1,2].contains(&kind){let active=team.ok_or_else(bad)?.positions.iter().map(|(_,id,flag)|(*flag,*id)).collect::<BTreeSet<_>>();if active.is_empty()||!active.iter().all(|key|old.contains_key(key))||old.iter().any(|(key,hero)|!active.contains(key)&&hero.hp!=new[key].hp||hero.hp==0&&new[key].hp>0){return Err(bad());}return Ok(());}
    if kind==3{let config=Rules::bundled()?.event(tile.event)?;let add=config["ext"][0][1].as_u64().ok_or_else(bad)? as u8;for(key,hero)in old{let expected=if hero.hp>0{hero.hp.saturating_add(add).min(100)}else{0};if new[&key].hp.abs_diff(expected)>u8::from(hero.hp>0){return Err(bad());}}}
    else if kind==4{let config=Rules::bundled()?.event(tile.event)?;let dead=old.iter().filter(|(_,hero)|hero.hp==0).map(|(key,_)|*key).collect::<BTreeSet<_>>();let minimum=before.iter().map(|hero|hero.hp).min().ok_or_else(bad)?;let eligible=if dead.is_empty(){old.iter().filter(|(_,hero)|hero.hp==minimum).map(|(key,_)|*key).collect()}else{dead};let expected=config["ext"][0][if minimum==0{1}else{2}].as_u64().ok_or_else(bad)? as u8;let changed=old.iter().filter(|(key,hero)|new[*key].hp!=hero.hp).map(|(key,_)|*key).collect::<Vec<_>>();if changed.is_empty(){if minimum==0||minimum<expected{return Err(bad());}}else if changed.len()!=1||!eligible.contains(&changed[0])||new[&changed[0]].hp.abs_diff(expected)>1{return Err(bad());}}
    Ok(())
}
