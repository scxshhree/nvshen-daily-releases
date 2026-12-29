use super::rules::{rewards, Rules};
use crate::{
    codec::Codec,
    economic_callers::hotel_date::DateAdmission,
    economic_resources::complete_native_packet,
    transport::{
        hotel_date::{Ownership, WireAck},
        Packet,
    },
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn native(codec: &Codec, packet: &Packet, command: u16) -> Result<Value, String> {
    if packet.command != command {
        return Err("Wrong native date command".into());
    }
    let pinned = Codec::bundled().map_err(|error| error.to_string())?;
    for command in [10301u16, 1199, 11023, 11024, 11025, 11027] {
        let key = command.to_string();
        if serde_json::to_value(codec.schema.recv.get(&key)).ok()
            != serde_json::to_value(pinned.schema.recv.get(&key)).ok()
        {
            return Err("Native date response schema changed".into());
        }
    }
    for command in [1199u16, 11023, 11024, 11025, 11027] {
        let key = command.to_string();
        if serde_json::to_value(codec.schema.send.get(&key)).ok()
            != serde_json::to_value(pinned.schema.send.get(&key)).ok()
        {
            return Err("Native date request schema changed".into());
        }
    }
    complete_native_packet(codec, packet)
        .cloned()
        .map_err(|error| error.to_string())
}
pub(crate) struct Roster {
    instances: BTreeMap<u32, u32>,
}
impl Roster {
    pub(crate) fn observe(codec: &Codec, packets: &[Packet]) -> Result<Self, String> {
        let mut instances = BTreeMap::new();
        if packets.is_empty() {
            return Err("No native date roster frame".into());
        }
        for packet in packets {
            let value = native(codec, packet, 11025)?;
            let rows = value["partners"]
                .as_array()
                .filter(|rows| rows.len() <= 4096)
                .ok_or("Invalid native date roster")?;
            for row in rows {
                let id = row["partner_id"]
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .filter(|id| *id > 0)
                    .ok_or("Invalid date instance ID")?;
                let bid = row["bid"]
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .filter(|id| *id > 0)
                    .ok_or("Invalid date roster BID")?;
                if instances.insert(id, bid).is_some() {
                    return Err("Duplicate native date instance".into());
                }
            }
        }
        Ok(Self { instances })
    }
    pub(crate) fn select(&self, requested: u32) -> Result<Option<(u32, u32)>, String> {
        let rules = Rules::bundled()?;
        let observed = self
            .instances
            .values()
            .copied()
            .filter(|bid| rules.partners.contains_key(bid))
            .collect::<BTreeSet<_>>();
        let selected = if observed.contains(&requested) {
            Some(requested)
        } else if observed.contains(&10512) {
            Some(10512)
        } else {
            rules
                .partners
                .keys()
                .find(|bid| observed.contains(*bid))
                .copied()
        };
        Ok(selected.and_then(|bid| {
            self.instances
                .iter()
                .find(|(_, value)| **value == bid)
                .map(|(id, _)| (bid, *id))
        }))
    }
    pub(crate) fn owns(&self, bid: u32, instance: u32) -> bool {
        self.instances.get(&instance) == Some(&bid)
    }
}

#[derive(Clone)]
pub(crate) struct Observation {
    actor: Ownership,
    admission: DateAdmission,
    partner: u32,
    instance: u32,
    quota: u8,
    info: Value,
    sequence: u64,
    floor: u64,
    now: i64,
}
impl Observation {
    pub(crate) fn capture(
        actor: Ownership,
        admission: DateAdmission,
        selected: (u32, u32),
        packet: &Packet,
        floor: u64,
        now: i64,
        codec: &Codec,
    ) -> Result<Self, String> {
        let (partner, instance) = selected;
        let info = native(codec, packet, 11027)?;
        let quota = info["plot_num"]
            .as_u64()
            .filter(|value| *value <= 5)
            .ok_or("Invalid native remaining date count")? as u8;
        if info["partner_id"].as_u64() != Some(u64::from(partner))
            || !Rules::bundled()?.partners.contains_key(&partner)
        {
            return Err("Native date partner BID changed".into());
        }
        Ok(Self {
            actor,
            admission,
            partner,
            instance,
            quota,
            info,
            sequence: packet.sequence,
            floor,
            now,
        })
    }
    pub(crate) fn quota(&self) -> u8 {
        self.quota
    }
    pub(crate) fn partner(&self) -> (u32, u32) {
        (self.partner, self.instance)
    }
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }
    pub(crate) fn floor(&self) -> u64 {
        self.floor
    }
    pub(crate) fn now(&self) -> i64 {
        self.now
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"partnerBid":self.partner,"observedInstance":self.instance,"nativeQuota":self.info,
            "sequence":self.sequence,"floor":self.floor,"time":self.now,
            "original":self.admission.evidence(),"completeRosterProven":false,"actualIncomeProven":false})
    }
    pub(crate) fn target(&self, tier: usize, repeat: u8) -> Result<Target, String> {
        if self.admission.plan().dry
            || self.quota == 0
            || self
                .admission
                .plan()
                .tiers
                .get(tier)
                .is_none_or(|row| repeat >= row.times)
        {
            return Err("Original date tier has no runnable quota".into());
        }
        Ok(Target {
            original: self.clone(),
            tier,
            repeat,
            resumed: None,
        })
    }
}
#[derive(Clone)]
pub(crate) struct Target {
    original: Observation,
    tier: usize,
    repeat: u8,
    // Preserve the original evidence while binding reads to the new connection.
    resumed: Option<(u8, Value)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Start,
    Node(u32),
}
impl Target {
    pub(crate) fn observation(&self) -> &Observation { &self.original }
    pub(crate) fn position(&self) -> (usize, u8) { (self.tier, self.repeat) }
    pub(crate) fn resume(
        live: &Observation, stored: &Value, prefix: &[Value],
    ) -> Result<Self, String> {
        let mismatch = || "约会中断记录与当前角色、剧情、次数或好感度不一致，未重发".to_owned();
        let original = &stored["original"];
        let previous = &original["nativeQuota"];
        let quota = previous["plot_num"].as_u64().filter(|n| (1..=5).contains(n)).ok_or_else(mismatch)? as u8;
        let tier = stored["tierIndex"].as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(mismatch)?;
        let repeat = stored["repeatIndex"].as_u64().and_then(|i| u8::try_from(i).ok()).ok_or_else(mismatch)?;
        let mut initial = live.clone();
        initial.quota = quota;
        let mut target = initial.target(tier,repeat)?;
        let now = live.evidence();
        if live.admission.plan().skip || prefix.is_empty()
            || original["partnerBid"] != now["partnerBid"]
            || original["observedInstance"] != now["observedInstance"]
            || previous["partner_id"] != now["nativeQuota"]["partner_id"]
            || ["plan","row","sourceHashes"].iter().any(|k| original["original"][*k] != now["original"][*k])
            || stored["tier"] != target.evidence()["tier"]
            || stored["cycle"].as_str() != Some(target.cycle()?.as_str())
            || original["time"].as_i64().is_none_or(|t| t > live.now || crate::spending::server_day(t).ok() != crate::spending::server_day(live.now).ok())
            || !(quota - 1..=quota).contains(&live.quota)
            || !match target.step(prefix.len()) {
                Some(Step::Node(_)) => true,
                None => prefix.len() == live.admission.plan().tiers[tier].nodes.len() + 1
                    && live.quota == quota - 1,
                Some(Step::Start) => false,
            }
        { return Err(mismatch()); }
        let mut points = previous["cur_unlock_point"].as_u64().ok_or_else(mismatch)?;
        for ack in prefix.iter().skip(1) {
            let reply = &ack["nativeReply"];
            points = points.checked_add(reply["add_point"].as_u64().ok_or_else(mismatch)?).ok_or_else(mismatch)?;
            if reply["total_point"].as_u64() != Some(points) { return Err(mismatch()); }
        }
        if live.info["cur_unlock_point"].as_u64() != Some(points) {
            return Err(mismatch());
        }
        target.original = live.clone();
        target.resumed = Some((quota, original.clone()));
        Ok(target)
    }
    pub(crate) fn admission(&self) -> &DateAdmission {
        &self.original.admission
    }
    pub(crate) fn partner(&self) -> (u32, u32) {
        self.original.partner()
    }
    pub(crate) fn before(&self) -> u8 {
        self.resumed.as_ref().map_or(self.original.quota, |v| v.0)
    }
    pub(crate) fn floor(&self) -> u64 {
        self.original.floor
    }
    pub(crate) fn quota_sequence(&self) -> u64 {
        self.original.sequence()
    }
    pub(crate) fn now(&self) -> i64 {
        self.original.now
    }
    pub(crate) fn step(&self, index: usize) -> Option<Step> {
        if index == 0 {
            return Some(Step::Start);
        }
        if self.admission().plan().skip {
            return None;
        }
        self.admission().plan().tiers[self.tier]
            .nodes
            .get(index - 1)
            .copied()
            .map(Step::Node)
    }
    pub(crate) fn values(&self, step: Step) -> Value {
        let plot = self.admission().plan().tiers[self.tier].plot;
        match step {
            Step::Start => {
                json!({"partner_bid":self.original.partner,"plot_id":plot,"skip":u8::from(self.admission().plan().skip)})
            }
            Step::Node(node) => {
                json!({"partner_bid":self.original.partner,"plot_id":plot,"progress":node})
            }
        }
    }
    pub(crate) fn cycle(&self) -> Result<String, String> {
        Ok(json!([
            "hotel-date",
            crate::spending::server_day(self.now()).map_err(|error| error.to_string())?,
            self.before()
        ])
        .to_string())
    }
    pub(crate) fn evidence(&self) -> Value {
        let original = self.resumed.as_ref().map_or_else(|| self.original.evidence(), |v| v.1.clone());
        json!({"original":original,"tierIndex":self.tier,"repeatIndex":self.repeat,
            "tier":self.admission().plan().tiers[self.tier],"cycle":self.cycle().ok()})
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.original.actor.same(&other.original.actor)
            && self.admission().same(other.admission())
            && self.evidence() == other.evidence()
    }
    pub(crate) fn bound(&self, actor: &Ownership, admission: &DateAdmission) -> bool {
        self.original.actor.same(actor) && self.admission().same(admission)
    }
    pub(crate) fn recheck(&self, fresh: &Observation, started: bool) -> Result<(), String> {
        let minimum = self
            .before()
            .checked_sub(u8::from(started))
            .ok_or("No date quota")?;
        if !self.bound(&fresh.actor, &fresh.admission)
            || fresh.partner() != self.partner()
            || !(minimum..=self.before()).contains(&fresh.quota)
            || crate::spending::server_day(fresh.now).ok()
                != crate::spending::server_day(self.now()).ok()
        {
            return Err("Original date ownership/quota/day changed".into());
        }
        Ok(())
    }
    pub(crate) fn settle(
        &self,
        progress: &Progress,
        after: &Observation,
    ) -> Result<Settlement, String> {
        if !self.same(&progress.target)
            || self.step(progress.confirmed.len()).is_some()
            || !progress.started()
        {
            return Err("Date start/node prefix is incomplete".into());
        }
        self.recheck(after, true)?;
        if after.quota != self.before() - 1 {
            return Err("Date final quota did not decrement exactly once".into());
        }
        // A fully restored run has no ACK on this socket. Its first live
        // quota already proved the decrement and the complete points chain.
        let independent = match progress.sequences.last() {
            Some(sequence) => after.sequence > *sequence,
            None => self.resumed.is_some()
                && self.original.quota == after.quota
                && after.sequence > self.quota_sequence()
                && progress.points_match(&self.original)
                && progress.points_match(after)
                && self.original.info["cur_unlock_point"] == after.info["cur_unlock_point"],
        };
        if !independent {
            return Err("Date quota is not independent of the final ACK".into());
        }
        Ok(Settlement {
            target: self.clone(),
            evidence: json!({"target":self.evidence(),"steps":progress.evidence(),
            "after":after.evidence(),"quotaDecrement":1,"runSettled":true,"actualIncomeProven":false}),
        })
    }
}
pub(crate) struct Progress {
    target: Target,
    confirmed: Vec<Value>,
    sequences: Vec<u64>,
    point: Option<u32>,
    quota: u8,
}
impl Progress {
    pub(crate) fn restore(&mut self, prefix: &[Value]) -> Result<(), String> {
        for row in prefix {
            // A persisted prefix may span reconnects. Its order is proven by
            // the exact step index, request and points chain, not socket IDs.
            self.sequences.clear();
            let value = self.confirm_reply(
                row["command"].as_u64().and_then(|v| u16::try_from(v).ok()).ok_or("约会回执无指令")?,
                row["ackSequence"].as_u64().filter(|v| *v > 0).ok_or("约会回执无序号")?,
                &row["nativeReply"],
            )?;
            if value.evidence() != row { return Err("约会原节点回执与剧情不符".into()); }
        }
        // Packet sequences are local to the old connection. Only the confirmed
        // actions and the points chain carry over, never old packet ownership.
        self.sequences.clear();
        self.quota = self.target.observation().quota();
        Ok(())
    }
    pub(crate) fn new(target: Target) -> Self {
        let quota = target.before();
        Self {
            target,
            confirmed: Vec::new(),
            sequences: Vec::new(),
            point: None,
            quota,
        }
    }
    pub(crate) fn started(&self) -> bool {
        !self.confirmed.is_empty()
    }
    pub(crate) fn points_match(&self, live:&Observation)->bool {
        self.point.is_none_or(|point| live.info["cur_unlock_point"].as_u64() == Some(u64::from(point)))
    }
    pub(crate) fn next(&self) -> Option<Step> {
        self.target.step(self.confirmed.len())
    }
    pub(crate) fn allowed(&self, sequence: u64) -> bool {
        self.sequences.contains(&sequence)
    }
    pub(crate) fn floor(&self) -> u64 {
        self.sequences
            .last()
            .copied()
            .unwrap_or(self.target.floor())
    }
    pub(crate) fn evidence(&self) -> Value {
        json!(self.confirmed)
    }
    pub(crate) fn observe(&mut self, observation: &Observation) -> Result<(), String> {
        self.target.recheck(observation, self.started())?;
        if observation.quota > self.quota {
            return Err("Native date quota increased during the original run".into());
        }
        self.quota = observation.quota;
        Ok(())
    }
    pub(crate) fn accept(&mut self, ack: &WireAck) -> Result<Confirmation, String> {
        if !self.target.same(ack.target()) { return Err("Foreign date acknowledgment".into()); }
        self.confirm_reply(ack.command(), ack.sequence(), ack.value())
    }
    fn confirm_reply(&mut self, command: u16, sequence: u64, value: &Value) -> Result<Confirmation, String> {
        if self
                .sequences
                .last()
                .is_some_and(|prior| sequence <= *prior)
        {
            return Err("Foreign/stale date acknowledgment".into());
        }
        let step = self.next().ok_or("Date prefix already complete")?;
        if value["code"].as_u64() != Some(1) {
            return Err("Date response did not confirm the action".into());
        }
        match step {
            Step::Start => {
                if command != 11023
                    || value["skip"].as_u64()
                        != Some(u64::from(u8::from(self.target.admission().plan().skip)))
                {
                    return Err("Date start skip does not match original".into());
                }
            }
            Step::Node(id) => {
                if command != 11024 {
                    return Err("Wrong date-node response".into());
                }
                let plot = self.target.admission().plan().tiers[self.target.tier].plot;
                let rules = Rules::bundled()?;
                let node = rules.node(plot, id)?;
                let actual = value["rewards"]
                    .as_array()
                    .ok_or("Missing date rewards")?
                    .iter()
                    .map(|row| {
                        let bid = row["item_id"]
                            .as_u64()
                            .and_then(|value| u32::try_from(value).ok())
                            .ok_or("Invalid date reward")?;
                        let quantity = row["item_num"]
                            .as_u64()
                            .and_then(|value| u32::try_from(value).ok())
                            .ok_or("Invalid date reward")?;
                        Ok([bid, quantity])
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let total = value["total_point"]
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or("Invalid date points")?;
                if rewards(&actual)? != rewards(&node.reward)?
                    || value["add_point"].as_u64() != Some(u64::from(node.point))
                    || total < node.point
                    || self
                        .point
                        .is_some_and(|previous| previous.checked_add(node.point) != Some(total))
                {
                    return Err("Date reward/point chain differs from original graph".into());
                }
                self.point = Some(total);
            }
        }
        let index = self.confirmed.len();
        let evidence = json!({"index":index,"command":command,"request":self.target.values(step),
            "nativeReply":value,"ackSequence":sequence,"nodeActionConfirmed":matches!(step,Step::Node(_)),"actualIncomeProven":false});
        self.confirmed.push(evidence.clone());
        self.sequences.push(sequence);
        Ok(Confirmation {
            target: self.target.clone(),
            index,
            evidence,
        })
    }
}
pub(crate) struct Confirmation {
    target: Target,
    index: usize,
    evidence: Value,
}
impl Confirmation {
    pub(crate) fn target(&self) -> &Target {
        &self.target
    }
    pub(crate) fn index(&self) -> usize {
        self.index
    }
    pub(crate) fn evidence(&self) -> &Value {
        &self.evidence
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
