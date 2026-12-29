//! Original five-room filters, name normalization, strongest saved lineup policy.
use super::*;
pub(crate) fn name_matches(actual: &str, wanted: &str, exact: bool) -> bool {
    let a = normalized(actual);
    let b = normalized(wanted);
    if exact {
        a == b
    } else {
        a.contains(&b)
    }
}
fn normalized(s: &str) -> String {
    let s = s.trim();
    #[cfg(windows)]
    {
        #[link(name = "normaliz")]
        unsafe extern "system" {
            fn NormalizeString(
                form: i32,
                src: *const u16,
                len: i32,
                dst: *mut u16,
                cap: i32,
            ) -> i32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LCMapStringEx(
                locale: *const u16,
                flags: u32,
                src: *const u16,
                len: i32,
                dst: *mut u16,
                cap: i32,
                version: *const core::ffi::c_void,
                reserved: *mut core::ffi::c_void,
                sort: isize,
            ) -> i32;
        }
        let src = s.encode_utf16().collect::<Vec<_>>();
        if !src.is_empty() {
            let length = unsafe {
                NormalizeString(5, src.as_ptr(), src.len() as i32, std::ptr::null_mut(), 0)
            };
            if length > 0 {
                let mut dst = vec![0u16; length as usize];
                let got = unsafe {
                    NormalizeString(5, src.as_ptr(), src.len() as i32, dst.as_mut_ptr(), length)
                };
                if got > 0 {
                    dst.truncate(got as usize);
                    let locale = "zh-CN\0".encode_utf16().collect::<Vec<_>>();
                    let size = unsafe {
                        LCMapStringEx(
                            locale.as_ptr(),
                            0x02000000,
                            dst.as_ptr(),
                            dst.len() as i32,
                            std::ptr::null_mut(),
                            0,
                            std::ptr::null(),
                            std::ptr::null_mut(),
                            0,
                        )
                    };
                    if size > 0 {
                        let mut simple = vec![0u16; size as usize];
                        if unsafe {
                            LCMapStringEx(
                                locale.as_ptr(),
                                0x02000000,
                                dst.as_ptr(),
                                dst.len() as i32,
                                simple.as_mut_ptr(),
                                size,
                                std::ptr::null(),
                                std::ptr::null_mut(),
                                0,
                            )
                        } > 0
                        {
                            return String::from_utf16_lossy(&simple)
                                .trim_matches('\0')
                                .trim()
                                .to_owned();
                        }
                    }
                    return String::from_utf16_lossy(&dst).trim().to_owned();
                }
            }
        }
    }
    s.chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            c if ('\u{ff01}'..='\u{ff5e}').contains(&c) => {
                char::from_u32(c as u32 - 0xfee0).unwrap_or(c)
            }
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_owned()
}
pub(crate) fn capacity(ft: u32) -> Result<u32> {
    match ft {
        1..=6 => Ok(5),
        11..=16 => Ok(6),
        0 => Ok(5),
        _ => Err(bad()),
    }
}
pub(crate) fn formation(v: &Value) -> Result<()> {
    if n(v, "type")? != 30 {
        return Err(bad());
    }
    let size = capacity(n(v, "formation_type")?)?;
    let mut ids = BTreeSet::new();
    let mut positions = BTreeSet::new();
    for r in list(v, "pos_info")? {
        let id = n(r, "id")?;
        let pos = n(r, "pos")?;
        if id == 0 || pos == 0 || pos > size || !ids.insert(id) || !positions.insert(pos) {
            return Err(bad());
        }
    }
    n(v, "hallows_id")?;
    Ok(())
}
pub(crate) fn planned_formation(
    saved: &Value,
    roster: Option<&Value>,
    optimize: bool,
) -> Result<Option<Value>> {
    formation(saved)?;
    if !optimize && !list(saved, "pos_info")?.is_empty() {
        return Ok(None);
    }
    let roster = roster.ok_or_else(bad)?;
    let mut rows = list(roster, "partners")?.clone();
    let mut ids = BTreeSet::new();
    for row in &rows {
        for key in ["partner_id", "bid", "power", "star", "lev"] {
            n(row, key)?;
        }
        if n(row, "partner_id")? == 0 || n(row, "bid")? == 0 || !ids.insert(n(row, "partner_id")?) {
            return Err(bad());
        }
    }
    rows.sort_by_key(|r| {
        if optimize {
            (
                std::cmp::Reverse(n(r, "power").unwrap_or(0)),
                std::cmp::Reverse(n(r, "star").unwrap_or(0)),
                std::cmp::Reverse(n(r, "lev").unwrap_or(0)),
                n(r, "partner_id").unwrap_or(0),
            )
        } else {
            (
                std::cmp::Reverse(n(r, "star").unwrap_or(0)),
                std::cmp::Reverse(n(r, "power").unwrap_or(0)),
                std::cmp::Reverse(n(r, "lev").unwrap_or(0)),
                u32::MAX
                    - r.get("sort_order")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(0),
            )
        }
    });
    let mut ft = n(saved, "formation_type")?;
    if optimize && capacity(ft)? != 6 {
        ft = 11;
    }
    if ft == 0 {
        ft = 1;
    }
    let size = capacity(ft)?;
    let mut bids = BTreeSet::new();
    let selected = rows
        .iter()
        .filter(|r| {
            !optimize
                || n(r, "power").is_ok_and(|n| n > 0)
                    && r.get("end_time").and_then(Value::as_u64).unwrap_or(0) == 0
        })
        .filter(|r| bids.insert(n(r, "bid").unwrap_or(0)))
        .take(size as usize)
        .map(|r| n(r, "partner_id"))
        .collect::<Result<Vec<_>>>()?;
    if selected.is_empty() {
        return Err(bad());
    }
    let mut used = BTreeSet::new();
    let mut placed = BTreeSet::new();
    let mut result = vec![];
    if optimize {
        for row in list(saved, "pos_info")? {
            let (id, pos) = (n(row, "id")?, n(row, "pos")?);
            if selected.contains(&id)
                && (1..=size).contains(&pos)
                && used.insert(id)
                && placed.insert(pos)
            {
                result.push(json!({"pos":pos,"id":id}));
            }
        }
    }
    for id in selected {
        if !used.contains(&id) {
            let pos = (1..=size).find(|p| !placed.contains(p)).ok_or_else(bad)?;
            placed.insert(pos);
            used.insert(id);
            result.push(json!({"pos":pos,"id":id}));
        }
    }
    result.sort_by_key(|r| n(r, "pos").unwrap_or(u32::MAX));
    let plan =
        json!({"type":30,"formation_type":ft,"pos_info":result,"hallows_id":saved["hallows_id"]});
    if &plan == saved {
        Ok(None)
    } else {
        Ok(Some(plan))
    }
}
pub(crate) fn protected(
    target: &Value,
    accounts: Option<&Value>,
    roles: Option<&Value>,
    white: Option<&Value>,
) -> Result<bool> {
    let rid = n(target, "rid")?;
    if rid == 0 {
        return Ok(false);
    }
    let name = target["name"].as_str().ok_or_else(bad)?;
    let mut owned = vec![];
    if let Some(accounts) = accounts {
        let rows = accounts
            .as_array()
            .or_else(|| accounts.get("accounts").and_then(Value::as_array))
            .ok_or_else(bad)?;
        for row in rows {
            if let Some(roles) = row.get("roles").and_then(Value::as_array) {
                owned.extend(roles.iter());
            }
            if let Some(role) = row.get("primary_role").filter(|v| !v.is_null()) {
                owned.push(role);
            }
        }
    }
    if let Some(roles) = roles {
        for row in roles.as_object().ok_or_else(bad)?.values() {
            if let Some(rows) = row.get("roles").and_then(Value::as_array) {
                owned.extend(rows.iter());
            }
        }
    }
    if owned.is_empty() {
        return Err("宝石保护名单缺少已保存本人角色".into());
    }
    for role in owned {
        if role.get("rid").and_then(Value::as_u64) == Some(u64::from(rid))
            || role
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|v| name_matches(v, name, true))
        {
            return Ok(true);
        }
    }
    if let Some(white) = white {
        if white
            .get("enabled")
            .map_or(Some(true), Value::as_bool)
            .ok_or_else(bad)?
        {
            for key in ["names", "name_keywords"] {
                for value in white
                    .get(key)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let value = value.as_str().ok_or_else(bad)?;
                    if !value.is_empty() && name_matches(name, value, key == "names") {
                        return Ok(true);
                    }
                }
            }
            for value in white
                .get("rids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let id = value
                    .as_u64()
                    .or_else(|| value.get("rid").and_then(Value::as_u64))
                    .or_else(|| value.get(0).and_then(Value::as_u64))
                    .ok_or_else(bad)?;
                if id == u64::from(rid) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
pub(crate) fn tier(t: &Value) -> Result<u32> {
    Ok(match n(t, "hole_id")? {
        1 => 3,
        2..=4 => 2,
        5..=16 => 1,
        _ => return Err(bad()),
    })
}
pub(crate) fn allowed(
    o: &Options,
    own_power: u32,
    t: &Value,
    losses: &BTreeSet<(u32, u32, u32)>,
) -> Result<bool> {
    target(t)?;
    if !o.target(t)? {
        return Ok(false);
    }
    let rid = n(t, "rid")?;
    if losses.contains(&(rid, n(t, "page_id")?, n(t, "hole_id")?)) {
        return Ok(false);
    }
    let level = tier(t)?;
    if !o.assassinate && !o.tiers.is_empty() && !o.tiers.contains(&level) {
        return Ok(false);
    }
    if let Some(c) = &o.care {
        if !o.assassinate {
            if !list(c, "tiers")?.contains(&json!(level)) {
                return Ok(false);
            }
            let power = n(t, "power")?;
            let max = c["max_power"].as_u64().ok_or_else(bad)?;
            let percent = n(c, "power_percent")?;
            if max > 0 && u64::from(power) > max
                || percent > 0 && u64::from(power) * 100 > u64::from(own_power) * u64::from(percent)
            {
                return Ok(false);
            }
        }
        for key in ["white_names", "white_rids"] {
            if list(c, key)?.iter().any(|v| {
                if key == "white_names" {
                    v.as_str()
                        .is_some_and(|s| name_matches(t["name"].as_str().unwrap_or(""), s, true))
                } else {
                    v == &json!(rid)
                }
            }) {
                return Ok(false);
            }
        }
        if rid > 0 {
            if !o.assassinate && c["allow_players"] != true {
                return Ok(false);
            }
            if n(t, "left_time")? == 0 || n(t, "occupy_begin_time")? == 0 {
                return Ok(false);
            }
            if !o.assassinate
                && (n(t, "left_time")? < n(c, "min_left_min")? * 60
                    || n(t, "left_time")? > n(c, "max_left_min")? * 60)
            {
                return Ok(false);
            }
            if !o.assassinate && c["policy"] == "only_blacklist" && !black(c, t)? {
                return Ok(false);
            }
        }
    }
    Ok(!o.assassinate || rid > 0 && n(t, "left_time")? > 0 && n(t, "occupy_begin_time")? > 0)
}
fn black(c: &Value, t: &Value) -> Result<bool> {
    Ok(list(c, "black_rids")?.contains(&t["rid"])
        || list(c, "black_names")?.iter().any(|n| {
            n.as_str()
                .is_some_and(|n| name_matches(t["name"].as_str().unwrap_or(""), n, true))
        }))
}
pub(crate) fn ordered(o: &Options, rows: &[Value]) -> Result<Vec<Value>> {
    let mut out = rows.to_vec();
    if let Some(c) = &o.care {
        if o.assassinate {
            out.sort_by_key(|r| (n(r, "page_id").unwrap_or(0), n(r, "hole_id").unwrap_or(0)));
        } else {
            for r in &out {
                amounts(list(r, "income")?)?;
            }
            out.sort_by_key(|r| {
                let tiers = list(c, "tiers").ok();
                let priority = tiers
                    .and_then(|t| t.iter().position(|v| v == &json!(tier(r).unwrap_or(0))))
                    .unwrap_or(99);
                let rid = n(r, "rid").unwrap_or(0);
                let value = if c["sort_by"] == "income" {
                    list(r, "income")
                        .and_then(|rows| amounts(rows))
                        .ok()
                        .and_then(|m| m.get(&42).copied())
                        .unwrap_or(0)
                } else {
                    u64::from(n(r, "power").unwrap_or(0))
                };
                (
                    u8::from(!(c["policy"] == "prefer_blacklist" && black(c, r).unwrap_or(false))),
                    priority,
                    u8::from(c["empty_first"] == true && rid > 0),
                    u8::from(c["players_first"] == true && rid == 0),
                    std::cmp::Reverse(value),
                    n(r, "page_id").unwrap_or(0),
                    n(r, "hole_id").unwrap_or(0),
                )
            });
        }
        out.truncate(1);
    }
    Ok(out)
}
pub(crate) fn amounts(rows: &[Value]) -> Result<BTreeMap<u32, u64>> {
    let mut out = BTreeMap::new();
    for row in rows {
        let id = n(row, "item_id")?;
        let count = u64::from(n(row, "num")?);
        if id == 0 || out.insert(id, count).is_some() {
            return Err(bad());
        }
    }
    Ok(out)
}
