//! Native new-order tasks and earned free/already-owned advanced level rewards.
use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{assets::SessionNonce, codec::Field, login::gateway::Role, receipts::FreeAction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    claim: bool,
    submit_tasks: bool,
    maximum: u8,
    dry: bool,
}
impl Options {
    pub fn from_saved(value: &Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("英靈戰令设置必须为对象")?;
        if object.len() != 4
            || object.keys().any(|key| {
                !["claim", "submit_tasks", "max_claim", "dry_run"].contains(&key.as_str())
            })
        {
            return Err("英靈戰令必须完整保留四项已保存设置".into());
        }
        let boolean = |key: &str| value[key].as_bool().ok_or("英靈戰令开关必须为布尔值");
        Ok(Self {
            claim: boolean("claim")?,
            submit_tasks: boolean("submit_tasks")?,
            maximum: value["max_claim"]
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .filter(|n| *n <= 50)
                .ok_or("英靈戰令本轮领取上限必须为0至50")?,
            dry: boolean("dry_run")?,
        })
    }
    pub fn enabled(self) -> bool {
        self.claim && self.maximum > 0
    }
    pub fn preview(self) -> bool {
        self.dry || !self.enabled()
    }
    pub fn maximum(self) -> u8 {
        self.maximum
    }
    pub fn dry(self) -> bool {
        self.dry
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Rules {
    schema: u8,
    icon_id: u16,
    open_level: u16,
    merit_id: u32,
    periods: BTreeMap<u8, Period>,
    source_hashes: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Period {
    card_id: u32,
    levels: Vec<LevelRule>,
    tasks: BTreeMap<u32, TaskRule>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LevelRule {
    lev: u16,
    exp: u32,
    min_lev: u32,
    max_lev: u32,
    reward: Vec<(u32, u32)>,
    rmb_reward: Vec<(u32, u32)>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TaskRule {
    id: u32,
    #[serde(rename = "type")]
    kind: u8,
    title: String,
    min_day: u32,
    max_day: u32,
    min_level: u32,
    max_level: u32,
    target: u32,
    award: Vec<(u32, u32)>,
}
fn reward_pairs_valid(pairs: &[(u32, u32)]) -> bool {
    pairs.iter().all(|(id, count)| *id > 0 && *count > 0)
}
fn rules_valid(rules: &Rules) -> bool {
    let mut cards = BTreeSet::new();
    rules.schema == 1
        && rules.icon_id == 617
        && rules.open_level > 0
        && rules.merit_id == 80265
        && !rules.periods.is_empty()
        && !rules.source_hashes.is_empty()
        && rules
            .source_hashes
            .values()
            .all(|hash| hash.len() == 64 && hash.bytes().all(|value| value.is_ascii_hexdigit()))
        && rules.periods.iter().all(|(period, group)| {
            if *period == 0
                || group.card_id == 0
                || !cards.insert(group.card_id)
                || group.levels.is_empty()
                || group.tasks.is_empty()
            {
                return false;
            }
            let mut ranges: BTreeMap<u16, Vec<(u32, u32)>> = BTreeMap::new();
            for row in &group.levels {
                if row.lev == 0
                    || row.min_lev == 0
                    || row.min_lev > row.max_lev
                    || !reward_pairs_valid(&row.reward)
                    || !reward_pairs_valid(&row.rmb_reward)
                {
                    return false;
                }
                let previous = ranges.entry(row.lev).or_default();
                if previous
                    .iter()
                    .any(|(low, high)| (*low).max(row.min_lev) <= (*high).min(row.max_lev))
                {
                    return false;
                }
                previous.push((row.min_lev, row.max_lev));
            }
            group.tasks.iter().all(|(id, task)| {
                *id > 0
                    && task.id == *id
                    && [7, 8].contains(&task.kind)
                    && !task.title.is_empty()
                    && (1..=30).contains(&task.min_day)
                    && (task.min_day..=30).contains(&task.max_day)
                    && task.min_level > 0
                    && task.min_level <= task.max_level
                    && task.target > 0
                    && task.award.len() == 1
                    && task.award[0].0 == rules.merit_id
                    && task.award[0].1 > 0
            })
        })
}
fn rules() -> Result<&'static Rules, String> {
    static RULES: OnceLock<Result<Rules, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let raw = crate::embedded_json::gunzip_bytes(include_bytes!(
                "../../../../data/gz/new-order-rules.json.gz"
            ))
            .map_err(|_| "英靈戰令公开原生配置缺失")?;
            let rules: Rules =
                serde_json::from_slice(&raw).map_err(|_| "英靈戰令公开原生配置缺失")?;
            if !rules_valid(&rules) {
                return Err("英靈戰令周期、档位、任务或原生来源配置无效".into());
            }
            Ok(rules)
        })
        .as_ref()
        .map_err(Clone::clone)
}
impl Period {
    fn tiers(&self, period_level: u32) -> Result<BTreeMap<u16, &LevelRule>, String> {
        let mut result = BTreeMap::new();
        for row in self
            .levels
            .iter()
            .filter(|row| (row.min_lev..=row.max_lev).contains(&period_level))
        {
            if result.insert(row.lev, row).is_some() {
                return Err("英靈戰令周期开始等级对应多个同档奖励".into());
            }
        }
        if result.is_empty()
            || result.values().next().is_none_or(|row| row.exp != 0)
            || result.keys().copied().ne(1..=result.len() as u16)
            || result
                .values()
                .zip(result.values().skip(1))
                .any(|(a, b)| b.exp <= a.exp)
        {
            return Err("英靈戰令周期开始等级没有完整且连续的功勋奖励配置".into());
        }
        Ok(result)
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct TaskTarget {
    period: u8,
    id: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskTargetWire {
    period: u8,
    id: u32,
}
impl<'de> Deserialize<'de> for TaskTarget {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = TaskTargetWire::deserialize(deserializer)?;
        let target = Self {
            period: value.period,
            id: value.id,
        };
        if !target.valid() {
            return Err(serde::de::Error::custom(
                "invalid native new-order task target",
            ));
        }
        Ok(target)
    }
}
impl TaskTarget {
    pub(crate) fn valid(&self) -> bool {
        rules().is_ok_and(|rules| {
            rules
                .periods
                .get(&self.period)
                .is_some_and(|group| group.tasks.contains_key(&self.id))
        })
    }
    pub(crate) fn id(&self) -> u32 {
        self.id
    }
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct LevelTarget {
    period: u8,
    id: u16,
    tracks: u8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LevelTargetWire {
    period: u8,
    id: u16,
    tracks: u8,
}
impl<'de> Deserialize<'de> for LevelTarget {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = LevelTargetWire::deserialize(deserializer)?;
        let target = Self {
            period: value.period,
            id: value.id,
            tracks: value.tracks,
        };
        if !target.valid() {
            return Err(serde::de::Error::custom(
                "invalid native new-order level target",
            ));
        }
        Ok(target)
    }
}
impl LevelTarget {
    pub(crate) fn valid(&self) -> bool {
        (1..=3).contains(&self.tracks)
            && rules().is_ok_and(|rules| {
                rules.periods.get(&self.period).is_some_and(|group| {
                    group.levels.iter().any(|row| {
                        row.lev == self.id
                            && (self.tracks & 1 == 0 || !row.reward.is_empty())
                            && (self.tracks & 2 == 0 || !row.rmb_reward.is_empty())
                    })
                })
            })
    }
    pub(crate) fn id(&self) -> u16 {
        self.id
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Task {
    id: u32,
    #[serde(rename = "type")]
    kind: u8,
    finish: u8,
    target_val: u32,
    value: u32,
    end_time: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Base {
    period: u8,
    cur_day: u32,
    end_time: u32,
    lev: u32,
    exp: u32,
    period_lev: u32,
    day_lev: u32,
    week_lev: u32,
    rmb_status: u8,
    list: Vec<Task>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Reward {
    id: u16,
    status: u8,
    rmb_status: u8,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Rewards {
    lev: u32,
    reward_list: Vec<Reward>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Card {
    id: u32,
    status: u8,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Cards {
    rmb_status: u8,
    list: Vec<Card>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct State {
    base: Base,
    rewards: Rewards,
    cards: Cards,
}
impl State {
    fn parse(base: Value, rewards: Value, cards: Value) -> Result<Self, String> {
        let mut state = Self {
            base: serde_json::from_value(base).map_err(|_| "英靈戰令任务状态不完整")?,
            rewards: serde_json::from_value(rewards).map_err(|_| "英靈戰令奖励状态不完整")?,
            cards: serde_json::from_value(cards).map_err(|_| "英靈戰令进阶卡状态不完整")?,
        };
        if state.base.rmb_status > 1
            || state.cards.rmb_status > 1
            || state.base.lev != state.rewards.lev
            || state.base.rmb_status != state.cards.rmb_status
        {
            return Err("英靈戰令三项查询的等级或进阶身份不一致".into());
        }
        let mut task_ids = BTreeSet::new();
        if state.base.list.iter().any(|row| {
            row.id == 0 || row.finish > 2 || ![7, 8].contains(&row.kind) || !task_ids.insert(row.id)
        }) {
            return Err("英靈戰令任务身份重复、类型或状态无效".into());
        }
        state.base.list.sort_by_key(|row| row.id);
        if state.inactive() {
            return Ok(state);
        }
        let rules = rules()?;
        let group = rules
            .periods
            .get(&state.base.period)
            .ok_or("英靈戰令当前周期配置未知")?;
        if !(1..=30).contains(&state.base.cur_day)
            || state.base.day_lev == 0
            || state.base.week_lev == 0
        {
            return Err("英靈戰令当前天数或任务起始等级无效".into());
        }
        let tiers = group.tiers(state.base.period_lev)?;
        let mut reward_rows = BTreeMap::new();
        for row in state.rewards.reward_list {
            if row.status > 1
                || row.rmb_status > 1
                || !tiers.contains_key(&row.id)
                || reward_rows.insert(row.id, row).is_some()
            {
                return Err("英靈戰令奖励档位未知、重复或状态无效".into());
            }
        }
        state.rewards.reward_list = tiers
            .keys()
            .map(|id| {
                reward_rows.remove(id).unwrap_or(Reward {
                    id: *id,
                    status: 0,
                    rmb_status: 0,
                })
            })
            .collect();
        let known_cards: BTreeSet<_> = rules.periods.values().map(|group| group.card_id).collect();
        let mut card_ids = BTreeSet::new();
        if state
            .cards
            .list
            .iter()
            .any(|row| !known_cards.contains(&row.id) || row.status > 1 || !card_ids.insert(row.id))
        {
            return Err("英靈戰令进阶卡身份未知、重复或状态无效".into());
        }
        state.cards.list.sort_by_key(|row| row.id);
        Ok(state)
    }
    fn inactive(&self) -> bool {
        self.base.period == 0
            && self.base.cur_day == 0
            && self.base.end_time == 0
            && self.base.lev == 0
            && self.base.exp == 0
            && self.base.period_lev == 0
            && self.base.day_lev == 0
            && self.base.week_lev == 0
            && self.base.rmb_status == 0
            && self.base.list.is_empty()
            && self.rewards.lev == 0
            && self.rewards.reward_list.is_empty()
            && self.cards.rmb_status == 0
            && self.cards.list.is_empty()
    }
    fn period(&self) -> Result<&'static Period, String> {
        rules()?
            .periods
            .get(&self.base.period)
            .ok_or("英靈戰令当前周期配置未知".into())
    }
    fn active(&self, now: i64) -> bool {
        !self.inactive() && i64::from(self.base.end_time) > now
    }
    fn same_window(&self, other: &Self) -> bool {
        self.base.period == other.base.period
            && self.base.cur_day == other.base.cur_day
            && self.base.end_time == other.base.end_time
            && self.base.period_lev == other.base.period_lev
            && self.base.day_lev == other.base.day_lev
            && self.base.week_lev == other.base.week_lev
            && self.cards == other.cards
            && self.base.rmb_status == other.base.rmb_status
    }
    fn tasks_ready(&self, now: i64) -> Result<Vec<TaskTarget>, String> {
        if !self.active(now) {
            return Ok(vec![]);
        }
        let group = self.period()?;
        self.base
            .list
            .iter()
            .filter(|row| row.finish == 1 && i64::from(row.end_time) > now)
            .map(|row| {
                let rule = group.tasks.get(&row.id).ok_or("英靈戰令可交任务配置未知")?;
                let level = if row.kind == 7 {
                    self.base.day_lev
                } else {
                    self.base.week_lev
                };
                if row.kind != rule.kind
                    || !(rule.min_day..=rule.max_day).contains(&self.base.cur_day)
                    || !(rule.min_level..=rule.max_level).contains(&level)
                    || row.target_val != rule.target
                    || row.value < row.target_val
                {
                    return Err("英靈戰令已完成任务的日期、等级或目标未确认".into());
                }
                Ok(TaskTarget {
                    period: self.base.period,
                    id: row.id,
                })
            })
            .collect()
    }
    fn levels_ready(&self, now: i64) -> Result<Vec<LevelTarget>, String> {
        if !self.active(now) {
            return Ok(vec![]);
        }
        let group = self.period()?;
        let tiers = group.tiers(self.base.period_lev)?;
        let advanced = self
            .cards
            .list
            .iter()
            .any(|row| row.id == group.card_id && row.status == 1);
        Ok(self
            .rewards
            .reward_list
            .iter()
            .filter(|row| u32::from(row.id) <= self.base.lev)
            .filter_map(|row| {
                let rule = tiers[&row.id];
                let tracks = u8::from(row.status == 0 && !rule.reward.is_empty())
                    | (u8::from(advanced && row.rmb_status == 0 && !rule.rmb_reward.is_empty())
                        << 1);
                (tracks > 0).then_some(LevelTarget {
                    period: self.base.period,
                    id: row.id,
                    tracks,
                })
            })
            .collect())
    }
    fn expected_task(&self, target: &TaskTarget, now: i64) -> Result<Self, String> {
        if !self.tasks_ready(now)?.contains(target) {
            return Err("英靈戰令选定任务已过期、未达标或已经提交".into());
        }
        let group = self.period()?;
        let tiers = group.tiers(self.base.period_lev)?;
        let level_at = |exp: u32| {
            tiers
                .values()
                .filter(|row| row.exp <= exp)
                .map(|row| u32::from(row.lev))
                .max()
                .ok_or("英靈戰令功勋没有对应等级")
        };
        if level_at(self.base.exp)? != self.base.lev {
            return Err("英靈戰令当前等级与累计功勋不一致".into());
        }
        let exp = self
            .base
            .exp
            .checked_add(group.tasks[&target.id].award[0].1)
            .ok_or("英靈戰令累计功勋超出协议范围")?;
        let level = level_at(exp)?;
        let mut next = self.clone();
        next.base.exp = exp;
        next.base.lev = level;
        next.rewards.lev = level;
        next.base
            .list
            .iter_mut()
            .find(|row| row.id == target.id)
            .unwrap()
            .finish = 2;
        Ok(next)
    }
    fn expected_level(&self, target: &LevelTarget, now: i64) -> Result<Self, String> {
        if !self.levels_ready(now)?.contains(target) {
            return Err("英靈戰令选定档位或可领取轨道已变化".into());
        }
        let mut next = self.clone();
        let row = next
            .rewards
            .reward_list
            .iter_mut()
            .find(|row| row.id == target.id)
            .unwrap();
        if target.tracks & 1 != 0 {
            row.status = 1;
        }
        if target.tracks & 2 != 0 {
            row.rmb_status = 1;
        }
        Ok(next)
    }
    fn cycle(&self) -> String {
        format!(
            "period-{}-day-{}-ends-{}-levels-{}-{}-{}",
            self.base.period,
            self.base.cur_day,
            self.base.end_time,
            self.base.period_lev,
            self.base.day_lev,
            self.base.week_lev,
        )
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Icons {
    act_list: Vec<Icon>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Icon {
    id: u16,
    status: u8,
    int_args: Vec<IntArg>,
    ext_args: Vec<ExtArg>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IntArg {
    val: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtArg {
    #[serde(rename = "type")]
    kind: u8,
    val: u32,
    str: String,
}
fn advertised(value: Value) -> Result<bool, String> {
    let icons: Icons = serde_json::from_value(value).map_err(|_| "英靈戰令入口列表不完整")?;
    let mut seen = BTreeSet::new();
    let mut enabled = false;
    for icon in icons.act_list {
        if !seen.insert(icon.id) {
            return Err("英靈戰令入口列表身份重复".into());
        }
        if icon.id == rules()?.icon_id {
            enabled = icon.status != 0;
        }
        for arg in icon.int_args {
            let _ = arg.val;
        }
        for arg in icon.ext_args {
            let _ = (arg.kind, arg.val, arg.str);
        }
    }
    Ok(enabled)
}
fn ack(value: Value, level: bool) -> Result<(u8, String), String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct TaskAck {
        code: u8,
        msg: String,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LevelAck {
        flag: u8,
        msg: String,
    }
    let (code, message) = if level {
        let ack: LevelAck =
            serde_json::from_value(value).map_err(|_| "英靈戰令等级应答结构未确认")?;
        (ack.flag, ack.msg)
    } else {
        let ack: TaskAck =
            serde_json::from_value(value).map_err(|_| "英靈戰令任务应答结构未确认")?;
        (ack.code, ack.msg)
    };
    if code > 1 {
        return Err("英靈戰令应答结果未知，未重发或继续".into());
    }
    Ok((code, message))
}
fn fields_valid(fields: &[Field], value: &Value, depth: usize) -> Result<(), String> {
    let object = value.as_object().ok_or("英靈戰令当前角色资料缺失")?;
    if depth > 32
        || object.len() != fields.len()
        || fields.iter().any(|field| !object.contains_key(&field.name))
    {
        return Err("英靈戰令最新角色字段缺失或包含未知字段".into());
    }
    for field in fields {
        let value = &object[&field.name];
        let valid = match field.kind.as_str() {
            "uint8" => value.as_u64().is_some_and(|n| u8::try_from(n).is_ok()),
            "uint16" => value.as_u64().is_some_and(|n| u16::try_from(n).is_ok()),
            "uint32" => value.as_u64().is_some_and(|n| u32::try_from(n).is_ok()),
            "string" => value.as_str().is_some_and(|text| text.len() <= 65535),
            "array" => {
                let rows = value.as_array().ok_or("英靈戰令当前角色列表无效")?;
                if rows.len() > 65535 {
                    return Err("英靈戰令当前角色列表超出协议范围".into());
                }
                for row in rows {
                    fields_valid(&field.fields, row, depth + 1)?;
                }
                true
            }
            _ => false,
        };
        if !valid {
            return Err("英靈戰令当前角色字段类型或范围无效".into());
        }
    }
    Ok(())
}
struct Scope {
    started: i64,
    nonce: SessionNonce,
    epoch: u64,
    role_sequence: u64,
    require_open: bool,
}
impl Engine<'_> {
    async fn new_order_scope(&self, scope: &mut Scope, role: &Role) -> Result<i64, String> {
        self.check()?;
        let now = self.same_day(scope.started).await?;
        if self.session.activity_epoch() != scope.epoch {
            return Err("英靈戰令活动目录已经热更新".into());
        }
        let current = self
            .session
            .wallet_snapshot()
            .await
            .ok_or("英靈戰令当前连接已断开")?;
        if current.session_nonce() != scope.nonce {
            return Err("英靈戰令连接身份已变化".into());
        }
        let packet = self
            .session
            .latest_role()
            .await
            .ok_or("英靈戰令当前角色资料缺失")?;
        if !packet.tail.is_empty() || packet.sequence < scope.role_sequence {
            return Err("英靈戰令最新角色结构或序号无效".into());
        }
        let data = packet.data.ok_or("英靈戰令最新角色资料无效")?;
        fields_valid(&self.codec.schema.recv["10301"], &data, 0)?;
        if data["rid"].as_u64() != Some(u64::from(role.rid))
            || data["srv_id"].as_str() != Some(role.server_id.as_str())
            || data["name"].as_str() != Some(role.name.as_str())
        {
            return Err("英靈戰令角色、区服或名字已变化".into());
        }
        scope.role_sequence = packet.sequence;
        let assets = self
            .session
            .latest_assets()
            .await
            .and_then(|snapshot| snapshot.data)
            .filter(crate::login::gateway::valid_assets)
            .ok_or("英靈戰令当前角色等级资料缺失")?;
        let level = assets["lev"]
            .as_u64()
            .filter(|level| *level > 0)
            .ok_or("英靈戰令当前角色等级无效")?;
        if scope.require_open && level < u64::from(rules()?.open_level) {
            return Err("英靈戰令当前角色开放等级已变化".into());
        }
        self.check()?;
        Ok(now)
    }
    async fn new_order_read(
        &self,
        scope: &mut Scope,
        role: &Role,
        command: u16,
    ) -> Result<Value, String> {
        self.new_order_scope(scope, role).await?;
        let value = self.read(command).await?;
        self.new_order_scope(scope, role).await?;
        Ok(value)
    }
    async fn new_order_snapshot(&self, scope: &mut Scope, role: &Role) -> Result<State, String> {
        let base = self.new_order_read(scope, role, 28700).await?;
        let rewards = self.new_order_read(scope, role, 28703).await?;
        let cards = self.new_order_read(scope, role, 28706).await?;
        State::parse(base, rewards, cards)
    }
    pub async fn new_order(&self, options: Options, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("orderact");
        result.evidence.push(json!({
            "kind":"new-order-rewards","confirmedClaims":0,"submittedTasks":0,"levelClaims":0,
            "remaining":0,"remainingKnown":false,"remainingTasks":0,"remainingLevels":0,
            "maxClaim":options.maximum,"submitTasks":options.submit_tasks,
            "preview":options.preview(),"rewardDeliveryVerified":false,
        }));
        let work = async {
            if role.rid == 0
                || role.name.is_empty()
                || !crate::login::directory::valid_server_id(&role.server_id)
            {
                return Err("英靈戰令选定角色身份不完整".into());
            }
            let rules = rules()?;
            if !options.preview() {
                self.receipt_journal().ensure_clear_with_approval(self.identity, "orderact", self.full_approval)?;
            }
            let started = self.clock().await?;
            let wire_scope = self.mutation_scope(role, started)?;
            let nonce = self
                .session
                .wallet_snapshot()
                .await
                .ok_or("英靈戰令当前连接不可用")?
                .session_nonce();
            let mut scope = Scope {
                started,
                nonce,
                epoch: self.session.activity_epoch(),
                role_sequence: 0,
                require_open: false,
            };
            self.new_order_scope(&mut scope, role).await?;
            let level = self
                .session
                .latest_assets()
                .await
                .and_then(|packet| packet.data)
                .filter(crate::login::gateway::valid_assets)
                .and_then(|value| value["lev"].as_u64())
                .ok_or("英靈戰令当前等级资料缺失")?;
            if level < u64::from(rules.open_level) {
                result.kind = Kind::Ready;
                result.detail =
                    format!("英靈戰令在 {} 级开放，当前 {} 级", rules.open_level, level);
                return Ok::<(), String>(());
            }
            scope.require_open = true;
            let icons = self.new_order_read(&mut scope, role, 10924).await?;
            let open = advertised(icons.clone())?;
            result.evidence[0]["icons"] = icons;
            if !open {
                result.kind = Kind::Ready;
                result.detail = "英靈戰令当前没有开放入口".into();
                return Ok(());
            }
            let mut before = self.new_order_snapshot(&mut scope, role).await?;
            let mut now = self.new_order_scope(&mut scope, role).await?;
            let mut tasks = if options.submit_tasks {
                before.tasks_ready(now)?
            } else {
                vec![]
            };
            let mut levels = before.levels_ready(now)?;
            self.daily_remaining("orderact",tasks.len() + levels.len())?;
            result.remaining_rewards = tasks.len() + levels.len();
            result.evidence[0]["remainingKnown"] = json!(true);
            result.evidence[0]["remaining"] = json!(result.remaining_rewards);
            result.evidence[0]["remainingTasks"] = json!(tasks.len());
            result.evidence[0]["remainingLevels"] = json!(levels.len());
            result.evidence[0]["lastState"] = json!(before);
            result.observations.push(Observation {
                label: "英靈戰令".into(),
                state: if result.remaining_rewards > 0 {
                    ObservationState::Ready
                } else {
                    ObservationState::Info
                },
                detail: format!(
                    "周期 {}，第 {} 天；可交任务 {} 项，可领奖励 {} 档",
                    before.base.period,
                    before.base.cur_day,
                    tasks.len(),
                    levels.len()
                ),
            });
            if options.preview() {
                result.kind = Kind::Skipped;
                result.detail = format!(
                    "英靈戰令可交任务 {} 项，可领奖励 {} 档；仅查看",
                    tasks.len(),
                    levels.len()
                );
                return Ok(());
            }
            let mut submitted = 0usize;
            let mut level_claims = 0usize;
            let mut closed = BTreeSet::new();
            while result.done < usize::from(options.maximum)
                && (!tasks.is_empty() || !levels.is_empty())
            {
                now = self.new_order_scope(&mut scope, role).await?;
                let (action, expected, selected_deadline) = if let Some(target) = tasks.first() {
                    let deadline = before
                        .base
                        .list
                        .iter()
                        .find(|row| row.id == target.id)
                        .unwrap()
                        .end_time;
                    (
                        FreeAction::NewOrderTask(target.clone()),
                        before.expected_task(target, now)?,
                        Some(deadline),
                    )
                } else {
                    let target = &levels[0];
                    (
                        FreeAction::NewOrderLevel(target.clone()),
                        before.expected_level(target, now)?,
                        None,
                    )
                };
                let action_identity =
                    serde_json::to_string(&action).map_err(|_| "英靈戰令动作身份无效")?;
                if closed.contains(&action_identity) {
                    return Err("英靈戰令已确认任务或奖励再次出现，未重发".into());
                }
                let command = action.command();
                let cycle = before.cycle();
                let prior = json!({
                    "state":before,"selected":action,"selectedTaskDeadline":selected_deadline,
                    "role":{"rid":role.rid,"srv_id":role.server_id,"name":role.name},
                    "roleSequence":scope.role_sequence,"sessionPinned":true,"serverTime":now,
                    "expected":expected,"closed":closed,
                });
                let mut constraints = crate::run_scope::Constraints::role_day();
                constraints.pin_catalog(scope.epoch)?;
                constraints.bound_absolute_expiry(before.base.end_time)?;
                if let Some(deadline) = selected_deadline {
                    constraints.bound_absolute_expiry(deadline)?;
                }
                self.new_order_scope(&mut scope, role).await?;
                #[cfg(test)]
                tests::reservation_boundary();
                let mut permit =
                    self.receipt_journal()
                        .reserve(self.identity, action, &cycle, now, &prior)?;
                #[cfg(test)]
                tests::attempt_boundary();
                permit.prepare_send(now)?;
                let preflight = async {
                    self.new_order_scope(&mut scope, role).await?;
                    let fresh = self.new_order_snapshot(&mut scope, role).await?;
                    let current_time = self.new_order_scope(&mut scope, role).await?;
                    if fresh != before
                        || !fresh.active(current_time)
                        || selected_deadline
                            .is_some_and(|deadline| i64::from(deadline) <= current_time)
                    {
                        return Err(
                            "英靈戰令保留期间任务、奖励、周期、进阶卡或有效期已变化，未发送".into(),
                        );
                    }
                    self.mutation_guard(&wire_scope, &constraints).await
                }
                .await;
                let guard = match preflight {
                    Ok(guard) => guard,
                    Err(cause) => {
                        permit.cancel_prepared_unsent()?;
                        result.evidence.push(json!({
                            "command":command,"selected":prior["selected"],"cycle":cycle,
                            "attempted":false,"notSent":true,"reason":cause,
                        }));
                        return Err(cause);
                    }
                };
                let index = result.evidence.len();
                result.evidence.push(json!({
                    "command":command,"selected":prior["selected"],"cycle":cycle,
                    "attempted":true,"confirmed":false,"wireScope":guard.evidence(),
                }));
                let packet = match permit
                    .send_prepared_guarded(self.session, &guard, self.cancel)
                    .await
                {
                    Ok(packet) => packet,
                    Err(cause) => {
                        if cause.not_sent {
                            result.evidence[index]["notSent"] = json!(true);
                        }
                        return Err(cause.detail);
                    }
                };
                let raw_ack = Self::ack(packet)?;
                result.evidence[index]["ack"] = raw_ack.clone();
                let (code, message) = ack(raw_ack.clone(), command == 28704)?;
                self.new_order_scope(&mut scope, role).await?;
                let after = self.new_order_snapshot(&mut scope, role).await?;
                now = self.new_order_scope(&mut scope, role).await?;
                result.evidence[index]["after"] = json!(after);
                if !before.same_window(&after)
                    || !after.active(now)
                    || selected_deadline.is_some_and(|deadline| i64::from(deadline) <= now)
                {
                    return Err("英靈戰令周期、任务窗口、进阶卡或有效期变化，结果保留待核实".into());
                }
                if code == 0 {
                    if after != before {
                        return Err("英靈戰令拒绝应答与完整原状态不一致，结果保留待核实".into());
                    }
                    permit.reject(&json!({"before":prior,"ack":raw_ack,"after":after,
                        "rejection":"explicit-refusal-current-role-day-window-card"}))?;
                    result.evidence[index]["rejected"] = json!(true);
                    return Err(format!("英靈戰令被明确拒绝，未重试或继续：{message}"));
                }
                if after != expected {
                    return Err("英靈戰令完整新状态没有精确匹配目标变更，未重发或继续".into());
                }
                now = self.new_order_scope(&mut scope, role).await?;
                if !after.active(now)
                    || selected_deadline.is_some_and(|deadline| i64::from(deadline) <= now)
                {
                    return Err("英靈戰令证明完成前已过期，结果保留待核实".into());
                }
                permit.confirm(&json!({"before":prior,"ack":raw_ack,"after":after,
                    "exactFullStateMatched":true,"rewardDeliveryVerified":false}))?;
                result.evidence[index]["confirmed"] = json!(true);
                closed.insert(action_identity);
                result.done += 1;
                submitted += usize::from(command == 28702);
                level_claims += usize::from(command == 28704);
                before = after;
                tasks = if options.submit_tasks {
                    before.tasks_ready(now)?
                } else {
                    vec![]
                };
                levels = before.levels_ready(now)?;
                self.daily_remaining("orderact",tasks.len() + levels.len())?;
            result.remaining_rewards = tasks.len() + levels.len();
                result.evidence[0]["confirmedClaims"] = json!(result.done);
                result.evidence[0]["submittedTasks"] = json!(submitted);
                result.evidence[0]["levelClaims"] = json!(level_claims);
                result.evidence[0]["remaining"] = json!(result.remaining_rewards);
                result.evidence[0]["remainingTasks"] = json!(tasks.len());
                result.evidence[0]["remainingLevels"] = json!(levels.len());
                result.evidence[0]["lastState"] = json!(before);
            }
            self.new_order_scope(&mut scope, role).await?;
            result.kind = if result.remaining_rewards > 0 {
                Kind::Pending
            } else if result.done > 0 {
                Kind::Completed
            } else {
                Kind::Ready
            };
            result.detail = format!(
                "英靈戰令已确认提交 {} 项任务、领取 {} 档等级奖励；剩余 {} 项",
                submitted, level_claims, result.remaining_rewards
            );
            result.observations[0].detail = result.detail.clone();
            result.observations[0].state = if result.remaining_rewards > 0 {
                ObservationState::Ready
            } else {
                ObservationState::Info
            };
            Ok(())
        }
        .await;
        self.daily_end("orderact",work.is_ok());
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        codec::{self, Codec},
        receipts::Journal,
        transport::Session,
    };
    use std::sync::Arc;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;

    const NOW: u32 = 1793621877;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum WaitPoint {
        #[default]
        Reservation,
        Attempt,
    }
    struct WaitBoundary {
        point: WaitPoint,
        begin: std::sync::mpsc::Sender<()>,
        held: std::sync::mpsc::Receiver<()>,
        signal: tokio::sync::oneshot::Sender<()>,
    }
    std::thread_local! {
        static RESERVATION_BOUNDARY: std::cell::RefCell<Option<WaitBoundary>> =
            const { std::cell::RefCell::new(None) };
    }
    fn boundary(point: WaitPoint) {
        RESERVATION_BOUNDARY.with(|slot| {
            if slot
                .borrow()
                .as_ref()
                .is_some_and(|boundary| boundary.point == point)
            {
                let boundary = slot.borrow_mut().take().unwrap();
                boundary.begin.send(()).unwrap();
                boundary.held.recv().unwrap();
                boundary.signal.send(()).unwrap();
            }
        });
    }
    pub(super) fn reservation_boundary() {
        boundary(WaitPoint::Reservation);
    }
    pub(super) fn attempt_boundary() {
        boundary(WaitPoint::Attempt);
    }
    fn contract() -> &'static Value {
        static CONTRACT: OnceLock<Value> = OnceLock::new();
        CONTRACT.get_or_init(|| {
            serde_json::from_str(include_str!("../../../../data/new-order-contract.json")).unwrap()
        })
    }
    fn case(name: &str) -> Value {
        contract()["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap()
            .clone()
    }
    fn parse(value: &Value) -> Result<State, String> {
        State::parse(
            value["base"].clone(),
            value["rewards"].clone(),
            value["cards"].clone(),
        )
    }
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        }
    }
    fn zero_fields(fields: &[Field]) -> Value {
        fields
            .iter()
            .map(|field| {
                let value = match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                };
                (field.name.clone(), value)
            })
            .collect()
    }
    fn role_data(codec: &Codec) -> Value {
        let mut data = zero_fields(&codec.schema.recv["10301"]);
        data["rid"] = json!(7);
        data["srv_id"] = json!("ns_300");
        data["name"] = json!("Fixture");
        data["lev"] = json!(180);
        data
    }
    fn assets(codec: &Codec, level: u16) -> Value {
        let mut data = zero_fields(&codec.schema.recv["10302"]);
        data["lev"] = json!(level);
        data["coin"] = json!(100);
        data["gold"] = json!(500);
        data
    }
    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        let body =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap();
        codec::frame(command, &body).unwrap()
    }
    fn invalid_role(codec: &Codec, tail: bool) -> Vec<u8> {
        let mut body = if tail {
            codec::encode_fields(&codec.schema.recv["10301"], &role_data(codec), 0).unwrap()
        } else {
            vec![]
        };
        body.push(99);
        let mut result = codec::frame(10301, &body).unwrap();
        for _ in 0..140 {
            result.extend(codec::frame(12741, &[]).unwrap());
        }
        result.extend(frame(codec, 10302, &assets(codec, 10)));
        result
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum Fault {
        #[default]
        None,
        MissingRole,
        BadRoleInitial,
        RoleTailInitial,
        WrongRoleInitial,
        BadAssetsInitial,
        BadIcons,
        TailIcons,
        TailBase,
        TailRewards,
        TailCards,
        LevelMismatch,
        CardMismatch,
        PeriodAfter,
        NativeDayAfter,
        EndAfter,
        PeriodLevelAfter,
        DayLevelAfter,
        WeekLevelAfter,
        TaskDeadlineAfter,
        WrongRoleAfter,
        WrongServerAfter,
        WrongNameAfter,
        BadRoleAfter,
        RoleTailAfter,
        LowLevelAfter,
        NewDay,
        ClockBack,
        Epoch,
        Reject,
        RejectRole,
        RejectDay,
        RejectEpoch,
        RejectWindow,
        Eof,
        SecondEof,
        Cancel,
        CancelBefore,
        TruncatedAck,
        TailAck,
        TailAfterBase,
        StaleRejection,
        StaleAcceptanceEof,
        WaitRole,
        WaitDay,
        WaitEpoch,
        WaitActivityDeadline,
        WaitTaskDeadline,
        WaitCard,
        WaitWindow,
        WaitStable,
        SlowClock,
        FrozenClock,
    }
    #[derive(Clone)]
    struct Scenario {
        source: Value,
        level: u16,
        icons: Value,
        fault: Fault,
        wait_at: WaitPoint,
    }
    impl Scenario {
        fn named(name: &str) -> Self {
            Self {
                source: case(name),
                level: 10,
                icons: json!({"act_list":[{"id":617,"status":1,"int_args":[],"ext_args":[]}]}),
                fault: Fault::None,
                wait_at: WaitPoint::Reservation,
            }
        }
        fn fault(name: &str, fault: Fault) -> Self {
            Self {
                fault,
                ..Self::named(name)
            }
        }
    }
    struct Run {
        result: ResultSummary,
        commands: Vec<u16>,
        writes: Vec<(u16, u32)>,
        journal: Journal,
        folder: tempfile::TempDir,
    }
    async fn run(scenario: Scenario, journal: Option<Journal>) -> Run {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let options = Options::from_saved(&scenario.source["options"]).unwrap();
        let fault = scenario.fault;
        let folder = tempfile::tempdir().unwrap();
        let journal_path = folder.path().join("receipts.sqlite3");
        let journal = journal.unwrap_or_else(|| Journal::new(&journal_path));
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let waits_for_reservation = matches!(
            fault,
            Fault::WaitRole
                | Fault::WaitDay
                | Fault::WaitEpoch
                | Fault::WaitActivityDeadline
                | Fault::WaitTaskDeadline
                | Fault::WaitCard
                | Fault::WaitWindow
                | Fault::WaitStable
                | Fault::SlowClock
                | Fault::FrozenClock
        );
        if waits_for_reservation {
            let mut seed = journal
                .reserve(
                    &identity,
                    FreeAction::Sign,
                    "schema-only",
                    i64::from(NOW),
                    &json!({"synthetic":true}),
                )
                .unwrap();
            seed.cancel_unsent().unwrap();
        }
        let (begin_tx, begin_rx) = std::sync::mpsc::channel();
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let waiting_writer = waits_for_reservation.then(|| {
            let path = journal_path.clone();
            let thread = std::thread::spawn(move || {
                begin_rx.recv().unwrap();
                let connection = rusqlite::Connection::open(path).unwrap();
                connection.execute_batch("BEGIN IMMEDIATE").unwrap();
                held_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                connection.execute_batch("COMMIT").unwrap();
            });
            (release_tx, thread)
        });
        let wait_at = scenario.wait_at;
        let (reservation_signal, mut reservation_started) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let transcript = scenario.source["transcript"].as_array().unwrap();
            let write_rows: Vec<_> = transcript
                .iter()
                .filter(|row| row["command"] == 28702 || row["command"] == 28704)
                .collect();
            let mut commands = vec![];
            let mut writes = vec![];
            let mut signature = None;
            let mut last_signature = 0;
            let mut clock_reads = 0usize;
            let mut server_time = NOW;
            let clock_started = tokio::time::Instant::now();
            let mut reservation_lock = waiting_writer;
            let mut reservation_wait_injected = false;
            let mut change_after_wait = false;
            loop {
                let size = tokio::select! {
                    changed = &mut reservation_started,
                    if waits_for_reservation && !reservation_wait_injected => {
                        changed.unwrap();
                        reservation_wait_injected = true;
                        tokio::time::sleep(std::time::Duration::from_millis(
                            if matches!(fault, Fault::SlowClock | Fault::FrozenClock) {
                                1100
                            } else {
                                200
                            },
                        )).await;
                        change_after_wait = true;
                        let mut changed = match fault {
                            Fault::WaitRole => {
                                let mut data = role_data(&codec);
                                data["rid"] = json!(8);
                                frame(&codec, 10301, &data)
                            }
                            Fault::WaitEpoch => frame(&codec, 16607, &json!({"type":0})),
                            Fault::WaitDay => {
                                server_time = NOW + 86400;
                                frame(&codec, 1199, &json!({"time":server_time}))
                            }
                            Fault::WaitActivityDeadline => {
                                server_time = scenario.source["initial"]["base"]["end_time"]
                                    .as_u64().unwrap() as u32;
                                frame(&codec, 1199, &json!({"time":server_time}))
                            }
                            Fault::WaitTaskDeadline => {
                                server_time = scenario.source["initial"]["base"]["list"][0]["end_time"]
                                    .as_u64().unwrap() as u32;
                                frame(&codec, 1199, &json!({"time":server_time}))
                            }
                            Fault::SlowClock | Fault::FrozenClock => {
                                let elapsed = if fault == Fault::FrozenClock {
                                    0
                                } else {
                                    u32::try_from(clock_started.elapsed().as_secs()).unwrap()
                                };
                                frame(&codec,1199,&json!({"time":server_time+elapsed}))
                            }
                            _ => vec![],
                        };
                        if !changed.is_empty() {
                            changed.extend(frame(&codec, 12741, &json!({"msg":"wait-state-changed"})));
                            let _ = stream.write_all(&changed).await;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                        if let Some((release, thread)) = reservation_lock.take() {
                            release.send(()).unwrap();
                            thread.join().unwrap();
                        }
                        continue;
                    }
                    size = stream.read_u32() => match size {
                        Ok(size) => size,
                        Err(_) => break,
                    },
                };
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut position = 0;
                let values = codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut position,
                    0,
                )
                .unwrap();
                assert_eq!(position, bytes.len() - 2, "no request tail");
                if command == 1197 {
                    let index = values["idx"].as_u64().unwrap() as u32;
                    assert_eq!(index, last_signature + 1);
                    last_signature = index;
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signed = signature
                    .take()
                    .expect("every new-order request must be signed");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        signed["idx"].as_u64().unwrap() as u32,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                commands.push(command);
                assert!([1199,10924,28700,28703,28706,28702,28704].contains(&command),
                    "no activation, charge, purchase, red-point reset or generic mutation:{command}");
                let is_write = [28702, 28704].contains(&command);
                if !is_write {
                    assert_eq!(values, json!({}));
                }
                let mut pushes = vec![];
                let mut reply = match command {
                    1199 => {
                        clock_reads += 1;
                        if clock_reads == 1 {
                            if [Fault::StaleRejection, Fault::StaleAcceptanceEof].contains(&fault) {
                                pushes.extend(frame(
                                    &codec,
                                    28702,
                                    &json!({
                                "code":u8::from(fault==Fault::StaleAcceptanceEof),"msg":"stale"}),
                                ));
                                pushes.extend(frame(
                                    &codec,
                                    28704,
                                    &json!({
                                "flag":u8::from(fault==Fault::StaleAcceptanceEof),"msg":"stale"}),
                                ));
                            }
                            if fault != Fault::MissingRole {
                                let mut data = role_data(&codec);
                                if fault == Fault::WrongRoleInitial {
                                    data["rid"] = json!(8);
                                }
                                pushes.extend(frame(&codec, 10301, &data));
                            }
                            pushes.extend(frame(&codec, 10302, &assets(&codec, scenario.level)));
                            if [Fault::BadRoleInitial, Fault::RoleTailInitial].contains(&fault) {
                                pushes
                                    .extend(invalid_role(&codec, fault == Fault::RoleTailInitial));
                            }
                            if fault == Fault::BadAssetsInitial {
                                pushes.extend(codec::frame(10302, &[0]).unwrap());
                                for _ in 0..140 {
                                    pushes.extend(codec::frame(12741, &[]).unwrap());
                                }
                                pushes.extend(frame(
                                    &codec,
                                    10305,
                                    &json!({"assets":[{"label":1,"val":500}]}),
                                ));
                            }
                        }
                        // A normal native clock advances even during slow fragmented reads.
                        let elapsed = if fault == Fault::FrozenClock {
                            0
                        } else {
                            u32::try_from(clock_started.elapsed().as_secs()).unwrap()
                        };
                        json!({"time":server_time.checked_add(elapsed).unwrap()})
                    }
                    10924 => {
                        if fault == Fault::BadIcons {
                            json!({"act_list":[{"id":617,"status":1,
                            "int_args":[],"ext_args":[]},{"id":617,"status":1,
                            "int_args":[],"ext_args":[]}]})
                        } else {
                            scenario.icons.clone()
                        }
                    }
                    28700 | 28703 | 28706 => {
                        let key = match command {
                            28700 => "base",
                            28703 => "rewards",
                            _ => "cards",
                        };
                        if matches!(
                            fault,
                            Fault::Reject
                                | Fault::RejectRole
                                | Fault::RejectDay
                                | Fault::RejectEpoch
                                | Fault::RejectWindow
                        ) {
                            let mut data = scenario.source["initial"][key].clone();
                            if fault == Fault::RejectWindow
                                && !writes.is_empty()
                                && command == 28700
                            {
                                data["cur_day"] = json!(data["cur_day"].as_u64().unwrap() + 1);
                            }
                            data
                        } else {
                            let data = transcript
                                .iter()
                                .filter(|row| row["command"] == command)
                                .nth(writes.len())
                                .map(|row| row["reply"].clone())
                                .unwrap_or_else(|| scenario.source["final"][key].clone());
                            data
                        }
                    }
                    28702 | 28704 => {
                        let id = values["id"].as_u64().unwrap() as u32;
                        assert_eq!(values, json!({"id":id}));
                        let source = write_rows.get(writes.len()).unwrap_or_else(|| {
                            panic!(
                                "unexpected write in {}:{command}/{id}",
                                scenario.source["name"]
                            )
                        });
                        assert_eq!(source["command"], command);
                        assert_eq!(source["values"], values);
                        writes.push((command, id));
                        if [Fault::Eof, Fault::StaleAcceptanceEof].contains(&fault)
                            || fault == Fault::SecondEof && writes.len() == 2
                        {
                            break;
                        }
                        if fault == Fault::Cancel {
                            remote_cancel.cancel();
                            break;
                        }
                        if matches!(
                            fault,
                            Fault::WrongRoleAfter
                                | Fault::WrongServerAfter
                                | Fault::WrongNameAfter
                                | Fault::RejectRole
                        ) {
                            let mut data = role_data(&codec);
                            match fault {
                                Fault::WrongServerAfter => data["srv_id"] = json!("ns_301"),
                                Fault::WrongNameAfter => data["name"] = json!("OtherFixture"),
                                _ => data["rid"] = json!(8),
                            }
                            pushes.extend(frame(&codec, 10301, &data));
                        }
                        if matches!(fault, Fault::BadRoleAfter | Fault::RoleTailAfter) {
                            pushes.extend(invalid_role(&codec, fault == Fault::RoleTailAfter));
                        }
                        if fault == Fault::LowLevelAfter {
                            pushes.extend(frame(&codec, 10302, &assets(&codec, 9)));
                        }
                        if matches!(fault, Fault::NewDay | Fault::ClockBack | Fault::RejectDay) {
                            pushes.extend(frame(
                                &codec,
                                1199,
                                &json!({"time":
                                if fault==Fault::ClockBack {NOW-10}else{NOW+86400}}),
                            ));
                        }
                        if matches!(fault, Fault::Epoch | Fault::RejectEpoch) {
                            pushes.extend(frame(&codec, 16607, &json!({"type":0})));
                        }
                        if matches!(
                            fault,
                            Fault::Reject
                                | Fault::RejectRole
                                | Fault::RejectDay
                                | Fault::RejectEpoch
                                | Fault::RejectWindow
                        ) {
                            if command == 28702 {
                                json!({"code":0,"msg":"native refused"})
                            } else {
                                json!({"flag":0,"msg":"native refused"})
                            }
                        } else {
                            source["reply"].clone()
                        }
                    }
                    _ => unreachable!(),
                };
                if command == 28703 && fault == Fault::LevelMismatch {
                    reply["lev"] = json!(reply["lev"].as_u64().unwrap() + 1);
                }
                if command == 28706 && fault == Fault::CardMismatch {
                    reply["rmb_status"] = json!(1);
                }
                if change_after_wait {
                    if fault == Fault::WaitCard && command == 28706 {
                        reply["list"] = json!([{"id":503,"status":1}]);
                    }
                    if fault == Fault::WaitWindow && command == 28700 {
                        reply["cur_day"] = json!(reply["cur_day"].as_u64().unwrap() + 1);
                    }
                }
                if command == 28700 && !writes.is_empty() {
                    let field = match fault {
                        Fault::PeriodAfter => Some("period"),
                        Fault::NativeDayAfter => Some("cur_day"),
                        Fault::EndAfter => Some("end_time"),
                        Fault::PeriodLevelAfter => Some("period_lev"),
                        Fault::DayLevelAfter => Some("day_lev"),
                        Fault::WeekLevelAfter => Some("week_lev"),
                        _ => None,
                    };
                    if let Some(field) = field {
                        reply[field] = json!(if field == "period" {
                            2
                        } else {
                            reply[field].as_u64().unwrap() + 1
                        });
                    }
                    if fault == Fault::TaskDeadlineAfter {
                        reply["list"][0]["end_time"] = json!(NOW);
                    }
                }
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &reply, 0)
                        .unwrap();
                if command == 10924 && fault == Fault::TailIcons
                    || command == 28700 && fault == Fault::TailBase
                    || command == 28703 && fault == Fault::TailRewards
                    || command == 28706 && fault == Fault::TailCards
                    || command == 28700 && !writes.is_empty() && fault == Fault::TailAfterBase
                    || is_write && fault == Fault::TailAck
                {
                    body.push(99);
                }
                if is_write && fault == Fault::TruncatedAck {
                    body.truncate(1);
                }
                pushes.extend(codec::frame(command, &body).unwrap());
                for chunk in pushes.chunks(17) {
                    if stream.write_all(chunk).await.is_err() {
                        return (commands, writes);
                    }
                    tokio::task::yield_now().await;
                }
            }
            if let Some((release, thread)) = reservation_lock {
                let _ = release.send(());
                thread.join().unwrap();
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
        if fault == Fault::CancelBefore {
            cancel.cancel();
        }
        let started = std::time::Instant::now();
        let result = if waits_for_reservation {
            let current_session = Arc::clone(&session);
            let current_journal = journal.clone();
            let current_identity = identity.clone();
            let current_cancel = cancel.clone();
            tokio::task::spawn_blocking(move || {
                RESERVATION_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some(WaitBoundary {
                        point: wait_at,
                        begin: begin_tx,
                        held: held_rx,
                        signal: reservation_signal,
                    });
                });
                tokio::runtime::Handle::current().block_on(async {
                    Engine::new(
                        &current_session,
                        &current_journal,
                        &current_identity,
                        &current_cancel,
                    )
                    .unwrap()
                    .new_order(options, &role())
                    .await
                })
            })
            .await
            .unwrap()
        } else {
            Engine::new(&session, &journal, &identity, &cancel)
                .unwrap()
                .new_order(options, &role())
                .await
        };
        if waits_for_reservation {
            assert!(started.elapsed() >= std::time::Duration::from_millis(300));
        }
        if journal.ensure_clear(&identity, "orderact").is_err() {
            let reopened = journal.clone();
            let restart = Engine::new(&session, &reopened, &identity, &CancellationToken::new())
                .unwrap()
                .new_order(
                    Options::from_saved(&case("normal")["options"]).unwrap(),
                    &role(),
                )
                .await;
            assert_eq!(restart.kind, Kind::Failed);
            assert_eq!(restart.done, 0);
            for action in [
                FreeAction::NewOrderTask(TaskTarget {
                    period: 3,
                    id: 50533,
                }),
                FreeAction::NewOrderLevel(LevelTarget {
                    period: 3,
                    id: 3,
                    tracks: 3,
                }),
            ] {
                assert!(reopened
                    .reserve(
                        &identity,
                        action,
                        "later-card-next-day",
                        i64::from(NOW) + 86400,
                        &json!({"synthetic":true})
                    )
                    .is_err());
            }
        }
        session.close().await;
        let (commands, writes) = server.await.unwrap();
        Run {
            result,
            commands,
            writes,
            journal,
            folder,
        }
    }

    #[tokio::test]
    async fn advancing_native_clock_allows_slow_preflight_but_frozen_clock_is_not_sent() {
        let moving = run(Scenario::fault("normal", Fault::SlowClock), None).await;
        assert_eq!(
            moving.result.kind,
            Kind::Completed,
            "{}",
            moving.result.detail
        );
        assert_eq!(moving.result.done, 3);
        assert_eq!(moving.writes.len(), 3);

        let frozen = run(Scenario::fault("normal", Fault::FrozenClock), None).await;
        assert_eq!(frozen.result.kind, Kind::Failed, "{}", frozen.result.detail);
        assert_eq!(frozen.result.done, 0);
        assert!(frozen.writes.is_empty());
        assert!(frozen
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true));
        let database =
            rusqlite::Connection::open(frozen.folder.path().join("receipts.sqlite3")).unwrap();
        let state: String = database
            .query_row(
                "SELECT state FROM free_reward_receipts WHERE task='orderact'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "not_sent");
    }

    #[test]
    fn exact_saved_options_and_track_bound_targets() {
        let source = case("normal");
        let options = Options::from_saved(&source["options"]).unwrap();
        assert_eq!(options.maximum(), 50);
        assert!(options.enabled());
        assert!(!options.preview());
        assert!(!options.dry());
        for value in [
            Value::Null,
            json!([]),
            json!({}),
            json!({"claim":true}),
            json!({"claim":true,"submit_tasks":true,"max_claim":true,"dry_run":false}),
            json!({"claim":true,"submit_tasks":true,"max_claim":-1,"dry_run":false}),
            json!({"claim":true,"submit_tasks":true,"max_claim":51,"dry_run":false}),
            json!({"claim":true,"submit_tasks":1,"max_claim":50,"dry_run":false}),
            json!({"claim":1,"submit_tasks":true,"max_claim":50,"dry_run":false}),
            json!({"claim":true,"submit_tasks":true,"max_claim":50,"dry_run":null}),
            json!({"claim":true,"submit_tasks":true,"max_claim":50,"dry_run":false,"extra":0}),
        ] {
            assert!(Options::from_saved(&value).is_err(), "{value}");
        }
        for value in [
            json!({"period":0,"id":3,"tracks":1}),
            json!({"period":3,"id":32,"tracks":1}),
            json!({"period":3,"id":3,"tracks":0}),
            json!({"period":3,"id":3,"tracks":4}),
            json!({"period":3,"id":3,"tracks":true}),
            json!({"period":3,"id":3,"tracks":1,"extra":0}),
        ] {
            assert!(serde_json::from_value::<LevelTarget>(value).is_err());
        }
        assert!(serde_json::from_value::<TaskTarget>(json!({"period":3,"id":9})).is_err());
        let actions: Vec<_> = (1..=3)
            .map(|tracks| {
                serde_json::to_string(&FreeAction::NewOrderLevel(LevelTarget {
                    period: 3,
                    id: 3,
                    tracks,
                }))
                .unwrap()
            })
            .collect();
        assert_eq!(actions.into_iter().collect::<BTreeSet<_>>().len(), 3);
    }

    #[test]
    fn complete_native_config_ranges_sparse_flags_and_python_boundaries() {
        let rules = rules().unwrap();
        assert_eq!(rules.periods.keys().copied().collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(rules.open_level, 10);
        assert_eq!(rules.icon_id, 617);
        for (period, group) in &rules.periods {
            assert_eq!(group.card_id, 500 + u32::from(*period));
            assert_eq!(group.levels.len(), 31);
            assert_eq!(group.tasks.len(), 262);
            for level in [1, 300] {
                assert_eq!(group.tiers(level).unwrap().len(), 31);
            }
            for level in [0, 301] {
                assert!(group.tiers(level).is_err());
            }
        }
        let sparse = parse(&case("sparse")["initial"]).unwrap();
        assert_eq!(sparse.rewards.reward_list.len(), 31);
        assert_eq!(sparse.levels_ready(i64::from(NOW)).unwrap().len(), 2);
        for row in contract()["states"].as_array().unwrap() {
            assert_eq!(
                parse(&row["value"]).is_ok(),
                row["accepted"] == true,
                "{row}"
            );
        }
        let mut source: Value =
            serde_json::from_str(include_str!("../../../../data/new-order-rules.json")).unwrap();
        let first = source["periods"]["3"]["levels"][0].clone();
        source["periods"]["3"]["levels"]
            .as_array_mut()
            .unwrap()
            .push(first);
        let bad: Rules = serde_json::from_value(source).unwrap();
        assert!(!rules_valid(&bad));
    }

    #[test]
    fn exact_daily_weekly_merit_exp_and_max_level_proofs() {
        let before = parse(&case("task-normal")["initial"]).unwrap();
        let target = before.tasks_ready(i64::from(NOW)).unwrap().remove(0);
        assert_eq!(target.id, 50533);
        let expected = before.expected_task(&target, i64::from(NOW)).unwrap();
        assert_eq!((expected.base.exp, expected.base.lev), (3200, 9));
        assert_eq!(expected.base.list[0].finish, 2);
        let weekly = parse(&case("task-weekly")["initial"]).unwrap();
        assert_eq!(weekly.tasks_ready(i64::from(NOW)).unwrap()[0].id, 5131);
        assert_eq!(
            weekly
                .expected_task(
                    &TaskTarget {
                        period: 3,
                        id: 5131
                    },
                    i64::from(NOW)
                )
                .unwrap()
                .base
                .exp,
            3380
        );
        for (field, value) in [
            ("cur_day", json!(16)),
            ("day_lev", json!(301)),
            ("exp", json!(1000)),
        ] {
            let mut value_state = case("task-normal")["initial"].clone();
            value_state["base"][field] = value;
            let state = parse(&value_state).unwrap();
            assert!(
                state.expected_task(&target, i64::from(NOW)).is_err(),
                "{field}"
            );
        }
        for (field, value) in [
            ("id", json!(123456)),
            ("type", json!(8)),
            ("target_val", json!(2)),
            ("value", json!(0)),
        ] {
            let mut value_state = case("task-normal")["initial"].clone();
            value_state["base"]["list"][0][field] = value;
            assert!(
                parse(&value_state)
                    .unwrap()
                    .tasks_ready(i64::from(NOW))
                    .is_err(),
                "{field}"
            );
        }
        let mut maximum = before.clone();
        maximum.base.exp = 12000;
        maximum.base.lev = 31;
        maximum.rewards.lev = 31;
        let next = maximum.expected_task(&target, i64::from(NOW)).unwrap();
        assert_eq!((next.base.exp, next.base.lev), (12020, 31));
        maximum.base.exp = u32::MAX;
        assert!(maximum.expected_task(&target, i64::from(NOW)).is_err());
    }

    #[test]
    fn exact_full_schema_and_ack_status_reject_boolean_unknown_and_missing_fields() {
        for (level, value) in [
            (false, json!({"code":0,"msg":"refused"})),
            (true, json!({"flag":0,"msg":"refused"})),
            (false, json!({"code":1,"msg":""})),
            (true, json!({"flag":1,"msg":""})),
        ] {
            assert!(ack(value, level).is_ok());
        }
        for (level, value) in [
            (false, json!({"code":true,"msg":""})),
            (true, json!({"flag":255,"msg":""})),
            (false, json!({"code":1})),
            (true, json!({"flag":1})),
            (false, json!({"flag":1,"msg":""})),
            (true, json!({"code":1,"msg":""})),
            (false, json!({"code":1,"msg":"","extra":0})),
        ] {
            assert!(ack(value, level).is_err());
        }
        for key in ["base", "rewards", "cards"] {
            let mut value = case("normal")["initial"].clone();
            value[key]["extra"] = json!(0);
            assert!(parse(&value).is_err());
        }
        for change in [json!({"id":503,"status":2}), json!({"id":911,"status":1})] {
            let mut value = case("normal")["initial"].clone();
            value["cards"]["list"] = json!([change]);
            assert!(parse(&value).is_err());
        }
    }

    #[tokio::test]
    async fn original_python_transcripts_and_results_have_separate_native_gate_adaptation() {
        assert_eq!(contract()["provenance"]["nativeAvailabilityAdded"], false);
        for source in contract()["cases"].as_array().unwrap() {
            let name = source["name"].as_str().unwrap();
            assert_eq!(source["transcript"][0]["command"], 28700);
            let observed = run(Scenario::named(name), None).await;
            let expected = &source["pythonResult"];
            assert_eq!(
                observed.result.kind != Kind::Failed,
                expected["ok"] == true,
                "{name}:{}",
                observed.result.detail
            );
            assert_eq!(
                observed.result.done as u64,
                expected["done"].as_u64().unwrap(),
                "{name}:{}",
                observed.result.detail
            );
            assert_eq!(
                observed.result.kind == Kind::Skipped,
                expected["skipped"] == true,
                "{name}"
            );
            assert_eq!(
                observed.result.evidence[0]["submittedTasks"], expected["submittedTasks"],
                "{name}"
            );
            assert_eq!(
                observed.result.evidence[0]["levelClaims"], expected["levelClaims"],
                "{name}"
            );
            let writes: Vec<_> = source["transcript"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["command"] == 28702 || row["command"] == 28704)
                .map(|row| {
                    (
                        row["command"].as_u64().unwrap() as u16,
                        row["values"]["id"].as_u64().unwrap() as u32,
                    )
                })
                .collect();
            assert_eq!(observed.writes, writes, "{name}");
            if expected["ok"] == true {
                assert_eq!(
                    observed.result.remaining_rewards as u64,
                    expected["remaining"].as_u64().unwrap(),
                    "{name}"
                );
            }
            assert!(observed.commands.contains(&10924));
            assert!(observed
                .result
                .evidence
                .iter()
                .all(|row| row["rewardDeliveryVerified"] != true));
        }
    }

    #[tokio::test]
    async fn native_level_and_complete_server_icon_are_required_before_pass_queries() {
        for level in [1, 9] {
            let observed = run(
                Scenario {
                    level,
                    ..Scenario::named("normal")
                },
                None,
            )
            .await;
            assert_eq!(observed.result.kind, Kind::Ready);
            assert_eq!(observed.commands, [1199]);
            assert!(observed.writes.is_empty());
        }
        for icons in [
            json!({"act_list":[]}),
            json!({"act_list":[{"id":617,"status":0,"int_args":[],"ext_args":[]}]}),
        ] {
            let observed = run(
                Scenario {
                    icons,
                    ..Scenario::named("normal")
                },
                None,
            )
            .await;
            assert_eq!(observed.result.kind, Kind::Ready);
            assert_eq!(observed.commands, [1199, 10924]);
            assert!(observed.writes.is_empty());
        }
        let observed = run(
            Scenario {
                icons: json!({"act_list":[
            {"id":617,"status":255,"int_args":[{"val":1}],
                "ext_args":[{"type":0,"val":0,"str":""}]}]}),
                ..Scenario::named("normal")
            },
            None,
        )
        .await;
        assert_eq!(
            observed.result.kind,
            Kind::Completed,
            "{}",
            observed.result.detail
        );
    }

    #[tokio::test]
    async fn latest_bad_role_assets_and_native_schema_never_fall_back_to_old_ready() {
        for fault in [
            Fault::MissingRole,
            Fault::BadRoleInitial,
            Fault::RoleTailInitial,
            Fault::WrongRoleInitial,
            Fault::BadAssetsInitial,
            Fault::BadIcons,
            Fault::TailIcons,
            Fault::TailBase,
            Fault::TailRewards,
            Fault::TailCards,
            Fault::LevelMismatch,
            Fault::CardMismatch,
            Fault::CancelBefore,
        ] {
            let observed = run(Scenario::fault("normal", fault), None).await;
            assert_eq!(
                observed.result.kind,
                Kind::Failed,
                "{fault:?}:{}",
                observed.result.detail
            );
            assert_eq!(observed.result.done, 0);
            assert!(observed.writes.is_empty(), "{fault:?}");
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            assert!(observed.journal.ensure_clear(&identity, "orderact").is_ok());
        }
    }

    #[tokio::test]
    async fn unknowns_scope_drift_and_no_id_stale_acks_cannot_consume_receipts() {
        for name in ["normal", "task-normal"] {
            for fault in [
                Fault::WrongRoleAfter,
                Fault::WrongServerAfter,
                Fault::WrongNameAfter,
                Fault::BadRoleAfter,
                Fault::RoleTailAfter,
                Fault::LowLevelAfter,
                Fault::NewDay,
                Fault::ClockBack,
                Fault::Epoch,
                Fault::Eof,
                Fault::Cancel,
                Fault::TruncatedAck,
                Fault::TailAck,
                Fault::TailAfterBase,
                Fault::StaleAcceptanceEof,
                Fault::RejectRole,
                Fault::RejectDay,
                Fault::RejectEpoch,
                Fault::RejectWindow,
                Fault::PeriodAfter,
                Fault::NativeDayAfter,
                Fault::EndAfter,
                Fault::PeriodLevelAfter,
                Fault::DayLevelAfter,
                Fault::WeekLevelAfter,
                Fault::TaskDeadlineAfter,
            ] {
                let observed = run(Scenario::fault(name, fault), None).await;
                assert_eq!(
                    observed.result.kind,
                    Kind::Failed,
                    "{name}/{fault:?}:{}",
                    observed.result.detail
                );
                assert_eq!(observed.result.done, 0, "{name}/{fault:?}");
                assert_eq!(observed.writes.len(), 1, "{name}/{fault:?}");
                let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
                assert!(
                    observed
                        .journal
                        .ensure_clear(&identity, "orderact")
                        .is_err(),
                    "{name}/{fault:?}"
                );
            }
            let stale = run(Scenario::fault(name, Fault::StaleRejection), None).await;
            assert_eq!(
                stale.result.kind,
                Kind::Completed,
                "{}",
                stale.result.detail
            );
        }
    }

    #[tokio::test]
    async fn complete_current_context_refusal_audits_both_namespaces_without_retry() {
        for name in ["normal", "task-normal"] {
            let observed = run(Scenario::fault(name, Fault::Reject), None).await;
            assert_eq!(
                observed.result.kind,
                Kind::Failed,
                "{}",
                observed.result.detail
            );
            assert_eq!(observed.result.done, 0);
            assert_eq!(observed.writes.len(), 1);
            assert_eq!(observed.result.evidence[1]["rejected"], true);
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            assert!(observed.journal.ensure_clear(&identity, "orderact").is_ok());
            let db = rusqlite::Connection::open(observed.folder.path().join("receipts.sqlite3"))
                .unwrap();
            let count:i64=db.query_row(
                "SELECT COUNT(*) FROM free_reward_receipts WHERE task='orderact' AND state='rejected'",
                [],|row|row.get(0)).unwrap();
            assert_eq!(count, 1);
        }
    }

    #[tokio::test]
    async fn shared_limit_and_partial_unknown_keep_last_confirmed_counts() {
        let limited = run(Scenario::named("task-limit-one"), None).await;
        assert_eq!(limited.result.kind, Kind::Pending);
        assert_eq!(limited.writes, [(28702, 50533)]);
        assert_eq!(limited.result.remaining_rewards, 1);
        assert_eq!(limited.result.evidence[0]["remainingLevels"], 1);
        let partial = run(Scenario::fault("task-weekly", Fault::SecondEof), None).await;
        assert_eq!(
            partial.result.kind,
            Kind::Failed,
            "{}",
            partial.result.detail
        );
        assert_eq!(partial.result.done, 1);
        assert_eq!(partial.result.evidence[0]["submittedTasks"], 1);
        assert_eq!(partial.result.evidence[0]["levelClaims"], 0);
        assert_eq!(partial.writes, [(28702, 5131), (28702, 50533)]);
        assert_eq!(partial.result.remaining_rewards, 2);
    }

    #[tokio::test]
    async fn later_existing_advanced_card_is_not_blocked_by_confirmed_free_track() {
        let first = run(Scenario::named("normal"), None).await;
        assert_eq!(first.result.kind, Kind::Completed);
        let later = run(
            Scenario::named("advanced-only"),
            Some(first.journal.clone()),
        )
        .await;
        assert_eq!(
            later.result.kind,
            Kind::Completed,
            "{}",
            later.result.detail
        );
        assert_eq!(
            later.writes,
            (1..=5).map(|id| (28704, id)).collect::<Vec<_>>()
        );
        let db = rusqlite::Connection::open(first.folder.path().join("receipts.sqlite3")).unwrap();
        let confirmed:i64=db.query_row(
            "SELECT COUNT(*) FROM free_reward_receipts WHERE task='orderact' AND state='confirmed'",
            [],|row|row.get(0)).unwrap();
        assert_eq!(confirmed, 8);
        let replay = run(Scenario::named("normal"), Some(first.journal.clone())).await;
        assert_eq!(replay.result.kind, Kind::Failed);
        assert!(replay.writes.is_empty());
    }

    async fn check_write_lock_wait(point: WaitPoint) {
        for name in ["normal", "task-normal"] {
            for fault in [
                Fault::WaitRole,
                Fault::WaitDay,
                Fault::WaitEpoch,
                Fault::WaitActivityDeadline,
                Fault::WaitCard,
                Fault::WaitWindow,
            ] {
                let mut scenario = Scenario::fault(name, fault);
                scenario.wait_at = point;
                scenario.source["initial"]["base"]["end_time"] = json!(NOW + 30);
                for row in scenario.source["transcript"].as_array_mut().unwrap() {
                    if row["command"] == 28700 {
                        row["reply"]["end_time"] = json!(NOW + 30);
                    }
                }
                let observed = run(scenario, None).await;
                assert_eq!(observed.result.kind, Kind::Failed, "{name}/{fault:?}");
                assert!(
                    observed.writes.is_empty(),
                    "reservation wait sent stale mutation for {name}/{fault:?}: {:?}",
                    observed.writes
                );
                let db =
                    rusqlite::Connection::open(observed.folder.path().join("receipts.sqlite3"))
                        .unwrap();
                let state: String = db
                    .query_row(
                        "SELECT state FROM free_reward_receipts WHERE task='orderact'",
                        [],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(state, "not_sent", "{name}/{fault:?}");
            }
        }
        let mut scenario = Scenario::fault("task-normal", Fault::WaitTaskDeadline);
        scenario.wait_at = point;
        scenario.source["initial"]["base"]["list"][0]["end_time"] = json!(NOW + 30);
        for row in scenario.source["transcript"].as_array_mut().unwrap() {
            if row["command"] == 28700 {
                row["reply"]["list"][0]["end_time"] = json!(NOW + 30);
            }
        }
        let observed = run(scenario, None).await;
        assert_eq!(observed.result.kind, Kind::Failed);
        assert!(
            observed.writes.is_empty(),
            "expired task sent during reservation wait"
        );
        let db =
            rusqlite::Connection::open(observed.folder.path().join("receipts.sqlite3")).unwrap();
        let state: String = db
            .query_row(
                "SELECT state FROM free_reward_receipts WHERE task='orderact'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "not_sent");
        let mut stable_scenario = Scenario::fault("task-limit-one", Fault::WaitStable);
        stable_scenario.wait_at = point;
        let stable = run(stable_scenario, None).await;
        assert_eq!(
            stable.result.kind,
            Kind::Pending,
            "{}",
            stable.result.detail
        );
        assert_eq!(stable.writes, [(28702, 50533)]);
        assert_eq!(stable.result.done, 1);
    }

    #[tokio::test]
    async fn reservation_write_lock_wait_does_not_send_after_scope_or_native_window_changes() {
        check_write_lock_wait(WaitPoint::Reservation).await;
    }

    #[tokio::test]
    async fn attempted_transition_write_lock_wait_does_not_send_after_scope_or_native_window_changes(
    ) {
        check_write_lock_wait(WaitPoint::Attempt).await;
    }

    async fn check_crash_preserved(prepared: bool) {
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        for action in [
            FreeAction::NewOrderTask(TaskTarget {
                period: 3,
                id: 50533,
            }),
            FreeAction::NewOrderLevel(LevelTarget {
                period: 3,
                id: 3,
                tracks: 1,
            }),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let journal = Journal::new(&path);
            let proof = json!({"synthetic":"crash-preserved-before"});
            let mut permit = journal
                .reserve(
                    &identity,
                    action,
                    "crash-before-wire",
                    i64::from(NOW),
                    &proof,
                )
                .unwrap();
            if prepared {
                permit.prepare_send(i64::from(NOW)).unwrap();
            }
            drop(permit);
            let original: Vec<(String, String)> =
                {
                    let db = rusqlite::Connection::open(&path).unwrap();
                    let mut statement=db.prepare(
                    "SELECT state,before_json FROM free_reward_receipts WHERE task='orderact'")
                    .unwrap();
                    statement
                        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                        .unwrap()
                        .collect::<Result<Vec<_>, _>>()
                        .unwrap()
                };
            let observed = run(Scenario::named("normal"), Some(journal)).await;
            assert_eq!(observed.result.kind, Kind::Failed);
            assert!(observed.commands.is_empty());
            assert!(observed.writes.is_empty());
            let db = rusqlite::Connection::open(&path).unwrap();
            let mut statement = db
                .prepare("SELECT state,before_json FROM free_reward_receipts WHERE task='orderact'")
                .unwrap();
            let current: Vec<(String, String)> = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert_eq!(current, original);
            assert_eq!(
                current[0].0,
                if prepared { "attempted" } else { "reserved" }
            );
        }
    }

    #[tokio::test]
    async fn crashed_reserved_task_and_level_are_never_cancelled_by_a_later_run() {
        check_crash_preserved(false).await;
    }

    #[tokio::test]
    async fn crashed_prepared_task_and_level_are_never_cancelled_by_a_later_run() {
        check_crash_preserved(true).await;
    }
}
