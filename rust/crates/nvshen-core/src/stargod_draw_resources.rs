//! Replay every actual resource change; random wish prizes are bounded by the original pool.
use super::*;
use crate::pyramid::Bag;
type Resources=crate::crossladder::resources::Resources;
fn balances(resources:&Resources)->Result<BTreeMap<u32,u64>>{resources.balances()}
fn project(codec:&Codec,command:u16,row:&Value)->Result<Value>{let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="item_list").ok_or_else(bad)?.fields;let mut out=serde_json::Map::new();for f in fields{out.insert(f.name.clone(),row.get(&f.name).ok_or_else(bad)?.clone());}Ok(Value::Object(out))}
pub(crate) fn prove(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,history:&[Packet],reads:&[Read])->Result<Value>{prove_inner(codec,before,after,Some(plan),history,reads)}
pub(crate) fn prove_rejected(codec:&Codec,before:&Snapshot,after:&Snapshot,history:&[Packet],reads:&[Read])->Result<Value>{prove_inner(codec,before,after,None,history,reads)}
fn prove_inner(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:Option<&Plan>,history:&[Packet],reads:&[Read])->Result<Value>{
    let mut current=before.resources.clone();let mut debits=BTreeMap::<u32,u64>::new();let mut credits=BTreeMap::<u32,u64>::new();let mut consumed=BTreeSet::new();let mut cursor=before.cursor;
    let allowed=plan.map(Plan::debits).unwrap_or_default();let mut new_push=false;
    for p in history{if p.sequence!=cursor+1{return Err(bad());}cursor=p.sequence;let v=native(codec,p)?;let old=balances(&current)?;
        match p.command{
            10310|10102|10350|10351=>return Err(bad()),
            10301=>if v!=&after.role{return Err(bad());},
            10302=>{if !crate::login::gateway::valid_assets(v){return Err(bad());}current.wallet=v.clone();if p.sequence>before.cursor&&reads.iter().all(|r|r.command!=10300||!(r.floor<p.sequence&&p.sequence<=r.through)){new_push=true;}},
            10305=>{let labels=crate::pyramid::Rules::asset_labels()?;let mut ids=BTreeSet::new();for row in list(v,"assets")?{let label=n(row,"label")?;if !ids.insert(label){return Err(bad());}current.wallet[labels.get(&label).ok_or_else(bad)?]=json!(n(row,"val")?);}},
            10500..=10503=>{let command=p.command;let windows=reads.iter().filter(|r|r.command==command&&r.floor<p.sequence&&p.sequence<=r.through).collect::<Vec<_>>();if windows.len()!=1{return Err(bad());}let read=windows[0];let mut packets=vec![p.clone()];for extra in history.iter().filter(|x|p.sequence<x.sequence&&x.sequence<=read.through&&matches!((command,x.command),(10500,10504)|(10501,10505))){if !consumed.insert(extra.sequence){return Err(bad());}packets.push(extra.clone());}let bag=Bag::observe(codec,command,&packets)?;let old=current.bags.get(&command).ok_or_else(bad)?;if bag.volume!=old.volume||bag.open_times!=old.open_times{return Err(bad());}for(id,row)in &old.items{if let Some(next)=bag.items.get(id){let mut expected=row.clone();expected["quantity"]=next["quantity"].clone();if &expected!=next{return Err(bad());}}else if !allowed.contains_key(&n(row,"base_id")?){return Err(bad());}}current.bags.insert(command,bag);},
            10504|10505=>if !consumed.contains(&p.sequence){return Err(bad());},
            10510|10512=>{let mut seen=BTreeSet::new();for row in list(v,"item_list")?{let command=storage(n(row,"storage")?)?;let id=n(row,"id")?;if id==0||!seen.insert((command,id)){return Err(bad());}let row=project(codec,command,row)?;let bag=current.bags.get_mut(&command).ok_or_else(bad)?;if let Some(old)=bag.items.get(&id){let mut expected=old.clone();expected["quantity"]=row["quantity"].clone();if expected!=row{return Err(bad());}}bag.items.insert(id,row);}},
            10511=>{let mut seen=BTreeSet::new();for row in list(v,"item_list")?{let command=storage(n(row,"storage")?)?;let id=n(row,"id")?;if !seen.insert((command,id)){return Err(bad());}let removed=current.bags.get_mut(&command).ok_or_else(bad)?.items.remove(&id).ok_or_else(bad)?;if !allowed.contains_key(&n(&removed,"base_id")?){return Err(bad());}}},
            _=>{},
        }
        let next=balances(&current)?;for bid in old.keys().chain(next.keys()).copied().collect::<BTreeSet<_>>(){let(a,b)=(old.get(&bid).copied().unwrap_or(0),next.get(&bid).copied().unwrap_or(0));let target=if b<a{&mut debits}else{&mut credits};let delta=a.abs_diff(b);if delta>0{let total=target.entry(bid).or_default();*total=total.checked_add(delta).ok_or_else(bad)?;}}
        if debits.iter().any(|(bid,n)|*n>allowed.get(bid).copied().unwrap_or(0)){return Err("原生历史出现额外消耗，未用奖励净额抵扣或结清".into());}
    }
    if cursor!=after.cursor||current!=after.resources||debits!=allowed{return Err(bad());}
    match plan{None=>if !credits.is_empty(){return Err(bad());},Some(Plan::Claim{count})=>if credits!=BTreeMap::from([(206100100,u64::from(*count))]){return Err(bad());},Some(Plan::Upgrade{..})=>if !credits.is_empty(){return Err(bad());},Some(Plan::Draw{count,..})=>{let rules=rules()?;if !new_push||!award_partition(&credits,*count)?||n(&before.state,"left_must_times")?<=*count&&credits.get(&rules.wish.must[0]).copied().unwrap_or(0)<u64::from(rules.wish.must[1]){return Err("模因祈願奖励无法由原生卡池及完整新资源历史独立确认".into());}}}
    Ok(json!({"before":before.resources,"after":after.resources,"grossDebits":debits,"grossCredits":credits,"nativeRewardPoolConfirmed":true,"newAssetPush":new_push,"grantsReplay":false}))
}
fn storage(storage:u32)->Result<u16>{match storage{1=>Ok(10500),3=>Ok(10501),4=>Ok(10502),5=>Ok(10503),_=>Err(bad())}}
/// All original wish awards contain exactly one resource. Count each resource's
/// possible draw count, then join the tiny 0..10 sets. No invented reward totals.
fn award_partition(credits:&BTreeMap<u32,u64>,draws:u32)->Result<bool>{let rules=rules()?;let mut joined=BTreeSet::from([0u32]);for(bid,total)in credits{let amounts=rules.wish.awards.iter().filter(|row|row[0]==*bid).map(|row|u64::from(row[1])).collect::<BTreeSet<_>>();if amounts.is_empty(){return Ok(false);}let mut possible=BTreeSet::from([(0u32,0u64)]);for count in 1..=draws{let prior=possible.iter().filter(|(n,_)|*n==count-1).copied().collect::<Vec<_>>();for(_,sum)in prior{for amount in &amounts{if let Some(next)=sum.checked_add(*amount).filter(|n|*n<=*total){possible.insert((count,next));}}}}let counts=possible.into_iter().filter(|(_,sum)|*sum==*total).map(|(n,_)|n).collect::<Vec<_>>();joined=joined.into_iter().flat_map(|old|counts.iter().filter_map(move|n|old.checked_add(*n).filter(|v|*v<=draws))).collect();if joined.is_empty(){return Ok(false);}}Ok(joined.contains(&draws))}
