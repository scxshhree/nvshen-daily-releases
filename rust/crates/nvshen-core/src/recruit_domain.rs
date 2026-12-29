//! Pure native recruit observations and single-draw proposals, not action permits.
#[path = "recruit/protection.rs"]
pub(crate) mod protection;
#[path="recruit_cleanup_intent.rs"]
mod cleanup_intent;
pub(crate) use cleanup_intent::CleanupIntent;
#[cfg(all(test,windows))]
pub(crate) use cleanup_intent::corrupt_next_for_test as corrupt_cleanup_intent_for_test;

#[cfg(test)]
#[path="recruit_domain_bounded_tests.rs"]
mod bounded_single_tests;
use crate::{
    assets::SessionNonce, codec::Codec, economic_resources::complete_native_packet,
    transport::Packet,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

const CONTRACT: &str = include_str!("../../../data/recruit-contract.json");
const ORDER: [u16; 3] = [300, 100, 200];
const MAX_POOLS: usize = 64;
const MAX_DRAWS: usize = 32;
const MAX_KV: usize = 64;
const MAX_REWARDS: usize = 1024;
const MAX_QUESTS: usize = 4096;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub(crate) enum RecruitError {
    #[error("invalid pinned recruit contract")]
    Contract,
    #[error("invalid original recruit option: {0}")]
    Options(String),
    #[error("native recruit packet/schema/body/data/tail is inconsistent")]
    Packet,
    #[error("native recruit collection has invalid or duplicate records")]
    State,
    #[error("native observation is stale, reordered or from another actor")]
    Window,
    #[error("daily recruit progress is missing or ambiguous")]
    DailyProgress,
    #[error("typed resource input is invalid")]
    Resources,
    #[error("native draw result is invalid or does not match its proposal")]
    Result,
    #[error("recruit progress or original in-flight attempt does not match")]
    Progress,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecruitOptions {
    counts: [u8; 3],
    allow_gold: bool,
    dry_run: bool,
    original: Map<String, Value>,
}

impl RecruitOptions {
    pub(crate) fn parse(value: Option<&Value>) -> Result<Self, RecruitError> {
        let original = match value {
            None => Map::new(),
            Some(value) => value
                .as_object()
                .cloned()
                .ok_or_else(|| RecruitError::Options("row".into()))?,
        };
        let mut counts = [0; 3];
        for (index, (key, default)) in
            [("high_times", 1), ("normal_times", 2), ("friend_times", 0)]
                .into_iter()
                .enumerate()
        {
            let count = original.get(key).map_or(Ok(default), |value| {
                value
                    .as_u64()
                    .filter(|count| *count <= 10)
                    .ok_or_else(|| RecruitError::Options(key.into()))
            })?;
            counts[index] = u8::try_from(count)
                .map_err(|_| RecruitError::Options(key.into()))?;
        }
        let boolean = |key: &str| {
            original.get(key).map_or(Ok(false), |value| {
                value
                    .as_bool()
                    .ok_or_else(|| RecruitError::Options(key.into()))
            })
        };
        Ok(Self {
            counts,
            allow_gold: boolean("allow_gold")?,
            dry_run: boolean("dry_run")?,
            original,
        })
    }

    pub(crate) fn original_values(&self) -> Value {
        Value::Object(self.original.clone())
    }

    pub(crate) fn manual_diamond_upper_bound(&self) -> Result<Option<u32>, RecruitError> {
        if !self.allow_gold || self.dry_run || self.counts[0] == 0 {
            return Ok(None);
        }
        let rules = RecruitRules::bundled()?;
        let cost = rules.pools.get(&ORDER[0]).and_then(|rule| rule.diamonds.as_ref())
            .ok_or(RecruitError::Contract)?;
        Ok(Some(u32::from(self.counts[0]) * cost.quantity))
    }

    pub(crate) fn normalized_values(&self) -> Value {
        let mut values = self.original.clone();
        for (key, count) in ["high_times", "normal_times", "friend_times"]
            .into_iter()
            .zip(self.counts)
        {
            values.insert(key.into(), json!(count));
        }
        values.insert("allow_gold".into(), json!(self.allow_gold));
        values.insert("dry_run".into(), json!(self.dry_run));
        Value::Object(values)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct Cost {
    domain: String,
    id: u32,
    quantity: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PoolRule {
    id: u16,
    name: String,
    owned: Cost,
    special: Option<Cost>,
    diamonds: Option<Cost>,
    exchange_once_gain: Vec<(u32, u32)>,
    recruit_score_gain: Vec<(u32, u32)>,
    unlock_dungeon: Option<u32>,
    supports_free: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ContractExport {
    schema_version: u8,
    task: String,
    order: Vec<u16>,
    single_times: u8,
    options: Value,
    wire_types: Value,
    kv: Value,
    daily: Value,
    pools: Vec<PoolRule>,
    source_anchors: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub(crate) struct RecruitRules {
    pools: BTreeMap<u16, PoolRule>,
    contract_sha256: String,
}

impl RecruitRules {
    pub(crate) fn bundled() -> Result<Self, RecruitError> {
        Self::parse(CONTRACT)
    }

    fn parse(text: &str) -> Result<Self, RecruitError> {
        let export: ContractExport =
            serde_json::from_str(text).map_err(|_| RecruitError::Contract)?;
        if export.schema_version != 1
            || export.task != "recruit"
            || export.order != ORDER
            || export.single_times != 1
            || export.options
                != json!({"high_times":1,"normal_times":2,"friend_times":0,
                    "allow_gold":false,"dry_run":false})
            || export.wire_types != json!({"free":1,"owned":4,"diamonds":3,"special":5})
            || export.kv != json!({"freeRemaining":4,"nextFreeAt":5})
            || export.daily != json!({"id":90003,"target":0,"targetValue":3})
            || export.pools.len() != 3
            || export.source_anchors.len() != 5
            || export.source_anchors.values().any(|hash| {
                hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Err(RecruitError::Contract);
        }
        let cost = |domain: &str, id, quantity| Cost {
            domain: domain.into(),
            id,
            quantity,
        };
        let mut pools = BTreeMap::new();
        for rule in export.pools {
            let expected = match rule.id {
                100 => PoolRule {
                    id: 100,
                    name: "基礎招募".into(),
                    owned: cost("inventory", 10401, 1),
                    special: None,
                    diamonds: None,
                    exchange_once_gain: vec![(22, 1000)],
                    recruit_score_gain: vec![(23, 1)],
                    unlock_dungeon: None,
                    supports_free: true,
                },
                200 => PoolRule {
                    id: 200,
                    name: "友情招募".into(),
                    owned: cost("wallet", 14, 100),
                    special: None,
                    diamonds: None,
                    exchange_once_gain: vec![(22, 2000)],
                    recruit_score_gain: vec![(23, 2)],
                    unlock_dungeon: None,
                    supports_free: false,
                },
                300 => PoolRule {
                    id: 300,
                    name: "高級招募".into(),
                    owned: cost("inventory", 10403, 1),
                    special: Some(cost("inventory", 10409, 1)),
                    diamonds: Some(cost("wallet", 3, 220)),
                    exchange_once_gain: vec![(22, 5000)],
                    recruit_score_gain: vec![(23, 20)],
                    unlock_dungeon: Some(10020),
                    supports_free: true,
                },
                _ => return Err(RecruitError::Contract),
            };
            if rule != expected || pools.insert(rule.id, rule).is_some() {
                return Err(RecruitError::Contract);
            }
        }
        Ok(Self {
            pools,
            contract_sha256: format!("{:X}", Sha256::digest(text.as_bytes())),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReadBoundary {
    session: SessionNonce,
    before: u64,
    through: u64,
    server_now: u32,
}

impl ReadBoundary {
    /// The actor supplies its own session and original complete read window.
    /// This data type does not certify actor custody or grant a socket permit.
    pub(crate) fn from_actor_read(
        session: SessionNonce,
        before: u64,
        through: u64,
        server_now: u32,
    ) -> Result<Self, RecruitError> {
        if before >= through || server_now == 0 {
            return Err(RecruitError::Window);
        }
        Ok(Self { session, before, through, server_now })
    }

    fn contains(self, sequence: u64) -> bool {
        self.before < sequence && sequence <= self.through
    }

    fn require_current(self, current: Self) -> Result<(), RecruitError> {
        if self == current {
            Ok(())
        } else {
            Err(RecruitError::Window)
        }
    }
}

#[derive(Clone, Debug)]
struct NativeFact {
    packet: Packet,
}

impl NativeFact {
    fn parse(codec: &Codec, packet: &Packet, command: u16) -> Result<Self, RecruitError> {
        if packet.command != command {
            return Err(RecruitError::Packet);
        }
        let pinned = Codec::bundled().map_err(|_| RecruitError::Packet)?;
        let key = command.to_string();
        for (actual, expected) in [
            (codec.schema.recv.get(&key), pinned.schema.recv.get(&key)),
            (codec.schema.send.get(&key), pinned.schema.send.get(&key)),
        ] {
            if serde_json::to_value(actual).map_err(|_| RecruitError::Packet)?
                    != serde_json::to_value(expected).map_err(|_| RecruitError::Packet)?
            {
                return Err(RecruitError::Packet);
            }
        }
        complete_native_packet(codec, packet).map_err(|_| RecruitError::Packet)?;
        Ok(Self { packet: packet.clone() })
    }

    fn data(&self) -> Result<&Value, RecruitError> {
        self.packet.data.as_ref().ok_or(RecruitError::Packet)
    }

    fn evidence(&self) -> Value {
        json!({"command":self.packet.command,"sequence":self.packet.sequence,
            "bodySha256":format!("{:X}",Sha256::digest(&self.packet.body)),
            "bodyLength":self.packet.body.len(),"data":self.packet.data})
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct NativeKv {
    key: u32,
    val: u32,
    str_val: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct NativeDraw {
    times: u8,
    kv_list: Vec<NativeKv>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct NativePool {
    group_id: u16,
    draw_list: Vec<NativeDraw>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FullReply {
    recruit_list: Vec<NativePool>,
    is_share: u8,
    is_day_share: u8,
    must_five_num: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupReply {
    recruit_group: Vec<NativePool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuotaReply {
    group_id: u16,
    free_cd_end: u32,
    free_times: u8,
}

fn validate_pool(pool: &NativePool) -> Result<(), RecruitError> {
    if pool.group_id == 0 || pool.draw_list.len() > MAX_DRAWS {
        return Err(RecruitError::State);
    }
    let mut times = BTreeSet::new();
    for draw in &pool.draw_list {
        if draw.times == 0 || !times.insert(draw.times) || draw.kv_list.len() > MAX_KV {
            return Err(RecruitError::State);
        }
        let mut keys = BTreeSet::new();
        for kv in &draw.kv_list {
            if kv.key == 0 || !keys.insert(kv.key) || kv.str_val.len() > u16::MAX as usize {
                return Err(RecruitError::State);
            }
        }
    }
    Ok(())
}

fn pool_map(pools: Vec<NativePool>) -> Result<BTreeMap<u16, NativePool>, RecruitError> {
    if pools.len() > MAX_POOLS {
        return Err(RecruitError::State);
    }
    let mut result = BTreeMap::new();
    for pool in pools {
        validate_pool(&pool)?;
        if result.insert(pool.group_id, pool).is_some() {
            return Err(RecruitError::State);
        }
    }
    Ok(result)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FreeQuota {
    pub(crate) remaining: u32,
    pub(crate) next_free_at: u32,
}

impl NativePool {
    fn single_quota(&self) -> Option<FreeQuota> {
        let single = self.draw_list.iter().find(|draw| draw.times == 1)?;
        let remaining = single.kv_list.iter().find(|kv| kv.key == 4)?.val;
        let next_free_at = single.kv_list.iter().find(|kv| kv.key == 5)?.val;
        Some(FreeQuota { remaining, next_free_at })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RecruitObservation {
    boundary: ReadBoundary,
    full: NativeFact,
    updates: Vec<NativeFact>,
    pools: BTreeMap<u16, NativePool>,
}

impl RecruitObservation {
    pub(crate) fn native_sources(&self)->(&Packet,Vec<Packet>) {
        (&self.full.packet,self.updates.iter().map(|fact|fact.packet.clone()).collect())
    }
    /// All relevant frames in this window must be provided by the actor.
    /// A draw after the full read invalidates it; a new full read is required.
    pub(crate) fn from_native_read(
        codec: &Codec,
        full: &Packet,
        updates: &[Packet],
        boundary: ReadBoundary,
    ) -> Result<Self, RecruitError> {
        let full = NativeFact::parse(codec, full, 23200)?;
        if !boundary.contains(full.packet.sequence) {
            return Err(RecruitError::Window);
        }
        let reply: FullReply = serde_json::from_value(full.data()?.clone())
            .map_err(|_| RecruitError::State)?;
        if reply.is_share > 1 || reply.is_day_share > 1 {
            return Err(RecruitError::State);
        }
        let _ = reply.must_five_num;
        let mut pools = pool_map(reply.recruit_list)?;
        let mut previous = full.packet.sequence;
        let mut retained = Vec::new();
        for packet in updates {
            if packet.sequence <= previous || !boundary.contains(packet.sequence) {
                return Err(RecruitError::Window);
            }
            previous = packet.sequence;
            match packet.command {
                23202 => {
                    let fact = NativeFact::parse(codec, packet, 23202)?;
                    let quota: QuotaReply = serde_json::from_value(fact.data()?.clone())
                        .map_err(|_| RecruitError::State)?;
                    if quota.group_id == 0 {
                        return Err(RecruitError::State);
                    }
                    // A push alone cannot invent a previously absent/unlocked pool.
                    let pool = pools.get_mut(&quota.group_id).ok_or(RecruitError::State)?;
                    let single = pool.draw_list.iter_mut().find(|draw| draw.times == 1)
                        .ok_or(RecruitError::State)?;
                    for (key, value) in [(4, u32::from(quota.free_times)), (5, quota.free_cd_end)] {
                        if let Some(kv) = single.kv_list.iter_mut().find(|kv| kv.key == key) {
                            kv.val = value;
                        } else {
                            single.kv_list.push(NativeKv { key, val: value, str_val: String::new() });
                        }
                    }
                    validate_pool(pool)?;
                    retained.push(fact);
                }
                23204 => {
                    let fact = NativeFact::parse(codec, packet, 23204)?;
                    let reply: GroupReply = serde_json::from_value(fact.data()?.clone())
                        .map_err(|_| RecruitError::State)?;
                    for (id, pool) in pool_map(reply.recruit_group)? {
                        if !pools.contains_key(&id) {
                            return Err(RecruitError::State);
                        }
                        pools.insert(id, pool);
                    }
                    retained.push(fact);
                }
                23200 | 23201 => return Err(RecruitError::Window),
                _ => return Err(RecruitError::Packet),
            }
        }
        Ok(Self { boundary, full, updates: retained, pools })
    }

    pub(crate) fn boundary(&self) -> ReadBoundary {
        self.boundary
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({"full":self.full.evidence(),
            "updates":self.updates.iter().map(NativeFact::evidence).collect::<Vec<_>>(),
            "readBefore":self.boundary.before,"readThrough":self.boundary.through,
            "serverNow":self.boundary.server_now,"executionAuthority":false})
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestList { quest_list: Vec<Quest> }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Quest {
    id: u32,
    finish: u8,
    accept_time: u32,
    progress: Vec<QuestProgress>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestProgress {
    id: i16,
    finish: u8,
    target: u32,
    target_val: u32,
    value: u32,
    ext_data: Vec<QuestExt>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestExt { key: u8, value: u32 }

#[derive(Clone, Debug)]
pub(crate) struct DailyRecruitObservation {
    boundary: ReadBoundary,
    fact: NativeFact,
    finish: u8,
    counter: Option<(u32, u32)>,
}

impl DailyRecruitObservation {
    pub(crate) fn completed180(&self)->bool {self.finish>0}
    pub(crate) fn evidence180(&self)->Value {
        json!({"packet":self.fact.evidence(),"finish":self.finish,"counter":self.counter,
            "executionAuthority":false})
    }
    pub(crate) fn validate_historical_single_progress(codec:&Codec,before:&Packet,after:&Packet)
        ->Result<Value,RecruitError> {
        let before=NativeFact::parse(codec,before,10400)?;
        let after=NativeFact::parse(codec,after,10400)?;
        if after.packet.sequence<=before.packet.sequence {return Err(RecruitError::DailyProgress);}
        let read=|fact:&NativeFact|->Result<Quest,RecruitError> {
            let mut list:QuestList=serde_json::from_value(fact.data()?.clone()).map_err(|_|RecruitError::DailyProgress)?;
            if list.quest_list.len()>MAX_QUESTS {return Err(RecruitError::DailyProgress);}
            let mut matching=list.quest_list.iter().filter(|quest|quest.id==90003);
            let first=matching.next().ok_or(RecruitError::DailyProgress)?;
            if matching.next().is_some() || first.finish>2 || first.progress.len()!=1
                || first.progress[0].finish>1 || first.progress[0].ext_data.len()>MAX_KV {
                return Err(RecruitError::DailyProgress);
            }
            let mut ext_keys=BTreeSet::new();
            if first.progress[0].ext_data.iter().any(|ext|!ext_keys.insert(ext.key)) {return Err(RecruitError::DailyProgress);}
            let index=list.quest_list.iter().position(|quest|quest.id==90003).ok_or(RecruitError::DailyProgress)?;
            Ok(list.quest_list.remove(index))
        };
        let first=read(&before)?;let last=read(&after)?;let start=&first.progress[0];let end=&last.progress[0];
        if first.finish!=0 || start.target!=0 || start.target_val!=3 || start.value>=3 || start.finish!=0
            || first.accept_time!=last.accept_time || start.id!=end.id
            || end.target!=0 || end.target_val!=3 || start.value.checked_add(1)!=Some(end.value)
            || end.finish!=u8::from(end.value==3) || (last.finish>0)!=(end.value==3) {
            return Err(RecruitError::DailyProgress);
        }
        Ok(json!({"quest":90003,"before":start.value,"after":end.value,"target":3,
            "originalPacket":before.evidence(),"afterPacket":after.evidence()}))
    }
    pub(crate) fn confirm_single_native_progress(&self,after:&Self)->Result<Value,RecruitError> {
        if self.boundary.session!=after.boundary.session || self.finish!=0
            || after.fact.packet.sequence<=self.fact.packet.sequence {return Err(RecruitError::DailyProgress);}
        let (value,target)=self.counter.ok_or(RecruitError::DailyProgress)?;
        let expected=value.checked_add(1).ok_or(RecruitError::DailyProgress)?;
        let reply:QuestList=serde_json::from_value(after.fact.data()?.clone()).map_err(|_|RecruitError::DailyProgress)?;
        let quest=reply.quest_list.iter().find(|quest|quest.id==90003).ok_or(RecruitError::DailyProgress)?;
        let initial:QuestList=serde_json::from_value(self.fact.data()?.clone()).map_err(|_|RecruitError::DailyProgress)?;
        let original=initial.quest_list.iter().find(|quest|quest.id==90003).ok_or(RecruitError::DailyProgress)?;
        if quest.progress.len()!=1 {return Err(RecruitError::DailyProgress);}
        let progress=&quest.progress[0];
        if original.accept_time!=quest.accept_time || original.progress.len()!=1 || original.progress[0].id!=progress.id
            || target!=3 || progress.target!=0 || progress.target_val!=target || progress.value!=expected
            || progress.finish!=u8::from(expected==target) || (quest.finish>0)!=(expected==target) {
            return Err(RecruitError::DailyProgress);
        }
        Ok(json!({"quest":90003,"before":value,"after":expected,"target":target,
            "originalPacket":self.fact.evidence(),"afterPacket":after.fact.evidence()}))
    }
    pub(crate) fn from_native_read(
        codec: &Codec,
        packet: &Packet,
        boundary: ReadBoundary,
    ) -> Result<Self, RecruitError> {
        let fact = NativeFact::parse(codec, packet, 10400)?;
        if !boundary.contains(packet.sequence) {
            return Err(RecruitError::Window);
        }
        let reply: QuestList = serde_json::from_value(fact.data()?.clone())
            .map_err(|_| RecruitError::DailyProgress)?;
        if reply.quest_list.len() > MAX_QUESTS {
            return Err(RecruitError::DailyProgress);
        }
        let mut ids = BTreeSet::new();
        let mut selected = None;
        for quest in reply.quest_list {
            if quest.id == 0 || !ids.insert(quest.id) || quest.finish > 2
                || quest.progress.len() > MAX_DRAWS
            {
                return Err(RecruitError::DailyProgress);
            }
            let mut progress_ids = BTreeSet::new();
            for progress in &quest.progress {
                if !progress_ids.insert(progress.id) || progress.finish > 1
                    || progress.ext_data.len() > MAX_KV
                {
                    return Err(RecruitError::DailyProgress);
                }
                let mut keys = BTreeSet::new();
                for ext in &progress.ext_data {
                    if !keys.insert(ext.key) {
                        return Err(RecruitError::DailyProgress);
                    }
                    let _ = ext.value;
                }
            }
            let _ = quest.accept_time;
            if quest.id == 90003 {
                selected = Some(quest);
            }
        }
        let quest = selected.ok_or(RecruitError::DailyProgress)?;
        if quest.finish > 0 {
            return Ok(Self { boundary, fact, finish: quest.finish, counter: None });
        }
        if quest.progress.len() != 1 {
            return Err(RecruitError::DailyProgress);
        }
        let progress = &quest.progress[0];
        if progress.target != 0 || progress.target_val != 3 || progress.value >= 3
            || progress.finish != 0
        {
            return Err(RecruitError::DailyProgress);
        }
        Ok(Self { boundary, fact, finish: 0, counter: Some((progress.value, progress.target_val)) })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RecruitBudget {
    original_options: RecruitOptions,
    schedule: Vec<u16>,
    daily: Option<DailyRecruitObservation>,
}

impl RecruitBudget {
    /// The PC one-click plan is one high followed by two normal singles. Resume
    /// the suffix only when a previous high draw has independently been proved.
    pub(crate) fn daily_after_high(options:&RecruitOptions,observation:&DailyRecruitObservation)->Self {
        if options.counts==[1,2,0] && !options.allow_gold {
            if let Some((done @ 1..=2,3))=observation.counter {
                return Self::build_schedule(options,[0,(3-done) as u8,0],Some(observation.clone()));
            }
        }
        Self::daily(options,observation)
    }
    pub(crate) fn manual(options: &RecruitOptions) -> Self {
        Self::build_schedule(options, options.counts, None)
    }

    pub(crate) fn daily(
        options: &RecruitOptions,
        observation: &DailyRecruitObservation,
    ) -> Self {
        let mut remaining = observation.counter.map_or(0, |(value, target)| target - value);
        let mut counts = [0; 3];
        for (index, count) in options.counts.into_iter().enumerate() {
            counts[index] = u8::try_from(u32::from(count).min(remaining))
                .expect("a capped recruit count is at most ten");
            remaining -= u32::from(counts[index]);
        }
        Self::build_schedule(options, counts, Some(observation.clone()))
    }

    fn build_schedule(options: &RecruitOptions, counts: [u8; 3], daily: Option<DailyRecruitObservation>) -> Self {
        let mut schedule = Vec::new();
        for (pool, count) in ORDER.into_iter().zip(counts) {
            for _ in 0..count {
                schedule.push(pool);
            }
        }
        Self { original_options: options.clone(), schedule, daily }
    }

    pub(crate) fn schedule(&self) -> &[u16] {
        &self.schedule
    }
}

#[derive(Clone, Debug)]
pub(crate) struct OwnedRecruitItems {
    boundary: ReadBoundary,
    normal: u64,
    high: u64,
    special: u64,
}

impl OwnedRecruitItems {
    /// Explicit quantities from complete ordinary inventory, never wallet22/23/24.
    /// Completeness and custody must be supplied by the actor inventory reader.
    pub(crate) fn from_actor_owned_inventory(
        boundary: ReadBoundary,
        normal_10401: u64,
        high_10403: u64,
        special_10409: u64,
    ) -> Self {
        Self { boundary, normal: normal_10401, high: high_10403, special: special_10409 }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RecruitWallet {
    boundary: ReadBoundary,
    friendship: u32,
    gold: u32,
    red_gold: u32,
}

impl RecruitWallet {
    pub(crate) fn from_actor_wallet(
        boundary: ReadBoundary,
        friendship_14: u32,
        gold_3: u32,
        red_gold: u32,
    ) -> Self {
        Self { boundary, friendship: friendship_14, gold: gold_3, red_gold }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RecruitRoster {
    boundary: ReadBoundary,
    capacity: u32,
    occupancy: u32,
    buy_count: u8,
}

/// Bounded observed native rows, not an authoritative owned total or free-slot count.
#[derive(Clone, Debug)]
pub(crate) struct BoundedSingleRoster {
    boundary: ReadBoundary,
    capacity: u32,
    observed: u32,
    buy_count: u8,
    normal_observed:Option<u64>, high_observed:Option<u64>, special_observed:Option<u64>,
    paid_ticket_unknown:bool,
}
impl BoundedSingleRoster {
    pub(crate) fn observed(boundary: ReadBoundary, capacity:u32, observed:u32, buy_count:u8)
        ->Result<Self,RecruitError> {
        if capacity==0 || observed>capacity {return Err(RecruitError::Resources);}
        Ok(Self {boundary,capacity,observed,buy_count,normal_observed:None,high_observed:None,special_observed:None,paid_ticket_unknown:false})
    }
    pub(crate) fn with_positive_items(mut self,normal:Option<u64>,high:Option<u64>,special:Option<u64>)
        ->Result<Self,RecruitError> {
        if [normal,high,special].into_iter().flatten().any(|quantity|quantity==0) {return Err(RecruitError::Resources);}
        self.normal_observed=normal;self.high_observed=high;self.special_observed=special;Ok(self)
    }
    pub(crate) fn allow_explicit_diamond_mode_with_unproven_ticket_absence(mut self)->Self {
        self.paid_ticket_unknown=true;self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) enum SlotAdmission {
    CompleteFacts,
    ReleasedCleanupSlot {cleanup_attempt:String,run:String,released_slots:u8},
    BoundedSingleAttempt { observed_owned:u32, capacity:u32, buy_count:u8, ticket_absence_established:bool,
        observed_normal_10401:Option<u64>,observed_high_10403:Option<u64>,observed_special_10409:Option<u64> },
}

impl RecruitRoster {
    /// Requires the actor's complete multi-frame roster, not a last11000 row.
    pub(crate) fn from_actor_full_roster(
        boundary: ReadBoundary,
        capacity: u32,
        occupancy: u32,
        buy_count: u8,
    ) -> Result<Self, RecruitError> {
        if capacity == 0 || occupancy > capacity {
            return Err(RecruitError::Resources);
        }
        Ok(Self { boundary, capacity, occupancy, buy_count })
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RecruitDiamondPolicy {
    pub(crate) role_allows_diamonds: bool,
    pub(crate) remaining_budget: Option<u32>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RecruitResources {
    pub(crate) items: Option<OwnedRecruitItems>,
    pub(crate) wallet: Option<RecruitWallet>,
    pub(crate) roster: Option<RecruitRoster>,
    pub(crate) high_unlock: Option<(ReadBoundary, bool)>,
    pub(crate) diamond_policy: Option<RecruitDiamondPolicy>,
    pub(crate) daily_current: Option<DailyRecruitObservation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Consumption {
    Free { remaining_before: u32, next_free_at: u32 },
    OwnedItem { base_id: u32, quantity: u32 },
    Friendship { asset_id: u32, quantity: u32 },
    SpecialItem { base_id: u32, quantity: u32 },
    Diamonds { asset_id: u32, gold: u32, red_gold: u32 },
    /// Total native price only. Original 10305 packets establish each coin's debit.
    CombinedDiamonds { asset_id: u32, total: u32 },
}

impl Consumption {
    pub(crate) fn paid_total(&self) -> Option<u32> {
        match self {
            Self::Diamonds { asset_id:3, gold:220, red_gold:0 }
            | Self::CombinedDiamonds { asset_id:3, total:220 } => Some(220),
            _ => None,
        }
    }
    /// A spendable balance under this exact route; no prediction of server split.
    pub(crate) fn paid_balance(&self, gold:u32, red_gold:u32) -> Option<u32> {
        match self {
            Self::Diamonds { asset_id:3, gold:220, red_gold:0 } if red_gold == 0 && gold >= 220 => Some(gold),
            Self::CombinedDiamonds { asset_id:3, total:220 } if red_gold > 0 =>
                gold.checked_add(red_gold).filter(|balance| *balance >= 220),
            _ => None,
        }
    }
    pub(crate) fn wire_type(&self) -> u8 {
        match self {
            Self::Free { .. } => 1,
            Self::OwnedItem { .. } | Self::Friendship { .. } => 4,
            Self::Diamonds { .. } | Self::CombinedDiamonds { .. } => 3,
            Self::SpecialItem { .. } => 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NoResource {
    OwnedItem(u32),
    Friendship,
    DiamondPermission,
    DiamondBudget,
    Diamonds,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ambiguous {
    MissingPool,
    MissingSingleQuota,
    MissingOwnedInventory,
    MissingWallet,
    MissingHighUnlock,
    MissingDiamondPolicy,
    UnsupportedDiamondSplit,
}

#[derive(Clone, Debug)]
pub(crate) struct CleanupRequirement {
    pub(crate) required_free_slots: u32,
    pub(crate) observed_capacity: Option<u32>,
    pub(crate) observed_occupancy: Option<u32>,
    pub(crate) observed_buy_count: Option<u8>,
    original_intent:Option<CleanupIntent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CleanupInput {
    CompleteMultiFrameRoster,
    CurrentAllFormationMembership,
    CurrentBondMembership,
    NativeLocksEquipmentResonanceBinding,
    NativeEndowmentState,
    SourceOwnedCampConfiguration,
    IndependentDeletionJournal,
}

impl CleanupRequirement {
    pub(crate) fn independent_inputs(&self) -> &'static [CleanupInput] {
        &[
            CleanupInput::CompleteMultiFrameRoster,
            CleanupInput::CurrentAllFormationMembership,
            CleanupInput::CurrentBondMembership,
            CleanupInput::NativeLocksEquipmentResonanceBinding,
            CleanupInput::NativeEndowmentState,
            CleanupInput::SourceOwnedCampConfiguration,
            CleanupInput::IndependentDeletionJournal,
        ]
    }
}

#[derive(Clone, Debug)]
pub(crate) enum RecruitBlock {
    NotUnlocked { pool: u16, dungeon: u32 },
    NoResource(NoResource),
    NeedFullRoster(CleanupRequirement),
    NeedProtectedCleanup(CleanupRequirement),
    Ambiguous(Ambiguous),
    ObservationAlreadyProposed,
    PreSendDecisionAwaitingSkip,
    AttemptUnresolved(RecruitAttemptState),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecruitAttemptState {
    Prepared,
    Sent,
    Pending,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProposalKey {
    planner: SessionNonce,
    session: SessionNonce,
    configured_cursor: u8,
    pool: u16,
    full_sequence: u64,
}

#[derive(Clone, Debug)]
struct UnavailableKey {
    planner: SessionNonce,
    configured_cursor: u8,
    settled_draws: u8,
    pool: u16,
    boundary: ReadBoundary,
}

#[derive(Debug)]
pub(crate) struct PreSendUnavailable {
    key: UnavailableKey,
    reason: RecruitBlock,
    observation: RecruitObservation,
}

impl PreSendUnavailable {
    pub(crate) fn reason(&self) -> &RecruitBlock {
        &self.reason
    }
}

#[derive(Clone, Debug)]
enum PlannerPhase {
    Ready,
    Unavailable(UnavailableKey),
    InFlight {
        key: ProposalKey,
        state: RecruitAttemptState,
        send_cursor: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecruitPosition {
    configured_cursor: u8,
    settled_draws: u8,
}

impl RecruitPosition {
    pub(crate) fn configured_cursor(self) -> u8 {
        self.configured_cursor
    }

    pub(crate) fn settled_draws(self) -> u8 {
        self.settled_draws
    }
}

/// This opaque consumer has intentionally no production constructor. The real
/// actor layer must add a checked producer after exact native consumption,
/// reward and complete owned-roster verification, not from an ACK or a bool.
pub(crate) struct IndependentlySettledRecruitDraw {
    key: ProposalKey,
    send_cursor: u64,
    post_cursor: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RecruitIdle {
    ZeroCounts,
    DailyAlreadyComplete,
    BudgetExhausted { configured_entries: u8, settled_draws: u8 },
    DryRun { planned_draws: u8 },
}

#[derive(Debug)]
pub(crate) enum RecruitNext {
    Idle(RecruitIdle),
    Blocked(RecruitBlock),
    Unavailable(Box<PreSendUnavailable>),
    Proposal(Box<RecruitProposal>),
}

#[derive(Clone, Debug)]
pub(crate) struct RecruitProposal {
    key: ProposalKey,
    pool: u16,
    configured_cursor: u8,
    settled_before: u8,
    consumption: Consumption,
    origin: RecruitObservation,
    daily_origin: Option<DailyRecruitObservation>,
    resources: RecruitResources,
    original_options: RecruitOptions,
    configured_exchange_gain: Vec<(u32, u32)>,
    configured_score_gain: Vec<(u32, u32)>,
    contract_sha256: String,
    slot_admission: SlotAdmission,
}

impl RecruitProposal {
    pub(crate) fn same_original(&self,other:&Self)->bool {self.key==other.key}
    pub(crate) fn slot_admission(&self)->&SlotAdmission {&self.slot_admission}
    pub(crate) fn pool(&self) -> u16 { self.pool }

    pub(crate) fn consumption(&self) -> &Consumption { &self.consumption }

    pub(crate) fn origin_packet(&self) -> &Packet { &self.origin.full.packet }

    pub(crate) fn boundary(&self) -> ReadBoundary { self.origin.boundary }

    pub(crate) fn configured_gains(&self) -> (&[(u32, u32)], &[(u32, u32)]) {
        (&self.configured_exchange_gain, &self.configured_score_gain)
    }

    pub(crate) fn request_values(&self) -> Value {
        json!({"group_id":self.pool,"times":1,"recruit_type":self.consumption.wire_type()})
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({"task":"recruit","configuredCursor":self.configured_cursor,
            "settledBefore":self.settled_before,
            "request":self.request_values(),"consumption":self.consumption,
            "nativeOrigin":self.origin.evidence(),"contractSha256":self.contract_sha256,
            "originalOptions":self.original_options.original_values(),
            "configuredExchangeOnceGain":self.configured_exchange_gain,
            "configuredRecruitScoreGain":self.configured_score_gain,
            "dailyOrigin":self.daily_origin.as_ref().map(|daily| daily.fact.evidence()),
            "currentDailyOrigin":self.resources.daily_current.as_ref().map(|daily| daily.fact.evidence()),
            "hasOwnedInventoryInput":self.resources.items.is_some(),
            "observedSpecial10409":self.resources.items.as_ref().map(|items|items.special),
            "hasWalletInput":self.resources.wallet.is_some(),
            "slotAdmission":self.slot_admission,
            "executionAuthority":false,"independentSettlementEstablished":false})
    }
}

pub(crate) struct RecruitPlanner {
    rules: RecruitRules,
    options: RecruitOptions,
    budget: RecruitBudget,
    proposed_windows: Vec<(SessionNonce, u64)>,
    identity: SessionNonce,
    position: RecruitPosition,
    phase: PlannerPhase,
    skipped: Vec<(UnavailableKey, RecruitBlock, RecruitObservation)>,
}

impl RecruitPlanner {
    pub(crate) fn settle_from_native(
        &mut self,proposal:&RecruitProposal,native:&crate::transport::recruit_native_read::action::NativeSettlement,
    )->Result<(),RecruitError> {
        native.check().map_err(|_|RecruitError::Progress)?;
        if !native.matches_proposal(proposal) {return Err(RecruitError::Progress);}
        if proposal.daily_origin.is_some() && !native.has_daily_progress() {return Err(RecruitError::DailyProgress);}
        self.apply_independent_settlement(IndependentlySettledRecruitDraw {key:proposal.key,
            send_cursor:native.send_floor(),post_cursor:native.post_cursor()})
    }
    pub(crate) fn new(
        rules: RecruitRules,
        options: RecruitOptions,
        budget: RecruitBudget,
    ) -> Result<Self, RecruitError> {
        if budget.original_options != options {
            return Err(RecruitError::Options("budget".into()));
        }
        Ok(Self {
            rules, options, budget, proposed_windows: Vec::new(),
            identity: SessionNonce::generate(),
            position: RecruitPosition { configured_cursor: 0, settled_draws: 0 },
            phase: PlannerPhase::Ready,
            skipped: Vec::new(),
        })
    }

    pub(crate) fn position(&self) -> RecruitPosition {
        self.position
    }

    pub(crate) fn progress_evidence(&self) -> Value {
        json!({"configuredCursor":self.position.configured_cursor,
            "settledDraws":self.position.settled_draws,
            "skipped":self.skipped.iter().map(|(key,reason,observation)|json!({
                "configuredCursor":key.configured_cursor,"settledBefore":key.settled_draws,
                "pool":key.pool,"reason":format!("{reason:?}"),
                "nativeOrigin":observation.evidence(),"preSendNonConsuming":true
            })).collect::<Vec<_>>(),"executionAuthority":false})
    }

    /// The requested configured cursor must match this planner's progress.
    /// Skips advance only that cursor; verified settlements advance both counts.
    /// The actor must journal/reserve before handing a proposal to the socket and
    /// may not reconstruct a planner around an unresolved durable attempt.
    pub(crate) fn propose(
        &mut self,
        configured_cursor: u8,
        observation: Option<&RecruitObservation>,
        resources: &RecruitResources,
        current: Option<ReadBoundary>,
    ) -> Result<RecruitNext, RecruitError> {
        self.propose_inner(configured_cursor,observation,resources,current,None)
    }

    /// One intended native attempt under bounded roster facts. This does not
    /// establish free space; unresolved wire/result may never advance or retry.
    pub(crate) fn propose_bounded_single(
        &mut self, configured_cursor:u8, observation:Option<&RecruitObservation>,
        resources:&RecruitResources,current:Option<ReadBoundary>,roster:&BoundedSingleRoster,
    )->Result<RecruitNext,RecruitError> {
        self.propose_inner(configured_cursor,observation,resources,current,Some(roster))
    }

    pub(crate) fn propose_released_single(
        &mut self,configured_cursor:u8,observation:Option<&RecruitObservation>,
        resources:&RecruitResources,current:Option<ReadBoundary>,roster:&BoundedSingleRoster,
        slot:&crate::transport::recruit_native_read::cleanup::SlotUse,
    )->Result<RecruitNext,RecruitError> {
        slot.check_domain_boundary(current.ok_or(RecruitError::Window)?).map_err(|_|RecruitError::Resources)?;
        match self.propose_bounded_single(configured_cursor,observation,resources,current,roster)? {
            RecruitNext::Proposal(mut proposal)=>{
                slot.match_domain_proposal(self,&proposal,observation.ok_or(RecruitError::Window)?)
                    .map_err(|_|RecruitError::Progress)?;
                proposal.slot_admission=slot.domain_slot_admission();
                Ok(RecruitNext::Proposal(proposal))
            },
            other=>Ok(other),
        }
    }

    fn propose_inner(
        &mut self,configured_cursor:u8,observation:Option<&RecruitObservation>,
        resources:&RecruitResources,current:Option<ReadBoundary>,bounded:Option<&BoundedSingleRoster>,
    )->Result<RecruitNext,RecruitError> {
        match &self.phase {
            PlannerPhase::Ready => {}
            PlannerPhase::Unavailable(_) => {
                return Ok(RecruitNext::Blocked(RecruitBlock::PreSendDecisionAwaitingSkip));
            }
            PlannerPhase::InFlight { state, .. } => {
                return Ok(RecruitNext::Blocked(RecruitBlock::AttemptUnresolved(*state)));
            }
        }
        if configured_cursor != self.position.configured_cursor {
            return Err(RecruitError::Progress);
        }
        if self.options.counts == [0, 0, 0] {
            return Ok(RecruitNext::Idle(RecruitIdle::ZeroCounts));
        }
        if self.budget.daily.as_ref().is_some_and(|daily| daily.finish > 0) {
            return Ok(RecruitNext::Idle(RecruitIdle::DailyAlreadyComplete));
        }
        let Some(&pool) = self.budget.schedule.get(usize::from(configured_cursor)) else {
            return if usize::from(configured_cursor) == self.budget.schedule.len() {
                Ok(RecruitNext::Idle(RecruitIdle::BudgetExhausted {
                    configured_entries: configured_cursor,
                    settled_draws: self.position.settled_draws,
                }))
            } else {
                Err(RecruitError::Resources)
            };
        };
        let observation = observation.ok_or(RecruitError::Window)?;
        let current = current.ok_or(RecruitError::Window)?;
        observation.boundary.require_current(current)?;
        if let Some(initial) = &self.budget.daily {
            let daily = resources.daily_current.as_ref().unwrap_or(initial);
            daily.boundary.require_current(current)?;
            if daily.finish > 0 {
                return Ok(RecruitNext::Idle(RecruitIdle::DailyAlreadyComplete));
            }
            let (before, target) = initial.counter.ok_or(RecruitError::DailyProgress)?;
            let (value, current_target) = daily.counter.ok_or(RecruitError::DailyProgress)?;
            if current_target != target
                || before.checked_add(u32::from(self.position.settled_draws)) != Some(value)
            {
                return Err(RecruitError::DailyProgress);
            }
        }
        let rule = self.rules.pools.get(&pool).ok_or(RecruitError::Contract)?;
        if let Some(dungeon) = rule.unlock_dungeon {
            match resources.high_unlock {
                Some((boundary, unlocked)) => {
                    boundary.require_current(current)?;
                    if !unlocked {
                        return self.pre_send_unavailable(
                            observation,
                            RecruitBlock::NotUnlocked { pool, dungeon },
                        );
                    }
                }
                None => return Ok(RecruitNext::Blocked(RecruitBlock::Ambiguous(Ambiguous::MissingHighUnlock))),
            }
        }
        let Some(native_pool) = observation.pools.get(&pool) else {
            return Ok(RecruitNext::Blocked(RecruitBlock::Ambiguous(Ambiguous::MissingPool)));
        };
        let Some(quota) = native_pool.single_quota() else {
            return Ok(RecruitNext::Blocked(RecruitBlock::Ambiguous(Ambiguous::MissingSingleQuota)));
        };
        let consumption = if self.options.dry_run {
            None
        } else {
            let consumed=if let Some(bounded)=bounded {
                if !rule.supports_free || quota.remaining==0 {
                    let observed=if rule.id==100 {bounded.normal_observed}else{bounded.high_observed};
                    if rule.id!=200 && observed.is_some_and(|quantity|quantity>=u64::from(rule.owned.quantity)) {
                        Ok(Consumption::OwnedItem {base_id:rule.owned.id,quantity:rule.owned.quantity})
                    } else if rule.id==300 && bounded.high_observed.is_none() && bounded.paid_ticket_unknown {
                        self.bounded_diamond_consumption(rule,resources,current)?
                    } else {self.consumption(rule,quota,resources,current)?}
                } else {self.consumption(rule,quota,resources,current)?}
            } else {self.consumption(rule, quota, resources, current)?};
            match consumed {
                Ok(consumption) => Some(consumption),
                Err(block @ RecruitBlock::NoResource(_)) => {
                    return self.pre_send_unavailable(observation, block);
                }
                Err(block) => return Ok(RecruitNext::Blocked(block)),
            }
        };
        let required = u32::try_from(self.budget.schedule.len() - usize::from(configured_cursor))
            .map_err(|_| RecruitError::Resources)?;
        let slot_admission=if let Some(roster)=bounded {
            roster.boundary.require_current(current)?;
            if roster.observed==roster.capacity {
                let original_intent=if let Some(consumption)=consumption.as_ref() {
                    Some(self.original_cleanup_intent(pool,observation,resources,current,roster,consumption)?)
                } else {None};
                return Ok(RecruitNext::Blocked(RecruitBlock::NeedProtectedCleanup(CleanupRequirement {
                    required_free_slots:original_intent.as_ref().map_or(1,|i|self.cleanup_slots(i)),observed_capacity:Some(roster.capacity),
                    observed_occupancy:Some(roster.observed),observed_buy_count:Some(roster.buy_count),
                    original_intent,
                })));
            }
            SlotAdmission::BoundedSingleAttempt {observed_owned:roster.observed,capacity:roster.capacity,
                buy_count:roster.buy_count,ticket_absence_established:false,
                observed_normal_10401:roster.normal_observed,observed_high_10403:roster.high_observed,
                observed_special_10409:roster.special_observed}
        } else {
        let Some(roster) = &resources.roster else {
            return Ok(RecruitNext::Blocked(RecruitBlock::NeedFullRoster(CleanupRequirement {
                required_free_slots: required, observed_capacity: None,
                observed_occupancy: None, observed_buy_count: None,
                original_intent:None,
            })));
        };
        roster.boundary.require_current(current)?;
        if roster.capacity - roster.occupancy < required {
            return Ok(RecruitNext::Blocked(RecruitBlock::NeedProtectedCleanup(CleanupRequirement {
                required_free_slots: required, observed_capacity: Some(roster.capacity),
                observed_occupancy: Some(roster.occupancy), observed_buy_count: Some(roster.buy_count),
                original_intent:None,
            })));
        }
        SlotAdmission::CompleteFacts
        };
        if self.options.dry_run {
            return Ok(RecruitNext::Idle(RecruitIdle::DryRun {
                planned_draws: u8::try_from(required).map_err(|_| RecruitError::Resources)?,
            }));
        }
        let key = (current.session, observation.full.packet.sequence);
        if self.proposed_windows.contains(&key) {
            return Ok(RecruitNext::Blocked(RecruitBlock::ObservationAlreadyProposed));
        }
        let consumption = consumption.ok_or(RecruitError::Progress)?;
        self.proposed_windows.push(key);
        let proposal_key = ProposalKey {
            planner: self.identity,
            session: current.session,
            configured_cursor,
            pool,
            full_sequence: observation.full.packet.sequence,
        };
        self.phase = PlannerPhase::InFlight {
            key: proposal_key,
            state: RecruitAttemptState::Prepared,
            send_cursor: None,
        };
        Ok(RecruitNext::Proposal(Box::new(RecruitProposal {
            key: proposal_key, pool, configured_cursor,
            settled_before: self.position.settled_draws, consumption,
            origin: observation.clone(),
            daily_origin: self.budget.daily.clone(), resources: resources.clone(),
            original_options: self.options.clone(),
            configured_exchange_gain: rule.exchange_once_gain.clone(),
            configured_score_gain: rule.recruit_score_gain.clone(),
            contract_sha256: self.rules.contract_sha256.clone(),
            slot_admission,
        })))
    }

    fn pre_send_unavailable(
        &mut self,
        observation: &RecruitObservation,
        reason: RecruitBlock,
    ) -> Result<RecruitNext, RecruitError> {
        if !matches!(self.phase, PlannerPhase::Ready)
            || !matches!(reason, RecruitBlock::NoResource(_) | RecruitBlock::NotUnlocked { .. })
        {
            return Err(RecruitError::Progress);
        }
        let pool = *self.budget.schedule
            .get(usize::from(self.position.configured_cursor))
            .ok_or(RecruitError::Progress)?;
        let key = UnavailableKey {
            planner: self.identity,
            configured_cursor: self.position.configured_cursor,
            settled_draws: self.position.settled_draws,
            pool,
            boundary: observation.boundary,
        };
        self.phase = PlannerPhase::Unavailable(key.clone());
        Ok(RecruitNext::Unavailable(Box::new(PreSendUnavailable {
            key, reason, observation: observation.clone(),
        })))
    }

    pub(crate) fn skip_pre_send_unavailable(
        &mut self,
        unavailable: &PreSendUnavailable,
        current: ReadBoundary,
    ) -> Result<(), RecruitError> {
        unavailable.key.boundary.require_current(current)?;
        let PlannerPhase::Unavailable(expected) = &self.phase else {
            return Err(RecruitError::Progress);
        };
        if unavailable.key.planner != self.identity
            || expected.planner != unavailable.key.planner
            || expected.configured_cursor != unavailable.key.configured_cursor
            || expected.settled_draws != unavailable.key.settled_draws
            || expected.pool != unavailable.key.pool
            || expected.boundary != unavailable.key.boundary
            || self.position.configured_cursor != unavailable.key.configured_cursor
            || self.position.settled_draws != unavailable.key.settled_draws
        {
            return Err(RecruitError::Progress);
        }
        self.position.configured_cursor = self.position.configured_cursor
            .checked_add(1).ok_or(RecruitError::Progress)?;
        self.skipped.push((unavailable.key.clone(), unavailable.reason.clone(), unavailable.observation.clone()));
        self.phase = PlannerPhase::Ready;
        Ok(())
    }

    /// Called at original socket handoff, after durable reservation. It records
    /// an in-flight state and grants no permission to execute or replay a write.
    pub(crate) fn record_handoff(
        &mut self,
        proposal: &RecruitProposal,
        original_send_cursor: u64,
        current: ReadBoundary,
    ) -> Result<(), RecruitError> {
        proposal.boundary().require_current(current)?;
        let PlannerPhase::InFlight { key, state, send_cursor } = &mut self.phase else {
            return Err(RecruitError::Progress);
        };
        if *key != proposal.key || *state != RecruitAttemptState::Prepared
            || original_send_cursor < current.through
        {
            return Err(RecruitError::Progress);
        }
        *state = RecruitAttemptState::Sent;
        *send_cursor = Some(original_send_cursor);
        Ok(())
    }

    pub(crate) fn record_pending(&mut self, proposal: &RecruitProposal) -> Result<(), RecruitError> {
        self.record_unresolved(proposal, RecruitAttemptState::Pending)
    }

    pub(crate) fn record_unknown(&mut self, proposal: &RecruitProposal) -> Result<(), RecruitError> {
        self.record_unresolved(proposal, RecruitAttemptState::Unknown)
    }

    fn record_unresolved(
        &mut self,
        proposal: &RecruitProposal,
        next: RecruitAttemptState,
    ) -> Result<(), RecruitError> {
        let PlannerPhase::InFlight { key, state, .. } = &mut self.phase else {
            return Err(RecruitError::Progress);
        };
        if *key != proposal.key || *state == RecruitAttemptState::Unknown {
            return Err(RecruitError::Progress);
        }
        *state = next;
        Ok(())
    }

    pub(crate) fn apply_independent_settlement(
        &mut self,
        settled: IndependentlySettledRecruitDraw,
    ) -> Result<(), RecruitError> {
        let PlannerPhase::InFlight { key, state, send_cursor } = &self.phase else {
            return Err(RecruitError::Progress);
        };
        if *key != settled.key || *state == RecruitAttemptState::Unknown
            || *send_cursor != Some(settled.send_cursor) || settled.post_cursor <= settled.send_cursor
        {
            return Err(RecruitError::Progress);
        }
        self.position.configured_cursor = self.position.configured_cursor
            .checked_add(1).ok_or(RecruitError::Progress)?;
        self.position.settled_draws = self.position.settled_draws
            .checked_add(1).ok_or(RecruitError::Progress)?;
        self.phase = PlannerPhase::Ready;
        Ok(())
    }

    fn consumption(
        &self,
        rule: &PoolRule,
        quota: FreeQuota,
        resources: &RecruitResources,
        current: ReadBoundary,
    ) -> Result<Result<Consumption, RecruitBlock>, RecruitError> {
        if rule.supports_free && quota.remaining > 0 {
            // Cooldown expiry never creates quota. Positive native quota wins;
            // key5 is the next free time, not a second permission boolean.
            return Ok(Ok(Consumption::Free {
                remaining_before: quota.remaining, next_free_at: quota.next_free_at,
            }));
        }
        if rule.id == 200 {
            let Some(wallet) = &resources.wallet else {
                return Ok(Err(RecruitBlock::Ambiguous(Ambiguous::MissingWallet)));
            };
            wallet.boundary.require_current(current)?;
            return Ok(if wallet.friendship >= rule.owned.quantity {
                Ok(Consumption::Friendship { asset_id: 14, quantity: rule.owned.quantity })
            } else {
                Err(RecruitBlock::NoResource(NoResource::Friendship))
            });
        }
        let Some(items) = &resources.items else {
            return Ok(Err(RecruitBlock::Ambiguous(Ambiguous::MissingOwnedInventory)));
        };
        items.boundary.require_current(current)?;
        let quantity = if rule.id == 100 { items.normal } else { items.high };
        if quantity >= u64::from(rule.owned.quantity) {
            return Ok(Ok(Consumption::OwnedItem {
                base_id: rule.owned.id, quantity: rule.owned.quantity,
            }));
        }
        let Some(cost) = &rule.diamonds else {
            return Ok(Err(RecruitBlock::NoResource(NoResource::OwnedItem(rule.owned.id))));
        };
        if !self.options.allow_gold {
            return Ok(Err(RecruitBlock::NoResource(NoResource::DiamondPermission)));
        }
        let Some(policy) = resources.diamond_policy else {
            return Ok(Err(RecruitBlock::Ambiguous(Ambiguous::MissingDiamondPolicy)));
        };
        if !policy.role_allows_diamonds {
            return Ok(Err(RecruitBlock::NoResource(NoResource::DiamondPermission)));
        }
        if policy.remaining_budget.is_some_and(|budget| budget < cost.quantity) {
            return Ok(Err(RecruitBlock::NoResource(NoResource::DiamondBudget)));
        }
        let Some(wallet) = &resources.wallet else {
            return Ok(Err(RecruitBlock::Ambiguous(Ambiguous::MissingWallet)));
        };
        wallet.boundary.require_current(current)?;
        if wallet.gold.checked_add(wallet.red_gold).is_none_or(|balance| balance < cost.quantity) {
            return Ok(Err(RecruitBlock::NoResource(NoResource::Diamonds)));
        }
        Ok(Ok(if wallet.red_gold > 0 {
            Consumption::CombinedDiamonds { asset_id: cost.id, total: cost.quantity }
        } else {
            Consumption::Diamonds { asset_id: cost.id, gold: cost.quantity, red_gold: 0 }
        }))
    }
    fn bounded_diamond_consumption(&self,rule:&PoolRule,resources:&RecruitResources,current:ReadBoundary)
        ->Result<Result<Consumption,RecruitBlock>,RecruitError> {
        let Some(cost)=&rule.diamonds else {return Err(RecruitError::Resources);};
        if !self.options.allow_gold {return Ok(Err(RecruitBlock::NoResource(NoResource::DiamondPermission)));}
        let Some(policy)=resources.diamond_policy else {return Ok(Err(RecruitBlock::Ambiguous(Ambiguous::MissingDiamondPolicy)));};
        if !policy.role_allows_diamonds {return Ok(Err(RecruitBlock::NoResource(NoResource::DiamondPermission)));}
        if policy.remaining_budget.is_some_and(|budget|budget<cost.quantity) {return Ok(Err(RecruitBlock::NoResource(NoResource::DiamondBudget)));}
        let Some(wallet)=&resources.wallet else {return Ok(Err(RecruitBlock::Ambiguous(Ambiguous::MissingWallet)));};
        wallet.boundary.require_current(current)?;
        if wallet.gold.checked_add(wallet.red_gold).is_none_or(|balance|balance<cost.quantity) {
            return Ok(Err(RecruitBlock::NoResource(NoResource::Diamonds)));
        }
        Ok(Ok(if wallet.red_gold>0 {Consumption::CombinedDiamonds {asset_id:cost.id,total:cost.quantity}}
            else {Consumption::Diamonds {asset_id:cost.id,gold:cost.quantity,red_gold:0}}))
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecruitReward { pub(crate) base_id: u32, pub(crate) num: u32 }

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecruitedPartner { pub(crate) partner_bid: u32, pub(crate) init_star: u8 }

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecruitedChips {
    pub(crate) partner_bid: u32,
    pub(crate) chip_bid: u32,
    pub(crate) chip_num: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DrawReply {
    group_id: u16,
    times: u8,
    flag: u32,
    rewards: Vec<RecruitReward>,
    partner_bids: Vec<RecruitedPartner>,
    partner_chips: Vec<RecruitedChips>,
    must_five_num: u16,
}

#[derive(Clone, Debug)]
pub(crate) struct RecruitResult {
    fact: NativeFact,
    pool: u16,
    flag: u32,
    rewards: Vec<RecruitReward>,
    partners: Vec<RecruitedPartner>,
    chips: Vec<RecruitedChips>,
    must_five_num: u16,
}

impl RecruitResult {
    pub(crate) fn from_native(codec: &Codec, packet: &Packet) -> Result<Self, RecruitError> {
        let fact = NativeFact::parse(codec, packet, 23201)?;
        let reply: DrawReply = serde_json::from_value(fact.data()?.clone())
            .map_err(|_| RecruitError::Result)?;
        if !ORDER.contains(&reply.group_id) || reply.times != 1
            || reply.rewards.len() > MAX_REWARDS || reply.partner_bids.len() > 1
            || reply.partner_chips.len() > MAX_REWARDS
            || reply.rewards.is_empty() && reply.partner_bids.is_empty() && reply.partner_chips.is_empty()
        {
            return Err(RecruitError::Result);
        }
        let mut rewards = BTreeSet::new();
        for row in &reply.rewards {
            if row.base_id == 0 || row.num == 0 || !rewards.insert(row.base_id) {
                return Err(RecruitError::Result);
            }
        }
        for row in &reply.partner_bids {
            if row.partner_bid == 0 || row.init_star == 0 {
                return Err(RecruitError::Result);
            }
        }
        let mut chips = BTreeSet::new();
        for row in &reply.partner_chips {
            if row.partner_bid == 0 || row.chip_bid == 0 || row.chip_num == 0
                || !chips.insert((row.partner_bid, row.chip_bid))
            {
                return Err(RecruitError::Result);
            }
        }
        Ok(Self { fact, pool: reply.group_id, flag: reply.flag,
            rewards: reply.rewards, partners: reply.partner_bids,
            chips: reply.partner_chips, must_five_num: reply.must_five_num })
    }

    pub(crate) fn matches_original(
        &self,
        proposal: &RecruitProposal,
        original_send_cursor: u64,
        actor_session: SessionNonce,
    ) -> Result<(), RecruitError> {
        if actor_session != proposal.boundary().session
            || original_send_cursor < proposal.boundary().through
            || self.fact.packet.sequence <= original_send_cursor || self.pool != proposal.pool
        {
            return Err(RecruitError::Result);
        }
        Ok(())
    }

    pub(crate) fn rewards(&self) -> &[RecruitReward] { &self.rewards }

    pub(crate) fn partners(&self) -> &[RecruitedPartner] { &self.partners }

    pub(crate) fn chips(&self) -> &[RecruitedChips] { &self.chips }

    pub(crate) fn evidence(&self) -> Value {
        json!({"native23201":self.fact.evidence(),"flag":self.flag,
            "mustFiveNum":self.must_five_num,"rewards":self.rewards,
            "partners":self.partners,"chips":self.chips,
            "independentCustodyEstablished":false,"independentConsumptionEstablished":false})
    }
}

#[derive(Clone, Debug)]
pub(crate) struct UncorrelatedRecruitTip {
    fact: NativeFact,
    message: String,
}

impl UncorrelatedRecruitTip {
    pub(crate) fn from_native(codec: &Codec, packet: &Packet) -> Result<Self, RecruitError> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Tip { msg: String }
        let fact = NativeFact::parse(codec, packet, 12741)?;
        let tip: Tip = serde_json::from_value(fact.data()?.clone())
            .map_err(|_| RecruitError::Packet)?;
        if tip.msg.is_empty() || tip.msg.len() > u16::MAX as usize {
            return Err(RecruitError::Packet);
        }
        Ok(Self { fact, message: tip.msg })
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({"native12741":self.fact.evidence(),"message":self.message,
            "correlatedRejection":false,"permitsRetry":false})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::encode_fields;
    use std::sync::Arc;

    fn codec() -> Codec { Codec::new(crate::PROTOCOL).unwrap() }

    fn packet(codec: &Codec, sequence: u64, command: u16, data: Value) -> Packet {
        let fields = codec.schema.recv.get(&command.to_string()).unwrap();
        let body = encode_fields(fields, &data, 0).unwrap();
        Packet { sequence, command, body: Arc::from(body), data: Some(data), tail: Arc::from([]) }
    }

    fn boundary() -> ReadBoundary {
        ReadBoundary::from_actor_read(SessionNonce::generate(), 5, 10, 1000).unwrap()
    }

    fn pool(id: u16, free: u32, next: u32) -> Value {
        json!({"group_id":id,"draw_list":[{"times":1,"kv_list":[
            {"key":4,"val":free,"str_val":""},{"key":5,"val":next,"str_val":""}]}]})
    }

    fn full(codec: &Codec, free: u32, next: u32) -> Packet {
        packet(codec, 6, 23200, json!({"recruit_list":[pool(100,free,next),
            pool(200,0,0),pool(300,free,next)],"is_share":0,"is_day_share":0,"must_five_num":0}))
    }

    fn observation(codec: &Codec, boundary: ReadBoundary, free: u32, next: u32) -> RecruitObservation {
        RecruitObservation::from_native_read(codec, &full(codec,free,next), &[], boundary).unwrap()
    }

    fn resources(boundary: ReadBoundary, normal: u64, high: u64, special: u64) -> RecruitResources {
        RecruitResources {
            items: Some(OwnedRecruitItems::from_actor_owned_inventory(boundary,normal,high,special)),
            wallet: Some(RecruitWallet::from_actor_wallet(boundary,1000,1000,0)),
            roster: Some(RecruitRoster::from_actor_full_roster(boundary,100,50,0).unwrap()),
            high_unlock: Some((boundary,true)),
            diamond_policy: Some(RecruitDiamondPolicy { role_allows_diamonds:true, remaining_budget:Some(220) }),
            daily_current: None,
        }
    }

    fn planner(value: Value) -> RecruitPlanner {
        let options = RecruitOptions::parse(Some(&value)).unwrap();
        RecruitPlanner::new(RecruitRules::bundled().unwrap(), options.clone(), RecruitBudget::manual(&options)).unwrap()
    }

    fn proposal(next: RecruitNext) -> RecruitProposal {
        match next { RecruitNext::Proposal(proposal) => *proposal, other => panic!("{other:?}") }
    }

    fn unavailable(next: RecruitNext) -> PreSendUnavailable {
        match next { RecruitNext::Unavailable(unavailable) => *unavailable, other => panic!("{other:?}") }
    }

    // This constructs only the pure state-model witness inside cfg(test).
    // It is not a native settlement verifier or an actor receipt producer.
    fn model_settled(planner: &mut RecruitPlanner, proposal: &RecruitProposal, post_cursor: u64) {
        planner.apply_independent_settlement(IndependentlySettledRecruitDraw {
            key: proposal.key, send_cursor: proposal.boundary().through, post_cursor,
        }).unwrap();
    }

    #[test]
    fn recruit_options_preserve_exact_raw_false_zero_and_hidden_fields() {
        let raw = json!({"high_times":0,"normal_times":0,"friend_times":0,
            "allow_gold":false,"dry_run":false,"hidden":{"keep":[false,0,null]}});
        let options = RecruitOptions::parse(Some(&raw)).unwrap();
        assert_eq!(options.original_values(),raw);
        assert_eq!(options.normalized_values(),raw);
        assert!(RecruitBudget::manual(&options).schedule().is_empty());
        assert!(matches!(planner(raw).propose(0,None,&RecruitResources::default(),None).unwrap(),
            RecruitNext::Idle(RecruitIdle::ZeroCounts)));
        assert_eq!(RecruitBudget::manual(&RecruitOptions::parse(None).unwrap()).schedule(), &[300,100,100]);
        let budget=RecruitBudget::manual(&RecruitOptions::parse(None).unwrap());
        let changed=RecruitOptions::parse(Some(&json!({"allow_gold":true}))).unwrap();
        assert!(RecruitPlanner::new(RecruitRules::bundled().unwrap(),changed,budget).is_err());
    }

    #[test]
    fn recruit_options_reject_bool_float_strings_null_negative_and_out_of_bounds() {
        for value in [json!(true),json!(1.0),json!("1"),Value::Null,json!(-1),json!(11)] {
            for field in ["high_times","normal_times","friend_times"] {
                let mut raw = json!({}); raw[field] = value.clone();
                assert!(RecruitOptions::parse(Some(&raw)).is_err());
            }
        }
        for value in [json!(0),json!("false"),Value::Null] {
            assert!(RecruitOptions::parse(Some(&json!({"allow_gold":value}))).is_err());
        }
        assert!(RecruitOptions::parse(Some(&Value::Null)).is_err());
    }

    #[test]
    fn recruit_strict_counts_and_single_order_never_ten_pull() {
        let options = RecruitOptions::parse(Some(&json!({"high_times":2,"normal_times":1,"friend_times":2}))).unwrap();
        assert_eq!(RecruitBudget::manual(&options).schedule(), &[300,300,100,200,200]);
        let c=codec(); let b=boundary(); let observation=observation(&c,b,0,0);
        let resources=resources(b,10,10,0);
        let p=proposal(planner(json!({"high_times":0,"normal_times":0,"friend_times":1}))
            .propose(0,Some(&observation),&resources,Some(b)).unwrap());
        assert_eq!(p.request_values(),json!({"group_id":200,"times":1,"recruit_type":4}));
        assert_eq!(p.consumption(),&Consumption::Friendship { asset_id:14,quantity:100 });
    }

    #[test]
    fn recruit_native_full_rejects_data_body_tail_schema_sequence_and_duplicate_faults() {
        let c=codec(); let b=boundary(); let original=full(&c,1,0);
        let mut bad=original.clone(); bad.data.as_mut().unwrap()["is_share"]=json!(1);
        assert!(RecruitObservation::from_native_read(&c,&bad,&[],b).is_err());
        let mut bad=original.clone(); bad.tail=Arc::from([1]);
        assert!(RecruitObservation::from_native_read(&c,&bad,&[],b).is_err());
        let mut bad=original.clone(); let mut body=bad.body.to_vec(); body.push(1); bad.body=Arc::from(body);
        assert!(RecruitObservation::from_native_read(&c,&bad,&[],b).is_err());
        let mut bad=original.clone(); bad.sequence=5;
        assert!(RecruitObservation::from_native_read(&c,&bad,&[],b).is_err());
        let mut wrong=codec(); wrong.schema.recv.get_mut("23200").unwrap()[0].name="other".into();
        assert!(RecruitObservation::from_native_read(&wrong,&original,&[],b).is_err());
        for field in ["pool","draw","kv"] {
            let mut data=original.data.clone().unwrap();
            match field {
                "pool" => { let row=data["recruit_list"][0].clone(); data["recruit_list"].as_array_mut().unwrap().push(row); },
                "draw" => { let row=data["recruit_list"][0]["draw_list"][0].clone(); data["recruit_list"][0]["draw_list"].as_array_mut().unwrap().push(row); },
                _ => { let row=data["recruit_list"][0]["draw_list"][0]["kv_list"][0].clone(); data["recruit_list"][0]["draw_list"][0]["kv_list"].as_array_mut().unwrap().push(row); },
            }
            let bad=packet(&c,6,23200,data);
            assert!(RecruitObservation::from_native_read(&c,&bad,&[],b).is_err());
        }
        let mut truncated=original; truncated.body=Arc::from(&truncated.body[..2]);
        assert!(RecruitObservation::from_native_read(&c,&truncated,&[],b).is_err());
    }

    #[test]
    fn recruit_latest_native_updates_override_cached_quota_and_do_not_invent_pools() {
        let c=codec(); let b=boundary(); let f=full(&c,1,0);
        let quota=packet(&c,7,23202,json!({"group_id":300,"free_cd_end":2000,"free_times":0}));
        let group=packet(&c,8,23204,json!({"recruit_group":[pool(300,0,3000)]}));
        let observed=RecruitObservation::from_native_read(&c,&f,&[quota.clone(),group.clone()],b).unwrap();
        assert_eq!(observed.pools[&300].single_quota(),Some(FreeQuota { remaining:0,next_free_at:3000 }));
        let p=proposal(planner(json!({"high_times":1,"normal_times":0}))
            .propose(0,Some(&observed),&resources(b,0,1,0),Some(b)).unwrap());
        assert!(matches!(p.consumption(),Consumption::OwnedItem { base_id:10403,.. }));
        assert!(RecruitObservation::from_native_read(&c,&f,&[group,quota],b).is_err());
        let missing=packet(&c,7,23202,json!({"group_id":0,"free_cd_end":0,"free_times":1}));
        assert!(RecruitObservation::from_native_read(&c,&f,&[missing],b).is_err());
        let missing=packet(&c,7,23204,json!({"recruit_group":[pool(999,1,0)]}));
        assert!(RecruitObservation::from_native_read(&c,&f,&[missing],b).is_err());
    }

    #[test]
    fn recruit_type_three_is_exact_220_diamonds_type_five_is_owned_special() {
        let c=codec(); let b=boundary(); let o=observation(&c,b,0,0);
        let special=Consumption::SpecialItem { base_id:10409,quantity:1 };
        assert_eq!(special.wire_type(),5);
        for options in [json!({"normal_times":0}),json!({"normal_times":0,"allow_gold":false}),
            json!({"normal_times":0,"allow_gold":true})] {
            let ordinary=proposal(planner(options)
                .propose(0,Some(&o),&resources(b,0,1,1),Some(b)).unwrap());
            assert_eq!(ordinary.consumption(),&Consumption::OwnedItem { base_id:10403,quantity:1 });
            assert_eq!(ordinary.request_values()["recruit_type"],json!(4));
        }
        let paid=proposal(planner(json!({"normal_times":0,"allow_gold":true}))
            .propose(0,Some(&o),&resources(b,0,0,1),Some(b)).unwrap());
        assert_eq!(paid.consumption(),&Consumption::Diamonds { asset_id:3,gold:220,red_gold:0 });
        assert_eq!(paid.request_values()["recruit_type"],json!(3));
        assert_eq!(paid.origin_packet().body,o.full.packet.body);
        for options in [json!({"normal_times":0}),json!({"normal_times":0,"allow_gold":false})] {
            let blocked=unavailable(planner(options)
                .propose(0,Some(&o),&resources(b,0,0,1),Some(b)).unwrap());
            assert!(matches!(blocked.reason(),RecruitBlock::NoResource(NoResource::DiamondPermission)));
        }
        let mut mixed=resources(b,0,0,0); mixed.wallet.as_mut().unwrap().red_gold=1;
        let combined=proposal(planner(json!({"normal_times":0,"allow_gold":true}))
            .propose(0,Some(&o),&mixed,Some(b)).unwrap());
        assert_eq!(combined.consumption(),&Consumption::CombinedDiamonds {asset_id:3,total:220});
        assert_eq!(combined.request_values()["recruit_type"],3);
        mixed.wallet.as_mut().unwrap().gold=0;
        mixed.wallet.as_mut().unwrap().red_gold=219;
        let blocked=unavailable(planner(json!({"normal_times":0,"allow_gold":true}))
            .propose(0,Some(&o),&mixed,Some(b)).unwrap());
        assert!(matches!(blocked.reason(),RecruitBlock::NoResource(NoResource::Diamonds)));
    }

    #[test]
    fn recruit_free_remaining_is_authoritative_cooldown_expiry_does_not_create_quota() {
        let c=codec(); let b=boundary(); let free=observation(&c,b,1,2000);
        let mut p=planner(json!({"normal_times":1})); let r=resources(b,0,0,0);
        let first=proposal(p.propose(0,Some(&free),&r,Some(b)).unwrap());
        assert!(matches!(first.consumption(),
            Consumption::Free { remaining_before:1,next_free_at:2000 }));
        assert!(matches!(p.propose(0,Some(&free),&r,Some(b)).unwrap(),
            RecruitNext::Blocked(RecruitBlock::AttemptUnresolved(RecruitAttemptState::Prepared))));
        p.record_handoff(&first,b.through,b).unwrap();
        model_settled(&mut p,&first,11);
        assert!(matches!(p.propose(1,Some(&free),&r,Some(b)).unwrap(),
            RecruitNext::Blocked(RecruitBlock::ObservationAlreadyProposed)));
        let expired=observation(&c,b,0,999);
        let blocked=unavailable(planner(json!({"normal_times":0}))
            .propose(0,Some(&expired),&r,Some(b)).unwrap());
        assert!(matches!(blocked.reason(),RecruitBlock::NoResource(NoResource::DiamondPermission)));
        let other=ReadBoundary::from_actor_read(SessionNonce::generate(),5,10,1000).unwrap();
        assert!(planner(json!({})).propose(0,Some(&free),&r,Some(other)).is_err());
    }

    fn daily_packet(c:&Codec, finish:u8, value:u32, target:u32) -> Packet {
        packet(c,7,10400,json!({"quest_list":[{"id":90003,"finish":finish,
            "accept_time":0,"progress":[{"id":1,"finish":0,"target":0,
            "target_val":target,"value":value,"ext_data":[]}]}]}))
    }

    #[test]
    fn recruit_daily_budget_caps_deficit_preserves_zero_manual_remains_independent() {
        let c=codec(); let b=boundary(); let options=RecruitOptions::parse(None).unwrap();
        let d=DailyRecruitObservation::from_native_read(&c,&daily_packet(&c,0,2,3),b).unwrap();
        assert_eq!(RecruitBudget::daily(&options,&d).schedule(),&[300]);
        assert_eq!(RecruitBudget::daily_after_high(&options,&d).schedule(),&[100]);
        let high_done=DailyRecruitObservation::from_native_read(&c,&daily_packet(&c,0,1,3),b).unwrap();
        assert_eq!(RecruitBudget::daily_after_high(&options,&high_done).schedule(),&[100,100]);
        let zeros=RecruitOptions::parse(Some(&json!({"high_times":0,"normal_times":2}))).unwrap();
        assert_eq!(RecruitBudget::daily(&zeros,&d).schedule(),&[100]);
        let completed=DailyRecruitObservation::from_native_read(&c,&daily_packet(&c,1,3,3),b).unwrap();
        let budget=RecruitBudget::daily(&options,&completed);
        assert!(budget.schedule().is_empty());
        assert!(matches!(RecruitPlanner::new(RecruitRules::bundled().unwrap(),options.clone(),budget).unwrap()
            .propose(0,None,&RecruitResources::default(),None).unwrap(),RecruitNext::Idle(RecruitIdle::DailyAlreadyComplete)));
        assert_eq!(RecruitBudget::manual(&options).schedule(),&[300,100,100]);
        for (finish,value,target) in [(0,3,3),(0,0,0),(0,1,4),(3,0,3)] {
            assert!(DailyRecruitObservation::from_native_read(&c,&daily_packet(&c,finish,value,target),b).is_err());
        }
        let missing=packet(&c,7,10400,json!({"quest_list":[]}));
        assert!(DailyRecruitObservation::from_native_read(&c,&missing,b).is_err());
    }

    #[test]
    fn recruit_resource_failure_unlock_and_cleanup_remain_distinct_and_dry_is_read_only() {
        let c=codec(); let b=boundary(); let o=observation(&c,b,0,0);
        let mut r=resources(b,0,0,0); r.high_unlock=Some((b,false));
        let blocked=unavailable(planner(json!({})).propose(0,Some(&o),&r,Some(b)).unwrap());
        assert!(matches!(blocked.reason(),RecruitBlock::NotUnlocked { pool:300,dungeon:10020 }));
        r.high_unlock=Some((b,true)); r.items.as_mut().unwrap().high=1; r.roster=None;
        assert!(matches!(planner(json!({})).propose(0,Some(&o),&r,Some(b)).unwrap(),
            RecruitNext::Blocked(RecruitBlock::NeedFullRoster(_))));
        r.roster=Some(RecruitRoster::from_actor_full_roster(b,100,99,0).unwrap());
        assert!(matches!(planner(json!({})).propose(0,Some(&o),&r,Some(b)).unwrap(),
            RecruitNext::Blocked(RecruitBlock::NeedProtectedCleanup(_))));
        r.roster=Some(RecruitRoster::from_actor_full_roster(b,100,50,0).unwrap());
        let blocked=unavailable(planner(json!({"high_times":0,"normal_times":1}))
            .propose(0,Some(&o),&r,Some(b)).unwrap());
        assert!(matches!(blocked.reason(),RecruitBlock::NoResource(NoResource::OwnedItem(10401))));
        r.items=None; r.wallet=None;
        assert!(matches!(planner(json!({"dry_run":true})).propose(0,Some(&o),&r,Some(b)).unwrap(),
            RecruitNext::Idle(RecruitIdle::DryRun { planned_draws:3 })));
    }

    #[test]
    fn recruit_daily_continuation_requires_new_matching_progress_without_resetting_pool_order() {
        let c=codec(); let b=boundary(); let options=RecruitOptions::parse(None).unwrap();
        let initial=DailyRecruitObservation::from_native_read(&c,&daily_packet(&c,0,0,3),b).unwrap();
        let mut planner=RecruitPlanner::new(RecruitRules::bundled().unwrap(),options.clone(),
            RecruitBudget::daily(&options,&initial)).unwrap();
        let first_observation=observation(&c,b,1,0);
        let first=proposal(planner.propose(0,Some(&first_observation),&resources(b,10,10,0),Some(b)).unwrap());
        planner.record_handoff(&first,b.through,b).unwrap();
        model_settled(&mut planner,&first,11);
        let current=ReadBoundary::from_actor_read(b.session,10,15,1001).unwrap();
        let mut full=full(&c,0,0); full.sequence=11;
        let o=RecruitObservation::from_native_read(&c,&full,&[],current).unwrap();
        let mut r=resources(current,10,10,0);
        assert!(planner.propose(1,Some(&o),&r,Some(current)).is_err());
        let mut changed=daily_packet(&c,0,2,3); changed.sequence=12;
        r.daily_current=Some(DailyRecruitObservation::from_native_read(&c,&changed,current).unwrap());
        assert!(planner.propose(1,Some(&o),&r,Some(current)).is_err());
        let mut progress=daily_packet(&c,0,1,3); progress.sequence=12;
        r.daily_current=Some(DailyRecruitObservation::from_native_read(&c,&progress,current).unwrap());
        let p=proposal(planner.propose(1,Some(&o),&r,Some(current)).unwrap());
        assert_eq!(p.pool(),100);
        assert_eq!(p.request_values()["times"],json!(1));
    }

    #[test]
    fn recruit_manual_confirmed_unavailable_high_skips_to_normal_then_friend_without_settled_credit() {
        let c=codec();
        for high_unlocked in [false,true] {
            let b=boundary(); let o=observation(&c,b,0,0);
            let mut p=planner(json!({"high_times":1,"normal_times":1,"friend_times":1}));
            let mut r=resources(b,1,0,9); r.high_unlock=Some((b,high_unlocked));
            let skipped=unavailable(p.propose(0,Some(&o),&r,Some(b)).unwrap());
            assert!(matches!(skipped.reason(),RecruitBlock::NotUnlocked { .. } | RecruitBlock::NoResource(_)));
            assert!(matches!(p.propose(1,Some(&o),&r,Some(b)).unwrap(),
                RecruitNext::Blocked(RecruitBlock::PreSendDecisionAwaitingSkip)));
            let changed=ReadBoundary::from_actor_read(b.session,5,11,1001).unwrap();
            assert!(p.skip_pre_send_unavailable(&skipped,changed).is_err());
            p.skip_pre_send_unavailable(&skipped,b).unwrap();
            assert_eq!(p.position().configured_cursor(),1);
            assert_eq!(p.position().settled_draws(),0);
            assert_eq!(p.budget.schedule(),&[300,100,200]);
            let normal=proposal(p.propose(1,Some(&o),&r,Some(b)).unwrap());
            assert_eq!(normal.pool(),100);
            p.record_handoff(&normal,b.through,b).unwrap();
            model_settled(&mut p,&normal,11);
            let current=ReadBoundary::from_actor_read(b.session,10,20,1001).unwrap();
            let mut f=full(&c,0,0); f.sequence=12;
            let next=RecruitObservation::from_native_read(&c,&f,&[],current).unwrap();
            let r=resources(current,0,0,9);
            let friend=proposal(p.propose(2,Some(&next),&r,Some(current)).unwrap());
            assert_eq!(friend.pool(),200);
            p.record_handoff(&friend,current.through,current).unwrap();
            model_settled(&mut p,&friend,21);
            assert_eq!(p.position().configured_cursor(),3);
            assert_eq!(p.position().settled_draws(),2);
            assert!(matches!(p.propose(3,None,&RecruitResources::default(),None).unwrap(),
                RecruitNext::Idle(RecruitIdle::BudgetExhausted { configured_entries:3,settled_draws:2 })));
            assert_eq!(p.progress_evidence()["skipped"].as_array().unwrap().len(),1);
        }
    }

    #[test]
    fn recruit_daily_unavailable_skip_uses_settled_count_not_configured_cursor_for_90003() {
        let c=codec(); let b=boundary(); let o=observation(&c,b,0,0);
        let options=RecruitOptions::parse(Some(&json!({"high_times":1,"normal_times":1,"friend_times":1}))).unwrap();
        let initial=DailyRecruitObservation::from_native_read(&c,&daily_packet(&c,0,0,3),b).unwrap();
        let budget=RecruitBudget::daily(&options,&initial);
        assert_eq!(budget.schedule(),&[300,100,200]);
        let mut p=RecruitPlanner::new(RecruitRules::bundled().unwrap(),options,budget).unwrap();
        let r=resources(b,1,0,1);
        let skipped=unavailable(p.propose(0,Some(&o),&r,Some(b)).unwrap());
        p.skip_pre_send_unavailable(&skipped,b).unwrap();
        assert_eq!(p.position().settled_draws(),0);
        let normal=proposal(p.propose(1,Some(&o),&r,Some(b)).unwrap());
        assert_eq!(normal.pool(),100);
        p.record_handoff(&normal,b.through,b).unwrap();
        model_settled(&mut p,&normal,11);
        let current=ReadBoundary::from_actor_read(b.session,10,20,1001).unwrap();
        let mut f=full(&c,0,0); f.sequence=12;
        let next=RecruitObservation::from_native_read(&c,&f,&[],current).unwrap();
        let mut progress=daily_packet(&c,0,1,3); progress.sequence=13;
        let mut r=resources(current,0,0,1);
        r.daily_current=Some(DailyRecruitObservation::from_native_read(&c,&progress,current).unwrap());
        let friend=proposal(p.propose(2,Some(&next),&r,Some(current)).unwrap());
        assert_eq!(friend.pool(),200);
        assert_eq!(friend.settled_before,1);
        p.record_handoff(&friend,current.through,current).unwrap();
        model_settled(&mut p,&friend,21);
        assert_eq!(p.position().settled_draws(),2);
        assert_eq!(p.budget.schedule(),&[300,100,200]);
        assert!(matches!(p.propose(3,None,&RecruitResources::default(),None).unwrap(),
            RecruitNext::Idle(RecruitIdle::BudgetExhausted { configured_entries:3,settled_draws:2 })));
    }

    #[test]
    fn recruit_prepared_sent_pending_unknown_cannot_skip_fallback_or_forge_progress() {
        let c=codec(); let b=boundary(); let o=observation(&c,b,0,0);
        let mut other=planner(json!({"normal_times":0}));
        let foreign=unavailable(other.propose(0,Some(&o),&resources(b,0,0,1),Some(b)).unwrap());
        let mut p=planner(json!({"high_times":1,"normal_times":1}));
        let selected=proposal(p.propose(0,Some(&o),&resources(b,1,1,1),Some(b)).unwrap());
        assert!(p.skip_pre_send_unavailable(&foreign,b).is_err());
        assert!(matches!(p.propose(1,None,&RecruitResources::default(),None).unwrap(),
            RecruitNext::Blocked(RecruitBlock::AttemptUnresolved(RecruitAttemptState::Prepared))));
        p.record_handoff(&selected,b.through,b).unwrap();
        assert!(matches!(p.propose(1,None,&RecruitResources::default(),None).unwrap(),
            RecruitNext::Blocked(RecruitBlock::AttemptUnresolved(RecruitAttemptState::Sent))));
        p.record_pending(&selected).unwrap();
        assert!(p.skip_pre_send_unavailable(&foreign,b).is_err());
        assert!(matches!(p.propose(1,None,&RecruitResources::default(),None).unwrap(),
            RecruitNext::Blocked(RecruitBlock::AttemptUnresolved(RecruitAttemptState::Pending))));
        p.record_unknown(&selected).unwrap();
        assert!(p.skip_pre_send_unavailable(&foreign,b).is_err());
        assert!(p.record_pending(&selected).is_err());
        assert!(p.apply_independent_settlement(IndependentlySettledRecruitDraw {
            key:selected.key,send_cursor:b.through,post_cursor:11,
        }).is_err());
        assert!(matches!(p.propose(1,None,&RecruitResources::default(),None).unwrap(),
            RecruitNext::Blocked(RecruitBlock::AttemptUnresolved(RecruitAttemptState::Unknown))));
        assert_eq!(p.position().configured_cursor(),0);
        assert_eq!(p.position().settled_draws(),0);
    }

    #[test]
    fn recruit_owned_inventory_wallet_and_policy_failures_are_explicit() {
        let c=codec(); let b=boundary(); let o=observation(&c,b,0,0);
        let mut r=resources(b,0,0,0);
        r.wallet.as_mut().unwrap().friendship=99;
        let blocked=unavailable(planner(json!({"high_times":0,"normal_times":0,"friend_times":1}))
            .propose(0,Some(&o),&r,Some(b)).unwrap());
        assert!(matches!(blocked.reason(),RecruitBlock::NoResource(NoResource::Friendship)));
        r.diamond_policy.as_mut().unwrap().remaining_budget=Some(219);
        let blocked=unavailable(planner(json!({"normal_times":0,"allow_gold":true}))
            .propose(0,Some(&o),&r,Some(b)).unwrap());
        assert!(matches!(blocked.reason(),RecruitBlock::NoResource(NoResource::DiamondBudget)));
        r.diamond_policy.as_mut().unwrap().remaining_budget=None;
        r.wallet.as_mut().unwrap().gold=219;
        let blocked=unavailable(planner(json!({"normal_times":0,"allow_gold":true}))
            .propose(0,Some(&o),&r,Some(b)).unwrap());
        assert!(matches!(blocked.reason(),RecruitBlock::NoResource(NoResource::Diamonds)));
        r.items=None;
        assert!(matches!(planner(json!({"normal_times":0,"allow_gold":true}))
            .propose(0,Some(&o),&r,Some(b)).unwrap(),
            RecruitNext::Blocked(RecruitBlock::Ambiguous(Ambiguous::MissingOwnedInventory))));
    }

    #[test]
    fn recruit_unknown_native_kv_are_retained_and_known_missing_or_bounds_fail() {
        let c=codec(); let b=boundary(); let mut full=full(&c,1,0);
        let mut data=full.data.clone().unwrap();
        data["recruit_list"][0]["draw_list"][0]["kv_list"].as_array_mut().unwrap()
            .push(json!({"key":900,"val":17,"str_val":"retained extension"}));
        full=packet(&c,6,23200,data.clone());
        let o=RecruitObservation::from_native_read(&c,&full,&[],b).unwrap();
        assert_eq!(o.evidence()["full"]["data"],data);
        data["recruit_list"][0]["draw_list"][0]["kv_list"]=json!([]);
        let missing=RecruitObservation::from_native_read(&c,&packet(&c,6,23200,data),&[],b).unwrap();
        assert!(matches!(planner(json!({"high_times":0,"normal_times":1}))
            .propose(0,Some(&missing),&resources(b,1,0,0),Some(b)).unwrap(),
            RecruitNext::Blocked(RecruitBlock::Ambiguous(Ambiguous::MissingSingleQuota))));
        let mut excessive=full.data.clone().unwrap();
        excessive["recruit_list"][0]["draw_list"][0]["kv_list"]=
            Value::Array((1..=65).map(|key|json!({"key":key,"val":0,"str_val":""})).collect());
        assert!(RecruitObservation::from_native_read(&c,&packet(&c,6,23200,excessive),&[],b).is_err());
        let mut zero=full.data.clone().unwrap(); zero["recruit_list"][0]["group_id"]=json!(0);
        assert!(RecruitObservation::from_native_read(&c,&packet(&c,6,23200,zero),&[],b).is_err());
    }

    fn draw_result(c:&Codec,sequence:u64,flag:u32) -> Packet {
        packet(c,sequence,23201,json!({"group_id":300,"times":1,"flag":flag,
            "rewards":[{"base_id":22,"num":5000}],
            "partner_bids":[{"partner_bid":30301,"init_star":3}],
            "partner_chips":[],"must_five_num":0}))
    }

    #[test]
    fn recruit_native_result_flag_is_not_code_and_matching_is_not_settlement() {
        let c=codec(); let b=boundary(); let o=observation(&c,b,1,0);
        let p=proposal(planner(json!({"normal_times":0})).propose(0,Some(&o),&resources(b,0,0,0),Some(b)).unwrap());
        for flag in [0,1,4,u32::MAX] {
            let result=RecruitResult::from_native(&c,&draw_result(&c,11,flag)).unwrap();
            result.matches_original(&p,10,b.session).unwrap();
            assert_eq!(result.flag,flag);
            assert_eq!(result.partners().len(),1);
            assert!(!result.evidence()["independentCustodyEstablished"].as_bool().unwrap());
        }
        let stale=RecruitResult::from_native(&c,&draw_result(&c,10,0)).unwrap();
        assert!(stale.matches_original(&p,10,b.session).is_err());
        let result=RecruitResult::from_native(&c,&draw_result(&c,11,0)).unwrap();
        assert!(result.matches_original(&p,10,SessionNonce::generate()).is_err());
    }

    #[test]
    fn recruit_native_result_rejects_empty_duplicate_invalid_pool_times_and_entries() {
        let c=codec(); let original=draw_result(&c,11,0);
        let mut cases=Vec::new();
        let mut empty=original.data.clone().unwrap(); empty["rewards"]=json!([]); empty["partner_bids"]=json!([]); cases.push(empty);
        for (field,value) in [("group_id",json!(0)),("group_id",json!(400)),("times",json!(10))] {
            let mut data=original.data.clone().unwrap(); data[field]=value; cases.push(data);
        }
        let mut duplicate=original.data.clone().unwrap(); duplicate["rewards"]=json!([{"base_id":22,"num":1},{"base_id":22,"num":2}]); cases.push(duplicate);
        let mut zero=original.data.clone().unwrap(); zero["partner_bids"][0]["init_star"]=json!(0); cases.push(zero);
        let mut zero=original.data.clone().unwrap(); zero["partner_chips"]=json!([{"partner_bid":1,"chip_bid":2,"chip_num":0}]); cases.push(zero);
        for data in cases { assert!(RecruitResult::from_native(&c,&packet(&c,11,23201,data)).is_err()); }
    }

    #[test]
    fn recruit_global_tip_is_never_a_correlated_rejection_or_retry_permission() {
        let c=codec(); let tip=UncorrelatedRecruitTip::from_native(&c,
            &packet(&c,11,12741,json!({"msg":"今日免費次數已用完"}))).unwrap();
        assert_eq!(tip.evidence()["correlatedRejection"],json!(false));
        assert_eq!(tip.evidence()["permitsRetry"],json!(false));
        assert!(RecruitResult::from_native(&c,&packet(&c,11,12741,json!({"msg":"other"}))).is_err());
    }
}
