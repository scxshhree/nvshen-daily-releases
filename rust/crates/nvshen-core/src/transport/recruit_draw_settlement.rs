//! Pure gross equations over original native packets; no execution authority.
use crate::{
    assets::Snapshot,
    codec::{decode_fields, encode_fields, Codec},
    dispatch_execute::bag::{ordinary_frame, original_packet, update_instance, Page},
    economic_resources::complete_native_packet,
    recruit_domain::{protection::SolicitedDetail, Consumption, RecruitResult},
    transport::Packet,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, SettlementError>;
type Amounts = BTreeMap<u32, u64>;
const MAX_FRAMES: usize = 4096;
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = u16::MAX as usize;
const LABELS: &str = include_str!("../../../../data/asset-labels.json");
const CONTRACT: &str = include_str!("../../../../data/recruit-contract.json");
// Immediate partner display items: item_data6.lua effect_type27, gain_type5.
// Original SHA256 FBA6E5CB6AC03DC3BAD1B40DDABC6080B314A4DDC4BEBB7BA6EC57048F6DA361.
const PARTNER_DISPLAY: &[(u32, u32, u8, u32)] = &[
    (24310,10401,5,1),(26314,30405,5,1),(26313,30404,5,1),(26312,30403,5,1),
    (25314,20405,5,1),(24314,10405,5,1),(24312,10403,5,1),(27304,40404,5,1),
    (27306,40401,5,1),(26305,30402,5,1),(28414,50515,5,1),(28413,50514,5,1),
    (28412,50513,5,1),(28411,50512,5,1),(28410,50511,5,1),(28409,50510,5,1),
    (28408,50509,5,1),(28407,50508,5,1),(28406,50507,5,1),(28405,50506,5,1),
    (28404,50505,5,1),(28403,50504,5,1),(28402,50503,5,1),(28401,50502,5,1),
    (28400,50501,5,1),(28303,50404,4,1),(28302,50403,4,1),(28301,50402,4,1),
    (28300,50401,4,1),(28200,50301,3,1),(27414,40515,5,1),(27413,40514,5,1),
    (27412,40513,5,1),(27411,40512,5,1),(27410,40511,5,1),(27409,40510,5,1),
    (27408,40509,5,1),(27407,40508,5,1),(27406,40507,5,1),(27405,40506,5,1),
    (27404,40505,5,1),(27403,40504,5,1),(27402,40503,5,1),(27401,40502,5,1),
    (27400,40501,5,1),(27303,40404,4,1),(27302,40403,4,1),(27301,40402,4,1),
    (27300,40401,4,1),(27200,40301,3,1),(26415,30516,5,1),(26414,30515,5,1),
    (26413,30514,5,1),(26412,30513,5,1),(26411,30512,5,1),(26410,30511,5,1),
    (26409,30510,5,1),(26408,30509,5,1),(26407,30508,5,1),(26406,30507,5,1),
    (26405,30506,5,1),(26404,30505,5,1),(26403,30504,5,1),(26402,30503,5,1),
    (26401,30502,5,1),(26400,30501,5,1),(26304,30405,4,1),(26303,30404,4,1),
    (26302,30403,4,1),(26301,30402,4,1),(26300,30401,4,1),(26204,30305,3,1),
    (26203,30304,3,1),(26202,30303,3,1),(26201,30302,3,1),(26200,30301,3,1),
    (26101,30202,2,1),(26100,30201,2,1),(26000,30101,1,1),(25415,20516,5,1),
    (25414,20515,5,1),(25413,20514,5,1),(25412,20513,5,1),(25411,20512,5,1),
    (25410,20511,5,1),(25409,20510,5,1),(25408,20509,5,1),(25407,20508,5,1),
    (25406,20507,5,1),(25405,20506,5,1),(25404,20505,5,1),(25403,20504,5,1),
    (25402,20503,5,1),(25401,20502,5,1),(25400,20501,5,1),(25304,20405,4,1),
    (25303,20404,4,1),(25302,20403,4,1),(25301,20402,4,1),(25300,20401,4,1),
    (25204,20305,3,1),(25203,20304,3,1),(25202,20303,3,1),(25201,20302,3,1),
    (25200,20301,3,1),(25101,20202,2,1),(25100,20201,2,1),(25000,20101,1,1),
    (24416,10517,5,1),(24415,10516,5,1),(24414,10515,5,1),(24413,10514,5,1),
    (24411,10512,5,1),(24410,10511,5,1),(24409,10510,5,1),(24408,10509,5,1),
    (24407,10508,5,1),(24406,10507,5,1),(24405,10506,5,1),(24404,10505,5,1),
    (24403,10504,5,1),(24402,10503,5,1),(24401,10502,5,1),(24400,10501,5,1),
    (24304,10405,4,1),(24303,10404,4,1),(24302,10403,4,1),(24301,10402,4,1),
    (24300,10401,4,1),(24204,10305,3,1),(24203,10304,3,1),(24202,10303,3,1),
    (24201,10302,3,1),(24200,10301,3,1),(24101,10202,2,1),(24100,10201,2,1),
    (24000,10101,1,1),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SettlementError {
    Packet,
    Schema,
    History,
    Window,
    Request,
    Route,
    Ack,
    Foreign(u16),
    Wallet,
    Inventory,
    Pool,
    Partner,
    Detail,
    Bound,
}

impl std::fmt::Display for SettlementError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}
impl std::error::Error for SettlementError {}

pub(super) struct PoolRead<'a> {
    pub(super) full: &'a Packet,
    pub(super) updates: &'a [Packet],
}

pub(super) struct OwnedRead<'a> {
    pub(super) base: &'a [Packet],
    pub(super) detail: &'a [Packet],
    pub(super) requests: &'a [SolicitedDetail],
}

pub(super) struct BeforeResources<'a> {
    pub(super) role: Option<&'a Packet>,
    pub(super) bag: &'a Page,
    pub(super) wallet_base: &'a Packet,
    pub(super) wallet_updates: &'a [Packet],
    pub(super) wallet: &'a Value,
    pub(super) pools: PoolRead<'a>,
    pub(super) owned: OwnedRead<'a>,
}

pub(super) struct AfterResources<'a> {
    pub(super) role: Option<&'a Packet>,
    pub(super) bag: &'a Page,
    pub(super) wallet: &'a Packet,
    pub(super) pools: PoolRead<'a>,
    pub(super) owned: OwnedRead<'a>,
}

/// Pure borrowed facts. The sealed caller separately proves actual sends,
/// generation, original source custody, clocks, age and publication locks.
pub(super) struct DrawInput<'a> {
    pub(super) codec: &'a Codec,
    pub(super) request_body: &'a [u8],
    pub(super) consumption: &'a Consumption,
    pub(super) before: BeforeResources<'a>,
    pub(super) after: AfterResources<'a>,
    pub(super) send_floor: u64,
    pub(super) postread_floor: u64,
    pub(super) through: u64,
    pub(super) server_before: u32,
    pub(super) server_after: u32,
    pub(super) history: &'a [Packet],
}

/// Deliberately not Clone or Deserialize. Output JSON cannot recreate this.
pub(super) struct GrossFacts<'a> {
    input: DrawInput<'a>,
    ack: &'a Packet,
    rewards: Amounts,
    item_consumed: Option<(u32, u32)>,
    friendship_used: u32,
    diamonds_used: u32,
    gold_debit:u32,
    red_gold_debit:u32,
    free_quota_used: u32,
    new_owned_ids: BTreeSet<u32>,
}

impl GrossFacts<'_> {
    pub(super) fn ack(&self) -> &Packet { self.ack }
    pub(super) fn diamonds_used(&self) -> u32 { self.diamonds_used }
    pub(super) fn gross_gold_debit(&self)->u32 {self.gold_debit}
    pub(super) fn gross_red_gold_debit(&self)->u32 {self.red_gold_debit}
    pub(super) fn gross_red_gold_income(&self)->u32 {
        self.rewards.get(&4).copied().unwrap_or(0).try_into()
            .expect("validator checked native gross red gold bound")
    }
    pub(super) fn ledger_income(&self)->u32 {
        if matches!(self.input.consumption,Consumption::CombinedDiamonds {..}) {
            self.gross_gold_income().checked_add(self.gross_red_gold_income())
                .expect("validator checked native combined income bound")
        } else {self.gross_gold_income()}
    }
    pub(super) fn phase_amounts(&self)->Value {
        let mut value=json!({"grossGoldDebit":self.gold_debit,"grossGoldIncome":self.gross_gold_income()});
        if matches!(self.input.consumption,Consumption::CombinedDiamonds {..}) {
            value["grossRedGoldDebit"]=json!(self.red_gold_debit);
            value["grossRedGoldIncome"]=json!(self.gross_red_gold_income());
            value["grossDiamondDebit"]=json!(self.diamonds_used);
            value["grossDiamondIncome"]=json!(self.ledger_income());
        }
        value
    }
    pub(super) fn gross_gold_income(&self) -> u32 {
        self.rewards.get(&3).copied().unwrap_or(0).try_into()
            .expect("validator checked native gross gold bound")
    }
    pub(super) fn friendship_used(&self) -> u32 { self.friendship_used }
    pub(super) fn item_consumed(&self) -> Option<(u32, u32)> { self.item_consumed }
    pub(super) fn free_quota_used(&self) -> u32 { self.free_quota_used }
    pub(super) fn rewards(&self) -> &Amounts { &self.rewards }
    pub(super) fn new_owned_ids(&self) -> &BTreeSet<u32> { &self.new_owned_ids }
    pub(super) fn history(&self) -> &[Packet] { self.input.history }
    pub(super) fn evidence(&self) -> Value {
        let mut evidence=json!({"kind":"recruit-original-native-gross-equations",
            "sendFloor":self.input.send_floor,"postreadFloor":self.input.postread_floor,
            "through":self.input.through,"ackSequence":self.ack.sequence,
            "diamondsUsed":self.diamonds_used,"friendshipUsed":self.friendship_used,
            "grossGoldIncome":self.gross_gold_income(),
            "itemConsumed":self.item_consumed,"freeQuotaUsed":self.free_quota_used,
            "grossRewards":self.rewards,"newOwnedIds":self.new_owned_ids,
            "nativeRosterTotalKnown":false,"ordinaryBagProtocolComplete":false,
            "executionAuthority":false,"journalTerminalAuthority":false,
            "grantsReplay":false});
        if matches!(self.input.consumption,Consumption::CombinedDiamonds {..}) {
            evidence["combinedPayment"]=self.phase_amounts();
        }
        evidence
    }
}

fn native<'a>(codec: &Codec, packet: &'a Packet, command: u16) -> Result<&'a Value> {
    if packet.command != command { return Err(SettlementError::Packet); }
    let pinned = Codec::bundled().map_err(|_| SettlementError::Schema)?;
    let key = command.to_string();
    for (actual, expected) in [
        (codec.schema.recv.get(&key), pinned.schema.recv.get(&key)),
        (codec.schema.send.get(&key), pinned.schema.send.get(&key)),
    ] {
        if serde_json::to_value(actual).map_err(|_| SettlementError::Schema)?
            != serde_json::to_value(expected).map_err(|_| SettlementError::Schema)?
        { return Err(SettlementError::Schema); }
    }
    complete_native_packet(codec, packet).map_err(|_| SettlementError::Packet)
}

fn request(codec: &Codec, command: u16, body: &[u8]) -> Result<Value> {
    let key = command.to_string();
    let pinned = Codec::bundled().map_err(|_| SettlementError::Schema)?;
    let fields = codec.schema.send.get(&key).ok_or(SettlementError::Schema)?;
    if serde_json::to_value(fields).map_err(|_| SettlementError::Schema)?
        != serde_json::to_value(pinned.schema.send.get(&key)).map_err(|_| SettlementError::Schema)?
    { return Err(SettlementError::Schema); }
    let mut cursor = 0;
    let value = decode_fields(fields, body, &mut cursor, 0).map_err(|_| SettlementError::Request)?;
    if cursor != body.len()
        || encode_fields(fields, &value, 0).map_err(|_| SettlementError::Request)? != body
    { return Err(SettlementError::Request); }
    Ok(value)
}

fn number(value: &Value, key: &str) -> Result<u32> {
    value.get(key).and_then(Value::as_u64).and_then(|n| n.try_into().ok())
        .ok_or(SettlementError::Packet)
}

fn array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice)
        .filter(|rows| rows.len() <= MAX_ROWS).ok_or(SettlementError::Packet)
}

fn add(amounts: &mut Amounts, key: u32, amount: u64) -> Result<()> {
    if key == 0 || amount == 0 { return Err(SettlementError::Packet); }
    let next = amounts.get(&key).copied().unwrap_or(0)
        .checked_add(amount).ok_or(SettlementError::Bound)?;
    amounts.insert(key, next);
    Ok(())
}

fn contains_original(history: &[Packet], frame: &Packet) -> bool {
    history.iter().any(|packet| original_packet(packet, frame))
}

fn history(input: &DrawInput<'_>) -> Result<()> {
    if input.send_floor == 0 || input.send_floor >= input.postread_floor
        || input.postread_floor >= input.through || input.history.len() > MAX_FRAMES
    { return Err(SettlementError::Window); }
    let mut previous = input.send_floor;
    let mut bytes = 0usize;
    for packet in input.history {
        if previous.checked_add(1) != Some(packet.sequence) {
            return Err(SettlementError::History);
        }
        previous = packet.sequence;
        bytes = bytes.checked_add(packet.body.len()).ok_or(SettlementError::Bound)?;
        if bytes > MAX_BYTES { return Err(SettlementError::Bound); }
    }
    if previous != input.through { return Err(SettlementError::History); }
    let mut frames = Vec::new();
    frames.extend(input.after.bag.frames());
    frames.push(input.after.wallet);
    if let Some(role)=input.after.role {frames.push(role);}
    frames.push(input.after.pools.full);
    frames.extend(input.after.pools.updates);
    frames.extend(input.after.owned.base);
    frames.extend(input.after.owned.detail);
    let mut seen = BTreeSet::new();
    for frame in frames {
        if frame.sequence <= input.postread_floor || frame.sequence > input.through
            || !contains_original(input.history, frame) || !seen.insert(frame.sequence)
        { return Err(SettlementError::History); }
    }
    for packet in input.history.iter().filter(|p| p.sequence > input.postread_floor) {
        if !seen.contains(&packet.sequence) && !matches!(packet.command, 1199 | 10400 | 10403 | 10409 | 16606 | 24811) {
            return Err(SettlementError::Foreign(packet.command));
        }
        if !seen.contains(&packet.sequence) { native(input.codec, packet, packet.command)?; }
    }
    match (input.before.role,input.after.role) {
        (Some(before),Some(after))=>{
            let before=native(input.codec,before,10301)?;
            let after=native(input.codec,after,10301)?;
            for key in ["rid","srv_id","name"] {
                if before.get(key)!=after.get(key) {return Err(SettlementError::Foreign(10301));}
            }
        },
        (None,None)=>{},
        _=>return Err(SettlementError::Foreign(10301)),
    }
    Ok(())
}

fn expected(input: &DrawInput<'_>, pool: u32, kind: u32, ack: &RecruitResult) -> Result<(Amounts, Amounts)> {
    let valid = match input.consumption {
        Consumption::Free { .. } => matches!(pool, 100 | 300) && kind == 1,
        Consumption::OwnedItem { base_id, quantity } => kind == 4 && *quantity == 1
            && (pool == 100 && *base_id == 10401 || pool == 300 && *base_id == 10403),
        Consumption::Friendship { asset_id, quantity } => pool == 200 && kind == 4
            && *asset_id == 14 && *quantity == 100,
        Consumption::Diamonds { asset_id, gold, red_gold } => pool == 300 && kind == 3
            && *asset_id == 3 && *gold == 220 && *red_gold == 0,
        Consumption::CombinedDiamonds {asset_id:3,total:220} => pool==300 && kind==3
            && input.consumption.paid_balance(number(input.before.wallet,"gold")?,
                number(input.before.wallet,"red_gold")?).is_some(),
        Consumption::CombinedDiamonds {..} | Consumption::SpecialItem { .. } => false,
    };
    if !valid { return Err(SettlementError::Route); }
    if matches!(input.consumption, Consumption::Diamonds { .. })
        && (number(input.before.wallet, "gold")? < 220 || number(input.before.wallet, "red_gold")? != 0)
    { return Err(SettlementError::Route); }
    let mut cost = Amounts::new();
    match input.consumption {
        Consumption::OwnedItem { base_id, quantity } => add(&mut cost, *base_id, (*quantity).into())?,
        Consumption::Friendship { asset_id, quantity } => add(&mut cost, *asset_id, (*quantity).into())?,
        Consumption::Diamonds { gold, .. } => add(&mut cost, 3, (*gold).into())?,
        _ => {}
    }
    let mut gains = Amounts::new();
    let mut displays = BTreeMap::new();
    for reward in ack.rewards() {
        if let Some((_, template, star, count)) = PARTNER_DISPLAY.iter().find(|row| row.0 == reward.base_id) {
            let count = u64::from(reward.num).checked_mul(u64::from(*count)).ok_or(SettlementError::Bound)?;
            let entry = displays.entry((*template, *star)).or_insert(0u64);
            *entry = entry.checked_add(count).ok_or(SettlementError::Bound)?;
        } else {
            add(&mut gains, reward.base_id, reward.num.into())?;
        }
    }
    for ((template, star), count) in displays {
        let partners = ack.partners().iter().filter(|row| row.partner_bid == template && row.init_star == star).count();
        let chips = ack.chips().iter().filter(|row| row.partner_bid == template).count();
        if count != (partners + chips) as u64 { return Err(SettlementError::Partner); }
    }
    let mut chip_totals = Amounts::new();
    for chips in ack.chips() { add(&mut chip_totals, chips.chip_bid, chips.chip_num.into())?; }
    for (bid, amount) in chip_totals {
        // partner_chips describes the conversion represented by the display
        // rewards, not a second copy of identical chip items.
        match gains.get(&bid) {
            Some(shown) if *shown == amount => {}
            Some(_) => return Err(SettlementError::Ack),
            None => { gains.insert(bid, amount); }
        }
    }
    let contract: Value = serde_json::from_str(CONTRACT).map_err(|_| SettlementError::Schema)?;
    let rule = array(&contract, "pools")?.iter().find(|row| number(row, "id").ok() == Some(pool))
        .ok_or(SettlementError::Route)?;
    for name in ["exchangeOnceGain", "recruitScoreGain"] {
        for pair in array(rule, name)? {
            let pair = pair.as_array().filter(|p| p.len() == 2).ok_or(SettlementError::Schema)?;
            let id = pair[0].as_u64().and_then(|v| u32::try_from(v).ok()).ok_or(SettlementError::Schema)?;
            let amount = pair[1].as_u64().ok_or(SettlementError::Schema)?;
            add(&mut gains, id, amount)?;
        }
    }
    if cost.contains_key(&10409) || gains.contains_key(&10409) || gains.contains_key(&15) {
        return Err(SettlementError::Route);
    }
    if [3,4].iter().any(|id|gains.get(id).is_some_and(|amount| *amount > u64::from(u32::MAX)))
        || matches!(input.consumption,Consumption::CombinedDiamonds {..})
            && gains.get(&3).copied().unwrap_or(0).checked_add(gains.get(&4).copied().unwrap_or(0))
                .is_none_or(|amount|amount>u64::from(u32::MAX)) {
        return Err(SettlementError::Bound);
    }
    Ok((cost, gains))
}

fn labels() -> Result<BTreeMap<u32, String>> {
    serde_json::from_str(LABELS).map_err(|_| SettlementError::Schema)
}

fn wallet(input: &DrawInput<'_>, costs: &Amounts, gains: &mut Amounts) -> Result<(u32,u32)> {
    let before = &input.before;
    if before.wallet_base.sequence > input.send_floor { return Err(SettlementError::Window); }
    let baseline = native(input.codec, before.wallet_base, 10302)?;
    let mut snapshot = Snapshot::full(before.wallet_base.sequence, Some(baseline.clone()));
    let mut sequence = before.wallet_base.sequence;
    for packet in before.wallet_updates {
        if packet.sequence <= sequence || packet.sequence > input.send_floor {
            return Err(SettlementError::History);
        }
        sequence = packet.sequence;
        let value = native(input.codec, packet, packet.command)?;
        match packet.command {
            10302 => snapshot = Snapshot::full(packet.sequence, Some(value.clone())),
            10305 => snapshot.apply(packet.sequence, Some(value)),
            _ => return Err(SettlementError::Wallet),
        }
    }
    if snapshot.data.as_ref() != Some(before.wallet) { return Err(SettlementError::Wallet); }
    let labels = labels()?;
    let mut observed_cost = Amounts::new();
    let mut observed_gain = Amounts::new();
    for packet in input.history.iter().filter(|p| p.sequence <= input.postread_floor) {
        if packet.command == 10302 {
            if !matches!(input.consumption,Consumption::Free{..}|Consumption::OwnedItem{..}) {
                return Err(SettlementError::Wallet);
            }
            let full=native(input.codec,packet,10302)?;
            let previous=snapshot.data.as_ref().ok_or(SettlementError::Wallet)?;
            for (&id,name) in &labels {
                if full.get(name)==previous.get(name) {continue;}
                let old=number(previous,name)?;
                let new=number(full,name)?;
                if id==15 || old>new {return Err(SettlementError::Wallet);}
                if old<new {add(&mut observed_gain,id,u64::from(new-old))?;}
            }
            snapshot=Snapshot::full(packet.sequence,Some(full.clone()));
            if snapshot.data.is_none(){return Err(SettlementError::Wallet);}
            continue;
        }
        if packet.command != 10305 { continue; }
        let value = native(input.codec, packet, 10305)?;
        let mut seen = BTreeSet::new();
        for row in array(value, "assets")? {
            let label = number(row, "label")?;
            if label == 15 || !seen.insert(label) { return Err(SettlementError::Wallet); }
            let key = labels.get(&label).ok_or(SettlementError::Wallet)?;
            let old = number(snapshot.data.as_ref().ok_or(SettlementError::Wallet)?, key)?;
            let new = number(row, "val")?;
            if old > new { add(&mut observed_cost, label, u64::from(old - new))?; }
            if new > old { add(&mut observed_gain, label, u64::from(new - old))?; }
        }
        snapshot.apply(packet.sequence, Some(value));
        if snapshot.data.is_none() { return Err(SettlementError::Wallet); }
    }
    let mut expected_cost: Amounts = costs.iter().filter(|(id, _)| labels.contains_key(*id))
        .map(|(id, amount)| (*id, *amount)).collect();
    let mut expected_gain: Amounts = gains.iter().filter(|(id, _)| labels.contains_key(*id))
        .map(|(id, amount)| (*id, *amount)).collect();
    // Live full-wallet responses credit the recruitment score but can omit
    // exchange experience. Never turn an unobserved config gain into a reward.
    if matches!(input.consumption,Consumption::Free{..}|Consumption::OwnedItem{..})
        && input.history.iter().any(|p|p.sequence<=input.postread_floor && p.command==10302)
        && !observed_gain.contains_key(&22) && observed_gain.get(&23).is_some()
        && input.history.iter().filter(|p|p.command==23201).all(|p|p.data.as_ref()
            .and_then(|d|d["rewards"].as_array()).is_some_and(|v|v.iter().all(|r|r["base_id"]!=22))) {
        expected_gain.remove(&22);
        gains.remove(&22);
    }
    let gold:u32=observed_cost.get(&3).copied().unwrap_or(0).try_into().map_err(|_|SettlementError::Bound)?;
    let red:u32=observed_cost.get(&4).copied().unwrap_or(0).try_into().map_err(|_|SettlementError::Bound)?;
    if let Consumption::CombinedDiamonds {total,..}=input.consumption {
        if gold.checked_add(red)!=Some(*total) {return Err(SettlementError::Wallet);}
        if gold>0 {expected_cost.insert(3,u64::from(gold));}
        if red>0 {expected_cost.insert(4,u64::from(red));}
    }
    if observed_cost != expected_cost || observed_gain != expected_gain {
        return Err(SettlementError::Wallet);
    }
    let full = native(input.codec, input.after.wallet, 10302)?;
    if Snapshot::full(input.after.wallet.sequence, Some(full.clone())).data.as_ref() != Some(full)
        || snapshot.data.as_ref() != Some(full)
    { return Err(SettlementError::Wallet); }
    Ok((gold,red))
}

fn bag_header(codec: &Codec, page: &Page) -> Result<(u32, u32)> {
    let first = page.frames().first().ok_or(SettlementError::Inventory)?;
    if first.command != 10500 { return Err(SettlementError::Inventory); }
    let value = ordinary_frame(codec, first).map_err(|_| SettlementError::Inventory)?;
    Ok((number(value, "volume")?, number(value, "open_times")?))
}

fn inventory(input: &DrawInput<'_>, costs: &Amounts, gains: &Amounts) -> Result<()> {
    let labels = labels()?;
    let expected_cost: Amounts = costs.iter().filter(|(id, _)| !labels.contains_key(*id))
        .map(|(id, amount)| (*id, *amount)).collect();
    let expected_gain: Amounts = gains.iter().filter(|(id, _)| !labels.contains_key(*id))
        .map(|(id, amount)| (*id, *amount)).collect();
    let mut current = input.before.bag.instances().clone();
    let mut retired = BTreeSet::new();
    let mut losses = Amounts::new();
    let mut additions = Amounts::new();
    for packet in input.before.bag.frames() {
        if packet.sequence > input.send_floor { return Err(SettlementError::Window); }
        ordinary_frame(input.codec, packet).map_err(|_| SettlementError::Inventory)?;
    }
    for packet in input.history.iter().filter(|p| p.sequence <= input.postread_floor) {
        if matches!(packet.command, 10500..=10509) { return Err(SettlementError::Inventory); }
        if !matches!(packet.command, 10510..=10512) { continue; }
        let value = ordinary_frame(input.codec, packet).map_err(|_| SettlementError::Inventory)?;
        let mut ids = BTreeSet::new();
        let rows = array(value, "item_list")?;
        if rows.is_empty() { return Err(SettlementError::Inventory); }
        for value in rows {
            let id = number(value, "id")?;
            if !ids.insert(id) { return Err(SettlementError::Inventory); }
            match packet.command {
                10510 => {
                    let row = update_instance(value).map_err(|_| SettlementError::Inventory)?;
                    row.no_expiry().map_err(|_| SettlementError::Inventory)?;
                    if row.quantity() == 0 || current.contains_key(&id) || retired.contains(&id) {
                        return Err(SettlementError::Inventory);
                    }
                    add(&mut additions, row.base_id(), row.quantity().into())?;
                    current.insert(id, row);
                }
                10511 => {
                    let row = current.remove(&id).ok_or(SettlementError::Inventory)?;
                    row.no_expiry().map_err(|_| SettlementError::Inventory)?;
                    if number(value, "storage")? != 1 || number(value, "pos")? != u32::from(row.position()) {
                        return Err(SettlementError::Inventory);
                    }
                    add(&mut losses, row.base_id(), row.quantity().into())?;
                    retired.insert(id);
                }
                10512 => {
                    let row = update_instance(value).map_err(|_| SettlementError::Inventory)?;
                    let old = current.get(&id).ok_or(SettlementError::Inventory)?;
                    row.no_expiry().map_err(|_| SettlementError::Inventory)?;
                    old.no_expiry().map_err(|_| SettlementError::Inventory)?;
                    if !old.same_metadata(&row) { return Err(SettlementError::Inventory); }
                    if old.quantity() > row.quantity() {
                        add(&mut losses, row.base_id(), u64::from(old.quantity() - row.quantity()))?;
                    }
                    if row.quantity() > old.quantity() {
                        add(&mut additions, row.base_id(), u64::from(row.quantity() - old.quantity()))?;
                    }
                    if row.quantity() == 0 { current.remove(&id); retired.insert(id); }
                    else { current.insert(id, row); }
                }
                _ => return Err(SettlementError::Inventory),
            }
        }
    }
    if losses != expected_cost || additions != expected_gain
        || &current != input.after.bag.instances()
        || bag_header(input.codec, input.before.bag)? != bag_header(input.codec, input.after.bag)?
    { return Err(SettlementError::Inventory); }
    Ok(())
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Kv { key: u32, val: u32, str_val: String }
#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Draw { times: u8, kv_list: Vec<Kv> }
#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Pool { group_id: u16, draw_list: Vec<Draw> }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FullPools { recruit_list: Vec<Pool>, is_share: u8, is_day_share: u8, must_five_num: u16 }
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Groups { recruit_group: Vec<Pool> }

fn pool_map(rows: Vec<Pool>) -> Result<BTreeMap<u16, Pool>> {
    if rows.len() > 128 { return Err(SettlementError::Bound); }
    let mut pools = BTreeMap::new();
    for mut row in rows {
        if row.group_id == 0 || row.draw_list.len() > 32 { return Err(SettlementError::Pool); }
        row.draw_list.sort_by_key(|draw| draw.times);
        let mut times = BTreeSet::new();
        for draw in &mut row.draw_list {
            if draw.times == 0 || !times.insert(draw.times) || draw.kv_list.len() > 256 {
                return Err(SettlementError::Pool);
            }
            draw.kv_list.sort_by_key(|kv| kv.key);
            let mut keys = BTreeSet::new();
            for kv in &draw.kv_list {
                if kv.key == 0 || !keys.insert(kv.key) { return Err(SettlementError::Pool); }
            }
        }
        if pools.insert(row.group_id, row).is_some() { return Err(SettlementError::Pool); }
    }
    Ok(pools)
}

fn pool_update(codec: &Codec, pools: &mut BTreeMap<u16, Pool>, packet: &Packet) -> Result<()> {
    let value = native(codec, packet, packet.command)?;
    match packet.command {
        23202 => {
            let id = u16::try_from(number(value, "group_id")?).map_err(|_| SettlementError::Pool)?;
            let pool = pools.get_mut(&id).ok_or(SettlementError::Pool)?;
            let draw = pool.draw_list.iter_mut().find(|draw| draw.times == 1).ok_or(SettlementError::Pool)?;
            for (key, name) in [(4, "free_times"), (5, "free_cd_end")] {
                let value = number(value, name)?;
                let kv = draw.kv_list.iter_mut().find(|kv| kv.key == key).ok_or(SettlementError::Pool)?;
                kv.val = value;
            }
        }
        23204 => {
            let groups: Groups = serde_json::from_value(value.clone()).map_err(|_| SettlementError::Pool)?;
            for (id, pool) in pool_map(groups.recruit_group)? {
                if !pools.contains_key(&id) { return Err(SettlementError::Pool); }
                pools.insert(id, pool);
            }
        }
        _ => return Err(SettlementError::Pool),
    }
    Ok(())
}

fn pools(codec: &Codec, read: &PoolRead<'_>, floor: u64, through: u64) -> Result<(BTreeMap<u16, Pool>, (u8, u8, u16))> {
    if read.full.sequence <= floor || read.full.sequence > through { return Err(SettlementError::Window); }
    let full: FullPools = serde_json::from_value(native(codec, read.full, 23200)?.clone())
        .map_err(|_| SettlementError::Pool)?;
    if full.is_share > 1 || full.is_day_share > 1 { return Err(SettlementError::Pool); }
    let mut pools = pool_map(full.recruit_list)?;
    let mut sequence = read.full.sequence;
    for packet in read.updates {
        if packet.sequence <= sequence || packet.sequence > through { return Err(SettlementError::History); }
        sequence = packet.sequence;
        pool_update(codec, &mut pools, packet)?;
    }
    Ok((pools, (full.is_share, full.is_day_share, full.must_five_num)))
}

fn quota(pools: &BTreeMap<u16, Pool>, id: u16) -> Result<(u32, u32)> {
    let draw = pools.get(&id).and_then(|p| p.draw_list.iter().find(|d| d.times == 1))
        .ok_or(SettlementError::Pool)?;
    let value = |key| draw.kv_list.iter().find(|kv| kv.key == key)
        .map(|kv| kv.val).ok_or(SettlementError::Pool);
    Ok((value(4)?, value(5)?))
}

fn allowed_pool_change(before: &BTreeMap<u16, Pool>, after: &BTreeMap<u16, Pool>, id: u16, free: bool) -> Result<()> {
    let mut left = before.clone();
    let mut right = after.clone();
    if free {
        for pools in [&mut left, &mut right] {
            let single = pools.get_mut(&id).and_then(|p| p.draw_list.iter_mut().find(|d| d.times == 1))
                .ok_or(SettlementError::Pool)?;
            for kv in single.kv_list.iter_mut().filter(|kv| matches!(kv.key, 4 | 5)) { kv.val = 0; }
        }
    }
    if left != right { return Err(SettlementError::Pool); }
    Ok(())
}

fn pool_settlement(input: &DrawInput<'_>, id: u16, ack: &Packet) -> Result<()> {
    let (before, before_header) = pools(input.codec, &input.before.pools, 0, input.send_floor)?;
    let (after, after_header) = pools(input.codec, &input.after.pools, input.postread_floor, input.through)?;
    let free = matches!(input.consumption, Consumption::Free { .. });
    if before_header.0 != after_header.0 || before_header.1 != after_header.1
        || u32::from(after_header.2) != number(native(input.codec, ack, 23201)?, "must_five_num")?
    { return Err(SettlementError::Pool); }
    allowed_pool_change(&before, &after, id, free)?;
    let mut current = before.clone();
    let original_quota = if free { quota(&before, id)? } else { (0, 0) };
    let mut last_quota = original_quota;
    for packet in input.history.iter().filter(|p| p.sequence <= input.postread_floor && matches!(p.command, 23202 | 23204)) {
        pool_update(input.codec, &mut current, packet)?;
        allowed_pool_change(&before, &current, id, free)?;
        if !free { continue; }
        let next = quota(&current, id)?;
        if next.0 > last_quota.0 || original_quota.0.saturating_sub(next.0) > u32::from(free)
            || next.1 < last_quota.1
        { return Err(SettlementError::Pool); }
        last_quota = next;
    }
    if free {
        let after_quota = quota(&after, id)?;
        let Consumption::Free { remaining_before, next_free_at } = input.consumption else { return Err(SettlementError::Pool); };
        // Same UTC+8 server calendar as spending::server_day, offset to 05:00.
        let same_cycle = |time: u32| (u64::from(time) + 28_800 - 18_000) / 86_400;
        if input.server_before == 0 || input.server_after < input.server_before
            || same_cycle(input.server_before) != same_cycle(input.server_after)
            || original_quota != (*remaining_before, *next_free_at)
            || remaining_before.checked_sub(1) != Some(after_quota.0)
            || *next_free_at > input.server_before && *next_free_at <= input.server_after
            || after_quota.0 == 0 && after_quota.1 < input.server_after
            || after_quota.1 < last_quota.1
            || after_quota.0 > last_quota.0
        { return Err(SettlementError::Pool); }
    } else if before != after || current != before {
        return Err(SettlementError::Pool);
    }
    Ok(())
}

struct Owned {
    capacity: u32,
    buy_count: u32,
    base: BTreeMap<u32, Value>,
    detail: BTreeMap<u32, Value>,
}

fn owned(codec: &Codec, read: &OwnedRead<'_>, floor: u64, through: u64) -> Result<Owned> {
    if read.base.is_empty() || read.base.len() > 64 { return Err(SettlementError::Partner); }
    let mut base = BTreeMap::new();
    let mut detail = BTreeMap::new();
    let mut header = None;
    let mut sequence = floor;
    for packet in read.base {
        if packet.sequence <= sequence || packet.sequence > through { return Err(SettlementError::History); }
        sequence = packet.sequence;
        let value = native(codec, packet, 11025)?;
        let current = (number(value, "num")?, number(value, "buy_num")?);
        if current.0 == 0 || header.is_some_and(|old| old != current) { return Err(SettlementError::Partner); }
        header = Some(current);
        for row in array(value, "partners")? {
            let id = number(row, "partner_id")?;
            if id == 0 || number(row, "bid")? == 0 || base.insert(id, row.clone()).is_some() {
                return Err(SettlementError::Partner);
            }
        }
    }
    let last_base = sequence;
    for packet in read.detail {
        if packet.sequence <= sequence || packet.sequence > through { return Err(SettlementError::History); }
        sequence = packet.sequence;
        for row in array(native(codec, packet, 11026)?, "partners")? {
            let id = number(row, "partner_id")?;
            if !base.contains_key(&id) || detail.insert(id, row.clone()).is_some() {
                return Err(SettlementError::Detail);
            }
        }
    }
    let mut requested = BTreeSet::new();
    let mut covered = BTreeSet::new();
    let mut previous_through = last_base;
    for query in read.requests {
        if query.request_floor < previous_through || query.request_floor >= query.through_sequence
            || query.through_sequence > through { return Err(SettlementError::Detail); }
        previous_through = query.through_sequence;
        let request = request(codec, 11026, &query.body)?;
        let rows = array(&request, "partner_ids")?;
        if rows.is_empty() || rows.len() > 151 { return Err(SettlementError::Detail); }
        let mut ids = BTreeSet::new();
        for row in rows {
            let id = number(row, "partner_id")?;
            if !base.contains_key(&id) || !ids.insert(id) || !requested.insert(id) {
                return Err(SettlementError::Detail);
            }
        }
        let packets: Vec<_> = read.detail.iter().filter(|p| p.sequence > query.request_floor && p.sequence <= query.through_sequence).collect();
        if packets.len() != 1 || !covered.insert(packets[0].sequence) { return Err(SettlementError::Detail); }
        let actual: BTreeSet<_> = array(native(codec, packets[0], 11026)?, "partners")?.iter()
            .map(|row| number(row, "partner_id")).collect::<Result<_>>()?;
        if actual != ids { return Err(SettlementError::Detail); }
    }
    let (capacity, buy_count) = header.ok_or(SettlementError::Partner)?;
    if base.len() > MAX_ROWS || base.len() > capacity as usize || base.len() != detail.len()
        || requested.len() != base.len() || covered.len() != read.detail.len()
    { return Err(SettlementError::Detail); }
    Ok(Owned { capacity, buy_count, base, detail })
}

fn projected_equal(full: &Value, partial: &Value) -> bool {
    partial.as_object().is_some_and(|object| object.iter().all(|(key, value)| full.get(key) == Some(value)))
}

fn partners(input: &DrawInput<'_>, result: &RecruitResult) -> Result<BTreeSet<u32>> {
    let mut before = owned(input.codec, &input.before.owned, 0, input.send_floor)?;
    let after = owned(input.codec, &input.after.owned, input.postread_floor, input.through)?;
    if before.capacity != after.capacity || before.buy_count != after.buy_count {
        return Err(SettlementError::Partner);
    }
    let mut acquired = BTreeMap::new();
    for packet in input.history.iter().filter(|p| p.sequence <= input.postread_floor && p.command == 11001) {
        for row in array(native(input.codec, packet, 11001)?, "partners")? {
            let id = number(row, "partner_id")?;
            if id == 0 || before.base.contains_key(&id) || acquired.insert(id, row.clone()).is_some() {
                return Err(SettlementError::Partner);
            }
        }
    }
    if acquired.len() != result.partners().len() { return Err(SettlementError::Partner); }
    let mut expected: Vec<_> = result.partners().iter().map(|row| (row.partner_bid, u32::from(row.init_star))).collect();
    let mut actual: Vec<_> = acquired.values().map(|row| Ok((number(row, "bid")?, number(row, "star")?))).collect::<Result<_>>()?;
    expected.sort_unstable(); actual.sort_unstable();
    if expected != actual { return Err(SettlementError::Partner); }
    for packet in input.history.iter().filter(|p|p.sequence<=input.postread_floor && matches!(p.command,11002|11007)) {
        if packet.command==11002 {
            let full=native(input.codec,packet,11002)?;
            let id=number(full,"partner_id")?;
            if let Some(added)=acquired.get_mut(&id) {
                if added["bid"]!=full["bid"] || added["star"]!=full["star"] {return Err(SettlementError::Partner);}
                *added=full.clone();
            }else{
                let base=before.base.get_mut(&id).ok_or(SettlementError::Partner)?;
                let detail=before.detail.get_mut(&id).ok_or(SettlementError::Detail)?;
                if base["bid"]!=full["bid"] || base["star"]!=full["star"] {return Err(SettlementError::Partner);}
                for (key,value) in full.as_object().ok_or(SettlementError::Partner)? {
                    if base.get(key).is_some() {base[key]=value.clone();}
                    if detail.get(key).is_some() {detail[key]=value.clone();}
                }
            }
            continue;
        }
        let mut seen=BTreeSet::new();
        for change in array(native(input.codec,packet,11007)?,"ref_partners")? {
            let id=number(change,"partner_id")?;
            if !seen.insert(id) {return Err(SettlementError::Partner);}
            if let Some(added)=acquired.get_mut(&id) {
                for (key,value) in change.as_object().ok_or(SettlementError::Partner)? {
                    if key!="partner_id" {added[key]=value.clone();}
                }
            } else {
                let base=before.base.get_mut(&id).ok_or(SettlementError::Partner)?;
                let detail=before.detail.get_mut(&id).ok_or(SettlementError::Detail)?;
                for (key,value) in change.as_object().ok_or(SettlementError::Partner)? {
                    if key=="power" {base[key]=value.clone();}
                    else if key!="partner_id" && detail.get(key).is_some() {detail[key]=value.clone();}
                }
            }
        }
    }
    for (id, row) in &before.base {
        if after.base.get(id) != Some(row) || after.detail.get(id) != before.detail.get(id) {
            return Err(SettlementError::Partner);
        }
    }
    if before.base.len().checked_add(acquired.len()) != Some(after.base.len()) {
        return Err(SettlementError::Partner);
    }
    for (id, full) in &acquired {
        let base = after.base.get(id).ok_or(SettlementError::Partner)?;
        let detail = after.detail.get(id).ok_or(SettlementError::Detail)?;
        if !projected_equal(full, base) || !projected_equal(full, detail) {
            return Err(SettlementError::Partner);
        }
        let query = input.after.owned.requests.iter().find(|query| {
            request(input.codec, 11026, &query.body).ok().is_some_and(|value|
                array(&value, "partner_ids").ok().is_some_and(|rows|
                    rows.iter().any(|row| number(row, "partner_id").ok() == Some(*id))))
        }).ok_or(SettlementError::Detail)?;
        if query.request_floor < input.postread_floor { return Err(SettlementError::Detail); }
    }
    Ok(acquired.into_keys().collect())
}

pub(super) fn validate<'a>(input: DrawInput<'a>) -> Result<GrossFacts<'a>> {
    history(&input)?;
    let request = request(input.codec, 23201, input.request_body)?;
    let pool = number(&request, "group_id")?;
    if !matches!(pool, 100 | 200 | 300) || number(&request, "times")? != 1 {
        return Err(SettlementError::Request);
    }
    let mut ack = None;
    for packet in input.history.iter().filter(|p| p.sequence <= input.postread_floor) {
        match packet.command {
            23201 => {
                if ack.replace(packet).is_some() { return Err(SettlementError::Ack); }
            }
            10510..=10512 | 10302 | 10305 | 23202 | 23204 | 11001 => {}
            11002 | 11007 if matches!(input.consumption,Consumption::Free{..}|Consumption::OwnedItem{..})=>{}
            26400 | 26420 | 30600 if ack.is_some() => {
                if packet.command!=30600 {native(input.codec,packet,packet.command)?;}
            }
            // Daily progress is separately verified by the sealed action owner;
            // it is not credited by these resource equations.
            1199 | 10400 | 10403 | 10409 | 16606 | 24811 => { native(input.codec, packet, packet.command)?; }
            _ => return Err(SettlementError::Foreign(packet.command)),
        }
    }
    let ack = ack.ok_or(SettlementError::Ack)?;
    if ack.sequence > input.postread_floor { return Err(SettlementError::Window); }
    let result = RecruitResult::from_native(input.codec, ack).map_err(|_| SettlementError::Ack)?;
    let ack_data = native(input.codec, ack, 23201)?;
    if number(ack_data, "group_id")? != pool || number(ack_data, "times")? != 1 {
        return Err(SettlementError::Ack);
    }
    let (costs, mut gains) = expected(&input, pool, number(&request, "recruit_type")?, &result)?;
    let (gold_debit,red_gold_debit)=wallet(&input, &costs, &mut gains)?;
    inventory(&input, &costs, &gains)?;
    pool_settlement(&input, pool as u16, ack)?;
    let new_owned_ids = partners(&input, &result)?;
    let (item_consumed, friendship_used, diamonds_used, free_quota_used) = match input.consumption {
        Consumption::OwnedItem { base_id, quantity } => (Some((*base_id, *quantity)), 0, 0, 0),
        Consumption::Friendship { quantity, .. } => (None, *quantity, 0, 0),
        Consumption::Diamonds { gold, .. } => (None, 0, *gold, 0),
        Consumption::CombinedDiamonds {total,..} => (None,0,*total,0),
        Consumption::Free { .. } => (None, 0, 0, 1),
        Consumption::SpecialItem { .. } => return Err(SettlementError::Route),
    };
    Ok(GrossFacts { input, ack, rewards: gains, item_consumed, friendship_used,
        diamonds_used, gold_debit, red_gold_debit, free_quota_used, new_owned_ids })
}

#[cfg(test)]
#[path = "recruit_draw_settlement_tests.rs"]
mod tests;
