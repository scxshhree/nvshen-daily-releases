//! Native activity details, prices and requirements. Every route is query-only.
mod gifts;
mod native;
use super::{Activity, Role, Session};
use crate::{
    free_rewards::{Observation, ObservationState},
    login::Channel,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    sync::OnceLock,
    time::Instant,
};
use tokio_util::sync::CancellationToken;

fn contract() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../../data/activity-detail-contract.json"
        ))
        .expect("public activity detail contract")
    })
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Route {
    General,
    Festival,
    Exchange,
    Elite,
    Rebate,
    Theme,
    BattlePass,
    MythGift,
    FirstGift,
    HonorGift,
    Monday,
    GrowthGift,
    Starup,
    Diy,
    Fruit,
    Pyramid,
    Composite,
    AiliTrial,
    TreasureDial,
    Unavailable,
}
pub fn route(event: &Activity) -> Route {
    match event.bid {
        97006 if event.panel_type == 112 && event.cli_type == 15 => Route::AiliTrial,
        97060 if event.panel_type == 106 && event.cli_type == 54 => Route::TreasureDial,
        97006 | 97060 => Route::Unavailable,
        991008 if event.panel_type == 8 && event.cli_type == 0 => Route::General,
        991008 => Route::Unavailable,
        991057 if event.panel_type == 155 && event.cli_type == 542 => Route::Starup,
        991113 if event.panel_type == 168 && event.cli_type == 15 => Route::Diy,
        993063 if event.panel_type == 166 && event.cli_type == 15 => Route::Fruit,
        993105 if event.panel_type == 207 && event.cli_type == 55 => Route::Pyramid,
        991057 | 991113 | 993063 | 993105 => Route::Unavailable,
        // ActionRankCommon.BattlePass opens BattlePassView regardless of the reused panel type.
        993059 if event.cli_type == 544 => Route::BattlePass,
        993059 => Route::Unavailable,
        993103 if event.cli_type == 546 => Route::MythGift,
        993108 if event.cli_type == 550 => Route::FirstGift,
        993109 if event.cli_type == 551 => Route::HonorGift,
        993107 if event.cli_type == 621 => Route::Monday,
        993103 | 993108 | 993109 | 993107 => Route::Unavailable,
        991050 if event.panel_type == 147 => Route::GrowthGift,
        991050 => Route::Unavailable,
        93018 => {
            if event.panel_type == 102 && event.cli_type == 55 {
                Route::Festival
            } else {
                Route::Unavailable
            }
        }
        93208 => {
            if event.panel_type == 149 && event.cli_type == 40 {
                Route::Elite
            } else {
                Route::Unavailable
            }
        }
        997031 => {
            if event.panel_type == 167 && event.cli_type == 55 {
                Route::Exchange
            } else {
                Route::Unavailable
            }
        }
        991047 => {
            if event.panel_type == 142 && event.cli_type == 15 {
                Route::Rebate
            } else {
                Route::Unavailable
            }
        }
        _ if native::composite_group(event).is_ok() => Route::Composite,
        _ if event.panel_type == 142 => Route::Unavailable,
        _ if event.panel_type == 164 => Route::Theme,
        _ if contract()["genericPanels"]
            .get(event.panel_type.to_string())
            .is_some() =>
        {
            Route::General
        }
        _ => Route::Unavailable,
    }
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub role: Role,
    pub generation: u64,
    pub epoch: u64,
    pub event: Activity,
    pub server_time: u32,
    pub expires_at: Option<u32>,
    pub cache_age_seconds: u64,
    pub observed_at: String,
    pub route: Route,
    pub finish: u32,
    #[serde(skip_serializing_if="Option::is_none")]
    pub task_count: Option<usize>,
    pub rows: Vec<Row>,
    pub observations: Vec<Observation>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub aim: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub condition: String,
    pub status: String,
    pub rewards: Vec<Reward>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Reward {
    pub bid: u32,
    pub name: String,
    pub num: u32,
}
#[derive(Deserialize)]
struct Item {
    bid: u32,
    num: u32,
}
#[derive(Deserialize)]
struct Argument {
    aim_args_key: u8,
    aim_args_val: u32,
    aim_args_str: String,
}
#[derive(Deserialize)]
struct Aim {
    aim: u32,
    aim_str: String,
    status: u8,
    item_list: Vec<Item>,
    #[serde(default)]
    aim_args: Vec<Argument>,
}
#[derive(Deserialize)]
struct Aims {
    bid: u32,
    cli_type: u32,
    remain_sec: u32,
    finish: u32,
    aim_list: Vec<Aim>,
}
fn has_display_rows(current:&Aims)->bool{
    current.aim_list.is_empty()||current.aim_list.iter().any(|row|!row.aim_str.trim().is_empty()||!row.item_list.is_empty())
}
fn aim_structure(value: Value, bid: u32) -> Result<Aims, String> {
    let current: Aims = serde_json::from_value(value).map_err(|_| "活动档位回包不完整")?;
    if current.bid != bid || current.aim_list.len() > 10000 {
        return Err("活动档位身份不符或数量异常".into());
    }
    let mut seen = HashSet::new();
    for row in &current.aim_list {
        let max = if bid == 991036 && current.cli_type == 15 {
            3
        } else {
            2
        };
        let mut arguments = HashSet::new();
        if !seen.insert(row.aim)
            || row.status > max
            || row.item_list.len() > 1000
            || row.item_list.iter().any(|item| item.bid == 0)
            || row
                .aim_args
                .iter()
                .any(|item| !arguments.insert(item.aim_args_key))
        {
            return Err("活动档位、奖励或条件参数重复或无效".into());
        }
    }
    Ok(current)
}
fn plain(text: &str) -> String {
    scraper::Html::parse_fragment(text)
        .root_element()
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn money(value: u32, channel: Channel) -> String {
    let value = u64::from(value);
    match channel {
        Channel::Gjx => format!("${}", value.div_ceil(7)),
        Channel::H365 => format!("{} H币", value * 100 / 7),
        Channel::Lsj => format!("{} 车票", value * 30 / 7),
        Channel::Jgg => format!("{} OP币", if value == 7 { 58 } else { value * 50 / 7 }),
        Channel::Gk => format!("{} HoneyP", value * 10),
        Channel::Erolabs => format!("{} ECoin", value * 10),
        _ => format!("{value}（原始金额，当前渠道单位未收录）"),
    }
}
fn condition(event: &Activity, finish: u32, row: &Aim, channel: Channel) -> String {
    let text = plain(&row.aim_str);
    let args: BTreeMap<_, _> = row
        .aim_args
        .iter()
        .map(|arg| (arg.aim_args_key, arg))
        .collect();
    let value = |key| args.get(&key).map(|arg| arg.aim_args_val);
    let mut parts = if text.is_empty() {
        vec![]
    } else {
        vec![text.clone()]
    };
    if let Some(price) = value(27) {
        parts.push(format!("购买价格：{}", money(price, channel)))
    } else if let Some(id) = value(33).filter(|id| *id > 0) {
        parts.push(format!("需购买礼包（支付编号 {id}，价格未返回）"))
    }
    if let (Some(bid), Some(num)) = (value(19), value(20)) {
        parts.push(format!("消耗 {} × {num}", crate::inventory::item_name(bid)));
    }
    if let Some(total) = value(4) {
        let label = if [5, 104, 111, 127, 132, 160].contains(&event.panel_type) {
            "限购次数"
        } else {
            "进度"
        };
        parts.push(match value(5) {
            Some(current) => format!("{label}：{current}/{total}"),
            None => format!("{label}：{total}"),
        });
        if let Some(current) = value(6) {
            parts.push(format!("已完成：{current}/{total}"))
        }
    }
    if text.contains("累計充值") || text.contains("累计充值") {
        parts = parts
            .into_iter()
            .map(|part| {
                part.replace("累計充值", "原始充值档位")
                    .replace("累计充值", "原始充值档位")
            })
            .collect();
        parts.push(format!("充值目标：{}", money(row.aim, channel)));
        parts.push(format!("当前累计：{}", money(finish, channel)));
    }
    if event.bid == 991036 {
        parts.push(format!("第 {} 天奖励", row.aim));
        if let Some(needed) = value(38) {
            parts.push(format!("补签尚需充值：{}", money(needed, channel)))
        }
    }
    if event.bid == 991008 {
        parts.push(format!(
            "购买基金：{}",
            gifts::price(101, channel).unwrap_or_else(|error| error)
        ));
    }
    if let Some(argument) = args.get(&34) {
        let description = plain(&argument.aim_args_str);
        if !description.is_empty() {
            parts.push(description)
        }
    }
    if parts.is_empty() {
        parts.push(format!("档位 {}：服务端未提供获取条件", row.aim))
    }
    let mut seen = HashSet::new();
    parts.retain(|part| seen.insert(part.clone()));
    parts.join("；")
}
fn rewards(items: Vec<Item>) -> Vec<Reward> {
    items
        .into_iter()
        .map(|item| Reward {
            bid: item.bid,
            name: crate::inventory::item_name(item.bid),
            num: item.num,
        })
        .collect()
}
fn general(snapshot: &mut Snapshot, value: Value, channel: Channel) -> Result<(), String> {
    let current = aim_structure(value, snapshot.event.bid)?;
    if current.cli_type != snapshot.event.cli_type
        || snapshot.event.remaining_seconds > 0 && current.remain_sec == 0
    {
        return Err("活动详情类型或期限已变化".into());
    }
    snapshot.finish = current.finish;
    if current.remain_sec > 0 {
        let expires = snapshot.server_time.saturating_add(current.remain_sec);
        snapshot.expires_at = Some(
            snapshot
                .expires_at
                .map_or(expires, |prior| prior.min(expires)),
        );
    }
    snapshot.task_count=Some(current.aim_list.len());
    if !has_display_rows(&current){
        snapshot.observations.push(Observation{label:"通用任务".into(),state:ObservationState::Info,
            detail:format!("服务端返回 {} 项任务，未提供通用奖励说明",current.aim_list.len())});
        return Ok(());
    }
    snapshot.rows = current
        .aim_list
        .into_iter()
        .map(|row| {
            let status = match row.status {
                0 => "未达成",
                1 if current.finish == 0 && snapshot.event.bid != 991036 => "未解锁",
                1 => "可领取",
                2 => "已领取",
                _ => "待補簽",
            };
            Row {
                aim: row.aim,
                label: None,
                condition: condition(&snapshot.event, current.finish, &row, channel),
                status: status.into(),
                rewards: rewards(row.item_list),
            }
        })
        .collect();
    Ok(())
}
#[derive(Deserialize)]
struct Exchange {
    bid: u32,
    end_time: u32,
    exchange_list: Vec<ExchangeRow>,
}
#[derive(Deserialize)]
struct ExchangeRow {
    exchange_id: u8,
    limit: u8,
    cnt: u8,
    src_bid: u32,
    src_num: u32,
    target_bid: u32,
    target_num: u32,
}
fn exchange(snapshot: &mut Snapshot, value: Value) -> Result<(), String> {
    let current: Exchange = serde_json::from_value(value).map_err(|_| "限時兌換详情不完整")?;
    if current.bid != snapshot.event.bid || current.end_time == 0 {
        return Err("限時兌換身份或期限已变化".into());
    }
    // The native view decrements this field once per second; it is not a UTC timestamp.
    let expires = snapshot.server_time.saturating_add(current.end_time);
    snapshot.expires_at = Some(
        snapshot
            .expires_at
            .map_or(expires, |prior| prior.min(expires)),
    );
    let mut ids = HashSet::new();
    for row in current.exchange_list {
        if row.exchange_id == 0
            || !ids.insert(row.exchange_id)
            || row.src_bid == 0
            || row.src_num == 0
            || row.target_bid == 0
            || row.target_num == 0
            || row.limit > 0 && row.cnt > row.limit
        {
            return Err("限時兌換商品、材料或限购无效".into());
        }
        snapshot.rows.push(Row {
            aim: row.exchange_id.into(),
            label: None,
            condition: format!(
                "消耗 {} × {}；剩余次数：{}",
                crate::inventory::item_name(row.src_bid),
                row.src_num,
                if row.limit == 0 {
                    "不限".into()
                } else {
                    (row.limit - row.cnt).to_string()
                }
            ),
            status: if row.limit > 0 && row.cnt == row.limit {
                "已兑完"
            } else {
                "有剩余次数"
            }
            .into(),
            rewards: rewards(vec![Item {
                bid: row.target_bid,
                num: row.target_num,
            }]),
        });
    }
    Ok(())
}
#[derive(Deserialize)]
struct Festival {
    camp_id: u32,
    quest_list: Vec<Quest>,
}
#[derive(Deserialize)]
struct Quest {
    id: u32,
    finish: u8,
    end_time: u32,
    finish_time: u32,
    progress: Vec<Progress>,
}
#[derive(Deserialize)]
struct Progress {
    id: u16,
    finish: u8,
    target: u32,
    target_val: u32,
    value: u32,
}
fn festival(snapshot: &mut Snapshot, value: Value) -> Result<(), String> {
    static CONFIG: OnceLock<Result<BTreeMap<String, Value>, String>> = OnceLock::new();
    let config = CONFIG
        .get_or_init(|| {
            let raw = crate::embedded_json::festival_quests_str()?;
            serde_json::from_str(raw).map_err(|_| "盛典活躍挑戰任务配置不完整".to_string())
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let current: Festival = serde_json::from_value(value).map_err(|_| "盛典活躍挑戰详情不完整")?;
    if current.camp_id == 0 || current.camp_id != snapshot.event.camp_id {
        return Err("盛典活躍挑戰批次已变化".into());
    }
    let mut ids = HashSet::new();
    for quest in current.quest_list {
        let _finished_at = quest.finish_time;
        let mut progress_ids = HashSet::new();
        if quest.id == 0
            || !ids.insert(quest.id)
            || quest.finish > 3
            || quest
                .progress
                .iter()
                .any(|p| p.finish > 3 || !progress_ids.insert(p.id))
        {
            return Err("盛典活躍挑戰任务或进度无效".into());
        }
        let cfg = config
            .get(&format!("{}_{}", current.camp_id, quest.id))
            .ok_or("盛典活躍挑戰缺少当前批次的客户端条件配置")?;
        let description = cfg["desc"]
            .as_str()
            .filter(|value| !value.trim().is_empty())
            .ok_or("盛典活躍挑戰任务条件为空")?;
        if cfg["camp_id"].as_u64() != Some(current.camp_id.into())
            || cfg["id"].as_u64() != Some(quest.id.into())
        {
            return Err("盛典活躍挑戰客户端配置身份不符".into());
        }
        let mut items = Vec::new();
        for item in cfg["award"]
            .as_array()
            .filter(|rows| !rows.is_empty())
            .ok_or("盛典活躍挑戰奖励未配置")?
        {
            let pair: [u32; 2] =
                serde_json::from_value(item.clone()).map_err(|_| "盛典活躍挑戰奖励配置无效")?;
            if pair[0] == 0 || pair[1] == 0 {
                return Err("盛典活躍挑戰奖励配置无效".into());
            }
            items.push(Item {
                bid: pair[0],
                num: pair[1],
            });
        }
        let progress = quest
            .progress
            .iter()
            .map(|p| {
                let _target = p.target;
                format!("{}/{}", p.value, p.target_val)
            })
            .collect::<Vec<_>>()
            .join("、");
        let status =
            if quest.finish != 2 && quest.end_time > 0 && quest.end_time <= snapshot.server_time {
                "已过期"
            } else {
                match quest.finish {
                    0 => "未达成",
                    1 => "可领取",
                    2 => "已领取",
                    _ => "已过期",
                }
            };
        snapshot.rows.push(Row {
            aim: quest.id,
            label: None,
            condition: format!(
                "{}{}",
                plain(description),
                if progress.is_empty() {
                    String::new()
                } else {
                    format!(" ({progress})")
                }
            ),
            status: status.into(),
            rewards: rewards(items),
        });
    }
    Ok(())
}
#[derive(Deserialize)]
struct Elite {
    camp_id: u32,
    start_time: u32,
    end_time: u32,
    lucky_bid: u32,
    times: u32,
    free_time: u32,
    gold_times: u32,
}
fn native_config() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../data/activity-native-config.json"))
            .expect("public native activity configuration")
    })
}
#[derive(Deserialize)]
struct BattlePass {
    end_time: u32,
    group_id: u32,
    activity: u32,
    junior_status: u8,
    senior_status: u8,
    reward_list: Vec<PassClaim>,
}
#[derive(Deserialize)]
struct PassClaim {
    reward_id: u32,
    status1: u8,
    status2: u8,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PassConfig {
    group_id: u32,
    junior_unlock: [u32; 2],
    charge_id: u32,
    charge_value: u32,
    rows: Vec<PassReward>,
}
#[derive(Deserialize)]
struct PassReward {
    group_id: u32,
    reward_id: u32,
    activity: u32,
    junior_reward: Vec<[u32; 2]>,
    senior_reward: Vec<[u32; 2]>,
}
fn battle_pass(snapshot: &mut Snapshot, value: Value, channel: Channel) -> Result<(), String> {
    let state: BattlePass = serde_json::from_value(value).map_err(|_| "战令状态不完整")?;
    if state.end_time == 0
        || state.group_id == 0
        || state.junior_status > 1
        || state.senior_status > 1
    {
        return Err("战令分组、期限或解锁状态无效".into());
    }
    let config: PassConfig =
        serde_json::from_value(native_config()["battlePass"][state.group_id.to_string()].clone())
            .map_err(|_| "当前战令的客户端条件配置缺失")?;
    if config.group_id != state.group_id
        || config.junior_unlock.contains(&0)
        || config.charge_id == 0
        || config.charge_value == 0
        || config.rows.is_empty()
    {
        return Err("战令解锁条件无效".into());
    }
    let mut claims = BTreeMap::new();
    for claim in state.reward_list {
        if claim.reward_id == 0
            || claim.status1 > 1
            || claim.status2 > 1
            || claims
                .insert(claim.reward_id, (claim.status1, claim.status2))
                .is_some()
        {
            return Err("战令领取档位或状态重复、无效".into());
        }
    }
    let mut seen = HashSet::new();
    for row in config.rows {
        if row.group_id != state.group_id
            || row.reward_id == 0
            || row.activity == 0
            || !seen.insert(row.reward_id)
        {
            return Err("战令奖励配置身份无效".into());
        }
        let claimed = claims.remove(&row.reward_id).unwrap_or((0, 0));
        for (label, unlocked, received, items, cost) in [
            (
                "初級戰令",
                state.junior_status,
                claimed.0,
                row.junior_reward,
                format!(
                    "消耗 {} × {} 解锁",
                    crate::inventory::item_name(config.junior_unlock[0]),
                    config.junior_unlock[1]
                ),
            ),
            (
                "高級戰令",
                state.senior_status,
                claimed.1,
                row.senior_reward,
                format!("充值 {} 解锁", money(config.charge_value, channel)),
            ),
        ] {
            if items.is_empty()
                || items.iter().any(|item| item.contains(&0))
                || received == 1 && (unlocked == 0 || state.activity < row.activity)
            {
                return Err("战令奖励或领取状态与解锁、进度不符".into());
            }
            snapshot.rows.push(Row {
                aim: row.reward_id,
                label: Some(format!("{label} · 档位 {}", row.reward_id)),
                condition: format!("{cost}；活躍度：{}/{}", state.activity, row.activity),
                status: if received == 1 {
                    "已领取"
                } else if unlocked == 0 {
                    "未解锁"
                } else if state.activity < row.activity {
                    "未达成"
                } else {
                    "可领取"
                }
                .into(),
                rewards: rewards(
                    items
                        .into_iter()
                        .map(|[bid, num]| Item { bid, num })
                        .collect(),
                ),
            });
        }
    }
    if !claims.is_empty() {
        return Err("服务端战令档位未在当前客户端配置收录".into());
    }
    snapshot.finish = state.activity;
    let expires = snapshot.server_time.saturating_add(state.end_time);
    snapshot.expires_at = Some(
        snapshot
            .expires_at
            .map_or(expires, |prior| prior.min(expires)),
    );
    Ok(())
}
#[derive(Deserialize)]
struct Rebate {
    start_time: u32,
    end_time: u32,
    rsidue_gold: u32,
}
fn rebate(snapshot: &mut Snapshot, value: Value) -> Result<(), String> {
    let state: Rebate = serde_json::from_value(value).map_err(|_| "投資計劃返利状态不完整")?;
    if state.start_time > snapshot.server_time || state.end_time <= snapshot.server_time {
        return Err("投資計劃返利活动期限未确认".into());
    }
    let config = native_config();
    let maximum = config["rebate"]["rebate_gold_sum"]["val"]
        .as_u64()
        .ok_or("返利上限客户端配置缺失")?;
    if u64::from(state.rsidue_gold) > maximum {
        return Err("返利剩余额度超出客户端上限，请更新配置".into());
    }
    snapshot.expires_at = Some(
        snapshot
            .expires_at
            .map_or(state.end_time, |prior| prior.min(state.end_time)),
    );
    snapshot.observations = vec![
        Observation {
            label: "获取条件".into(),
            state: ObservationState::Info,
            detail: plain(config["rebateRule"].as_str().ok_or("返利规则缺失")?),
        },
        Observation {
            label: "返利额度".into(),
            state: ObservationState::Info,
            detail: format!("剩余 {} 鑽石 / {maximum}；通过邮件返还", state.rsidue_gold),
        },
    ];
    Ok(())
}
#[derive(Deserialize)]
struct ExtraArgument {
    args_key: u8,
    args_val: u32,
    args_str: String,
}
#[derive(Deserialize)]
struct PreviewItem {
    bid: u32,
    effect_1: u8,
    effect_2: u8,
}
#[derive(Deserialize)]
struct ThemeMeta {
    args: Vec<ExtraArgument>,
    item_effect_list: Vec<PreviewItem>,
}
#[derive(Deserialize)]
struct ThemeGroup {
    group_id: u32,
    holiday_id: u32,
    prop_id: u32,
    draw_one: Vec<[u32; 2]>,
    draw_ten: Vec<[u32; 2]>,
    limit: u32,
}
fn theme(snapshot: &mut Snapshot, value: Value) -> Result<(), String> {
    let current = aim_structure(value.clone(), snapshot.event.bid)?;
    let meta: ThemeMeta = serde_json::from_value(value).map_err(|_| "卡池分组或奖励预览不完整")?;
    if current.cli_type != snapshot.event.cli_type || current.remain_sec == 0 {
        return Err("卡池类型或期限已变化".into());
    }
    let expires = snapshot
        .server_time
        .checked_add(current.remain_sec)
        .ok_or("卡池倒计时超出范围")?;
    snapshot.expires_at = Some(
        snapshot
            .expires_at
            .map_or(expires, |prior| prior.min(expires)),
    );
    let mut args = BTreeMap::new();
    for argument in meta.args {
        let _text = argument.args_str;
        if args.insert(argument.args_key, argument.args_val).is_some() {
            return Err("卡池参数重复".into());
        }
    }
    let group = *args.get(&1).ok_or("卡池分组未返回")?;
    let remaining = *args.get(&2).ok_or("卡池钻石抽取余量未返回")?;
    let config: ThemeGroup =
        serde_json::from_value(native_config()["themeGroups"][group.to_string()].clone())
            .map_err(|_| "当前卡池的客户端消耗配置缺失")?;
    if config.group_id != group
        || config.holiday_id != snapshot.event.bid
        || config.prop_id == 0
        || remaining > config.limit
        || config.draw_one.len() != 1
        || config.draw_ten.len() != 1
        || config.draw_one[0].contains(&0)
        || config.draw_ten[0].contains(&0)
    {
        return Err("卡池分组、活动编号或消耗配置不符".into());
    }
    let prop = crate::inventory::item_name(config.prop_id);
    let charge = |cost: [u32; 2]| format!("{} × {}", crate::inventory::item_name(cost[0]), cost[1]);
    snapshot.observations.push(Observation{label:"抽取条件".into(),state:ObservationState::Info,detail:format!("单抽优先消耗 {prop} × 1，十连消耗 {prop} × 10；道具不足时，单抽消耗 {}，十连消耗 {}；剩余钻石抽取次数 {remaining}/{}",charge(config.draw_one[0]),charge(config.draw_ten[0]),config.limit)});
    let draw_ends = snapshot
        .server_time
        .saturating_add(current.remain_sec.saturating_sub(86400));
    let draw_time = chrono::DateTime::from_timestamp(draw_ends.into(), 0)
        .ok_or("卡池截止时间无效")?
        .with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap())
        .format("%m-%d %H:%M")
        .to_string();
    snapshot.observations.push(Observation {
        label: "招募状态".into(),
        state: ObservationState::Info,
        detail: if current.remain_sec <= 86400 {
            "当前为额外兑换日，招募已结束".into()
        } else {
            format!("招募截止：{draw_time}（服务器时间）")
        },
    });
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for item in meta.item_effect_list {
        let _effects = (item.effect_1, item.effect_2);
        if item.bid == 0 || !seen.insert(item.bid) {
            return Err("卡池奖励预览身份无效或重复".into());
        }
        names.push(crate::inventory::item_name(item.bid));
    }
    snapshot.observations.push(Observation {
        label: "随机奖励预览".into(),
        state: ObservationState::Info,
        detail: if names.is_empty() {
            "服务端未提供奖励预览".into()
        } else {
            names.join("、")
        },
    });
    Ok(())
}
pub(crate) async fn read_native_state(
    session: &Session,
    event: &Activity,
    cancel: &CancellationToken,
) -> Result<Value, String> {
    let selected = route(event);
    let command = match selected {
        Route::General => 16603,
        Route::Festival => 24810,
        Route::Exchange => 29363,
        Route::Elite => 30300,
        Route::Rebate => 28100,
        Route::Theme => 16603,
        Route::BattlePass => 29331,
        Route::MythGift => 29391,
        Route::FirstGift => 29396,
        Route::HonorGift => 29398,
        Route::Monday => 30116,
        Route::GrowthGift => 27800,
        Route::Starup => 29200,
        Route::Diy => 29366,
        Route::Fruit => 29701,
        Route::Pyramid => 30111,
        Route::Composite => return native::read_composite(session, event, cancel).await,
        Route::TreasureDial => 30801,
        Route::AiliTrial => return Err("阿璃试炼详情需要当前活动目录".into()),
        Route::Unavailable => return Err("此活动使用独立界面，详情尚未迁移".into()),
    };
    let codec = crate::codec::Codec::new(crate::PROTOCOL).map_err(|_| "协议目录不可用")?;
    if selected == Route::Monday {
        let gate = super::request(session, &codec, 10925, json!({"id":621}), cancel).await?;
        if gate["id"].as_u64() != Some(621) || !matches!(gate["status"].as_u64(), Some(0 | 1)) {
            return Err("週一補給个人入口状态未确认".into());
        }
        if gate["status"] == 0 {
            return Ok(json!({"closed":true,"availability":gate}));
        }
    }
    super::request(
        session,
        &codec,
        command,
        if matches!(
            selected,
            Route::General | Route::Exchange | Route::Elite | Route::Theme
        ) {
            json!({"bid":event.bid})
        } else {
            json!({})
        },
        cancel,
    )
    .await
}
#[allow(clippy::too_many_arguments)]
pub(crate) async fn query(
    session: &Session,
    role: Role,
    generation: u64,
    mut event: Activity,
    catalog_server_time: u32,
    catalog_epoch: u64,
    catalog: &super::Snapshot,
    channel: Channel,
    cancel: &CancellationToken,
) -> Result<Snapshot, String> {
    let selected = route(&event);
    if selected == Route::Unavailable {
        return Err("此活动使用独立界面，详情尚未迁移".into());
    }
    if matches!(
        selected,
        Route::Festival
            | Route::Exchange
            | Route::Elite
            | Route::Theme
            | Route::BattlePass
            | Route::Rebate
            | Route::AiliTrial
            | Route::TreasureDial
    ) && (event.camp_id == 0 || event.remaining_seconds == 0)
    {
        return Err("专用活动批次或期限未确认".into());
    }
    if catalog.role != role || catalog.generation != generation || catalog.epoch != catalog_epoch {
        return Err("活动详情与原目录角色、连接或批次不符".into());
    }
    let scope = catalog.scope.clone();
    let mut constraints = crate::run_scope::Constraints::role_day();
    constraints.pin_catalog(catalog_epoch)?;
    let observation = session
        .observe_clock(cancel)
        .await
        .map_err(|cause| format!("活动详情原生时间读取失败：{cause}"))?;
    let started = super::checked_time(session, &scope, &constraints, &observation, cancel).await?;
    if started < catalog_server_time
        || crate::spending::server_day(i64::from(started)).map_err(|cause| cause.to_string())?
            != crate::spending::server_day(i64::from(catalog_server_time))
                .map_err(|cause| cause.to_string())?
    {
        return Err("活动目录与当前原生时间已跨日或回退，请重新发现".into());
    }
    let origin = super::CountdownOrigin::new(started);
    let mut expires = event.ends_at;
    if event.remaining_seconds > 0 {
        let relative = catalog_server_time
            .checked_add(event.remaining_seconds)
            .ok_or("活动目录倒计时超出范围")?;
        expires = Some(expires.map_or(relative, |prior| prior.min(relative)));
        event.remaining_seconds = event
            .remaining_seconds
            .saturating_sub(started - catalog_server_time);
        if event.remaining_seconds == 0 {
            return Err("当前活动已结束，请重新发现".into());
        }
    }
    if let Some(expiry) = expires {
        constraints.bound_absolute_expiry(expiry)?;
        constraints.bound_deadline(tokio::time::Instant::from_std(origin.deadline(expiry)?));
    }
    let value = if selected == Route::AiliTrial {
        native::read_aili_trial(session, &scope, &constraints, cancel).await?
    } else {
        read_native_state(session, &event, cancel).await?
    };
    let task_expiries: Vec<_> = if selected == Route::Festival {
        value["quest_list"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                Some((
                    u32::try_from(row["id"].as_u64()?).ok()?,
                    u32::try_from(row["end_time"].as_u64()?).ok()?,
                    row["finish"].as_u64()?,
                ))
            })
            .collect()
    } else {
        vec![]
    };
    let now = origin.server_time;
    let mut snapshot = Snapshot {
        role,
        generation,
        epoch: catalog_epoch,
        event,
        server_time: now,
        expires_at: expires,
        cache_age_seconds: 0,
        observed_at: chrono::Utc::now().to_rfc3339(),
        route: selected,
        finish: 0,
        task_count: None,
        rows: vec![],
        observations: vec![],
    };
    match selected {
        Route::General => general(&mut snapshot, value, channel)?,
        Route::Exchange => exchange(&mut snapshot, value)?,
        Route::Festival => festival(&mut snapshot, value)?,
        Route::Rebate => rebate(&mut snapshot, value)?,
        Route::Theme => theme(&mut snapshot, value)?,
        Route::BattlePass => battle_pass(&mut snapshot, value, channel)?,
        Route::MythGift
        | Route::FirstGift
        | Route::HonorGift
        | Route::Monday
        | Route::GrowthGift => gifts::apply(&mut snapshot, value, channel)?,
        Route::Starup
        | Route::Diy
        | Route::Fruit
        | Route::Pyramid
        | Route::Composite
        | Route::AiliTrial
        | Route::TreasureDial => native::apply(&mut snapshot, value, channel)?,
        Route::Elite => {
            let state: Elite =
                serde_json::from_value(value).map_err(|_| "精英招募活动状态不完整")?;
            if state.camp_id != snapshot.event.camp_id
                || state.start_time > now
                || state.end_time <= now
            {
                return Err("精英招募当前批次或期限不符".into());
            }
            snapshot.expires_at = Some(
                snapshot
                    .expires_at
                    .map_or(state.end_time, |prior| prior.min(state.end_time)),
            );
            snapshot.observations.push(Observation {
                label: "星願夥伴".into(),
                state: ObservationState::Info,
                detail: if state.lucky_bid == 0 {
                    "未选择".into()
                } else {
                    native_config()["partnerNames"][state.lucky_bid.to_string()]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("未收录伙伴（{}）", state.lucky_bid))
                },
            });
            for (label, detail) in [
                ("累计招募次数", state.times.to_string()),
                ("免费招募", match (state.free_time == 0, state.lucky_bid == 0) {
                    (true, true) => "可用；待选择星願夥伴",
                    (false, true) => "冷却中；待选择星願夥伴",
                    (true, false) => "可用",
                    (false, false) => "冷却中",
                }.into()),
                ("今日钻石招募次数", state.gold_times.to_string()),
            ] {
                snapshot.observations.push(Observation {label: label.into(), state: ObservationState::Info, detail});
            }
        }
        Route::Unavailable => unreachable!(),
    }
    if let Some(expiry) = snapshot.expires_at {
        constraints.bound_absolute_expiry(expiry)?;
        constraints.bound_deadline(tokio::time::Instant::from_std(origin.deadline(expiry)?));
    }
    let now = super::publication_time(session, &scope, &constraints, cancel).await?;
    if snapshot.expires_at.is_some_and(|expiry| now >= expiry)
        || session.activity_epoch() != catalog_epoch
    {
        return Err("活动详情在返回前批次已变化或已到结束时间".into());
    }
    if let Some(expiry) = snapshot.expires_at {
        if Instant::now() >= origin.deadline(expiry)? {
            return Err("活动详情在读取期间已到结束时间".into());
        }
        if snapshot.event.remaining_seconds > 0 {
            snapshot.event.remaining_seconds =
                origin.remaining(snapshot.event.remaining_seconds, expiry, now)?;
            if snapshot.event.remaining_seconds == 0 {
                return Err("活动详情倒计时已不足一秒，请重新发现".into());
            }
        }
    }
    for (id, expiry, finish) in task_expiries {
        if finish != 2 && expiry > 0 && expiry <= now {
            if let Some(row) = snapshot.rows.iter_mut().find(|row| row.aim == id) {
                row.status = "已过期".into();
            }
        }
    }
    snapshot.server_time = now;
    snapshot.observed_at = chrono::Utc::now().to_rfc3339();
    Ok(snapshot)
}
pub(crate) struct Cache {
    pub snapshot: Snapshot,
    stored: Instant,
}
impl Cache {
    pub fn new(snapshot: Snapshot) -> Self {
        Self {
            snapshot,
            stored: Instant::now(),
        }
    }
    pub fn value(&self) -> Snapshot {
        let mut value = self.snapshot.clone();
        value.cache_age_seconds = self.stored.elapsed().as_secs();
        value
    }
    pub fn current(&self, event: &Activity, generation: u64, role: &Role, epoch: u64) -> bool {
        let elapsed = self.stored.elapsed().as_secs();
        let now = u64::from(self.snapshot.server_time) + elapsed;
        let old = &self.snapshot.event;
        elapsed < 300
            && self.snapshot.generation == generation
            && self.snapshot.role == *role
            && self.snapshot.epoch == epoch
            && old.bid == event.bid
            && old.camp_id == event.camp_id
            && old.panel_type == event.panel_type
            && old.cli_type == event.cli_type
            && old.ends_at == event.ends_at
            && old.reward_title == event.reward_title
            && self
                .snapshot
                .expires_at
                .is_none_or(|end| now < u64::from(end))
            && crate::spending::server_day(now as i64).ok()
                == crate::spending::server_day(self.snapshot.server_time.into()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Arc, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 67,
        }
    }
    fn event() -> Activity {
        Activity {
            bid: 7,
            camp_id: 1,
            panel_type: 16,
            cli_type: 15,
            title: "Fixture".into(),
            subtitle: "".into(),
            rule: "".into(),
            time_label: "".into(),
            reward_title: "".into(),
            ends_at: None,
            remaining_seconds: 0,
            claimable: 0,
            detail_route: Route::General,
        }
    }
    pub(super) fn snapshot() -> Snapshot {
        Snapshot {
            role: role(),
            generation: 1,
            epoch: 0,
            event: event(),
            server_time: 1793621877,
            expires_at: None,
            cache_age_seconds: 0,
            observed_at: "".into(),
            route: Route::General,
            finish: 0,
            task_count: None,
            rows: vec![],
            observations: vec![],
        }
    }
    #[test]
    fn general_count_only_keeps_server_tasks_without_inventing_reward_rows(){
        let mut state=snapshot();
        let value=json!({"bid":7,"cli_type":15,"remain_sec":60,"finish":3,"aim_list":[
            {"aim":1,"aim_str":"","status":2,"item_list":[]},
            {"aim":2,"aim_str":"","status":0,"item_list":[]}]});
        general(&mut state,value.clone(),Channel::H365).unwrap();
        assert_eq!(state.task_count,Some(2));assert!(state.rows.is_empty());
        assert!(state.observations.iter().any(|o|o.detail.contains("2 项任务")));
        for field in ["bid","cli_type","aim_list"]{
            let mut invalid=value.clone();
            if field=="aim_list"{invalid[field][1]["aim"]=json!(1);}else{invalid[field]=json!(19);}
            let mut rejected=snapshot();assert!(general(&mut rejected,invalid,Channel::H365).is_err());assert_eq!(rejected.task_count,None);
        }
        let mut empty=value;empty["aim_list"]=json!([]);
        let mut zero=snapshot();general(&mut zero,empty,Channel::H365).unwrap();
        assert_eq!(zero.task_count,Some(0));assert!(zero.observations.is_empty());
    }
    #[test]
    fn synthetic_detail_and_price_boundaries_match_existing_python_without_guessing() {
        for fixture in contract()["detailFixtures"].as_array().unwrap() {
            let accepted = aim_structure(
                fixture["value"].clone(),
                fixture["bid"].as_u64().unwrap() as u32,
            )
            .is_ok_and(|value|has_display_rows(&value));
            assert_eq!(
                accepted,
                fixture["accepted"].as_bool().unwrap(),
                "{fixture}"
            );
        }
        for fixture in contract()["moneyFixtures"].as_array().unwrap() {
            let channel: Channel = serde_json::from_value(fixture["channel"].clone()).unwrap();
            assert_eq!(
                money(fixture["value"].as_u64().unwrap() as u32, channel),
                fixture["text"].as_str().unwrap()
            );
        }
        for fixture in contract()["conditionFixtures"].as_array().unwrap() {
            let row: Aim = serde_json::from_value({
                let mut value = fixture["row"].clone();
                value["status"] = json!(1);
                value["item_list"] = json!([]);
                value
            })
            .unwrap();
            let mut entry = event();
            entry.bid = fixture["event"]["bid"].as_u64().unwrap() as u32;
            entry.panel_type = fixture["event"]["panel_type"].as_u64().unwrap() as u8;
            let channel: Channel = serde_json::from_value(fixture["channel"].clone()).unwrap();
            assert_eq!(
                condition(
                    &entry,
                    fixture["finish"].as_u64().unwrap() as u32,
                    &row,
                    channel
                ),
                fixture["text"].as_str().unwrap()
            );
        }
    }
    #[test]
    fn item_costs_use_native_names_and_paid_makeup_is_not_presented_as_free_claim() {
        let mut state = snapshot();
        state.event.bid = 991036;
        state.event.panel_type = 117;
        general(
            &mut state,
            json!({"bid":991036,"cli_type":15,"remain_sec":60,"finish":1,"aim_list":[
            {"aim":4,"status":3,"aim_str":"","item_list":[{"bid":3,"num":100}],
             "aim_args":[{"aim_args_key":38,"aim_args_val":7,"aim_args_str":""},
                         {"aim_args_key":19,"aim_args_val":3,"aim_args_str":""},
                         {"aim_args_key":20,"aim_args_val":50,"aim_args_str":""}]}]}),
            Channel::H365,
        )
        .unwrap();
        assert_eq!(state.rows[0].status, "待補簽");
        assert!(state.rows[0].condition.contains("100 H币"));
        assert!(state.rows[0]
            .condition
            .contains(&format!("{} × 50", crate::inventory::item_name(3))));
        assert!(!state.rows[0].condition.contains("<"));
        state.event.cli_type = 16;
        assert!(general(
            &mut state,
            json!({"bid":991036,"cli_type":15,"remain_sec":60,"finish":1,"aim_list":[]}),
            Channel::H365
        )
        .is_err());
    }
    #[test]
    fn detail_cache_rejects_camp_route_role_epoch_relative_expiry_and_new_day() {
        let mut cache = Cache::new(snapshot());
        let entry = event();
        assert!(cache.current(&entry, 1, &role(), 0));
        for field in 0..5 {
            let mut changed = entry.clone();
            match field {
                0 => changed.bid += 1,
                1 => changed.camp_id += 1,
                2 => changed.panel_type += 1,
                3 => changed.cli_type += 1,
                _ => changed.ends_at = Some(1793700000),
            }
            assert!(!cache.current(&changed, 1, &role(), 0));
        }
        assert!(!cache.current(&entry, 2, &role(), 0));
        assert!(!cache.current(&entry, 1, &role(), 1));
        let mut other = role();
        other.server_id = "ns_301".into();
        assert!(!cache.current(&entry, 1, &other, 0));
        cache.snapshot.expires_at = Some(cache.snapshot.server_time + 1);
        cache.stored = Instant::now() - Duration::from_secs(2);
        assert!(!cache.current(&entry, 1, &role(), 0));
        cache.snapshot.expires_at = None;
        cache.snapshot.server_time = (1793621877u32 + 28800) / 86400 * 86400 + 86400 - 28800 - 1;
        assert!(!cache.current(&entry, 1, &role(), 0));
    }
    #[test]
    fn special_entries_do_not_fall_back_to_generic_routes_after_identity_changes() {
        for (bid, panel, cli, expected) in [
            (93018, 102, 55, Route::Festival),
            (93208, 149, 40, Route::Elite),
            (997031, 167, 55, Route::Exchange),
            (97006, 112, 15, Route::AiliTrial),
            (97060, 106, 54, Route::TreasureDial),
        ] {
            let mut entry = event();
            entry.bid = bid;
            entry.panel_type = panel;
            entry.cli_type = cli;
            assert_eq!(route(&entry), expected);
            entry.cli_type += 1;
            assert_eq!(route(&entry), Route::Unavailable);
            entry.cli_type = cli;
            entry.panel_type = 16;
            assert_eq!(route(&entry), Route::Unavailable);
        }
        let mut entry = event();
        entry.panel_type = 255;
        assert_eq!(route(&entry), Route::Unavailable);
    }
    #[test]
    fn exchange_and_festival_details_validate_native_identity_costs_limits_and_config() {
        let mut state = snapshot();
        state.event.bid = 997031;
        let row = json!({"exchange_id":1,"limit":3,"cnt":1,"src_bid":3,"src_num":50,"target_bid":10004,"target_num":1});
        let value = json!({"bid":997031,"end_time":600,"exchange_list":[row.clone()]});
        exchange(&mut state, value).unwrap();
        assert_eq!(state.expires_at, Some(state.server_time + 600));
        assert!(state.rows[0].condition.contains("剩余次数：2"));
        assert_eq!(
            state.rows[0].rewards[0].name,
            crate::inventory::item_name(10004)
        );
        assert!(exchange(
            &mut state,
            json!({"bid":997031,"end_time":1793700000,"exchange_list":[row.clone(),row]})
        )
        .is_err());
        state = snapshot();
        state.event.bid = 93018;
        state.event.camp_id = 13005;
        let value = json!({"camp_id":13005,"quest_list":[{"id":1,"finish":1,"end_time":0,"finish_time":0,"progress":[{"id":1,"finish":1,"target":0,"target_val":1,"value":1}]}]});
        festival(&mut state, value.clone()).unwrap();
        assert!(state.rows[0].condition.contains("1/1"));
        assert!(!state.rows[0].rewards.is_empty());
        state.event.camp_id = 13006;
        assert!(festival(&mut state, value).is_err());
    }
    #[test]
    fn native_rebate_and_theme_metadata_are_not_misread_as_blank_general_rewards() {
        let mut state = snapshot();
        state.event.bid = 991047;
        state.event.panel_type = 142;
        state.event.cli_type = 15;
        assert_eq!(route(&state.event), Route::Rebate);
        let now = state.server_time;
        rebate(
            &mut state,
            json!({"start_time":now-100,"end_time":now+600,"rsidue_gold":1000}),
        )
        .unwrap();
        assert!(state.rows.is_empty());
        assert!(state.observations[0].detail.contains("40%"));
        assert!(state.observations[1].detail.contains("20000"));
        state.event.bid = 993075;
        state.event.panel_type = 164;
        assert_eq!(route(&state.event), Route::Theme);
        state.observations.clear();
        let data = json!({"bid":993075,"cli_type":15,"remain_sec":241300,"finish":0,
            "aim_list":[{"aim":0,"aim_str":"","status":0,"item_list":[],"aim_args":[{"aim_args_key":4,"aim_args_val":713812,"aim_args_str":""}]}],
            "args":[{"args_key":1,"args_val":19,"args_str":""},{"args_key":2,"args_val":20,"args_str":""}],
            "item_effect_list":[{"bid":10040,"effect_1":1,"effect_2":0}]});
        theme(&mut state, data.clone()).unwrap();
        assert!(state.observations[0].detail.contains("150"));
        assert!(state.observations[0].detail.contains("20/20"));
        assert!(!state.observations[0].detail.contains("713812"));
        assert!(state.observations[1].detail.contains("招募截止"));
        assert_eq!(
            state.observations[2].detail,
            crate::inventory::item_name(10040)
        );
        let mut changed = data;
        changed["args"][1]["args_val"] = json!(21);
        assert!(theme(&mut state, changed).is_err());
    }
    #[test]
    fn battle_pass_keeps_two_tracks_prices_progress_and_claims_separate() {
        let mut state = snapshot();
        state.event.bid = 993059;
        state.event.cli_type = 544;
        assert_eq!(route(&state.event), Route::BattlePass);
        let data = json!({"end_time":600,"group_id":46,"activity":120,
            "junior_status":1,"senior_status":0,
            "reward_list":[{"reward_id":1,"status1":1,"status2":0}]});
        battle_pass(&mut state, data.clone(), Channel::H365).unwrap();
        assert_eq!(state.expires_at, Some(state.server_time + 600));
        assert_eq!(state.rows.len(), 18);
        assert_eq!(state.rows[0].status, "已领取");
        assert_eq!(state.rows[1].status, "未解锁");
        assert_ne!(state.rows[0].label, state.rows[1].label);
        assert_eq!(state.rows[0].aim, state.rows[1].aim);
        assert!(state.rows[0].condition.contains("100 解锁"));
        assert!(state.rows[1].condition.contains("2400 H币"));
        assert_eq!(state.rows.last().unwrap().status, "未解锁");
        for (key, value) in [
            ("group_id", json!(999)),
            ("junior_status", json!(2)),
            ("end_time", json!(0)),
            ("activity", json!(0)),
            (
                "reward_list",
                json!([{"reward_id":999,"status1":0,"status2":0}]),
            ),
            (
                "reward_list",
                json!([{"reward_id":1,"status1":1,"status2":1}]),
            ),
            (
                "reward_list",
                json!([{"reward_id":1,"status1":1,"status2":0},{"reward_id":1,"status1":1,"status2":0}]),
            ),
        ] {
            let mut changed = data.clone();
            changed[key] = value;
            assert!(
                battle_pass(&mut snapshot(), changed, Channel::H365).is_err(),
                "{key}"
            );
        }
    }
    #[derive(Clone, Copy)]
    enum LateDetail {
        None,
        Day,
        BadClock,
        ClockBack,
        Role,
        ShortAbsolute,
        WrongCatalogEpoch,
        EliteEqual,
        EliteFuture,
    }
    async fn wire_fixture(
        invalidate: bool,
        bad_bid: bool,
        selected: Route,
    ) -> (Result<Snapshot, String>, Vec<u16>) {
        wire_options(
            invalidate,
            bad_bid,
            selected,
            LateDetail::None,
            Duration::ZERO,
        )
        .await
    }
    async fn wire_options(
        invalidate: bool,
        bad_bid: bool,
        selected: Route,
        late: LateDetail,
        delay: Duration,
    ) -> (Result<Snapshot, String>, Vec<u16>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let codec = crate::codec::Codec::new(crate::PROTOCOL).unwrap();
            let mut commands = Vec::new();
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                if command == 1197 {
                    continue;
                }
                commands.push(command);
                if command == 1199 {
                    let mut frames = crate::codec::frame(
                        10301,
                        &crate::codec::encode_fields(
                            &codec.schema.recv["10301"],
                            &super::super::tests::role_value(&codec, 7),
                            0,
                        )
                        .unwrap(),
                    )
                    .unwrap();
                    frames.extend(crate::codec::frame(1199, &1793621877u32.to_be_bytes()).unwrap());
                    stream.write_all(&frames).await.unwrap();
                    continue;
                }
                let (expected, value) = match selected {
                    Route::BattlePass => (
                        29331,
                        json!({"end_time":600,"group_id":46,"activity":120,
                        "junior_status":1,"senior_status":0,"reward_list":[]}),
                    ),
                    Route::Monday => (
                        10925,
                        json!({"id":621,"status":0,"int_args":[],"ext_args":[]}),
                    ),
                    Route::MythGift => (29391, json!({"gift_list":[]})),
                    Route::FirstGift | Route::HonorGift => (
                        if selected == Route::FirstGift {
                            29396
                        } else {
                            29398
                        },
                        json!({"gift_id":1,"charge_id":9438,"end_time":0,"reward_list":[]}),
                    ),
                    Route::GrowthGift => (27800, json!({"list":[]})),
                    Route::AiliTrial if command == 25400 => (
                        25400,
                        json!({"order":7,"score":1800,"rank":30,"count":2}),
                    ),
                    Route::AiliTrial => (
                        25401,
                        json!({"order":8,"score":1800,"rank":30,"count":2,"buy_count":0,
                            "hp_per":97500,"award_info":[{"award_id":3},{"award_id":1}]}),
                    ),
                    Route::TreasureDial => (
                        30801,
                        json!({"num":10,"gold":0,"is_free":0,"holiday_lev":168,
                            "left_diamond_cnt":10,"award_list":[
                                {"id":3,"status":0},{"id":2,"status":2},{"id":1,"status":1}
                            ]}),
                    ),
                    Route::Exchange => (
                        29363,
                        json!({"bid":997031,"end_time":600,"exchange_list":[]}),
                    ),
                    Route::Elite => (
                        30300,
                        json!({"camp_id":1,"start_time":1793621777u32,
                            "end_time":1793621877u32+if matches!(late,LateDetail::EliteEqual) {0}
                                else if matches!(late,LateDetail::EliteFuture|LateDetail::ShortAbsolute) {10}
                                else {1},
                            "times":81,"gold_times":2,
                            "free_time":if matches!(late,LateDetail::ShortAbsolute){15}else{0},
                            "lucky_bid":if matches!(late,LateDetail::ShortAbsolute){30555}else{0}}),
                    ),
                    _ => (
                        16603,
                        json!({"bid":if bad_bid{8}else{7},"cli_type":15,"remain_sec":0,"finish":1,
                        "aim_list":[{"aim":1,"aim_str":"Fixture","status":1,"item_list":[{"bid":3,"num":50}]}]}),
                    ),
                };
                assert_eq!(command, expected);
                if matches!(selected, Route::AiliTrial | Route::TreasureDial) {
                    assert_eq!(size, 2, "native details are empty-body reads");
                }
                let mut reply = crate::codec::frame(
                    command,
                    &crate::codec::encode_fields(
                        &codec.schema.recv[&command.to_string()],
                        &value,
                        0,
                    )
                    .unwrap(),
                )
                .unwrap();
                if invalidate {
                    reply.extend(crate::codec::frame(16607, &[0]).unwrap())
                }
                match late {
                    LateDetail::Day => reply
                        .extend(crate::codec::frame(1199, &1793708277u32.to_be_bytes()).unwrap()),
                    LateDetail::BadClock => reply.extend(crate::codec::frame(1199, &[0]).unwrap()),
                    LateDetail::ClockBack => reply
                        .extend(crate::codec::frame(1199, &1793621857u32.to_be_bytes()).unwrap()),
                    LateDetail::Role => reply.extend(
                        crate::codec::frame(
                            10301,
                            &crate::codec::encode_fields(
                                &codec.schema.recv["10301"],
                                &super::super::tests::role_value(&codec, 8),
                                0,
                            )
                            .unwrap(),
                        )
                        .unwrap(),
                    ),
                    _ => {}
                }
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                stream.write_all(&reply).await.unwrap();
            }
            commands
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(
            address,
            Arc::new(crate::codec::Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let mut entry = event();
        match selected {
            Route::BattlePass => {
                entry.bid = 993059;
                entry.cli_type = 544;
                entry.remaining_seconds = 600;
            }
            Route::Monday => {
                entry.bid = 993107;
                entry.cli_type = 621;
            }
            Route::MythGift => {
                entry.bid = 993103;
                entry.cli_type = 546;
            }
            Route::FirstGift => {
                entry.bid = 993108;
                entry.cli_type = 550;
            }
            Route::HonorGift => {
                entry.bid = 993109;
                entry.cli_type = 551;
            }
            Route::GrowthGift => {
                entry.bid = 991050;
                entry.panel_type = 147;
            }
            Route::AiliTrial => {
                entry.bid = 97006;
                entry.panel_type = 112;
                entry.remaining_seconds = 300;
            }
            Route::TreasureDial => {
                entry.bid = 97060;
                entry.panel_type = 106;
                entry.cli_type = 54;
                entry.remaining_seconds = 300;
            }
            Route::Exchange => {
                entry.bid = 997031;
                entry.panel_type = 167;
                entry.cli_type = 55;
                entry.remaining_seconds = 1000;
            }
            Route::Elite => {
                entry.bid = 93208;
                entry.panel_type = 149;
                entry.cli_type = 40;
                entry.remaining_seconds = 100;
            }
            _ => {}
        }
        entry.detail_route = route(&entry);
        if matches!(late, LateDetail::ShortAbsolute) {
            entry.ends_at = Some(1793621882);
        }
        let initial = super::super::clock(&session, &cancel).await.unwrap();
        let scope = crate::run_scope::RunScope::new(&session, &role(), i64::from(initial)).unwrap();
        scope
            .prepare(
                &session,
                &crate::run_scope::Constraints::role_day(),
                &cancel,
            )
            .await
            .unwrap();
        let catalog = super::super::Snapshot {
            role: role(),
            generation: 1,
            epoch: 0,
            server_time: initial,
            observed_at: String::new(),
            activities: vec![entry.clone()],
            cadence_by_bid: Default::default(),
            discovery: None,
            discovery_error: None,
            discovery_catalog: Default::default(),
            cadence_rows: vec![],
            cadence_time: initial,
            scope,
        };
        let result = query(
            &session,
            role(),
            1,
            entry,
            1793621877,
            u64::from(matches!(late, LateDetail::WrongCatalogEpoch)),
            &catalog,
            Channel::Gjx,
            &cancel,
        )
        .await;
        super::super::tests::set_publication_hook(None);
        session.close().await;
        (result, server.await.unwrap())
    }
    #[tokio::test]
    async fn details_send_only_the_native_read_and_reject_changed_epoch_or_wrong_reply() {
        let (result, commands) = wire_fixture(false, false, Route::General).await;
        assert_eq!(result.unwrap().rows.len(), 1);
        assert_eq!(commands, vec![1199, 16603]);
        for (invalidate, bad_bid) in [(true, false), (false, true)] {
            let (result, commands) = wire_fixture(invalidate, bad_bid, Route::General).await;
            assert!(result.is_err());
            assert_eq!(commands, vec![1199, 16603]);
        }
        let (result, commands) = wire_fixture(false, false, Route::BattlePass).await;
        assert_eq!(result.unwrap().rows.len(), 18);
        assert_eq!(commands, vec![1199, 29331]);
    }
    #[tokio::test]
    async fn aili_and_treasure_details_publish_native_progress_without_writes() {
        let (result, commands) = wire_fixture(false, false, Route::AiliTrial).await;
        assert_eq!(commands, vec![1199, 25400, 25401]);
        let snapshot = result.unwrap();
        assert_eq!(snapshot.route, Route::AiliTrial);
        assert_eq!(snapshot.finish, 1800);
        assert_eq!(snapshot.expires_at, Some(1793622177));
        let fields: BTreeMap<_, _> = snapshot.observations.iter()
            .map(|field| (field.label.as_str(), field.detail.as_str())).collect();
        assert_eq!(fields["通关层数"], "7");
        assert_eq!(fields["当前关卡"], "8");
        assert_eq!(fields["首领剩余生命"], "97.500%");
        assert_eq!(snapshot.rows.len(), 20);
        assert_eq!(
            snapshot.rows.iter().take(4).map(|row| (row.aim, row.status.as_str())).collect::<Vec<_>>(),
            [(1, "已领取"), (2, "可领取"), (3, "已领取"), (4, "未达成")],
        );
        assert_eq!(snapshot.rows[1].condition, "试炼彩星 1800 / 1000");
        assert_eq!((snapshot.rows[1].rewards[0].bid, snapshot.rows[1].rewards[0].num), (10403, 5));

        let (result, commands) = wire_fixture(false, false, Route::TreasureDial).await;
        assert_eq!(commands, vec![1199, 30801]);
        let snapshot = result.unwrap();
        assert_eq!(snapshot.route, Route::TreasureDial);
        assert_eq!(snapshot.expires_at, Some(1793622177));
        assert!(snapshot.observations.iter().any(|field| field.detail == "当前可免费抽取"));
        assert_eq!(
            snapshot.rows.iter().map(|row| (row.aim, row.status.as_str())).collect::<Vec<_>>(),
            [(1, "可领取"), (2, "已领取"), (3, "未达成")],
        );
        assert_eq!(snapshot.rows[2].condition, "累计抽取 10 / 30 次");
        assert_eq!((snapshot.rows[0].rewards[0].bid, snapshot.rows[0].rewards[0].num), (2001098, 300));
    }

    #[tokio::test]
    async fn aili_and_treasure_details_reject_invalidated_catalog() {
        let (result, commands) = wire_fixture(true, false, Route::AiliTrial).await;
        assert!(result.is_err());
        assert_eq!(commands, vec![1199, 25400]);
        let (result, commands) = wire_fixture(true, false, Route::TreasureDial).await;
        assert!(result.is_err());
        assert_eq!(commands, vec![1199, 30801]);
    }
    #[tokio::test]
    async fn permanent_gifts_read_without_a_fake_timer_and_closed_monday_never_requests_details() {
        for (selected, command) in [
            (Route::MythGift, 29391),
            (Route::FirstGift, 29396),
            (Route::HonorGift, 29398),
            (Route::GrowthGift, 27800),
            (Route::Monday, 10925),
        ] {
            let (result, commands) = wire_fixture(false, false, selected).await;
            let snapshot = result.unwrap();
            assert_eq!(snapshot.route, selected);
            assert_eq!(commands, vec![1199, command]);
            if selected == Route::Monday {
                assert!(snapshot.rows.is_empty());
                assert!(snapshot.observations[0].detail.contains("未开放"));
            }
        }
    }

    #[tokio::test]
    async fn detail_final_publication_rejects_queued_age_day_native_invalidation_and_role_change() {
        super::super::tests::set_publication_hook(Some(Box::new(|observation| {
            observation.age_for_test(Duration::from_secs(10));
        })));
        let (result, commands) = wire_fixture(false, false, Route::General).await;
        assert!(result.is_err());
        assert_eq!(commands, vec![1199, 16603]);
        for late in [
            LateDetail::Day,
            LateDetail::BadClock,
            LateDetail::ClockBack,
            LateDetail::Role,
        ] {
            let (result, commands) =
                wire_options(false, false, Route::General, late, Duration::ZERO).await;
            assert!(result.is_err());
            assert_eq!(commands, vec![1199, 16603]);
        }
        let (result, commands) = wire_options(
            false,
            false,
            Route::General,
            LateDetail::WrongCatalogEpoch,
            Duration::ZERO,
        )
        .await;
        assert!(result.is_err());
        assert_eq!(commands, vec![1199]);
    }

    #[tokio::test]
    async fn delayed_detail_relative_timer_is_not_rebased_and_explicit_expiry_stays_minimum() {
        let (result, commands) = wire_options(
            false,
            false,
            Route::Exchange,
            LateDetail::None,
            Duration::from_millis(1200),
        )
        .await;
        let value = result.unwrap();
        assert!(value.server_time >= 1793621878);
        assert_eq!(value.expires_at, Some(1793622477));
        assert!(value.expires_at.unwrap() < value.server_time + 600);
        assert_eq!(commands, vec![1199, 29363]);
        let (result, _) = wire_options(
            false,
            false,
            Route::Exchange,
            LateDetail::ShortAbsolute,
            Duration::ZERO,
        )
        .await;
        assert_eq!(result.unwrap().expires_at, Some(1793621882));
    }

    #[derive(Clone, Copy, Debug)]
    enum CatalogChange {
        Stable,
        RawRollback,
        Day,
        Rid,
        Server,
        Name,
        Epoch,
    }
    struct CatalogRun {
        result: Result<Snapshot, String>,
        commands: Vec<u16>,
        catalog_time: u32,
        raw_time: u32,
        exported: Value,
    }
    async fn retained_catalog_fixture(change: CatalogChange) -> CatalogRun {
        const NOW: u32 = 1793621877;
        fn frame(codec: &crate::codec::Codec, command: u16, value: &Value) -> Vec<u8> {
            crate::codec::frame(
                command,
                &crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0)
                    .unwrap(),
            )
            .unwrap()
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = crate::codec::Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let mut commands = vec![];
            let mut initialized = false;
            let mut signature = None;
            let mut index = 0;
            let mut controls = 0;
            let anchor = Instant::now();
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                let mut at = 0;
                let values = crate::codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut at,
                    0,
                )
                .unwrap();
                assert_eq!(at, bytes.len() - 2);
                if command == 1197 {
                    index += 1;
                    assert_eq!(values["idx"], index);
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                if crate::transport::needs_signature(command) {
                    let signed = signature.take().expect("signed retained-catalog read");
                    assert_eq!(
                        signed,
                        crate::transport::signing_fields(
                            command,
                            index,
                            signed["time"].as_u64().unwrap() as u32,
                        )
                    );
                } else {
                    assert!(
                        signature.is_none(),
                        "unsigned native query has no signature"
                    );
                }
                commands.push(command);
                let mut outgoing = vec![];
                if !initialized {
                    outgoing.extend(frame(
                        &codec,
                        10301,
                        &super::super::tests::role_value(&codec, 7),
                    ));
                    initialized = true;
                }
                let reply = match command {
                    1199 => {
                        assert_eq!(values, json!({}));
                        json!({"time":NOW+anchor.elapsed().as_secs() as u32})
                    }
                    16601 => {
                        assert_eq!(values, json!({}));
                        json!({"holiday_list":[{
                            "bid":7,"camp_id":1,"panel_type":16,"cli_type":15,
                            "title":"Fixture","title2":"","rule_str":"","time_str":"",
                            "reward_title":"","remain_sec":100,
                        }]})
                    }
                    16605 => {
                        assert_eq!(values, json!({"bid_list":[{"bid":7}]}));
                        json!({"status":[{"bid":7,"code":1,"end_time":NOW+100}]})
                    }
                    16602 => {
                        assert_eq!(values, json!({}));
                        outgoing.extend(frame(&codec, 1199, &json!({"time":NOW+1})));
                        json!({"holiday_list":[{"bid":7,"can_get_num":1}]})
                    }
                    10905 => {
                        assert_eq!(values, json!({}));
                        controls += 1;
                        match change {
                            CatalogChange::RawRollback => {
                                outgoing.extend(frame(
                                    &codec,
                                    1199,
                                    &json!({
                                        "time":if controls==1 {NOW+2}else{NOW+1},
                                    }),
                                ));
                            }
                            CatalogChange::Day => {
                                outgoing.extend(frame(&codec, 1199, &json!({"time":NOW+86400})));
                            }
                            CatalogChange::Rid | CatalogChange::Server | CatalogChange::Name => {
                                let mut data = super::super::tests::role_value(&codec, 7);
                                match change {
                                    CatalogChange::Rid => data["rid"] = json!(8),
                                    CatalogChange::Server => data["srv_id"] = json!("ns_301"),
                                    _ => data["name"] = json!("OtherFixture"),
                                }
                                outgoing.extend(frame(&codec, 10301, &data));
                            }
                            CatalogChange::Epoch => {
                                outgoing.extend(crate::codec::frame(16607, &[0]).unwrap());
                            }
                            CatalogChange::Stable => {}
                        }
                        json!({"world_lev":70})
                    }
                    16603 => {
                        assert!(matches!(change, CatalogChange::Stable));
                        assert_eq!(values, json!({"bid":7}));
                        json!({"bid":7,"cli_type":15,"remain_sec":100,"finish":1,
                            "aim_list":[{"aim":1,"aim_str":"Fixture","status":1,
                                "item_list":[{"bid":3,"num":50}],"aim_args":[]}]})
                    }
                    _ => panic!("unexpected retained-catalog command {command}"),
                };
                outgoing.extend(frame(&codec, command, &reply));
                stream.write_all(&outgoing).await.unwrap();
            }
            assert!(signature.is_none(), "no orphan retained-catalog signature");
            commands
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(
            address,
            Arc::new(crate::codec::Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        super::super::tests::set_catalog_hook(Some(Box::new(|scope| {
            scope.age_floor_for_test(Duration::from_millis(2200));
        })));
        let catalog = super::super::snapshot(&session, role(), 1, &cancel)
            .await
            .unwrap();
        super::super::tests::set_catalog_hook(None);
        let catalog_time = catalog.server_time;
        let raw_time = super::super::clock(&session, &cancel).await.unwrap();
        let exported = serde_json::to_value(&catalog).unwrap();
        assert_eq!(catalog_time, NOW + 2);
        assert_eq!(raw_time, NOW + 1);
        let cache = super::super::Cache::new(catalog);
        assert!(cache.current(1, &role(), 0));
        if matches!(change, CatalogChange::RawRollback) {
            super::super::request(
                &session,
                &crate::codec::Codec::new(crate::PROTOCOL).unwrap(),
                10905,
                json!({}),
                &cancel,
            )
            .await
            .unwrap();
            let mut bounds = crate::run_scope::Constraints::role_day();
            bounds.pin_catalog(cache.snapshot.epoch).unwrap();
            assert_eq!(
                super::super::publication_time(&session, &cache.snapshot.scope, &bounds, &cancel,)
                    .await
                    .unwrap(),
                NOW + 2
            );
            assert_eq!(
                super::super::clock(&session, &cancel).await.unwrap(),
                NOW + 2
            );
        }
        super::super::request(
            &session,
            &crate::codec::Codec::new(crate::PROTOCOL).unwrap(),
            10905,
            json!({}),
            &cancel,
        )
        .await
        .unwrap();
        let now = cache.server_now();
        let mut entry = cache.snapshot.activities[0].clone();
        entry.remaining_seconds = entry
            .remaining_seconds
            .saturating_sub(now - cache.snapshot.server_time);
        let result = query(
            &session,
            role(),
            1,
            entry,
            now,
            cache.snapshot.epoch,
            &cache.snapshot,
            Channel::Gjx,
            &cancel,
        )
        .await;
        session.close().await;
        CatalogRun {
            result,
            commands: server.await.unwrap(),
            catalog_time,
            raw_time,
            exported,
        }
    }
    #[tokio::test]
    async fn retained_catalog_scope_preserves_floor_phase_and_never_serializes_its_capability() {
        let run = retained_catalog_fixture(CatalogChange::Stable).await;
        let detail = run.result.unwrap();
        assert_eq!(run.raw_time + 1, run.catalog_time);
        assert_eq!(detail.server_time, run.catalog_time);
        assert_eq!(detail.expires_at, Some(1793621977));
        assert_eq!(detail.role, role());
        assert_eq!(detail.epoch, 0);
        assert_eq!(run.commands, vec![1199, 16601, 16605, 16602, 10905, 16603]);
        let keys: std::collections::BTreeSet<_> = run
            .exported
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            [
                "activities",
                "cadenceByBid",
                "epoch",
                "generation",
                "observedAt",
                "role",
                "serverTime",
            ]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
        );
    }
    #[tokio::test]
    async fn retained_catalog_scope_rejects_actual_raw_rollback_day_role_and_epoch_before_detail() {
        for change in [
            CatalogChange::RawRollback,
            CatalogChange::Day,
            CatalogChange::Rid,
            CatalogChange::Server,
            CatalogChange::Name,
            CatalogChange::Epoch,
        ] {
            let run = retained_catalog_fixture(change).await;
            assert!(run.result.is_err(), "{change:?}");
            let mut expected = vec![1199, 16601, 16605, 16602, 10905];
            if matches!(change, CatalogChange::RawRollback) {
                expected.push(10905);
            }
            assert_eq!(run.commands, expected, "{change:?}");
            assert_eq!(run.raw_time + 1, run.catalog_time);
        }
    }
    #[tokio::test]
    async fn elite_native_end_remains_minimum_at_publication_delay_equality_and_future() {
        for (late, delay, expected) in [
            (LateDetail::None, Duration::from_millis(1200), None),
            (LateDetail::EliteEqual, Duration::ZERO, None),
            (LateDetail::EliteFuture, Duration::ZERO, Some(1793621887)),
            (LateDetail::ShortAbsolute, Duration::ZERO, Some(1793621882)),
        ] {
            let (result, commands) = wire_options(false, false, Route::Elite, late, delay).await;
            assert_eq!(commands, vec![1199, 30300]);
            if let Some(expiry) = expected {
                let detail = result.unwrap();
                assert_eq!(detail.expires_at, Some(expiry));
                assert_eq!(detail.event.camp_id, 1);
                let fields: BTreeMap<_,_> = detail.observations.iter()
                    .map(|field| (field.label.as_str(), field.detail.as_str())).collect();
                assert_eq!(fields["累计招募次数"], "81");
                assert_eq!(fields["今日钻石招募次数"], "2");
                if matches!(late, LateDetail::ShortAbsolute) {
                    assert_ne!(fields["星願夥伴"], "未选择");
                    assert_eq!(fields["免费招募"], "冷却中");
                } else {
                    assert_eq!(fields["星願夥伴"], "未选择");
                    assert_eq!(fields["免费招募"], "可用；待选择星願夥伴");
                }
                assert!(detail.rows.is_empty());
            } else {
                assert!(result.is_err());
            }
        }
    }
}
