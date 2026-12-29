//! A later read can independently establish quota and daily progress. It is neither a
//! draw receipt nor an ACK. Keep the original attempt and all its bytes intact.
use super::*;
use std::collections::{BTreeMap,BTreeSet};
use crate::transport::{Session,recruit_native_read::RecruitBefore};

const TABLE:&str="recruit_daily_observations_v1";
const SQL:&str="CREATE TABLE recruit_daily_observations_v1 (
    attempt TEXT PRIMARY KEY, proof TEXT NOT NULL)";

#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    attempt:String,
    before_hash:String,
    wire_hash:String,
    reason:String,
    readings:Vec<Fact>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    before_tower:Option<Vec<Fact>>,
}

pub(super) fn load(db:&Connection,owner:Option<&crate::economic::role_owner::RoleOwner>)->Result<BTreeMap<String,Observation>,Error> {
    let mut out=BTreeMap::new();
    if !table_present(db,TABLE)? {return Ok(out);}
    let schema:String=db.query_row("SELECT sql FROM sqlite_master WHERE name=?1",[TABLE],|r|r.get(0))
        .map_err(|_|Error::Storage)?;
    let triggers:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='trigger' AND tbl_name=?1)",
        [TABLE],|r|r.get(0)).map_err(|_|Error::Storage)?;
    if triggers || normalized_sql(&schema)!=normalized_sql(SQL) {return Err(Error::Storage);}
    let cleanup=if table_present(db,CLEANUP)? {
        "LEFT JOIN recruit_cleanup_attempts_v1 c ON c.id=o.attempt"
    }else{"LEFT JOIN (SELECT NULL id,NULL identity,NULL role_key) c ON 0"};
    let mut query=db.prepare(&format!("SELECT o.attempt,o.proof FROM recruit_daily_observations_v1 o
        LEFT JOIN recruit_draw_attempts_v1 a ON a.id=o.attempt
        {cleanup}
        WHERE ?1 IS NULL OR (a.id IS NULL AND c.id IS NULL) OR a.identity=?1 OR a.role_key=?2
            OR c.identity=?1 OR c.role_key=?2")).map_err(|_|Error::Storage)?;
    let records=query.query_map(params![owner.map(|o|o.identity()),owner.map(|o|o.role_key())],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).map_err(|_|Error::Storage)?;
    for record in records {
        let (id,raw)=record.map_err(|_|Error::Storage)?;
        if out.len()>=MAX_ROWS || out.insert(id,decode(&raw)?).is_some(){return Err(Error::Storage);}
    }
    Ok(out)
}

fn quest(data:&Value)->Result<&Value,Error>{
    let mut quests=data["quest_list"].as_array().ok_or(Error::Storage)?.iter().filter(|q|q["id"]==90003);
    let q=quests.next().ok_or(Error::Storage)?;
    let [progress]=q["progress"].as_array().ok_or(Error::Storage)?.as_slice() else {return Err(Error::Storage)};
    let value=integer(progress,"value")?;
    if quests.next().is_some() || progress["target_val"]!=3 || value>3 || progress["finish"]!=u8::from(value==3)
        || q["finish"]!=u8::from(value==3) {return Err(Error::Storage);}
    Ok(q)
}

fn free_quota(panel:&Value,pool:u32)->Result<(u32,u32),Error>{
    let unique=|rows:&'static str,field:&'static str,id:u32,root:&Value| ->Result<Value,Error> {
        let mut found=root[rows].as_array().ok_or(Error::Storage)?.iter().filter(|row|row[field]==id);
        let only=found.next().ok_or(Error::Storage)?;
        if found.next().is_some(){return Err(Error::Storage);}
        Ok(only.clone())
    };
    let group=unique("recruit_list","group_id",pool,panel)?;
    let single=unique("draw_list","times",1,&group)?;
    Ok((integer(&unique("kv_list","key",4,&single)?,"val")?,integer(&unique("kv_list","key",5,&single)?,"val")?))
}

fn roster<'a>(pages:impl Iterator<Item=&'a Value>)->Result<(u32,u32,BTreeSet<(u32,u32)>),Error>{
    let mut ids=BTreeSet::new();
    let mut result=BTreeSet::new();
    let mut header=None;
    for page in pages {
        let h=(integer(page,"num")?,integer(page,"buy_num")?);
        if h.0==0 || header.replace(h).is_some_and(|old|old!=h){return Err(Error::Storage);}
        for partner in page["partners"].as_array().ok_or(Error::Storage)? {
            let id=integer(partner,"partner_id")?;
            if id==0 || !ids.insert(id){return Err(Error::Storage);}
            result.insert((id,integer(partner,"bid")?));
        }
    }
    let (cap,buy)=header.ok_or(Error::Storage)?;
    if ids.len()>cap as usize{return Err(Error::Storage);}
    Ok((cap,buy,result))
}

// A new roster can establish that the exact selected set was retained or
// removed. It never awards a draw, a refund or a reusable cleanup credit.
fn cleanup_observation(before:&Before,readings:&[Fact])->Result<&'static str,Error>{
    let [clock,role,wallet,pool,daily,base @ ..]=readings else{return Err(Error::Proof)};
    let old=&before.original_before["rechecked"];
    let at=i64::from(integer(&clock.data,"time")?);
    if !before.is_daily_cleanup() || [clock.command,role.command,wallet.command,pool.command,daily.command]!=[1199,10301,10302,23200,10400]
        || base.is_empty() || base.len()>64 || base.iter().any(|f|f.command!=11025)
        || readings[1..].iter().any(|f|f.sequence>=clock.sequence)
        || at<before.timestamp+180 || crate::spending::server_day(at).map_err(native_error)?!=before.day
        || role.data["rid"]!=before.rid || role.data["srv_id"]!=before.server || role.data["name"]!=old["name"]
        || ["gold","red_gold"].iter().any(|&k|wallet.data[k]!=old["wallet"][k]) {return Err(Error::Proof);}
    let frames=old["frames"].as_array().ok_or(Error::Proof)?;
    let original=|cmd:u16|frames.iter().rev().find(|p|p["command"]==cmd).map(|p|&p["data"]).ok_or(Error::Proof);
    let id=integer(&before.original_before["pendingIntent"],"pool")?;
    let previous=free_quota(original(23200)?,id)?;
    let now=free_quota(&pool.data,id)?;
    let refreshed=previous.0==0 && i64::from(previous.1)>before.timestamp && i64::from(previous.1)<=at
        && (before.timestamp+10800)/86400<(at+10800)/86400 && now==(1,0);
    if quest(original(10400)?)?!=quest(&daily.data)? || quest(&daily.data)?["finish"]!=0
        || (previous!=now && !refreshed) {return Err(Error::Proof);}
    let targets=before.request["list"].as_array().ok_or(Error::Proof)?;
    let planned=before.proposal["selected"].as_array().ok_or(Error::Proof)?;
    if !(1..=3).contains(&targets.len()) || targets.len()!=planned.len()
        || before.proposal["requiredDeficit"]!=targets.len() {return Err(Error::Proof);}
    let mut selected=std::collections::BTreeSet::new();
    for (target,entry) in targets.iter().zip(planned) {
        let id=integer(target,"partner_id")?;
        if id==0 || entry["id"]!=id || !selected.insert(id) {return Err(Error::Proof);}
    }
    let windows=old["passes"][1]["windows"].as_array().ok_or(Error::Proof)?;
    let mut owned=windows.iter().filter(|w|w["domain"]==1);
    let pages=owned.next().ok_or(Error::Proof)?["packets"].as_array().ok_or(Error::Proof)?;
    if owned.next().is_some(){return Err(Error::Proof);}
    let mut prior=roster(pages.iter().filter(|p|p["command"]==11025).map(|p|&p["data"]))?;
    let current=roster(base.iter().map(|p|&p.data))?;
    if prior.2.len()!=prior.0 as usize || !selected.iter().all(|id|prior.2.iter().any(|p|p.0==*id)) {
        return Err(Error::Proof);
    }
    if prior==current {return Ok("cleanup_roster_unchanged");}
    prior.2.retain(|p|!selected.contains(&p.0));
    if prior==current {return Ok("cleanup_slot_observed");}
    Err(Error::Proof)
}

#[cfg(test)]
pub(super) fn observed(before:&Before,readings:&[Fact])->Result<&'static str,Error>{
    observed_at(before,readings,None)
}
fn daily_gold_matches(old:&Value,daily:&Value,wallet:&Value)->bool {
    let (Some(old_gold),Some(gold))=(old["wallet"]["gold"].as_u64(),wallet["gold"].as_u64()) else{return false};
    if old_gold==gold{return true;}
    let (Ok(start),Ok(end))=(integer(&old["wallet"],"activity"),integer(wallet,"activity")) else{return false;};
    crate::free_rewards::activity_chest_credit(&old["daily"]["data"],daily,start,end)
        .is_some_and(|n|old_gold.checked_add(u64::from(n))==Some(gold))
}
pub(super) fn observed_at(before:&Before,readings:&[Fact],before_tower:Option<&[Fact]>)->Result<&'static str,Error>{
    if before.is_daily_cleanup() && before_tower.is_none() {return cleanup_observation(before,readings);}
    let [clock,role,wallet,pool,daily,rest @ ..]=readings else {return Err(Error::Proof)};
    let (base,bag)=rest.split_at(rest.iter().take_while(|p|p.command==11025).count());
    let ticket=before.request["recruit_type"]==4;
    if [clock.command,role.command,wallet.command,pool.command,daily.command]!=[1199,10301,10302,23200,10400]
        || base.is_empty() || base.len()>64 || base.iter().any(|p|p.command!=11025)
        || readings[1..].iter().any(|p|p.sequence>=clock.sequence)
        || !before.is_no_diamond_daily() || (!ticket && !bag.is_empty()) {return Err(Error::Proof);}
    let at=i64::from(integer(&clock.data,"time")?);
    let old=&before.original_before;
    let cycle=|t:i64|(t+10_800)/86_400;
    if !ticket && cycle(at)>cycle(before.timestamp) {
        let previous=roster(old["base"].as_array().ok_or(Error::Proof)?.iter().map(|p|&p["data"]))?;
        let current=roster(base.iter().map(|p|&p.data))?;
        let q=quest(&old["daily"]["data"])?;
        if before_tower.is_some() || before.request["times"]!=1 || before.request["recruit_type"]!=1
            || before.proposal["consumption"]!=json!({"Free":{"remaining_before":1,"next_free_at":0}})
            || role.data["rid"]!=before.rid || role.data["srv_id"]!=before.server
            || role.data["name"]!=old["role"]["data"]["name"] || old["poolUpdates"]!=json!([])
            || crate::spending::server_day(at).map_err(native_error)?!=before.day || at<before.timestamp+180
            || current!=previous || q["finish"]!=0 || q!=quest(&daily.data)?
            || free_quota(&pool.data,integer(&before.request,"group_id")?)?!=(1,0) {return Err(Error::Proof);}
        return Ok("free_cycle_expired_no_progress");
    }
    let comparison=if let Some([prior_role,prior_daily,prior_wallet,prior_clock])=before_tower {
        let previous=i64::from(integer(&prior_clock.data,"time")?);
        if !ticket || previous<=before.timestamp || previous>=at || prior_role.data["rid"]!=before.rid
            || prior_role.data["srv_id"]!=before.server || prior_role.data["name"]!=role.data["name"]
            || quest(&prior_daily.data)?!=quest(&daily.data)?
            || integer(&prior_wallet.data,"gold")?.checked_sub(20)!=Some(integer(&wallet.data,"gold")?)
            || integer(&prior_wallet.data,"red_gold")?!=integer(&wallet.data,"red_gold")? {return Err(Error::Proof);}
        prior_wallet
    }else if before_tower.is_some(){return Err(Error::Proof)}else{wallet};
    if at<before.timestamp+60 || crate::spending::server_day(at).map_err(native_error)?!=before.day
        || (!ticket && cycle(at)!=cycle(before.timestamp)) || role.data["rid"]!=before.rid || role.data["srv_id"]!=before.server
        || role.data["name"]!=old["role"]["data"]["name"] || old["poolUpdates"]!=json!([])
        || !daily_gold_matches(old,&daily.data,&comparison.data)
        || integer(&comparison.data,"red_gold")?!=integer(&old["wallet"],"red_gold")? {return Err(Error::Proof);}
    let q0=quest(&old["daily"]["data"])?;
    let q1=quest(&daily.data)?;
    let b=roster(old["base"].as_array().ok_or(Error::Proof)?.iter().map(|p|&p["data"]))?;
    let a=roster(base.iter().map(|p|&p.data))?;
    let id=integer(&before.request,"group_id")?;
    let previous=free_quota(&old["pool"]["data"],id)?;
    let after=free_quota(&pool.data,id)?;
    if old["consumption"]!=before.proposal["consumption"] || old["request"]!=before.request {return Err(Error::Proof);}
    if ticket {
        let item=if id==100 {10401}else{10403};
        if (cycle(at)==cycle(before.timestamp) && after!=previous) || before.proposal["consumption"]!=json!({"OwnedItem":{"base_id":item,"quantity":1}})
            || bag.first().map(|p|p.command)!=Some(10500) || bag.iter().skip(1).any(|p|p.command!=10504)
            || bag.len()!=old["bag"].as_array().ok_or(Error::Proof)?.len() {return Err(Error::Proof);}
        let count=|data:&Value|->Result<u32,Error>{
            data["item_list"].as_array().ok_or(Error::Proof)?.iter().filter(|v|v["base_id"]==item)
                .try_fold(0u32,|n,v|n.checked_add(integer(v,"quantity")?).ok_or(Error::Proof))
        };
        let initial=old["bag"].as_array().ok_or(Error::Proof)?.iter().try_fold(0u32,|n,v|n.checked_add(count(&v["data"])?).ok_or(Error::Proof))?;
        let current=bag.iter().try_fold(0u32,|n,v|n.checked_add(count(&v.data)?).ok_or(Error::Proof))?;
        if matches!(id,100|300) && before.request["times"] == 1 && initial > 0 && current == initial
            && before_tower.is_none() && at >= before.timestamp + 180 && cycle(at) == cycle(before.timestamp)
            && a == b && q0 == q1 && q0["finish"] == 0 {
            return Ok("ticket_daily_unchanged");
        }
        if initial.checked_sub(1)!=Some(current) {return Err(Error::Proof);}
    } else {
    let consumption=&before.proposal["consumption"]["Free"];
    // A zero next-free timestamp and the same quota exclude a cooldown refill.
    if previous!=(1,0) || integer(consumption,"remaining_before")?!=1
        || integer(consumption,"next_free_at")?!=0 {return Err(Error::Proof);}
    if after==previous && a==b && q0==q1 && q0["finish"]==0 {return Ok("free_daily_unchanged");}
    if after.0!=0 || i64::from(after.1)<=at {return Err(Error::Proof);}
    }
    let start=integer(&q0["progress"][0],"value")?;
    let mut next=q0.clone();
    next["progress"][0]["value"]=json!(start+1);
    next["finish"]=json!(u8::from(start==2));
    next["progress"][0]["finish"]=next["finish"].clone();
    if start>=3 || q1!=&next
        || a.0!=b.0 || a.1!=b.1 || !b.2.is_subset(&a.2) || a.2.len()!=b.2.len()+1 {
        return Err(Error::Proof);
    }
    Ok(if ticket {"ticket_daily_progress"} else {"free_daily_progress"})
}

pub(super) fn validate(row:&Row,proof:&Observation)->Result<(),Error>{
    if !matches!((row.state.as_str(),row.version,row.ack.is_some()),("wire_entered",2,false)|("ack",3,true)|("known",4,true)) || row.debit_id.is_some()
        || row.known.is_some()!=(row.state=="known") || row.terminal.is_some() || proof.attempt!=row.before.attempt
        || proof.before_hash!=row.before.hash()?
        || proof.wire_hash!=digest(encode(row.wire.as_ref().ok_or(Error::Proof)?)?.as_bytes()) {
        return Err(Error::Storage);
    }
    for packet in &proof.readings {packet.validate()?;}
    if row.before.family=="cleanup" {
        if proof.before_tower.is_some() || row.known.is_some()
            || cleanup_observation(&row.before,&proof.readings)?!=proof.reason {return Err(Error::Proof);}
        if let Some(ack)=&row.ack {
            let reply=&ack.facts["packet"]["data"];
            if proof.reason!="cleanup_slot_observed" || reply["code"]!=1 || reply["list"]!=row.before.request["list"] {
                return Err(Error::Proof);
            }
        }
        return Ok(());
    }
    if proof.reason=="expired_free_quota" {
        let [role,idle,quests,clock]=proof.readings.as_slice() else{return Err(Error::Proof)};
        let at=i64::from(integer(&clock.data,"time")?);
        if row.state!="wire_entered" || !row.before.is_no_diamond_daily()
            || row.before.request["recruit_type"]!=1 || proof.before_tower.is_some()
            || [role.command,idle.command,quests.command,clock.command]!=[10301,20030,10400,1199]
            || !(role.sequence<idle.sequence && idle.sequence<quests.sequence && quests.sequence<clock.sequence)
            || role.data["rid"]!=row.before.rid || role.data["srv_id"]!=row.before.server
            || idle.data["is_in_combat"]!=0 || (at+10800)/86400<=(row.before.timestamp+10800)/86400 {
            return Err(Error::Proof);
        }
        return super::super::daily_reset::check_reset(&quests.data,at,row.before.day,90003);
    }
    if let Some(prior)=&proof.before_tower {
        if prior.iter().map(|v|v.command).ne([10301,10400,10302,1199]) {return Err(Error::Storage);}
        for packet in prior {packet.validate()?;}
    }
    if observed_at(&row.before,&proof.readings,proof.before_tower.as_deref())?!=proof.reason {return Err(Error::Storage);}
    if let Some(known)=&row.known {
        let progress=&known.facts["dailyProgress"];
        if quest(&progress["afterPacket"]["data"])?!=quest(&proof.readings[4].data)?
            || !matches!(proof.reason.as_str(),"ticket_daily_progress"|"free_daily_progress") {
            return Err(Error::Proof);
        }
    }
    if row.before.request["recruit_type"] == 4 && row.ack.is_none() {
        let at = i64::from(integer(&proof.readings[0].data, "time")?);
        if row.state != "wire_entered" || !matches!(row.before.request["group_id"].as_u64(),Some(100|300))
            || row.before.request["times"] != 1 || proof.before_tower.is_some()
            || at < row.before.timestamp + 180 || (at+10800)/86400 != (row.before.timestamp+10800)/86400
            || !matches!(proof.reason.as_str(), "ticket_daily_progress" | "ticket_daily_unchanged") {
            return Err(Error::Proof);
        }
    }
    if let Some(ack)=&row.ack {
        let reply=&ack.facts["packet"]["data"];
        let original=&row.before.original_before;
        let prev=roster(original["base"].as_array().ok_or(Error::Storage)?.iter().map(|p|&p["data"]))?;
        let after=roster(proof.readings[5..].iter().filter(|p|p.command==11025).map(|p|&p.data))?;
        let &(id,bid)=after.2.difference(&prev.2).next().ok_or(Error::Proof)?;
        let new=proof.readings[5..].iter().filter_map(|f|f.data["partners"].as_array()).flatten()
            .find(|p|p["partner_id"]==id).ok_or(Error::Proof)?;
        if !matches!(proof.reason.as_str(),"free_daily_progress"|"ticket_daily_progress") || reply["group_id"]!=row.before.request["group_id"] || reply["times"]!=1
            || reply["partner_bids"]!=json!([{"partner_bid":bid,"init_star":new["star"]}])
            || reply["partner_chips"]!=json!([]) {return Err(Error::Proof);}
    }
    Ok(())
}

pub(super) fn record_reset(db:&Connection,journal:&Journal,day:i64,packets:&[Packet;4])->Result<usize,Error>{
    let owner=journal.role_owner.as_ref().ok_or(Error::Proof)?;
    let mut count=0;
    for row in scoped_rows(db,Some(owner))? {
        let b=&row.before;
        if !row.pending() || row.state!="wire_entered" || b.day>=day || !b.is_no_diamond_daily()
            || b.request["recruit_type"]!=1 || b.identity()?!=journal.identity || b.journal!=journal.path
            || !owner.matches_role(b.rid,&b.server) {continue;}
        let proof=Observation{attempt:b.attempt.clone(),before_hash:b.hash()?,
            wire_hash:digest(encode(row.wire.as_ref().ok_or(Error::Proof)?)?.as_bytes()),
            reason:"expired_free_quota".into(),readings:packets.iter().map(Fact::capture).collect::<Result<_,_>>()?,
            before_tower:None};
        if validate(&row,&proof).is_err() {continue;}
        if !table_present(db,TABLE)? {db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
        count+=db.execute("INSERT INTO recruit_daily_observations_v1 (attempt,proof) VALUES (?,?)",
            params![proof.attempt,encode(&proof)?]).map_err(|_|Error::Storage)?;
    }
    if count>0 {scoped_rows(db,Some(owner))?;}
    Ok(count)
}

impl Journal {
    pub(crate) fn daily_high_observed(&self,day:i64)->Result<bool,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(false);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        let proofs=load(&db,self.role_owner.as_ref())?;
        for row in scoped_rows(&db,self.role_owner.as_ref())? {
            if row.before.day!=day || row.before.identity()?!=self.identity || !row.before.is_no_diamond_daily()
                || row.before.request["group_id"]!=300 {continue;}
            self.check_bound_role(row.before.rid,&row.before.server)?;
            if row.state=="complete" || row.rechecked && proofs.get(&row.before.attempt)
                .is_some_and(|proof|matches!(proof.reason.as_str(),"free_daily_progress"|"ticket_daily_progress")) {return Ok(true);}
        }
        Ok(false)
    }
    pub(crate) fn observe_free_daily_draw(&self,session:&Session,before:&RecruitBefore)->Result<(),Error>{
        let (admission,packets)=before.daily_recheck_packets().map_err(native_error)?;
        if self.identity!=admission.identity() || self.path!=admission.journal_path().map_err(native_error)? {
            return Err(Error::Changed);
        }
        self.check_bound_role(before.role().rid,&before.role().server_id)?;
        let legacy=admission.recruit_source_lock().map_err(native_error)?;
        let custody=crate::settings::recruit::JournalCustody::capture(&self.path).map_err(native_error)?;
        let mut readings=packets.into_iter().map(Fact::capture).collect::<Result<Vec<_>,_>>()?;
        self.recruit_database(TransactionBehavior::Immediate,||{
            before.check_current(session).map_err(native_error)?;
            if let Some(lock)=&legacy {lock.current(&self.identity).map_err(native_error)?;}
            custody.current().map_err(native_error)
        },|db|{
            let row=scoped_rows(db,self.role_owner.as_ref())?.into_iter().find(|r|r.pending()&&r.before.identity().as_ref()==Ok(&self.identity)).ok_or(Error::Changed)?;
            if row.before.journal!=self.path || row.before.rid!=before.role().rid || row.before.server!=before.role().server_id
                || row.before.day!=admission.day().map_err(native_error)? {return Err(Error::Changed);}
            if row.before.request["recruit_type"]==4 {
                for packet in before.resources().ordinary_bag().frames() {readings.push(Fact::capture(packet)?);}
            }
            let before_tower=if row.before.request["recruit_type"]==4 && !daily_gold_matches(&row.before.original_before,&readings[4].data,&readings[2].data) {
                let packets=super::super::tower::purchase_baseline(db,&self.identity,row.before.day,row.before.timestamp)?;
                Some(packets.iter().map(Fact::capture).collect::<Result<Vec<_>,_>>()?)
            } else {None};
            let proof=Observation {attempt:row.before.attempt.clone(),before_hash:row.before.hash()?,
                wire_hash:digest(encode(row.wire.as_ref().ok_or(Error::Proof)?)?.as_bytes()),
                reason:observed_at(&row.before,&readings,before_tower.as_deref())?.into(),readings,before_tower};
            validate(&row,&proof)?;
            if !table_present(db,TABLE)? {db.execute_batch(SQL).map_err(|_|Error::Storage)?;}
            db.execute("INSERT INTO recruit_daily_observations_v1 (attempt,proof) VALUES (?,?)",
                params![proof.attempt,encode(&proof)?]).map_err(|_|Error::Storage)?;
            Ok(())
        })
    }
}
