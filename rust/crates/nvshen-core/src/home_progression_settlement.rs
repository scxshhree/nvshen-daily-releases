//! Closed quote pages and separate full wallet/bag reads; ACK never establishes settlement.
use super::*;
pub(crate) fn native_snapshot(
    codec: &Codec,
    role: &Role,
    options: &Options,
    packets: &[Packet],
    reads: &[Read],
) -> Result<(Snapshot, u32)> {
    let specs = snapshot_specs(options, packets)?;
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
        if PAGES.contains(&command) {
            let raw = native(codec, selected.get(&command).ok_or_else(bad)?)?;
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
fn monotonic_attrs(old: &Value, new: &Value, rows: &str, key: &str, val: &str) -> Result<()> {
    let before = list(old, rows)?
        .iter()
        .map(|r| Ok((n(r, key)?, n(r, val)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let after = list(new, rows)?
        .iter()
        .map(|r| Ok((n(r, key)?, n(r, val)?)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    if before.keys().collect::<Vec<_>>() != after.keys().collect::<Vec<_>>()
        || before
            .iter()
            .any(|(key, value)| after.get(key).is_none_or(|next| next < value))
    {
        return Err(bad());
    }
    Ok(())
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
    let success = if matches!(ack.command, 29601 | 29622) {
        "flag"
    } else {
        "code"
    };
    if n(reply, success)? != 1 {
        return Err("原操作未接受，保留原尝试，未重发".into());
    }
    if before.role != after.role
        || after.now < before.now
        || crate::spending::server_day(i64::from(before.now)).ok()
            != crate::spending::server_day(i64::from(after.now)).ok()
    {
        return Err(bad());
    }
    let mut expected = before.pages.clone();
    let quote = &plan.quote;
    let config = rules()?;
    match quote.kind.as_str() {
        "suit" => {
            if n(reply, "id")? != quote.id {
                return Err(bad());
            }
            let row = expected.get_mut("26013").ok_or_else(bad)?["list"]
                .as_array_mut()
                .ok_or_else(bad)?
                .iter_mut()
                .find(|r| r["set_id"] == quote.owner)
                .ok_or_else(bad)?;
            if list(row, "collect")?.len()
                < n(&config["home_suits"][quote.id.to_string()], "num")? as usize
                || list(row, "reward")?.iter().any(|r| r["id"] == quote.id)
            {
                return Err(bad());
            }
            row["reward"]
                .as_array_mut()
                .ok_or_else(bad)?
                .push(json!({"id":quote.id}));
            row["reward"]
                .as_array_mut()
                .ok_or_else(bad)?
                .sort_by_key(|r| r["id"].as_u64().unwrap_or(0));
        }
        "home_coin" => {
            let old = before.page(26001)?;
            let new = after.page(26001)?;
            if n(new, "floor")? != n(old, "floor")?
                || n(new, "acc_hook_time")? >= n(old, "acc_hook_time")?
            {
                return Err(bad());
            }
        }
        "visit" => {
            if reply["rid"] != quote.source["rid"]
                || reply["srv_id"] != quote.source["srv_id"]
                || reply["floor"] != quote.source["floor"]
            {
                return Err(bad());
            }
        }
        "badge" => {
            if n(reply, "id")? != quote.id {
                return Err(bad());
            }
            let rows = expected.get_mut("22200").ok_or_else(bad)?["list"]
                .as_array_mut()
                .ok_or_else(bad)?;
            let row = rows
                .iter_mut()
                .find(|r| r["id"] == quote.id)
                .ok_or_else(bad)?;
            let next = list(after.page(22200)?, "list")?
                .iter()
                .find(|r| r["id"] == quote.id)
                .ok_or_else(bad)?;
            let level = n(row, "lev")?;
            let rule = &config["badges"][quote.id.to_string()]["levels"][level.to_string()];
            let total = n(rule, "total")?;
            let exp = n(row, "exp")?
                .checked_add(n(rule, "gain")?)
                .ok_or_else(bad)?;
            if total == 0 {
                return Err(bad());
            }
            monotonic_attrs(row, next, "all_attr", "name", "val")?;
            row["lev"] = json!(level.checked_add(exp / total).ok_or_else(bad)?);
            row["exp"] = json!(exp % total);
            row["all_attr"] = next["all_attr"].clone();
        }
        "treasure" => {
            if n(reply, "id")? != quote.id {
                return Err(bad());
            }
            let rows = expected.get_mut("29604").ok_or_else(bad)?["list"]
                .as_array_mut()
                .ok_or_else(bad)?;
            let row = rows
                .iter_mut()
                .find(|r| r["id"] == quote.id)
                .ok_or_else(bad)?;
            let next = list(after.page(29604)?, "list")?
                .iter()
                .find(|r| r["id"] == quote.id)
                .ok_or_else(bad)?;
            monotonic_attrs(row, next, "attrs", "attr_id", "attr_val")?;
            row["lev"] = json!(n(row, "lev")?.checked_add(1).ok_or_else(bad)?);
            row["attrs"] = next["attrs"].clone();
            let old = before.page(29607)?;
            let new = after.page(29607)?;
            monotonic_attrs(old, new, "attrs", "attr_id", "attr_val")?;
            if n(new, "power")? < n(old, "power")? {
                return Err(bad());
            }
            expected.insert("29607".into(), new.clone());
        }
        "pass" => {
            let old =
                crate::battlepass::State::parse(29620, before.page(29620)?.clone(), pass_rules()?)?;
            let new =
                crate::battlepass::State::parse(29620, after.page(29620)?.clone(), pass_rules()?)?;
            let targets = old.ready(pass_rules()?, u64::from(before.now))?;
            let target = targets
                .iter()
                .find(|t| t.command() == plan.command() && t.values() == &plan.values())
                .ok_or_else(bad)?;
            if !old.confirm_after(
                target,
                &new,
                pass_rules()?,
                u64::from(after.now - before.now),
            )? {
                return Err(bad());
            }
            expected.insert("29620".into(), new.value().clone());
        }
        _ => return Err(bad()),
    }
    if ["suit", "home_coin", "visit"].contains(&quote.kind.as_str()) {
        for command in ["26019", "26020", "26009"] {
            if let Some(new) = after.pages.get(command) {
                expected.insert(command.into(), new.clone());
            }
        }
        if let (Some(old), Some(new)) = (before.pages.get("26001"), after.pages.get("26001")) {
            let a = n(old, "acc_hook_time")?;
            let b = n(new, "acc_hook_time")?;
            if quote.kind != "home_coin" && (b < a || b - a > after.now - before.now + 3) {
                return Err(bad());
            }
            let mut room = old.clone();
            room["acc_hook_time"] = json!(b);
            expected.insert("26001".into(), room);
        }
    }
    if quote.kind == "treasure" {
        if let (Some(old), Some(new)) = (expected.get_mut("29620"), after.pages.get("29620")) {
            let a = n(old, "end_time")?;
            let b = n(new, "end_time")?;
            if b > a || a - b > after.now - before.now + 3 {
                return Err(bad());
            }
            old["end_time"] = json!(b);
        }
    }
    if expected != after.pages {
        return Err("原操作之后的独立完整状态与预期不同，未结清或重发".into());
    }
    let resources = super::resources::prove(codec, before, after, plan, history, reads)?;
    Ok(
        json!({"kind":quote.kind,"id":quote.id,"owner":quote.owner,"command":plan.command(),"resourceProof":resources,"costs":quote.debits,"rewards":resource_rewards(before,after,plan)?,"costByCategory":{},"grantsReplay":false}),
    )
}
