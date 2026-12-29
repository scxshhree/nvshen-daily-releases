//! Current battle transcript; the journal authorizes no later challenge or replay.
use super::*;
use std::{collections::VecDeque, time::Duration};
use tokio::time::Instant;
pub(crate) struct Battle {
    task: Task,
    plan: Plan,
    own: String,
    rid: u32,
    server: String,
    pub(crate) floor: u64,
    pub(crate) target: String,
    pub(crate) round: u32,
    pub(crate) last_skill: Option<u32>,
    initialized: bool,
    pending_ready: Option<u16>,
    skills: BTreeSet<u32>,
    tokens: BTreeSet<(u16, u64)>,
    pub(crate) controls: VecDeque<(u16, Value, u64)>,
    pub(crate) end: Instant,
    pub(crate) progress: Instant,
    pub(crate) settlement: Option<Packet>,
    probed: BTreeSet<u32>,
    resume: bool,
    speed_sent: bool,
}
impl Battle {
    pub(crate) fn challenge(
        plan: &Plan,
        role: &Role,
        task: Task,
        floor: u64,
        at: Instant,
        wait: u32,
    ) -> Result<Self> {
        if !matches!(plan, Plan::Challenge { .. }) {
            return Err(bad());
        }
        Self::new(plan, role, task, floor, at, wait, false)
    }
    pub(crate) fn resumed(
        _: &Plan,
        _: &Role,
        _: Task,
        _: &Packet,
        _: Instant,
        _: u32,
    ) -> Result<Self> {
        Err(bad())
    }
    fn new(
        plan: &Plan,
        role: &Role,
        task: Task,
        floor: u64,
        at: Instant,
        wait: u32,
        resume: bool,
    ) -> Result<Self> {
        if role.rid == 0 || role.name.is_empty() || !(1..=600).contains(&wait) {
            return Err(bad());
        }
        Ok(Self {
            task,
            plan: plan.clone(),
            own: role.name.clone(),
            rid: role.rid,
            server: role.server_id.clone(),
            floor,
            target: String::new(),
            round: 0,
            last_skill: None,
            initialized: false,
            pending_ready: None,
            skills: BTreeSet::new(),
            tokens: BTreeSet::new(),
            controls: VecDeque::new(),
            end: at + Duration::from_secs(u64::from(wait)),
            progress: at,
            settlement: None,
            probed: BTreeSet::new(),
            resume,
            speed_sent: false,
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
            return if matches!(
                p.command,
                20027 | 20020 | 20013 | 20002 | 20004 | 20006 | 28802
            ) {
                Err(bad())
            } else {
                Ok(())
            };
        }
        if matches!(p.command, 20001 | 20028) {
            if self.pending_ready != Some(p.command) || n(v, "code")? != 1 {
                return Err(bad());
            }
            self.pending_ready = None;
            self.progress = at;
            return Ok(());
        }
        if p.command == 28802 {
            if !self.initialized
                || self.pending_ready.is_some()
                || v["target_role_name"] != self.target
            {
                return Err(bad());
            }
            self.settlement = Some(p.clone());
            return Ok(());
        }
        if !matches!(
            p.command,
            20027 | 20020 | 20013 | 20002 | 20004 | 20006 | 10957
        ) {
            return Ok(());
        }
        if at >= self.end {
            return Err(bad());
        }
        if p.command == 10957 {
            self.controls.push_back((
                10958,
                json!({"combat_msg":format!("[fight_type:{}]",self.task.combat())}),
                p.sequence,
            ));
            return Ok(());
        }
        if n(v, "combat_type")? != self.task.combat() {
            return Err(bad());
        }
        let control = match p.command {
            20027 | 20020 | 20013 => {
                if v["actor_role_name"] != self.own || self.initialized && !self.resume {
                    return Err(bad());
                }
                let target = v["target_role_name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(bad)?;
                if !self.target.is_empty() && self.target != target {
                    return Err(bad());
                }
                self.target = target.into();
                let objects = list(v, "objects")?;
                if !objects.iter().any(|o| {
                    o["owner_id"] == self.rid && o["owner_srv_id"] == self.server && o["group"] == 1
                }) {
                    return Err(bad());
                }
                self.initialized = true;
                self.round = if p.command == 20013 {
                    n(v, "action_count")?
                } else {
                    0
                };
                if self.round > 50 {
                    return Err(bad());
                }
                self.resume = false;
                let command = if p.command == 20013 { 20028 } else { 20001 };
                self.pending_ready = Some(command);
                Some(command)
            }
            20002 => {
                let round = n(v, "action_count")?;
                if !self.initialized
                    || self.pending_ready.is_some()
                    || round <= self.round
                    || round > 51
                {
                    return Err(bad());
                }
                self.round = round;
                if !self.speed_sent {
                    self.speed_sent = true;
                    self.controls
                        .push_back((20022, json!({"speed":3}), p.sequence));
                }
                Some(20019)
            }
            20004 => {
                if !self.initialized
                    || self.pending_ready.is_some()
                    || n(v, "action_count")? != self.round
                    || self.round == 0
                    || self.round > 50
                    || !self.skills.insert(self.round)
                {
                    return Err(bad());
                }
                self.last_skill = Some(self.round);
                Some(20005)
            }
            20006 => {
                if !self.initialized
                    || self.pending_ready.is_some()
                    || n(v, "result")? > 2
                    || v["target_role_name"] != self.target
                {
                    return Err(bad());
                }
                None
            }
            _ => None,
        };
        self.progress = at;
        if let Some(command) = control {
            if !self.tokens.insert((command, p.sequence)) {
                return Err(bad());
            }
            self.controls.push_back((command, json!({}), p.sequence));
        }
        Ok(())
    }
    pub(crate) fn begin_probe(&mut self) -> Result<u32> {
        let round = self.last_skill.ok_or_else(bad)?;
        if !self.probed.insert(round) {
            return Err(bad());
        }
        Ok(round)
    }
    pub(crate) fn resume_probe(
        &mut self,
        codec: &Codec,
        packets: &[Packet],
        round: u32,
        at: Instant,
    ) -> Result<()> {
        let status = packets
            .iter()
            .filter(|p| p.command == 20060)
            .collect::<Vec<_>>();
        if status.len() != 1
            || native(codec, status[0])? != &json!({"combat_type":self.task.combat(),"type":1})
        {
            return Err(bad());
        }
        let frames = packets
            .iter()
            .filter(|p| p.command == 20013)
            .collect::<Vec<_>>();
        if frames.len() > 1 {
            return Err(bad());
        }
        if let Some(p) = frames.first() {
            if n(native(codec, p)?, "action_count")? != round {
                return Err(bad());
            }
            self.resume = true;
            self.observe(codec, p, at)?;
        } else {
            for p in packets.iter().filter(|p| p.command == 20002) {
                self.observe(codec, p, at)?;
            }
            self.progress = at;
        }
        Ok(())
    }
}
pub(crate) fn verify_transcript(
    codec: &Codec,
    role: &Role,
    task: Task,
    plan: &Plan,
    _resume: Option<&Packet>,
    ack: Option<&Packet>,
    history: &[Packet],
    reads: &[Read],
    controls: &[Control],
) -> Result<()> {
    if !plan.battle() {
        return if reads.is_empty() && controls.is_empty() {
            Ok(())
        } else {
            Err(bad())
        };
    }
    let at = Instant::now();
    let a = ack.ok_or_else(bad)?;
    let mut b = Battle::challenge(plan, role, task, a.sequence, at, 90)?;
    let mut previous = a.sequence;
    for read in reads {
        if read.command != 20060
            || read.values != json!({"combat_type":41})
            || read.body != codec.encode(20060, &read.values).map_err(|_| bad())?
            || read.floor < previous
            || read.through <= read.floor
            || crate::usegift::outbound(codec, 20060, &read.wire, &read.body).is_err()
        {
            return Err(bad());
        }
        let window = history
            .iter()
            .filter(|p| read.floor < p.sequence && p.sequence <= read.through)
            .collect::<Vec<_>>();
        let status = window
            .iter()
            .filter(|p| p.command == 20060)
            .collect::<Vec<_>>();
        if window.last().is_none_or(|p| p.sequence != read.through)
            || status.len() != 1
            || native(codec, status[0])? != &json!({"combat_type":41,"type":1})
        {
            return Err(bad());
        }
        previous = read.through;
    }
    let mut required = BTreeSet::new();
    let mut probes = BTreeMap::new();
    for p in history.iter().filter(|p| p.sequence > a.sequence) {
        if let Some(read) = reads.iter().find(|r| r.floor + 1 == p.sequence) {
            probes.insert(read.floor, b.begin_probe()?);
        }
        if p.command == 20013 {
            let read = reads
                .iter()
                .find(|r| r.floor < p.sequence && p.sequence <= r.through)
                .ok_or_else(bad)?;
            if n(native(codec, p)?, "action_count")? != *probes.get(&read.floor).ok_or_else(bad)? {
                return Err(bad());
            }
            b.resume = true;
        }
        b.observe(codec, p, at)?;
        while let Some((c, v, token)) = b.controls.pop_front() {
            required.insert((c, token, codec.encode(c, &v).map_err(|_| bad())?));
        }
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

fn normalized_pages(b: &Snapshot) -> BTreeMap<String, Value> {
    let mut pages = b.pages.clone();
    for k in [
        "1199", "10300", "10301", "10302", "10500", "10501", "10502", "10503",
    ] {
        pages.remove(k);
    }
    pages
}
fn credits(
    before: &resources::Resources,
    after: &resources::Resources,
) -> Result<BTreeMap<u32, u64>> {
    let old = before.balances()?;
    let new = after.balances()?;
    Ok(new
        .iter()
        .filter_map(|(id, n)| {
            let was = old.get(id).copied().unwrap_or(0);
            (*n > was).then(|| (*id, *n - was))
        })
        .collect())
}
fn new_wallet_push(codec:&Codec,after:&Snapshot,history:&[Packet],reads:&[Read],rewards:&BTreeMap<u32,u64>)->Result<()> {
 let push=history.iter().rev().find(|f|f.command==10302&&reads.iter().all(|r|r.command!=10300||!(r.floor<f.sequence&&f.sequence<=r.through))).ok_or_else(bad)?;
 let value=native(codec,push)?;if value["gold"]!=after.resources.wallet["gold"]||value["red_gold"]!=after.resources.wallet["red_gold"] {return Err(bad());}let labels=crate::pyramid::Rules::asset_labels()?;for id in rewards.keys(){if let Some(field)=labels.get(id){if value[field]!=after.resources.wallet[field]{return Err(bad());}}}Ok(())
}
pub(crate) fn settled(
    codec: &Codec,
    b: &Snapshot,
    a: &Snapshot,
    p: &Plan,
    ack: Option<&Packet>,
    history: &[Packet],
    reads: &[Read],
) -> Result<Value> {
    if b.role != a.role
        || b.task != a.task
        || b.phase != a.phase
        || a.now < b.now
        || crate::spending::server_day(i64::from(a.now)).ok()
            != crate::spending::server_day(i64::from(b.now)).ok()
    {
        return Err(bad());
    }
    let ack = ack.ok_or_else(bad)?;
    if ack.command != p.command(b.task)
        || history.iter().filter(|f| f.command == ack.command).count() != 1
    {
        return Err(bad());
    }
    let v = native(codec, ack)?;
    let rewards = match p {
        Plan::Claim { command, .. } => {
            let mut rewards = claims::confirmed(b, a, p, v)?;
            if *command == 13317 {
                rewards = credits(&b.resources, &a.resources)?;
                if rewards.keys().any(|id| ![1, 14].contains(id)) {
                    return Err(bad());
                }
            }
            rewards
        }
        Plan::Buy => {
            if v["flag"] != 1
                || a.value(28800)?
                    != &json!({"id":b.value(28800)?["id"],"time":n(b.value(28800)?,"time")?+1,"buy_time":n(b.value(28800)?,"buy_time")?.checked_sub(1).ok_or_else(bad)?})
                || b.value(11211)? != a.value(11211)?
                || a.value(20030)?["is_in_combat"] != 0
            {
                return Err(bad());
            }
            new_wallet_push(codec,a,history,reads,&BTreeMap::new())?;
            BTreeMap::new()
        }
        Plan::Challenge { target } => {
            if v["flag"] != 1
                || a.value(28800)?
                    != &json!({"id":target,"time":n(b.value(28800)?,"time")?.checked_sub(1).ok_or_else(bad)?,"buy_time":b.value(28800)?["buy_time"]})
                || b.value(11211)? != a.value(11211)?
                || a.value(20030)?["is_in_combat"] != 0
            {
                return Err(bad());
            }
            let results = history
                .iter()
                .filter(|f| f.command == 28802)
                .collect::<Vec<_>>();
            if results.len() != 1 {
                return Err(bad());
            }
            let result = native(codec, results[0])?;
            let mut rewards = BTreeMap::new();
            for row in list(result, "reward")? {
                let id = n(row, "base_id")?;
                let amount = u64::from(n(row, "num")?);
                if id == 0 || amount == 0 {
                    return Err(bad());
                }
                let sum = rewards.entry(id).or_insert(0u64);
                *sum = sum.checked_add(amount).ok_or_else(bad)?;
            }
            let labels=crate::pyramid::Rules::asset_labels()?;
            if rewards.keys().any(|id|labels.contains_key(id)){new_wallet_push(codec,a,history,reads,&rewards)?;}
            rewards
        }
        Plan::Draw { count, payment, .. } => {
            if v["code"] != 1 {
                return Err(bad());
            }
            let old = b.value(16603)?;
            let after = a.value(16603)?;
            let mut expected = old.clone();
            expected["remain_sec"] = after["remain_sec"].clone();
            expected["args"][1]["args_val"] = json!(n(&old["args"][1], "args_val")?
                .checked_sub(if *payment == 2 { *count } else { 0 })
                .ok_or_else(bad)?);
            if &expected != after
                || v["left_cnt"] != after["args"][1]["args_val"]
                || n(after, "remain_sec")? > n(old, "remain_sec")?
                || a.cycle()?.is_none()
            {
                return Err(bad());
            }
            new_wallet_push(codec,a,history,reads,&BTreeMap::new())?;
            let used=if *payment==1 {u64::from(*count)}else{0};
            if b.resources.bag_total(10500,500098)?.checked_sub(used)!=Some(a.resources.bag_total(10500,500098)?){return Err(bad());}
            for bag in[10501,10502,10503]{if b.resources.bag_total(bag,500098)?!=a.resources.bag_total(bag,500098)?{return Err(bad());}}
            let reward = credits(&b.resources, &a.resources)?;
            if reward.get(&500201).copied().unwrap_or(0) != u64::from(*count) {
                return Err(bad());
            }
            reward
        }
    };
    if b.task != Task::Chains {
        let (before, remaining) = b.cycle()?.ok_or_else(bad)?;
        let (after, remaining_after) = a.cycle()?.ok_or_else(bad)?;
        let mut expected = before.clone();
        expected["remain_sec"] = after["remain_sec"].clone();
        if expected != after || remaining_after > remaining {
            return Err(bad());
        }
    }
    let delivery = resources::prove(
        codec,
        b,
        a,
        rewards,
        p.cost(),
        p.item_cost(),
        history,
        reads,
    )?;
    Ok(
        json!({"plan":p,"delivery":delivery,"dedicatedResult":history.iter().find(|f|f.command==28802).and_then(|p|p.data.clone()),"originalProgressAndDeliveryConfirmed":true,"grantsReplay":false}),
    )
}
pub(crate) fn rejected(
    codec: &Codec,
    b: &Snapshot,
    a: &Snapshot,
    p: &Plan,
    ack: &Packet,
    history: &[Packet],
    reads: &[Read],
) -> Result<Value> {
    let v = native(codec, ack)?;
    let key = match p.command(b.task) {
        28801 | 28803 | 24953 | 28617 => "flag",
        24221 | 26506 => "result",
        _ => "code",
    };
    if v[key] == 1 || b.role != a.role || normalized_pages(b) != normalized_pages(a) {
        return Err(bad());
    }
    let delivery = resources::prove_unchanged(codec, b, a, history, reads)?;
    Ok(json!({"delivery":delivery,"explicitRejected":true,"grantsReplay":false}))
}
