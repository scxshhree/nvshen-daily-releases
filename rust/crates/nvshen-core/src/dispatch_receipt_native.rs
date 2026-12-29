//! Child of dispatch_execute: raw structural replay cannot re-create an actor permit.
use super::*;
use serde::{Deserialize, Serialize};

const CONFIG: &[u8] = include_bytes!("../../../bot/dispatch_cfg.json");

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct StoredFrame {
    sequence: u64,
    command: u16,
    body: Vec<u8>,
}
impl StoredFrame {
    fn capture(packet: &Packet) -> Self {
        Self {
            sequence: packet.sequence,
            command: packet.command,
            body: packet.body.to_vec(),
        }
    }
    fn packet(&self, codec: &Codec) -> Result<Packet> {
        if self.sequence == 0 || self.body.len() > 1024 * 1024 {
            return Err("Stored dispatch frame length/sequence changed".into());
        }
        let decoded = codec
            .decode(self.command, &self.body)
            .map_err(|error| error.to_string())?;
        if !decoded.tail.is_empty() {
            return Err("Stored dispatch frame has a partial or surplus tail".into());
        }
        let packet = Packet {
            sequence: self.sequence,
            command: self.command,
            body: self.body.clone().into(),
            data: Some(decoded.data),
            tail: vec![].into(),
        };
        frame(codec, &packet, self.command)?;
        Ok(packet)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredDraft {
    time: i64,
    day: i64,
    role: Value,
    identity: String,
    anchors: Vec<StoredFrame>,
    plan: Value,
    remaining: Value,
    ticket_count_hint: u32,
    draft: Value,
}
impl StoredDraft {
    pub(crate) fn capture(draft: &Draft) -> Result<Self> {
        let context = draft.context();
        Ok(Self {
            time: context.now,
            day: context.day,
            role: json!(context.role),
            identity: context.identity.clone(),
            anchors: [
                &context.role_packet,
                &context.assets_packet,
                &context.roster_packet,
                &context.activity_packet,
                &context.orders.packet,
            ]
            .into_iter()
            .map(StoredFrame::capture)
            .collect(),
            plan: draft.origin.plan.evidence(),
            remaining: serde_json::to_value(&draft.origin.remaining)
                .map_err(|_| "Dispatch remaining cannot be stored")?,
            ticket_count_hint: draft.origin.ticket_count_hint,
            draft: draft.evidence(),
        })
    }
    pub(crate) fn validate(&self, settings: &Value) -> Result<()> {
        self.replay(settings).map(|_| ())
    }
    fn replay(&self, settings: &Value) -> Result<Draft> {
        let codec = Codec::bundled().map_err(|error| error.to_string())?;
        let rules = Rules::from_pinned(CONFIG)?;
        if self.anchors.len() != 5
            || self
                .anchors
                .iter()
                .map(|frame| frame.command)
                .collect::<Vec<_>>()
                != [10301, 10302, 11000, 23805, 23800]
            || crate::spending::server_day(self.time).ok() != Some(self.day)
        {
            return Err("Stored native dispatch anchors/day changed".into());
        }
        let packets = self
            .anchors
            .iter()
            .map(|frame| frame.packet(codec))
            .collect::<Result<Vec<_>>>()?;
        let role = Role {
            rid: self.role["rid"]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or("Stored native role id changed")?,
            server_id: self.role["serverId"]
                .as_str()
                .ok_or("Stored native server changed")?
                .into(),
            name: self.role["name"]
                .as_str()
                .ok_or("Stored native role name changed")?
                .into(),
            level: self.role["level"]
                .as_u64()
                .and_then(|value| u16::try_from(value).ok())
                .ok_or("Stored native role level changed")?,
        };
        let plan = crate::dispatch_plan::receipt_replay::replay_saved(settings, &self.plan)?;
        let remaining =
            crate::dispatch_plan::receipt_replay::replay_remaining(&plan, &self.remaining)?;
        // This replay checks durable values only. It has no original actor/selection Arc.
        let mut context = Context::observe(
            codec,
            SessionNonce::generate(),
            "persisted-structural-validation",
            "persisted-structural-validation",
            &role,
            self.time,
            &packets[0],
            &packets[1],
            &packets[2],
            &packets[3],
            &packets[4],
            &rules,
        )?;
        if self.identity != self.plan["identity"].as_str().unwrap_or_default()
            || json!(context.role) != self.role
        {
            return Err("Stored native role identity differs from the whole plan".into());
        }
        context.identity = self.identity.clone();
        let Next::Action(replayed) =
            Draft::next(&plan, &remaining, &context, &rules, self.ticket_count_hint)?
        else {
            return Err("Stored draft no longer describes a fixed planner action".into());
        };
        if replayed.evidence() != self.draft {
            return Err(
                "Stored native/action evidence differs from original planner replay".into(),
            );
        }
        Ok(replayed)
    }
    pub(crate) fn evidence(&self) -> &Value {
        &self.draft
    }
    pub(crate) fn day(&self) -> i64 {
        self.day
    }
    pub(crate) fn time(&self) -> i64 {
        self.time
    }
    pub(crate) fn plan(&self) -> &Value {
        &self.plan
    }
    pub(crate) fn state(&self) -> &Value {
        &self.draft["native"]["orders"]
    }
    pub(crate) fn check_dispatch_result(&self, settings: &Value, orders: &Value, wallet: &Value, at: i64) -> Result<()> {
        let draft = self.replay(settings)?;
        if !matches!(draft.kind(),ActionKind::DiamondRefresh30|ActionKind::Assignment|ActionKind::FreeRefresh) || at < self.time
            || crate::spending::server_day(at).ok() != Some(self.day)
            || !crate::login::gateway::valid_assets(wallet) {
            return Err("派遣复核的日期、资产或动作不符".into());
        }
        let after = State::parse(orders.clone())?;
        validate_orders(&after, &Rules::from_pinned(CONFIG)?)?;
        after.check_maturation(at)?;
        let assets = draft.context().assets().data.as_ref().ok_or("派遣原余额缺失")?;
        if draft.kind()==ActionKind::Assignment {
            native::assignment(&draft,&after,at)?;
            if assets["gold"]!=wallet["gold"] || assets["red_gold"]!=wallet["red_gold"]
                || assets["energy_max"]!=wallet["energy_max"]
                || assets["energy"].as_u64().zip(wallet["energy"].as_u64())
                    .and_then(|(a,b)|a.checked_sub(b))!=Some(u64::from(draft.intelligence_cost())) {
                return Err("派单后情报或钻石变化与原订单不符，未重发".into());
            }
            return Ok(());
        }
        native::refresh(&draft, &after)?;
        if draft.kind()==ActionKind::FreeRefresh {
            if !free_wallet_matches(assets,wallet) {
                return Err("免费刷新后钻石或情报发生变化，保留原记录".into());
            }
            return Ok(());
        }
        if !paid_wallet_matches(assets, wallet) {
            return Err("派遣刷新前后资产无法独立确认 30 钻扣款，未重发".into());
        }
        Ok(())
    }
    pub(crate) fn role_anchor(&self) -> Result<(u64, String)> {
        use sha2::{Digest, Sha256};
        let frame = self
            .anchors
            .first()
            .ok_or("Stored role anchor is missing")?;
        Ok((frame.sequence, format!("{:x}", Sha256::digest(&frame.body))))
    }
}

fn free_wallet_matches(before:&Value,after:&Value)->bool {
    ["gold","red_gold","energy","energy_max"].iter().all(|&k|before[k].is_u64() && before[k]==after[k])
}

#[test]
fn free_refresh_recheck_rejects_spending_or_missing_fields() {
    let old=serde_json::json!({"gold":100,"red_gold":10,"energy":900,"energy_max":1000});
    assert!(free_wallet_matches(&old,&old));
    for k in ["gold","red_gold","energy","energy_max"] {
        let mut next=old.clone();
        next[k]=serde_json::json!(0);
        assert!(!free_wallet_matches(&old,&next));
        next.as_object_mut().unwrap().remove(k);
        assert!(!free_wallet_matches(&next,&next));
    }
}
fn paid_wallet_matches(before: &Value, after: &Value) -> bool {
    let same = |field: &str| before[field].is_u64() && before[field] == after[field];
    let delta = |field: &str| before[field].as_u64()?.checked_sub(after[field].as_u64()?);
    same("energy") && same("energy_max")
        && delta("gold").zip(delta("red_gold")).and_then(|(a,b)| a.checked_add(b)) == Some(30)
}

#[cfg(test)]
#[test]
fn paid_refresh_recheck_requires_the_exact_charge_and_no_assignment() {
    let assets = |g,r,e| json!({"gold":g,"red_gold":r,"energy":e,"energy_max":27000});
    let old = assets(100, 30, 15000);
    assert!(paid_wallet_matches(&old, &assets(70,30,15000)));
    assert!(paid_wallet_matches(&old, &assets(90,10,15000)));
    for new in [old.clone(),assets(40,30,15000),assets(70,30,13000),assets(69,31,15000)] {
        assert!(!paid_wallet_matches(&old, &new));
    }
}

#[path = "dispatch_receipt_progress.rs"]
pub(crate) mod progress;

#[path = "dispatch_receipt_costs.rs"]
pub(crate) mod costs;

impl Draft {
    pub(crate) fn receipt_role_anchor(&self) -> (u64, String) {
        use sha2::{Digest, Sha256};
        let packet = &self.context().role_packet;
        (
            packet.sequence,
            format!("{:x}", Sha256::digest(&packet.body)),
        )
    }
    pub(crate) fn receipt_uses_plan(&self, plan: &Plan) -> bool {
        self.origin.plan == *plan
            && plan.owns_remaining(&self.origin.remaining)
            && self.origin.remaining.assignments() <= plan.remaining().assignments()
            && self.origin.remaining.refreshes() <= plan.remaining().refreshes()
            && match (plan.remaining().gold(), self.origin.remaining.gold()) {
                (None, None) => true,
                (Some(initial), Some(current)) => current <= initial,
                _ => false,
            }
    }
}
