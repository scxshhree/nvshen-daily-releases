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
            if hits.is_empty() || code != 11025 && hits.len() != 1 {
                return Err(bad());
            }
            selected.insert(code, (*hits.last().ok_or_else(bad)?).clone());
        }
        if window
            .iter()
            .any(|p| MUTATIONS.contains(&p.command) || matches!(p.command, 10102 | 10310))
        {
            return Err(bad());
        }
        if PAGES.contains(&command) {
            let value = if command == 11025 {
                partner_groups(
                    codec,
                    &window
                        .iter()
                        .filter(|p| p.command == 11025)
                        .collect::<Vec<_>>(),
                )?
            } else {
                validate_page(
                    command,
                    native(codec, selected.get(&command).ok_or_else(bad)?)?,
                )?
            };
            let key = page_key(command, &value)?;
            if let Some(old) = pages.insert(key, value.clone()) {
                if command == 24200 {
                    same_match(&old, &value)?;
                    if old["count"] != value["count"] {
                        return Err(bad());
                    }
                } else if command == 24204 {
                    if ["start_time", "end_time"]
                        .iter()
                        .any(|key| old[*key] != value[*key])
                    {
                        return Err(bad());
                    }
                } else if old != value {
                    return Err("公會采集期间状态或目标变化".into());
                }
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
            task: options.task,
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

fn rewards(value: &Value, key: &str) -> Result<BTreeMap<u32, u64>> {
    let mut out = BTreeMap::new();
    for row in list(value, key)? {
        let bid = n(row, "bid")?;
        let num = n(row, "num")?;
        if bid == 0 || num == 0 {
            return Err(bad());
        }
        let total = out.entry(bid).or_insert(0u64);
        *total = total.checked_add(u64::from(num)).ok_or_else(bad)?;
    }
    Ok(out)
}
fn combine(total: &mut BTreeMap<u32, u64>, next: BTreeMap<u32, u64>) -> Result<()> {
    for (bid, num) in next {
        let sum = total.entry(bid).or_default();
        *sum = sum.checked_add(num).ok_or_else(bad)?;
    }
    Ok(())
}
fn same_quota(before: &Snapshot, after: &Snapshot) -> Result<()> {
    let a = before.page(21300)?;
    let b = after.page(21300)?;
    for key in ["fid", "max_id", "buff_lev", "buff_end_time", "worship"] {
        if a[key] != b[key] {
            return Err(bad());
        }
    }
    let aa = list(a, "info")?;
    let bb = list(b, "info")?;
    if aa.len() != bb.len()
        || aa
            .iter()
            .zip(bb)
            .any(|(a, b)| a["boss_id"] != b["boss_id"] || b["hp"].as_u64() > a["hp"].as_u64())
    {
        return Err(bad());
    }
    Ok(())
}
fn same_match(a: &Value, b: &Value) -> Result<()> {
    for key in ["g_id", "g_sid"] {
        if a[key] != b[key] {
            return Err(bad());
        }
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
    controls: &[Control],
) -> Result<Value> {
    if before.task != after.task
        || before.role != after.role
        || after.now < before.now
        || floor != before.cursor
        || after.cursor <= floor
        || history.first().is_none_or(|p| p.sequence != floor + 1)
        || history.last().is_none_or(|p| p.sequence != after.cursor)
        || !history
            .iter()
            .any(|p| p.sequence == ack.sequence && p.command == ack.command && p.body == ack.body)
        || !ack_matches(plan, ack.command)
    {
        return Err(bad());
    }
    let mut cursor = floor;
    for p in history {
        if p.sequence != cursor + 1 {
            return Err(bad());
        }
        cursor = p.sequence;
        native(codec, p)?;
        if MUTATIONS.contains(&p.command) && p.command != plan.command() {
            return Err(bad());
        }
    }
    let rejection = history
        .iter()
        .filter(|p| ack_matches(plan, p.command))
        .all(|p| {
            native(codec, p).ok().is_some_and(|v| {
                v[if plan.command() == 24221 {
                    "result"
                } else {
                    "code"
                }] == 0
            })
        });
    if rejection {
        if before.pages != after.pages
            || before.resources != after.resources
            || !controls.is_empty()
        {
            return Err("服务端拒绝后状态或资源发生变化，原尝试待核实".into());
        }
        let mut zero = plan.clone();
        zero.quote.debits.clear();
        zero.total = 0;
        for cost in zero.cost.values_mut() {
            *cost = 0;
        }
        let proof = resources::prove(codec, before, after, &zero, history, reads, BTreeMap::new())?;
        let mut facts = proof.as_object().ok_or_else(bad)?.clone();
        facts.insert("kind".into(), json!(plan.quote.kind));
        facts.insert("task".into(), json!(before.task.key()));
        facts.insert("rejected".into(), json!(true));
        facts.insert("diamondIncome".into(), json!(0));
        facts.insert("nativeAfter".into(), after.evidence());
        facts.insert("grantsReplay".into(), json!(false));
        return Ok(Value::Object(facts));
    }
    let raw = native(codec, ack)?;
    let mut loot = BTreeMap::new();
    let mut result = Value::Null;
    let mut hits = 0u32;
    match plan.quote.kind.as_str() {
        "race_buy" | "race_real_buy" => {
            same_quota(before, after)?;
            if n(raw, "code")? != 1
                || n(raw, "type")? != 1
                || n(before.page(21300)?, "count")? != 0
                || n(after.page(21300)?, "count")? != 1
                || n(after.page(21300)?, "buy_count")? != n(before.page(21300)?, "buy_count")? + 1
                || raw["count"] != after.page(21300)?["count"]
                || raw["buy_count"] != after.page(21300)?["buy_count"]
            {
                return Err(bad());
            }
        }
        "race" => {
            same_quota(before, after)?;
            let a = before.page(21300)?;
            let b = after.page(21300)?;
            if a["buy_count"] != b["buy_count"] || n(b, "count")? > n(a, "count")? {
                return Err(bad());
            }
            let primary = history
                .iter()
                .filter(|p| p.command == 21317)
                .collect::<Vec<_>>();
            let mirrors = history
                .iter()
                .filter(|p| p.command == 21309)
                .collect::<Vec<_>>();
            if primary.len() > plan.quote.frames as usize
                || mirrors.len() > plan.quote.frames as usize
            {
                return Err(bad());
            }
            let mut successes = vec![];
            for p in &primary {
                let v = native(codec, p)?;
                let code = n(v, "code")?;
                if code > 1 {
                    return Err(bad());
                }
                if code == 1 {
                    if n(v, "do_count")? == 0 {
                        return Err(bad());
                    }
                    successes.push(v);
                    combine(&mut loot, rewards(v, "award_list")?)?;
                    hits += 1;
                } else if !list(v, "award_list")?.is_empty() {
                    return Err(bad());
                }
            }
            if primary.is_empty() {
                for p in mirrors {
                    let v = native(codec, p)?;
                    if n(v, "bossid")? != plan.quote.owner || n(v, "all_dps")? == 0 {
                        return Err(bad());
                    }
                    combine(&mut loot, rewards(v, "award_list")?)?;
                    hits += 1;
                }
            } else {
                let mut matched = BTreeSet::new();
                for p in mirrors {
                    let v = native(codec, p)?;
                    if n(v, "bossid")? != plan.quote.owner {
                        return Err(bad());
                    }
                    let i = successes
                        .iter()
                        .enumerate()
                        .find(|(i, s)| {
                            !matched.contains(i)
                                && [
                                    "all_dps",
                                    "best_partner",
                                    "award_list",
                                    "target_role_name",
                                    "hurt_statistics",
                                ]
                                .iter()
                                .all(|k| s[*k] == v[*k])
                        })
                        .map(|(i, _)| i)
                        .ok_or_else(bad)?;
                    matched.insert(i);
                }
            }
            if hits == 0 {
                return Err("公會副本首轮无已确认结算，未重发".into());
            }
        }
        "race_real" => {
            same_quota(before, after)?;
            if n(raw, "code")? != 1
                || n(before.page(21300)?, "count")? == 0
                || n(after.page(21300)?, "count")? > n(before.page(21300)?, "count")?
                || before.page(21300)?["buy_count"] != after.page(21300)?["buy_count"]
                || crate::guildboss::Daily::read(after.page(10400)?)?.value
                    != crate::guildboss::Daily::read(before.page(10400)?)?.value + 1
            {
                return Err(bad());
            }
            battle::verify(codec, &before.role_value()?, plan, ack, history, controls)?;
            let end = history
                .iter()
                .filter(|p| p.command == 21309)
                .collect::<Vec<_>>();
            if end.len() != 1 || n(native(codec, end[0])?, "bossid")? != plan.quote.owner {
                return Err(bad());
            }
            loot = rewards(native(codec, end[0])?, "award_list")?;
            result = json!(1);
        }
        "war_box" => {
            if n(raw, "result")? != 1 {
                return Err(bad());
            }
            let a = before.page(24220)?;
            let b = after.page(24220)?;
            if a["end_time"] != b["end_time"] || a["result"] != b["result"] {
                return Err(bad());
            }
            let old = list(a, "guild_war_box")?
                .iter()
                .find(|row| row["order"] == plan.quote.id)
                .ok_or_else(bad)?;
            let new = list(b, "guild_war_box")?
                .iter()
                .find(|row| row["order"] == plan.quote.id)
                .ok_or_else(bad)?;
            let own = before.role_value()?;
            if old["rid"] != 0 || new["rid"] != own.rid || new["sid"] != own.server_id {
                return Err(bad());
            }
            let bid = n(new, "item_id")?;
            let num = n(new, "item_num")?;
            if bid == 0 || num == 0 {
                return Err(bad());
            }
            loot.insert(bid, u64::from(num));
        }
        "war_fight" => {
            if n(raw, "code")? != 1 {
                return Err(bad());
            }
            let a = before.page(24200)?;
            let b = after.page(24200)?;
            same_match(a, b)?;
            if n(b, "count")? != n(a, "count")? + 1
                || raw["count"] != b["count"]
                || ["start_time", "end_time"]
                    .iter()
                    .any(|key| before.pages["24204"][*key] != after.pages["24204"][*key])
            {
                return Err(bad());
            }
            battle::verify(codec, &before.role_value()?, plan, ack, history, controls)?;
            let special = history
                .iter()
                .filter(|p| p.command == 24203)
                .collect::<Vec<_>>();
            let generic = history
                .iter()
                .filter(|p| p.command == 20006)
                .collect::<Vec<_>>();
            let chosen = special
                .first()
                .copied()
                .or_else(|| generic.first().copied())
                .ok_or_else(bad)?;
            let v = native(codec, chosen)?;
            result = json!(n(v, "result")?);
            loot = rewards(v, "item_rewards")?;
            if let (Some(s), Some(g)) = (special.first(), generic.first()) {
                if rewards(native(codec, s)?, "item_rewards")?
                    != rewards(native(codec, g)?, "item_rewards")?
                {
                    return Err(bad());
                }
            }
            if result == 1 {
                let aa = seats(a)?;
                let bb = seats(b)?;
                let old = aa.get(&plan.quote.id).ok_or_else(bad)?;
                let new = bb.get(&plan.quote.id).ok_or_else(bad)?;
                for key in ["rid", "srv_id", "hp_max"] {
                    if old[key] != new[key] {
                        return Err(bad());
                    }
                }
                if n(new, "hp")?
                    .checked_add(n(&plan.quote.source, "difficulty")?)
                    .is_none_or(|hp| hp > n(old, "hp").unwrap_or(0))
                {
                    return Err(bad());
                }
            }
        }
        _ => return Err(bad()),
    }
    let delivery = resources::prove(codec, before, after, plan, history, reads, loot.clone())?;
    let mut facts = delivery.as_object().ok_or_else(bad)?.clone();
    facts.insert("kind".into(), json!(plan.quote.kind));
    facts.insert("task".into(), json!(before.task.key()));
    facts.insert("result".into(), result);
    facts.insert("settlementHits".into(), json!(hits));
    facts.insert("rewards".into(), json!(loot));
    facts.insert(
        "diamondIncome".into(),
        json!(loot.get(&3).copied().unwrap_or(0)),
    );
    facts.insert("nativeAfter".into(), after.evidence());
    facts.insert("grantsReplay".into(), json!(false));
    Ok(Value::Object(facts))
}
