//! Pure donation planning and observed proofs; no socket, journal or native guard.
use crate::{
    assets::CoinSnapshot,
    codec::{Codec, Field},
    economic::{Action, Cost, Guild, Quote, Revisions},
    economic_options::DonationOptions,
    economic_resources::{complete_native_packet, observe_exact_coin_decrease},
    login::gateway::Role,
    transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

// Root imports these exact artifacts and changes only their include paths.
const RULES: &str = include_str!("../../../data/economic-rules.json");
const PROTOCOLS: &str = include_str!("../../../data/economic-protocols.json");
const RULES_HASH: &str = "e34ece9491f87fdc83186669ed868b67453c9b9d70d572f7114a6041f9f81ac7";
const PROTOCOLS_HASH: &str = "f101caac91b58dff2fad77eec93845b3d273c807c667c81712f2c016a9ae2c5a";

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum Error {
    #[error("pinned donation contract is unavailable")]
    Contract,
    #[error("donation native packet is incomplete or invalid")]
    Packet,
    #[error("donation native state has unknown or duplicated identities")]
    State,
    #[error("selected role or original guild changed")]
    Identity,
    #[cfg(test)]
    #[error("invalid saved donation options: {0}")]
    Options(String),
    #[error("native coin observation is unavailable or contaminated")]
    Resources,
    #[error("original donation phase no longer matches fresh preflight")]
    Preflight,
    #[error("donation acknowledgement or independent proof does not match")]
    Proof,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExpectedRewards {
    coin: u32,
    personal_contribution: u32,
    shared_progress: u32,
}

impl ExpectedRewards {
    #[cfg(test)]
    pub(crate) fn coin(&self) -> u32 {
        self.coin
    }
    #[cfg(test)]
    pub(crate) fn personal_contribution(&self) -> u32 {
        self.personal_contribution
    }
    #[cfg(test)]
    pub(crate) fn shared_progress(&self) -> u32 {
        self.shared_progress
    }
}

#[derive(Clone, Debug)]
struct BoxRule {
    threshold: u32,
    rewards: ExpectedRewards,
}

#[derive(Clone, Debug)]
pub(crate) struct Rules {
    revision: String,
    coin_cost: u32,
    donation_rewards: ExpectedRewards,
    boxes: BTreeMap<u8, BoxRule>,
    protocols: Value,
}

impl Rules {
    pub(crate) fn bundled() -> Result<Self, Error> {
        if digest(RULES.as_bytes()) != RULES_HASH || digest(PROTOCOLS.as_bytes()) != PROTOCOLS_HASH
        {
            return Err(Error::Contract);
        }
        let rules: Value = serde_json::from_str(RULES).map_err(|_| Error::Contract)?;
        let protocols: Value = serde_json::from_str(PROTOCOLS).map_err(|_| Error::Contract)?;
        Self::from_exports(&rules, &protocols)
    }

    fn from_exports(rules: &Value, protocols: &Value) -> Result<Self, Error> {
        let revision = rules["revision"].as_str().ok_or(Error::Contract)?;
        let donation = &rules["donation"];
        if rules["schema"].as_u64() != Some(1)
            || protocols["schema"].as_u64() != Some(1)
            || protocols["revision"].as_str() != Some(revision)
            || revision.len() != 64
            || !revision
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            || protocols["completePacketsRequired"].as_bool() != Some(true)
            || donation["supportedType"].as_u64() != Some(1)
            || donation["maximumDonationsPerDay"].as_u64() != Some(1)
            || donation["submitQuest"].as_bool() != Some(false)
            || donation["questId"].as_u64() != Some(90014)
            || donation["alreadyDonated"].as_str() != Some("sum-all-native-donation-types-positive")
            || donation["boxActivity"].as_str() != Some("shared-guild-activity")
            || rules["assetLabels"]["1"] != "coin"
            || rules["assetLabels"]["10"] != "guild"
            || rules["assetLabels"]["16"] != "guild_exp"
            || rules["assetSemantics"]["1"]["kind"] != "wallet"
            || rules["assetSemantics"]["16"]["kind"] != "guild-progress"
        {
            return Err(Error::Contract);
        }
        let types = donation["types"].as_array().ok_or(Error::Contract)?;
        if types.len() != 3 {
            return Err(Error::Contract);
        }
        let mut known = BTreeSet::new();
        for row in types {
            let id = row["id"].as_u64().ok_or(Error::Contract)?;
            if !(1..=3).contains(&id)
                || !known.insert(id)
                || row["supported"].as_bool() != Some(id == 1)
            {
                return Err(Error::Contract);
            }
            let costs = match id {
                1 => json!([{"id":1,"amount":20000}]),
                2 => json!([{"id":15,"amount":100}]),
                _ => json!([{"id":15,"amount":300}]),
            };
            let rewards = match id {
                1 => json!([{"id":10,"amount":100},{"id":16,"amount":50}]),
                2 => json!([{"id":10,"amount":250},{"id":16,"amount":100}]),
                _ => json!([{"id":10,"amount":800},{"id":16,"amount":200}]),
            };
            if row["costs"] != costs || row["rewards"] != rewards {
                return Err(Error::Contract);
            }
        }
        let rows = donation["boxes"].as_array().ok_or(Error::Contract)?;
        if rows.len() != 3 {
            return Err(Error::Contract);
        }
        let mut boxes = BTreeMap::new();
        for row in rows {
            let id = row["id"]
                .as_u64()
                .and_then(|id| u8::try_from(id).ok())
                .filter(|id| (1..=3).contains(id))
                .ok_or(Error::Contract)?;
            let (coin, contribution) = match id {
                1 => (10000, 50),
                2 => (15000, 100),
                _ => (20000, 200),
            };
            if row["threshold"].as_u64() != Some(u64::from(id) * 1000)
                || row["rewards"] != json!([{"id":10,"amount":contribution},{"id":1,"amount":coin}])
                || boxes
                    .insert(
                        id,
                        BoxRule {
                            threshold: u32::from(id) * 1000,
                            rewards: ExpectedRewards {
                                coin,
                                personal_contribution: contribution,
                                shared_progress: 0,
                            },
                        },
                    )
                    .is_some()
            {
                return Err(Error::Contract);
            }
        }
        let result = Self {
            revision: revision.into(),
            coin_cost: 20000,
            donation_rewards: ExpectedRewards {
                coin: 0,
                personal_contribution: 100,
                shared_progress: 50,
            },
            boxes,
            protocols: protocols.clone(),
        };
        result.check_codec(&Codec::new(crate::PROTOCOL).map_err(|_| Error::Contract)?)?;
        Ok(result)
    }

    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }

    fn check_codec(&self, codec: &Codec) -> Result<(), Error> {
        fn equal(fields: &[Field], exported: &Value) -> bool {
            let Some(rows) = exported.as_array() else {
                return false;
            };
            fields.len() == rows.len()
                && fields.iter().zip(rows).all(|(field, row)| {
                    row["name"].as_str() == Some(field.name.as_str())
                        && row["type"].as_str() == Some(field.kind.as_str())
                        && if field.kind == "array" {
                            equal(&field.fields, &row["fields"])
                        } else {
                            field.fields.is_empty() && row.get("fields").is_none()
                        }
                })
        }
        for command in [10301, 10302, 10305, 13518, 13523, 13524, 13574, 13575] {
            let key = command.to_string();
            let fields = codec.schema.recv.get(&key).ok_or(Error::Contract)?;
            if !equal(fields, &self.protocols["commands"][&key]["recv"]) {
                return Err(Error::Contract);
            }
        }
        for command in [13518, 13523, 13524, 13574] {
            let key = command.to_string();
            let fields = codec.schema.send.get(&key).ok_or(Error::Contract)?;
            if !equal(fields, &self.protocols["commands"][&key]["send"]) {
                return Err(Error::Contract);
            }
        }
        Ok(())
    }

    fn ready_boxes(&self, state: &DonationState) -> Vec<u8> {
        self.boxes
            .iter()
            .filter_map(|(&id, rule)| {
                (state.activity >= rule.threshold && !state.claimed.contains(&id)).then_some(id)
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
struct Fact {
    command: u16,
    sequence: u64,
    body_sha256: String,
    data: Value,
}

fn fact(codec: &Codec, packet: &Packet, command: u16) -> Result<Fact, Error> {
    if packet.command != command {
        return Err(Error::Packet);
    }
    let data = complete_native_packet(codec, packet).map_err(|_| Error::Packet)?;
    Ok(Fact {
        command,
        sequence: packet.sequence,
        body_sha256: digest(&packet.body),
        data: data.clone(),
    })
}

impl Fact {
    fn evidence(&self) -> Value {
        json!({"command":self.command,"sequence":self.sequence,"bodySha256":self.body_sha256,"data":self.data})
    }
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct DonationRow {
    #[serde(rename = "type")]
    kind: u8,
    num: u8,
}
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct BoxRow {
    box_id: u8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StateReply {
    donate_list: Vec<DonationRow>,
    boxes: Vec<BoxRow>,
    donate_exp: u32,
    day_send_num: u8,
    day_recv_num: u8,
}

#[derive(Clone, Debug)]
pub(crate) struct DonationState {
    own: [u8; 3],
    claimed: BTreeSet<u8>,
    activity: u32,
    day_send: u8,
    day_recv: u8,
    full: Fact,
    shared: Option<SharedActivity>,
}

impl DonationState {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, Error> {
        let full = fact(codec, packet, 13523)?;
        let state: StateReply =
            serde_json::from_value(full.data.clone()).map_err(|_| Error::State)?;
        let mut own = [0; 3];
        let mut seen = BTreeSet::new();
        for row in state.donate_list {
            if !(1..=3).contains(&row.kind) || !seen.insert(row.kind) {
                return Err(Error::State);
            }
            own[usize::from(row.kind - 1)] = row.num;
        }
        let mut claimed = BTreeSet::new();
        for row in state.boxes {
            if !(1..=3).contains(&row.box_id) || !claimed.insert(row.box_id) {
                return Err(Error::State);
            }
        }
        Ok(Self {
            own,
            claimed,
            activity: state.donate_exp,
            day_send: state.day_send_num,
            day_recv: state.day_recv_num,
            full,
            shared: None,
        })
    }

    pub(crate) fn own_total(&self) -> u32 {
        self.own.iter().map(|&count| u32::from(count)).sum()
    }
    #[cfg(test)]
    pub(crate) fn own_counts(&self) -> [u8; 3] {
        self.own
    }
    pub(crate) fn claimed(&self) -> Vec<u8> {
        self.claimed.iter().copied().collect()
    }
    pub(crate) fn activity(&self) -> u32 {
        self.activity
    }
    pub(crate) fn full_sequence(&self) -> u64 {
        self.full.sequence
    }
    fn cursor(&self) -> u64 {
        self.shared
            .as_ref()
            .map_or(self.full.sequence, |shared| shared.fact.sequence)
    }
    fn protected(&self) -> Value {
        json!({"ownCounts":self.own,"claimed":self.claimed,"daySendNum":self.day_send,"dayRecvNum":self.day_recv})
    }
    fn evidence(&self) -> Value {
        json!({"full13523":self.full.evidence(),
            "shared13575":self.shared.as_ref().map(|shared|shared.fact.evidence()),
            "protected":self.protected(),"observedSharedActivity":self.activity})
    }
    fn same_own(&self, other: &Self) -> bool {
        self.protected() == other.protected()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SharedActivity {
    fact: Fact,
    activity: u32,
}

impl SharedActivity {
    pub(crate) fn from_packet(codec: &Codec, packet: &Packet) -> Result<Self, Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Push {
            donate_exp: u32,
        }
        let fact = fact(codec, packet, 13575)?;
        let push: Push = serde_json::from_value(fact.data.clone()).map_err(|_| Error::State)?;
        Ok(Self {
            fact,
            activity: push.donate_exp,
        })
    }
    pub(crate) fn apply_to(&self, state: &DonationState) -> Result<DonationState, Error> {
        if self.fact.sequence <= state.cursor() || self.activity < state.activity {
            return Err(Error::State);
        }
        let mut result = state.clone();
        result.activity = self.activity;
        result.shared = Some(self.clone());
        Ok(result)
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
struct GuildReply {
    gid: u32,
    gsrv_id: String,
    name: String,
    lev: u16,
    members_num: u8,
    members_max: u8,
    leader_name: String,
    rid: u32,
    srv_id: String,
    sign: String,
    exp: u32,
    day_exp: u32,
    apply_type: u8,
    apply_lev: u16,
    recruit_num: u8,
    vitality: u32,
    apply_power: u32,
    rank_idx: i16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct SelectedRole {
    rid: u32,
    server: String,
    name: String,
}

impl SelectedRole {
    fn selected(role: &Role) -> Result<Self, Error> {
        if role.rid == 0
            || !crate::login::directory::valid_server_id(&role.server_id)
            || role.name.trim().is_empty()
            || role.name.len() > 512
        {
            return Err(Error::Identity);
        }
        Ok(Self {
            rid: role.rid,
            server: role.server_id.clone(),
            name: role.name.clone(),
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Inspection {
    selected: SelectedRole,
    guild: Option<Guild>,
    native_role: Fact,
    overview: Fact,
    state: Option<DonationState>,
}

impl Inspection {
    pub(crate) fn from_packets(
        codec: &Codec,
        role: &Role,
        native_role: &Packet,
        guild: &Packet,
        state: Option<&Packet>,
    ) -> Result<Self, Error> {
        let selected = SelectedRole::selected(role)?;
        let native_role = fact(codec, native_role, 10301)?;
        if native_role.data["rid"].as_u64() != Some(u64::from(selected.rid))
            || native_role.data["srv_id"].as_str() != Some(selected.server.as_str())
            || native_role.data["name"].as_str() != Some(selected.name.as_str())
        {
            return Err(Error::Identity);
        }
        let overview = fact(codec, guild, 13518)?;
        let reply: GuildReply =
            serde_json::from_value(overview.data.clone()).map_err(|_| Error::Packet)?;
        if native_role.data["gid"].as_u64() != Some(u64::from(reply.gid))
            || native_role.data["gsrv_id"].as_str() != Some(reply.gsrv_id.as_str())
        {
            return Err(Error::Identity);
        }
        if reply.gid == 0 {
            if state.is_some() {
                return Err(Error::State);
            }
            return Ok(Self {
                selected,
                guild: None,
                native_role,
                overview,
                state: None,
            });
        }
        let guild = Guild::new(reply.gid, &reply.gsrv_id).map_err(|_| Error::Identity)?;
        let state = DonationState::from_packet(codec, state.ok_or(Error::State)?)?;
        if state.full.sequence <= overview.sequence {
            return Err(Error::Packet);
        }
        Ok(Self {
            selected,
            guild: Some(guild),
            native_role,
            overview,
            state: Some(state),
        })
    }

    #[cfg(test)]
    pub(crate) fn with_shared_activity(&self, shared: &SharedActivity) -> Result<Self, Error> {
        let mut result = self.clone();
        result.state = Some(shared.apply_to(self.state.as_ref().ok_or(Error::State)?)?);
        Ok(result)
    }
    pub(crate) fn state(&self) -> Option<&DonationState> {
        self.state.as_ref()
    }
    pub(crate) fn guild(&self) -> Option<&Guild> {
        self.guild.as_ref()
    }
    pub(crate) fn cursor(&self) -> u64 {
        self.native_role
            .sequence
            .max(self.overview.sequence)
            .max(self.state.as_ref().map_or(0, DonationState::cursor))
    }
    fn same_identity(&self, other: &Self) -> bool {
        self.selected == other.selected
            && self.guild == other.guild
            && other.native_role.sequence >= self.native_role.sequence
    }
    fn protected(&self) -> Value {
        json!({"role":self.selected,"guild":self.guild,
            "donation":self.state.as_ref().map(DonationState::protected)})
    }
    fn evidence(&self) -> Value {
        json!({"role10301":self.native_role.evidence(),"guild13518":self.overview.evidence(),
            "donation":self.state.as_ref().map(DonationState::evidence)})
    }
}

fn coin_value(snapshot: &CoinSnapshot) -> Result<u32, Error> {
    let values = snapshot.values().ok_or(Error::Resources)?;
    if snapshot.cursor() == 0
        || values.full_baseline().sequence() == 0
        || values.full_baseline().sequence() > values.coin().observation().sequence()
        || values.coin().observation().sequence() > snapshot.cursor()
    {
        return Err(Error::Resources);
    }
    Ok(values.coin().value())
}

fn coin_evidence(snapshot: &CoinSnapshot) -> Value {
    json!({"sessionSha256":digest(format!("{:?}",snapshot.session_nonce()).as_bytes()),
        "cursor":snapshot.cursor(),
        "fullSequence":snapshot.values().map(|values|values.full_baseline().sequence()),
        "coin":snapshot.values().map(|values|values.coin().value()),
        "coinSequence":snapshot.values().map(|values|values.coin().observation().sequence()),
        "lastInvalidation":snapshot.last_invalidation().map(|invalid|json!({
            "sequence":invalid.observation().sequence(),"kind":format!("{:?}",invalid.kind())})),
        "events":snapshot.history().iter().map(|event|json!({
            "sequence":event.observation().sequence(),"value":event.value(),"full":event.is_full(),
            "invalidation":event.invalidation().map(|kind|format!("{kind:?}"))})).collect::<Vec<_>>()})
}

// A login baseline plus every subsequent absolute coin update on the same
// connection. Never manufacture a new full packet or move its original cursor.
fn stream_covers(before:&CoinSnapshot, after:&CoinSnapshot)->bool {
    let (Some(start),Some(end))=(before.values(),after.values()) else {return false;};
    let full=start.full_baseline().sequence();
    before.session_nonce()==after.session_nonce() && full>0 && full<=before.cursor()
        && before.cursor()<=after.cursor() && end.full_baseline().sequence()==full
        && before.last_invalidation()==after.last_invalidation()
        && after.history().iter().any(|e|e.is_full() && e.observation().sequence()==full)
        && after.history_after(full).is_ok_and(|events|events.iter().all(|e|e.invalidation().is_none()))
}
fn coin_unchanged(before: &CoinSnapshot, after: &CoinSnapshot) -> Result<(), Error> {
    let value = coin_value(before)?;
    if before.session_nonce() != after.session_nonce()
        || after.cursor() < before.cursor()
        || before.last_invalidation() != after.last_invalidation()
        || coin_value(after)? != value
    {
        return Err(Error::Resources);
    }
    for event in after
        .history_after(before.cursor())
        .map_err(|_| Error::Resources)?
    {
        if event.invalidation().is_some() || event.value() != Some(value) {
            return Err(Error::Resources);
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Preview {
    pub(crate) member: bool,
    pub(crate) donation_due: bool,
    pub(crate) affordable: Option<bool>,
    pub(crate) coin_cost: Option<u32>,
    pub(crate) boxes: Vec<u8>,
    pub(crate) dry_run: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum IdleReason {
    NoGuild,
    NoRequestedEligibleAction,
}
#[derive(Debug)]
pub(crate) enum Next {
    Preview(Preview),
    Idle(IdleReason),
    InsufficientCoin { required: u32, available: u32 },
    Action(Box<PlannedAction>),
}

pub(crate) struct Planner {
    rules: Rules,
    options: DonationOptions,
}

impl Planner {
    #[cfg(test)]
    pub(crate) fn new(rules: Rules, original_saved_row: Option<&Value>) -> Result<Self, Error> {
        Ok(Self {
            rules,
            options: DonationOptions::parse(original_saved_row).map_err(Error::Options)?,
        })
    }
    pub(crate) fn options(&self) -> &DonationOptions {
        &self.options
    }

    pub(crate) fn preview(
        &self,
        inspection: &Inspection,
        coin: Option<&CoinSnapshot>,
    ) -> Result<Preview, Error> {
        let Some(state) = &inspection.state else {
            return Ok(Preview {
                member: false,
                donation_due: false,
                affordable: None,
                coin_cost: None,
                boxes: vec![],
                dry_run: self.options.dry_run(),
            });
        };
        let due = self.options.donation_enabled() && state.own_total() == 0;
        let affordable = if due {
            coin.map(|coin| coin_value(coin).map(|amount| amount >= self.rules.coin_cost))
                .transpose()?
        } else {
            None
        };
        Ok(Preview {
            member: true,
            donation_due: due,
            affordable,
            coin_cost: due.then_some(self.rules.coin_cost),
            boxes: if self.options.claim() {
                self.rules.ready_boxes(state)
            } else {
                vec![]
            },
            dry_run: self.options.dry_run(),
        })
    }

    pub(crate) fn next(
        &self,
        inspection: &Inspection,
        coin: Option<&CoinSnapshot>,
    ) -> Result<Next, Error> {
        if self.options.dry_run() {
            return Ok(Next::Preview(self.preview(inspection, coin)?));
        }
        let Some(guild) = inspection.guild.as_ref() else {
            return Ok(Next::Idle(IdleReason::NoGuild));
        };
        let state = inspection.state.as_ref().ok_or(Error::State)?;
        let (action, rewards) = if self.options.requests_coin_donation() && state.own_total() == 0 {
            let available = coin_value(coin.ok_or(Error::Resources)?)?;
            if available < self.rules.coin_cost {
                return Ok(Next::InsufficientCoin {
                    required: self.rules.coin_cost,
                    available,
                });
            }
            (
                Action::DonateCoin {
                    guild: guild.clone(),
                },
                self.rules.donation_rewards.clone(),
            )
        } else if self.options.requests_box_claims() {
            let Some(id) = self.rules.ready_boxes(state).first().copied() else {
                return Ok(Next::Idle(IdleReason::NoRequestedEligibleAction));
            };
            (
                Action::DonationBox {
                    guild: guild.clone(),
                    box_id: id,
                },
                self.rules.boxes[&id].rewards.clone(),
            )
        } else {
            return Ok(Next::Idle(IdleReason::NoRequestedEligibleAction));
        };
        Ok(Next::Action(Box::new(PlannedAction {
            action,
            rules: self.rules.clone(),
            before: inspection.clone(),
            coin: coin.cloned(),
            streamed_coin: false,
            rewards,
        })))
    }
}

#[derive(Debug)]
pub(crate) struct PlannedAction {
    streamed_coin: bool,
    action: Action,
    rules: Rules,
    before: Inspection,
    coin: Option<CoinSnapshot>,
    rewards: ExpectedRewards,
}

impl PlannedAction {
    pub(crate) fn action(&self) -> &Action {
        &self.action
    }
    #[cfg(test)]
    pub(crate) fn expected_rewards(&self) -> &ExpectedRewards {
        &self.rewards
    }
    fn before_evidence(&self) -> Value {
        json!({"business":self.before.evidence(),
            "resources":{"coin":self.coin.as_ref().map(coin_evidence)}})
    }
    pub(crate) fn quote(
        &self,
        role: &Role,
        server_time: i64,
        settings_revision: Option<&str>,
        policy_revision: Option<&str>,
    ) -> Result<Quote, Error> {
        if SelectedRole::selected(role)? != self.before.selected {
            return Err(Error::Identity);
        }
        let revisions = Revisions::new(self.rules.revision(), settings_revision, policy_revision)
            .map_err(|_| Error::Contract)?;
        match &self.action {
            Action::DonateCoin { guild }
                if self.action.costs() == vec![Cost::Coin(self.rules.coin_cost)] =>
            {
                Quote::donation(
                    role,
                    guild.clone(),
                    server_time,
                    revisions,
                    &self.before_evidence(),
                )
            }
            Action::DonationBox { guild, box_id } if self.action.costs().is_empty() => {
                Quote::donation_box(
                    role,
                    guild.clone(),
                    *box_id,
                    server_time,
                    revisions,
                    &self.before_evidence(),
                )
            }
            _ => return Err(Error::Contract),
        }
        .map_err(|_| Error::Contract)
    }

    pub(crate) fn check_preflight(
        &self,
        inspection: &Inspection,
        coin: Option<&CoinSnapshot>,
    ) -> Result<(), Error> {
        if !self.before.same_identity(inspection) {
            return Err(Error::Identity);
        }
        let old = self.before.state.as_ref().ok_or(Error::State)?;
        let new = inspection.state.as_ref().ok_or(Error::State)?;
        let refresh_floor = self
            .before
            .cursor()
            .max(self.coin.as_ref().map_or(0, CoinSnapshot::cursor));
        if new.full.sequence <= refresh_floor
            || inspection.overview.sequence <= refresh_floor
            || !old.same_own(new)
            || new.activity < old.activity
        {
            return Err(Error::Preflight);
        }
        match &self.action {
            Action::DonateCoin { .. } => {
                if new.own_total() != 0 {
                    return Err(Error::Preflight);
                }
                let old_coin = self.coin.as_ref().ok_or(Error::Resources)?;
                let new_coin = coin.ok_or(Error::Resources)?;
                coin_unchanged(old_coin, new_coin)?;
                if !(self.streamed_coin && stream_covers(old_coin,new_coin))
                    && new_coin.values().ok_or(Error::Resources)?.full_baseline().sequence() <= old_coin.cursor()
                    || new_coin.cursor() < inspection.cursor()
                    || coin_value(new_coin)? < self.rules.coin_cost
                {
                    return Err(Error::Resources);
                }
            }
            Action::DonationBox { box_id, .. } => {
                if self.rules.ready_boxes(new).first() != Some(box_id) {
                    return Err(Error::Preflight);
                }
                if let Some(original) = &self.coin {
                    coin_unchanged(original, coin.ok_or(Error::Resources)?)?;
                }
            }
            _ => return Err(Error::Contract),
        }
        Ok(())
    }

    fn ack(&self, codec: &Codec, packet: &Packet, expected_code: u8) -> Result<Fact, Error> {
        #[derive(Deserialize, Serialize)]
        #[serde(deny_unknown_fields)]
        struct DonateAck {
            code: u8,
            msg: String,
        }
        #[derive(Deserialize, Serialize)]
        #[serde(deny_unknown_fields)]
        struct BoxAck {
            code: u8,
            msg: String,
            box_id: u8,
        }
        let fact = fact(codec, packet, self.action.command()).map_err(|_| Error::Proof)?;
        let code = match &self.action {
            Action::DonateCoin { .. } => {
                let ack: DonateAck =
                    serde_json::from_value(fact.data.clone()).map_err(|_| Error::Proof)?;
                ack.code
            }
            Action::DonationBox { box_id, .. } => {
                let ack: BoxAck =
                    serde_json::from_value(fact.data.clone()).map_err(|_| Error::Proof)?;
                if ack.box_id != *box_id {
                    return Err(Error::Proof);
                }
                ack.code
            }
            _ => return Err(Error::Proof),
        };
        if code != expected_code {
            return Err(Error::Proof);
        }
        Ok(fact)
    }

    fn after<'a>(&self, ack: &Fact, after: &'a Inspection) -> Result<&'a DonationState, Error> {
        if !self.before.same_identity(after) {
            return Err(Error::Identity);
        }
        let old = self.before.state.as_ref().ok_or(Error::Proof)?;
        let new = after.state.as_ref().ok_or(Error::Proof)?;
        if ack.sequence <= self.before.cursor()
            || new.full.sequence <= ack.sequence
            || after.overview.sequence <= ack.sequence
            || new.activity < old.activity
            || new.day_send != old.day_send
            || new.day_recv != old.day_recv
        {
            return Err(Error::Proof);
        }
        Ok(new)
    }

    pub(crate) fn verify_success(
        &self,
        codec: &Codec,
        ack: &Packet,
        after: &Inspection,
        coin_before: &CoinSnapshot,
        coin_after: &CoinSnapshot,
        wire_cursor: u64,
    ) -> Result<VerifiedBenefit, Error> {
        let ack = self.ack(codec, ack, 1)?;
        let old = self.before.state.as_ref().ok_or(Error::Proof)?;
        let new = self.after(&ack, after)?;
        if wire_cursor < self.before.cursor()
            || wire_cursor < coin_before.cursor()
            || ack.sequence <= wire_cursor
            || coin_after.cursor() < after.cursor()
        {
            return Err(Error::Proof);
        }
        let kind = match &self.action {
            Action::DonateCoin { .. } => {
                if old.own != [0, 0, 0] || new.own != [1, 0, 0] || new.claimed != old.claimed {
                    return Err(Error::Proof);
                }
                coin_unchanged(self.coin.as_ref().ok_or(Error::Resources)?, coin_before)?;
                let debit = if self.streamed_coin && stream_covers(coin_before,coin_after) {
                    crate::economic_resources::observe_streamed_donation(coin_before,coin_after,wire_cursor,ack.sequence)
                } else {
                    observe_exact_coin_decrease(coin_before,coin_after,wire_cursor,ack.sequence,self.rules.coin_cost)
                }
                .map_err(|_| Error::Resources)?;
                if debit.amount() != 20000 {
                    return Err(Error::Contract);
                }
                BenefitKind::Donation {
                    coin_before: debit.before(),
                    coin_after: debit.after(),
                }
            }
            Action::DonationBox { box_id, .. } => {
                let mut expected = old.claimed.clone();
                if !expected.insert(*box_id) || new.claimed != expected || new.own != old.own {
                    return Err(Error::Proof);
                }
                if let Some(original) = &self.coin {
                    coin_unchanged(original, coin_before)?;
                }
                nondecreasing_coin(coin_before, coin_after, wire_cursor, ack.sequence, self.streamed_coin)?;
                BenefitKind::Box { box_id: *box_id }
            }
            _ => return Err(Error::Proof),
        };
        Ok(VerifiedBenefit {
            action: self.action.clone(),
            kind,
            own_before: old.own_total(),
            own_after: new.own_total(),
            type1_before: u32::from(old.own[0]),
            type1_after: u32::from(new.own[0]),
            claimed_before: old.claimed(),
            claimed_after: new.claimed(),
            before_sequence: wire_cursor,
            ack_sequence: ack.sequence,
            after_sequence: after.cursor().max(coin_after.cursor()),
            evidence: json!({"business":{"before":self.before.evidence(),"ack":ack.evidence(),"after":after.evidence()},
                "resources":{"before":coin_evidence(coin_before),"after":coin_evidence(coin_after)}}),
        })
    }

    pub(crate) fn verify_rejection(
        &self,
        codec: &Codec,
        ack: &Packet,
        after: &Inspection,
        coin_before: &CoinSnapshot,
        coin_after: &CoinSnapshot,
    ) -> Result<VerifiedRejection, Error> {
        let ack = self.ack(codec, ack, 0)?;
        let old = self.before.state.as_ref().ok_or(Error::Proof)?;
        let new = self.after(&ack, after)?;
        if !old.same_own(new)
            || coin_before.cursor() < self.before.cursor()
            || ack.sequence <= coin_before.cursor()
            || coin_after.cursor() < after.cursor()
            || coin_after
                .values()
                .ok_or(Error::Resources)?
                .full_baseline()
                .sequence()
                <= ack.sequence
        {
            return Err(Error::Proof);
        }
        coin_unchanged(coin_before, coin_after)?;
        if let Some(original) = &self.coin {
            coin_unchanged(original, coin_before)?;
        }
        let protected = json!({"business":self.before.protected(),"resources":{"coin":coin_value(coin_before)?}});
        let unchanged =
            json!({"business":after.protected(),"resources":{"coin":coin_value(coin_after)?}});
        if protected != unchanged {
            return Err(Error::Proof);
        }
        Ok(VerifiedRejection {
            action: self.action.clone(),
            protected,
            unchanged,
            before_sequence: coin_before.cursor(),
            ack_sequence: ack.sequence,
            after_sequence: after.cursor().max(coin_after.cursor()),
            evidence: json!({"business":{"before":self.before.evidence(),"ack":ack.evidence(),"after":after.evidence()},
                "resources":{"before":coin_evidence(coin_before),"after":coin_evidence(coin_after)}}),
        })
    }
}

fn nondecreasing_coin(
    before: &CoinSnapshot,
    after: &CoinSnapshot,
    wire: u64,
    ack: u64,
    streamed: bool,
) -> Result<(), Error> {
    let mut value = coin_value(before)?;
    if before.session_nonce() != after.session_nonce()
        || before.cursor() > wire
        || wire >= ack
        || ack >= after.cursor()
        || before.last_invalidation() != after.last_invalidation()
        || (!(streamed && stream_covers(before,after)) && after.values().ok_or(Error::Resources)?.full_baseline().sequence() <= ack)
    {
        return Err(Error::Resources);
    }
    for event in after
        .history_after(before.cursor())
        .map_err(|_| Error::Resources)?
    {
        let next = event.value().ok_or(Error::Resources)?;
        if event.invalidation().is_some()
            || next < value
            || event.observation().sequence() <= wire && next != value
        {
            return Err(Error::Resources);
        }
        value = next;
    }
    if value != coin_value(after)? {
        return Err(Error::Resources);
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BenefitKind {
    Donation { coin_before: u32, coin_after: u32 },
    Box { box_id: u8 },
}

#[derive(Debug)]
pub(crate) struct VerifiedBenefit {
    action: Action,
    kind: BenefitKind,
    own_before: u32,
    own_after: u32,
    type1_before: u32,
    type1_after: u32,
    claimed_before: Vec<u8>,
    claimed_after: Vec<u8>,
    before_sequence: u64,
    ack_sequence: u64,
    after_sequence: u64,
    evidence: Value,
}

impl VerifiedBenefit {
    pub(crate) fn action(&self) -> &Action {
        &self.action
    }
    pub(crate) fn kind(&self) -> &BenefitKind {
        &self.kind
    }
    pub(crate) fn own_counts(&self) -> (u32, u32) {
        (self.own_before, self.own_after)
    }
    pub(crate) fn type1_counts(&self) -> (u32, u32) {
        (self.type1_before, self.type1_after)
    }
    pub(crate) fn claimed(&self) -> (&[u8], &[u8]) {
        (&self.claimed_before, &self.claimed_after)
    }
    pub(crate) fn sequences(&self) -> (u64, u64, u64) {
        (self.before_sequence, self.ack_sequence, self.after_sequence)
    }
    pub(crate) fn independent_evidence(&self) -> &Value {
        &self.evidence
    }
}

#[derive(Debug)]
pub(crate) struct VerifiedRejection {
    action: Action,
    protected: Value,
    unchanged: Value,
    before_sequence: u64,
    ack_sequence: u64,
    after_sequence: u64,
    evidence: Value,
}

impl VerifiedRejection {
    pub(crate) fn action(&self) -> &Action {
        &self.action
    }
    pub(crate) fn protected(&self) -> &Value {
        &self.protected
    }
    pub(crate) fn unchanged(&self) -> &Value {
        &self.unchanged
    }
    pub(crate) fn sequences(&self) -> (u64, u64, u64) {
        (self.before_sequence, self.ack_sequence, self.after_sequence)
    }
    pub(crate) fn independent_evidence(&self) -> &Value {
        &self.evidence
    }
}

#[cfg(test)]
#[path = "donation_tests.rs"]
mod tests;

// Append after review; the frozen donation module is not modified by this draft.
#[path = "donation_native.rs"]
pub(crate) mod native;

impl PlannedAction {
    pub(crate) fn retained_predicate(
        &self,
        codec: &Codec,
        facts: &native::DonationSnapshot,
        coin: &CoinSnapshot,
    ) -> Result<native::OriginalActionPredicate, native::NativeError> {
        native::OriginalActionPredicate::from_planned(codec, self, facts, coin)
    }
}

#[path = "donation_send.rs"]
pub(crate) mod send;

// Append at donation module scope after the reviewed native/send additions.

impl PlannedAction {
    pub(crate) fn verify_paired_success(
        &self,
        codec: &Codec,
        ack: &Packet,
        wire: &send::DonationWireObservation,
        after: &crate::transport::DonationObservation,
    ) -> Result<VerifiedBenefit, Error> {
        let window =
            native::PostWindow::success(codec, self, ack, wire, after).map_err(|_| Error::Proof)?;
        let mut verified = self.verify_success(
            codec,
            ack,
            window.inspection(),
            wire.observation().coin(),
            after.coin(),
            wire.cursor(),
        )?;
        verified.evidence["nativeWindow"] = window.evidence().clone();
        Ok(verified)
    }

    pub(crate) fn verify_paired_rejection(
        &self,
        codec: &Codec,
        ack: &Packet,
        wire: &send::DonationWireObservation,
        after: &crate::transport::DonationObservation,
    ) -> Result<VerifiedRejection, Error> {
        let window = native::PostWindow::rejection(codec, self, ack, wire, after)
            .map_err(|_| Error::Proof)?;
        let mut verified = self.verify_rejection(
            codec,
            ack,
            window.inspection(),
            wire.observation().coin(),
            after.coin(),
        )?;
        verified.evidence["nativeWindow"] = window.evidence().clone();
        Ok(verified)
    }
}

// Append at donation module scope. Options already belong to the original admission.
impl Planner {
    pub(crate) fn from_options(rules: Rules, options: DonationOptions) -> Self {
        Self { rules, options }
    }
}

#[path = "donation_engine.rs"]
pub(crate) mod engine;

pub(crate) fn login_readback(pair:&crate::transport::DonationObservation)->Result<Value,Error>{
    let codec=Codec::bundled().map_err(|_|Error::Proof)?;
    let observation=pair.donation().retained_inspection(codec).map_err(|_|Error::Proof)?;
    if !stream_covers(pair.coin(),pair.coin()) || pair.coin().cursor()!=pair.donation().cursor()
        || observation.state().is_none_or(|s|s.own!=[1,0,0]) {return Err(Error::Proof);}
    Ok(json!({"business":observation.evidence(),"resources":{"coin":coin_evidence(pair.coin())}}))
}