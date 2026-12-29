//! Free reward engines with durable single-use permits and independent state confirmation.
mod chests;
mod daily_adapters;
pub(crate) mod daily_submission;
mod drama;
mod elite_ranks;
mod festival;
mod friends;
mod funds;
#[cfg(test)]
pub(crate) mod guildwar_box;
mod hallows;
mod homepet;
pub(crate) mod hotel_date;
mod idle;
pub(crate) use idle::validate_idle_terminal_raw;
mod lucky;
pub(crate) use drama::valid_reward_id as valid_drama_reward;
pub(crate) use elite_ranks::valid_rank_level as valid_elite_rank;
pub use festival::{Options as FestivalOptions, Target as FestivalTarget};
pub use friends::Options as FriendOptions;
pub(crate) use hallows::valid_task_id as valid_hallows_task;
pub use homepet::Options as HomePetOptions;
pub(crate) use lucky::valid_reward_id as valid_lucky_reward;
pub(crate) mod dispatch_claim;
pub(crate) mod phase_facts;
pub(crate) mod dispatch_claim_native;
mod dispatch_claim_statistics;
mod dispatch_result;
mod gapscan;
mod gift_codes;
mod login_rewards;
mod mail;
mod new_order;
mod pvp_overview;
mod replays;
mod seven_goals;
mod shops;
pub use shops::Options as ShopOptions;
pub(crate) use shops::treasure_progress;
mod task_rewards;
// This is only a consistency check for a zero-cost action. It cannot settle a debit.
pub(crate) fn activity_chest_credit(before:&Value,after:&Value,old:u32,new:u32)->Option<u32>{
    let (start,0)=task_rewards::credited_activity(before.clone()).ok()? else{return None};
    let (end,0)=task_rewards::preserves_credited(before,after).ok()? else{return None};
    if u32::from(start)!=old || u32::from(end)!=new || end<=start {return None;}
    match (start,end) {
        (0..=24,25..=49)=>Some(20),
        (25..=49,50..=74)=>Some(30),
        (50..=74,75..=99)=>Some(50),
        _=>None,
    }
}
mod theme_rewards;
use crate::{
    codec::Codec,
    login::gateway::Role,
    receipts::{FreeAction, Journal},
    run_scope::{Constraints, NativeClockUse, NativeTime, RunScope, SendGuard},
    transport::{Effect, RequestSpec, Session},
};
pub use new_order::{
    LevelTarget as NewOrderLevelTarget, Options as NewOrderOptions,
    TaskTarget as NewOrderTaskTarget,
};
pub use pvp_overview::Options as PvpOptions;
pub use replays::{Options as ReplayOptions, Target as ReplayTarget};
use serde::{ser::SerializeStruct, Deserialize, Serialize};
use serde_json::{json, Value};
pub(crate) use seven_goals::{
    valid_level_id as valid_seven_goal_level, valid_task_id as valid_seven_goal_task,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc,Mutex},
    time::Duration,
};
pub(crate) use theme_rewards::valid_group as valid_theme_group;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Completed,
    Ready,
    Queried,
    Skipped,
    Failed,
    Pending,
    Deferred,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ObservationState {
    Info,
    Pending,
    Ready,
    Failed,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Observation {
    pub label: String,
    pub state: ObservationState,
    pub detail: String,
}
#[derive(Debug)]
pub struct ResultSummary {
    pub task: &'static str,
    pub kind: Kind,
    pub done: usize,
    pub remaining_rewards: usize,
    pub detail: String,
    pub evidence: Vec<Value>,
    pub observations: Vec<Observation>,
}
impl Serialize for ResultSummary {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let unknown = crate::history::Verification::from_summary(self)
            .is_some_and(|proof| proof.write_result_unknown);
        let mut row = serializer.serialize_struct("ResultSummary", if unknown { 8 } else { 7 })?;
        row.serialize_field("task", self.task)?;
        row.serialize_field("kind", &self.kind)?;
        row.serialize_field("done", &self.done)?;
        row.serialize_field("remainingRewards", &self.remaining_rewards)?;
        row.serialize_field("detail", &self.detail)?;
        row.serialize_field("evidence", &self.evidence)?;
        row.serialize_field("observations", &self.observations)?;
        if unknown {
            row.serialize_field("writeResultUnknown", &true)?;
        }
        row.end()
    }
}
impl ResultSummary {
    pub(crate) fn basic_write_unresolved(&self) -> bool {
        if self.task == "actdaily" {
            return self.evidence.iter().any(|fact|
                matches!(fact["phase"].as_str(), Some("dailySubmissions" | "activityChests"))
                    && fact["result"]["evidence"].as_array()
                        .is_some_and(|rows| rows.iter().any(Self::basic_attempt_unresolved)));
        }
        matches!(
            self.task,
            "sign" | "dailygift" | "online" | "goldtouch" | "mail" | "hangji"
                | "friendenergy" | "festival" | "orderact" | "mainquest" | "feat"
                | "actbox" | "actchest"
        )
            && self.evidence.iter().any(Self::basic_attempt_unresolved)
    }
    fn basic_attempt_unresolved(fact: &Value) -> bool {
        fact["attempted"] == true && fact["confirmed"] != true
            && fact["notSent"] != true && fact["rejected"] != true
    }
    fn new(task: &'static str) -> Self {
        Self {
            task,
            kind: Kind::Ready,
            done: 0,
            remaining_rewards: 0,
            detail: String::new(),
            evidence: vec![],
            observations: vec![],
        }
    }
    fn failed(mut self, cause: String) -> Self {
        self.kind = Kind::Failed;
        self.detail = cause;
        self
    }
    pub(crate) fn failure(task: &'static str, cause: String) -> Self {
        Self::new(task).failed(cause)
    }
    pub(crate) fn queried(
        task: &'static str,
        detail: String,
        observations: Vec<Observation>,
    ) -> Self {
        Self {
            kind: Kind::Queried,
            detail,
            observations,
            ..Self::new(task)
        }
    }
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
struct Sign {
    day: u8,
    status: u8,
}
fn sign(value: Value) -> Result<Sign, String> {
    let state: Sign = serde_json::from_value(value).map_err(|_| "每日簽到状态不完整")?;
    if state.status > 2 {
        return Err("每日簽到状态无效，未领取".into());
    }
    Ok(state)
}
#[derive(Deserialize)]
struct Online {
    time: u32,
    list: Vec<Claimed>,
}
#[derive(Deserialize)]
struct Claimed {
    time: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct Point {
    ref_time: u32,
    camp_type: u8,
    list: Vec<PointRow>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct PointRow {
    id: u8,
    price: u16,
    gain: u32,
    num: u8,
    max: u8,
}
fn tiers() -> Vec<(u8, u32)> {
    serde_json::from_str::<Value>(include_str!("../../../data/reward-contract.json"))
        .and_then(|value| serde_json::from_value(value["onlineTiers"].clone()))
        .expect("public online reward contract")
}
fn online(value: Value) -> Result<(u32, BTreeSet<u32>), String> {
    let current: Online = serde_json::from_value(value).map_err(|_| "在线奖励状态不完整")?;
    let known: BTreeSet<_> = tiers().into_iter().map(|(_, seconds)| seconds).collect();
    let mut claimed = BTreeSet::new();
    for row in current.list {
        if !known.contains(&row.time) || row.time > current.time || !claimed.insert(row.time) {
            return Err("在线奖励已领档位未知、重复或时间不符".into());
        }
    }
    Ok((current.time, claimed))
}
fn points(value: Value) -> Result<(Point, BTreeMap<u8, PointRow>), String> {
    let mut current: Point = serde_json::from_value(value).map_err(|_| "点金状态不完整")?;
    let mut rows = BTreeMap::new();
    for row in &current.list {
        if !(1..=3).contains(&row.id)
            || row.num > row.max
            || rows.insert(row.id, row.clone()).is_some()
        {
            return Err("点金档位未知、重复或次数无效".into());
        }
    }
    if current.camp_type > 1
        || rows.len() != 3
        || rows[&1].price != 0
        || rows[&1].max > 3
        || rows[&1].gain == 0
    {
        return Err("免费点金价格、次数或收益未确认，未操作".into());
    }
    current.list.sort_by_key(|row| row.id);
    Ok((current, rows))
}
fn daily_gift(value: &Value) -> Result<u8, String> {
    value
        .get("status")
        .and_then(Value::as_u64)
        .filter(|n| *n <= 1)
        .map(|n| n as u8)
        .ok_or("每日礼包状态无效".into())
}
pub(crate) fn free_point_usage(value: Value) -> Result<(u8, u8), String> {
    let (_, rows) = points(value)?;
    Ok((rows[&1].num, rows[&1].max))
}
fn point_observation_matches(
    before: &Value,
    first: &Value,
    second: &Value,
) -> Result<(u8, u8), String> {
    let (before, old) = points(before.clone())?;
    let (after, new) = points(first.clone())?;
    let (repeated, _) = points(second.clone())?;
    if after != repeated
        || after.ref_time != before.ref_time
        || after.camp_type != before.camp_type
        || old[&1].num >= old[&1].max
        || new[&1].num != old[&1].num + 1
        || new[&1].max != old[&1].max
        || new[&1].gain != old[&1].gain
        || new[&2] != old[&2]
        || new[&3] != old[&3]
    {
        return Err("点金次数、刷新批次或付费档不匹配，保留原未确认记录".into());
    }
    Ok((old[&1].num, new[&1].num))
}

#[path="free_rewards/daily_complete.rs"]
pub(crate) mod daily_complete;
#[path="free_rewards/festivalclaim_native.rs"]
pub(crate) mod festivalclaim_native;
#[path="free_rewards/daily_finalizer.rs"]
pub(crate) mod daily_finalizer;
pub struct Engine<'a> {
    session: &'a Session,
    journal: &'a Journal,
    identity: &'a str,
    cancel: &'a CancellationToken,
    codec: &'static Codec,
    last_clock: Mutex<Option<NativeTime>>,
    dispatch_guard:Option<std::sync::Arc<crate::transport::dispatch_actor_read::PhaseGuard>>,
    daily:Option<std::sync::Arc<crate::receipts::daily_complete::DailyTrack>>,
    daily_journal:Option<Journal>,
    dispatch_receipts:Option<std::sync::Arc<crate::settings::daily_complete::FreeJournalCustody>>,
    joint_idle_lock:Option<std::sync::Arc<crate::legacy_idle::Guard>>,
    composite:Option<std::sync::Arc<crate::receipts::festivalclaim::CompositeTrack>>,
    composite_journal:Option<Journal>,
    full_approval: bool,
}
impl<'a> Engine<'a> {
    pub fn new(
        session: &'a Session,
        journal: &'a Journal,
        identity: &'a str,
        cancel: &'a CancellationToken,
    ) -> Result<Self, String> {
        Ok(Self {
            session,
            journal,
            identity,
            cancel,
            codec: Codec::bundled().map_err(|_| "协议目录不可用")?,
            last_clock: Mutex::new(None),
            dispatch_guard:None,
            daily:None,daily_journal:None,dispatch_receipts:None,joint_idle_lock:None,composite:None,composite_journal:None,
            full_approval: false,
        })
    }
    pub fn with_full_approval(mut self, enabled: bool) -> Self {
        self.full_approval = enabled;
        self
    }
    pub(crate) fn with_joint_idle_lock(mut self,lock:std::sync::Arc<crate::legacy_idle::Guard>,role:&crate::login::gateway::Role)->Result<Self,String>{
        self.bind_daily_idle_lock(lock,role)?;Ok(self)
    }
    fn bind_daily_idle_lock(&mut self,lock:std::sync::Arc<crate::legacy_idle::Guard>,role:&crate::login::gateway::Role)->Result<(),String>{
        let step=self.daily.as_ref().ok_or("Original daily idle track missing")?.step();
        if self.composite.is_some()||step.key()!="hangji"||step.rid()!=role.rid||step.server()!=role.server_id||self.dispatch_guard.is_some()||self.joint_idle_lock.is_some(){return Err("Original independent idle lock is not bound to its actual Step".into());}
        lock.check(role.rid,&role.server_id)?;self.joint_idle_lock=Some(lock);Ok(())
    }
    pub(crate) fn with_dispatch_receipts(mut self,custody:std::sync::Arc<crate::settings::daily_complete::FreeJournalCustody>)->Result<Self,String>{
        if self.composite.is_some()||custody.path()!=self.journal.path_for_daily(){return Err("Foreign original dispatch phase receipt file".into());}custody.current()?;self.dispatch_receipts=Some(custody);Ok(self)
    }
    fn prepare_dispatch_phase_receipts(&self)->Result<(),String>{if let Some(custody)=&self.dispatch_receipts{self.journal.prepare_dispatch_phase_receipts(custody)?;}Ok(())}
    pub(crate) fn with_dispatch_guard(
        mut self,guard:crate::transport::dispatch_actor_read::PhaseGuard,
    )->Self {
        self.dispatch_guard=Some(std::sync::Arc::new(guard));
        self
    }
    fn mutation_scope(
        &self,
        role: &crate::login::gateway::Role,
        started: i64,
    ) -> Result<crate::run_scope::RunScope, String> {
        self.check()?;
        let observation = self
            .last_clock
            .lock()
            .map_err(|_| "原生时间来源不可用")?
            .clone()
            .ok_or("原生时间来源缺失")?;
        crate::run_scope::RunScope::from_native(self.session, role, started, &observation)
    }
    async fn mutation_guard(
        &self,
        scope: &crate::run_scope::RunScope,
        constraints: &crate::run_scope::Constraints,
    ) -> Result<crate::run_scope::SendGuard, String> {
        self.mutation_guard_with_clock(scope, constraints, NativeClockUse::MutationPreparation).await
    }
    async fn mutation_guard_with_clock(
        &self,
        scope: &crate::run_scope::RunScope,
        constraints: &crate::run_scope::Constraints,
        purpose: NativeClockUse,
    ) -> Result<crate::run_scope::SendGuard, String> {
        if let Some(guard) = &self.dispatch_guard {
            constraints.hold_dispatch_phase(std::sync::Arc::clone(guard))?;
        }
        if let Some(track)=&self.daily{constraints.hold_complete_daily(track.step().clone())?;}
        if let Some(lock)=&self.joint_idle_lock{constraints.hold_joint_idle_lock(lock.clone())?;}
        if let Some(track)=&self.composite{constraints.hold_festivalclaim(track.scope().clone())?;}
        self.clock_for(purpose).await?;
        scope
            .prepare(self.session, constraints, self.cancel)
            .await
            .map_err(|cause| cause.to_string())
    }
    fn check(&self) -> Result<(), String> {
        self.check_with_daily(true)
    }
    fn check_with_daily(&self, check_daily: bool) -> Result<(), String> {
        if self.composite.is_some()&&(self.daily.is_some()||self.dispatch_guard.is_some()||self.dispatch_receipts.is_some()||self.joint_idle_lock.is_some()){return Err("Original composite producer cannot mix DAILY or dispatch owners".into());}
        if let Some(guard)=&self.dispatch_guard { guard.check(self.session)?; }
        if let Some(track)=&self.composite{festivalclaim_native::observed("engine-check-stage-current",track.scope().current(self.session))?;festivalclaim_native::observed("engine-check-track-current",track.current())?;}
        if let Some(track)=&self.daily{if check_daily{track.current()?;}
            if let Some(lock)=&self.joint_idle_lock{lock.check_ownership(track.step().rid(),track.step().server())?;}}
        crate::login::legacy_process::ensure_absent()?;
        if self.cancel.is_cancelled() || !self.session.is_connected() {
            return Err("奖励任务已停止或连接已断开".into());
        }
        Ok(())
    }
    async fn read(&self, command: u16) -> Result<Value, String> {
        self.read_values(command, json!({})).await
    }
    async fn read_values(&self, command: u16, values: Value) -> Result<Value, String> {
        self.check()?;
        if ![
            10400, 10800, 10905, 10906, 14100, 16400, 16705, 20300, 21008, 21100, 10926, 23606,
            24502, 24700, 24701, 27220, 13300, 13311, 13008, 13000, 24100, 24120, 24128, 16601,
            16660, 27800, 26900, 30801, 16670, 27000, 16680, 13017, 16637, 24900, 24905, 24940,
            13604, 13607, 10924, 19906, 19902, 19901, 20200, 20201, 20220, 20221, 24901, 24911,
            24312, 24300, 24301, 24308, 24309, 24204, 24200, 24213, 24205, 12900, 26004, 26100,
            26105, 30400, 30401, 30416, 28700, 28703, 28706, 24810,
        ]
        .contains(&command)
        {
            return Err("奖励只读请求未登记".into());
        }
        let packet = self
            .session
            .request(
                self.codec,
                RequestSpec {
                    command,
                    expected: command,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(6),
                },
                &values,
                self.cancel,
            )
            .await
            .map_err(|e| {
                format!(
                    "{}读取失败：{e}",
                    match command {
                        10905 => "世界等级",
                        10906 => "开服天数",
                        14100 => "每日簽到状态",
                        10800 => "邮件附件状态",
                        10400 => "日常任務状态",
                        16400 => "成就獎勵状态",
                        16705 => "月卡状态",
                        21100 => "七天登陸状态",
                        20300 => "活躍度寶箱状态",
                        24502 => "特權商城状态",
                        24700 | 24701 => "成長基金状态",
                        27220 => "合縱連橫状态",
                        21008 => "每日礼包状态",
                        10926 => "在线奖励状态",
                        23606 => "点金状态",
                        13300 | 13311 => "好友友情點状态",
                        13008 | 13000 => "副本通關獎勵状态",
                        24100 | 24120 | 24128 => "聖器任务状态",
                        16601 => "当前活动目录",
                        16660 | 27800 | 26900 | 30801 | 16670 | 27000 | 16680 => "商店合集",
                        13017 => "掛機獎勵状态",
                        16637 => "幸運轉盤进度",
                        24900 | 24905 | 24940 => "精英賽領獎状态",
                        13604 | 13607 | 10924 => "征戰日誌/魔盒秘密状态",
                        19906 | 19902 | 19901 => "錄像館状态",
                        20200 | 20201 | 20220 | 20221 | 24901 | 24911 | 24312 | 24300 | 24301
                        | 24308 | 24309 | 24204 | 24200 | 24213 | 24205 => "PVP總覽",
                        12900 => "PVP排行榜",
                        26004 | 26100 | 26105 => "家園与萌寵状态",
                        30400 | 30401 | 30416 => "升星免費獎勵状态",
                        28700 | 28703 | 28706 => "英靈戰令状态",
                        24810 => "盛典活躍挑戰状态",
                        _ => "奖励数据",
                    }
                )
            })?;
        // The DAILY tracker already rechecks the original step and journal
        // when recording this packet. Keep the other engine checks here.
        self.check_with_daily(false)?;
        if !packet.tail.is_empty() {
            return Err("奖励回包结构已变化，未继续操作".into());
        }
        if let Some(track)=&self.daily{track.observe(self.codec,&packet)?;}
        if let Some(track)=&self.composite{track.observe(self.codec,&packet)?;}
        packet.data.ok_or("奖励回包不完整".into())
    }
    fn retain_clock(&self, observation: NativeTime) -> Result<NativeTime, String> {
        let mut previous = self.last_clock.lock().map_err(|_| "原生时间来源不可用")?;
        let observation = match previous.as_ref() {
            Some(previous) => observation
                .continue_from(previous)
                .map_err(|cause| cause.to_string())?,
            None => observation,
        };
        if let Some(track)=&self.daily{let now=observation.server_time_for(self.session,NativeClockUse::Observation).map_err(|e|e.to_string())?;track.observe_time(now)?;}
        if let Some(track)=&self.composite{let now=observation.server_time_for(self.session,NativeClockUse::Observation).map_err(|e|e.to_string())?;track.observe_time(now)?;}
        *previous = Some(observation.clone());
        Ok(observation)
    }
    async fn clock(&self) -> Result<i64, String> {
        self.clock_for(NativeClockUse::Observation).await
    }

    async fn clock_for(&self, purpose: NativeClockUse) -> Result<i64, String> {
        self.check()?;
        let observation = self
            .session
            .observe_clock_for(self.cancel, purpose)
            .await
            .map_err(|cause| format!("奖励服务时间读取失败：{cause}"))?;
        #[cfg(test)]
        tests::clock_boundary();
        // Retaining the clock validates the same DAILY source before recording it.
        self.check_with_daily(false)?;
        let observation = self.retain_clock(observation)?;
        // Replace only a successful observation invalidated during the synchronous check.
        match observation.server_time_for(self.session, purpose) {
            Ok(time) => Ok(time),
            Err(crate::transport::Cause::ScopeChanged) => {
                let replacement = self
                    .session
                    .observe_clock_for(self.cancel, purpose)
                    .await
                    .map_err(|cause| format!("奖励服务时间读取失败：{cause}"))?;
                #[cfg(test)]
                tests::clock_boundary();
                self.check_with_daily(false)?;
                let replacement = self.retain_clock(replacement)?;
                replacement
                    .server_time_for(self.session, purpose)
                    .map_err(|cause| cause.to_string())
            }
            Err(cause) => Err(cause.to_string()),
        }
    }
    async fn same_day(&self, started: i64) -> Result<i64, String> {
        let now = self.clock().await?;
        if now < started
            || crate::spending::server_day(now).map_err(|e| e.to_string())?
                != crate::spending::server_day(started).map_err(|e| e.to_string())?
        {
            return Err("奖励服务器日期已变化，未继续操作".into());
        }
        Ok(now)
    }
    fn ack(packet: crate::transport::Packet) -> Result<Value, String> {
        if !packet.tail.is_empty() {
            return Err("奖励应答结构已变化，未重发".into());
        }
        packet.data.ok_or("奖励应答不完整，未重发".into())
    }
    async fn basic_scope(&self, role: &Role) -> Result<(RunScope, Constraints), String> {
        let started = self.clock().await?;
        let scope = self.mutation_scope(role, started)?;
        // The caller prepares a guard for the first read or reconciliation check.
        Ok((scope, Constraints::role_day()))
    }
    async fn basic_read(
        &self,
        scope: &RunScope,
        constraints: &Constraints,
        command: u16,
    ) -> Result<Value, String> {
        self.mutation_guard(scope, constraints).await?;
        self.read(command).await
    }
    async fn basic_guard(
        &self,
        scope: &RunScope,
        constraints: &Constraints,
    ) -> Result<SendGuard, String> {
        self.mutation_guard(scope, constraints).await
    }
    async fn basic_send_guard(
        &self,
        scope: &RunScope,
        constraints: &Constraints,
    ) -> Result<SendGuard, String> {
        // Leave time for the canonical journal check before the socket recheck.
        self.mutation_guard_with_clock(scope, constraints, NativeClockUse::JournalMutationPreparation)
            .await
    }
    fn basic_unsent(
        permit: &mut crate::receipts::Permit,
        result: &mut ResultSummary,
        command: u16,
        cause: String,
    ) -> String {
        result.evidence.push(json!({
            "command":command,"prepared":true,"attempted":false,
            "confirmed":false,"notSent":true,"reason":cause
        }));
        match permit.cancel_prepared_unsent() {
            Ok(()) => cause,
            Err(saved) => format!("{cause}；未发送凭据保存失败：{saved}"),
        }
    }
    pub async fn reconcile_point(&self, role: &Role) -> Result<Value, String> {
        let pending = self
            .journal
            .pending_point(self.identity)?
            .ok_or("没有可核查的点金发送记录")?;
        let (scope, constraints) = self.basic_scope(role).await?;
        let guard = self.basic_guard(&scope, &constraints).await?;
        if guard.service_day() != pending.day {
            return Err("原点金操作不在当前服务日，未自动解锁".into());
        }
        let first = self.basic_read(&scope, &constraints, 23606).await?;
        self.basic_guard(&scope, &constraints).await?;
        let second = self.basic_read(&scope, &constraints, 23606).await?;
        let (old, new) = point_observation_matches(&pending.before, &first, &second)?;
        let guard = self.basic_guard(&scope, &constraints).await?;
        let proof = json!({"kind":"point-gold-readonly-reconciliation","first":first,"second":second,"serverDay":pending.day,"originalBefore":pending.before,"wireScope":guard.evidence()});
        self.receipt_journal()
            .confirm_point_observation(self.identity, &pending, &proof)?;
        Ok(
            json!({"passed":true,"gameplayWrites":0,"confirmedOriginalActions":1,"originalBeforeUsed":old,"observedUsed":new,"auditPreserved":true}),
        )
    }
    pub async fn sign(&self, dry_run: bool, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("sign");
        let work = async {
            let (scope, constraints) = self.basic_scope(role).await?;
            let before = self.basic_read(&scope, &constraints, 14100).await?;
            let state = sign(before.clone())?;
            let checked = self.basic_guard(&scope, &constraints).await?;
            result.evidence.push(json!({"command":14100,"reply":before}));
            if state.status != 0 {
                result.detail = "今日已簽到，未重复领取".into();
                return Ok::<(), String>(());
            }
            let next = state.day.checked_add(1).ok_or("簽到天数已超出协议范围，未领取")?;
            if dry_run {
                result.kind = Kind::Queried;
                result.detail = "今日可免费簽到；仅查询".into();
                return Ok(());
            }
            let now = checked.server_time();
            self.receipt_journal().ensure_sign_day_clear(self.identity, now)?;
            #[cfg(test)]
            tests::durable_boundary(false);
            let mut permit = self.receipt_journal().reserve(
                self.identity, FreeAction::Sign, "daily", now, &before,
            )?;
            #[cfg(test)]
            tests::durable_boundary(true);
            permit.prepare_send(now)?;
            let preflight = async {
                let fresh = self.basic_read(&scope, &constraints, 14100).await?;
                if sign(fresh.clone())? != state {
                    return Err("每日簽到原定天数或免费状态已变化，未发送".into());
                }
                let guard = self.basic_send_guard(&scope, &constraints).await?;
                Ok::<_, String>((fresh, guard))
            }.await;
            let (protected, guard) = match preflight {
                Ok(checked) => checked,
                Err(cause) => return Err(Self::basic_unsent(&mut permit, &mut result, 14101, cause)),
            };
            result.evidence.push(json!({"command":14101,"attempted":true,"confirmed":false}));
            let index = result.evidence.len() - 1;
            let packet = match permit.send_prepared_guarded(self.session, &guard, self.cancel).await {
                Ok(packet) => packet,
                Err(cause) => {
                    result.evidence[index]["notSent"] = json!(cause.not_sent);
                    result.evidence[index]["attempted"] = json!(!cause.not_sent);
                    return Err(cause.detail);
                }
            };
            let ack = Self::ack(packet)?;
            if ack["code"].as_u64() == Some(0) {
                let refusal = sign(ack.clone())?;
                let after = self.basic_read(&scope, &constraints, 14100).await?;
                if refusal != state || sign(after.clone())? != state {
                    return Err("每日簽到拒绝应答与原定状态不符，保留发送记录".into());
                }
                let observed = self.basic_guard(&scope, &constraints).await?;
                permit.reject(&json!({"before":before,"preflight":protected,"ack":ack,"after":after,"wireScope":observed.evidence()}))?;
                result.evidence[index]["rejected"] = json!(true);
                return Err("每日簽到被拒绝".into());
            }
            if ack["code"].as_u64() != Some(1) {
                return Err("每日簽到应答未确认，未重发".into());
            }
            let acknowledged = sign(ack.clone())?;
            let after = self.basic_read(&scope, &constraints, 14100).await?;
            let fresh = sign(after.clone())?;
            let observed = self.basic_guard(&scope, &constraints).await?;
            if fresh.day != next || fresh.status == 0
                || acknowledged.day != fresh.day || acknowledged.status != fresh.status {
                return Err("每日簽到已受理，但新天数或已领状态未确认，未重发".into());
            }
            permit.confirm(&json!({"before":before,"preflight":protected,"ack":ack,"after":after,"wireScope":observed.evidence()}))?;
            *result.evidence.last_mut().unwrap() =
                json!({"command":14101,"attempted":true,"confirmed":true,"beforeDay":state.day,"after":after});
            result.done = 1;
            result.kind = Kind::Completed;
            result.detail = "每日簽到奖励已独立确认".into();
            Ok(())
        }.await;
        self.daily_end("sign",work.is_ok());
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
    pub async fn daily_gift(&self, dry_run: bool, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("dailygift");
        let work = async {
            if !dry_run {
                self.receipt_journal().ensure_clear_with_approval(self.identity, "dailygift", self.full_approval)?;
            }
            let (scope, constraints) = self.basic_scope(role).await?;
            let before = self.basic_read(&scope, &constraints, 21008).await?;
            let status = daily_gift(&before)?;
            let checked = self.basic_guard(&scope, &constraints).await?;
            result
                .evidence
                .push(json!({"command":21008,"reply":before}));
            if status == 1 {
                result.detail = "每日礼包今日已领".into();
                return Ok::<(), String>(());
            }
            if dry_run {
                result.kind = Kind::Queried;
                result.detail = "每日礼包可免费领取".into();
                return Ok(());
            }
            let now = checked.server_time();
            #[cfg(test)]
            tests::durable_boundary(false);
            let mut permit = self.receipt_journal().reserve(
                self.identity,
                FreeAction::DailyGift,
                "daily",
                now,
                &before,
            )?;
            #[cfg(test)]
            tests::durable_boundary(true);
            permit.prepare_send(now)?;
            let preflight = async {
                let fresh = self.basic_read(&scope, &constraints, 21008).await?;
                if daily_gift(&fresh)? != status {
                    return Err("每日礼包原定免费状态已变化，未发送".into());
                }
                let guard = self.basic_send_guard(&scope, &constraints).await?;
                Ok::<_, String>((fresh, guard))
            }.await;
            let (protected, guard) = match preflight {
                Ok(checked) => checked,
                Err(cause) => return Err(Self::basic_unsent(&mut permit, &mut result, 21009, cause)),
            };
            result
                .evidence
                .push(json!({"command":21009,"attempted":true,"confirmed":false}));
            let index = result.evidence.len() - 1;
            let packet = match permit.send_prepared_guarded(self.session, &guard, self.cancel).await {
                Ok(packet) => packet,
                Err(cause) => {
                    result.evidence[index]["notSent"] = json!(cause.not_sent);
                    result.evidence[index]["attempted"] = json!(!cause.not_sent);
                    return Err(cause.detail);
                }
            };
            let ack = Self::ack(packet)?;
            if ack["code"].as_u64() == Some(0) {
                let after = self.basic_read(&scope, &constraints, 21008).await?;
                if daily_gift(&after)? != status {
                    return Err("每日礼包拒绝后的原定状态未确认，保留发送记录".into());
                }
                let observed = self.basic_guard(&scope, &constraints).await?;
                permit.reject(&json!({"before":before,"preflight":protected,"ack":ack,"after":after,"wireScope":observed.evidence()}))?;
                result.evidence[index]["rejected"] = json!(true);
                return Err("每日礼包领取被拒绝".into());
            }
            if ack["code"].as_u64() != Some(1) {
                return Err("每日礼包领取未确认，未重发".into());
            }
            let after = self.basic_read(&scope, &constraints, 21008).await?;
            let observed = self.basic_guard(&scope, &constraints).await?;
            if daily_gift(&after)? != 1 {
                return Err("每日礼包已受理，但新已领状态未确认".into());
            }
            permit.confirm(&json!({"before":before,"preflight":protected,"ack":ack,"after":after,"wireScope":observed.evidence()}))?;
            *result.evidence.last_mut().unwrap() =
                json!({"command":21009,"attempted":true,"confirmed":true,"after":after});
            result.done = 1;
            result.kind = Kind::Completed;
            result.detail = "每日礼包免费奖励已独立确认".into();
            Ok(())
        }
        .await;
        self.daily_end("dailygift",work.is_ok());
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
    pub async fn online(&self, dry_run: bool, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("online");
        let work=async {
            if !dry_run {self.receipt_journal().ensure_clear_with_approval(self.identity,"online",self.full_approval)?;}
            let (scope,constraints)=self.basic_scope(role).await?;
            let before=self.basic_read(&scope,&constraints,10926).await?;
            let (mut seconds,mut claimed)=online(before.clone())?;
            let mut checked=self.basic_guard(&scope,&constraints).await?;
            let due=tiers().into_iter().filter(|(_,need)|*need<=seconds && !claimed.contains(need)).collect::<Vec<_>>();
            result.evidence.push(json!({"command":10926,"reply":before,"claimableTiers":due.len()}));
            if dry_run {result.kind=Kind::Queried;result.detail=format!("在线奖励可领 {} 档",due.len());return Ok::<(),String>(());}
            for (index,need) in due {
                let now=checked.server_time();
                let before=json!({"time":seconds,"list":claimed.iter().map(|time|json!({"time":time})).collect::<Vec<_>>()});
                #[cfg(test)]
                tests::durable_boundary(false);
                let mut permit=self.receipt_journal().reserve(self.identity,FreeAction::OnlineTier(index),"daily",now,&before)?;
                #[cfg(test)]
                tests::durable_boundary(true);
                permit.prepare_send(now)?;
                let preflight=async {
                    let protected=self.basic_read(&scope,&constraints,10926).await?;
                    let (fresh_seconds,fresh_claimed)=online(protected.clone())?;
                    if fresh_seconds<seconds || fresh_seconds<need || fresh_claimed!=claimed || fresh_claimed.contains(&need) {
                        return Err("在线奖励原定档位、已领列表或计时已变化，未发送".into());
                    }
                    let guard=self.basic_send_guard(&scope,&constraints).await?;
                    Ok::<_,String>((protected,fresh_seconds,guard))
                }.await;
                let (protected,preflight_seconds,guard)=match preflight {
                    Ok(checked)=>checked,
                    Err(cause)=>return Err(Self::basic_unsent(&mut permit,&mut result,10927,cause)),
                };
                result.evidence.push(json!({"command":10927,"index":index,"attempted":true,"confirmed":false}));
                let evidence=result.evidence.len()-1;
                let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                    Ok(packet)=>packet,
                    Err(cause)=>{
                        result.evidence[evidence]["notSent"]=json!(cause.not_sent);
                        result.evidence[evidence]["attempted"]=json!(!cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack=Self::ack(packet)?;
                if ack["code"].as_u64()==Some(0) && ack["time"].as_u64()==Some(need.into()) {
                    let after=self.basic_read(&scope,&constraints,10926).await?;
                    let (fresh_seconds,fresh_claimed)=online(after.clone())?;
                    if fresh_seconds<preflight_seconds || fresh_claimed!=claimed {
                        return Err("在线奖励拒绝后的原定档位状态未确认，保留发送记录".into());
                    }
                    let observed=self.basic_guard(&scope,&constraints).await?;
                    permit.reject(&json!({"before":before,"preflight":protected,"ack":ack,"after":after,"wireScope":observed.evidence()}))?;
                    result.evidence[evidence]["rejected"] = json!(true);
                    return Err("在线奖励领取被拒绝".into());
                }
                if ack["code"].as_u64()!=Some(1) || ack["time"].as_u64()!=Some(need.into()) {return Err("在线奖励应答档位未确认，未继续".into());}
                let after=self.basic_read(&scope,&constraints,10926).await?;
                let (after_seconds,after_claimed)=online(after.clone())?;
                checked=self.basic_guard(&scope,&constraints).await?;
                let mut expected=claimed.clone();expected.insert(need);
                if after_seconds<preflight_seconds || after_claimed!=expected {return Err("在线奖励新已领列表未独立确认".into());}
                permit.confirm(&json!({"before":before,"preflight":protected,"ack":ack,"after":after,"wireScope":checked.evidence()}))?;
                *result.evidence.last_mut().unwrap()=json!({"command":10927,"index":index,"seconds":need,"attempted":true,"confirmed":true});
                result.done+=1;seconds=after_seconds;claimed=after_claimed;
            }
            result.kind=if result.done>0 {Kind::Completed}else{Kind::Ready};
            result.detail=format!("在线奖励独立确认 {} 档",result.done);Ok(())
        }.await;
        self.daily_end("online",work.is_ok());
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
    pub async fn point_gold(&self, dry_run: bool, enabled: bool, role: &Role) -> ResultSummary {
        self.point_gold_native(dry_run,enabled,role,None).await.0
    }
    pub(crate) async fn point_gold_native(&self,dry_run:bool,enabled:bool,role:&Role,periodic:Option<Arc<crate::login::service::periodic_gold::Scope>>)->(ResultSummary,Result<Option<periodic_gold::PointGoldFacts>,String>){
        let mut terminals=Vec::new();
        let mut result = ResultSummary::new("goldtouch");
        if !enabled {
            result.kind = Kind::Skipped;
            result.detail = "免费点金已关闭".into();
            self.daily_end("goldtouch", true);
            return (result,Ok(None));
        }
        #[cfg(all(test, windows))]
        let trace = {
            let started = std::time::Instant::now();
            move |phase: &str| {
                if self.daily.is_some() {
                    eprintln!("[daily-gold-timing] rid={} phase={phase} elapsed_ms={}",
                        role.rid, started.elapsed().as_millis());
                }
            }
        };
        #[cfg(all(test, windows))]
        trace("entered");
        let work=async {
            if !dry_run {self.receipt_journal().ensure_clear_with_approval(self.identity,"goldtouch",self.full_approval)?;}
            let (scope,constraints)=if self.daily.is_some() {
                // Creating the DAILY scope still checks its original journal
                // and settings. Leave time for that work before reusing the sample.
                let started=self.clock_for(NativeClockUse::JournalMutationPreparation).await?;
                (self.mutation_scope(role,started)?,Constraints::role_day())
            } else {
                self.basic_scope(role).await?
            };
            let (mut current,mut rows)=points(self.basic_read(&scope,&constraints,23606).await?)?;
            #[cfg(all(test, windows))]
            trace("first-read-complete");
            let mut checked=self.basic_guard(&scope,&constraints).await?;
            let planned=rows[&1].max-rows[&1].num;
            if dry_run {result.kind=Kind::Queried;result.detail=format!("免费点金可领 {planned} 次");return Ok::<(),String>(());}
            for _ in 0..planned {
                let free=rows[&1].clone();
                let now=checked.server_time();
                let before=serde_json::to_value(&current).map_err(|_|"点金状态不可用")?;
                let cycle=format!("refresh-{}-camp-{}-used-{}",current.ref_time,current.camp_type,free.num);
                #[cfg(test)]
                tests::durable_boundary(false);
                let mut permit=self.receipt_journal().reserve(self.identity,FreeAction::PointGold,&cycle,now,&before)?;
                #[cfg(test)]
                tests::durable_boundary(true);
                permit.prepare_send(now)?;
                #[cfg(all(test, windows))]
                trace("receipt-prepared");
                let preflight=async {
                    let (protected,fresh)=points(self.basic_read(&scope,&constraints,23606).await?)?;
                    #[cfg(all(test, windows))]
                    trace("second-read-complete");
                    if protected!=current || fresh!=rows {
                        return Err("免费点金原定刷新批次或完整档位已变化，未发送".into());
                    }
                    let guard=self.basic_send_guard(&scope,&constraints).await;
                    #[cfg(all(test, windows))]
                    trace(if guard.is_ok() { "send-guard-ready" } else { "send-guard-refused" });
                    Ok::<_,String>((protected,guard?))
                }.await;
                let (protected,guard)=match preflight {
                    Ok(checked)=>checked,
                    Err(cause)=>return Err(Self::basic_unsent(&mut permit,&mut result,23607,cause)),
                };
                result.evidence.push(json!({"command":23607,"id":1,"beforeUsed":free.num,"attempted":true,"confirmed":false}));
                let evidence=result.evidence.len()-1;
                #[cfg(all(test, windows))]
                trace("receipt-send-started");
                let sent=permit.send_prepared_guarded(self.session,&guard,self.cancel).await;
                #[cfg(all(test, windows))]
                trace(if sent.is_ok() { "receipt-ack" } else { "receipt-send-error" });
                let packet=match sent {
                    Ok(packet)=>packet,
                    Err(cause)=>{
                        result.evidence[evidence]["notSent"]=json!(cause.not_sent);
                        result.evidence[evidence]["attempted"]=json!(!cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack=Self::ack(packet)?;
                if ack["code"].as_u64()==Some(0) && ack["id"].as_u64()==Some(1) {
                    let (after,fresh)=points(self.basic_read(&scope,&constraints,23606).await?)?;
                    if after!=current || fresh!=rows {
                        return Err("免费点金拒绝后的原定档位状态未确认，保留发送记录".into());
                    }
                    let observed=self.basic_guard(&scope,&constraints).await?;
                    permit.reject(&json!({"before":before,"preflight":protected,"ack":ack,"after":after,"wireScope":observed.evidence()}))?;
                    result.evidence[evidence]["rejected"] = json!(true);
                    return Err("免费点金被拒绝".into());
                }
                if ack["code"].as_u64()!=Some(1) || ack["id"].as_u64()!=Some(1) {return Err("免费点金应答档位未确认".into());}
                let (after,fresh)=points(self.basic_read(&scope,&constraints,23606).await?)?;
                checked=self.basic_guard(&scope,&constraints).await?;
                if after.ref_time!=current.ref_time || after.camp_type!=current.camp_type
                    || fresh[&1].num!=free.num+1 || fresh[&1].max!=free.max || fresh[&1].gain!=free.gain
                    || fresh[&2]!=rows[&2] || fresh[&3]!=rows[&3] {
                    return Err("免费点金次数未确认或面板已刷新，未继续".into());
                }
                permit.confirm(&json!({"before":before,"preflight":protected,"ack":ack,"after":after,"wireScope":checked.evidence()}))?;
                if periodic.is_some(){terminals.push(permit.point_gold_terminal(self.session.scope_nonce())?);}
                *result.evidence.last_mut().unwrap()=json!({"command":23607,"id":1,"beforeUsed":free.num,"afterUsed":fresh[&1].num,"expectedCoin":free.gain,"attempted":true,"confirmed":true});
                result.done+=1;current=after;rows=fresh;
            }
            result.kind=if result.done>0 {Kind::Completed}else{Kind::Ready};
            result.detail=format!("免费点金独立确认 {} 次",result.done);Ok(())
        }.await;
        self.daily_end("goldtouch", work.is_ok());
        let native=match periodic{None=>Ok(None),Some(scope)=>{let at=scope.estimated_time();at.and_then(|at|periodic_gold::PointGoldFacts::capture(scope,terminals,at,work.is_ok()&&!dry_run&&enabled)).map(Some)}};
        let summary=match work{Ok(())=>result,Err(cause)=>result.failed(cause)};(summary,native)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wire_outcome_marks_only_an_unconfirmed_sent_write() {
        let mut row = super::ResultSummary::new("mail");
        row.kind = super::Kind::Pending;
        row.remaining_rewards = 1;
        let to_wire = |row: &super::ResultSummary| serde_json::to_value(row).unwrap();
        assert!(to_wire(&row).get("writeResultUnknown").is_none());
        for (flag, expected) in [("notSent", false), ("rejected", false), ("confirmed", false), ("lostReply", true)] {
            let mut fact = serde_json::json!({"attempted": true});
            fact[flag] = true.into();
            row.evidence = vec![fact];
            assert_eq!(to_wire(&row)["writeResultUnknown"].as_bool(), expected.then_some(true));
        }
    }

    use super::*;
    use std::sync::Arc;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    type DurableHook = Option<(bool, Box<dyn FnOnce()>)>;
    type ClockHook = Option<Box<dyn FnMut()>>;
    std::thread_local! {
        static DURABLE_BOUNDARY: std::cell::RefCell<DurableHook> =
            const { std::cell::RefCell::new(None) };
        static CLOCK_BOUNDARY: std::cell::RefCell<ClockHook> =
            const { std::cell::RefCell::new(None) };
    }
    pub(super) fn clock_boundary() {
        CLOCK_BOUNDARY.with(|slot| {
            if let Some(hook) = slot.borrow_mut().as_mut() {
                hook();
            }
        });
    }
    pub(super) fn durable_boundary(prepared: bool) {
        DURABLE_BOUNDARY.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|(wanted, _)| *wanted == prepared) {
                let (_, hook) = slot.take().unwrap();
                hook();
            }
        });
    }
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        }
    }
    fn role_data(codec: &Codec) -> Value {
        let mut value: Value = codec.schema.recv["10301"]
            .iter()
            .map(|field| {
                let value = match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                };
                (field.name.clone(), value)
            })
            .collect();
        value["rid"] = json!(7);
        value["srv_id"] = json!("ns_300");
        value["name"] = json!("Fixture");
        value["lev"] = json!(70);
        value
    }
    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        crate::codec::frame(
            command,
            &crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0)
                .unwrap(),
        )
        .unwrap()
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ClockCallerChange {
        Stable,
        AgeOnce,
        AgeTwice,
        PreparationAgeOnce,
        PreparationAgeTwice,
        Superseded,
        SupersededTwice,
        InvalidLatest,
        CancelFirst,
        CancelReplacement,
        NewDay,
        Rollback,
        Expired,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ClockCallerFailure {
        None,
        Eof,
        Timeout,
        Cancel,
        Malformed,
    }
    enum ClockCallerPush {
        Time(u32),
        Invalid,
    }
    async fn clock_caller_read_frame(
        stream: &mut tokio::net::TcpStream,
        buffer: &mut Vec<u8>,
    ) -> std::io::Result<(u16, Vec<u8>)> {
        loop {
            if buffer.len() >= 4 {
                let length = u32::from_be_bytes(buffer[..4].try_into().unwrap()) as usize;
                if !(2..=4096).contains(&length) {
                    return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
                }
                if buffer.len() >= length + 4 {
                    let rest = buffer.split_off(length + 4);
                    let packet = std::mem::replace(buffer, rest);
                    return crate::codec::parse_frame(&packet)
                        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData));
                }
            }
            if stream.read_buf(buffer).await? == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
            }
        }
    }
    struct ClockCallerRun {
        result: Result<i64, String>,
        guard: Result<(), crate::transport::Cause>,
        observations: usize,
        signatures: u32,
        clocks: usize,
        connected: bool,
        diagnostic: crate::transport::CloseDiagnostic,
    }
    async fn clock_caller_fixture(
        change: ClockCallerChange,
        failure: ClockCallerFailure,
        fail_at: usize,
    ) -> ClockCallerRun {
        clock_caller_fixture_for(change, failure, fail_at, NativeClockUse::Observation).await
    }
    async fn clock_caller_fixture_for(
        change: ClockCallerChange,
        failure: ClockCallerFailure,
        fail_at: usize,
        purpose: NativeClockUse,
    ) -> ClockCallerRun {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let (push, mut incoming) = tokio::sync::mpsc::unbounded_channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let mut signature = None;
            let mut signatures = 0u32;
            let mut clocks = 0usize;
            let mut faulted = false;
            let mut push_open = true;
            let mut base = NOW;
            let mut at = std::time::Instant::now();
            let mut notices = tokio::time::interval(Duration::from_millis(200));
            let mut buffer = vec![];
            loop {
                let (command, body) = tokio::select! {
                    packet = clock_caller_read_frame(&mut stream,&mut buffer) =>
                        match packet { Ok(packet) => packet, Err(_) => break },
                    message = incoming.recv(), if push_open => {
                        let bytes = match message {
                            Some(ClockCallerPush::Time(time)) => {
                                base = time;
                                at = std::time::Instant::now();
                                frame(&codec, 1199, &json!({"time":time}))
                            }
                            Some(ClockCallerPush::Invalid) => crate::codec::frame(1199, &[0]).unwrap(),
                            None => { push_open = false; continue; }
                        };
                        if stream.write_all(&bytes).await.is_err() { break; }
                        continue;
                    }
                    _ = notices.tick() => {
                        // Ordinary native traffic keeps the idle timer out of this caller proof.
                        if stream.write_all(&frame(&codec,12741,&json!({"msg":"caller-boundary"})))
                            .await.is_err() { break; }
                        continue;
                    }
                };
                assert!(
                    !faulted,
                    "no request or signature after a failed clock refresh"
                );
                let mut used = 0;
                let values = crate::codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &body,
                    &mut used,
                    0,
                )
                .unwrap();
                assert_eq!(used, body.len());
                if command == 1197 {
                    signatures += 1;
                    assert_eq!(values["idx"], signatures);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                assert_eq!(command, 1199, "no business, mutation or purchase command");
                assert_eq!(values, json!({}));
                let signed = signature
                    .take()
                    .expect("clock request needs its actual signature");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        signatures,
                        signed["time"].as_u64().unwrap() as u32,
                    )
                );
                clocks += 1;
                if failure != ClockCallerFailure::None && clocks == fail_at {
                    faulted = true;
                    match failure {
                        ClockCallerFailure::Eof => {
                            stream.shutdown().await.unwrap();
                        }
                        ClockCallerFailure::Cancel => remote_cancel.cancel(),
                        ClockCallerFailure::Malformed => {
                            stream
                                .write_all(&crate::codec::frame(1199, &[0]).unwrap())
                                .await
                                .unwrap();
                        }
                        ClockCallerFailure::Timeout => {}
                        ClockCallerFailure::None => unreachable!(),
                    }
                    continue;
                }
                let mut bytes = if clocks == 1 {
                    frame(&codec, 10301, &role_data(&codec))
                } else {
                    vec![]
                };
                let time = base + at.elapsed().as_secs() as u32;
                bytes.extend(frame(&codec, 1199, &json!({"time":time})));
                if stream.write_all(&bytes).await.is_err() {
                    break;
                }
            }
            assert!(signature.is_none(), "no orphan clock signature");
            (signatures, clocks)
        });
        let session = Arc::new(
            Session::connect(
                address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap(),
        );
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("clock-caller.sqlite3");
        let journal = Journal::new(&path);
        let scope = RunScope::new(&session, &role(), i64::from(NOW)).unwrap();
        let mut constraints = Constraints::role_day();
        constraints.bound_absolute_expiry(NOW + 5).unwrap();
        let observations = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&observations);
        let worker_session = Arc::clone(&session);
        let worker_cancel = cancel.clone();
        let (result, guard) = tokio::task::spawn_blocking(move || {
            let hook_session = Arc::clone(&worker_session);
            let hook_cancel = worker_cancel.clone();
            let original_scope = scope.clone();
            let original_constraints = constraints.clone();
            CLOCK_BOUNDARY.with(|slot| {
                *slot.borrow_mut() = Some(Box::new(move || {
                    let index = observed.fetch_add(1, Ordering::SeqCst);
                    assert!(
                        index < 2,
                        "a clock caller cannot acquire a third observation"
                    );
                    if index == 0 {
                        let runtime = tokio::runtime::Handle::current();
                        std::thread::scope(|threads| {
                            threads
                                .spawn(|| {
                                    runtime.block_on(original_scope.prepare(
                                        &hook_session,
                                        &original_constraints,
                                        &hook_cancel,
                                    ))
                                })
                                .join()
                                .unwrap()
                        })
                        .unwrap();
                    }
                    if change == ClockCallerChange::CancelFirst && index == 0
                        || change == ClockCallerChange::CancelReplacement && index == 1
                    {
                        hook_cancel.cancel();
                        return;
                    }
                    if matches!(
                        change,
                        ClockCallerChange::AgeOnce
                            | ClockCallerChange::AgeTwice
                            | ClockCallerChange::PreparationAgeOnce
                            | ClockCallerChange::PreparationAgeTwice
                    ) && (index == 0
                        || matches!(
                            change,
                            ClockCallerChange::AgeTwice | ClockCallerChange::PreparationAgeTwice
                        ))
                    {
                        let boundary = if matches!(
                            change,
                            ClockCallerChange::PreparationAgeOnce
                                | ClockCallerChange::PreparationAgeTwice
                        ) {
                            Duration::from_secs(9)
                        } else {
                            crate::run_scope::NATIVE_CLOCK_MAX_AGE
                        };
                        std::thread::sleep(boundary + Duration::from_millis(50));
                    }
                    let update = match (change, index) {
                        (ClockCallerChange::InvalidLatest, 0) => Some(ClockCallerPush::Invalid),
                        (
                            ClockCallerChange::Superseded | ClockCallerChange::CancelReplacement,
                            0,
                        ) => Some(ClockCallerPush::Time(NOW + 1)),
                        (ClockCallerChange::SupersededTwice, _) => {
                            Some(ClockCallerPush::Time(NOW + index as u32 + 1))
                        }
                        (ClockCallerChange::NewDay, 0) => Some(ClockCallerPush::Time(NOW + 86400)),
                        (ClockCallerChange::Rollback, 0) => Some(ClockCallerPush::Time(NOW - 1)),
                        (ClockCallerChange::Expired, 0) => Some(ClockCallerPush::Time(NOW + 60)),
                        _ => None,
                    };
                    if let Some(update) = update {
                        let sequence = hook_session.native_clock_sequence();
                        push.send(update).unwrap();
                        let due = std::time::Instant::now() + Duration::from_secs(2);
                        while hook_session.native_clock_sequence() == sequence {
                            assert!(
                                std::time::Instant::now() < due,
                                "native push was not consumed"
                            );
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                }));
            });
            let result = tokio::runtime::Handle::current().block_on(async {
                let identity = fixture_identity();
                let engine =
                    Engine::new(&worker_session, &journal, &identity, &worker_cancel).unwrap();
                if matches!(
                    change,
                    ClockCallerChange::NewDay | ClockCallerChange::Rollback
                ) {
                    engine.same_day(i64::from(NOW)).await
                } else {
                    engine.clock_for(purpose).await
                }
            });
            CLOCK_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            let guard = tokio::runtime::Handle::current()
                .block_on(scope.prepare(&worker_session, &constraints, &worker_cancel))
                .map(|_| ())
                .map_err(|error| error.cause);
            (result, guard)
        })
        .await
        .unwrap();
        assert!(
            !path.exists(),
            "clock observation cannot create or settle a receipt"
        );
        let connected = session.is_connected();
        let first = session.close_diagnostic();
        session.close().await;
        let diagnostic = session.close_diagnostic().unwrap();
        if let Some(first) = first {
            assert_eq!(diagnostic, first, "first close cause retained");
        }
        let (signatures, clocks) = server.await.unwrap();
        assert_eq!(signatures as usize, clocks);
        assert_eq!(diagnostic.heartbeat_clocks_started, 0);
        assert_eq!(diagnostic.foreground_clocks_started as usize, clocks);
        ClockCallerRun {
            result,
            guard,
            observations: observations.load(Ordering::SeqCst),
            signatures,
            clocks,
            connected,
            diagnostic,
        }
    }
    #[tokio::test]
    async fn clock_caller_keeps_fresh_samples_and_replaces_only_a_successfully_stale_observation() {
        for change in [
            ClockCallerChange::Stable,
            ClockCallerChange::Superseded,
            ClockCallerChange::AgeOnce,
        ] {
            let run = clock_caller_fixture(change, ClockCallerFailure::None, 0).await;
            let time = run
                .result
                .unwrap_or_else(|error| panic!("{change:?}: {error}"));
            assert!(run.connected);
            assert_eq!(
                run.observations,
                if change == ClockCallerChange::Stable {
                    1
                } else {
                    2
                }
            );
            assert_eq!(
                run.clocks,
                if change == ClockCallerChange::AgeOnce {
                    2
                } else {
                    1
                }
            );
            assert_eq!(run.signatures as usize, run.clocks);
            if change == ClockCallerChange::AgeOnce {
                assert!(time >= i64::from(NOW + 10));
                assert_eq!(run.guard, Err(crate::transport::Cause::ScopeChanged));
            } else {
                assert!(
                    time >= i64::from(NOW + u32::from(change == ClockCallerChange::Superseded))
                );
                assert_eq!(run.guard, Ok(()));
            }
        }
    }
    #[tokio::test]
    async fn clock_caller_second_stale_success_is_refused_without_a_third_observation() {
        for change in [
            ClockCallerChange::AgeTwice,
            ClockCallerChange::SupersededTwice,
        ] {
            let run = clock_caller_fixture(change, ClockCallerFailure::None, 0).await;
            assert_eq!(
                run.result,
                Err(crate::transport::Cause::ScopeChanged.to_string())
            );
            assert_eq!(run.observations, 2);
            assert_eq!(
                run.clocks,
                if change == ClockCallerChange::AgeTwice {
                    2
                } else {
                    1
                }
            );
            assert!(run.connected);
        }
    }
    #[tokio::test]
    async fn clock_caller_latest_invalid_sample_and_cancel_cannot_be_healed_by_replacement() {
        for change in [
            ClockCallerChange::InvalidLatest,
            ClockCallerChange::CancelFirst,
            ClockCallerChange::CancelReplacement,
        ] {
            let run = clock_caller_fixture(change, ClockCallerFailure::None, 0).await;
            assert!(run.result.is_err(), "{change:?}");
            assert_eq!(run.clocks, 1);
            assert_eq!(
                run.observations,
                if change == ClockCallerChange::CancelReplacement {
                    2
                } else {
                    1
                }
            );
            assert!(
                run.connected,
                "prewire refusal does not close a usable session"
            );
            assert!(run.guard.is_err());
        }
    }
    #[tokio::test]
    async fn clock_caller_failed_initial_refresh_never_gets_another_signature() {
        for failure in [
            ClockCallerFailure::Eof,
            ClockCallerFailure::Timeout,
            ClockCallerFailure::Cancel,
            ClockCallerFailure::Malformed,
        ] {
            let run = clock_caller_fixture(ClockCallerChange::Stable, failure, 1).await;
            assert!(run.result.is_err(), "{failure:?}");
            assert_eq!(run.observations, 0);
            assert_eq!(run.clocks, 1);
            assert!(!run.connected);
            assert_eq!(run.diagnostic.outcome, Some("unconfirmedRead"));
            assert!(run.guard.is_err());
        }
    }
    #[tokio::test]
    async fn clock_caller_failed_replacement_refresh_is_not_retried_or_made_not_sent() {
        let run =
            clock_caller_fixture(ClockCallerChange::AgeOnce, ClockCallerFailure::Eof, 2).await;
        assert!(run.result.is_err());
        assert_eq!(run.observations, 1);
        assert_eq!(run.clocks, 2);
        assert_eq!(run.signatures, 2);
        assert!(!run.connected);
        assert_eq!(run.diagnostic.outcome, Some("unconfirmedRead"));
        assert!(run.guard.is_err());
    }
    #[tokio::test]
    async fn clock_caller_replacement_keeps_original_day_high_water_and_absolute_deadline() {
        for change in [
            ClockCallerChange::NewDay,
            ClockCallerChange::Rollback,
            ClockCallerChange::Expired,
        ] {
            let run = clock_caller_fixture(change, ClockCallerFailure::None, 0).await;
            assert_eq!(
                run.result.is_ok(),
                change == ClockCallerChange::Expired,
                "{change:?}"
            );
            assert_eq!(run.guard, Err(crate::transport::Cause::ScopeChanged));
            assert_eq!(run.observations, 2);
            assert_eq!(run.clocks, 1);
            assert!(run.connected);
        }
    }
    #[tokio::test]
    async fn mutation_clock_caller_replaces_one_success_crossing_nine_seconds_without_extending_bounds(
    ) {
        let run = clock_caller_fixture_for(
            ClockCallerChange::PreparationAgeOnce,
            ClockCallerFailure::None,
            0,
            NativeClockUse::MutationPreparation,
        )
        .await;
        assert!(run.result.unwrap() >= i64::from(NOW + 9));
        assert_eq!(run.observations, 2);
        assert_eq!(run.clocks, 2);
        assert_eq!(run.signatures, 2);
        assert!(run.connected);
        assert_eq!(run.guard, Err(crate::transport::Cause::ScopeChanged));
    }
    #[tokio::test]
    async fn mutation_clock_caller_second_success_crossing_nine_seconds_refuses_without_third_read()
    {
        let run = clock_caller_fixture_for(
            ClockCallerChange::PreparationAgeTwice,
            ClockCallerFailure::None,
            0,
            NativeClockUse::MutationPreparation,
        )
        .await;
        assert_eq!(
            run.result,
            Err(crate::transport::Cause::ScopeChanged.to_string())
        );
        assert_eq!(run.observations, 2);
        assert_eq!(run.clocks, 2);
        assert_eq!(run.signatures, 2);
        assert!(run.connected);
        assert_eq!(run.guard, Err(crate::transport::Cause::ScopeChanged));
    }
    #[tokio::test]
    async fn mutation_clock_caller_failed_initial_read_never_retries() {
        for failure in [
            ClockCallerFailure::Eof,
            ClockCallerFailure::Timeout,
            ClockCallerFailure::Cancel,
            ClockCallerFailure::Malformed,
        ] {
            let run = clock_caller_fixture_for(
                ClockCallerChange::Stable,
                failure,
                1,
                NativeClockUse::MutationPreparation,
            )
            .await;
            assert!(run.result.is_err(), "{failure:?}");
            assert_eq!(run.observations, 0);
            assert_eq!(run.clocks, 1);
            assert_eq!(run.signatures, 1);
            assert!(!run.connected);
            assert_eq!(run.diagnostic.outcome, Some("unconfirmedRead"));
            assert!(run.guard.is_err());
        }
    }
    #[tokio::test]
    async fn mutation_clock_caller_failed_replacement_read_never_retries() {
        let run = clock_caller_fixture_for(
            ClockCallerChange::PreparationAgeOnce,
            ClockCallerFailure::Eof,
            2,
            NativeClockUse::MutationPreparation,
        )
        .await;
        assert!(run.result.is_err());
        assert_eq!(run.observations, 1);
        assert_eq!(run.clocks, 2);
        assert_eq!(run.signatures, 2);
        assert!(!run.connected);
        assert_eq!(run.diagnostic.outcome, Some("unconfirmedRead"));
        assert!(run.guard.is_err());
    }
    #[tokio::test]
    async fn mutation_clock_caller_latest_invalid_and_cancel_are_not_healed_by_replacement() {
        for change in [
            ClockCallerChange::InvalidLatest,
            ClockCallerChange::CancelFirst,
            ClockCallerChange::CancelReplacement,
        ] {
            let run = clock_caller_fixture_for(
                change,
                ClockCallerFailure::None,
                0,
                NativeClockUse::MutationPreparation,
            )
            .await;
            assert!(run.result.is_err(), "{change:?}");
            assert_eq!(run.clocks, 1);
            assert_eq!(run.signatures, 1);
            assert_eq!(
                run.observations,
                if change == ClockCallerChange::CancelReplacement {
                    2
                } else {
                    1
                }
            );
            assert!(run.connected);
            assert!(run.guard.is_err());
        }
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum InitialClockChange {
        Stable,
        AgeAdvance,
        AgeFrozen,
        AgeRollback,
        ImmediateRollback,
    }
    struct InitialClockRun {
        result: Result<i64, String>,
        observations: usize,
        clocks: usize,
        signatures: u32,
    }
    async fn initial_clock_fixture(change: InitialClockChange) -> InitialClockRun {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let (push, mut incoming) = tokio::sync::mpsc::unbounded_channel::<()>();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let mut buffer = vec![];
            let mut signature = None;
            let mut signatures = 0u32;
            let mut clocks = 0usize;
            let mut first_at = None;
            let mut push_open = true;
            let mut pushed = false;
            let mut notices = tokio::time::interval(Duration::from_millis(200));
            loop {
                let (command, body) = tokio::select! {
                    packet = clock_caller_read_frame(&mut stream,&mut buffer) =>
                        match packet { Ok(packet) => packet, Err(_) => break },
                    message = incoming.recv(), if push_open => {
                        if message.is_none() { push_open=false; continue; }
                        assert_eq!(change,InitialClockChange::ImmediateRollback);
                        assert!(!pushed);
                        pushed=true;
                        stream.write_all(&frame(&codec,1199,&json!({"time":NOW-1}))).await.unwrap();
                        continue;
                    }
                    _ = notices.tick() => {
                        if stream.write_all(&frame(&codec,12741,&json!({"msg":"initial-boundary"})))
                            .await.is_err() { break; }
                        continue;
                    }
                };
                let mut used = 0;
                let values = crate::codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &body,
                    &mut used,
                    0,
                )
                .unwrap();
                assert_eq!(used, body.len());
                if command == 1197 {
                    signatures += 1;
                    assert_eq!(values["idx"], signatures);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                assert_eq!(
                    command, 1199,
                    "initial scope must not send business or mutation commands"
                );
                assert_eq!(values, json!({}));
                let signed = signature
                    .take()
                    .expect("native clock needs its real signature");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        signatures,
                        signed["time"].as_u64().unwrap() as u32,
                    )
                );
                clocks += 1;
                assert!(clocks <= 2, "no third refresh after an initial replacement");
                let time = if clocks == 1 {
                    first_at = Some(std::time::Instant::now());
                    NOW
                } else {
                    let elapsed = first_at.unwrap().elapsed();
                    assert!(elapsed >= crate::run_scope::NATIVE_CLOCK_MAX_AGE);
                    match change {
                        InitialClockChange::AgeAdvance => NOW + elapsed.as_secs() as u32,
                        InitialClockChange::AgeFrozen => NOW,
                        InitialClockChange::AgeRollback => NOW - 1,
                        _ => panic!("unexpected second signed1199"),
                    }
                };
                let mut bytes = if clocks == 1 {
                    frame(&codec, 10301, &role_data(&codec))
                } else {
                    vec![]
                };
                bytes.extend(frame(&codec, 1199, &json!({"time":time})));
                if stream.write_all(&bytes).await.is_err() {
                    break;
                }
            }
            assert!(signature.is_none(), "no orphan clock signature");
            assert_eq!(pushed, change == InitialClockChange::ImmediateRollback);
            (signatures, clocks)
        });
        let session = Arc::new(
            Session::connect(
                address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap(),
        );
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("initial-clock.sqlite3");
        let journal = Journal::new(&path);
        let observations = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&observations);
        let worker_session = Arc::clone(&session);
        let worker_cancel = cancel.clone();
        let result = tokio::task::spawn_blocking(move || {
            struct ClearHook;
            impl Drop for ClearHook {
                fn drop(&mut self) {
                    CLOCK_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
                }
            }
            let _clear = ClearHook;
            let hook_session = Arc::clone(&worker_session);
            CLOCK_BOUNDARY.with(|slot| {
                *slot.borrow_mut() = Some(Box::new(move || {
                    let index = observed.fetch_add(1, Ordering::SeqCst);
                    if index != 0 {
                        return;
                    }
                    if matches!(
                        change,
                        InitialClockChange::AgeAdvance
                            | InitialClockChange::AgeFrozen
                            | InitialClockChange::AgeRollback
                    ) {
                        std::thread::sleep(
                            crate::run_scope::NATIVE_CLOCK_MAX_AGE + Duration::from_millis(50),
                        );
                    } else if change == InitialClockChange::ImmediateRollback {
                        let sequence = hook_session.native_clock_sequence();
                        push.send(()).unwrap();
                        let due = std::time::Instant::now() + Duration::from_secs(2);
                        while hook_session.native_clock_sequence() == sequence {
                            assert!(
                                std::time::Instant::now() < due,
                                "rollback frame was not observed"
                            );
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    }
                }));
            });
            tokio::runtime::Handle::current().block_on(async {
                let identity = fixture_identity();
                let engine =
                    Engine::new(&worker_session, &journal, &identity, &worker_cancel).unwrap();
                // No scope is created or prepared before this actual business initialization.
                let (scope, bounds) = engine.basic_scope(&role()).await?;
                let guard = engine.basic_guard(&scope, &bounds).await?;
                Ok(guard.server_time())
            })
        })
        .await
        .unwrap();
        assert!(
            !path.exists(),
            "initial clock refusal must not reserve a receipt"
        );
        assert!(
            session.is_connected(),
            "semantic time refusal keeps the usable connection"
        );
        session.close().await;
        let (signatures, clocks) = server.await.unwrap();
        assert_eq!(signatures as usize, clocks);
        let diagnostic = session.close_diagnostic().unwrap();
        assert_eq!(diagnostic.foreground_clocks_started as usize, clocks);
        assert_eq!(diagnostic.heartbeat_clocks_started, 0);
        assert_eq!(diagnostic.writes_started as usize, clocks * 2);
        InitialClockRun {
            result,
            observations: observations.load(Ordering::SeqCst),
            clocks,
            signatures,
        }
    }
    #[tokio::test]
    async fn initial_clock_scope_rejects_real_later_frozen_and_rollback_refreshes() {
        for change in [
            InitialClockChange::AgeFrozen,
            InitialClockChange::AgeRollback,
        ] {
            let run = initial_clock_fixture(change).await;
            assert_eq!(
                run.result,
                Err(crate::transport::Cause::ScopeChanged.to_string()),
                "{change:?}"
            );
            assert_eq!(
                run.observations, 2,
                "refusal cannot acquire a third observation"
            );
            assert_eq!(run.clocks, 2);
            assert_eq!(run.signatures, 2);
        }
    }
    #[tokio::test]
    async fn initial_clock_scope_keeps_stable_and_honestly_advancing_controls() {
        for change in [InitialClockChange::Stable, InitialClockChange::AgeAdvance] {
            let run = initial_clock_fixture(change).await;
            let time = run
                .result
                .unwrap_or_else(|error| panic!("{change:?}:{error}"));
            let aged = change == InitialClockChange::AgeAdvance;
            assert!(time >= i64::from(NOW + if aged { 10 } else { 0 }));
            assert_eq!(run.clocks, if aged { 2 } else { 1 });
            assert_eq!(run.signatures as usize, run.clocks);
            // The first real guard also acquires its mutation observation.
            assert_eq!(run.observations, if aged { 3 } else { 2 });
        }
    }
    #[tokio::test]
    async fn initial_clock_scope_rejects_immediate_superseded_raw_rollback() {
        let run = initial_clock_fixture(InitialClockChange::ImmediateRollback).await;
        assert_eq!(
            run.result,
            Err(crate::transport::Cause::ScopeChanged.to_string())
        );
        assert_eq!(run.observations, 2);
        assert_eq!(run.clocks, 1);
        assert_eq!(run.signatures, 1);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        Sign,
        Gift,
        Online,
        Point,
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        NoProgress,
        Partial,
        Eof,
        WrongAck,
        PaidChanged,
        Price,
        Empty,
        NewDay,
        Rejected,
        Already,
        InvalidStatus,
        WrongDay,
        DayOverflow,
        CancelSecond,
        CancelBefore,
    }
    const NOW: u32 = 1793621877;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Change {
        Stable,
        Rid,
        Server,
        Name,
        BadRole,
        TailRole,
        Day,
        ClockBack,
        BadClock,
        FrozenClock,
        MovingClock,
        Native,
        NativeTail,
        NativeTruncated,
        SignStatus(u8),
        SignDay,
        GiftStatus(u8),
        OnlineGrowth,
        OnlineCross,
        OnlineRollback,
        OnlineClaimed,
        OnlineRemoved,
        OnlineDuplicate,
        OnlineUnknown,
        PointReorder,
        PointField(u8, u8),
        Cancel,
        PrefixAck,
        RefusalRole,
        RefusalNative,
        SecondNative,
        CancelPreflight,
        CancelSaveFail,
    }
    struct GuardRun {
        result: ResultSummary,
        commands: Vec<u16>,
        writes: Vec<Value>,
        folder: tempfile::TempDir,
        journal: Journal,
        old: Vec<(String, String, String)>,
    }
    fn fixture_identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    fn point_state(num: u8) -> Value {
        json!({"ref_time":100,"camp_type":0,"list":[
            {"id":1,"price":0,"gain":100,"num":num,"max":2},
            {"id":2,"price":20,"gain":200,"num":0,"max":10},
            {"id":3,"price":50,"gain":500,"num":0,"max":10}]})
    }
    fn old_rows(path: &std::path::Path) -> Vec<(String, String, String)> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement = db.prepare(
            "SELECT state,before_json,COALESCE(after_json,'') FROM free_reward_receipts WHERE identity<>? ORDER BY id",
        ).unwrap();
        statement
            .query_map([fixture_identity()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    async fn run_mode(engine: &Engine<'_>, mode: Mode, dry: bool) -> ResultSummary {
        match mode {
            Mode::Sign => engine.sign(dry, &role()).await,
            Mode::Gift => engine.daily_gift(dry, &role()).await,
            Mode::Online => engine.online(dry, &role()).await,
            Mode::Point => engine.point_gold(dry, true, &role()).await,
        }
    }
    async fn guarded_fixture(mode: Mode, prepared: bool, change: Change) -> GuardRun {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let identity = fixture_identity();
        let old_identity = crate::spending::identity("original", "gjx", 9, "ns_300").unwrap();
        let mut old = journal
            .reserve(
                &old_identity,
                FreeAction::PointGold,
                "original-cycle",
                NOW.into(),
                &point_state(0),
            )
            .unwrap();
        old.prepare_send(NOW.into()).unwrap();
        drop(old);
        if change == Change::CancelSaveFail {
            rusqlite::Connection::open(&path).unwrap().execute_batch(
                "CREATE TRIGGER reject_not_sent BEFORE UPDATE OF state ON free_reward_receipts WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'synthetic cancellation save fault'); END;",
            ).unwrap();
        }
        let original = old_rows(&path);
        let (start_lock, started_lock) = std::sync::mpsc::channel();
        let (lock_ready, wait_ready) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (notify, mut notified) = tokio::sync::oneshot::channel();
        let lock_path = path.clone();
        let lock_thread = std::thread::spawn(move || {
            started_lock.recv().unwrap();
            let db = rusqlite::Connection::open(lock_path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            lock_ready.send(()).unwrap();
            notify.send(()).unwrap();
            released.recv().unwrap();
            db.execute_batch("COMMIT").unwrap();
        });
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let anchor = std::time::Instant::now();
            let mut changed = false;
            let mut signature = None;
            let mut signature_index = 0;
            let mut commands = vec![];
            let mut writes = vec![];
            let mut claimed = if change == Change::OnlineRemoved {
                vec![120]
            } else {
                vec![]
            };
            let mut num = 0u8;
            let mut native_reads = 0usize;
            let mut release = Some(release);
            loop {
                let len = tokio::select! {
                    incoming=stream.read_u32()=>match incoming {
                        Ok(len)=>len,
                        Err(_)=>break,
                    },
                    held=&mut notified,if !changed=>{
                        held.unwrap();
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        changed=true;
                        let mut pushes=vec![];
                        match change {
                            Change::Rid|Change::Server|Change::Name=>{
                                let mut data=role_data(&codec);
                                match change {
                                    Change::Rid=>data["rid"]=json!(8),
                                    Change::Server=>data["srv_id"]=json!("ns_301"),
                                    _=>data["name"]=json!("OtherFixture"),
                                }
                                pushes.extend(frame(&codec,10301,&data));
                            }
                            Change::BadRole=>pushes.extend(crate::codec::frame(10301,&[0]).unwrap()),
                            Change::TailRole=>{
                                let mut body=crate::codec::encode_fields(&codec.schema.recv["10301"],&role_data(&codec),0).unwrap();
                                body.push(99);
                                pushes.extend(crate::codec::frame(10301,&body).unwrap());
                            }
                            Change::Day=>pushes.extend(frame(&codec,1199,&json!({"time":NOW+86400}))),
                            Change::ClockBack=>pushes.extend(frame(&codec,1199,&json!({"time":NOW-20}))),
                            Change::BadClock=>pushes.extend(crate::codec::frame(1199,&[0]).unwrap()),
                            Change::Cancel=>remote_cancel.cancel(),
                            Change::CancelSaveFail=>remote_cancel.cancel(),
                            _=>{}
                        }
                        if !pushes.is_empty() {
                            pushes.extend(frame(&codec,12741,&json!({"msg":"basic wait drift"})));
                            stream.write_all(&pushes).await.unwrap();
                        }
                        tokio::time::sleep(if [Change::FrozenClock,Change::MovingClock].contains(&change) {Duration::from_millis(1100)}else{Duration::from_millis(80)}).await;
                        if [Change::FrozenClock,Change::MovingClock].contains(&change) {
                            let elapsed = if change == Change::FrozenClock {
                                0
                            } else {
                                anchor.elapsed().as_secs() as u32
                            };
                            stream.write_all(&frame(&codec,1199,&json!({"time":NOW+elapsed}))).await.unwrap();
                        }
                        release.take().unwrap().send(()).unwrap();
                        continue;
                    }
                };
                let mut bytes = vec![0; len as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut position = 0;
                let values = crate::codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut position,
                    0,
                )
                .unwrap();
                assert_eq!(position, bytes.len() - 2);
                if command == 1197 {
                    signature_index += 1;
                    assert_eq!(values["idx"], signature_index);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signature = signature.take().expect("signed native request");
                assert_eq!(
                    signature,
                    crate::transport::signing_fields(
                        command,
                        signature_index,
                        signature["time"].as_u64().unwrap() as u32
                    )
                );
                commands.push(command);
                if [14100, 21008, 10926, 23606].contains(&command) {
                    native_reads += 1;
                    if changed && change == Change::CancelPreflight {
                        remote_cancel.cancel();
                    }
                }
                if command == 1199 && commands.len() == 1 {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                }
                let refusal = [Change::RefusalRole, Change::RefusalNative].contains(&change);
                let mut value = match command {
                    1199 => {
                        let elapsed = if change == Change::FrozenClock {
                            0
                        } else {
                            anchor.elapsed().as_secs() as u32
                        };
                        let time = if changed && change == Change::Day {
                            NOW + 86400
                        } else if changed && change == Change::ClockBack {
                            NOW - 20
                        } else {
                            NOW + elapsed
                        };
                        json!({"time":time})
                    }
                    14100 => {
                        let mut state = json!({"day":7+num,"status":u8::from(num>0)});
                        if changed && (change == Change::Native || change == Change::SignDay) {
                            state["day"] = json!(8);
                        }
                        if changed {
                            if let Change::SignStatus(status) = change {
                                state["status"] = json!(status);
                            }
                        }
                        if refusal && !writes.is_empty() && change == Change::RefusalNative {
                            state["status"] = json!(1);
                        }
                        state
                    }
                    21008 => {
                        json!({"status":if changed && change==Change::Native || refusal && !writes.is_empty() && change==Change::RefusalNative {1}else if changed {if let Change::GiftStatus(status)=change {status}else{u8::from(num>0)}}else{u8::from(num>0)}})
                    }
                    10926 => {
                        let seconds = if changed {
                            match change {
                                Change::Native => 239,
                                Change::SecondNative if native_reads >= 4 => 239,
                                Change::OnlineGrowth => 300,
                                Change::OnlineCross => 400,
                                Change::OnlineRollback => {
                                    if writes.is_empty() {
                                        300
                                    } else {
                                        250
                                    }
                                }
                                _ => 240,
                            }
                        } else {
                            240
                        };
                        let mut current = claimed.clone();
                        if changed {
                            match change {
                                Change::OnlineClaimed => current.push(120),
                                Change::OnlineRemoved => current.clear(),
                                Change::OnlineDuplicate => current.extend([120, 120]),
                                Change::OnlineUnknown => current.push(7),
                                Change::RefusalNative if !writes.is_empty() => current.push(120),
                                _ => {}
                            }
                        }
                        json!({"time":seconds,"list":current.into_iter().map(|time|json!({"time":time})).collect::<Vec<_>>()})
                    }
                    23606 => {
                        let mut state = point_state(num);
                        if changed && change == Change::Native {
                            state["list"][0]["num"] = json!(1);
                        }
                        if changed && change == Change::SecondNative && native_reads >= 4 {
                            state["list"][0]["num"] = json!(2);
                        }
                        if changed {
                            if let Change::PointField(row, field) = change {
                                if row == 0 {
                                    let key = if field == 0 { "ref_time" } else { "camp_type" };
                                    state[key] = json!(if field == 0 { 200 } else { 1 });
                                } else {
                                    let key = ["price", "gain", "num", "max"][usize::from(field)];
                                    let old =
                                        state["list"][usize::from(row - 1)][key].as_u64().unwrap();
                                    state["list"][usize::from(row - 1)][key] = json!(old + 1);
                                }
                            }
                            if change == Change::PointReorder {
                                state["list"].as_array_mut().unwrap().reverse();
                            }
                            if change == Change::RefusalNative && !writes.is_empty() {
                                state["list"][1]["num"] = json!(1);
                            }
                        }
                        state
                    }
                    14101 | 21009 | 10927 | 23607 => {
                        writes.push(json!({"command":command,"values":values}));
                        let need = if command == 10927 {
                            let index = values["time"].as_u64().unwrap();
                            assert_eq!(values, json!({"time":index}));
                            tiers()
                                .into_iter()
                                .find(|(i, _)| u64::from(*i) == index)
                                .unwrap()
                                .1
                        } else {
                            0
                        };
                        assert_eq!(
                            values,
                            match command {
                                10927 => json!({"time":values["time"]}),
                                23607 => json!({"id":1}),
                                _ => json!({}),
                            }
                        );
                        if !refusal {
                            num += 1;
                            if command == 10927 {
                                claimed.push(need);
                            }
                        }
                        if change == Change::RefusalRole {
                            let mut data = role_data(&codec);
                            data["rid"] = json!(8);
                            stream
                                .write_all(&frame(&codec, 10301, &data))
                                .await
                                .unwrap();
                        }
                        let code = u8::from(!refusal);
                        match command {
                            14101 => {
                                json!({"code":code,"msg":"","day":7+num,"status":u8::from(num>0)})
                            }
                            21009 => json!({"code":code,"msg":""}),
                            10927 => json!({"code":code,"time":need}),
                            _ => json!({"code":code,"id":1}),
                        }
                    }
                    _ => panic!("unexpected basic guarded command {command}"),
                };
                let mut body = crate::codec::encode_fields(
                    &codec.schema.recv[&command.to_string()],
                    &value,
                    0,
                )
                .unwrap();
                if changed
                    && [Change::NativeTail, Change::NativeTruncated].contains(&change)
                    && [14100, 21008, 10926, 23606].contains(&command)
                {
                    if change == Change::NativeTail {
                        body.push(99);
                    } else {
                        body.truncate(body.len().saturating_sub(1));
                    }
                }
                if changed && change == Change::BadClock && command == 1199 {
                    body.truncate(1);
                }
                let outgoing = crate::codec::frame(command, &body).unwrap();
                if change == Change::PrefixAck && [14101, 21009, 10927, 23607].contains(&command) {
                    stream
                        .write_all(&outgoing[..outgoing.len() - 1])
                        .await
                        .unwrap();
                    break;
                }
                if stream.write_all(&outgoing).await.is_err() {
                    break;
                }
                value.take();
            }
            (commands, writes)
        });
        let session = Arc::new(
            Session::connect(
                address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap(),
        );
        let run_session = Arc::clone(&session);
        let run_journal = journal.clone();
        let run_cancel = cancel.clone();
        let result = tokio::task::spawn_blocking(move || {
            DURABLE_BOUNDARY.with(|slot| {
                *slot.borrow_mut() = Some((
                    prepared,
                    Box::new(move || {
                        start_lock.send(()).unwrap();
                        wait_ready.recv().unwrap();
                    }),
                ))
            });
            let result = tokio::runtime::Handle::current().block_on(async {
                let engine =
                    Engine::new(&run_session, &run_journal, &identity, &run_cancel).unwrap();
                run_mode(&engine, mode, false).await
            });
            DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            result
        })
        .await
        .unwrap();
        session.close().await;
        lock_thread.join().unwrap();
        let (commands, writes) = server.await.unwrap();
        assert_eq!(
            old_rows(&path),
            original,
            "unrelated original attempted row is immutable"
        );
        GuardRun {
            result,
            commands,
            writes,
            folder,
            journal,
            old: original,
        }
    }
    fn own_receipts(run: &GuardRun) -> Vec<(String, String, Option<String>)> {
        let db = rusqlite::Connection::open(run.folder.path().join("receipts.sqlite3")).unwrap();
        let mut statement=db.prepare("SELECT state,before_json,after_json FROM free_reward_receipts WHERE identity=? ORDER BY created,id").unwrap();
        statement
            .query_map([fixture_identity()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    fn assert_unsent(run: &GuardRun, change: Change) {
        assert_eq!(
            run.result.kind,
            Kind::Failed,
            "{change:?}: {}",
            run.result.detail
        );
        assert_eq!(run.result.done, 0, "{change:?}");
        assert!(run.writes.is_empty(), "{change:?}: {:?}", run.writes);
        let rows = own_receipts(run);
        assert_eq!(rows.len(), 1, "{change:?}");
        assert_eq!(rows[0].0, "not_sent", "{change:?}");
        assert!(rows[0].2.is_some());
        assert!(
            run.result
                .evidence
                .iter()
                .any(|row| row["notSent"] == true && row["attempted"] == false),
            "{change:?}"
        );
        assert!(run
            .journal
            .ensure_clear(&fixture_identity(), run.result.task)
            .is_ok());
        assert_eq!(run.old.len(), 1);
        assert!(run
            .commands
            .iter()
            .all(|cmd| [1199, 14100, 21008, 10926, 23606].contains(cmd)));
    }
    #[tokio::test]
    async fn sqlite_reserve_and_attempted_waits_revalidate_all_basic_native_scopes() {
        for mode in [Mode::Sign, Mode::Gift, Mode::Online, Mode::Point] {
            for prepared in [false, true] {
                for change in [
                    Change::Rid,
                    Change::Server,
                    Change::Name,
                    Change::BadRole,
                    Change::TailRole,
                    Change::Day,
                    Change::ClockBack,
                    Change::BadClock,
                    Change::Native,
                    Change::NativeTail,
                    Change::NativeTruncated,
                    Change::Cancel,
                ] {
                    let run = guarded_fixture(mode, prepared, change).await;
                    assert_unsent(&run, change);
                }
                let run = guarded_fixture(mode, prepared, Change::Stable).await;
                assert_eq!(
                    run.result.kind,
                    Kind::Completed,
                    "{mode:?} {prepared}: {}",
                    run.result.detail
                );
                let expected = if matches!(mode, Mode::Online | Mode::Point) {
                    2
                } else {
                    1
                };
                assert_eq!(run.writes.len(), expected);
                assert!(own_receipts(&run).iter().all(|row| row.0 == "confirmed"));
            }
        }
    }
    #[tokio::test]
    async fn native_clock_advance_succeeds_but_repeated_frozen_observations_do_not_reset_the_floor()
    {
        for mode in [Mode::Sign, Mode::Gift, Mode::Online, Mode::Point] {
            let moving = guarded_fixture(mode, true, Change::MovingClock).await;
            assert_eq!(
                moving.result.kind,
                Kind::Completed,
                "{mode:?}: {}",
                moving.result.detail
            );
            let frozen = guarded_fixture(mode, true, Change::FrozenClock).await;
            assert_unsent(&frozen, Change::FrozenClock);
        }
    }
    #[tokio::test]
    async fn sign_and_gift_final_readiness_does_not_retarget_or_claim_recharge_status() {
        for prepared in [false, true] {
            for change in [
                Change::SignDay,
                Change::SignStatus(1),
                Change::SignStatus(2),
                Change::SignStatus(3),
            ] {
                assert_unsent(&guarded_fixture(Mode::Sign, prepared, change).await, change);
            }
            for change in [Change::GiftStatus(1), Change::GiftStatus(2)] {
                assert_unsent(&guarded_fixture(Mode::Gift, prepared, change).await, change);
            }
        }
    }
    #[tokio::test]
    async fn online_final_seconds_may_grow_without_expanding_initial_targets() {
        for prepared in [false, true] {
            for change in [Change::OnlineGrowth, Change::OnlineCross] {
                let run = guarded_fixture(Mode::Online, prepared, change).await;
                assert_eq!(
                    run.result.kind,
                    Kind::Completed,
                    "{change:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.result.done, 2);
                assert_eq!(
                    run.writes,
                    vec![
                        json!({"command":10927,"values":{"time":1}}),
                        json!({"command":10927,"values":{"time":2}}),
                    ]
                );
            }
            for change in [
                Change::OnlineClaimed,
                Change::OnlineRemoved,
                Change::OnlineDuplicate,
                Change::OnlineUnknown,
            ] {
                assert_unsent(
                    &guarded_fixture(Mode::Online, prepared, change).await,
                    change,
                );
            }
        }
        let run = guarded_fixture(Mode::Online, true, Change::OnlineRollback).await;
        assert_eq!(run.result.kind, Kind::Failed);
        assert_eq!(run.result.done, 0);
        assert_eq!(run.writes.len(), 1);
        assert_eq!(own_receipts(&run)[0].0, "attempted");
    }
    #[tokio::test]
    async fn point_full_normalized_preflight_pins_every_paid_and_free_field() {
        for prepared in [false, true] {
            for change in (0..2).map(|field| Change::PointField(0, field)).chain(
                (1..=3).flat_map(|row| (0..4).map(move |field| Change::PointField(row, field))),
            ) {
                assert_unsent(
                    &guarded_fixture(Mode::Point, prepared, change).await,
                    change,
                );
            }
            let run = guarded_fixture(Mode::Point, prepared, Change::PointReorder).await;
            assert_eq!(run.result.kind, Kind::Completed, "{}", run.result.detail);
            assert_eq!(run.result.done, 2);
            assert!(run
                .writes
                .iter()
                .all(|row| row["values"] == json!({"id":1})));
        }
    }
    #[tokio::test]
    async fn partial_ack_prefix_and_contextless_refusals_remain_original_attempted() {
        for mode in [Mode::Sign, Mode::Gift, Mode::Online, Mode::Point] {
            for change in [
                Change::PrefixAck,
                Change::RefusalRole,
                Change::RefusalNative,
            ] {
                let run = guarded_fixture(mode, true, change).await;
                assert_eq!(run.result.kind, Kind::Failed, "{mode:?} {change:?}");
                assert_eq!(run.result.done, 0);
                assert_eq!(run.writes.len(), 1);
                assert_eq!(own_receipts(&run)[0].0, "attempted", "{mode:?} {change:?}");
                assert!(run
                    .journal
                    .ensure_clear(&fixture_identity(), run.result.task)
                    .is_err());
            }
        }
    }
    #[tokio::test]
    async fn later_preflight_refusal_preserves_prior_confirmed_actions_without_a_second_write() {
        for mode in [Mode::Online, Mode::Point] {
            for prepared in [false, true] {
                let run = guarded_fixture(mode, prepared, Change::SecondNative).await;
                assert_eq!(run.result.kind, Kind::Failed, "{mode:?}");
                assert_eq!(run.result.done, 1);
                assert_eq!(run.writes.len(), 1);
                let rows = own_receipts(&run);
                assert_eq!(rows.iter().filter(|row| row.0 == "confirmed").count(), 1);
                assert_eq!(rows.iter().filter(|row| row.0 == "not_sent").count(), 1);
                assert_eq!(rows.iter().filter(|row| row.0 == "attempted").count(), 0);
                assert!(run
                    .journal
                    .ensure_clear(&fixture_identity(), run.result.task)
                    .is_ok());
            }
        }
    }
    #[tokio::test]
    async fn cancellation_during_preflight_is_unsent_and_a_failed_cancel_save_stays_fenced() {
        for mode in [Mode::Sign, Mode::Gift, Mode::Online, Mode::Point] {
            assert_unsent(
                &guarded_fixture(mode, true, Change::CancelPreflight).await,
                Change::CancelPreflight,
            );
            let run = guarded_fixture(mode, true, Change::CancelSaveFail).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert_eq!(run.result.done, 0);
            assert!(run.writes.is_empty());
            assert_eq!(own_receipts(&run)[0].0, "attempted");
            assert!(run
                .journal
                .ensure_clear(&fixture_identity(), run.result.task)
                .is_err());
            assert!(run.result.detail.contains("未发送凭据保存失败"));
            assert!(run
                .result
                .evidence
                .iter()
                .any(|row| row["notSent"] == true && row["attempted"] == false));
        }
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ReconcileFault {
        None,
        Rid,
        Server,
        Name,
        BadRole,
        TailRole,
        Day,
        ClockBack,
        ChangedObservation,
        ChangedOriginal,
        OldDay,
        Reserved,
        Multiple,
        Reordered,
        LevelOnly,
        PendingRun(Mode, bool, bool),
        Disabled,
    }
    async fn reconciliation_fixture(
        fault: ReconcileFault,
    ) -> (Result<Value, String>, Vec<u16>, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let identity = fixture_identity();
        let pending_mode = if let ReconcileFault::PendingRun(mode, _, _) = fault {
            mode
        } else {
            Mode::Point
        };
        let action = match pending_mode {
            Mode::Sign => FreeAction::Sign,
            Mode::Gift => FreeAction::DailyGift,
            Mode::Online => FreeAction::OnlineTier(1),
            Mode::Point => FreeAction::PointGold,
        };
        let before = match pending_mode {
            Mode::Sign => json!({"day":7,"status":0}),
            Mode::Gift => json!({"status":0}),
            Mode::Online => json!({"time":240,"list":[]}),
            Mode::Point => point_state(0),
        };
        let old_day = fault == ReconcileFault::OldDay
            || matches!(fault, ReconcileFault::PendingRun(_, _, true));
        let started = NOW - if old_day { 86400 } else { 0 };
        if fault != ReconcileFault::Disabled {
            let mut permit = journal
                .reserve(&identity, action, "original-cycle", started.into(), &before)
                .unwrap();
            if fault != ReconcileFault::Reserved
                && !matches!(fault, ReconcileFault::PendingRun(_, false, _))
            {
                permit.prepare_send(started.into()).unwrap();
            }
            drop(permit);
            if fault == ReconcileFault::Multiple {
                rusqlite::Connection::open(&path).unwrap().execute(
                    "INSERT INTO free_reward_receipts SELECT id||'-second',identity,task,action,cycle,day,state,before_json,after_json,created,updated FROM free_reward_receipts",
                    [],
                ).unwrap();
            }
        }
        let saved = if fault == ReconcileFault::Disabled {
            vec![]
        } else {
            let db = rusqlite::Connection::open(&path).unwrap();
            let mut statement = db
                .prepare("SELECT state,before_json,cycle,day FROM free_reward_receipts ORDER BY id")
                .unwrap();
            statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        let cancel = CancellationToken::new();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let db_path = path.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let mut commands = vec![];
            let mut reads = 0;
            let mut signature = None;
            let mut index = 0;
            let anchor = std::time::Instant::now();
            while let Ok(len) = stream.read_u32().await {
                let mut bytes = vec![0; len as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut position = 0;
                let values = crate::codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut position,
                    0,
                )
                .unwrap();
                assert_eq!(position, bytes.len() - 2);
                if command == 1197 {
                    index += 1;
                    assert_eq!(values["idx"], index);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signature = signature.take().unwrap();
                assert_eq!(
                    signature,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signature["time"].as_u64().unwrap() as u32
                    )
                );
                assert_eq!(values, json!({}));
                commands.push(command);
                assert!(
                    [1199, 23606].contains(&command),
                    "reconciliation never sends a gameplay request"
                );
                if commands.len() == 1 {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                }
                let mut pushes = vec![];
                let value = match command {
                    1199 => {
                        json!({"time":NOW+anchor.elapsed().as_secs() as u32+if fault==ReconcileFault::Day && reads>=2 {86400}else{0}})
                    }
                    _ => {
                        reads += 1;
                        let mut state = point_state(1);
                        if reads == 2 {
                            match fault {
                                ReconcileFault::Rid
                                | ReconcileFault::Server
                                | ReconcileFault::Name
                                | ReconcileFault::LevelOnly => {
                                    let mut data = role_data(&codec);
                                    match fault {
                                        ReconcileFault::Rid => data["rid"] = json!(8),
                                        ReconcileFault::Server => data["srv_id"] = json!("ns_301"),
                                        ReconcileFault::Name => {
                                            data["name"] = json!("OtherFixture")
                                        }
                                        _ => data["lev"] = json!(71),
                                    }
                                    pushes.extend(frame(&codec, 10301, &data));
                                }
                                ReconcileFault::BadRole => {
                                    pushes.extend(crate::codec::frame(10301, &[0]).unwrap())
                                }
                                ReconcileFault::TailRole => {
                                    let mut body = crate::codec::encode_fields(
                                        &codec.schema.recv["10301"],
                                        &role_data(&codec),
                                        0,
                                    )
                                    .unwrap();
                                    body.push(99);
                                    pushes.extend(crate::codec::frame(10301, &body).unwrap());
                                }
                                ReconcileFault::Day => {
                                    pushes.extend(frame(&codec, 1199, &json!({"time":NOW+86400})))
                                }
                                ReconcileFault::ClockBack => {
                                    pushes.extend(frame(&codec, 1199, &json!({"time":NOW-20})))
                                }
                                ReconcileFault::ChangedObservation => {
                                    state["list"][0]["num"] = json!(2)
                                }
                                ReconcileFault::ChangedOriginal => {
                                    rusqlite::Connection::open(&db_path).unwrap().execute("UPDATE free_reward_receipts SET cycle='concurrent-original-change'",[]).unwrap();
                                }
                                ReconcileFault::Reordered => {
                                    state["list"].as_array_mut().unwrap().reverse()
                                }
                                _ => {}
                            }
                        }
                        state
                    }
                };
                pushes.extend(frame(&codec, command, &value));
                if stream.write_all(&pushes).await.is_err() {
                    break;
                }
            }
            commands
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        let result = match fault {
            ReconcileFault::PendingRun(mode, _, _) => {
                let summary = run_mode(&engine, mode, false).await;
                assert_eq!(summary.kind, Kind::Failed);
                assert_eq!(summary.done, 0);
                Err(summary.detail)
            }
            ReconcileFault::Disabled => {
                let summary = engine.point_gold(false, false, &role()).await;
                assert_eq!(summary.kind, Kind::Skipped);
                assert_eq!(summary.done, 0);
                Ok(json!({"disabled":true}))
            }
            _ => engine.reconcile_point(&role()).await,
        };
        session.close().await;
        let commands = server.await.unwrap();
        if fault == ReconcileFault::Disabled {
            assert!(!path.exists());
        } else {
            let db = rusqlite::Connection::open(&path).unwrap();
            let mut statement = db
                .prepare("SELECT state,before_json,cycle,day FROM free_reward_receipts ORDER BY id")
                .unwrap();
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(rows.len(), saved.len());
            for (row, original) in rows.iter().zip(saved) {
                assert_eq!(row.1, original.1, "original native before proof retained");
                assert_eq!(row.3, original.3, "original service day retained");
                if fault == ReconcileFault::ChangedOriginal {
                    assert_eq!(row.2, "concurrent-original-change");
                } else {
                    assert_eq!(row.2, original.2, "original cycle retained");
                }
                assert_eq!(
                    row.0,
                    if result.is_ok() {
                        "confirmed"
                    } else {
                        &original.0
                    }
                );
            }
            let audit = db
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE name='free_reward_resolution'",
                    [],
                    |row| row.get::<_, usize>(0),
                )
                .unwrap();
            assert_eq!(audit, usize::from(result.is_ok()));
            if result.is_ok() {
                assert_eq!(db.query_row("SELECT COUNT(*) FROM free_reward_resolution WHERE original_state='attempted'",[],|row|row.get::<_,usize>(0)).unwrap(),1);
            }
        }
        (result, commands, folder)
    }
    #[tokio::test]
    async fn point_reconciliation_keeps_native_role_day_and_original_sql_cas_audit() {
        for fault in [
            ReconcileFault::None,
            ReconcileFault::Reordered,
            ReconcileFault::LevelOnly,
            ReconcileFault::Rid,
            ReconcileFault::Server,
            ReconcileFault::Name,
            ReconcileFault::BadRole,
            ReconcileFault::TailRole,
            ReconcileFault::Day,
            ReconcileFault::ClockBack,
            ReconcileFault::ChangedObservation,
            ReconcileFault::ChangedOriginal,
            ReconcileFault::OldDay,
            ReconcileFault::Reserved,
            ReconcileFault::Multiple,
        ] {
            let (result, commands, _folder) = reconciliation_fixture(fault).await;
            let valid = [
                ReconcileFault::None,
                ReconcileFault::Reordered,
                ReconcileFault::LevelOnly,
            ]
            .contains(&fault);
            assert_eq!(result.is_ok(), valid, "{fault:?}: {result:?}");
            assert!(commands
                .iter()
                .all(|command| [1199, 23606].contains(command)));
            if valid {
                assert_eq!(result.unwrap()["gameplayWrites"], 0);
            }
        }
    }
    #[tokio::test]
    async fn crashed_reserved_or_prepared_basic_receipts_fence_restarts_and_next_days() {
        for mode in [Mode::Sign, Mode::Gift, Mode::Online, Mode::Point] {
            for prepared in [false, true] {
                for next_day in [false, true] {
                    let (result, commands, _folder) = reconciliation_fixture(
                        ReconcileFault::PendingRun(mode, prepared, next_day),
                    )
                    .await;
                    assert!(result.is_err());
                    assert!(
                        commands.is_empty(),
                        "old receipt refuses before any native request"
                    );
                }
            }
        }
        let (result, commands, _folder) = reconciliation_fixture(ReconcileFault::Disabled).await;
        assert!(result.is_ok());
        assert!(
            commands.is_empty(),
            "disabled point-gold does not read or create a store"
        );
    }
    #[test]
    fn point_reconciliation_needs_exact_single_increment_and_repeated_state() {
        let before = json!({"ref_time":100,"camp_type":0,"list":[
            {"id":1,"price":0,"gain":100,"num":0,"max":3},
            {"id":2,"price":20,"gain":200,"num":0,"max":10},
            {"id":3,"price":50,"gain":500,"num":0,"max":10}]});
        let mut after = before.clone();
        after["list"][0]["num"] = json!(1);
        assert_eq!(
            point_observation_matches(&before, &after, &after).unwrap(),
            (0, 1)
        );
        for changed in [
            before.clone(),
            {
                let mut v = after.clone();
                v["ref_time"] = json!(200);
                v
            },
            {
                let mut v = after.clone();
                v["list"][1]["num"] = json!(1);
                v
            },
            {
                let mut v = after.clone();
                v["list"][0]["num"] = json!(2);
                v
            },
        ] {
            assert!(point_observation_matches(&before, &changed, &changed).is_err());
        }
        assert!(point_observation_matches(&before, &after, &before).is_err());
    }
    #[test]
    fn point_parser_refuses_incomplete_duplicate_unknown_or_overused_rows() {
        let base = point_state(0);
        let mut bad = vec![json!({})];
        for (row, key, value) in [
            (0, "id", json!(2)),
            (0, "id", json!(4)),
            (0, "num", json!(3)),
            (0, "max", json!(4)),
            (0, "price", json!(1)),
            (0, "gain", json!(0)),
            (1, "num", json!(11)),
            (2, "price", json!(65536)),
        ] {
            let mut changed = base.clone();
            changed["list"][row][key] = value;
            bad.push(changed);
        }
        let mut missing = base.clone();
        missing["list"].as_array_mut().unwrap().pop();
        bad.push(missing);
        let mut camp = base.clone();
        camp["camp_type"] = json!(2);
        bad.push(camp);
        for changed in bad {
            assert!(points(changed.clone()).is_err(), "{changed}");
        }
        let mut reordered = base.clone();
        reordered["list"].as_array_mut().unwrap().reverse();
        assert_eq!(points(base).unwrap(), points(reordered).unwrap());
    }
    async fn fixture(
        mode: Mode,
        fault: Fault,
        dry: bool,
    ) -> (ResultSummary, Vec<u16>, tempfile::TempDir, Journal) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut commands = vec![];
            let mut writes = 0;
            let mut claimed = vec![];
            let mut num = 0;
            let mut signature: Option<Value> = None;
            let mut signature_index = 0;
            let anchor = std::time::Instant::now();
            while let Ok(len) = stream.read_u32().await {
                let mut bytes = vec![0; len as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut position = 0;
                let body = crate::codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut position,
                    0,
                )
                .unwrap();
                assert_eq!(position, bytes.len() - 2);
                if command == 1197 {
                    signature_index += 1;
                    assert_eq!(body["idx"], signature_index);
                    assert!(signature.replace(body).is_none());
                    continue;
                }
                let signed = signature.take().expect("every basic request is signed");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        signature_index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                commands.push(command);
                if command == 1199 && commands.len() == 1 {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                }
                let value = match command {
                    1199 => {
                        json!({"time":NOW+anchor.elapsed().as_secs() as u32+if fault==Fault::NewDay && writes>0 {86400}else{0}})
                    }
                    14100 => json!({"day":if fault==Fault::DayOverflow {255}else{7+num},
                        "status":if fault==Fault::InvalidStatus {3}else if fault==Fault::Already {2}else if num>0 {1}else{0}}),
                    21008 => json!({"status":if num>0 {1}else{0}}),
                    10926 => {
                        json!({"time":240,"list":claimed.iter().map(|time|json!({"time":time})).collect::<Vec<_>>()})
                    }
                    23606 => json!({"ref_time":100,"camp_type":0,"list":[
                        {"id":1,"price":if fault==Fault::Price {50}else{0},"gain":100,"num":num,"max":if fault==Fault::Empty {0}else{2}},
                        {"id":2,"price":20,"gain":200,"num":if fault==Fault::PaidChanged && writes>0 {1}else{0},"max":10},
                        {"id":3,"price":50,"gain":500,"num":0,"max":10}]}),
                    14101 | 21009 | 10927 | 23607 => {
                        writes += 1;
                        if fault == Fault::CancelSecond && writes == 2 {
                            server_cancel.cancel();
                            break;
                        }
                        if fault == Fault::Eof {
                            break;
                        }
                        let apply = fault != Fault::NoProgress
                            && fault != Fault::Rejected
                            && !(fault == Fault::Partial && writes > 1);
                        if command == 23607 {
                            assert_eq!(body, json!({"id":1}));
                        }
                        if command == 14101 {
                            assert_eq!(body, json!({}));
                        }
                        let need = if command == 10927 {
                            tiers()
                                .iter()
                                .find(|(index, _)| Some(u64::from(*index)) == body["time"].as_u64())
                                .unwrap()
                                .1
                        } else {
                            0
                        };
                        if apply {
                            num += 1;
                            if command == 10927 {
                                claimed.push(need);
                            }
                        }
                        match command {
                            14101 => json!({"code":if fault==Fault::Rejected {0}else{1},"msg":"",
                                "day":if fault==Fault::WrongDay {9}else{7+num},
                                "status":if fault==Fault::WrongAck {2}else if num>0 {1}else{0}}),
                            21009 => {
                                json!({"code":if fault==Fault::Rejected {0}else if fault==Fault::WrongAck {2}else{1},"msg":""})
                            }
                            10927 => {
                                json!({"code":if fault==Fault::Rejected {0}else{1},"time":if fault==Fault::WrongAck {7}else{need}})
                            }
                            _ => {
                                json!({"code":if fault==Fault::Rejected {0}else{1},"id":if fault==Fault::WrongAck {2}else{1}})
                            }
                        }
                    }
                    _ => panic!("unexpected reward command {command}"),
                };
                let body = crate::codec::encode_fields(
                    &codec.schema.recv[&command.to_string()],
                    &value,
                    0,
                )
                .unwrap();
                if fault == Fault::NewDay && writes > 0 {
                    stream
                        .write_all(
                            &crate::codec::frame(1199, &(NOW + 86400).to_be_bytes()).unwrap(),
                        )
                        .await
                        .unwrap();
                }
                stream
                    .write_all(&crate::codec::frame(command, &body).unwrap())
                    .await
                    .unwrap();
            }
            commands
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        if fault == Fault::CancelBefore {
            cancel.cancel();
        }
        let result = match mode {
            Mode::Sign => engine.sign(dry, &role()).await,
            Mode::Gift => engine.daily_gift(dry, &role()).await,
            Mode::Online => engine.online(dry, &role()).await,
            Mode::Point => engine.point_gold(dry, true, &role()).await,
        };
        session.close().await;
        (result, server.await.unwrap(), folder, journal)
    }
    #[test]
    fn python_reward_validation_fixtures_match() {
        let fixtures =
            serde_json::from_str::<Value>(include_str!("../../../data/reward-contract.json"))
                .unwrap();
        for case in fixtures["fixtures"].as_array().unwrap() {
            let accepted = if case["kind"] == "online" {
                online(case["value"].clone()).is_ok()
            } else {
                points(case["value"].clone()).is_ok()
            };
            assert_eq!(accepted, case["accepted"].as_bool().unwrap(), "{case}");
        }
        assert_eq!(tiers().len(), 12);
    }
    #[tokio::test]
    async fn free_engines_confirm_independent_states() {
        for (mode, task, count) in [
            (Mode::Sign, "sign", 1),
            (Mode::Gift, "dailygift", 1),
            (Mode::Online, "online", 2),
            (Mode::Point, "goldtouch", 2),
        ] {
            let (result, commands, _folder, journal) = fixture(mode, Fault::None, false).await;
            assert_eq!(result.kind, Kind::Completed);
            assert_eq!(result.done, count);
            assert_eq!(
                commands
                    .iter()
                    .filter(|cmd| [14101, 21009, 10927, 23607].contains(cmd))
                    .count(),
                count
            );
            assert!(journal
                .ensure_clear(
                    &crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap(),
                    task
                )
                .is_ok());
        }
    }
    #[tokio::test]
    async fn previews_read_only_and_never_create_receipts() {
        for mode in [Mode::Sign, Mode::Gift, Mode::Online, Mode::Point] {
            let (result, commands, folder, _) = fixture(mode, Fault::None, true).await;
            assert_eq!(result.kind, Kind::Queried);
            assert_eq!(result.done, 0);
            assert!(commands
                .iter()
                .all(|cmd| [1199, 14100, 21008, 10926, 23606].contains(cmd)));
            assert!(!folder.path().join("receipts.sqlite3").exists());
        }
    }
    #[tokio::test]
    async fn cancellation_before_run_never_reads_or_creates_a_receipt() {
        for mode in [Mode::Sign, Mode::Gift, Mode::Online, Mode::Point] {
            let (result, commands, folder, _) = fixture(mode, Fault::CancelBefore, false).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 0);
            assert!(commands.is_empty());
            assert!(!folder.path().join("receipts.sqlite3").exists());
        }
    }
    #[tokio::test]
    async fn eof_wrong_ack_and_unconfirmed_states_preserve_pending_without_replays() {
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        for mode in [Mode::Sign, Mode::Gift, Mode::Online, Mode::Point] {
            for fault in [
                Fault::Eof,
                Fault::WrongAck,
                Fault::NoProgress,
                Fault::NewDay,
            ] {
                let (result, commands, _folder, journal) = fixture(mode, fault, false).await;
                assert_eq!(result.kind, Kind::Failed);
                assert!(result.basic_write_unresolved());
                assert_eq!(result.done, 0);
                assert_eq!(
                    commands
                        .iter()
                        .filter(|cmd| [14101, 21009, 10927, 23607].contains(cmd))
                        .count(),
                    1
                );
                assert!(journal.ensure_clear(&identity, result.task).is_err());
            }
        }
    }
    #[tokio::test]
    async fn partial_rewards_keep_the_confirmed_count_and_fence_only_the_unknown_attempt() {
        for mode in [Mode::Online, Mode::Point] {
            let (result, commands, folder, _) = fixture(mode, Fault::Partial, false).await;
            assert_eq!(result.kind, Kind::Failed);
            assert!(result.basic_write_unresolved());
            assert_eq!(result.done, 1);
            assert_eq!(
                commands
                    .iter()
                    .filter(|cmd| [10927, 23607].contains(cmd))
                    .count(),
                2
            );
            let db = rusqlite::Connection::open(folder.path().join("receipts.sqlite3")).unwrap();
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE state='confirmed'",
                    [],
                    |r| r.get::<_, usize>(0)
                )
                .unwrap(),
                1
            );
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE state='attempted'",
                    [],
                    |r| r.get::<_, usize>(0)
                )
                .unwrap(),
                1
            );
        }
    }
    #[tokio::test]
    async fn free_point_gold_never_uses_paid_rows_or_guesses_free_prices() {
        for fault in [Fault::Price, Fault::Empty, Fault::PaidChanged] {
            let (result, commands, folder, _) = fixture(Mode::Point, fault, false).await;
            match fault {
                Fault::Price => {
                    assert_eq!(result.kind, Kind::Failed);
                    assert!(!commands.contains(&23607));
                }
                Fault::Empty => {
                    assert_eq!(result.kind, Kind::Ready);
                    assert!(!commands.contains(&23607));
                }
                _ => {
                    assert_eq!(result.kind, Kind::Failed);
                    assert_eq!(commands.iter().filter(|cmd| **cmd == 23607).count(), 1);
                }
            }
            if fault != Fault::PaidChanged {
                assert!(!folder.path().join("receipts.sqlite3").exists());
            }
        }
    }
    #[tokio::test]
    async fn definite_rejections_are_audited_and_not_retried_inside_the_run() {
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        for mode in [Mode::Sign, Mode::Gift, Mode::Online, Mode::Point] {
            let (result, commands, _folder, journal) = fixture(mode, Fault::Rejected, false).await;
            assert!(!result.basic_write_unresolved());
            assert!(result.evidence.iter().any(|fact| fact["rejected"] == true));
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 0);
            assert_eq!(
                commands
                    .iter()
                    .filter(|cmd| [14101, 21009, 10927, 23607].contains(cmd))
                    .count(),
                1
            );
            assert!(journal.ensure_clear(&identity, result.task).is_ok());
        }
    }
    #[tokio::test]
    async fn sign_in_needs_matching_ack_new_day_and_claimed_state() {
        for fault in [
            Fault::Already,
            Fault::InvalidStatus,
            Fault::DayOverflow,
            Fault::WrongDay,
        ] {
            let (result, commands, _folder, journal) = fixture(Mode::Sign, fault, false).await;
            assert_eq!(result.done, 0);
            if fault == Fault::Already {
                assert_eq!(result.kind, Kind::Ready);
            } else {
                assert_eq!(result.kind, Kind::Failed);
            }
            assert_eq!(
                commands.iter().filter(|cmd| **cmd == 14101).count(),
                usize::from(fault == Fault::WrongDay)
            );
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            assert_eq!(
                journal.ensure_clear(&identity, "sign").is_ok(),
                fault != Fault::WrongDay
            );
        }
        for value in [
            json!({}),
            json!({"day":true,"status":0}),
            json!({"day":256,"status":0}),
            json!({"day":1,"status":null}),
            json!({"day":1,"status":3}),
        ] {
            assert!(sign(value).is_err());
        }
    }
    #[tokio::test]
    async fn cancellation_after_first_claim_preserves_progress_and_unknown_second_attempt() {
        for mode in [Mode::Online, Mode::Point] {
            let (result, commands, folder, journal) =
                fixture(mode, Fault::CancelSecond, false).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 1);
            assert_eq!(
                commands
                    .iter()
                    .filter(|cmd| [10927, 23607].contains(cmd))
                    .count(),
                2
            );
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            assert!(journal.ensure_clear(&identity, result.task).is_err());
            assert_eq!(
                result
                    .evidence
                    .iter()
                    .filter(|row| row["confirmed"] == true)
                    .count(),
                1
            );
            let db = rusqlite::Connection::open(folder.path().join("receipts.sqlite3")).unwrap();
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE state='confirmed'",
                    [],
                    |row| row.get::<_, usize>(0)
                )
                .unwrap(),
                1
            );
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE state='attempted'",
                    [],
                    |row| row.get::<_, usize>(0)
                )
                .unwrap(),
                1
            );
        }
    }
}

pub(crate) use task_rewards::dispatch_actor_read::dispatch_planner_row as dispatch_read_daily_row;
#[path="free_rewards/periodic_gold.rs"]pub(crate) mod periodic_gold;
