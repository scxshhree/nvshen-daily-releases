use super::*;
use crate::{codec::Codec,transport::Packet};
#[derive(Default)]
struct Gross{debit:BTreeMap<u32,u64>,credit:BTreeMap<u32,u64>}
impl Gross{
    fn change(&mut self,bid:u32,old:u64,next:u64,costs:&BTreeMap<u32,u64>,awards:&BTreeMap<u32,u64>)->Result<()>{
        if next<old{let held=self.debit.entry(bid).or_default();*held=held.checked_add(old-next).ok_or_else(bad)?;if *held>costs.get(&bid).copied().unwrap_or(0){return Err("隕落迷宮实际资源扣减超出原允许毛额".into());}}
        if next>old{let held=self.credit.entry(bid).or_default();*held=held.checked_add(next-old).ok_or_else(bad)?;if *held>awards.get(&bid).copied().unwrap_or(0){return Err("隕落迷宮实际资源增加超出本次原生奖励".into());}}Ok(())
    }
}
fn updated(codec:&Codec,command:u16,value:&Value)->Result<Value>{let fields=&codec.schema.recv.get(&command.to_string()).ok_or_else(bad)?.iter().find(|field|field.name=="item_list").ok_or_else(bad)?.fields;let mut out=serde_json::Map::new();for field in fields{out.insert(field.name.clone(),value.get(&field.name).ok_or_else(bad)?.clone());}for(key,value)in value.as_object().ok_or_else(bad)?{if key=="storage"||out.contains_key(key){continue;}if !["gemstones","holy_eqm_attr"].contains(&key.as_str())||value.as_array().is_none_or(|rows|!rows.is_empty()){return Err(bad());}}Ok(Value::Object(out))}
fn storage(row:&Value)->Result<u16>{match uint(row,"storage")?{1=>Ok(10500),3=>Ok(10501),4=>Ok(10502),5=>Ok(10503),_=>Err(bad())}}
// Some free chests have no fixed items. Only accept actual item pushes with
// a matching independently observed stack, never mint a currency award.
pub(super) fn chest_items(codec:&Codec,before:&Snapshot,after:&Snapshot,history:&[Packet])->Result<BTreeMap<u32,u64>>{
    let mut seen=BTreeSet::new();
    let mut awards=BTreeMap::<u32,u64>::new();
    for packet in history.iter().filter(|p|matches!(p.command,10510|10512)){
        for item in rows(native(codec,packet)?,"item_list")?{
            let bag=storage(item)?;
            let id=uint(item,"id")?;
            let bid=uint(item,"base_id")?;
            if id==0 || bid<100 || !seen.insert((bag,id)) {return Err(bad());}
            let old=before.bags.get(&bag).ok_or_else(bad)?.items.get(&id);
            let next=after.bags.get(&bag).and_then(|b|b.items.get(&id)).ok_or_else(bad)?;
            if next["base_id"]!=bid || next["quantity"]!=item["quantity"]
                || old.is_some_and(|row|row["base_id"]!=bid) {return Err(bad());}
            let prior=old.map(|row|uint(row,"quantity")).transpose()?.unwrap_or(0);
            let gain=uint(next,"quantity")?.checked_sub(prior).ok_or_else(bad)?;
            if gain>0 {
                let total=awards.entry(bid).or_default();
                *total=total.checked_add(u64::from(gain)).ok_or_else(bad)?;
            }
        }
    }
    Ok(awards)
}
pub(crate) fn resources(codec:&Codec,before:&Snapshot,after:&Snapshot,history:&[Packet],costs:&BTreeMap<u32,u64>,awards:&BTreeMap<u32,u64>)->Result<Value>{
    let labels:BTreeMap<u32,String>=serde_json::from_str(include_str!("../../../data/asset-labels.json")).map_err(|_|bad())?;let mut wallet=before.assets.clone();let mut bags=before.bags.clone();let mut gross=Gross::default();
    for packet in history{let value=native(codec,packet)?;match packet.command{
        10301=>{if value!=&after.role{return Err(bad());}},
        10302|10305=>{let changes=if packet.command==10302{value.as_object().ok_or_else(bad)?.iter().map(|(key,value)|Ok((key.clone(),value.clone()))).collect::<Result<Vec<_>>>()?}else{let mut seen=BTreeSet::new();rows(value,"assets")?.iter().map(|row|{let bid=uint(row,"label")?;if !seen.insert(bid){return Err(bad());}Ok((labels.get(&bid).ok_or_else(bad)?.clone(),row["val"].clone()))}).collect::<Result<Vec<_>>>()?};
            for(key,next)in changes{let old=wallet.get(&key).and_then(Value::as_u64).ok_or_else(bad)?;let next=next.as_u64().ok_or_else(bad)?;if next!=old{let bid=*labels.iter().find(|(_,label)|**label==key).ok_or_else(bad)?.0;gross.change(bid,old,next,costs,awards)?;}wallet[&key]=json!(next);}},
        10510|10512=>{let mut ids=BTreeSet::new();for row in rows(value,"item_list")?{let command=storage(row)?;let id=uint(row,"id")?;if id==0||!ids.insert((command,id)){return Err(bad());}let next=updated(codec,command,row)?;let bag=bags.get_mut(&command).ok_or_else(bad)?;
            if let Some(old)=bag.items.get(&id){let quantity=uint(&next,"quantity")?;let prior=uint(old,"quantity")?;let mut expected=old.clone();expected["quantity"]=json!(quantity);if next!=expected{return Err(bad());}gross.change(uint(old,"base_id")?,u64::from(prior),u64::from(quantity),costs,awards)?;}
            else{if packet.command!=10510||uint(&next,"quantity")?==0{return Err(bad());}gross.change(uint(&next,"base_id")?,0,u64::from(uint(&next,"quantity")?),costs,awards)?;}bag.items.insert(id,next);}},
        10511=>{let mut ids=BTreeSet::new();for row in rows(value,"item_list")?{let command=storage(row)?;let id=uint(row,"id")?;if !ids.insert((command,id)){return Err(bad());}let removed=bags.get_mut(&command).and_then(|bag|bag.items.remove(&id)).ok_or_else(bad)?;gross.change(uint(&removed,"base_id")?,u64::from(uint(&removed,"quantity")?),0,costs,awards)?;}},
        10350|10351|10102|10310|10515=>return Err(bad()),_=>{},
    }}
    if wallet!=after.assets{return Err(bad());}
    for(command,bag)in &bags{let next=after.bags.get(command).ok_or_else(bad)?;if bag.volume!=next.volume||bag.open_times!=next.open_times{return Err(bad());}for(id,old)in &bag.items{if let Some(row)=next.items.get(id){let mut expected=old.clone();expected["quantity"]=row["quantity"].clone();if expected!=*row{return Err(bad());}gross.change(uint(old,"base_id")?,u64::from(uint(old,"quantity")?),u64::from(uint(row,"quantity")?),costs,awards)?;}
        else{gross.change(uint(old,"base_id")?,u64::from(uint(old,"quantity")?),0,costs,awards)?;}}for(id,row)in &next.items{if !bag.items.contains_key(id){gross.change(uint(row,"base_id")?,0,u64::from(uint(row,"quantity")?),costs,awards)?;}}}
    // The label dictionary also names assets absent from the pinned 10302
    // schema. Such an asset has no observed zero. Check every actual baseline
    // field, while selected costs/awards still require their own observations.
    let mut bids=costs.keys().chain(awards.keys()).copied().collect::<BTreeSet<_>>();
    bids.extend(labels.iter().filter(|(_,field)|before.assets.get(field.as_str()).is_some()||after.assets.get(field.as_str()).is_some()).map(|(bid,_)|*bid));
    for bag in before.bags.values().chain(after.bags.values()){for row in bag.items.values(){bids.insert(uint(row,"base_id")?);}}
    for bid in bids{let old=before.money(bid)?;let next=after.money(bid)?;let cost=costs.get(&bid).copied().unwrap_or(0);let gain=awards.get(&bid).copied().unwrap_or(0);if old.checked_sub(cost).and_then(|value|value.checked_add(gain))!=Some(next){return Err(bad());}
        let observed_debit=gross.debit.get(&bid).copied().unwrap_or(0);let observed_credit=gross.credit.get(&bid).copied().unwrap_or(0);if i128::from(observed_credit)-i128::from(observed_debit)!=i128::from(gain)-i128::from(cost){return Err(bad());}}
    // Debit is the original selected gross amount, never the net balance delta.
    Ok(json!({"costs":costs,"awards":awards,"observedDebits":gross.debit,"observedCredits":gross.credit,"diamondSpent":costs.get(&3).copied().unwrap_or(0),"diamondIncome":awards.get(&3).copied().unwrap_or(0),"grantsReplay":false}))
}
