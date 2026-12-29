//! Closed quote pages and separate full wallet/bag reads; ACK never establishes settlement.
use super::*;
pub(crate) fn native_snapshot(
    codec: &Codec,
    role: &Role,
    options: &Options,
    packets: &[Packet],
    reads: &[Read],
) -> Result<(Snapshot, u32)> {
    let specs = query_specs(options)?;
    if packets.is_empty() || packets.len() > 16384 || reads.len() != specs.len() {
        return Err(bad());
    }
    let mut cursor = packets[0].sequence.checked_sub(1).ok_or_else(bad)?;
    for p in packets {
        if p.sequence != cursor + 1 {
            return Err(bad());
        }
        cursor = p.sequence;
        native(codec, p)?;
    }
    let mut pages = BTreeMap::new();
    let mut selected = BTreeMap::<u16, Packet>::new();
    let mut windows = vec![];
    let mut at = packets[0].sequence - 1;
    let mut signature: Option<u32> = None;
    let mut clock = 0;
    for (read, (command, values)) in reads.iter().zip(specs) {
        if read.command != command
            || read.floor != at
            || read.through <= at
            || read.body != codec.encode(command, &values).map_err(|_| bad())?
        {
            return Err(bad());
        }
        if let Some((index, time)) = outbound(codec, command, &read.wire, &read.body)? {
            if signature.is_some_and(|old| old.checked_add(1) != Some(index))
                || clock > 0 && (time < clock || u64::from(time) >= u64::from(clock) + 9)
            {
                return Err(bad());
            }
            signature = Some(index);
        }
        let window = packets
            .iter()
            .filter(|p| at < p.sequence && p.sequence <= read.through)
            .cloned()
            .collect::<Vec<_>>();
        if window.last().is_none_or(|p| p.sequence != read.through) {
            return Err(bad());
        }
        let required = if command == 10300 {
            vec![10301, 10302]
        } else {
            vec![command]
        };
        for code in required {
            let hits = window
                .iter()
                .filter(|p| p.command == code)
                .collect::<Vec<_>>();
            if hits.len() != 1 {
                return Err(bad());
            }
            selected.insert(code, hits[0].clone());
        }
        if window
            .iter()
            .any(|p| MUTATIONS.contains(&p.command) || matches!(p.command, 10102 | 10310))
        {
            return Err(bad());
        }
        if [13401, 13403, 16660].contains(&command) {
            let raw = native(codec, selected.get(&command).ok_or_else(bad)?)?;
            if command != 16660 && raw["type"] != values["type"] {
                return Err(bad());
            }
            let value = validate_page(command, raw)?;
            let key = page_key(command, &value)?;
            if pages
                .insert(key, value.clone())
                .is_some_and(|old| old != value)
            {
                return Err("商店采集期间报价、货物或限购变化".into());
            }
        }
        if (10500..=10503).contains(&command) {
            windows.push((command, window));
        }
        if command == 1199 {
            let time = n(selected[&1199].data.as_ref().ok_or_else(bad)?, "time")?;
            if time == 0
                || time < clock
                || clock > 0
                    && crate::spending::server_day(i64::from(time)).ok()
                        != crate::spending::server_day(i64::from(clock)).ok()
            {
                return Err(bad());
            }
            clock = time;
        }
        at = read.through;
    }
    if at != cursor {
        return Err(bad());
    }
    let value = |code| {
        selected
            .get(&code)
            .and_then(|p| p.data.as_ref())
            .ok_or_else(bad)
    };
    let observed = value(10301)?;
    if observed["rid"] != role.rid
        || observed["srv_id"] != role.server_id
        || observed["name"] != role.name
    {
        return Err(bad());
    }
    let bag_floor = reads
        .iter()
        .find(|r| r.command == 10500)
        .ok_or_else(bad)?
        .floor;
    let resource_end = reads
        .iter()
        .find(|r| r.command == 10300)
        .ok_or_else(bad)?
        .through;
    if packets.iter().any(|p| {
        bag_floor < p.sequence
            && p.sequence <= resource_end
            && matches!(p.command, 10305 | 10510..=10512)
    }) {
        return Err(bad());
    }
    let resources =
        crate::crossladder::resources::Resources::capture(codec, value(10302)?, &windows)?;
    Ok((
        Snapshot {
            role: observed.clone(),
            now: clock,
            resources,
            pages,
            cursor,
            weekly_count: 0,
        },
        clock,
    ))
}
pub(crate) fn delivered(
    codec: &Codec,
    before: &Snapshot,
    after: &Snapshot,
    plan: &Plan,
    ack: &Packet,
    history: &[Packet],
    floor: u64,
    reads: &[Read],
) -> Result<Value> {
    if floor != before.cursor
        || history.first().is_none_or(|p| p.sequence != floor + 1)
        || history.last().is_none_or(|p| p.sequence != after.cursor)
        || history
            .iter()
            .filter(|p| MUTATIONS.contains(&p.command))
            .count()
            != 1
        || !history
            .iter()
            .any(|p| p.sequence == ack.sequence && p.command == ack.command && p.body == ack.body)
        || ack.command != plan.command()
    {
        return Err(bad());
    }
    let reply = native(codec, ack)?;
    if n(reply, "code")? != 1 {
        return Err("商店购买未接受，原尝试保留".into());
    }
    if before.role != after.role
        || after.now < before.now
        || crate::spending::server_day(i64::from(before.now)).ok()
            != crate::spending::server_day(i64::from(after.now)).ok()
    {
        return Err(bad());
    }
    let q = &plan.quote;
    let mut expected = before.pages.clone();
    match q.kind.as_str() {
        "shelf" => {
            if reply["type"] != q.owner || reply["order"] != q.id || reply["num"] != q.count {
                return Err(bad());
            }
            let page = expected
                .get_mut(&format!("13403:{}", q.owner))
                .ok_or_else(bad)?;
            let row = page["item_list"]
                .as_array_mut()
                .ok_or_else(bad)?
                .iter_mut()
                .find(|r| r["order"] == q.id)
                .ok_or_else(bad)?;
            row["has_buy"] = json!(n(row, "has_buy")?.checked_add(q.count).ok_or_else(bad)?);
        }
        "evt" => {
            if reply["bid"] != q.owner || reply["aim"] != q.id {
                return Err(bad());
            }
            let event = expected.get_mut("16660").ok_or_else(bad)?["holiday_exchanges"]
                .as_array_mut()
                .ok_or_else(bad)?
                .iter_mut()
                .find(|r| r["bid"] == q.owner)
                .ok_or_else(bad)?;
            let row = event["exchange_list"]
                .as_array_mut()
                .ok_or_else(bad)?
                .iter_mut()
                .find(|r| r["aim"] == q.id)
                .ok_or_else(bad)?;
            row["buy_count"] = json!(n(row, "buy_count")?.checked_add(q.count).ok_or_else(bad)?);
            if reply["buy_count"] != row["buy_count"] {
                return Err(bad());
            }
        }
        "mall" => {
            let page = expected
                .get_mut(&format!("13401:{}", q.owner))
                .ok_or_else(bad)?;
            if reply["type"] != q.owner
                || reply["eid"] != q.id
                || reply["is_half"] != page["is_half"]
            {
                return Err(bad());
            }
            let rows = page["item_list"].as_array_mut().ok_or_else(bad)?;
            if q.counter != 0 {
                let current = rows.iter().position(|r| r["item_id"] == q.id);
                if let Some(index) = current {
                    let ext = rows[index]["ext"].as_array_mut().ok_or_else(bad)?;
                    let counter = ext
                        .iter_mut()
                        .find(|r| r["key"] == q.counter)
                        .ok_or_else(bad)?;
                    counter["val"] = json!(n(counter, "val")?.checked_add(1).ok_or_else(bad)?);
                } else {
                    rows.push(json!({"item_id":q.id,"ext":[{"key":q.counter,"val":1}]}));
                }
                let counter = rows.iter().find(|r| r["item_id"] == q.id).ok_or_else(bad)?["ext"]
                    .as_array()
                    .ok_or_else(bad)?
                    .iter()
                    .find(|r| r["key"] == q.counter)
                    .ok_or_else(bad)?;
                if reply["ext"] != json!([counter]) {
                    return Err(bad());
                }
            } else if reply["ext"] != json!([]) {
                return Err(bad());
            }
        }
        _ => return Err(bad()),
    }
    if expected != after.pages {
        return Err("商店独立限购或报价未吻合".into());
    }
    let facts = resources::prove(codec, before, after, plan, history, reads)?;
    Ok(
        json!({"resources":facts,"costByCategory":plan.cost,"diamondSpent":plan.total,"diamondIncome":plan.diamond_income()?,"quote":q,"purchase":true,"paymentVerified":true,"grantsReplay":false}),
    )
}
