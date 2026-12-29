//! The new type30 battle only, ready then native skip; no initiating-request replay.
use super::*;
use std::{collections::VecDeque, time::Duration};
use tokio::time::Instant;
pub(crate) struct Battle {
    floor: u64,
    own: String,
    target: String,
    rid: u32,
    enemy: u32,
    server: String,
    initialized: bool,
    ready: Option<u16>,
    skipped: bool,
    tokens: BTreeSet<(u16, u64)>,
    pub(crate) controls: VecDeque<(u16, Value, u64)>,
    pub(crate) end: Instant,
    pub(crate) progress: Instant,
    pub(crate) settlement: Option<Packet>,
}
impl Battle {
    pub(crate) fn challenge(
        plan: &Plan,
        role: &Role,
        _: Task,
        floor: u64,
        at: Instant,
        wait: u32,
    ) -> Result<Self> {
        let Plan::Challenge { target, .. } = plan else {
            return Err(bad());
        };
        Self::new(target, role, floor, at, wait)
    }
    pub(crate) fn resumed(
        plan: &Plan,
        role: &Role,
        _: Task,
        p: &Packet,
        at: Instant,
        wait: u32,
    ) -> Result<Self> {
        let Plan::Resume {
            target,
            status_floor,
            resume_sequence,
            ..
        } = plan
        else {
            return Err(bad());
        };
        if p.command != 20013 || p.sequence != *resume_sequence || p.sequence <= *status_floor {
            return Err(bad());
        }
        let mut out = Self::new(target, role, *status_floor, at, wait)?;
        out.observe(Codec::bundled().map_err(|_| bad())?, p, at)?;
        Ok(out)
    }
    fn new(t: &Value, role: &Role, floor: u64, at: Instant, wait: u32) -> Result<Self> {
        target(t)?;
        Ok(Self {
            floor,
            own: role.name.clone(),
            target: t["name"].as_str().ok_or_else(bad)?.into(),
            rid: role.rid,
            enemy: n(t, "rid")?,
            server: role.server_id.clone(),
            initialized: false,
            ready: None,
            skipped: false,
            tokens: BTreeSet::new(),
            controls: VecDeque::new(),
            end: at + Duration::from_secs(u64::from(wait.min(20))),
            progress: at,
            settlement: None,
        })
    }
    pub(crate) fn live(&self, at: Instant) -> Result<()> {
        if self.settlement.is_none() && at >= self.end {
            return Err(bad());
        }
        Ok(())
    }
    pub(crate) fn observe(&mut self, codec: &Codec, p: &Packet, at: Instant) -> Result<()> {
        if p.sequence <= self.floor {
            return Err(bad());
        }
        let v = native(codec, p)?;
        if self.settlement.is_some() {
            return if matches!(p.command, 20027 | 20020 | 20013 | 20002 | 20006) {
                Err(bad())
            } else {
                Ok(())
            };
        }
        if matches!(p.command, 20001 | 20028 | 20062) {
            if self.ready != Some(p.command) || n(v, "code")? != 1 {
                return Err(bad());
            }
            self.ready = None;
            self.progress = at;
            return Ok(());
        }
        if !matches!(p.command, 20027 | 20020 | 20013 | 20002 | 20006) {
            return Ok(());
        }
        self.live(at)?;
        if v["combat_type"] != 30 {
            return Err(bad());
        }
        let command = match p.command {
            20027 | 20020 | 20013 => {
                if self.initialized
                    || v["actor_role_name"] != self.own
                    || self.enemy > 0 && v["target_role_name"] != self.target
                {
                    return Err(bad());
                }
                let objects = list(v, "objects")?;
                if !objects.iter().any(|o| {
                    o["owner_id"] == self.rid && o["owner_srv_id"] == self.server && o["group"] == 1
                }) || self.enemy > 0
                    && !objects
                        .iter()
                        .any(|o| o["owner_id"] == self.enemy && o["group"] == 2)
                {
                    return Err(bad());
                }
                self.initialized = true;
                Some(if p.command == 20013 { 20028 } else { 20001 })
            }
            20002 => {
                if !self.initialized || self.ready.is_some() || self.skipped {
                    return Err(bad());
                }
                self.skipped = true;
                Some(20062)
            }
            20006 => {
                if !self.initialized || self.ready.is_some() || n(v, "result")? > 2 {
                    return Err(bad());
                }
                self.settlement = Some(p.clone());
                None
            }
            _ => None,
        };
        self.progress = at;
        if let Some(c) = command {
            if !self.tokens.insert((c, p.sequence)) {
                return Err(bad());
            }
            self.ready = Some(c);
            self.controls.push_back((c, json!({}), p.sequence));
        }
        Ok(())
    }
    pub(crate) fn begin_probe(&mut self) -> Result<u32> {
        Err(bad())
    }
    pub(crate) fn resume_probe(
        &mut self,
        _: &Codec,
        _: &[Packet],
        _: u32,
        _: Instant,
    ) -> Result<()> {
        Err(bad())
    }
}
pub(crate) fn verify_transcript(
    codec: &Codec,
    role: &Role,
    task: Task,
    plan: &Plan,
    resume: Option<&Packet>,
    ack: Option<&Packet>,
    history: &[Packet],
    reads: &[Read],
    controls: &[Control],
) -> Result<()> {
    if !plan.battle() {
        return if controls.is_empty() && reads.is_empty() {
            Ok(())
        } else {
            Err(bad())
        };
    }
    if !reads.is_empty() {
        return Err(bad());
    }
    let at = Instant::now();
    let (mut b, floor) = if let Some(p) = resume {
        (Battle::resumed(plan, role, task, p, at, 20)?, p.sequence)
    } else {
        let p = ack.ok_or_else(bad)?;
        (
            Battle::challenge(plan, role, task, p.sequence, at, 20)?,
            p.sequence,
        )
    };
    let mut required = BTreeSet::new();
    for p in history.iter().filter(|p| p.sequence > floor) {
        b.observe(codec, p, at)?;
        while let Some((c, v, token)) = b.controls.pop_front() {
            required.insert((c, token, codec.encode(c, &v).map_err(|_| bad())?));
        }
    }
    if let Some(p) = resume {
        required.insert((
            20028,
            p.sequence,
            codec.encode(20028, &json!({})).map_err(|_| bad())?,
        ));
    }
    let mut actual = BTreeSet::new();
    for c in controls {
        if c.token > c.floor
            || crate::usegift::outbound(codec, c.command, &c.wire, &c.body).is_err()
            || !actual.insert((c.command, c.token, c.body.clone()))
        {
            return Err(bad());
        }
    }
    if actual != required || b.settlement.is_none() {
        return Err(bad());
    }
    Ok(())
}
fn equal_except(a: &Value, b: &Value, keys: &[&str]) -> Result<bool> {
    let mut expected = a.clone();
    for key in keys {
        expected[*key] = b[*key].clone();
    }
    Ok(&expected == b)
}
fn logs(v: &Value) -> Result<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    for row in list(v, "log_list")? {
        let key = serde_json::to_string(&json!([
            row["name"],
            row["type"],
            row["ret"],
            row["replay_id"],
            row["time"]
        ]))
        .map_err(|_| bad())?;
        for k in ["type", "ret", "replay_id", "time"] {
            n(row, k)?;
        }
        row["name"].as_str().ok_or_else(bad)?;
        targets::amounts(list(row, "loss")?)?;
        if out.insert(key, row.clone()).is_some() {
            return Err(bad());
        }
    }
    Ok(out)
}
pub(crate) fn settled(
    codec: &Codec,
    before: &Snapshot,
    after: &Snapshot,
    plan: &Plan,
    ack: Option<&Packet>,
    history: &[Packet],
    reads: &[Read],
) -> Result<Value> {
    if before.role != after.role
        || after.now < before.now
        || crate::spending::server_day(i64::from(before.now)).ok()
            != crate::spending::server_day(i64::from(after.now)).ok()
        || before.state["end_time"] != after.state["end_time"]
        || after.global["is_in_combat"] != 0
    {
        return Err(bad());
    }
    if !matches!(plan, Plan::Resume { .. }) {
        let a = ack.ok_or_else(bad)?;
        if a.command != plan.command(Task::Gem)
            || n(native(codec, a)?, "code")? != 1
            || history.iter().filter(|p| p.command == a.command).count() != 1
        {
            return Err(bad());
        }
    }
    let mut rewards = BTreeMap::new();
    let mut verdict = None;
    match plan {
        Plan::Buy => {
            let a = native(codec, ack.ok_or_else(bad)?)?;
            if available(&after.state)?
                != available(&before.state)?.checked_add(1).ok_or_else(bad)?
                || n(&after.state, "rob_buy_cnt")? != n(&before.state, "rob_buy_cnt")? + 1
                || a["rob_cnt"] != after.state["rob_cnt"]
                || a["buy_rob_cnt"] != after.state["rob_buy_cnt"]
                || !equal_except(&before.state, &after.state, &["rob_cnt", "rob_buy_cnt"])?
                || before.form != after.form
            {
                return Err(bad());
            }
        }
        Plan::Formation { values } => {
            if before.state != after.state
                || &after.form != values
                || native(codec, ack.ok_or_else(bad)?)?["type"] != 30
            {
                return Err(bad());
            }
        }
        Plan::Abandon { .. } => {
            if owned(&after.state)? != (0, 0)
                || !equal_except(
                    &before.state,
                    &after.state,
                    &["occupy_page_id", "occupy_hole_id", "occupy_time"],
                )?
                || before.form != after.form
            {
                return Err(bad());
            }
            let held = before.held.as_ref().ok_or_else(bad)?;
            let percent = if before.state["privilege"] == 1 {
                100
            } else {
                25
            };
            for (id, num) in targets::amounts(list(held, "income")?)? {
                let value = num.checked_mul(percent).ok_or_else(bad)? / 100;
                if value > 0 {
                    rewards.insert(id, value);
                }
            }
        }
        Plan::Challenge { target, rob_type }
        | Plan::Resume {
            target, rob_type, ..
        } => {
            let results = history
                .iter()
                .filter(|p| p.command == 20006)
                .collect::<Vec<_>>();
            if results.len() != 1 {
                return Err(bad());
            }
            let result = native(codec, results[0])?;
            if result["combat_type"] != 30 || n(result, "result")? > 2 {
                return Err(bad());
            }
            let win = n(result, "result")? == 1;
            verdict = Some(n(result, "result")?);
            for row in list(result, "item_rewards")? {
                let id = n(row, "bid")?;
                let sum = rewards.entry(id).or_insert(0u64);
                *sum = sum.checked_add(u64::from(n(row, "num")?)).ok_or_else(bad)?;
            }
            if available(&after.state)?
                != if matches!(plan, Plan::Resume { .. }) {
                    available(&before.state)?
                } else {
                    available(&before.state)?.checked_sub(1).ok_or_else(bad)?
                }
                || before.form != after.form
                || !equal_except(
                    &before.state,
                    &after.state,
                    &[
                        "rob_cnt",
                        "rob_free_cnt",
                        "occupy_page_id",
                        "occupy_hole_id",
                        "occupy_time",
                    ],
                )?
            {
                return Err(bad());
            }
            if !win {
                if owned(&before.state)? != owned(&after.state)? || !rewards.is_empty() {
                    return Err(bad());
                }
            } else if *rob_type == 2 {
                if n(target, "rid")? > 0 {
                    let tier = targets::tier(target)?;
                    let pct = match tier {
                        3 => 40,
                        2 => 20,
                        _ => 10,
                    };
                    let gain = targets::amounts(list(target, "income")?)?
                        .get(&42)
                        .copied()
                        .unwrap_or(0)
                        .checked_mul(pct)
                        .ok_or_else(bad)?
                        / 100;
                    let bonus = match tier {
                        3 => 100,
                        2 => 50,
                        _ => 20,
                    };
                    if rewards != BTreeMap::from([(42, gain.checked_add(bonus).ok_or_else(bad)?)]) {
                        return Err(bad());
                    }
                }
                if owned(&after.state)? != location(target, false)?
                    || after.target.as_ref().is_none_or(|t| {
                        t["rid"] != before.role["rid"] || t["name"] != before.role["name"]
                    })
                {
                    return Err(bad());
                }
                if n(target, "rid")? == 0 {
                    let expected = match targets::tier(target)? {
                        3 => 100,
                        2 => 50,
                        _ => 20,
                    };
                    if rewards != BTreeMap::from([(42, expected)]) {
                        return Err(bad());
                    }
                }
            } else {
                let pct = match targets::tier(target)? {
                    3 => 40,
                    2 => 20,
                    _ => 10,
                };
                let amount = targets::amounts(list(target, "income")?)?
                    .get(&42)
                    .copied()
                    .unwrap_or(0)
                    .checked_mul(pct)
                    .ok_or_else(bad)?
                    / 100;
                if rewards != BTreeMap::from([(42, amount)]) {
                    return Err(bad());
                }
                if owned(&before.state)? != owned(&after.state)? {
                    return Err(bad());
                }
                let old = logs(&before.logs)?;
                let new = logs(&after.logs)?;
                let actions = new
                    .iter()
                    .filter(|(key, row)| {
                        !old.contains_key(*key) && matches!(n(row, "type"), Ok(1 | 2))
                    })
                    .map(|(_, row)| row)
                    .collect::<Vec<_>>();
                if actions.len() != 1
                    || actions[0]["name"] != target["name"]
                    || actions[0]["type"] != 1
                    || actions[0]["ret"] != 1
                    || n(actions[0], "replay_id")? == 0
                    || targets::amounts(list(actions[0], "loss")?)? != rewards
                {
                    return Err(bad());
                }
            }
        }
    }
    let delivery = resources::prove(codec, before, after, rewards, plan.cost(), history, reads)?;
    Ok(
        json!({"plan":plan,"before":before,"after":after,"result":verdict,"delivery":delivery,"allNativeEffectsConfirmed":true,"grantsReplay":false}),
    )
}
pub(crate) fn rejected(
    codec: &Codec,
    before: &Snapshot,
    after: &Snapshot,
    plan: &Plan,
    ack: &Packet,
    history: &[Packet],
    reads: &[Read],
) -> Result<Value> {
    if ack.command != plan.command(Task::Gem)
        || native(codec, ack)?["code"] != 0
        || before.role != after.role
        || before.state != after.state
        || before.form != after.form
        || history
            .iter()
            .any(|p| matches!(p.command, 20027 | 20020 | 20013 | 20006))
    {
        return Err(bad());
    }
    let delivery = resources::prove_unchanged(codec, before, after, history, reads)?;
    Ok(json!({"delivery":delivery,"explicitRejected":true,"grantsReplay":false}))
}
