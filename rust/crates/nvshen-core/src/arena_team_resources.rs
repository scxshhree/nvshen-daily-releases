//! Continuous original resource replay, including transient debits and credits.
use super::*;
use crate::pyramid::Bag;
// Rules::bundled validates only compile-time include_str data (69 x 10 loot
// pools plus this fixed mapping). Resource replay used to rebuild those pools
// before and after every packet and again on every stored-record reread.
// Retain only the fully validated immutable labels. Wallets, bags, packets,
// SQLite rows, live owners and all physical/source/clock checks are untouched.
fn asset_labels() -> Result<&'static BTreeMap<u32, String>> {
    static LABELS: std::sync::OnceLock<Result<BTreeMap<u32, String>>> = std::sync::OnceLock::new();
    LABELS
        .get_or_init(|| crate::pyramid::Rules::bundled().map(|rules| rules.asset_labels))
        .as_ref()
        .map_err(Clone::clone)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Resources {
    pub(crate) wallet: Value,
    pub(crate) bags: BTreeMap<u16, Bag>,
}
impl Resources {
    pub(crate) fn capture(
        codec: &Codec,
        wallet: &Value,
        windows: &[(u16, Vec<Packet>)],
    ) -> Result<Self> {
        if !crate::login::gateway::valid_assets(wallet) {
            return Err(bad());
        }
        let mut bags = BTreeMap::new();
        for (command, packets) in windows {
            let selected = packets
                .iter()
                .filter(|p| {
                    p.command == *command
                        || *command == 10500 && p.command == 10504
                        || *command == 10501 && p.command == 10505
                })
                .cloned()
                .collect::<Vec<_>>();
            if bags
                .insert(*command, Bag::observe(codec, *command, &selected)?)
                .is_some()
            {
                return Err(bad());
            }
        }
        if bags.keys().copied().collect::<Vec<_>>() != [10500, 10501, 10502, 10503] {
            return Err(bad());
        }
        let out = Self {
            wallet: wallet.clone(),
            bags,
        };
        out.balances()?;
        Ok(out)
    }
    pub(crate) fn balances(&self) -> Result<BTreeMap<u32, u64>> {
        let mut out = BTreeMap::<u32, u64>::new();
        for bag in self.bags.values() {
            for row in bag.items.values() {
                let value = out.entry(n(row, "base_id")?).or_default();
                *value = value
                    .checked_add(u64::from(n(row, "quantity")?))
                    .ok_or_else(bad)?;
            }
        }
        for (&bid, label) in asset_labels()? {
            if let Some(raw) = self.wallet.get(label) {
                if out.insert(bid, raw.as_u64().ok_or_else(bad)?).is_some() {
                    return Err(bad());
                }
            }
        }
        Ok(out)
    }
    pub(crate) fn total(&self, bid: u32) -> Result<u64> {
        Ok(self.balances()?.get(&bid).copied().unwrap_or(0))
    }
    pub(crate) fn main_tickets(&self) -> Result<u64> {
        self.bag_tickets(10500)
    }
    fn bag_tickets(&self, command: u16) -> Result<u64> {
        self.bags
            .get(&command)
            .ok_or_else(bad)?
            .items
            .values()
            .filter(|row| row["base_id"] == DUMMY_TICKET)
            .try_fold(0u64, |sum, row| {
                sum.checked_add(u64::from(n(row, "quantity")?))
                    .ok_or_else(bad)
            })
    }
    pub(crate) fn contains_instance(&self, id: u32, bid: u32) -> bool {
        self.bags.values().any(|b| {
            b.items
                .get(&id)
                .is_some_and(|v| n(v, "base_id").ok() == Some(bid))
        })
    }
    fn same_instances(&self, next: &Self, allowed: &BTreeSet<u32>) -> Result<()> {
        for (command, bag) in &self.bags {
            let new = next.bags.get(command).ok_or_else(bad)?;
            if bag.volume != new.volume || bag.open_times != new.open_times {
                return Err(bad());
            }
            for (id, old) in &bag.items {
                let bid = n(old, "base_id")?;
                if let Some(row) = new.items.get(id) {
                    let mut expected = old.clone();
                    expected["quantity"] = row["quantity"].clone();
                    if &expected != row {
                        return Err(bad());
                    }
                } else if !allowed.contains(&bid) {
                    return Err(bad());
                }
            }
        }
        Ok(())
    }
}
pub(crate) fn prove(
    codec: &Codec,
    before: &Snapshot,
    after: &Snapshot,
    plan: &Plan,
    history: &[Packet],
    reads: &[Read],
) -> Result<Value> {
    prove_expected(codec, before, after, Some(plan), history, reads)
}
pub(crate) fn prove_unchanged(
    codec: &Codec,
    before: &Snapshot,
    after: &Snapshot,
    history: &[Packet],
    reads: &[Read],
) -> Result<Value> {
    prove_expected(codec, before, after, None, history, reads)
}
fn prove_expected(
    codec: &Codec,
    before: &Snapshot,
    after: &Snapshot,
    plan: Option<&Plan>,
    history: &[Packet],
    reads: &[Read],
) -> Result<Value> {
    let rewards = plan
        .map(|p| p.reward_for(before.task))
        .transpose()?
        .unwrap_or_default();
    let debit = plan.map_or(0, Plan::debit);
    let allowed = BTreeSet::from([DUMMY_TICKET]);
    before
        .resources
        .same_instances(&after.resources, &allowed)?;
    let mut current = before.resources.clone();
    let mut debits = BTreeMap::<u32, u64>::new();
    let mut credits = BTreeMap::<u32, u64>::new();
    let mut consumed = BTreeSet::new();
    let mut cursor = before.cursor;
    for packet in history {
        if packet.sequence != cursor + 1 {
            return Err(bad());
        }
        cursor = packet.sequence;
        let value = native(codec, packet)?;
        if matches!(packet.command, 10102 | 10310 | 10350 | 10351) {
            return Err(bad());
        }
        let old = current.balances()?;
        let other_tickets = [10501, 10502, 10503]
            .into_iter()
            .map(|command| Ok((command, current.bag_tickets(command)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        match packet.command {
            10301 => {
                if value != &after.role {
                    return Err(bad());
                }
            }
            10302 => {
                current.wallet = value.clone();
            }
            10305 => {
                let labels = asset_labels()?;
                let mut ids = BTreeSet::new();
                for row in list(value, "assets")? {
                    let label = n(row, "label")?;
                    if !ids.insert(label) {
                        return Err(bad());
                    }
                    let key = labels.get(&label).ok_or_else(bad)?;
                    current.wallet[key] = json!(n(row, "val")?);
                }
            }
            10500..=10503 => {
                let command = packet.command;
                let window = reads
                    .iter()
                    .filter(|r| {
                        r.command == command
                            && r.floor < packet.sequence
                            && packet.sequence <= r.through
                    })
                    .collect::<Vec<_>>();
                if window.len() > 1 {
                    return Err(bad());
                }
                let mut packets = vec![packet.clone()];
                if let Some(read) = window.first() {
                    for p in history.iter().filter(|p| {
                        packet.sequence < p.sequence
                            && p.sequence <= read.through
                            && matches!((command, p.command), (10500, 10504) | (10501, 10505))
                    }) {
                        if !consumed.insert(p.sequence) {
                            return Err(bad());
                        }
                        packets.push(p.clone());
                    }
                }
                let bag = Bag::observe(codec, command, &packets)?;
                let old = current.bags.get(&command).ok_or_else(bad)?;
                if bag.volume != old.volume || bag.open_times != old.open_times {
                    return Err(bad());
                }
                for (id, row) in &old.items {
                    if let Some(new) = bag.items.get(id) {
                        let mut expected = row.clone();
                        expected["quantity"] = new["quantity"].clone();
                        if &expected != new {
                            return Err(bad());
                        }
                    } else if n(row, "base_id")? != DUMMY_TICKET {
                        return Err(bad());
                    }
                }
                current.bags.insert(command, bag);
            }
            10504 | 10505 => {
                if !consumed.contains(&packet.sequence) {
                    return Err(bad());
                }
            }
            10510 | 10512 => {
                let mut keys = BTreeSet::new();
                for row in list(value, "item_list")? {
                    let command = match n(row, "storage")? {
                        1 => 10500,
                        3 => 10501,
                        4 => 10502,
                        5 => 10503,
                        _ => return Err(bad()),
                    };
                    let id = n(row, "id")?;
                    if id == 0 || !keys.insert((command, id)) {
                        return Err(bad());
                    }
                    let fields = &codec.schema.recv[&command.to_string()]
                        .iter()
                        .find(|f| f.name == "item_list")
                        .ok_or_else(bad)?
                        .fields;
                    let mut projected = serde_json::Map::new();
                    for field in fields {
                        projected.insert(
                            field.name.clone(),
                            row.get(&field.name).ok_or_else(bad)?.clone(),
                        );
                    }
                    for (key, v) in row.as_object().ok_or_else(bad)? {
                        if key == "storage" || projected.contains_key(key) {
                            continue;
                        }
                        if !matches!(key.as_str(), "gemstones" | "holy_eqm_attr")
                            || v.as_array().is_none_or(|a| !a.is_empty())
                        {
                            return Err(bad());
                        }
                    }
                    let projected = Value::Object(projected);
                    let bag = current.bags.get_mut(&command).ok_or_else(bad)?;
                    if let Some(old) = bag.items.get(&id) {
                        let mut expected = old.clone();
                        expected["quantity"] = projected["quantity"].clone();
                        if expected != projected {
                            return Err(bad());
                        }
                    }
                    bag.items.insert(id, projected);
                }
            }
            10511 => {
                let mut keys = BTreeSet::new();
                for row in list(value, "item_list")? {
                    let command = match n(row, "storage")? {
                        1 => 10500,
                        3 => 10501,
                        4 => 10502,
                        5 => 10503,
                        _ => return Err(bad()),
                    };
                    let id = n(row, "id")?;
                    if !keys.insert((command, id)) {
                        return Err(bad());
                    }
                    let old = current
                        .bags
                        .get_mut(&command)
                        .ok_or_else(bad)?
                        .items
                        .remove(&id)
                        .ok_or_else(bad)?;
                    if n(&old, "base_id")? != DUMMY_TICKET {
                        return Err(bad());
                    }
                }
            }
            _ => {}
        }
        for (command, total) in other_tickets {
            if current.bag_tickets(command)? != total {
                return Err("组队竞技挑战券仅使用原普通背包，未混入其它仓库".into());
            }
        }
        let next = current.balances()?;
        for bid in old
            .keys()
            .chain(next.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            let (a, b) = (
                old.get(&bid).copied().unwrap_or(0),
                next.get(&bid).copied().unwrap_or(0),
            );
            if b < a {
                let sum = debits.entry(bid).or_default();
                *sum = sum.checked_add(a - b).ok_or_else(bad)?;
                if bid != DUMMY_TICKET || *sum > debit {
                    return Err("组队竞技完整历史有额外消耗，未用最终净值结清".into());
                }
            } else if b > a {
                let sum = credits.entry(bid).or_default();
                *sum = sum.checked_add(b - a).ok_or_else(bad)?;
                if *sum > rewards.get(&bid).copied().unwrap_or(0) {
                    return Err("组队竞技完整历史有额外收入，未归入本次奖励".into());
                }
            }
        }
    }
    if cursor != after.cursor || current != after.resources {
        return Err(bad());
    }
    let initial = before.resources.balances()?;
    let final_balances = after.resources.balances()?;
    for bid in initial
        .keys()
        .chain(final_balances.keys())
        .copied()
        .chain(rewards.keys().copied())
        .chain([DUMMY_TICKET])
        .collect::<BTreeSet<_>>()
    {
        if debits.get(&bid).copied().unwrap_or(0) != if bid == DUMMY_TICKET { debit } else { 0 }
            || credits.get(&bid).copied().unwrap_or(0) != rewards.get(&bid).copied().unwrap_or(0)
        {
            return Err(bad());
        }
    }
    Ok(
        json!({"before":before.resources,"after":after.resources,"ticketDebit":debit,"grossDebits":debits,"grossCredits":credits,"allLootVerified":true,"grantsReplay":false}),
    )
}
