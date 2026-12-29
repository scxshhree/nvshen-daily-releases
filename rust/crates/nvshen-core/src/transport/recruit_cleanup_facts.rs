//! Pure replay of positive native cleanup facts. No constructor grants wire authority.
use crate::{
    assets::Snapshot,
    codec::{decode_fields, encode_fields, Codec},
    dispatch_execute::bag::{ordinary_frame, update_instance, Page},
    economic_resources::complete_native_packet,
    recruit_domain::protection::{OwnedPartner, ProtectionSnapshot, RosterSources},
    transport::Packet,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, Fault>;
type Amounts = BTreeMap<u32, u64>;
const MAX_FRAMES: usize = 4096;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const LABELS: &str = include_str!("../../../../data/asset-labels.json");

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fault {
    Packet, Schema, Need, Protection, Selection, Preview, Ack, History,
    Roster, Wallet, Inventory, Foreign(u16), Bound,
}
impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{self:?}") }
}
impl std::error::Error for Fault {}

fn number(value: &Value, key: &str) -> Result<u32> {
    value.get(key).and_then(Value::as_u64).and_then(|n| n.try_into().ok()).ok_or(Fault::Packet)
}
fn array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice)
        .filter(|rows| rows.len() <= u16::MAX as usize).ok_or(Fault::Packet)
}
fn add(amounts: &mut Amounts, id: u32, amount: u64) -> Result<()> {
    if id == 0 || amount == 0 { return Err(Fault::Packet); }
    amounts.insert(id, amounts.get(&id).copied().unwrap_or(0)
        .checked_add(amount).ok_or(Fault::Bound)?);
    Ok(())
}
fn native<'a>(codec: &Codec, packet: &'a Packet, command: u16) -> Result<&'a Value> {
    if packet.command != command { return Err(Fault::Packet); }
    let pinned = Codec::bundled().map_err(|_| Fault::Schema)?;
    let key = command.to_string();
    if codec.schema.recv.get(&key) != pinned.schema.recv.get(&key)
    { return Err(Fault::Schema); }
    complete_native_packet(codec, packet).map_err(|_| Fault::Packet)
}
pub(super) fn request(codec: &Codec, command: u16, body: &[u8]) -> Result<Vec<u32>> {
    if !matches!(command, 11075 | 11076) { return Err(Fault::Selection); }
    let pinned = Codec::bundled().map_err(|_| Fault::Schema)?;
    let key = command.to_string();
    let fields = codec.schema.send.get(&key).ok_or(Fault::Schema)?;
    if Some(fields) != pinned.schema.send.get(&key)
    { return Err(Fault::Schema); }
    let mut used = 0;
    let value = decode_fields(fields, body, &mut used, 0).map_err(|_| Fault::Selection)?;
    if used != body.len() || encode_fields(fields, &value, 0).map_err(|_| Fault::Selection)? != body {
        return Err(Fault::Selection);
    }
    let ids = array(&value, "list")?.iter().map(|row| number(row, "partner_id")).collect::<Result<Vec<_>>>()?;
    if ids.is_empty() || ids.len() > 15 || ids.iter().any(|id| *id == 0)
        || ids.windows(2).any(|pair| pair[0] >= pair[1])
    { return Err(Fault::Selection); }
    Ok(ids)
}

fn row_parts(snapshot: &ProtectionSnapshot, id: u32) -> Result<(&Value, &Value, u8, u8, u32)> {
    let row = snapshot.owned.get(&id).ok_or(Fault::Roster)?;
    let RosterSources::Native(native) = &snapshot.roster_sources else { return Err(Fault::Roster); };
    let (base, detail) = native.rows_for(id).map_err(|_| Fault::Roster)?;
    Ok((base, detail, row.camp, row.star, row.template_bid))
}
pub(super) fn row_value(snapshot: &ProtectionSnapshot, id: u32) -> Result<Value> {
    let (base, detail, camp, star, template) = row_parts(snapshot, id)?;
    Ok(json!({"base":base,"detail":detail,"camp":camp,"star":star,"template":template}))
}
pub(super) fn same_row(first: &ProtectionSnapshot, second: &ProtectionSnapshot, id: u32) -> Result<bool> {
    // Compare the same complete original rows and scalars without cloning them into JSON.
    Ok(row_parts(first, id)? == row_parts(second, id)?)
}
pub(super) fn row_hash(snapshot: &ProtectionSnapshot, id: u32) -> Result<String> {
    Ok(format!("{:X}", Sha256::digest(serde_json::to_vec(&row_value(snapshot, id)?)
        .map_err(|_| Fault::Roster)?)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Selection {
    pub(super) ids: Vec<u32>,
    pub(super) raw_hashes: BTreeMap<u32, String>,
    pub(super) retained: BTreeMap<u8, usize>,
    pub(super) capacity: u32,
    pub(super) buy_count: u8,
    pub(super) deficit: u32,
}
impl Selection {
    pub(super) fn select(first: &ProtectionSnapshot, second: &ProtectionSnapshot, deficit: u32) -> Result<Self> {
        let observed = u32::try_from(second.owned.len()).map_err(|_| Fault::Bound)?;
        // Positive distinct ownership fills capacity; a lower bounded count never authorizes deletion.
        if deficit == 0 || deficit > u32::from(u16::MAX) || observed != second.capacity || observed == 0
            || first.capacity != second.capacity || first.buy_count != second.buy_count
            || first.contract_revision != second.contract_revision
            || first.owned.keys().ne(second.owned.keys()) || first.reasons != second.reasons
        { return Err(Fault::Need); }
        let mut camps: BTreeMap<u8, Vec<&OwnedPartner>> = BTreeMap::new();
        for (&id, row) in &second.owned {
            if !same_row(first, second, id)? { return Err(Fault::Protection); }
            let reasons = second.reasons.get(&id).ok_or(Fault::Protection)?;
            if reasons.is_empty() && row.star <= 3 { camps.entry(row.camp).or_default().push(row); }
        }
        let mut removable = Vec::new();
        for rows in camps.values_mut() {
            rows.sort_by_key(|row| (row.star, row.instance_id));
            removable.extend(rows.iter().take(rows.len().saturating_sub(10)).copied());
        }
        removable.sort_by_key(|row| (row.star, row.instance_id));
        let count = usize::try_from(deficit.min(15)).map_err(|_| Fault::Bound)?;
        // Only when a single draw is blocked and no camp has surplus:
        // keep one copy of every template, and use an untrained duplicate.
        let duplicate_only=deficit==1 && removable.is_empty();
        if duplicate_only {
            let mut duplicates=Vec::new();
            for rows in camps.values() {
                for &row in rows {
                    let (base,_,_,_,_)=row_parts(second,row.instance_id)?;
                    if base["lev"]!=1 || base["break_lev"]!=0 || row.star>3
                        || !rows.iter().any(|p|p.template_bid==row.template_bid && p.instance_id!=row.instance_id)
                    {continue;}
                    let power=number(base,"power")?;
                    if power>0 {duplicates.push((power,row.star,row.instance_id,row));}
                }
            }
            duplicates.sort_by_key(|&(power,star,id,_)|(power,star,id));
            removable.extend(duplicates.into_iter().map(|(_,_,_,row)|row));
        }
        if removable.len() < count { return Err(Fault::Selection); }
        let mut ids = removable.into_iter().take(count).map(|row| row.instance_id).collect::<Vec<_>>();
        ids.sort_unstable();
        let selected = ids.iter().copied().collect::<BTreeSet<_>>();
        let mut retained = BTreeMap::new();
        for (camp,rows) in camps {
            let minimum=if duplicate_only {rows.len().saturating_sub(1)} else {rows.len().min(10)};
            let left=rows.iter().filter(|row| !selected.contains(&row.instance_id)).count();
            if left<minimum {return Err(Fault::Selection);}
            retained.insert(camp,left);
        }
        let raw_hashes = ids.iter().map(|id| Ok((*id, row_hash(second, *id)?))).collect::<Result<_>>()?;
        Ok(Self { ids, raw_hashes, retained, capacity:second.capacity, buy_count:second.buy_count, deficit })
    }
    pub(super) fn values(&self) -> Value {
        json!({"list":self.ids.iter().map(|id| json!({"partner_id":id})).collect::<Vec<_>>()})
    }
    pub(super) fn evidence(&self) -> Value {
        json!({"selected":self.ids.iter().map(|id|json!({"id":id,"rawSha256":self.raw_hashes[id]})).collect::<Vec<_>>(),
            "retainedEligiblePerCamp":self.retained,"capacity":self.capacity,"buyCount":self.buy_count,
            "requiredDeficit":self.deficit,"nativeRosterTotalKnown":false})
    }
    pub(super) fn recheck(&self, first: &ProtectionSnapshot, second: &ProtectionSnapshot) -> Result<()> {
        if Self::select(first, second, self.deficit)? != *self { return Err(Fault::Selection); }
        Ok(())
    }
}

pub(super) struct Preview { pub(super) packet:Packet, pub(super) rewards:Amounts }
impl Preview {
    pub(super) fn parse(codec:&Codec, packet:&Packet, body:&[u8], selection:&Selection) -> Result<Self> {
        if request(codec, 11075, body)? != selection.ids { return Err(Fault::Selection); }
        let value = native(codec, packet, 11075)?;
        if number(value, "code")? != 1 || !value.get("msg").is_some_and(Value::is_string) {
            return Err(Fault::Preview);
        }
        let mut rewards = Amounts::new();
        for row in array(value, "list")? {
            let id = number(row, "id")?;
            if rewards.contains_key(&id) { return Err(Fault::Preview); }
            add(&mut rewards, id, u64::from(number(row, "num")?))?;
        }
        if rewards.is_empty() { return Err(Fault::Preview); }
        Ok(Self { packet:packet.clone(), rewards })
    }
}
pub(super) fn ack(codec:&Codec, packet:&Packet, body:&[u8], selection:&Selection) -> Result<()> {
    if request(codec, 11076, body)? != selection.ids { return Err(Fault::Selection); }
    let value = native(codec, packet, 11076)?;
    if number(value, "code")? != 1 || !value.get("msg").is_some_and(Value::is_string) { return Err(Fault::Ack); }
    let mut ids = array(value, "list")?.iter().map(|row| number(row, "partner_id")).collect::<Result<Vec<_>>>()?;
    ids.sort_unstable();
    if ids != selection.ids { return Err(Fault::Ack); }
    Ok(())
}

pub(super) struct Resources<'a> {
    pub(super) bag: &'a Page,
    pub(super) wallet: &'a Value,
}
pub(super) struct Settlement<'a> {
    pub(super) codec: &'a Codec,
    pub(super) selection: &'a Selection,
    pub(super) preview: &'a Preview,
    pub(super) ack: &'a Packet,
    pub(super) request_body: &'a [u8],
    pub(super) before: &'a ProtectionSnapshot,
    pub(super) after: &'a ProtectionSnapshot,
    pub(super) before_resources: Resources<'a>,
    pub(super) after_resources: Resources<'a>,
    pub(super) send_floor: u64,
    pub(super) postread_floor: u64,
    pub(super) through: u64,
    pub(super) history: &'a [Packet],
    pub(super) postread_packets: &'a [Packet],
}
pub(super) struct Gross { rewards:Amounts, removed:Vec<u32> }
impl Gross {
    pub(super) fn evidence(&self)->Value {
        json!({"removedOwnedIds":self.removed,"grossRewards":self.rewards,"grossGoldDebit":0,
            "nativeRosterTotalKnown":false,"releasedSlots":self.removed.len(),"grantsReplay":false})
    }
}
pub(super) fn settle(input:Settlement<'_>)->Result<Gross> {
    ack(input.codec,input.ack,input.request_body,input.selection)?;
    if input.before.capacity != input.after.capacity || input.before.buy_count != input.after.buy_count
        || input.before.contract_revision != input.after.contract_revision
        || input.selection.capacity != input.before.capacity
        || input.selection.buy_count != input.before.buy_count
        || input.send_floor == 0 || input.send_floor >= input.postread_floor
        || input.postread_floor >= input.through || input.history.len() > MAX_FRAMES
    { return Err(Fault::History); }
    let selected = input.selection.ids.iter().copied().collect::<BTreeSet<_>>();
    for (&id, _) in &input.before.owned {
        if selected.contains(&id) {
            if input.after.owned.contains_key(&id) || row_hash(input.before,id)? != input.selection.raw_hashes[&id] {
                return Err(Fault::Roster);
            }
        } else if !input.after.owned.contains_key(&id) || !same_row(input.before,input.after,id)?
            || input.before.reasons.get(&id) != input.after.reasons.get(&id)
        { return Err(Fault::Roster); }
    }
    if input.after.owned.keys().any(|id| !input.before.owned.contains_key(id))
        || input.before.owned.len().checked_sub(selected.len()) != Some(input.after.owned.len())
    { return Err(Fault::Roster); }
    let mut cursor=input.send_floor;
    let mut bytes=0usize;
    let mut original_ack=0;
    for packet in input.history {
        if cursor.checked_add(1)!=Some(packet.sequence) {return Err(Fault::History);}
        cursor=packet.sequence;
        bytes=bytes.checked_add(packet.body.len()).and_then(|n|n.checked_add(6)).ok_or(Fault::Bound)?;
        if bytes>MAX_BYTES {return Err(Fault::Bound);}
        native(input.codec,packet,packet.command)?;
        if packet.command==11076 {
            original_ack+=1;
            if packet.sequence!=input.ack.sequence || packet.body!=input.ack.body || packet.data!=input.ack.data {
                return Err(Fault::Ack);
            }
        }
        if packet.sequence>input.postread_floor {
            if !input.postread_packets.iter().any(|original|
                crate::dispatch_execute::bag::original_packet(original,packet)) {return Err(Fault::History);}
        } else if packet.command==11006 {
            let ids=array(native(input.codec,packet,11006)?,"expend2")?.iter()
                .map(|v|number(v,"partner_id")).collect::<Result<Vec<_>>>()?;
            if ids.len()!=selected.len() || ids.into_iter().collect::<BTreeSet<_>>()!=selected {
                return Err(Fault::Roster);
            }
        } else if !matches!(packet.command,11076|10302|10305|10510|10511|10512|1199|10102|10409|24811|16606) {
            return Err(Fault::Foreign(packet.command));
        }
    }
    if cursor!=input.through || original_ack!=1 {return Err(Fault::History);}
    let post=input.history.iter().filter(|packet|packet.sequence>input.postread_floor).count();
    if post!=input.postread_packets.len() || input.postread_packets.iter().any(|packet|
        packet.sequence<=input.postread_floor || packet.sequence>input.through) {return Err(Fault::History);}
    gross_wallet(&input)?;
    gross_bag(&input)?;
    Ok(Gross {rewards:input.preview.rewards.clone(),removed:input.selection.ids.clone()})
}

fn gross_wallet(input:&Settlement<'_>)->Result<()> {
    let labels:BTreeMap<u32,String>=serde_json::from_str(LABELS).map_err(|_|Fault::Schema)?;
    let mut snapshot=Snapshot::full(input.send_floor,Some(input.before_resources.wallet.clone()));
    let mut gains=Amounts::new();
    for packet in input.history.iter().filter(|packet|packet.sequence<=input.postread_floor && matches!(packet.command,10302|10305)) {
        if packet.command==10302 {
            let value=native(input.codec,packet,10302)?;
            let old=snapshot.data.as_ref().ok_or(Fault::Wallet)?;
            if !crate::login::gateway::valid_assets(value) {return Err(Fault::Wallet);}
            for (key,new) in value.as_object().ok_or(Fault::Wallet)? {
                if old.get(key)==Some(new) {continue;}
                let id=*labels.iter().find(|(_,v)|v.as_str()==key).ok_or(Fault::Wallet)?.0;
                let amount=number(value,key)?.checked_sub(number(old,key)?).ok_or(Fault::Wallet)?;
                if amount>0 {add(&mut gains,id,u64::from(amount))?;}
            }
            snapshot=Snapshot::full(packet.sequence,Some(value.clone()));
            continue;
        }
        let value=native(input.codec,packet,10305)?;
        let mut seen=BTreeSet::new();
        for row in array(value,"assets")? {
            let label=number(row,"label")?;
            if !seen.insert(label) {return Err(Fault::Wallet);}
            let key=labels.get(&label).ok_or(Fault::Wallet)?;
            let old=number(snapshot.data.as_ref().ok_or(Fault::Wallet)?,key)?;
            let new=number(row,"val")?;
            if new<old {return Err(Fault::Wallet);}
            if new>old {add(&mut gains,label,u64::from(new-old))?;}
        }
        snapshot.apply(packet.sequence,Some(value));
    }
    let expected=input.preview.rewards.iter().filter(|(id,_)|labels.contains_key(id))
        .map(|(id,amount)|(*id,*amount)).collect::<Amounts>();
    if gains!=expected || snapshot.data.as_ref()!=Some(input.after_resources.wallet) {return Err(Fault::Wallet);}
    Ok(())
}
fn bag_header(codec:&Codec,page:&Page)->Result<(u32,u32)> {
    let first=page.frames().first().ok_or(Fault::Inventory)?;
    if first.command!=10500 {return Err(Fault::Inventory);}
    let value=ordinary_frame(codec,first).map_err(|_|Fault::Inventory)?;
    Ok((number(value,"volume")?,number(value,"open_times")?))
}
fn gross_bag(input:&Settlement<'_>)->Result<()> {
    let labels:BTreeMap<u32,String>=serde_json::from_str(LABELS).map_err(|_|Fault::Schema)?;
    let mut current=input.before_resources.bag.instances().clone();
    let mut gains=Amounts::new();
    let mut retired=BTreeSet::new();
    for packet in input.history.iter().filter(|packet|packet.sequence<=input.postread_floor
        && matches!(packet.command,10510|10511|10512)) {
        let value=ordinary_frame(input.codec,packet).map_err(|_|Fault::Inventory)?;
        let mut ids=BTreeSet::new();
        for value in array(value,"item_list")? {
            let id=number(value,"id")?;
            if !ids.insert(id) {return Err(Fault::Inventory);}
            match packet.command {
                10510=>{
                    let row=update_instance(value).map_err(|_|Fault::Inventory)?;
                    row.no_expiry().map_err(|_|Fault::Inventory)?;
                    if row.quantity()==0 || current.contains_key(&id) || retired.contains(&id) {return Err(Fault::Inventory);}
                    add(&mut gains,row.base_id(),u64::from(row.quantity()))?;
                    current.insert(id,row);
                },
                10511=>{
                    // Removal is native10511, not10512. Cleanup rewards cannot consume ordinary items.
                    let _=current.remove(&id).ok_or(Fault::Inventory)?;
                    retired.insert(id);
                    return Err(Fault::Inventory);
                },
                10512=>{
                    let row=update_instance(value).map_err(|_|Fault::Inventory)?;
                    let old=current.get(&id).ok_or(Fault::Inventory)?;
                    row.no_expiry().map_err(|_|Fault::Inventory)?;
                    old.no_expiry().map_err(|_|Fault::Inventory)?;
                    if !old.same_metadata(&row) || row.quantity()<old.quantity() {return Err(Fault::Inventory);}
                    if row.quantity()>old.quantity() {add(&mut gains,row.base_id(),u64::from(row.quantity()-old.quantity()))?;}
                    current.insert(id,row);
                },
                _=>return Err(Fault::Inventory),
            }
        }
    }
    let expected=input.preview.rewards.iter().filter(|(id,_)|!labels.contains_key(id))
        .map(|(id,amount)|(*id,*amount)).collect::<Amounts>();
    if gains!=expected || &current!=input.after_resources.bag.instances()
        || bag_header(input.codec,input.before_resources.bag)?!=bag_header(input.codec,input.after_resources.bag)? {
        return Err(Fault::Inventory);
    }
    Ok(())
}
