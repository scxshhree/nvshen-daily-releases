//! Continuous original resource replay, including transient debits and credits.
use super::*;
use crate::pyramid::Bag;
pub(crate) fn prove(
    codec: &Codec,
    before: &Snapshot,
    after: &Snapshot,
    plan: &Plan,
    history: &[Packet],
    reads: &[Read],
) -> Result<Value> {
    let mut rewards = BTreeMap::<u32, u64>::new();
    for (bid, amount) in &plan.quote.awards {
        rewards.insert(
            *bid,
            amount
                .checked_mul(u64::from(plan.quote.count))
                .ok_or_else(bad)?,
        );
    }
    let expected_debits = BTreeMap::from([(plan.currency, u64::from(plan.amount))]);
    let allowed = expected_debits.keys().copied().collect::<BTreeSet<_>>();
    for (command, bag) in &before.resources.bags {
        let next = after.resources.bags.get(command).ok_or_else(bad)?;
        if bag.volume != next.volume || bag.open_times != next.open_times {
            return Err(bad());
        }
        for (id, row) in &bag.items {
            if let Some(new) = next.items.get(id) {
                let mut expected = row.clone();
                expected["quantity"] = new["quantity"].clone();
                if &expected != new {
                    return Err(bad());
                }
            } else if !allowed.contains(&n(row, "base_id")?) {
                return Err(bad());
            }
        }
    }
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
                let labels = crate::pyramid::Rules::asset_labels()?;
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
                    } else if !allowed.contains(&n(row, "base_id")?) {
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
                    let row = current
                        .bags
                        .get_mut(&command)
                        .ok_or_else(bad)?
                        .items
                        .remove(&id)
                        .ok_or_else(bad)?;
                    if !allowed.contains(&n(&row, "base_id")?) {
                        return Err(bad());
                    }
                }
            }
            _ => {}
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
                if *sum > expected_debits.get(&bid).copied().unwrap_or(0) {
                    return Err("商店完整历史出现额外扣款，未用最终退款抵销".into());
                }
            } else if b > a {
                let sum = credits.entry(bid).or_default();
                *sum = sum.checked_add(b - a).ok_or_else(bad)?;
                if *sum > rewards.get(&bid).copied().unwrap_or(0) {
                    return Err("商店购买完整历史有额外收入，未归入本次奖励".into());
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
        .collect::<BTreeSet<_>>()
    {
        let actual = (
            debits.get(&bid).copied().unwrap_or(0),
            credits.get(&bid).copied().unwrap_or(0),
        );
        let debit = expected_debits.get(&bid).copied().unwrap_or(0);
        let credit = rewards.get(&bid).copied().unwrap_or(0);
        if actual != (debit, credit)
            && !(debit > 0
                && credit > 0
                && actual == (debit.saturating_sub(credit), credit.saturating_sub(debit)))
        {
            return Err(bad());
        }
    }
    Ok(
        json!({"before":before.resources,"after":after.resources,"grossDebits":debits,"grossCredits":credits,"allLootVerified":true,"paymentVerified":true,"costByCategory":plan.cost,"purchase":true,"diamondSpent":plan.total,"grantsReplay":false}),
    )
}
