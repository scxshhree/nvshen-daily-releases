//! Sequential native resource replay, shared by execution and durable replay.
use super::*;
struct Ledger<'a> {rules:&'a Rules,plan:&'a Plan,awards:&'a BTreeMap<u32,u64>,up:BTreeMap<u32,u64>,down:BTreeMap<u32,u64>}
impl Ledger<'_> {
    fn change(&mut self,bid:u32,old:u64,new:u64)->Result<()> {
        if new>=old {let count=self.up.entry(bid).or_default();*count=count.checked_add(new-old).ok_or_else(bad)?;
            if *count>self.awards.get(&bid).copied().unwrap_or(0) {return Err(bad());}}
        else {let count=self.down.entry(bid).or_default();*count=count.checked_add(old-new).ok_or_else(bad)?;
            if bid!=self.rules.ticket||self.plan.free||*count>1 {return Err(bad());}}
        Ok(())
    }
}
fn amount(row:Option<&Value>)->Result<u64> {row.map(|r|n(r,"quantity").map(u64::from)).unwrap_or(Ok(0))}
// Every retained row uses its actual complete page schema. Push rows have
// storage plus two equipment arrays which ordinary page schemas do not carry;
// only explicit empty arrays are an equivalent ordinary-page representation.
fn normalized_item(command:u16,row:&Value)->Result<Value> {
    if !matches!(command,10500..=10503) {return Err(bad());}
    let codec=Codec::bundled().map_err(|_|bad())?;
    let fields=&codec.schema.recv.get(&command.to_string()).ok_or_else(bad)?.iter()
        .find(|field|field.name=="item_list").ok_or_else(bad)?.fields;
    let mut value=row.as_object().ok_or_else(bad)?.clone();
    if command!=10501 {
        for key in ["gemstones","holy_eqm_attr"] {
            if let Some(extra)=value.remove(key) {
                if extra.as_array().is_none_or(|rows|!rows.is_empty()) {return Err(bad());}
            }
        }
    }
    if value.len()!=fields.len()||fields.iter().any(|field|!value.contains_key(&field.name)) {return Err(bad());}
    Ok(Value::Object(value))
}
fn item_update(ledger:&mut Ledger<'_>,items:&mut BTreeMap<(u16,u32),Value>,command:u16,id:u32,row:Option<Value>)->Result<()> {
    let row=row.map(|value|normalized_item(command,&value)).transpose()?;
    let key=(command,id);let previous=items.get(&key);
    if let (Some(old),Some(new))=(previous,row.as_ref()) {
        let mut a=old.clone();let mut b=new.clone();a["quantity"]=Value::Null;b["quantity"]=Value::Null;
        if a!=b {return Err(bad());}
    }
    let bid=row.as_ref().or(previous).map(|r|n(r,"base_id")).transpose()?.ok_or_else(bad)?;
    if ledger.rules.assets.values().any(|asset|*asset==bid) {return Err(bad());}
    ledger.change(bid,amount(previous)?,amount(row.as_ref())?)?;
    if let Some(row)=row {items.insert(key,row);}else{items.remove(&key);}Ok(())
}
fn assets_update(ledger:&mut Ledger<'_>,current:&mut Value,next:Value)->Result<()> {
    if !crate::login::gateway::valid_assets(&next) {return Err(bad());}
    for key in current.as_object().ok_or_else(bad)?.keys() {
        if key=="lev"||key=="exp" {continue;}
        if let Some(bid)=ledger.rules.assets.get(key) {ledger.change(*bid,u64::from(n(current,key)?),u64::from(n(&next,key)?))?;}
        else if current.get(key)!=next.get(key) {return Err(bad());}
    }
    ledger.change(5,ledger.rules.experience(current)?,ledger.rules.experience(&next)?)?;
    *current=next;Ok(())
}
fn role_update(before:&Snapshot,after:&Snapshot,rules:&Rules,awards:&BTreeMap<u32,u64>,last:&mut Value,next:&Value)->Result<()> {
    let mut expected=before.role.clone();let level=n(next,"lev")?;
    if level<n(last,"lev")?||level<n(&before.role,"lev")?||level>n(&after.role,"lev")? {return Err(bad());}
    if level!=n(&before.role,"lev")? {
        if awards.get(&5).copied().unwrap_or(0)==0 {return Err(bad());}
        let row=rules.levels.get(&level).ok_or_else(bad)?;
        if n(next,"exp_max")?!=row.maximum||next["exp_total_nextlev"].as_u64()!=Some(row.total) {return Err(bad());}
        for key in ["lev","exp_max","exp_total_nextlev"] {expected[key]=next[key].clone();}
    }
    if &expected!=next {return Err(bad());}*last=next.clone();Ok(())
}
pub(super) fn replay(codec:&Codec,before:&Snapshot,after:&Snapshot,plan:&Plan,history:&[Packet],awards:&BTreeMap<u32,u64>)->Result<()> {
    let rules=Rules::bundled()?;let mut ledger=Ledger {rules:&rules,plan,awards,up:BTreeMap::new(),down:BTreeMap::new()};
    if before.bags.keys().ne(after.bags.keys())||before.bags.iter().any(|(cmd,bag)|after.bags.get(cmd).is_none_or(|next|(bag.volume,bag.open_times)!=(next.volume,next.open_times))) {return Err(bad());}
    let mut assets=before.assets.clone();let mut role=before.role.clone();
    let mut items=before.bags.iter().flat_map(|(cmd,bag)|bag.items.iter().map(move|(id,row)|((*cmd,*id),row.clone()))).collect::<BTreeMap<_,_>>();
    let mut cursor=before.cursor;
    for packet in history {
        if packet.sequence<=cursor {return Err(bad());}cursor=packet.sequence;
        let data=complete_native_packet(codec,packet).map_err(|_|bad())?;
        match packet.command {
            10302=>assets_update(&mut ledger,&mut assets,data.clone())?,
            10305=>{let mut next=assets.clone();let mut labels=BTreeSet::new();
                for row in array(data,"assets")? {let bid=n(row,"label")?;let value=n(row,"val")?;
                    let name=rules.assets.iter().find(|(_,id)|**id==bid).map(|(name,_)|name).ok_or_else(bad)?;
                    if !labels.insert(bid)||next.get(name).is_none() {return Err(bad());}next[name]=json!(value);}
                assets_update(&mut ledger,&mut assets,next)?;},
            10301=>role_update(before,after,&rules,awards,&mut role,data)?,
            10500..=10505=>{let command=match packet.command {10504=>10500,10505=>10501,cmd=>cmd};
                for row in array(data,"item_list")? {item_update(&mut ledger,&mut items,command,n(row,"id")?,Some(row.clone()))?;}},
            10510..=10512=>{let mut keys=BTreeSet::new();
                for row in array(data,"item_list")? {let command=match n(row,"storage")? {1=>10500,3=>10501,4=>10502,5=>10503,_=>return Err(bad())};
                    let id=n(row,"id")?;if id==0||!keys.insert((command,id)){return Err(bad());}
                    let value=if packet.command==10511 {if !items.contains_key(&(command,id)){return Err(bad());}None}
                        else{let mut value=row.clone();value.as_object_mut().ok_or_else(bad)?.remove("storage");Some(value)};
                    item_update(&mut ledger,&mut items,command,id,value)?;}},
            _=>{},
        }
    }
    // Full final bags account for missing push producers without overwriting
    // observed history. Every earlier addition/debit already spent its budget.
    let expected=after.bags.iter().flat_map(|(cmd,bag)|bag.items.iter().map(move|(id,row)|((*cmd,*id),row.clone()))).collect::<BTreeMap<_,_>>();
    let keys=items.keys().chain(expected.keys()).copied().collect::<BTreeSet<_>>();
    for (command,id) in keys {item_update(&mut ledger,&mut items,command,id,expected.get(&(command,id)).cloned())?;}
    assets_update(&mut ledger,&mut assets,after.assets.clone())?;
    role_update(before,after,&rules,awards,&mut role,&after.role)?;
    if assets!=after.assets||items!=expected||role!=after.role||after.role["lev"]!=after.assets["lev"] {return Err(bad());}
    let old=before.balances(&rules)?;let new=after.balances(&rules)?;
    for bid in old.keys().chain(new.keys()).chain(awards.keys()).copied().collect::<BTreeSet<_>>() {
        if bid==5 {continue;}
        let spent=u64::from(bid==rules.ticket&&!plan.free);let award=awards.get(&bid).copied().unwrap_or(0);
        if old.get(&bid).copied().unwrap_or(0).checked_add(award).and_then(|v|v.checked_sub(spent))!=Some(new.get(&bid).copied().unwrap_or(0)) {return Err(bad());}
    }
    if rules.experience(&before.assets)?.checked_add(awards.get(&5).copied().unwrap_or(0))!=Some(rules.experience(&after.assets)?) {return Err(bad());}
    Ok(())
}
