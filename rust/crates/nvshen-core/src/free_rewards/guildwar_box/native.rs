use crate::transport::guildwar_box::{Acknowledgment, Ownership};
use crate::{
    codec::Codec, economic_callers::guildwar_box::GuildBoxAdmission,
    economic_resources::complete_native_packet, transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub(crate) fn native(codec: &Codec, packet: &Packet, command: u16) -> Result<Value, String> {
    if packet.command != command {
        return Err("Wrong native guild box command".into());
    }
    let pinned = Codec::bundled().map_err(|error| error.to_string())?;
    for command in [10301u16, 1199, 24220, 24221, 24223] {
        let key = command.to_string();
        if serde_json::to_value(codec.schema.recv.get(&key)).ok()
            != serde_json::to_value(pinned.schema.recv.get(&key)).ok()
        {
            return Err("Native guild box schema changed".into());
        }
    }
    for command in [1199u16, 24220, 24221] {
        let key = command.to_string();
        if serde_json::to_value(codec.schema.send.get(&key)).ok()
            != serde_json::to_value(pinned.schema.send.get(&key)).ok()
        {
            return Err("Native guild box request schema changed".into());
        }
    }
    complete_native_packet(codec, packet)
        .cloned()
        .map_err(|error| error.to_string())
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoxRow {
    order: u16,
    rid: u32,
    sid: String,
    name: String,
    item_id: u32,
    item_num: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    result: u8,
    end_time: u32,
    status: u8,
    guild_war_box: Vec<BoxRow>,
}

impl State {
    pub(crate) fn parse(codec: &Codec, packet: &Packet) -> Result<Self, String> {
        let mut state: Self = serde_json::from_value(native(codec, packet, 24220)?)
            .map_err(|_| "Native guild box state is invalid")?;
        let mut orders = BTreeSet::new();
        let mut owners = BTreeSet::new();
        if state.result > 1 || state.status > 1 || state.guild_war_box.len() > 4096 {
            return Err("Native guild box flags/count changed".into());
        }
        for row in &state.guild_war_box {
            if row.order == 0
                || !orders.insert(row.order)
                || row.sid.len() > 256
                || row.sid.chars().any(char::is_control)
                || row.name.len() > 1024
                || row.rid > 0
                    && (row.sid.trim().is_empty() || !owners.insert((row.rid, row.sid.clone())))
            {
                return Err("Native guild box order/owner/reward is inconsistent".into());
            }
        }
        state.guild_war_box.sort_by_key(|row| row.order);
        Ok(state)
    }

    pub(crate) fn eligible(&self, admission: &GuildBoxAdmission, now: i64) -> Option<u16> {
        self.eligible_owner(admission.role().rid, &admission.role().server_id, now)
    }
    fn eligible_owner(&self, rid: u32, server: &str, now: i64) -> Option<u16> {
        if self.status != 1
            || i64::from(self.end_time) <= now
            || self
                .guild_war_box
                .iter()
                .any(|row| row.rid == rid && row.sid == server)
        {
            return None;
        }
        self.guild_war_box
            .iter()
            .find(|row| row.rid == 0)
            .map(|row| row.order)
    }
}

#[derive(Clone)]
pub(crate) struct Observation {
    actor: Ownership,
    admission: GuildBoxAdmission,
    guild: (u32, String),
    state: State,
    sequence: u64,
    now: i64,
}

impl Observation {
    pub(crate) fn capture(
        actor: Ownership,
        admission: GuildBoxAdmission,
        guild: (u32, String),
        state: State,
        sequence: u64,
        now: i64,
    ) -> Self {
        Self {
            actor,
            admission,
            guild,
            state,
            sequence,
            now,
        }
    }
    pub(crate) fn target(&self) -> Option<Target> {
        self.state
            .eligible(&self.admission, self.now)
            .map(|order| Target {
                original: self.clone(),
                order,
            })
    }
    pub(crate) fn now(&self) -> i64 {
        self.now
    }
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"guild":self.guild,"state":self.state,"sequence":self.sequence,"time":self.now,
            "originalSettings":self.admission.evidence(),"actualIncomeProven":false})
    }
}

#[derive(Clone)]
pub(crate) struct Target {
    original: Observation,
    order: u16,
}

impl Target {
    pub(crate) fn bound_to(&self, actor: &Ownership, admission: &GuildBoxAdmission) -> bool {
        self.original.actor.same(actor) && self.admission().same(admission)
    }
    pub(crate) fn admission(&self) -> &GuildBoxAdmission {
        &self.original.admission
    }
    pub(crate) fn order(&self) -> u16 {
        self.order
    }
    pub(crate) fn end_time(&self) -> u32 {
        self.original.state.end_time
    }
    pub(crate) fn original_sequence(&self) -> u64 {
        self.original.sequence
    }
    pub(crate) fn cycle(&self) -> String {
        serde_json::to_string(&json!([
            "guildwar-box",
            self.original.guild,
            self.original.state.end_time
        ]))
        .expect("serializable native guild cycle")
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"original":self.original.evidence(),"order":self.order,"cycle":self.cycle()})
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.order == other.order
            && self.original.actor.same(&other.original.actor)
            && self.admission().same(other.admission())
            && self.evidence() == other.evidence()
    }
    pub(crate) fn recheck(&self, fresh: &Observation) -> Result<(), String> {
        if !self.original.actor.same(&fresh.actor)
            || !self.admission().same(&fresh.admission)
            || self.original.guild != fresh.guild
            || self.original.state.result != fresh.state.result
            || self.original.state.end_time != fresh.state.end_time
            || fresh.state.status != 1
            || i64::from(fresh.state.end_time) <= fresh.now
            || fresh.state.guild_war_box.iter().any(|row| {
                row.rid == self.admission().role().rid
                    && row.sid == self.admission().role().server_id
            })
            || fresh
                .state
                .guild_war_box
                .iter()
                .find(|row| row.order == self.order)
                .is_none_or(|row| row.rid != 0)
        {
            return Err("Original native guild box target/window/owner changed".into());
        }
        Ok(())
    }
    pub(crate) fn settle(
        &self,
        fresh: Observation,
        ack: &Acknowledgment,
    ) -> Result<Settlement, String> {
        let ack_sequence = ack.sequence();
        let role = self.admission().role();
        if !self.same(ack.target())
            || !self.original.actor.same(&fresh.actor)
            || !self.admission().same(&fresh.admission)
            || self.original.guild != fresh.guild
            || self.original.state.end_time != fresh.state.end_time
            || self.original.state.result != fresh.state.result
            || fresh.sequence <= ack_sequence
        {
            return Err("Guild box post-read belongs to another window".into());
        }
        let row = fresh
            .state
            .guild_war_box
            .iter()
            .find(|row| row.order == self.order)
            .filter(|row| {
                row.rid == role.rid
                    && row.sid == role.server_id
                    && row.item_id > 0
                    && row.item_num > 0
            })
            .ok_or("Guild box ownership is unconfirmed")?;
        let evidence = json!({"before":self.evidence(),"after":fresh.evidence(),
            "ackSequence":ack_sequence,"rewardNotification":{"id":row.item_id,"quantity":row.item_num},
            "claimSettled":true,"actualIncomeProven":false});
        Ok(Settlement {
            target: self.clone(),
            evidence,
        })
    }
}

pub(crate) struct Settlement {
    target: Target,
    evidence: Value,
}
impl Settlement {
    pub(crate) fn target(&self) -> &Target {
        &self.target
    }
    pub(crate) fn evidence(&self) -> &Value {
        &self.evidence
    }
}

#[cfg(test)]
#[path = "native_tests.rs"]
mod tests;
