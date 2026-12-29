use super::*;
pub(crate) fn verify_offer_readback(before:&Snapshot,after:&Snapshot,plan:&Plan)->Result<()> {
    before.cycle.current(&after.cycle,i64::from(after.time))?;
    before.map.same_cycle_floor(&after.map)?;
    let tile=before.map.tile(plan.line,plan.index)?;
    if plan.phase!=Phase::Offer || plan.body["action"]!=0 || tile.event!=plan.event
        || tile.hidden || !before.map.reachable(tile) || before.map!=after.map
        || !same_roster(before,after) || !before.team.same_deployment(&after.team)
        || before.buffs!=after.buffs || cumulative(&before.claimed)?!=cumulative(&after.claimed)?
        || before.idle["is_in_combat"]!=0 || after.idle["is_in_combat"]!=0 {
        return Err(bad());
    }
    Ok(())
}
fn same_roster(before:&Snapshot, after:&Snapshot)->bool {
    let mut left=before.heroes.iter().collect::<Vec<_>>();
    let mut right=after.heroes.iter().collect::<Vec<_>>();
    left.sort_by_key(|h|(h.flag,h.id));
    right.sort_by_key(|h|(h.flag,h.id));
    left==right
}

fn check_other_tiles(before:&MapState,after:&MapState,plan:&Plan)->Result<()> {
    if before.tiles.len()!=after.tiles.len(){return Err(bad());}
    for old in &before.tiles {
        let new=after.tile(old.line,old.index)?;
        if (old.line,old.index)==(plan.line,plan.index){continue;}
        let revealed=matches!(plan.phase,Phase::ChooseRelic|Phase::FreeHire|Phase::Recover|Phase::Revive|Phase::AbandonShop) && old.line.checked_sub(plan.line)==Some(2)
            && old.power==0 && new.power>0 && !old.walk && !new.walk && !new.hidden;
        if old.event!=new.event || (old.power!=new.power && !revealed) || old.walk&&!new.walk {
            return Err(bad());
        }
    }
    Ok(())
}
pub(crate) fn verify_order_readback(before:&Snapshot,after:&Snapshot,plan:&Plan)->Result<()> {
    before.cycle.current(&after.cycle,i64::from(after.time))?;
    if plan.phase!=Phase::Order || plan.expected_marks.is_empty() || plan.rewards.is_empty()
        || before.map!=after.map || !same_roster(before,after) || before.buffs!=after.buffs
        || cumulative(&before.claimed)?!=cumulative(&after.claimed)? {return Err(bad());}
    marks(&before.order,&after.order,&plan.expected_marks)?;
    fn totals(s:&Snapshot)->Result<BTreeMap<u32,u64>> {
        let mut counts=BTreeMap::<u32,u64>::new();
        for item in s.bags.values().flat_map(|bag|bag.items.values()) {
            let n=counts.entry(number(item,"base_id")?).or_default();
            *n=n.checked_add(u64::from(number(item,"quantity")?)).ok_or_else(bad)?;
        }
        Ok(counts)
    }
    let mut expected=totals(before)?;
    for (&bid,&quantity) in &plan.rewards {
        let n=expected.entry(bid).or_default();
        *n=n.checked_add(quantity).ok_or_else(bad)?;
    }
    if expected!=totals(after)? {return Err(bad());}
    Ok(())
}
pub(crate) fn verify_chest_readback(before:&Snapshot,after:&Snapshot,plan:&Plan)->Result<()> {
    before.cycle.current(&after.cycle,i64::from(after.time))?;
    before.map.same_cycle_floor(&after.map)?;
    if plan.phase!=Phase::Chest || plan.body!=json!({"floor":before.map.floor})
        || !before.map.can_reward || before.map.claimed || !after.map.claimed
        || (before.map.line,before.map.index)!=(after.map.line,after.map.index)
        || !same_roster(before,after) || before.buffs!=after.buffs || before.idle["is_in_combat"]!=0
        || before.map.tiles.len()!=after.map.tiles.len(){return Err(bad());}
    for tile in &before.map.tiles {if after.map.tile(tile.line,tile.index)?!=tile{return Err(bad());}}
    let old=cumulative(&before.claimed)?;
    let new=cumulative(&after.claimed)?;
    if old.iter().any(|(id,n)|new.get(id).is_none_or(|v|v<n)) ||
        !new.iter().any(|(id,n)|*n>old.get(id).copied().unwrap_or(0)){return Err(bad());}
    Ok(())
}
fn verify_hire(before:&Snapshot,after:&Snapshot,plan:&Plan)->Result<()> {
    let pos=plan.body["ext_list"][0]["val1"].as_u64().ok_or_else(bad)?;let original=before.offer.as_ref().ok_or_else(bad)?;let offered=array(&original.raw,"planes_load_partner")?.iter().find(|row|row["pos"].as_u64()==Some(pos)).ok_or_else(bad)?;
                    let new=after.heroes.iter().filter(|hero|!before.heroes.iter().any(|old|old.flag==hero.flag&&old.id==hero.id)).collect::<Vec<_>>();if new.len()!=1||new[0].flag!=1||new[0].bid!=number(offered,"bid")?||new[0].power!=number(offered,"power")?||new[0].hp!=100{return Err(bad());}for hero in &before.heroes{if !after.heroes.contains(hero){return Err(bad());}}
    Ok(())
}
pub(crate) fn verify_event_readback(before:&Snapshot,after:&Snapshot,plan:&Plan)->Result<()> {
    before.cycle.current(&after.cycle,i64::from(after.time))?;
    before.map.same_cycle_floor(&after.map)?;
    let tile=before.map.tile(plan.line,plan.index)?;
    let next=after.map.tile(plan.line,plan.index)?;
    if !matches!(plan.phase,Phase::ChooseRelic|Phase::Recover|Phase::Revive|Phase::FreeHire|Phase::AbandonShop) || tile.hidden || tile.event!=plan.event
        || !before.map.reachable(tile) || next.event==tile.event
        || next.event!=Rules::bundled()?.exchange(tile.event)?
        || (after.map.line,after.map.index)!=(tile.line,tile.index)
        || before.map.tiles.len()!=after.map.tiles.len() || before.map.claimed!=after.map.claimed
        || cumulative(&before.claimed)?!=cumulative(&after.claimed)?
        || !before.team.same_deployment(&after.team)
        || before.idle["is_in_combat"]!=0 || after.idle["is_in_combat"]!=0 {return Err(bad());}
    if plan.phase==Phase::AbandonShop {
        if Rules::bundled()?.kind(tile.event)?!=7 || plan.body!=json!({"line":plan.line,"index":plan.index,"action":1,"ext_list":[{"type":8,"val1":0,"val2":0}]})
            || before.buffs!=after.buffs || !same_roster(before,after) || before.bags!=after.bags || before.assets!=after.assets {return Err(bad());}
        return check_other_tiles(&before.map,&after.map,plan);
    }
    if plan.phase==Phase::FreeHire {
        if before.buffs!=after.buffs || Rules::bundled()?.kind(tile.event)?!=5{return Err(bad());}
        check_other_tiles(&before.map,&after.map,plan)?;
        return verify_hire(before,after,plan);
    }
    if matches!(plan.phase,Phase::Recover|Phase::Revive) {
        let kind=Rules::bundled()?.kind(tile.event)?;
        if !matches!((plan.phase,kind),(Phase::Recover,3)|(Phase::Revive,4))
            || before.buffs!=after.buffs || plan.body["action"]!=1 || !array(&plan.body,"ext_list")?.is_empty() {return Err(bad());}
        check_other_tiles(&before.map,&after.map,plan)?;
        return verify_health(&before.heroes,&after.heroes,tile,None,false);
    }
    if !same_roster(before,after){return Err(bad());}
    let [choice]=array(&plan.body,"ext_list")?.as_slice() else{return Err(bad())};
    if choice["type"]!=5 || choice["val2"]!=0 {return Err(bad());}
    let selected=number(choice,"val1")?;
    Rules::bundled()?.buff(selected)?;
    let mut expected=array(&before.buffs,"buffs")?.clone();
    expected.push(json!({"buff_id":selected}));
    let mut observed=array(&after.buffs,"buffs")?.clone();
    expected.sort_by_key(|v|v["buff_id"].as_u64());
    observed.sort_by_key(|v|v["buff_id"].as_u64());
    if observed!=expected {return Err(bad());}
    check_other_tiles(&before.map,&after.map,plan)?;
    Ok(())
}
// An independent map read proves progress only, not a replay or award receipt.
pub(crate) fn verify_cleared_tile(before:&Snapshot,after:&Snapshot,plan:&Plan)->Result<()>{
    before.cycle.current(&after.cycle,i64::from(after.time))?;
    before.map.same_cycle_floor(&after.map)?;
    let tile=before.map.tile(plan.line,plan.index)?;
    let next=after.map.tile(plan.line,plan.index)?;
    if !plan.is_fight() || !before.map.reachable(tile) || tile.hidden || tile.event!=plan.event
        || next.event==tile.event || next.event!=Rules::bundled()?.exchange(tile.event)?
        || before.map.tiles.len()!=after.map.tiles.len() || before.map.claimed!=after.map.claimed
        || before.buffs!=after.buffs || !before.team.matches_after_fight(&after.team,&after.heroes)
        || before.idle["is_in_combat"]!=0 || after.idle["is_in_combat"]!=0 {return Err(bad());}
    for old in &before.map.tiles {
        if (old.line,old.index)==(plan.line,plan.index){continue;}
        let new=after.map.tile(old.line,old.index)?;
        if old.event!=new.event || old.power!=new.power || old.walk && !new.walk{return Err(bad());}
    }
    fight_delta(&before.claimed,&after.claimed,&plan.rewards,None)?;
    if verify_health(&before.heroes,&after.heroes,tile,Some(&before.team),false).is_ok(){return Ok(());}
    let adjusted=readback_power(&before.heroes,&after.heroes)?;
    verify_health(&before.heroes,&adjusted,tile,Some(&before.team),false)
}

// Only for independently verified cleared tiles. Preserve the stored snapshots.
fn readback_power(before:&[Hero],after:&[Hero])->Result<Vec<Hero>>{
    let old=before.iter().map(|h|((h.flag,h.id),h.power)).collect::<BTreeMap<_,_>>();
    if old.len()!=before.len() || old.len()!=after.len() || old.len()<5{return Err(bad());}
    let mut seen=BTreeSet::new();
    let mut adjusted=after.to_vec();
    for h in &mut adjusted {
        let key=(h.flag,h.id);
        let power=*old.get(&key).ok_or_else(bad)?;
        if h.flag!=0 || !seen.insert(key) || power.checked_add(120)!=Some(h.power) || h.raw["power"]!=h.power{return Err(bad());}
        h.power=power;
        h.raw["power"]=json!(power);
    }
    Ok(adjusted)
}
#[test]
fn interstellar_readback_power_requires_uniform_roster(){
    let heroes=|p:u32|(1..=5).map(|id|Hero{flag:0,id,bid:id,power:p,hp:100,raw:json!({"power":p})}).collect::<Vec<_>>();
    let before=heroes(1000);
    let mut after=heroes(1120);
    after.reverse();
    assert!(readback_power(&before,&after).is_ok());
    after[0].power=1121;after[0].raw["power"]=json!(1121);
    assert!(readback_power(&before,&after).is_err());
    assert!(readback_power(&before,&heroes(990)).is_err());
    assert!(readback_power(&before,&heroes(1120)[..4]).is_err());
}
fn fight_delta(before:&Value, after:&Value, base:&BTreeMap<u32,u64>, report:Option<&BTreeMap<u32,u64>>) -> Result<BTreeMap<u32,u64>> {
    let mut delta=cumulative(after)?;
    for (id,amount) in cumulative(before)? {
        let value=delta.get_mut(&id).ok_or_else(bad)?;
        *value=value.checked_sub(amount).ok_or_else(bad)?;
    }
    delta.retain(|_,v| *v!=0);
    if delta.len()!=base.len() || base.iter().any(|(id,min)|delta.get(id).is_none_or(|v|v<min))
        || report.is_some_and(|r|r!=&delta) || (report.is_none() && delta.is_empty()) {
        return Err(bad());
    }
    Ok(delta)
}
#[test]
fn interstellar_fight_delta_checks() {
    let items=|n:u32|json!({"item_list":[{"base_id":25,"num":n}]});
    let base=BTreeMap::from([(25,100)]);
    let actual=BTreeMap::from([(25,130)]);
    assert!(fight_delta(&items(5),&items(135),&base,Some(&actual)).is_ok());
    assert!(fight_delta(&items(5),&items(135),&base,Some(&base)).is_err());
    assert!(fight_delta(&items(5),&items(104),&base,None).is_err());
    assert!(fight_delta(&items(5),&items(4),&base,None).is_err());
    let empty=BTreeMap::new();
    assert!(fight_delta(&items(5),&items(5),&empty,Some(&empty)).is_ok());
    assert!(fight_delta(&items(5),&items(6),&empty,Some(&empty)).is_err());
}
pub(crate) fn control_body(codec:&Codec,command:u16)->Result<Vec<u8>>{let value=match command{10958=>json!({"combat_msg":"[fight_type:40]"}),20001|20028|20019|20005=>json!({}),_=>return Err(bad())};codec.encode(command,&value).map_err(|_|bad())}
fn received_awards(value:&Value)->Result<BTreeMap<u32,u64>>{let mut result=BTreeMap::new();for row in array(value,"award_list")?{let id=number(row,"bid")?;let amount=u64::from(number(row,"num")?);if id==0||amount==0||result.insert(id,amount).is_some(){return Err(bad());}}Ok(result)}
fn cumulative(value:&Value)->Result<BTreeMap<u32,u64>>{let mut result=BTreeMap::new();for row in array(value,"item_list")?{let id=number(row,"base_id")?;if id==0||result.insert(id,u64::from(number(row,"num")?)).is_some(){return Err(bad());}}Ok(result)}
fn marks(before:&Value,after:&Value,wanted:&[(u32,String)])->Result<()>{
    for key in ["period","cur_day","end_time","lev","rmb_status","win_count"]{if before[key]!=after[key]{return Err(bad());}}
    let mut old=BTreeMap::new();let mut new=BTreeMap::new();for(map,value)in[(&mut old,before),(&mut new,after)]{for row in array(value,"list")?{let id=number(row,"id")?;if map.insert(id,row).is_some()||number(row,"award_status")?>1||number(row,"rmb_award_status")?>1{return Err(bad());}}}
    let wanted=wanted.iter().cloned().collect::<BTreeSet<_>>();for id in old.keys().chain(new.keys()).copied().chain(wanted.iter().map(|row|row.0)).collect::<BTreeSet<_>>(){for field in ["award_status","rmb_award_status"]{let prior=old.get(&id).map_or(Ok(0),|row|number(row,field))?;let expected=if wanted.contains(&(id,field.into())){1}else{prior};if new.get(&id).map_or(Ok(0),|row|number(row,field))?!=expected{return Err(bad());}}}Ok(())
}
pub(crate) fn delivered(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,ack:&Packet,history:&[Packet],controls:&[Control])->Result<Value>{
    before.cycle.current(&after.cycle,i64::from(after.time))?;if after.time<before.time||before.role["rid"]!=after.role["rid"]||before.role["srv_id"]!=after.role["srv_id"]||before.role["name"]!=after.role["name"]||!plan.clock_valid(i64::from(before.time)){return Err(bad());}
    let mut sequence=before.cursor;for packet in history{if sequence.checked_add(1)!=Some(packet.sequence){return Err(bad());}native(codec,packet)?;sequence=packet.sequence;}if sequence!=after.cursor||ack.sequence<=before.cursor||history.iter().filter(|packet|packet.command==plan.command()).count()!=1||!history.iter().any(|packet|packet.sequence==ack.sequence&&packet.body==ack.body){return Err(bad());}
    let reply=native(codec,ack)?;let accepted=number(reply,if plan.command()==28600{"code"}else{"flag"})?;if accepted>1||ack.command!=plan.command(){return Err(bad());}
    if plan.command()==28600&&(number(reply,"line")?!=plan.line||number(reply,"index")?!=plan.index||reply["action"]!=plan.body["action"]){return Err(bad());}
    let mut awards=plan.rewards.clone();let mut loss=false;let mut offer=None;
    if accepted==0{if before.map!=after.map||before.team!=after.team||!same_roster(before,after)||before.order!=after.order||before.buffs!=after.buffs||before.claimed!=after.claimed||before.idle!=after.idle{return Err(bad());}awards.clear();}
    else{match plan.phase{
        Phase::Enter=>{if before.map.floor!=0||after.map.floor!=1||after.map.claimed{return Err(bad());}},
        Phase::SaveTeam=>{let target=Team::parse(plan.body.clone(),Some(&before.heroes))?;if before.map!=after.map||!target.same_deployment(&after.team)||!same_roster(before,after)||target.hallows!=before.team.hallows{return Err(bad());}},
        Phase::Offer=>{before.map.same_cycle_floor(&after.map)?;if before.map!=after.map||before.team!=after.team||!same_roster(before,after)||before.buffs!=after.buffs||before.claimed!=after.claimed||before.idle!=after.idle{return Err(bad());}let kind=Rules::bundled()?.kind(plan.event)?;let expected=match kind{5=>28622,6=>28614,7=>28621,_=>return Err(bad())};let found=history.iter().filter(|packet|packet.command==expected&&packet.sequence>before.cursor).collect::<Vec<_>>();if found.len()!=1{return Err(bad());}let value=Offer::capture(codec,found[0],&before.map,before.map.tile(plan.line,plan.index)?,true)?;offer=Some(value);},
        Phase::SelectShop=>{before.map.same_cycle_floor(&after.map)?;let tile=after.map.tile(plan.line,plan.index)?;if tile.event!=plan.event||tile.hidden||before.team!=after.team||!same_roster(before,after)||before.buffs!=after.buffs||before.claimed!=after.claimed{return Err(bad());}let offers=history.iter().filter(|packet|packet.command==28621).collect::<Vec<_>>();if offers.len()!=1||offers[0].sequence<=before.cursor{return Err(bad());}let value=Offer::capture(codec,offers[0],&after.map,tile,false)?;if number(&value.raw,"is_select")?!=1{return Err(bad());}offer=Some(value);},
        Phase::Chest=>{before.map.same_cycle_floor(&after.map)?;if !before.map.can_reward||before.map.claimed||!after.map.claimed||before.map.tiles!=after.map.tiles||before.map.line!=after.map.line||before.map.index!=after.map.index{return Err(bad());}let previous=cumulative(&before.claimed)?;let next=cumulative(&after.claimed)?;awards.clear();for(id,amount)in &next{let old=previous.get(id).copied().unwrap_or(0);if *amount<old{return Err(bad());}if *amount>old{awards.insert(*id,*amount-old);}}if previous.iter().any(|(id,amount)|next.get(id).is_none_or(|n|n<amount))||awards.is_empty(){return Err(bad());}},
        Phase::Next=>{if !before.map.claimed||after.map.floor!=before.map.floor+1||after.map.floor>3||after.map.claimed||plan.body!=json!({"floor":after.map.floor,"difficulty":1}){return Err(bad());}},
        Phase::Order=>{marks(&before.order,&after.order,&plan.expected_marks)?;if before.map!=after.map||before.team!=after.team||!same_roster(before,after){return Err(bad());}},
        phase=>{before.map.same_cycle_floor(&after.map)?;let tile=before.map.tile(plan.line,plan.index)?;let next=after.map.tile(plan.line,plan.index)?;
            if !before.map.reachable(tile)||tile.hidden||tile.event!=plan.event{return Err(bad());}
            check_other_tiles(&before.map,&after.map,plan)?;
            if phase==Phase::Fight{let results=history.iter().filter(|packet|packet.command==28608&&packet.sequence>ack.sequence).collect::<Vec<_>>();if results.len()!=1{return Err(bad());}let result=native(codec,results[0])?;if number(result,"line")?!=plan.line||number(result,"index")?!=plan.index||![1,2].contains(&number(result,"result")?){return Err(bad());}loss=number(result,"result")?==2;
                let received=received_awards(result)?;
                if loss { awards.clear(); }
                awards=fight_delta(&before.claimed,&after.claimed,&awards,Some(&received))?;
                let generic=history.iter().filter(|packet|packet.command==20006).collect::<Vec<_>>();if generic.len()>1{return Err(bad());}if let Some(packet)=generic.first(){let value=native(codec,packet)?;if packet.sequence<=ack.sequence||number(value,"combat_type")?!=40||value["result"]!=result["result"]{return Err(bad());}}
                if number(&before.idle,"is_in_combat")?!=0||number(&after.idle,"is_in_combat")?!=0||next.event!=if loss{tile.event}else{Rules::bundled()?.exchange(tile.event)?}{return Err(bad());}
                let skip=plan.body["ext_list"].as_array().ok_or_else(bad)?.iter().any(|row|row["type"]==10);
                verify_controls(codec,before,history,controls,ack.sequence,results[0].sequence,skip)?;Team::parse(before.team.raw.clone(),Some(&before.heroes))?;verify_health(&before.heroes,&after.heroes,tile,Some(&before.team),loss)?;
                if !before.team.matches_after_fight(&after.team,&after.heroes)||before.buffs!=after.buffs||before.map.claimed!=after.map.claimed{return Err(bad());}
            }else{if next.event!=Rules::bundled()?.exchange(tile.event)?||next.event==tile.event||after.map.line!=tile.line||after.map.index!=tile.index||before.team!=after.team||before.claimed!=after.claimed||before.idle!=after.idle{return Err(bad());}
                if matches!(phase,Phase::Recover|Phase::Revive){verify_health(&before.heroes,&after.heroes,tile,None,false)?;}
                if !matches!(phase,Phase::Recover|Phase::Revive|Phase::FreeHire)&&!same_roster(before,after){return Err(bad());}
                if phase!=Phase::ChooseRelic&&before.buffs!=after.buffs{return Err(bad());}
                if phase==Phase::ChooseRelic{let selected=plan.body["ext_list"][0]["val1"].as_u64().and_then(|n|u32::try_from(n).ok()).ok_or_else(bad)?;let mut wanted=array(&before.buffs,"buffs")?.clone();wanted.push(json!({"buff_id":selected}));let mut actual=array(&after.buffs,"buffs")?.clone();wanted.sort_by_key(|row|row["buff_id"].as_u64());actual.sort_by_key(|row|row["buff_id"].as_u64());if wanted!=actual{return Err(bad());}}
                if phase==Phase::FreeHire{verify_hire(before,after,plan)?;}
            }
        },}}
    if plan.phase!=Phase::Order&&before.order!=after.order&&plan.phase!=Phase::Fight{return Err(bad());}
    if !plan.is_fight()&&controls.iter().any(|control|control.trigger>0){return Err(bad());}
    for packet in history.iter().filter(|packet|matches!(packet.command,28606|28609|28624)){
        let value=native(codec,packet)?;match packet.command{
            28606=>{if value["floor"]!=after.map.floor||value["line"]!=after.map.line||value["index"]!=after.map.index{return Err(bad());}for tile in array(value,"tile_list")?{if &after.map.tile(number(tile,"line")?,number(tile,"index")?)?.raw!=tile{return Err(bad());}}},
            28609=>{for row in array(value,"partners")?{if after.heroes.iter().find(|hero|row["flag"]==hero.flag&&row["partner_id"]==hero.id).is_none_or(|hero|row["hp_per"]!=hero.hp){return Err(bad());}}},
            28624=>if value["is_can_reward"]!=after.map.can_reward as u8||value["is_reward"]!=after.map.claimed as u8{return Err(bad());},_=>{},
        }
    }
    replay_resources(codec,before,after,ack,history,&awards)?;
    Ok(json!({"command":plan.command(),"phase":plan.phase,"accepted":accepted==1,"loss":loss,"awards":awards,"offer":offer,"done":u32::from(accepted==1),"before":before.evidence(),"after":after.evidence(),"grantsReplay":false}))
}
fn verify_controls(codec:&Codec,before:&Snapshot,history:&[Packet],controls:&[Control],floor:u64,settled:u64,skip:bool)->Result<()>{
    let mut pending=BTreeMap::new();let mut initialized=false;let mut used=BTreeSet::new();for packet in history.iter().filter(|packet|packet.sequence>floor&&packet.sequence<=settled){let value=native(codec,packet)?;
        if matches!(packet.command,20001|20028){let expected=pending.remove(&packet.command).ok_or_else(bad)?;if packet.sequence<=expected||number(value,"code")?!=1{return Err(bad());}}
        if matches!(packet.command,10957|20013|20027|20020|20002|20004){if packet.command!=10957&&number(value,"combat_type")?!=40{return Err(bad());}validate_battle_input(codec,before,packet)?;
            if skip&&packet.command!=10957{continue;}
            if matches!(packet.command,20013|20027|20020){if !pending.is_empty(){return Err(bad());}initialized=true;}
            if matches!(packet.command,20002|20004)&&(!initialized||!pending.is_empty()){return Err(bad());}
            let expected=match packet.command{10957=>10958,20013=>20028,20027|20020=>20001,20002=>20019,20004=>20005,_=>return Err(bad())};let found=controls.iter().filter(|control|control.trigger==packet.sequence).collect::<Vec<_>>();if found.len()!=1{return Err(bad());}let control=found[0];if !used.insert((control.trigger,control.command)){return Err(bad());}validate_owned_control(codec,before,control,packet)?;if matches!(expected,20001|20028)&&pending.insert(expected,control.floor).is_some(){return Err(bad());}}
    }if !pending.is_empty()||used.len()!=controls.iter().filter(|control|control.trigger>0).count(){return Err(bad());}Ok(())
}

pub(crate) fn validate_owned_control(codec:&Codec,before:&Snapshot,control:&Control,packet:&Packet)->Result<()>{
    let value=native(codec,packet)?;
    validate_battle_input(codec,before,packet)?;
    if packet.sequence<=before.cursor||control.trigger!=packet.sequence||control.floor<packet.sequence||control.through!=control.floor{return Err(bad());}
    let expected=match packet.command{10957=>10958,20013=>20028,20027|20020=>20001,20002=>20019,20004=>20005,_=>return Err(bad())};
    if packet.command!=10957&&number(value,"combat_type")?!=40||control.command!=expected||control.body!=control_body(codec,expected)?{return Err(bad());}
    outbound(codec,control.command,&control.wire,&control.body)?;Ok(())
}

/// A complete initialization belongs to this original saved formation and role.
/// The same check runs before controls and again during durable replay.
pub(crate) fn validate_battle_input(codec:&Codec,before:&Snapshot,packet:&Packet)->Result<()>{
    let value=native(codec,packet)?;
    if !matches!(packet.command,10957|20013|20020|20027|20002|20004){return Err(bad());}
    if packet.command==10957{return Ok(());}
    if number(value,"combat_type")?!=40{return Err(bad());}
    if matches!(packet.command,20013|20020|20027){
        let selected=Team::parse(before.team.raw.clone(),Some(&before.heroes))?;
        let expected=selected.positions.iter().map(|(_,id,_)|*id).collect::<BTreeSet<_>>();
        let mut objects=BTreeSet::new();let mut owned=BTreeSet::new();
        for row in array(value,"objects")?{
            let id=number(row,"object_id")?;let owner=number(row,"owner_id")?;let server=row["owner_srv_id"].as_str().ok_or_else(bad)?;let group=number(row,"group")?;
            if id==0||!objects.insert((group,owner,server.to_owned(),id)){return Err(bad());}
            if row["group"]==1&&row["owner_id"]==before.role["rid"]&&row["owner_srv_id"]==before.role["srv_id"]{owned.insert(id);}
        }
        if expected.is_empty()||!expected.is_subset(&owned){return Err(bad());}
    }Ok(())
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
 for packet in history{let value=native(codec,packet)?;match packet.command{
  10301=>if value!=&after.role{return Err(bad());},
  10302|10305=>{let updates=if packet.command==10302{value.as_object().ok_or_else(bad)?.iter().map(|(key,value)|(key.clone(),value.clone())).collect::<Vec<_>>()}
   else{let mut seen=BTreeSet::new();array(value,"assets")?.iter().map(|row|{let label=number(row,"label")?;if !seen.insert(label){return Err(bad());}Ok((labels.get(&label).ok_or_else(bad)?.clone(),row["val"].clone()))}).collect::<Result<Vec<_>>>()?};
   for(key,next)in updates{let old=wallet.get(&key).and_then(Value::as_u64).ok_or_else(bad)?;let next=next.as_u64().ok_or_else(bad)?;if next<old{return Err(bad());}if next>old{gain(*labels.iter().find(|(_,name)|**name==key).ok_or_else(bad)?.0,next-old)?;}wallet[&key]=json!(next);}},
  10510|10512=>{let mut ids=BTreeSet::new();for row in array(value,"item_list")?{let command=match number(row,"storage")?{1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())};let id=number(row,"id")?;if id==0||!ids.insert((command,id)){return Err(bad());}
   let next=updated_item(codec,command,row)?;let bag=bags.get_mut(&command).ok_or_else(bad)?;if let Some(old)=bag.items.get(&id){let quantity=number(&next,"quantity")?;let prior=number(old,"quantity")?;let mut expected=old.clone();expected["quantity"]=json!(quantity);if quantity<prior||next!=expected{return Err(bad());}gain(number(old,"base_id")?,u64::from(quantity-prior))?;}
   else{if packet.command!=10510||number(&next,"quantity")?==0{return Err(bad());}gain(number(&next,"base_id")?,u64::from(number(&next,"quantity")?))?;}bag.items.insert(id,next);}},
  10511|10350|10351|10102|10310|10515=>return Err(bad()),_=>{}
 }}
 if !history.iter().any(|packet|packet.sequence==ack.sequence)||wallet!=after.assets{return Err(bad());}
 for(command,bag)in &bags{let next=after.bags.get(command).ok_or_else(bad)?;if bag.volume!=next.volume||bag.open_times!=next.open_times{return Err(bad());}
  for(id,old)in &bag.items{let row=next.items.get(id).ok_or_else(bad)?;let prior=number(old,"quantity")?;let quantity=number(row,"quantity")?;let mut expected=old.clone();expected["quantity"]=json!(quantity);if quantity<prior||row!=&expected{return Err(bad());}gain(number(old,"base_id")?,u64::from(quantity-prior))?;}
  for(id,row)in &next.items{if !bag.items.contains_key(id){gain(number(row,"base_id")?,u64::from(number(row,"quantity")?))?;}}
 }
 for(label,count)in awards{if gains.get(label).copied().unwrap_or(0)!=*count{return Err(bad());}}Ok(())
}
