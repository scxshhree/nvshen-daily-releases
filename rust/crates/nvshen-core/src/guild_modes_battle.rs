//! Current accepted type16 / explicit hidden type9 battle only; durable transcripts never authorize a new fight.
use super::*;
use std::{collections::VecDeque, time::Duration};
use tokio::time::Instant;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Control {
    pub(crate) command: u16,
    pub(crate) token: u64,
    pub(crate) floor: u64,
    pub(crate) body: Vec<u8>,
    pub(crate) wire: Vec<u8>,
}
pub(crate) fn control_values(command: u16, trigger: &Packet, _combat: u32) -> Result<Value> {
    let expected = match trigger.command {
        20027 | 20020 => 20001,
        20013 => 20028,
        20002 => 20019,
        20004 => 20005,
        _ => return Err(bad()),
    };
    if expected != command {
        return Err(bad());
    }
    Ok(json!({}))
}
pub(crate) struct Battle {
    own: Role,
    combat: u32,
    boss: u32,
    pub(crate) floor: u64,
    initialized: bool,
    target: String,
    pending: Option<u16>,
    round: u32,
    skills: BTreeSet<u32>,
    tokens: BTreeSet<(u16, u64)>,
    pub(crate) controls: VecDeque<(u16, Value, u64)>,
    pub(crate) end: Instant,
    pub(crate) progress: Instant,
    pub(crate) settlement: Option<Packet>,
    seen_results: BTreeSet<u16>,
}
impl Battle {
    pub(crate) fn accepted(
        role: &Role,
        plan: &Plan,
        floor: u64,
        at: Instant,
        wait: u32,
    ) -> Result<Self> {
        if role.rid == 0 || role.name.is_empty() || !(1..=600).contains(&wait) {
            return Err(bad());
        }
        let combat = if plan.command() == 24202 {
            16
        } else if plan.command() == 21308 {
            9
        } else {
            return Err(bad());
        };
        Ok(Self {
            own: role.clone(),
            combat,
            boss: plan.quote.owner,
            floor,
            initialized: false,
            target: String::new(),
            pending: None,
            round: 0,
            skills: BTreeSet::new(),
            tokens: BTreeSet::new(),
            controls: VecDeque::new(),
            end: at + Duration::from_secs(u64::from(wait)),
            progress: at,
            settlement: None,
            seen_results: BTreeSet::new(),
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
            return Ok(());
        }
        let value = native(codec, p)?;
        if p.command == 24203 || p.command == 21309 {
            if p.command != if self.combat == 16 { 24203 } else { 21309 } {
                return Err(bad());
            }
            if p.command == 21309 && n(value, "bossid")? != self.boss {
                return Err(bad());
            }
            if !self.seen_results.insert(p.command)
                || self.pending.is_some()
                || self.combat == 16 && n(value, "result")? > 2
                || self.settlement.as_ref().is_some_and(|old| {
                    old.data
                        .as_ref()
                        .is_none_or(|old| self.combat == 16 && old["result"] != value["result"])
                })
            {
                return Err(bad());
            }
            if !self.target.is_empty() && value["target_role_name"] != self.target {
                return Err(bad());
            }
            self.settlement = Some(p.clone());
            self.progress = at;
            return Ok(());
        }
        if self.settlement.is_some() {
            if p.command == 20006 {
                if !self.seen_results.insert(20006)
                    || n(value, "combat_type")? != self.combat
                    || n(value, "result")? > 2
                    || self.settlement.as_ref().is_some_and(|old| {
                        old.data
                            .as_ref()
                            .is_none_or(|old| self.combat == 16 && old["result"] != value["result"])
                    })
                {
                    return Err(bad());
                }
                return Ok(());
            }
            return if matches!(p.command, 20020 | 20027 | 20013 | 20002 | 20004) {
                Err(bad())
            } else {
                Ok(())
            };
        }
        if matches!(p.command, 20001 | 20028) {
            if self.pending != Some(p.command) || n(value, "code")? != 1 {
                return Err(bad());
            }
            self.pending = None;
            self.progress = at;
            return Ok(());
        }
        if !matches!(p.command, 20020 | 20027 | 20013 | 20002 | 20004 | 20006) {
            return Ok(());
        }
        self.live(at)?;
        if n(value, "combat_type")? != self.combat {
            return Err(bad());
        }
        let next = match p.command {
            20020 | 20027 | 20013 => {
                if (self.initialized && p.command != 20020)
                    || self.pending.is_some()
                    || value["actor_role_name"] != self.own.name
                    || !list(value, "objects")?.iter().any(|o| {
                        o["owner_id"] == self.own.rid
                            && o["owner_srv_id"] == self.own.server_id
                            && o["group"] == 1
                    })
                {
                    return Err(bad());
                }
                if p.command == 20020
                    && self.initialized
                    && value["target_role_name"] != self.target
                {
                    return Err(bad());
                }
                self.skills.clear();
                self.target = value["target_role_name"].as_str().ok_or_else(bad)?.into();
                self.initialized = true;
                self.round = if p.command == 20013 {
                    n(value, "action_count")?
                } else {
                    0
                };
                let c = if p.command == 20013 { 20028 } else { 20001 };
                self.pending = Some(c);
                Some(c)
            }
            20002 => {
                let round = n(value, "action_count")?;
                if !self.initialized || self.pending.is_some() || round <= self.round || round > 51
                {
                    return Err(bad());
                }
                self.round = round;
                Some(20019)
            }
            20004 => {
                if !self.initialized
                    || self.pending.is_some()
                    || self.round == 0
                    || n(value, "action_count")? != self.round
                    || !self.skills.insert(self.round)
                {
                    return Err(bad());
                }
                Some(20005)
            }
            20006 => {
                if !self.initialized
                    || self.pending.is_some()
                    || n(value, "result")? > 2
                    || value["target_role_name"] != self.target
                {
                    return Err(bad());
                }
                if !self.seen_results.insert(20006) {
                    return Err(bad());
                }
                self.settlement = Some(p.clone());
                None
            }
            _ => None,
        };
        if let Some(command) = next {
            self.enqueue(command, json!({}), p.sequence)?;
        }
        self.progress = at;
        Ok(())
    }
    fn enqueue(&mut self, command: u16, value: Value, token: u64) -> Result<()> {
        if self.controls.len() >= 512 || !self.tokens.insert((command, token)) {
            return Err(bad());
        }
        self.controls.push_back((command, value, token));
        Ok(())
    }
}
pub(crate) fn verify(
    codec: &Codec,
    role: &Role,
    plan: &Plan,
    ack: &Packet,
    history: &[Packet],
    controls: &[Control],
) -> Result<()> {
    if !matches!(ack.command, 24202 | 21308)
        || ack.command != plan.command()
        || n(native(codec, ack)?, "code")? != 1
    {
        return Err(bad());
    }
    let at = Instant::now();
    let mut battle = Battle::accepted(role, plan, ack.sequence, at, 600)?;
    let mut seen = BTreeSet::new();
    for control in controls {
        if !seen.insert((control.command, control.token)) || control.token > control.floor {
            return Err(bad());
        }
        let source = history
            .iter()
            .find(|p| p.sequence == control.token)
            .ok_or_else(bad)?;
        if control.body
            != codec
                .encode(
                    control.command,
                    &control_values(
                        control.command,
                        source,
                        if plan.command() == 24202 { 16 } else { 9 },
                    )?,
                )
                .map_err(|_| bad())?
        {
            return Err(bad());
        }
        crate::usegift::outbound(codec, control.command, &control.wire, &control.body)?;
    }
    for packet in history.iter().filter(|p| p.sequence > ack.sequence) {
        battle.observe(codec, packet, at)?;
    }
    for (command, _, token) in &battle.controls {
        if !seen.contains(&(*command, *token)) {
            return Err(bad());
        }
    }
    if seen.len() != battle.controls.len() {
        return Err(bad());
    }
    if battle.settlement.is_none()
        || plan.command() == 21308 && !battle.seen_results.contains(&21309)
    {
        return Err(bad());
    }
    Ok(())
}
