//! Exact original seven-chain order. No paid track, new fight or resource purchase.
use super::*;
fn claim(command: u16, values: Value, rewards: BTreeMap<u32, u64>) -> Plan {
    Plan::Claim {
        command,
        values,
        rewards,
    }
}
fn rows<'a>(
    v: &'a Value,
    key: &str,
    id: &str,
    flag: Option<(&str, u32)>,
) -> Result<BTreeMap<u32, &'a Value>> {
    let mut out = BTreeMap::new();
    for r in list(v, key)? {
        let n = n(r, id)?;
        if n == 0
            || out.insert(n, r).is_some()
            || flag.is_some_and(|(f, max)| super::n(r, f).map_or(true, |n| n > max))
        {
            return Err(bad());
        }
    }
    Ok(out)
}
pub(crate) fn formation(v: &Value, roster: &Value) -> Result<()> {
    if v["type"] != 33 {
        return Err(bad());
    }
    let size = match n(v, "formation_type")? {
        1..=6 => 5,
        11..=16 => 6,
        _ => return Err(bad()),
    };
    let heroes = rows(roster, "partners", "partner_id", None)?;
    let mut ids = BTreeSet::new();
    let mut pos = BTreeSet::new();
    let mut bids = BTreeSet::new();
    for r in list(v, "pos_info")? {
        let id = n(r, "id")?;
        let p = n(r, "pos")?;
        let h = heroes.get(&id).ok_or_else(bad)?;
        if p == 0
            || p > size
            || !ids.insert(id)
            || !pos.insert(p)
            || n(h, "bid")? == 0
            || !bids.insert(n(h, "bid")?)
            || n(h, "power")? == 0
        {
            return Err(bad());
        }
    }
    if ids.is_empty() {
        return Err("假面舞會需要现有专属阵容，请先在游戏保存".into());
    }
    n(v, "hallows_id")?;
    Ok(())
}
pub(crate) fn select(b: &Snapshot) -> Result<Option<Plan>> {
    match b.phase {
        0 => {
            for (id, r) in rows(b.value(25200)?, "chapter_info", "id", None)? {
                for (award, r) in rows(r, "award_info", "id", Some(("flag", 2)))? {
                    if r["flag"] == 1 {
                        return Ok(Some(claim(
                            25215,
                            json!({"id":id,"award_id":award}),
                            pairs(
                                &rules()?["heaven"][id.to_string()]["awards"][award.to_string()]
                                    ["reward"],
                            )?,
                        )));
                    }
                }
            }
            Ok(None)
        }
        1 => {
            for (lev, r) in rows(b.value(24900)?, "lev_reward", "lev", Some(("flag", 2)))? {
                if r["flag"] == 1 {
                    return Ok(Some(claim(
                        24915,
                        json!({"lev":lev}),
                        pairs(&rules()?["elite"][lev.to_string()]["award"])?,
                    )));
                }
            }
            order(b.value(24952)?, 24953, false)
        }
        2 => order(b.value(28616)?, 28617, true),
        3 => {
            let v = b.value(24220)?;
            if n(v, "status")? > 1 || n(v, "result")? > 1 {
                return Err(bad());
            }
            let boxes = rows(v, "guild_war_box", "order", None)?;
            if v["status"] != 1
                || n(v, "end_time")? <= b.now
                || boxes
                    .values()
                    .any(|r| r["rid"] == b.role["rid"] && r["sid"] == b.role["srv_id"])
            {
                return Ok(None);
            }
            for (order, r) in boxes {
                if r["rid"] == 0 {
                    return Ok(Some(claim(24221, json!({"order":order}), BTreeMap::new())));
                }
            }
            Ok(None)
        }
        4 => {
            for (id, r) in rows(b.value(26500)?, "sprite_hatchs", "id", Some(("state", 2)))? {
                if r["state"] == 2 {
                    return Ok(Some(claim(26506, json!({"id":id}), BTreeMap::new())));
                }
            }
            Ok(None)
        }
        5 => {
            for kind in [5, 1, 2, 3, 4] {
                let v = b.pages.get(&format!("23903:{kind}")).ok_or_else(bad)?;
                if v["type"] != kind || n(v, "status")? > 1 {
                    return Err(bad());
                }
                let id = n(v, "id")?;
                if v["status"] != 1 || list(v, "rewarded")?.iter().any(|r| r["id"] == id) {
                    continue;
                }
                let r = rules()?["endless"][kind.to_string()]
                    .as_array()
                    .ok_or_else(bad)?
                    .iter()
                    .find(|r| r["id"] == id)
                    .ok_or_else(bad)?;
                if n(r, "limit_id")? <= n(v, "max_id")? {
                    return Ok(Some(claim(
                        23904,
                        json!({"id":id,"type":kind}),
                        pairs(&r["items"])?,
                    )));
                }
            }
            Ok(None)
        }
        6 => {
            let v = b.value(13300)?;
            let friends = list(v, "friend_list")?;
            let mut seen = BTreeSet::new();
            for r in friends {
                if n(r, "rid")? == 0
                    || r["srv_id"].as_str().is_none_or(|s| s.is_empty())
                    || !seen.insert((n(r, "rid")?, r["srv_id"].as_str().unwrap()))
                    || n(r, "is_present")? > 2
                    || n(r, "is_draw")? > 2
                {
                    return Err(bad());
                }
            }
            for (mode, count, field, eligible) in [
                (0, "present_count", "is_present", 0),
                (1, "draw_count", "is_draw", 1),
            ] {
                let max = n(v, count)?;
                let selected = friends
                    .iter()
                    .filter(|r| r[field] == eligible)
                    .take(max as usize)
                    .map(|r| json!({"rid":r["rid"],"srv_id":r["srv_id"]}))
                    .collect::<Vec<_>>();
                if !selected.is_empty() {
                    return Ok(Some(claim(
                        13317,
                        json!({"code":mode,"list":selected}),
                        BTreeMap::new(),
                    )));
                }
            }
            Ok(None)
        }
        _ => Err(bad()),
    }
}
fn order(v: &Value, command: u16, planes: bool) -> Result<Option<Plan>> {
    let period = n(v, "period")?;
    if period == 0 {
        return Err(bad());
    }
    let available = rows(v, "list", "id", Some(("award_status", 1)))?;
    for id in 1..=n(v, "lev")? {
        if available.get(&id).is_none_or(|r| r["award_status"] == 0) {
            let reward = if planes {
                &rules()?["planes"][period.to_string()][id.to_string()]["reward"]
            } else {
                &rules()?["eliteOrder"][period.to_string()][id.to_string()]
            };
            return Ok(Some(claim(command, json!({"id":id}), pairs(reward)?)));
        }
    }
    Ok(None)
}
pub(crate) fn confirmed(
    b: &Snapshot,
    a: &Snapshot,
    p: &Plan,
    ack: &Value,
) -> Result<BTreeMap<u32, u64>> {
    let Plan::Claim {
        command,
        values,
        rewards,
    } = p
    else {
        return Err(bad());
    };
    let key = match command {
        24953 | 28617 => "flag",
        24221 | 26506 => "result",
        _ => "code",
    };
    if ack[key] != 1 {
        return Err(bad());
    }
    let mut expected = b.pages.clone();
    for k in ["1199", "10301", "10302", "10500", "10501", "10502", "10503"] {
        expected.remove(k);
    }
    let mut actual = a.pages.clone();
    for k in ["1199", "10301", "10302", "10500", "10501", "10502", "10503"] {
        actual.remove(k);
    }
    let mut result = rewards.clone();
    match command {
        25215 => {
            if ack["id"] != values["id"] {
                return Err(bad());
            }
            let rows = expected.get_mut("25200").ok_or_else(bad)?["chapter_info"]
                .as_array_mut()
                .ok_or_else(bad)?;
            let chapter = rows
                .iter_mut()
                .find(|r| r["id"] == values["id"])
                .ok_or_else(bad)?;
            let r = chapter["award_info"]
                .as_array_mut()
                .ok_or_else(bad)?
                .iter_mut()
                .find(|r| r["id"] == values["award_id"])
                .ok_or_else(bad)?;
            r["flag"] = json!(2);
        }
        24915 => {
            let r = expected.get_mut("24900").ok_or_else(bad)?["lev_reward"]
                .as_array_mut()
                .ok_or_else(bad)?
                .iter_mut()
                .find(|r| r["lev"] == values["lev"])
                .ok_or_else(bad)?;
            r["flag"] = json!(2);
            if !list(ack, "lev_reward")?
                .iter()
                .any(|r| r["lev"] == values["lev"] && r["flag"] == 2)
            {
                return Err(bad());
            }
        }
        24953 | 28617 => {
            let k = if *command == 24953 { "24952" } else { "28616" };
            let v = expected.get_mut(k).ok_or_else(bad)?;
            let rows = v["list"].as_array_mut().ok_or_else(bad)?;
            if let Some(r) = rows.iter_mut().find(|r| r["id"] == values["id"]) {
                r["award_status"] = json!(1);
            } else {
                let r = a.value(if *command == 24953 { 24952 } else { 28616 })?["list"]
                    .as_array()
                    .ok_or_else(bad)?
                    .iter()
                    .find(|r| r["id"] == values["id"] && r["award_status"] == 1)
                    .ok_or_else(bad)?;
                rows.push(r.clone());
            }
            v["end_time"] =
                a.value(if *command == 24953 { 24952 } else { 28616 })?["end_time"].clone();
        }
        24221 => {
            let boxes = &actual["24220"]["guild_war_box"];
            let row = boxes
                .as_array()
                .ok_or_else(bad)?
                .iter()
                .find(|r| r["order"] == values["order"])
                .ok_or_else(bad)?;
            if row["rid"] != b.role["rid"]
                || row["sid"] != b.role["srv_id"]
                || n(row, "item_id")? == 0
                || n(row, "item_num")? == 0
            {
                return Err(bad());
            }
            result.insert(n(row, "item_id")?, u64::from(n(row, "item_num")?));
            let selected = expected.get_mut("24220").ok_or_else(bad)?["guild_war_box"]
                .as_array_mut()
                .ok_or_else(bad)?
                .iter_mut()
                .find(|r| r["order"] == values["order"])
                .ok_or_else(bad)?;
            *selected = row.clone();
        }
        26506 => {
            if ack["id"] != values["id"] {
                return Err(bad());
            }
            for row in list(ack, "awards")? {
                let id = n(row, "item_bid")?;
                let amount = n(row, "item_num")?;
                if id == 0 || amount == 0 || result.insert(id, u64::from(amount)).is_some() {
                    return Err(bad());
                }
            }
            if result.is_empty() {
                return Err(bad());
            }
            let row = expected.get_mut("26500").ok_or_else(bad)?["sprite_hatchs"]
                .as_array_mut()
                .ok_or_else(bad)?
                .iter_mut()
                .find(|r| r["id"] == values["id"])
                .ok_or_else(bad)?;
            let next = a.value(26500)?["sprite_hatchs"]
                .as_array()
                .ok_or_else(bad)?
                .iter()
                .find(|r| r["id"] == values["id"] && r["state"] == 0)
                .ok_or_else(bad)?;
            *row = next.clone();
        }
        23904 => {
            if ack["type"] != values["type"] {
                return Err(bad());
            }
            let key = format!("23903:{}", values["type"]);
            let old = expected.get_mut(&key).ok_or_else(bad)?;
            let after = actual.get(&key).ok_or_else(bad)?;
            if !list(after, "rewarded")?
                .iter()
                .any(|r| r["id"] == values["id"])
                || list(old, "rewarded")?
                    .iter()
                    .any(|r| r["id"] == values["id"])
            {
                return Err(bad());
            }
            for key in ["id", "status", "rewarded"] {
                old[key] = after[key].clone();
            }
        }
        13317 => {
            let mode = n(values, "code")?;
            if ack["type"] != mode {
                return Err(bad());
            }
            let field = if mode == 0 { "is_present" } else { "is_draw" };
            let count = if mode == 0 {
                "present_count"
            } else {
                "draw_count"
            };
            let selected = list(values, "list")?;
            let acknowledged = list(ack, "list")?;
            if selected.len() != acknowledged.len() {
                return Err(bad());
            }
            let mut seen = BTreeSet::new();
            for r in acknowledged {
                let key = (n(r, "rid")?, r["srv_id"].as_str().ok_or_else(bad)?);
                if !seen.insert(key)
                    || !selected
                        .iter()
                        .any(|s| s["rid"] == r["rid"] && s["srv_id"] == r["srv_id"])
                {
                    return Err(bad());
                }
            }
            for selected in selected {
                let after = list(a.value(13300)?, "friend_list")?
                    .iter()
                    .find(|r| r["rid"] == selected["rid"] && r["srv_id"] == selected["srv_id"])
                    .ok_or_else(bad)?;
                let target = n(after, field)?;
                let final_flag = |f: u32| if mode == 0 { f == 1 } else { f == 0 || f == 2 };
                if !final_flag(target)
                    || !acknowledged.iter().any(|r| {
                        r["rid"] == selected["rid"]
                            && r["srv_id"] == selected["srv_id"]
                            && n(r, field).is_ok_and(final_flag)
                    })
                {
                    return Err(bad());
                }
                let row = expected.get_mut("13300").ok_or_else(bad)?["friend_list"]
                    .as_array_mut()
                    .ok_or_else(bad)?
                    .iter_mut()
                    .find(|r| r["rid"] == selected["rid"] && r["srv_id"] == selected["srv_id"])
                    .ok_or_else(bad)?;
                row[field] = json!(target);
            }
            expected.get_mut("13300").unwrap()[count] = json!(n(b.value(13300)?, count)?
                .checked_sub(list(values, "list")?.len() as u32)
                .ok_or_else(bad)?);
        }
        _ => return Err(bad()),
    }
    if expected != actual {
        return Err(bad());
    }
    Ok(result)
}
