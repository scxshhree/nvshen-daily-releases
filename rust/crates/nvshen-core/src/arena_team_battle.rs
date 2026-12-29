//! One current three-team match, never a replay selector or new challenge permit.
use super::*;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;
pub(crate) struct Battle {
    task: Task,
    own_members: BTreeSet<(u32, String)>,
    enemy_members: BTreeSet<(u32, String)>,
    pub(crate) floor: u64,
    pub(crate) target: String,
    own: String,
    own_id: u32,
    own_server: String,
    target_identity: Option<(u32, String)>,
    pub(crate) teams: u8,
    pub(crate) round: u32,
    pub(crate) last_skill: Option<u32>,
    initialized: bool,
    pending_ready: Option<u16>,
    skills: BTreeSet<(u8, u32)>,
    tokens: BTreeSet<(u16, u64)>,
    pub(crate) controls: VecDeque<(u16, Value, u64)>,
    pub(crate) end: Instant,
    pub(crate) progress: Instant,
    pub(crate) settlement: Option<Packet>,
    pub(crate) probed: BTreeSet<(u8, u32)>,
    resume: bool,
    speed_sent: bool,
    allow_direct: bool,
}
impl Battle {
    pub(crate) fn challenge(
        plan: &Plan,
        role: &Role,
        before: &Snapshot,
        floor: u64,
        at: Instant,
    ) -> Result<Self> {
        let target = plan.target()?;
        let (own, enemy) = if before.task == Task::Team {
            (
                members(list(before.detail()?, "arena_team_member")?, true)?,
                members(list(target, "team_members")?, true)?,
            )
        } else {
            (
                members(list(target, "atk_team_members")?, true)?,
                members(list(target, "def_team_members")?, true)?,
            )
        };
        Self::new(before.task, role, own, enemy, floor, at, false)
    }
    pub(crate) fn resumed(
        plan: &Plan,
        role: &Role,
        before: &Snapshot,
        packet: &Packet,
        at: Instant,
    ) -> Result<Self> {
        let Plan::Resume {
            status_floor,
            resume_sequence,
            target,
        } = plan
        else {
            return Err(bad());
        };
        if packet.command != 20013
            || packet.sequence != *resume_sequence
            || packet.sequence <= *status_floor
        {
            return Err(bad());
        }
        let own = if before.task == Task::Team {
            members(list(before.detail()?, "arena_team_member")?, true)?
        } else {
            members(list(target, "own_members")?, false)?
        };
        let enemy = members(list(target, "team_members")?, false)?;
        let mut out = Self::new(before.task, role, own, enemy, *status_floor, at, true)?;
        out.observe(Codec::bundled().map_err(|_| bad())?, packet, at)?;
        Ok(out)
    }
    fn new(
        task: Task,
        role: &Role,
        own_members: BTreeSet<(u32, String)>,
        enemy_members: BTreeSet<(u32, String)>,
        floor: u64,
        at: Instant,
        resume: bool,
    ) -> Result<Self> {
        if !own_members.contains(&(role.rid, role.server_id.clone()))
            || !own_members.is_disjoint(&enemy_members)
        {
            return Err(bad());
        }
        Ok(Self {
            task,
            own_members,
            enemy_members,
            floor,
            target: String::new(),
            own: String::new(),
            own_id: role.rid,
            own_server: role.server_id.clone(),
            target_identity: None,
            teams: 0,
            round: 0,
            last_skill: None,
            initialized: false,
            pending_ready: None,
            skills: BTreeSet::new(),
            tokens: BTreeSet::new(),
            controls: VecDeque::new(),
            end: at + Duration::from_secs(90),
            progress: at,
            settlement: None,
            probed: BTreeSet::new(),
            resume,
            speed_sent: resume,
            allow_direct: !resume,
        })
    }
    pub(crate) fn live(&self, at: Instant) -> Result<()> {
        if self.settlement.is_none()
            && (at >= self.end || at >= self.progress + Duration::from_secs(20))
        {
            return Err("组队竞技当前队伍战斗窗口已结束，原尝试待核实".into());
        }
        Ok(())
    }
    pub(crate) fn observe(&mut self, codec: &Codec, packet: &Packet, at: Instant) -> Result<()> {
        if packet.sequence <= self.floor {
            return Err(bad());
        }
        let value = native(codec, packet)?;
        if self.settlement.is_some() {
            return if matches!(
                packet.command,
                27253 | 29020 | 20027 | 20020 | 20013 | 20002 | 20004 | 20006
            ) {
                Err(bad())
            } else {
                Ok(())
            };
        }
        if matches!(packet.command, 20001 | 20028) {
            if self.pending_ready != Some(packet.command) || n(value, "code")? != 1 {
                return Err(bad());
            }
            self.pending_ready = None;
            self.progress = at;
            return Ok(());
        }
        if packet.command == self.task.settle() {
            settlement_shape(self.task, value)?;
            if self.pending_ready.is_some()
                || at >= self.end
                || self.teams == 0 && !self.allow_direct
            {
                return Err(bad());
            }
            self.settlement = Some(packet.clone());
            return Ok(());
        }
        if !matches!(
            packet.command,
            20027 | 20020 | 20013 | 20002 | 20004 | 20006 | 10957
        ) {
            return Ok(());
        }
        if at >= self.end {
            return Err(bad());
        }
        if packet.command == 10957 {
            self.controls.push_back((
                10958,
                json!({"combat_msg":format!("[fight_type:{}]",self.task.combat())}),
                packet.sequence,
            ));
            return Ok(());
        }
        if n(value, "combat_type")? != u32::from(self.task.combat()) {
            return Err(bad());
        }
        let control = match packet.command {
            20027 | 20020 | 20013 => {
                if self.teams >= if self.task == Task::Team { 5 } else { 3 } {
                    return Err(bad());
                }
                self.own = value["actor_role_name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(bad)?
                    .into();
                self.target = value["target_role_name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(bad)?
                    .into();
                // Only a fresh current initialization or the one explicit
                // continuation probe may reset initialization for this team.
                if self.initialized && !self.resume {
                    return Err(bad());
                }
                let objects = list(value, "objects")?;
                for group in [1, 2] {
                    let allowed = if group == 1 {
                        &self.own_members
                    } else {
                        &self.enemy_members
                    };
                    let mut found = false;
                    for o in objects.iter().filter(|o| o["group"] == group) {
                        let id = n(o, "owner_id")?;
                        if id > 0 {
                            if !allowed
                                .contains(&(id, o["owner_srv_id"].as_str().ok_or_else(bad)?.into()))
                            {
                                return Err(bad());
                            }
                            found = true;
                        }
                    }
                    if !found {
                        return Err(bad());
                    }
                }
                self.initialized = true;
                self.round = if packet.command == 20013 {
                    n(value, "action_count")?
                } else {
                    0
                };
                if self.round > MAX_ACTIONS {
                    return Err(bad());
                }
                self.resume = false;
                let cmd = if packet.command == 20013 {
                    20028
                } else {
                    20001
                };
                self.pending_ready = Some(cmd);
                Some(cmd)
            }
            20002 => {
                let round = n(value, "action_count")?;
                if !self.initialized
                    || self.pending_ready.is_some()
                    || round <= self.round
                    || round > MAX_ACTIONS + 1
                {
                    return Err(bad());
                }
                self.round = round;
                if !self.speed_sent {
                    self.speed_sent = true;
                    self.controls
                        .push_back((20022, json!({"speed":3}), packet.sequence));
                }
                Some(20019)
            }
            20004 => {
                if !self.initialized
                    || self.pending_ready.is_some()
                    || n(value, "action_count")? != self.round
                    || self.round == 0
                    || self.round > MAX_ACTIONS
                    || !self.skills.insert((self.teams, self.round))
                {
                    return Err(bad());
                }
                self.last_skill = Some(self.round);
                Some(20005)
            }
            20006 => {
                if !self.initialized
                    || self.pending_ready.is_some()
                    || n(value, "result")? > 2
                    || value["target_role_name"] != self.target
                    || self.teams >= if self.task == Task::Team { 5 } else { 3 }
                {
                    return Err(bad());
                }
                self.teams += 1;
                self.initialized = false;
                self.round = 0;
                self.last_skill = None;
                self.speed_sent = false;
                None
            }
            _ => None,
        };
        self.progress = at;
        if let Some(cmd) = control {
            if !self.tokens.insert((cmd, packet.sequence)) {
                return Err(bad());
            }
            self.controls.push_back((cmd, json!({}), packet.sequence));
        }
        Ok(())
    }
    pub(crate) fn begin_probe(&mut self) -> Result<u32> {
        let round = self.last_skill.ok_or_else(bad)?;
        if !self.probed.insert((self.teams, round)) {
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
        if let Some(frame) = frames.first() {
            let v = native(codec, frame)?;
            if v["actor_role_name"] != self.own
                || v["target_role_name"] != self.target
                || n(v, "action_count")? != round
            {
                return Err(bad());
            }
            self.resume = true;
            self.observe(codec, frame, at)?;
        } else {
            let next = packets
                .iter()
                .filter(|p| p.command == 20002)
                .collect::<Vec<_>>();
            if next.is_empty() {
                self.progress = at;
            } else {
                for p in next {
                    self.observe(codec, p, at)?;
                }
            }
        }
        Ok(())
    }
}
pub(crate) fn verify_transcript(
    codec: &Codec,
    role: &Role,
    before: &Snapshot,
    plan: &Plan,
    resume: Option<&Packet>,
    ack: Option<&Packet>,
    history: &[Packet],
    reads: &[Read],
    controls: &[Control],
) -> Result<()> {
    if !plan.battle() {
        return Ok(());
    }
    let at = Instant::now();
    let (mut battle, floor) = if matches!(plan, Plan::Resume { .. }) {
        let p = resume.ok_or_else(bad)?;
        (Battle::resumed(plan, role, before, p, at)?, p.sequence)
    } else {
        let ack = ack.ok_or_else(bad)?;
        (
            Battle::challenge(plan, role, before, ack.sequence, at)?,
            ack.sequence,
        )
    };
    for read in reads {
        if read.command != 20060
            || read.body
                != codec
                    .encode(20060, &json!({"combat_type":before.task.combat()}))
                    .map_err(|_| bad())?
            || read.floor < floor
            || read.through <= read.floor
            || crate::usegift::outbound(codec, read.command, &read.wire, &read.body).is_err()
        {
            return Err(bad());
        }
        let window = history
            .iter()
            .filter(|p| read.floor < p.sequence && p.sequence <= read.through)
            .collect::<Vec<_>>();
        if window.last().is_none_or(|p| p.sequence != read.through)
            || window.iter().filter(|p| p.command == 20060).count() != 1
        {
            return Err(bad());
        }
    }
    let mut tokens = BTreeSet::new();
    for control in controls {
        if !tokens.insert((control.command, control.token))
            || control.token > control.floor
            || crate::usegift::outbound(codec, control.command, &control.wire, &control.body)
                .is_err()
        {
            return Err(bad());
        }
        let source = history
            .iter()
            .chain(resume)
            .find(|p| p.sequence == control.token)
            .ok_or_else(bad)?;
        let values = if control.command == 20022 {
            if source.command != 20002 {
                return Err(bad());
            }
            json!({"speed":3})
        } else if control.command == 10958 {
            if source.command != 10957 {
                return Err(bad());
            }
            json!({"combat_msg":format!("[fight_type:{}]",before.task.combat())})
        } else {
            let expected = match source.command {
                20027 | 20020 => 20001,
                20013 => 20028,
                20002 => 20019,
                20004 => 20005,
                _ => return Err(bad()),
            };
            if expected != control.command {
                return Err(bad());
            }
            json!({})
        };
        if control.body != codec.encode(control.command, &values).map_err(|_| bad())? {
            return Err(bad());
        }
    }
    for p in history.iter().filter(|p| p.sequence > floor) {
        if p.command == 20013 {
            let read = reads
                .iter()
                .find(|r| r.command == 20060 && r.floor < p.sequence && p.sequence <= r.through)
                .ok_or_else(bad)?;
            let status = history
                .iter()
                .find(|s| {
                    s.command == 20060 && read.floor < s.sequence && s.sequence <= read.through
                })
                .ok_or_else(bad)?;
            if native(codec, status)? != &json!({"combat_type":before.task.combat(),"type":1}) {
                return Err(bad());
            }
            let round = battle.begin_probe()?;
            if n(native(codec, p)?, "action_count")? != round {
                return Err(bad());
            }
            battle.resume = true;
        }
        battle.observe(codec, p, at)?;
    }
    for p in history
        .iter()
        .chain(resume)
        .filter(|p| p.sequence > floor || resume.is_some_and(|r| r.sequence == p.sequence))
    {
        if let Some(command) = match p.command {
            20027 | 20020 => Some(20001),
            20013 => Some(20028),
            20002 => Some(20019),
            20004 => Some(20005),
            _ => None,
        } {
            if !tokens.contains(&(command, p.sequence)) {
                return Err(bad());
            }
        }
    }
    if battle.settlement.is_none() {
        return Err(bad());
    }
    Ok(())
}

pub(crate) fn settlement_shape(task: Task, v: &Value) -> Result<()> {
    let win = n(v, "win_count")?;
    let lose = n(v, "lose_count")?;
    let goal = if task == Task::Team { 3 } else { 2 };
    if n(v, "result")? > 2
        || win.max(lose) != goal
        || win.min(lose) >= goal
        || win + lose < goal
        || win + lose > 2 * goal - 1
    {
        return Err(bad());
    }
    Ok(())
}
pub(crate) fn resumed_target(before: &Snapshot, role: &Role, v: &Value) -> Result<Value> {
    if n(v, "combat_type")? != u32::from(before.task.combat()) {
        return Err(bad());
    }
    let mut ids = BTreeSet::new();
    let mut own_ids = BTreeSet::new();
    for o in list(v, "objects")? {
        let rid = n(o, "owner_id")?;
        let srv = o["owner_srv_id"].as_str().ok_or_else(bad)?;
        if rid > 0 {
            if o["group"] == 1 {
                own_ids.insert((rid, srv.to_owned()));
            }
            if o["group"] == 2 {
                ids.insert((rid, srv.to_owned()));
            }
        }
    }
    if !own_ids.contains(&(role.rid, role.server_id.clone()))
        || ids.is_empty()
        || ids.len() > 3
        || !own_ids.is_disjoint(&ids)
    {
        return Err(bad());
    }
    if before.task == Task::Team {
        let own = members(list(before.detail()?, "arena_team_member")?, true)?;
        if !own_ids.is_subset(&own) {
            return Err(bad());
        }
        let pool = before.pool.as_ref().ok_or_else(bad)?;
        let candidates = list(pool, "rival_list")?
            .iter()
            .filter(|t| {
                list(t, "team_members")
                    .and_then(|r| members(r, true))
                    .is_ok_and(|all| ids.is_subset(&all))
            })
            .collect::<Vec<_>>();
        if candidates.len() != 1 {
            return Err(bad());
        }
        return Ok(candidates[0].clone());
    }
    Ok(
        json!({"team_members":ids.into_iter().enumerate().map(|(i,(rid,sid))|json!({"rid":rid,"sid":sid,"pos":i+1,"name":v["target_role_name"]})).collect::<Vec<_>>(),"own_members":own_ids.into_iter().enumerate().map(|(i,(rid,sid))|json!({"rid":rid,"sid":sid,"pos":i+1})).collect::<Vec<_>>()}),
    )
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
    if before.task != after.task
        || before.role != after.role
        || after.now < before.now
        || crate::spending::server_day(i64::from(before.now)).ok()
            != crate::spending::server_day(i64::from(after.now)).ok()
    {
        return Err(bad());
    }
    same_cycle(
        before.task,
        &before.state,
        &after.state,
        after.now - before.now,
    )?;
    let task = before.task;
    let command = plan.commands(task)?.last().copied().ok_or_else(bad)?;
    if !matches!(plan, Plan::Resume { .. }) {
        let ack = ack.ok_or_else(bad)?;
        if ack.command != command
            || n(native(codec, ack)?, "code")? != 1
            || history.iter().filter(|p| p.command == command).count() != 1
        {
            return Err(bad());
        }
    }
    let delivery = resources::prove(codec, before, after, plan, history, reads)?;
    let mut expected = before.state.clone();
    let mut result = Value::Null;
    match plan {
        Plan::Sign => {
            expected["is_sign"] = json!(1);
        }
        Plan::Match => {
            let p = ack.ok_or_else(bad)?;
            validate_match(&before.own_role()?, after.now, native(codec, p)?)?;
        }
        Plan::Chest { id } => {
            if awards_state(&before.state)?.get(id) != Some(&1) {
                return Err(bad());
            }
            let a = native(codec, ack.ok_or_else(bad)?)?;
            if n(a, "id")? != *id || task == Task::Many && awards_state(a)?.get(id) != Some(&2) {
                return Err(bad());
            }
            for row in expected["award_list"].as_array_mut().ok_or_else(bad)? {
                if row["award_id"] == *id {
                    row["status"] = json!(2);
                }
            }
        }
        Plan::Challenge { target, .. } | Plan::Resume { target, .. } => {
            if before.global["is_in_combat"] != 0 && !matches!(plan, Plan::Resume { .. })
                || after.global["is_in_combat"] != 0
            {
                return Err(bad());
            }
            let results = history
                .iter()
                .filter(|p| p.command == task.settle())
                .collect::<Vec<_>>();
            if results.len() != 1 {
                return Err(bad());
            }
            result = native(codec, results[0])?.clone();
            settlement_shape(task, &result)?;
            expected["count"] = json!(if matches!(plan, Plan::Resume { .. }) {
                n(&before.state, "count")?
            } else {
                n(&before.state, "count")?.checked_sub(1).ok_or_else(bad)?
            });
            if task == Task::Team {
                if result["a_team_name"] != before.state["team_name"]
                    || result["b_team_name"] != target["team_name"]
                    || members(list(&result, "a_team_members")?, true)?
                        != members(list(before.detail()?, "arena_team_member")?, true)?
                    || members(list(&result, "b_team_members")?, true)?
                        != members(list(target, "team_members")?, true)?
                {
                    return Err(bad());
                }
                expected["do_count"] = json!(n(&before.state, "do_count")?
                    .checked_add(1)
                    .ok_or_else(bad)?);
                expected["score"] = result["a_new_score"].clone();
                expected["rank"] = result["a_new_rank"].clone();
            }
            // Progress may unlock a new reward; it must keep existing IDs/statuses and
            // may only move 0 to 1 after this independently settled battle.
            expected["award_list"] = after.state["award_list"].clone();
            let old = awards_state(&before.state)?;
            let new = awards_state(&after.state)?;
            if old.iter().any(|(id, s)| {
                new.get(id)
                    .is_none_or(|n| *n != *s && !(*s == 0 && *n == 1))
            }) {
                return Err(bad());
            }
        }
    }
    if task == Task::Team {
        expected["end_time"] = after.state["end_time"].clone();
    }
    if expected != after.state {
        return Err(bad());
    }
    Ok(
        json!({"plan":plan,"before":before,"after":after,"delivery":delivery,"result":result.get("result"),"matched":if matches!(plan,Plan::Match){ack.and_then(|p|p.data.clone())}else{None},"wholeMatchConfirmed":plan.battle(),"grantsReplay":false}),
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
    if matches!(plan, Plan::Resume { .. })
        || n(native(codec, ack)?, "code")? != 0
        || !plan.commands(before.task)?.contains(&ack.command)
        || history.iter().filter(|p| p.command == ack.command).count() != 1
        || before.role != after.role
        || before.task != after.task
        || after.now < before.now
    {
        return Err(bad());
    }
    same_cycle(
        before.task,
        &before.state,
        &after.state,
        after.now - before.now,
    )?;
    let mut expected = before.state.clone();
    if before.task == Task::Team {
        expected["end_time"] = after.state["end_time"].clone();
    }
    if expected != after.state {
        return Err(bad());
    }
    let delivery = resources::prove_unchanged(codec, before, after, history, reads)?;
    Ok(
        json!({"before":before,"after":after,"explicitRejected":true,"delivery":delivery,"grantsReplay":false}),
    )
}
