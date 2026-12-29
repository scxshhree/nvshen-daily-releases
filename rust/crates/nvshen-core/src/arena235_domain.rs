//! Pure arena facts. Native ownership, permissions and durable phases remain external.
use crate::{
    assets::Snapshot,
    codec::Codec,
    dispatch_execute::bag::{update_instance, OrdinaryInstance, PageCollection},
    economic_resources::complete_native_packet,
    login::gateway::Role,
    transport::Packet,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[path="arena_completion_domain.rs"]
pub(crate) mod completion;
#[path="arena235_goals.rs"]
pub(crate) mod execution;
type Result<T> = std::result::Result<T, String>;
const MAX_PACKETS: usize = 1024;
const MAX_BYTES: usize = 8 * 1024 * 1024;

fn invalid(message: &str) -> String {
    format!("Arena235: {message}")
}

fn number(value: &Value, key: &str) -> Result<u32> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| invalid("invalid native integer"))
}

fn signed(value: &Value, key: &str) -> Result<i64> {
    value
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| invalid("invalid native signed integer"))
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("invalid native string"))
}

fn rows<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("invalid native list"))
}

fn pinned(codec: &Codec) -> Result<()> {
    let bundled = Codec::bundled().map_err(|_| invalid("missing bundled protocol"))?;
    for command in [
        1199, 10301, 10302, 10305, 10500, 10504, 10510, 10511, 10512, 20001, 20002,
        20004, 20006, 20013, 20020, 20027, 20028, 20030, 20200, 20201, 20203,
        20208, 20210, 20222,
    ] {
        let key = command.to_string();
        if serde_json::to_value(codec.schema.recv.get(&key)).ok()
            != serde_json::to_value(bundled.schema.recv.get(&key)).ok()
        {
            return Err(invalid("changed receive schema"));
        }
    }
    for command in [1199, 10300, 10500, 20030, 20200, 20201, 20203, 20208, 20222] {
        let key = command.to_string();
        if serde_json::to_value(codec.schema.send.get(&key)).ok()
            != serde_json::to_value(bundled.schema.send.get(&key)).ok()
        {
            return Err(invalid("changed send schema"));
        }
    }
    Ok(())
}

fn native<'a>(codec: &Codec, packet: &'a Packet) -> Result<&'a Value> {
    let bundled = Codec::bundled().map_err(|_| invalid("missing bundled protocol"))?;
    let key = packet.command.to_string();
    if !bundled.schema.recv.contains_key(&key)
        || serde_json::to_value(codec.schema.recv.get(&key)).ok()
            != serde_json::to_value(bundled.schema.recv.get(&key)).ok()
    {
        return Err(invalid("foreign packet schema"));
    }
    complete_native_packet(codec, packet).map_err(|_| invalid("invalid original packet"))
}

fn bounded(codec: &Codec, packets: &[Packet], floor: Option<u64>) -> Result<()> {
    if packets.is_empty() || packets.len() > MAX_PACKETS {
        return Err(invalid("empty or oversized packet history"));
    }
    let mut cursor = floor.unwrap_or(0);
    let mut bytes = 0usize;
    for packet in packets {
        if packet.sequence <= cursor
            || floor.is_some() && cursor.checked_add(1) != Some(packet.sequence)
        {
            return Err(invalid("missing or repeated receive sequence"));
        }
        bytes = bytes
            .checked_add(packet.body.len())
            .and_then(|value| value.checked_add(6))
            .ok_or_else(|| invalid("packet history overflow"))?;
        if bytes > MAX_BYTES {
            return Err(invalid("oversized packet history"));
        }
        native(codec, packet)?;
        cursor = packet.sequence;
    }
    Ok(())
}

fn single(packets: &[Packet], command: u16) -> Result<&Packet> {
    let mut matching = packets.iter().filter(|packet| packet.command == command);
    let packet = matching.next().ok_or_else(|| invalid("missing native input"))?;
    if matching.next().is_some() {
        return Err(invalid("repeated native input"));
    }
    Ok(packet)
}

fn data(packet: &Packet) -> Result<&Value> {
    packet.data.as_ref().ok_or_else(|| invalid("missing packet data"))
}

fn fact(packet: &Packet) -> Value {
    json!({
        "sequence":packet.sequence,"command":packet.command,
        "body":packet.body.as_ref(),"tail":packet.tail.as_ref(),"data":packet.data
    })
}

fn same_packet(first: &Packet, second: &Packet) -> bool {
    first.sequence == second.sequence
        && first.command == second.command
        && first.body == second.body
        && first.tail == second.tail
        && first.data == second.data
}

fn server_day(now: u32) -> u64 {
    (u64::from(now) + 28_800) / 86_400
}

fn level_gate() -> Result<u32> {
    let value: Value = serde_json::from_str(include_str!("../../../data/pvp-native-rules.json"))
        .map_err(|_| invalid("missing native PvP rules"))?;
    let sources = value["sources"]
        .as_object()
        .ok_or_else(|| invalid("missing native PvP rule sources"))?;
    if value["schema"] != 1
        || !sources.contains_key("src_lua/config/arena_data.lua")
        || sources.values().any(|hash| {
            hash.as_str().is_none_or(|hash| {
                hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        })
    {
        return Err(invalid("invalid native PvP rules"));
    }
    let level = number(&value["arena"], "personalLevel")?;
    if level == 0 {
        return Err(invalid("invalid native arena unlock level"));
    }
    Ok(level)
}

fn labels() -> Result<BTreeMap<u32, String>> {
    let labels: BTreeMap<u32, String> =
        serde_json::from_str(include_str!("../../../data/asset-labels.json"))
            .map_err(|_| invalid("invalid native asset labels"))?;
    if labels.get(&3).map(String::as_str) != Some("gold")
        || labels.values().collect::<BTreeSet<_>>().len() != labels.len()
    {
        return Err(invalid("ambiguous native asset labels"));
    }
    Ok(labels)
}

fn apply_assets(snapshot: &mut Snapshot, packet: &Packet) -> Result<()> {
    let value = data(packet)?;
    let labels = labels()?;
    let original = snapshot.data.as_ref().ok_or_else(|| invalid("missing native asset baseline"))?;
    let mut seen = BTreeSet::new();
    for row in rows(value, "assets")? {
        let label = number(row, "label")?;
        if !seen.insert(label)
            || labels.get(&label).is_none_or(|key| original.get(key).is_none())
        {
            return Err(invalid("unknown or repeated asset update label"));
        }
        number(row, "val")?;
    }
    snapshot.apply(packet.sequence, Some(value));
    if snapshot.data.is_none() {
        return Err(invalid("invalid asset update chain"));
    }
    Ok(())
}

fn add_total(totals: &mut BTreeMap<u32, u64>, bid: u32, amount: u64) -> Result<()> {
    let total = totals.entry(bid).or_default();
    *total = total.checked_add(amount).ok_or_else(|| invalid("quantity overflow"))?;
    Ok(())
}

fn bag_update(current:&mut BTreeMap<u32,OrdinaryInstance>,packet:&Packet,gains:&mut BTreeMap<u32,u64>)->Result<()> {
    bag_update_inner(current,packet,gains,false).map(|_|())
}
fn bag_update_inner(
    current: &mut BTreeMap<u32, OrdinaryInstance>,
    packet: &Packet,
    gains: &mut BTreeMap<u32, u64>,
    allow_ticket:bool,
) -> Result<u64> {
    let mut spent=0u64;
    let mut seen = BTreeSet::new();
    for row in rows(data(packet)?, "item_list")? {
        if number(row, "storage")? != 1 {
            continue;
        }
        let id = number(row, "id")?;
        if id == 0 || !seen.insert(id) {
            return Err(invalid("invalid or repeated ordinary instance update"));
        }
        if packet.command == 10511 {
            let old = current.get(&id).ok_or_else(|| invalid("unobserved removed instance"))?;
            if u32::from(old.position()) != number(row, "pos")? {
                return Err(invalid("unexplained removal or arena ticket consumption"));
            }
            if old.base_id()==10103 {
                if !allow_ticket {return Err(invalid("unexplained removal or arena ticket consumption"));}
                old.no_expiry().map_err(|_|invalid("ticket expiry is unconfirmed"))?;
                spent=spent.checked_add(u64::from(old.quantity())).ok_or_else(||invalid("ticket debit overflow"))?;
            }
            current.remove(&id);
            continue;
        }
        let next = update_instance(row).map_err(|_| invalid("invalid ordinary instance update"))?;
        if packet.command == 10510 {
            if next.quantity() == 0 || current.contains_key(&id) {
                return Err(invalid("repeated ordinary instance addition"));
            }
            add_total(gains, next.base_id(), u64::from(next.quantity()))?;
        } else if packet.command == 10512 {
            let old = current.get(&id).ok_or_else(|| invalid("unobserved updated instance"))?;
            if !old.same_metadata(&next) {
                return Err(invalid("ordinary instance metadata changed"));
            }
            if old.base_id() == 10103 && next.quantity() < old.quantity() {
                if !allow_ticket {return Err(invalid("free challenge consumed an arena ticket"));}
                old.no_expiry().map_err(|_|invalid("ticket expiry is unconfirmed"))?;
                spent=spent.checked_add(u64::from(old.quantity()-next.quantity())).ok_or_else(||invalid("ticket debit overflow"))?;
            }
            if next.quantity() > old.quantity() {
                add_total(gains, next.base_id(), u64::from(next.quantity() - old.quantity()))?;
            }
        } else {
            return Err(invalid("foreign ordinary instance transition"));
        }
        if next.quantity() == 0 {
            current.remove(&id);
        } else {
            current.insert(id, next);
        }
    }
    Ok(spent)
}

#[derive(Clone)]
struct Opponent {
    index: u32,
    rid: u32,
    server: String,
    power: u32,
    status: u32,
    value: Value,
}

fn opponents(packets: &[Packet]) -> Result<Vec<Opponent>> {
    let mut base = false;
    let mut result = BTreeMap::new();
    for packet in packets.iter().filter(|packet| packet.command == 20201) {
        let value = data(packet)?;
        let kind = number(value, "type")?;
        if kind > 1 || kind == 0 && base {
            return Err(invalid("opponent base or incremental ordering changed"));
        }
        if kind == 1 && !base {
            continue;
        }
        base |= kind == 0;
        let mut indices = BTreeSet::new();
        let mut identities = BTreeSet::new();
        for row in rows(value, "f_list")? {
            let opponent = Opponent {
                index: number(row, "idx")?,
                rid: number(row, "rid")?,
                server: text(row, "srv_id")?.to_owned(),
                power: number(row, "power")?,
                status: number(row, "status")?,
                value: row.clone(),
            };
            if opponent.index == 0
                || opponent.rid == 0
                || opponent.status > 1
                || !indices.insert(opponent.index)
                || !identities.insert((opponent.rid, opponent.server.clone()))
            {
                return Err(invalid("invalid or repeated native opponent"));
            }
            if kind == 1 {
                let old: &Opponent = result
                    .get(&opponent.index)
                    .ok_or_else(|| invalid("incremental opponent has no native base"))?;
                if old.rid != opponent.rid || old.server != opponent.server {
                    return Err(invalid("incremental opponent identity changed"));
                }
            }
            result.insert(opponent.index, opponent);
        }
    }
    if !base {
        return Err(invalid("missing solicited opponent base"));
    }
    let mut identities = BTreeSet::new();
    if result.values().any(|row| !identities.insert((row.rid, row.server.clone()))) {
        return Err(invalid("opponent identity occupies multiple slots"));
    }
    Ok(result.into_values().collect())
}

fn log_rows(packet: &Packet) -> Result<Vec<Value>> {
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for row in rows(data(packet)?, "log_list")? {
        let rid = number(row, "rid")?;
        let server = text(row, "srv_id")?;
        let replay = number(row, "replay_id")?;
        let time = number(row, "time")?;
        let kind = number(row, "type")?;
        let outcome = number(row, "ret")?;
        signed(row, "score")?;
        if rid == 0 || time == 0 || !seen.insert((rid, server, replay, time, kind, outcome)) {
            return Err(invalid("invalid or duplicate native arena log"));
        }
        result.push(row.clone());
    }
    Ok(result)
}

#[derive(Clone)]
pub(crate) struct Before {
    role: Role,
    packets: Vec<Packet>,
    role_packet: Packet,
    clock_packet: Packet,
    state: Value,
    history_packet: Packet,
    logs: Vec<Value>,
    opponents: Vec<Opponent>,
    wallet: Value,
    instances: BTreeMap<u32, OrdinaryInstance>,
    bag_evidence: Value,
    cursor: u64,
    now: u32,
    had: u32,
    free: u32,
    unlocked: bool,
    idle: bool,
}

impl Before {
    pub(crate) fn observe(codec: &Codec, role: &Role, packets: &[Packet]) -> Result<Self> {
        pinned(codec)?;
        bounded(codec, packets, None)?;
        if role.rid == 0 || role.server_id.is_empty() {
            return Err(invalid("missing selected native role"));
        }
        let role_packet = single(packets, 10301)?.clone();
        let role_data = data(&role_packet)?;
        if number(role_data, "rid")? != role.rid || text(role_data, "srv_id")? != role.server_id {
            return Err(invalid("native role changed"));
        }
        let unlocked = number(role_data, "lev")? >= level_gate()?;
        let mut now = 0;
        let mut clock_packet = None;
        for packet in packets.iter().filter(|packet| packet.command == 1199) {
            let next = number(data(packet)?, "time")?;
            if !(1_600_000_000..=4_102_444_800).contains(&next) || next < now {
                return Err(invalid("invalid or regressed native server clock"));
            }
            if now != 0 && server_day(now) != server_day(next) {
                return Err(invalid("server day changed during observation"));
            }
            now = next;
            clock_packet = Some(packet.clone());
        }
        let clock_packet = clock_packet.ok_or_else(|| invalid("missing native server clock"))?;
        let state = data(single(packets, 20200)?)?.clone();
        if number(&state, "start_time")? >= number(&state, "end_time")? {
            return Err(invalid("invalid native arena season"));
        }
        let free = number(&state, "can_combat_num")?;
        number(&state, "buy_combat_num")?;
        number(&state, "rank")?;
        number(&state, "score")?;
        let had = number(data(single(packets, 20208)?)?, "had_combat_num")?;
        let combat = number(data(single(packets, 20030)?)?, "is_in_combat")?;
        if combat > 1 {
            return Err(invalid("invalid global combat state"));
        }
        let history_packet = single(packets, 20222)?.clone();
        let logs = log_rows(&history_packet)?;
        let opponents = opponents(packets)?;
        let wallet_base = single(packets, 10302)?;
        let mut wallet = Snapshot::full(wallet_base.sequence, wallet_base.data.clone());
        if wallet.data.is_none() {
            return Err(invalid("invalid native wallet baseline"));
        }
        let mut bag = PageCollection::new();
        for packet in packets {
            if packet.command == 10305 {
                if packet.sequence <= wallet_base.sequence {
                    return Err(invalid("wallet update preceded its baseline"));
                }
                apply_assets(&mut wallet, packet)?;
            }
            if matches!(packet.command, 10500 | 10504) {
                bag.push(codec, packet).map_err(|_| invalid("invalid bounded ordinary bag"))?;
            }
        }
        let bag = bag.finish().map_err(|_| invalid("missing bounded ordinary bag"))?;
        let mut instances = bag.instances().clone();
        let bag_cursor = bag.frames().last().ok_or_else(|| invalid("missing bag packets"))?.sequence;
        let mut ignored_gains = BTreeMap::new();
        for packet in packets.iter().filter(|packet| matches!(packet.command, 10510 | 10511 | 10512)) {
            if packet.sequence <= bag_cursor {
                return Err(invalid("ordinary bag changed during its base collection"));
            }
            bag_update(&mut instances, packet, &mut ignored_gains)?;
        }
        Ok(Self {
            role: role.clone(),
            packets: packets.to_vec(),
            role_packet,
            clock_packet,
            state,
            history_packet,
            logs,
            opponents,
            wallet: wallet.data.ok_or_else(|| invalid("missing native wallet"))?,
            instances,
            bag_evidence: bag.evidence(),
            cursor: packets.last().ok_or_else(|| invalid("missing read cursor"))?.sequence,
            now,
            had,
            free,
            unlocked,
            idle: combat == 0,
        })
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "role":self.role,"cursor":self.cursor,"serverNow":self.now,"serverDay":server_day(self.now),
            "state":self.state,"had":self.had,"free":self.free,"idle":self.idle,"unlocked":self.unlocked,
            "opponents":self.opponents.iter().map(|row|row.value.clone()).collect::<Vec<_>>(),
            "logs":self.logs,"wallet":self.wallet,"observedInstances":self.instances,
            "boundedBag":self.bag_evidence,"protocolCompleteOrdinaryBag":false,
            "packets":self.packets.iter().map(fact).collect::<Vec<_>>()
        })
    }

    pub(crate) fn cursor(&self) -> u64 { self.cursor }
    pub(crate) fn had(&self) -> u32 { self.had }
    pub(crate) fn free(&self) -> u32 { self.free }
    pub(crate) fn server_now(&self) -> u32 { self.now }
    pub(crate) fn role_packet(&self) -> &Packet { &self.role_packet }
    pub(crate) fn clock_packet(&self) -> &Packet { &self.clock_packet }

    pub(crate) fn plan(&self, options: &Value) -> Result<Option<Plan>> {
        let object = options.as_object().ok_or_else(|| invalid("arena options must be an object"))?;
        let boolean = |key: &str, fallback: bool| -> Result<bool> {
            object.get(key).map_or(Ok(fallback), |value| {
                value.as_bool().ok_or_else(|| invalid("arena switch must be boolean"))
            })
        };
        let skip = boolean("is_auto", true)?;
        let dry = boolean("dry_run", false)?;
        let pick = object.get("pick").map_or(Ok("weakest"), |value| {
            value.as_str().ok_or_else(|| invalid("invalid arena selection strategy"))
        })?;
        if !matches!(pick, "weakest" | "first" | "highest") {
            return Err(invalid("invalid arena selection strategy"));
        }
        let mut zero = false;
        let goal_key = if object.contains_key("target_wins") { "target_wins" } else { "times" };
        for key in ["times", "target_wins", "max_fights"] {
            if let Some(value) = object.get(key) {
                let goal = value.as_u64().filter(|value| *value <= u32::MAX.into())
                    .ok_or_else(|| invalid("invalid arena goal"))?;
                zero |= goal == 0 && (key == goal_key || key == "max_fights");
            }
        }
        if dry || zero || !self.unlocked || !self.idle || self.free == 0 && self.tickets()? == 0
            || self.now < number(&self.state, "start_time")?
            || self.now >= number(&self.state, "end_time")?
        {
            return Ok(None);
        }
        let mut available = self.opponents.iter().filter(|opponent| opponent.status == 0).collect::<Vec<_>>();
        match pick {
            "weakest" => available.sort_by_key(|opponent| (opponent.power, opponent.index)),
            "highest" => available.sort_by_key(|opponent| (std::cmp::Reverse(opponent.power), opponent.index)),
            _ => available.sort_by_key(|opponent| opponent.index),
        }
        Ok(available.first().map(|target| Plan {
            packets: self.packets.clone(),
            role: self.role.clone(),
            cursor: self.cursor,
            target: (**target).clone(),
            is_auto: u8::from(skip && self.had >= 1),
            options: options.clone(),excluded:Vec::new(),execution_profile:None,
        }))
    }
}

#[derive(Clone)]
pub(crate) struct Plan {
    packets: Vec<Packet>,
    role: Role,
    cursor: u64,
    target: Opponent,
    is_auto: u8,
    options: Value,
    excluded:Vec<(u32,String)>,
    execution_profile:Option<Value>,
}

impl Plan {
    pub(crate) fn values(&self) -> Value {
        json!({"rid":self.target.rid,"srv_id":self.target.server,"is_auto":self.is_auto})
    }

    pub(crate) fn evidence(&self) -> Value {
        let mut evidence=json!({"command":20203,"values":self.values(),"beforeCursor":self.cursor,
            "role":self.role,"target":self.target.value,"savedOptions":self.options,
            "sourceFrames":self.packets.iter().map(|packet|json!({
                "sequence":packet.sequence,"command":packet.command,
                "bodyLength":packet.body.len(),"bodySha256":format!("{:x}",Sha256::digest(&packet.body))
            })).collect::<Vec<_>>()});
        if !self.excluded.is_empty() {evidence["excludedTargets"]=json!(self.excluded);}
        if let Some(profile)=&self.execution_profile {evidence["executionProfile"]=profile.clone();}
        evidence
    }
}

fn replay_resources(
    before: &Before,
    after: &Before,
    history: &[Packet],
    rewards: &BTreeMap<u32, u64>,
) -> Result<Value> {
    let mut wallet = Snapshot::full(before.cursor, Some(before.wallet.clone()));
    let mut instances = before.instances.clone();
    let mut item_gains = BTreeMap::new();
    let mut asset_gains = BTreeMap::new();
    let mut updates = Vec::new();
    let mut fresh_wallet = false;
    let mut tickets_spent=0u64;
    for packet in history {
        if packet.command == 10305 {
            let previous = wallet.data.clone().ok_or_else(|| invalid("invalid asset chain"))?;
            apply_assets(&mut wallet, packet)?;
            let next = wallet.data.as_ref().ok_or_else(|| invalid("invalid asset chain"))?;
            for key in ["gold", "red_gold"] {
                if number(next, key)? < number(&previous, key)? {
                    return Err(invalid("free arena challenge has a diamond debit"));
                }
            }
            for (bid, key) in labels()? {
                if previous.get(&key).is_none() && next.get(&key).is_none() {
                    continue;
                }
                let old = number(&previous, &key)?;
                let new = number(next, &key)?;
                if new > old {
                    add_total(&mut asset_gains, bid, u64::from(new - old))?;
                }
            }
            updates.push(fact(packet));
        } else if packet.command == 10302 {
            if wallet.data.as_ref() != packet.data.as_ref() {
                // An unsolicited full balance update can carry the awards
                // instead of 10305. The independent post-read must still agree.
                if packet.sequence >= after.packets.first().ok_or_else(||invalid("missing post-read"))?.sequence {
                    return Err(invalid("fresh full wallet does not replay original updates"));
                }
                let previous=wallet.data.as_ref().ok_or_else(||invalid("missing wallet baseline"))?;
                let next=data(packet)?;
                for key in ["gold","red_gold"] {
                    if number(next,key)?<number(previous,key)? {
                        return Err(invalid("arena wallet push contains a diamond debit"));
                    }
                }
                for (bid,key) in labels()? {
                    if previous.get(&key).is_none() && next.get(&key).is_none(){continue;}
                    let (old,new)=(number(previous,&key)?,number(next,&key)?);
                    if new>old {add_total(&mut asset_gains,bid,u64::from(new-old))?;}
                }
                wallet=Snapshot::full(packet.sequence,packet.data.clone());
                if wallet.data.is_none(){return Err(invalid("invalid full wallet push"));}
                updates.push(fact(packet));
                continue;
            }
            fresh_wallet = true;
            updates.push(fact(packet));
        } else if matches!(packet.command, 10510 | 10511 | 10512) {
            tickets_spent=tickets_spent.checked_add(bag_update_inner(&mut instances,packet,&mut item_gains,before.free==0)?)
                .ok_or_else(||invalid("ticket debit overflow"))?;
            updates.push(fact(packet));
        }
    }
    if !fresh_wallet || wallet.data.as_ref() != Some(&after.wallet) || instances != after.instances
        || before.bag_evidence["header"] != after.bag_evidence["header"]
    {
        return Err(invalid("fresh assets or observed ordinary bag do not match original history"));
    }
    if before.free==0 {
        if tickets_spent!=1||before.tickets()?.checked_sub(after.tickets()?)!=Some(1) {
            return Err(invalid("exact original arena ticket debit is unconfirmed"));
        }
    }else if tickets_spent!=0 {return Err(invalid("free arena consumed a ticket"));}
    let labels = labels()?;
    for (&bid, &quantity) in rewards {
        let gained = if labels.contains_key(&bid) {
            asset_gains.get(&bid)
        } else {
            item_gains.get(&bid)
        }.copied().unwrap_or(0);
        if gained < quantity {
            return Err(invalid("native arena reward delivery is missing"));
        }
    }
    let mut net = serde_json::Map::new();
    for key in ["gold", "red_gold", "coin", "arena_cent"] {
        net.insert(key.into(), Value::from(i64::from(number(&after.wallet, key)?)
            - i64::from(number(&before.wallet, key)?)));
    }
    Ok(json!({"diamondDebit":0,"walletNet":net,"grossRewards":rewards,
        "observedAssetCredits":asset_gains,"observedItemCredits":item_gains,
        "originalUpdates":updates,"protocolCompleteOrdinaryBag":false}))
}

pub(crate) fn recheck_unacknowledged(before:&Before,plan:&Plan,after:&Before)->Result<Value> {
    if before.had!=after.had {
        return recheck_daily_attack(before,plan,after);
    }
    // A socket reservation can precede the final send guard. Only a fresh,
    // idle, unchanged server record can retire it without recording a fight.
    let objective=|snapshot:&Before|->Result<Value> {
        let mut list=snapshot.packets.iter().filter(|p|p.command==10400)
            .filter_map(|p|p.data.as_ref()).filter_map(|v|v["quest_list"].as_array())
            .flatten().filter(|q|q["id"]==90005);
        let q=list.next().ok_or_else(||invalid("竞技场复核缺少日常任务"))?;
        if list.next().is_some() || !matches!(q["finish"].as_u64(),Some(0|1|2)) {return Err(invalid("竞技场日常任务已变化"));}
        Ok(q.clone())
    };
    if before.role.rid!=after.role.rid || before.role.server_id!=after.role.server_id
        || !before.idle || !after.idle || !before.unlocked || !after.unlocked
        || after.now<before.now.saturating_add(180) || server_day(after.now)!=server_day(before.now)
        || before.now<number(&before.state,"start_time")? || after.now>=number(&after.state,"end_time")?
        || ["start_time","end_time","buy_combat_num","score"].iter().any(|&k|before.state[k]!=after.state[k])
        || (before.free==0 && before.tickets()?==0) || before.free!=after.free || before.tickets()?!=after.tickets()?
        || before.logs!=after.logs || objective(before)?!=objective(after)?
        || ["gold","red_gold"].iter().any(|&k|before.wallet[k]!=after.wallet[k]) {
        return Err(invalid("竞技场未收到应答，次数、战报或余额尚未核实"));
    }
    Ok(json!({"source":"independent_daily_unchanged","checkedAt":after.now,"hadBefore":before.had,
        "hadAfter":after.had,"freeAttemptsUsed":0,"ticketsUsed":0,"grantsReplay":false}))
}

// A new connection cannot supply the missing battle packets. Independently
// match one accepted challenge to a unique server attack and its actual cost.
pub(crate) fn recheck_daily_attack(before:&Before, plan:&Plan, after:&Before)->Result<Value> {
    if before.role.rid!=after.role.rid || before.role.server_id!=after.role.server_id {
        return Err(invalid("竞技场复核：角色或区服不一致"));
    }
    if !before.idle || !after.idle || !before.unlocked || !after.unlocked {
        return Err(invalid("竞技场复核：战斗未结束或功能未解锁"));
    }
    if before.now>after.now || server_day(before.now)!=server_day(after.now) {
        return Err(invalid("竞技场复核：服务器时间倒退或已跨服务日，无法用本次计数确认原挑战"));
    }
    if before.now<number(&before.state,"start_time")? || after.now>=number(&after.state,"end_time")?
        || ["start_time","end_time"].iter().any(|&k|before.state[k]!=after.state[k]) {
        return Err(invalid("竞技场复核：赛季已变化或不在开放时间"));
    }
    if before.state["buy_combat_num"]!=after.state["buy_combat_num"] {
        return Err(invalid("竞技场复核：购买次数变化"));
    }
    if before.had.checked_add(1)!=Some(after.had) || before.free.saturating_sub(1)!=after.free {
        return Err(invalid("竞技场复核：挑战次数或免费次数不符合单场变化"));
    }
    let status=|snapshot:&Before| -> Option<u64> {
        let mut tasks=snapshot.packets.iter().filter(|p|p.command==10400)
            .filter_map(|p|p.data.as_ref()).filter_map(|v|v["quest_list"].as_array())
            .flatten().filter(|q|q["id"]==90005);
        let finish=tasks.next()?["finish"].as_u64()?;
        tasks.next().is_none().then_some(finish)
    };
    // Submitting 90005 pays two tickets and 15 activity. When it takes
    // activity from 85 to 100, the final chest can add exactly 100 diamonds.
    let submitted=status(before)==Some(1) && status(after)==Some(2)
        && number(&before.wallet,"activity")?.checked_add(15)==Some(number(&after.wallet,"activity")?);
    let tickets=before.tickets()?.checked_add(if submitted {2}else{0});
    if tickets.and_then(|t|t.checked_sub(after.tickets().ok()?))!=Some(u64::from(before.free==0)) {
        return Err(invalid("竞技场复核：挑战券消耗不符"));
    }
    let chest=submitted && before.wallet["activity"]==85 && after.wallet["activity"]==100
        && number(&before.wallet,"gold")?.checked_add(100)==Some(number(&after.wallet,"gold")?);
    if before.wallet["red_gold"]!=after.wallet["red_gold"] || (!chest && before.wallet["gold"]!=after.wallet["gold"]) {
        return Err(invalid("竞技场复核：钻石余额变化"));
    }
    let old=before.logs.iter().map(|r|number(r,"replay_id")).collect::<Result<BTreeSet<_>>>()?;
    let mut attacks=Vec::new();
    let mut score=signed(&before.state,"score")?;
    let mut replay_ids=old.clone();
    for row in &after.logs {
        if before.logs.contains(row) {continue;}
        let replay=number(row,"replay_id")?;
        if replay==0 || !replay_ids.insert(replay) || number(row,"time")?<before.now || number(row,"time")?>after.now {
            return Err(invalid("竞技场复核：新增战报的编号或时间不符"));
        }
        match number(row,"type")? {
            1=>attacks.push(row),
            2=>score=score.checked_add(signed(row,"score")?).ok_or_else(||invalid("竞技场防守积分异常"))?,
            _=>return Err(invalid("竞技场复核：未知战报类型")),
        }
    }
    let [log]=attacks.as_slice() else {return Err(invalid("竞技场复核：新增主动挑战战报不唯一"))};
    let replay=number(log,"replay_id")?;
    let outcome=number(log,"ret")?;
    let at=number(log,"time")?;
    if log["type"]!=1 || !matches!(outcome,0|1|2) || replay==0 || old.contains(&replay)
        || number(log,"rid")?!=plan.target.rid || text(log,"srv_id")?!=plan.target.server
        || at<before.now || at>after.now || at-before.now>120
        || score.checked_add(signed(log,"score")?)!=Some(signed(&after.state,"score")?)
    {return Err(invalid("arena recheck: attack, time or score mismatch"));}
    Ok(json!({"nativeAttackLog":log,"won":outcome==1,"hadBefore":before.had,"hadAfter":after.had,
        "freeAttemptsUsed":u32::from(before.free>0),"ticketsUsed":u32::from(before.free==0),
        "actualScoreBefore":before.state["score"],"actualScoreAfter":after.state["score"],
        "source":"independent_daily_attack_log","grantsReplay":false}))
}

#[cfg(test)]
pub(crate) fn check_reconnect_test(before:&Before, plan:&Plan, after:&Before) {
    assert_eq!(recheck_daily_attack(before,plan,after).unwrap()["won"],true);
    let mut wrong=after.clone();
    wrong.logs[0]["rid"]=json!(123456);
    assert!(recheck_daily_attack(before,plan,&wrong).is_err());
    let mut wrong=after.clone();
    wrong.free+=1;
    assert!(recheck_daily_attack(before,plan,&wrong).is_err());
    let mut wrong=after.clone();
    wrong.logs.push(after.logs[0].clone());
    assert!(recheck_daily_attack(before,plan,&wrong).is_err());
    let mut wrong=after.clone();
    wrong.wallet["gold"]=json!(0);
    assert!(recheck_daily_attack(before,plan,&wrong).is_err());
}

pub(crate) fn settle(
    codec: &Codec,
    before: &Before,
    plan: &Plan,
    history: &[Packet],
    after: &Before,
) -> Result<Value> {
    pinned(codec)?;
    bounded(codec, history, Some(before.cursor))?;
    if plan.cursor != before.cursor || plan.role.rid != before.role.rid
        || plan.role.server_id != before.role.server_id || plan.packets.len() != before.packets.len()
        || plan.packets.iter().zip(&before.packets).any(|(a,b)| !same_packet(a,b))
        || before.role.rid != after.role.rid || before.role.server_id != after.role.server_id
        || history.last().map(|packet|packet.sequence) != Some(after.cursor)
        || after.now < before.now || server_day(before.now) != server_day(after.now)
        || number(&before.state,"start_time")? != number(&after.state,"start_time")?
        || number(&before.state,"end_time")? != number(&after.state,"end_time")?
        || before.now < number(&before.state,"start_time")?
        || after.now >= number(&after.state,"end_time")?
        || if before.free>0 {before.free.checked_sub(1)!=Some(after.free)}else{after.free!=0}
        || before.had.checked_add(1) != Some(after.had)
        || number(&before.state,"buy_combat_num")? != number(&after.state,"buy_combat_num")?
        || !before.idle || !after.idle || !before.unlocked || !after.unlocked
        || plan.is_auto > 1 || plan.is_auto == 1 && before.had < 1
    {
        return Err(invalid("arena before/plan/after scope or free counters changed"));
    }
    let replay_plan = before.replay_plan(&plan.options,&plan.evidence())?.ok_or_else(|| invalid("original plan is no longer valid"))?;
    if replay_plan.values() != plan.values() {
        return Err(invalid("plan is not the original selected free challenge"));
    }
    let by_sequence = history.iter().map(|packet|(packet.sequence,packet)).collect::<BTreeMap<_,_>>();
    if after.packets.iter().any(|packet| {
        by_sequence.get(&packet.sequence).is_none_or(|original| !same_packet(original,packet))
    }) {
        return Err(invalid("after read is not part of original receive history"));
    }
    let mut clock=before.now;
    for packet in history {
        let value=data(packet)?;
        if packet.command==10301
            && (number(value,"rid")?!=before.role.rid || text(value,"srv_id")?!=before.role.server_id)
        {
            return Err(invalid("native role changed inside settlement history"));
        }
        if packet.command==1199 {
            let next=number(value,"time")?;
            if next<clock || next>after.now || server_day(next)!=server_day(before.now) {
                return Err(invalid("native clock or server day changed inside settlement history"));
            }
            clock=next;
        }
    }
    let ack=single(history,20203)?;
    if number(data(ack)?,"code")?!=1 {
        return Err(invalid("arena challenge was not accepted"));
    }
    let result_packet=single(history,20210)?;
    let result=data(result_packet)?;
    let outcome=number(result,"result")?;
    let replay=number(result,"replay_id")?;
    if !matches!(outcome,1|2) || replay==0
        || after.history_packet.sequence<=result_packet.sequence
        || before.logs.iter().any(|row|row["replay_id"].as_u64()==Some(u64::from(replay)))
    {
        return Err(invalid("missing fresh independent arena result"));
    }
    let old_replays=before.logs.iter().filter_map(|row|row["replay_id"].as_u64()).collect::<BTreeSet<_>>();
    let new_attacks=after.logs.iter().filter(|row|row["type"]==1 && {
        let replay=row["replay_id"].as_u64().unwrap_or(0);
        if replay==0 { !before.logs.contains(row) } else { !old_replays.contains(&replay) }
    }).collect::<Vec<_>>();
    if new_attacks.len()!=1 {
        return Err(invalid("missing or ambiguous new native attack log"));
    }
    let log=new_attacks[0];
    if number(log,"rid")?!=plan.target.rid || text(log,"srv_id")?!=plan.target.server
        || number(log,"replay_id")?!=replay || (number(log,"ret")?==1)!=(outcome==1)
        || number(log,"time")?<before.now || number(log,"time")?>after.now
        || signed(log,"score")?!=signed(result,"get_score")?
    {
        return Err(invalid("arena result does not match the exact new target attack log"));
    }
    let mut initialization=false;
    let mut generic_result=false;
    for packet in history.iter().filter(|packet|matches!(packet.command,20027|20020|20013|20002|20004|20006)) {
        let value=data(packet)?;
        if number(value,"combat_type")?!=2 {
            return Err(invalid("foreign, replayed or old combat frame"));
        }
        if matches!(packet.command,20027|20020|20013) {
            if !rows(value,"objects")?.iter().any(|object| {
                object["owner_id"].as_u64()==Some(u64::from(before.role.rid))
                    && object["owner_srv_id"].as_str()==Some(before.role.server_id.as_str())
            }) {
                return Err(invalid("native arena initialization has no original role"));
            }
            initialization |= matches!(packet.command,20027|20020);
        }
        if packet.command==20006 {
            if generic_result || number(value,"result")?!=outcome {
                return Err(invalid("contradictory or repeated generic arena result"));
            }
            generic_result=true;
        }
    }
    if plan.is_auto==0 && (!initialization || !generic_result) {
        return Err(invalid("real arena fight lacks native initialization or result"));
    }
    let mut rewards=BTreeMap::new();
    for row in rows(result,"items")? {
        let bid=number(row,"bid")?;
        let quantity=number(row,"num")?;
        if bid==0 || quantity==0 {
            return Err(invalid("invalid native arena reward"));
        }
        add_total(&mut rewards,bid,u64::from(quantity))?;
    }
    let resources=replay_resources(before,after,history,&rewards)?;
    Ok(json!({"command":20203,"values":plan.values(),"result":outcome,"won":outcome==1,
        "freeAttemptsUsed":u32::from(before.free>0),"hadBefore":before.had,"hadAfter":after.had,
        "nativeResult":fact(result_packet),"nativeAttackLog":log,"resources":resources,
        "actualScoreBefore":before.state["score"],"actualScoreAfter":after.state["score"],
        "actualRankBefore":before.state["rank"],"actualRankAfter":after.state["rank"],
        "before":before.evidence(),"plan":plan.evidence(),"after":after.evidence(),
        "history":history.iter().map(fact).collect::<Vec<_>>() }))
}
