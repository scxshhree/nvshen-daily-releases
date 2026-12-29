//! Arena acquisitions and refresh facts; no sender or replay permission.
use super::*;
use serde::{Deserialize,Serialize};

#[derive(Clone,Copy,Debug,Deserialize,Serialize,PartialEq,Eq)]
pub(crate) enum ControlKind {Buy,Refresh}
pub(crate) fn recheck_refresh(before:&Before,after:&Before)->Result<Value>{
    if before.role.rid!=after.role.rid || before.role.server_id!=after.role.server_id
        || before.role.name!=after.role.name || after.now<=before.now
        || server_day(after.now)!=server_day(before.now) || !after.can_enter()?
        || before.state["start_time"]!=after.state["start_time"]
        || before.state["end_time"]!=after.state["end_time"]
    {return Err(invalid("竞技场角色、赛季或日期不匹配"));}
    let mut changes=Vec::new();
    if after.refresh_at()?<=before.refresh_at()? || after.refresh_at()?<i64::from(before.now){changes.push("刷新时间未推进");}
    if after.opponents.is_empty(){changes.push("对手列表为空");}
    if before.had!=after.had {changes.push("挑战记录变化");}
    if before.logs!=after.logs {changes.push("战报变化");}
    if before.state["score"]!=after.state["score"] {changes.push("积分变化");}
    if number(&before.state,"buy_combat_num")?!=number(&after.state,"buy_combat_num")? {changes.push("购买次数变化");}
    if before.free!=after.free {changes.push("免费次数变化");}
    if before.tickets()?!=after.tickets()? {changes.push("挑战券变化");}
    if !changes.is_empty(){return Err(invalid(&format!("竞技场刷新未核实：{}",changes.join("、"))));}
    Ok(json!({"refreshObserved":after.refresh_at()?,"grantsReplay":false}))
}
impl ControlKind {
    pub(crate) fn command(self)->u16 {match self {Self::Buy=>20207,Self::Refresh=>20206}}
    pub(crate) fn values(self)->Value {match self {Self::Buy=>json!({"num":1}),Self::Refresh=>json!({})}}
    pub(crate) fn price(self)->u64 {match self {Self::Buy=>20,Self::Refresh=>0}}
}
pub(crate) fn buy_limit(options:&Value)->Result<u64> {
    options.get("max_buy").map_or(Ok(0),|value| {
        let count=match value {Value::Bool(flag)=>u64::from(*flag),_=>value.as_u64().ok_or_else(||invalid("invalid original purchase limit"))?};
        if count>3 {return Err(invalid("invalid original purchase limit"));}Ok(count)
    })
}

pub(crate) fn ticket_total(instances:&BTreeMap<u32,OrdinaryInstance>)->Result<u64> {
    instances.values().filter(|row|row.base_id()==10103).try_fold(0u64,|total,row| {
        row.no_expiry().map_err(|_|invalid("ticket expiry is not independently attributable"))?;
        total.checked_add(u64::from(row.quantity())).ok_or_else(||invalid("ticket quantity overflow"))
    })
}
impl Before {
    pub(crate) fn tickets(&self)->Result<u64> {ticket_total(&self.instances)}
    pub(crate) fn can_enter(&self)->Result<bool> {
        Ok(self.unlocked&&self.idle&&self.now>=number(&self.state,"start_time")?
            &&self.now<number(&self.state,"end_time")?)
    }
    pub(crate) fn refresh_at(&self)->Result<i64> {signed(&self.state,"ref_time")}
    pub(crate) fn has_opponents(&self)->bool {!self.opponents.is_empty()}
    pub(crate) fn exhausted(&self,seen:&BTreeSet<(u32,String)>)->bool {
        !self.opponents.is_empty()&&self.opponents.iter().all(|target|
            target.status!=0||seen.contains(&(target.rid,target.server.clone())))
    }
    // A sparse bounded page cannot prove an absent item count is zero. This
    // special case proves absence by covering every original ordinary slot.
    pub(crate) fn ticket_absence(&self)->Result<bool> {
        if self.tickets()?!=0 {return Ok(false);}
        let volume=self.bag_evidence["header"]["volume"].as_u64()
            .filter(|size|*size>0&&*size<=u64::from(u16::MAX)).ok_or_else(||invalid("ordinary capacity unavailable"))?;
        let positions=self.instances.values().map(|row|u64::from(row.position())).collect::<BTreeSet<_>>();
        Ok(positions.len()==self.instances.len()&&positions.len()==volume as usize
            &&positions.iter().copied().eq(1..=volume))
    }
    pub(crate) fn plan_excluding(&self,options:&Value,excluded:&BTreeSet<(u32,String)>)->Result<Option<Plan>> {
        if excluded.len()>12 {return Err(invalid("arena exclusion bound exceeded"));}
        let mut next=self.clone();
        next.opponents.retain(|target|!excluded.contains(&(target.rid,target.server.clone())));
        let mut plan=next.plan(options)?;
        if let Some(plan)=&mut plan {plan.excluded=excluded.iter().cloned().collect();}
        Ok(plan)
    }
    pub(crate) fn plan_excluding_profile(&self,original:&Value,excluded:&BTreeSet<(u32,String)>,profile:Option<&Value>)->Result<Option<Plan>> {
        let Some(profile)=profile else{return self.plan_excluding(original,excluded);};
        let goals=super::execution::ExecutionGoals235::replay(original,Some(profile))?;
        let mut plan=self.plan_excluding(goals.effective(),excluded)?;
        if let Some(plan)=&mut plan {
            plan.options=original.clone();plan.execution_profile=goals.evidence();
        }
        Ok(plan)
    }
    pub(crate) fn replay_plan(&self,options:&Value,evidence:&Value)->Result<Option<Plan>> {
        let excluded=evidence.get("excludedTargets").map(|value| {
            let rows:Vec<(u32,String)>=serde::Deserialize::deserialize(value).map_err(|_|invalid("invalid excluded target"))?;
            if rows.len()>12||rows.iter().any(|(rid,_)|*rid==0)||rows.windows(2).any(|pair|pair[0]>=pair[1]) {
                return Err(invalid("invalid excluded target sequence"));
            }
            Ok(rows.into_iter().collect::<BTreeSet<_>>())
        }).transpose()?.unwrap_or_default();
        self.plan_excluding_profile(options,&excluded,evidence.get("executionProfile"))
    }
    pub(crate) fn control_allowed(&self,kind:ControlKind,options:&Value,bought:u32)->Result<()> {
        if !self.can_enter()?||options.get("dry_run").is_some_and(|value|value!=false) {
            return Err(invalid("arena control is outside its original live conditions"));
        }
        let daily_only=options.get("daily_only").map_or(Ok(true),|value|value.as_bool().ok_or_else(||invalid("invalid saved daily switch")))?;
        if daily_only {
            let daily=self.packets.iter().find(|packet|packet.command==10400).and_then(|packet|packet.data.as_ref())
                .and_then(|value|value["quest_list"].as_array()).ok_or_else(||invalid("daily state missing before arena control"))?;
            let matching=daily.iter().filter(|row|row["id"]==90005).collect::<Vec<_>>();
            if matching.len()!=1||matching[0]["finish"]!=0 {return Err(invalid("daily-only arena no longer authorizes extra controls"));}
        }
        match kind {
            ControlKind::Buy=>{
                let limit=buy_limit(options)?;
                if self.free!=0||!self.ticket_absence()?||u64::from(bought)>=limit {
                    return Err(invalid("original purchase limit or ticket absence is unconfirmed"));
                }
                if number(&self.wallet,"gold")?<20 {return Err(invalid("original purchase balance is insufficient"));}
            },
            ControlKind::Refresh=>{
                if self.refresh_at()?>i64::from(self.now) {return Err(invalid("server refresh cooldown is not finished"));}
            },
        }
        Ok(())
    }
    pub(crate) fn wallet_gold(&self)->Result<u64> {Ok(u64::from(number(&self.wallet,"gold")?))}
}
impl Plan {
    pub(crate) fn target_identity(&self)->(u32,String) {(self.target.rid,self.target.server.clone())}
}

pub(crate) fn settle_control(codec:&Codec,before:&Before,kind:ControlKind,options:&Value,bought:u32,
    history:&[Packet],after:&Before)->Result<Value> {
    pinned(codec)?;before.control_allowed(kind,options,bought)?;
    bounded(codec,history,Some(before.cursor))?;
    let canonical=Codec::bundled().map_err(|_|invalid("native codec missing"))?;
    for command in [20206u16,20207] {
        if codec.schema.send.get(&command.to_string())!=canonical.schema.send.get(&command.to_string())
            ||codec.schema.recv.get(&command.to_string())!=canonical.schema.recv.get(&command.to_string()) {
            return Err(invalid("changed arena control schema"));
        }
    }
    if before.role.rid!=after.role.rid||before.role.server_id!=after.role.server_id||before.role.name!=after.role.name
        ||after.now<before.now||server_day(after.now)!=server_day(before.now)||!after.can_enter()?
        ||before.state["start_time"]!=after.state["start_time"]||before.state["end_time"]!=after.state["end_time"]
        ||before.had!=after.had||before.logs!=after.logs||before.state["score"]!=after.state["score"]
        ||before.state["rank"]!=after.state["rank"]||history.last().map(|packet|packet.sequence)!=Some(after.cursor) {
        return Err(invalid("arena control native scope changed"));
    }
    let by_sequence=history.iter().map(|packet|(packet.sequence,packet)).collect::<BTreeMap<_,_>>();
    if after.packets.iter().any(|packet|by_sequence.get(&packet.sequence).is_none_or(|old|!same_packet(old,packet))) {
        return Err(invalid("arena control after read is foreign"));
    }
    let ack=single(history,kind.command())?;
    if number(data(ack)?,"code")?!=1 {return Err(invalid("arena control was not accepted"));}
    if history.iter().any(|packet|matches!(packet.command,20203|20209|20210|20006)
        ||matches!(packet.command,20206|20207)&&packet.command!=kind.command()) {
        return Err(invalid("unrelated arena mutation appeared inside control history"));
    }
    let mut wallet=Snapshot::full(before.cursor,Some(before.wallet.clone()));
    let mut instances=before.instances.clone();let mut item_gains=BTreeMap::new();
    let mut debit=0u64;let mut credit=0u64;let mut fresh_wallet=false;
    for packet in history {
        if packet.command==10301 {
            let row=data(packet)?;
            if number(row,"rid")?!=before.role.rid||text(row,"srv_id")?!=before.role.server_id {
                return Err(invalid("control role changed in native history"));
            }
        }
        if packet.command==1199 {
            let now=number(data(packet)?,"time")?;
            if now<before.now||now>after.now||server_day(now)!=server_day(before.now) {
                return Err(invalid("control clock changed in native history"));
            }
        }
        if packet.command==10305 {
            let old=wallet.data.clone().ok_or_else(||invalid("control wallet invalid"))?;
            apply_assets(&mut wallet,packet)?;
            let next=wallet.data.as_ref().ok_or_else(||invalid("control wallet invalid"))?;
            for key in labels()?.values() {
                if old.get(key).is_none()&&next.get(key).is_none() {continue;}
                let first=number(&old,key)?;let last=number(next,key)?;
                if key=="gold" {
                    debit=debit.checked_add(u64::from(first.saturating_sub(last))).ok_or_else(||invalid("control debit overflow"))?;
                    credit=credit.checked_add(u64::from(last.saturating_sub(first))).ok_or_else(||invalid("control credit overflow"))?;
                }else if first!=last {return Err(invalid("unrelated asset changed inside arena control"));}
            }
        }else if packet.command==10302 {
            if wallet.data.as_ref()!=packet.data.as_ref() {return Err(invalid("control wallet does not replay native deltas"));}
            fresh_wallet=true;
        }else if matches!(packet.command,10510|10511|10512) {
            bag_update(&mut instances,packet,&mut item_gains)?;
        }
    }
    if !fresh_wallet||wallet.data.as_ref()!=Some(&after.wallet)||instances!=after.instances
        ||before.bag_evidence["header"]!=after.bag_evidence["header"]||credit!=0||debit!=kind.price() {
        return Err(invalid("arena control gross resources are unconfirmed"));
    }
    let old_buy=number(&before.state,"buy_combat_num")?;
    let new_buy=number(&after.state,"buy_combat_num")?;
    match kind {
        ControlKind::Buy=>{
            let acquired=after.free.checked_sub(before.free).map(u64::from).unwrap_or(0)
                .checked_add(after.tickets()?.checked_sub(before.tickets()?).unwrap_or(0))
                .ok_or_else(||invalid("purchase counter overflow"))?;
            if old_buy.checked_add(1)!=Some(new_buy)||acquired!=1 {return Err(invalid("purchase was not independently observed"));}
            let ordinary=|instances:&BTreeMap<u32,OrdinaryInstance>|instances.iter().filter(|(_,row)|row.base_id()!=10103)
                .map(|(id,row)|(*id,row.clone())).collect::<BTreeMap<_,_>>();
            if ordinary(&before.instances)!=ordinary(&after.instances)||item_gains.keys().any(|bid|*bid!=10103) {
                return Err(invalid("purchase changed an unrelated original inventory instance"));
            }
        },
        ControlKind::Refresh=>{
            if old_buy!=new_buy||before.free!=after.free||before.instances!=after.instances
                ||history.iter().any(|packet|matches!(packet.command,10510|10511|10512))
                ||after.refresh_at()?<=before.refresh_at()?||after.refresh_at()?<i64::from(before.now)||after.opponents.is_empty() {
                return Err(invalid("fresh opponent refresh state is unconfirmed"));
            }
        },
    }
    Ok(json!({"command":kind.command(),"values":kind.values(),"grossGoldDebit":debit,"grossGoldIncome":credit,
        "acquiredAttempts":u32::from(kind==ControlKind::Buy),"refreshed":kind==ControlKind::Refresh,
        "before":before.evidence(),"after":after.evidence(),"ack":fact(ack),"grantsReplay":false}))
}
