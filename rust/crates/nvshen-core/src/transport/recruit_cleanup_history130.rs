//! Child of historical cleanup replay. These checks produce no live intent.
use super::*;
use crate::recruit_domain::{Consumption,RecruitObservation,RecruitOptions,ReadBoundary};

fn nonce_text(value:&Value)->StoredResult<()> {
    let raw=value.as_str().ok_or_else(err)?;
    let uuid=raw.strip_prefix("SessionNonce(").and_then(|raw|raw.strip_suffix(')')).ok_or_else(err)?;
    if uuid::Uuid::parse_str(uuid).is_err() {return Err(err());}Ok(())
}
pub(super) fn validate_record(before:&Value,record:&Value,initial:&ParsedObservation,rechecked:&ParsedObservation)
    ->StoredResult<()> {
    let intent=&record["pendingIntent"];
    let mut fields=vec!["kind","planner","session","configuredCursor","settledBefore","pool","fullSequence",
        "consumption","options","sourcePool","executionAuthority","spendingAuthority"];
    if intent.get("afterHigh").is_some(){fields.push("afterHigh");}
    obj(intent,&fields)?;
    nonce_text(&intent["planner"])?;nonce_text(&intent["session"])?;
    if intent["kind"]!="original-planner-pending-single" || intent["executionAuthority"]!=false
        || intent["spendingAuthority"]!=false {return Err(err());}
    let options=RecruitOptions::parse(Some(&intent["options"])).map_err(|_|err())?;
    let normalized=options.normalized_values();
    if normalized["dry_run"]!=false || intent["options"]!=before["source"]["options"] {return Err(err());}
    let mut schedule=Vec::new();
    for (pool,key) in [(300,"high_times"),(100,"normal_times"),(200,"friend_times")] {
        schedule.extend(std::iter::repeat_n(pool,usize::try_from(num(&normalized,key)?).map_err(|_|err())?));
    }
    let cursor=usize::try_from(num(intent,"configuredCursor")?).map_err(|_|err())?;
    let pool=small(intent,"pool")?;
    if intent.get("afterHigh").is_some() {
        let done=num(intent,"afterHigh")?;
        if !(1..=2).contains(&done) || schedule!=[300,100,100] || normalized["allow_gold"]!=false
            || cursor as u64!=num(intent,"settledBefore")? || cursor as u64>=3-done {return Err(err());}
        for read in [initial,rechecked] {
            let mut daily=read.frames.iter().filter(|p|p.command==10400);
            let data=daily.next().and_then(|p|p.data.as_ref()).ok_or_else(err)?;
            let mut tasks=list(&data["quest_list"])?.iter().filter(|q|q["id"]==90003);
            let task=tasks.next().ok_or_else(err)?;
            let progress=list(&task["progress"])?;
            if tasks.next().is_some() || daily.next().is_some() || task["finish"]!=0
                || progress.len()!=1 || progress[0]["target_val"]!=3
                || progress[0]["value"]!=done+cursor as u64 {return Err(err());}
        }
        schedule=vec![100;(3-done) as usize];
    }
    if schedule.get(cursor).copied()!=Some(pool) || num(intent,"settledBefore")?>cursor as u64 {return Err(err());}
    let consumption:Consumption=serde_json::from_value(intent["consumption"].clone()).map_err(|_|err())?;
    let first=pool_observation(&record["initial"],initial)?;
    let current=pool_observation(&record["rechecked"],rechecked)?;
    if first.evidence()!=intent["sourcePool"] || first.native_sources().0.sequence!=num(intent,"fullSequence")? {
        return Err(err());
    }
    for (observation,read) in [(&first,initial),(&current,rechecked)] {
        validate_route(observation,read,pool,&consumption,&normalized)?;
    }
    match consumption {
        ref paid if paid.paid_total()==Some(220)=>{
            let saved=&record["fundingPolicy"];
            let account=before["account"].as_str().ok_or_else(err)?;
            let channel=before["channel"].as_str().ok_or_else(err)?;
            let rid=u32::try_from(num(before,"rid")?).map_err(|_|err())?;
            let server=before["server"].as_str().ok_or_else(err)?;
            crate::settings::recruit_policy::validate_historical_paid(saved,&before["source"],account,channel,rid,server)
                .map_err(|_|err())?;
            if normalized["allow_gold"]!=true {
                return Err(err());
            }
        },
        Consumption::Free {..}|Consumption::OwnedItem {..}|Consumption::Friendship {..}=>{
            // Optional captured policy is attribution only for a nonpaid route.
        },
        _=>return Err(err()),
    }
    Ok(())
}
fn pool_observation(original:&Value,read:&ParsedObservation)->StoredResult<RecruitObservation> {
    let full=read.frames.iter().find(|packet|packet.command==23200).ok_or_else(err)?;
    let updates=read.frames.iter().filter(|packet|packet.sequence>full.sequence&&matches!(packet.command,23202|23204))
        .cloned().collect::<Vec<_>>();
    let first=read.frames.first().ok_or_else(err)?.sequence.checked_sub(1).ok_or_else(err)?;
    let clock=read.frames.iter().rev().find(|packet|packet.command==1199).ok_or_else(err)?;
    let now=clock.data.as_ref().and_then(|data|data["time"].as_u64()).and_then(|n|u32::try_from(n).ok()).ok_or_else(err)?;
    if original["cursor"].as_u64()!=Some(read.cursor) {return Err(err());}
    let boundary=ReadBoundary::from_actor_read(SessionNonce::generate(),first,read.cursor,now).map_err(|_|err())?;
    RecruitObservation::from_native_read(Codec::bundled().map_err(|_|err())?,full,&updates,boundary).map_err(|_|err())
}
fn validate_route(observation:&RecruitObservation,read:&ParsedObservation,pool:u32,consumption:&Consumption,options:&Value)
    ->StoredResult<()> {
    let evidence=observation.evidence();
    let full=&evidence["full"]["data"];
    let pools=full["recruit_list"].as_array().ok_or_else(err)?;
    let native=pools.iter().find(|row|row["group_id"]==pool).ok_or_else(err)?;
    let single=native["draw_list"].as_array().ok_or_else(err)?.iter().find(|row|row["times"]==1).ok_or_else(err)?;
    let kv=single["kv_list"].as_array().ok_or_else(err)?;
    let mut quota=kv.iter().find(|row|row["key"]==4).map(|row|small(row,"val")).transpose()?.ok_or_else(err)?;
    let mut next=kv.iter().find(|row|row["key"]==5).map(|row|small(row,"val")).transpose()?.ok_or_else(err)?;
    for packet in read.frames.iter().filter(|packet|packet.sequence>observation.native_sources().0.sequence) {
        let data=packet.data.as_ref().ok_or_else(err)?;
        if packet.command==23202 && data["group_id"]==pool {quota=small(data,"free_times")?;next=small(data,"free_cd_end")?;}
        if packet.command==23204 {
            if let Some(row)=data["recruit_group"].as_array().ok_or_else(err)?.iter().find(|row|row["group_id"]==pool) {
                let single=row["draw_list"].as_array().ok_or_else(err)?.iter().find(|row|row["times"]==1).ok_or_else(err)?;
                let kv=single["kv_list"].as_array().ok_or_else(err)?;
                quota=kv.iter().find(|row|row["key"]==4).map(|row|small(row,"val")).transpose()?.ok_or_else(err)?;
                next=kv.iter().find(|row|row["key"]==5).map(|row|small(row,"val")).transpose()?.ok_or_else(err)?;
            }
        }
    }
    let free=matches!(pool,100|300)&&quota>0;
    let quantity=|bid:u32|read.bag.instances().values().filter(|row|row.base_id()==bid)
        .try_fold(None,|sum:Option<u32>,row|sum.unwrap_or(0).checked_add(row.quantity()).map(Some)).ok_or_else(err);
    let high=quantity(10403)?;
    if pool==300 {
        let campaign=read.frames.iter().find(|packet|packet.command==13000).and_then(|packet|packet.data.as_ref()).ok_or_else(err)?;
        if small(campaign,"max_dun_id")?<10020 {return Err(err());}
    }
    match consumption {
        Consumption::Free {remaining_before,next_free_at} if free&&*remaining_before==quota&&*next_free_at==next=>Ok(()),
        Consumption::OwnedItem {base_id,quantity:1} if !free&&(*base_id==10403&&pool==300||*base_id==10401&&pool==100)
            && quantity(*base_id)?.is_some_and(|count|count>=1)=>Ok(()),
        Consumption::Friendship {asset_id:14,quantity:100} if !free&&pool==200&&small(&read.wallet,"friend_point")?>=100=>Ok(()),
        paid if paid.paid_total()==Some(220) && !free&&pool==300&&high.is_none()
            && options["allow_gold"]==true
            && paid.paid_balance(small(&read.wallet,"gold")?,small(&read.wallet,"red_gold")?).is_some()=>Ok(()),
        _=>Err(err()),
    }
}
