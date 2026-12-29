//! Explicit, read-only status and investigation of a bound caretaker role.
use super::{Context, LoginService, Operation, Role, Session};
use crate::{
    codec::Codec,
    economic_resources::complete_native_packet,
    free_rewards::dispatch_claim_native::{Order, State},
    transport::{Effect, Packet, RequestSpec},
};
use chrono::{DateTime, FixedOffset, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, time::Duration};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LegacyCareKind {
    Daily,
    Maintenance,
    Goldtouch,
    Gem,
    Interstellar,
    Labyrinth,
}

impl LegacyCareKind {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Maintenance => "maintenance",
            Self::Goldtouch => "goldtouch",
            Self::Gem => "gem",
            Self::Interstellar => "interstellar",
            Self::Labyrinth => "labyrinth",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyCareRead {
    pub(crate) server_day: i64,
    pub(crate) at: i64,
    pub(crate) resolved: Vec<&'static str>,
    pub(crate) release: bool,
    pub(crate) detail: String,
    pub(crate) queries: Vec<Value>,
}

fn day(now: i64) -> Result<i64, String> {
    crate::spending::server_day(now).map_err(|error| error.to_string())
}

fn same_daily_day(row: &Value, now: i64) -> Result<bool, String> {
    let offset = FixedOffset::east_opt(28800).ok_or("服务日时区不可用")?;
    let at = DateTime::<Utc>::from_timestamp(now, 0).ok_or("服务日时间不可用")?;
    let date = at.with_timezone(&offset).format("%Y-%m-%d").to_string();
    Ok(row["daily_day"] == date)
}

fn daily_reward_claimed(command: u16, value: &Value) -> Result<bool, String> {
    match (command, value["status"].as_u64()) {
        (14100 | 21008, Some(0)) => Ok(false),
        (14100, Some(1 | 2)) | (21008, Some(1)) => Ok(true),
        _ => Err("签到或每日礼包状态无效".into()),
    }
}

fn matching_assignment(row: &Value, response: &Value, now: i64) -> Result<Option<Order>, String> {
    let list = State::parse(response.clone())?;
    let Some(pending) = row
        .pointer("/maintenance_evidence/phases")
        .and_then(Value::as_array)
        .and_then(|phases| phases.last())
        .and_then(|phase| phase.get("pendingDispatch"))
    else {
        return Ok(None);
    };
    let (Some(id), Some(bid), Some(partners), Some(at)) = (
        pending.pointer("/target/order_id").and_then(Value::as_u64),
        pending.pointer("/target/order_bid").and_then(Value::as_u64),
        pending["partners"].as_array(),
        pending["at"].as_i64(),
    ) else {
        return Ok(None);
    };
    if partners.is_empty() || at > now || day(at).ok() != Some(day(now)?) || now - at > 86400 {
        return Ok(None);
    }
    let Some(mut partners) = partners
        .iter()
        .map(Value::as_u64)
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    partners.sort_unstable();
    Ok(list.order_list.into_iter().find(|order| {
        u64::from(order.order_id) == id
            && u64::from(order.order_bid) == bid
            && matches!(order.status, 2 | 3)
            && i64::from(order.end_time) > at
            && order
                .assign_ids
                .iter()
                .map(|value| u64::from(value.partner_id))
                .eq(partners.iter().copied())
    }))
}

enum Read {
    Sign,
    DailyGift,
    Assets,
    Dispatch,
    IdlePool,
    Goldtouch,
    Interstellar,
    Labyrinth,
    Gem,
    GemOwner(u32, u32),
}

impl Read {
    fn request(&self) -> (u16, u16, Value) {
        let command = match self {
            Self::Sign => 14100,
            Self::DailyGift => 21008,
            Self::Assets => return (10300, 10302, json!({})),
            Self::Dispatch => 23800,
            Self::IdlePool => 13017,
            Self::Goldtouch => 23606,
            Self::Interstellar => 28603,
            Self::Labyrinth => 20600,
            Self::Gem => 30704,
            Self::GemOwner(page, hole) => {
                return (30706, 30706, json!({"page_id": page, "hole_id": hole}))
            }
        };
        (command, command, json!({}))
    }
}

enum Purpose {
    Status,
    Reconcile { row: Value, source: Option<PathBuf> },
}

fn status_time(at: i64) -> Result<String, String> {
    let offset = FixedOffset::east_opt(28800).ok_or("服务日时区不可用")?;
    let date = DateTime::<Utc>::from_timestamp(at, 0).ok_or("状态时间无效")?;
    Ok(date
        .with_timezone(&offset)
        .format("%m-%d %H:%M")
        .to_string())
}

fn dispatch_status(assets: &Value, orders: Value, pool: Value, now: i64) -> Result<String, String> {
    let (Some(energy), Some(capacity)) = (assets["energy"].as_u64(), assets["energy_max"].as_u64())
    else {
        return Err("未读到当前派遣情报".into());
    };
    if !crate::login::gateway::valid_assets(assets) || capacity == 0 || energy > capacity {
        return Err("当前派遣情报或容量无效".into());
    }
    let state = State::parse(orders)?;
    let pending = crate::legacy_idle::Pool::parse(pool)?
        .rewards()?
        .get(&7)
        .copied()
        .unwrap_or(0);
    let running = state.order_list.iter().filter(|order| order.status == 2);
    let next = running
        .clone()
        .map(|order| i64::from(order.end_time))
        .filter(|&at| at > now)
        .min()
        .map(status_time)
        .transpose()?
        .unwrap_or_else(|| "无".into());
    Ok(format!(
        "当前情报 {energy}/{capacity}，挂机待领情报 {pending}；派遣进行中 {} 单、可领取 {} 单，最早预计完成 {next}",
        running.count(),
        state.finished().len(),
    ))
}

struct Investigation<'a> {
    service: &'a LoginService,
    operation: &'a Operation,
    session: &'a Session,
    context: &'a Context,
    role: &'a Role,
    codec: &'static Codec,
    server_day: i64,
}

impl Investigation<'_> {
    fn current(&self) -> Result<(), String> {
        self.service.active(self.operation)?;
        if !self.session.is_connected() || self.context.role_lease.is_none() {
            return Err("核查连接或角色已变化".into());
        }
        let original = self
            .context
            .account_guard
            .as_ref()
            .ok_or("核查需要原保存账号")?;
        original
            .require_original(&self.context.account, self.context.channel.id(), self.role)
            .and_then(|_| original.recheck())
            .map_err(|error| error.to_string())
    }

    fn confirm_role(&self, packet: &Packet) -> Result<(), String> {
        let value =
            complete_native_packet(self.codec, packet).map_err(|error| error.to_string())?;
        if packet.command != 10301
            || value["rid"] != self.role.rid
            || value["srv_id"] != self.role.server_id
            || value["name"] != self.role.name
        {
            return Err("当前连接不属于原核查角色".into());
        }
        Ok(())
    }

    async fn checkpoint(&self) -> Result<i64, String> {
        self.current()?;
        let clock = self
            .session
            .observe_clock(&self.operation.cancel)
            .await
            .map_err(|error| error.to_string())?;
        let role = self.session.latest_role().await.ok_or("原核查角色未确认")?;
        self.confirm_role(&role)?;
        let now = clock
            .server_time(self.session)
            .map_err(|error| error.to_string())?;
        if day(now)? != self.server_day {
            return Err("核查已跨服务日，未应用结果".into());
        }
        self.current()?;
        Ok(now)
    }

    async fn final_checkpoint(&self) -> Result<i64, String> {
        self.current()?;
        let packet = self.native(1199, 1199, &json!({})).await?;
        let time = complete_native_packet(self.codec, &packet)
            .map_err(|error| error.to_string())?["time"]
            .as_i64()
            .ok_or("未取得确认核查用的服务器时间")?;
        if day(time)? != self.server_day {
            return Err("核查已跨服务日，未应用结果".into());
        }
        self.checkpoint().await
    }

    async fn native(&self, command: u16, expected: u16, values: &Value) -> Result<Packet, String> {
        self.session
            .request(
                self.codec,
                RequestSpec {
                    command,
                    expected,
                    effect: Effect::ReadOnly,
                    timeout: Duration::from_secs(8),
                },
                values,
                &self.operation.cancel,
            )
            .await
            .map_err(|error| error.to_string())
    }

    async fn observe(&self, read: Read) -> Result<(u64, i64, Value), String> {
        self.checkpoint().await?;
        let (command, expected, values) = read.request();
        let packet = self.native(command, expected, &values).await?;
        let data =
            complete_native_packet(self.codec, &packet).map_err(|error| error.to_string())?;
        Ok((packet.sequence, self.checkpoint().await?, data.clone()))
    }

    async fn query(&self, read: Read, result: &mut LegacyCareRead) -> Result<Value, String> {
        let command = read.request().0;
        let (sequence, at, data) = self.observe(read).await?;
        result.at = at;
        result
            .queries
            .push(json!({"command": command, "sequence": sequence, "reply": data}));
        Ok(data)
    }

    async fn inspect(&self, kind: LegacyCareKind) -> Result<String, String> {
        match kind {
            LegacyCareKind::Daily => Err("日常状态请查看日常记录".into()),
            LegacyCareKind::Maintenance => {
                let (_, _, assets) = self.observe(Read::Assets).await?;
                let (_, _, orders) = self.observe(Read::Dispatch).await?;
                let (_, now, pool) = self.observe(Read::IdlePool).await?;
                dispatch_status(&assets, orders, pool, now)
            }
            LegacyCareKind::Goldtouch => {
                let (_, _, reply) = self.observe(Read::Goldtouch).await?;
                let (used, maximum) = crate::free_rewards::free_point_usage(reply)?;
                Ok(format!("当前免费点金已用 {used}/{maximum}"))
            }
            LegacyCareKind::Gem => {
                let (_, _, reply) = self.observe(Read::Gem).await?;
                crate::gemrealm::state(&reply)?;
                let (page, hole) = crate::gemrealm::owned(&reply)?;
                let left = crate::gemrealm::available(&reply)?;
                let occupancy = if (page, hole) == (0, 0) {
                    "当前无占领".into()
                } else {
                    let (_, now, owner) = self.observe(Read::GemOwner(page, hole)).await?;
                    crate::gemrealm::target(&owner)?;
                    if crate::gemrealm::location(&owner, false)? != (page, hole) {
                        return Err("当前坑位与查询目标不符".into());
                    }
                    let end = i64::from(crate::gemrealm::n(&reply, "end_time")?);
                    if owner["rid"] != self.role.rid || owner["name"] != self.role.name {
                        "最新查询未确认原坑位归属".into()
                    } else if end <= now {
                        "原坑位占领时间已到".into()
                    } else {
                        let tier = match hole {
                            1 => "高级",
                            2..=4 => "中级",
                            _ => "低级",
                        };
                        format!(
                            "当前占领{tier}坑位（第 {page} 页第 {hole} 位），{} 到期",
                            status_time(end)?
                        )
                    }
                };
                Ok(format!("{occupancy}；当前剩余抢夺次数 {left}"))
            }
            LegacyCareKind::Interstellar => {
                let (_, _, reply) = self.observe(Read::Interstellar).await?;
                let map = crate::interstellar::MapState::parse(reply)?;
                if map.floor == 0 {
                    return Ok("当前尚未进入地图".into());
                }
                let award = if map.claimed {
                    "已领取"
                } else if map.can_reward {
                    "可领取"
                } else {
                    "暂不可领取"
                };
                Ok(format!(
                    "当前第 {} 层，第 {} 行第 {} 格；通关奖励{award}",
                    map.floor, map.line, map.index
                ))
            }
            LegacyCareKind::Labyrinth => {
                let (_, now, reply) = self.observe(Read::Labyrinth).await?;
                let base = crate::labyrinth::Base::parse(reply)?;
                if !base.open(now) {
                    return Ok("当前不在迷宫开放期".into());
                }
                if base.floor == 0 {
                    return Ok("当前尚未进入迷宫".into());
                }
                let cleared = if base.all {
                    "已清理"
                } else {
                    "尚未清完"
                };
                Ok(format!(
                    "当前第 {} 层，已通过 {} 层；当前层{cleared}",
                    base.floor, base.pass
                ))
            }
        }
    }
}

impl LoginService {
    pub(crate) async fn inspect_current_care(
        &self,
        generation: u64,
        kind: LegacyCareKind,
    ) -> Result<String, String> {
        if kind == LegacyCareKind::Daily {
            return Err("日常状态请查看日常记录".into());
        }
        self.read_bound_care(generation, kind, Purpose::Status)
            .await
            .map(|result| result.detail)
    }

    pub(crate) async fn investigate_legacy_care(
        &self,
        generation: u64,
        kind: LegacyCareKind,
        row: Value,
        source: Option<PathBuf>,
    ) -> Result<LegacyCareRead, String> {
        self.read_bound_care(generation, kind, Purpose::Reconcile { row, source })
            .await
    }

    async fn read_bound_care(
        &self,
        generation: u64,
        kind: LegacyCareKind,
        purpose: Purpose,
    ) -> Result<LegacyCareRead, String> {
        let operation = self.begin()?;
        let result = async {
            let held = self.context.lock().await;
            let context = held
                .as_ref()
                .filter(|context| context.generation == generation)
                .ok_or("核查连接已变化")?;
            let role = context.selected.as_ref().ok_or("核查角色缺失")?;
            let session = context.session.as_ref().ok_or("核查连接缺失")?;
            let guard = context.account_guard.as_ref().ok_or("核查需要原保存账号")?;
            guard
                .require_original(&context.account, context.channel.id(), role)
                .and_then(|_| guard.recheck())
                .map_err(|error| error.to_string())?;
            self.active(&operation)?;
            super::super::legacy_process::ensure_absent()?;
            self.check_policy_for(&operation, Some(guard)).await?;
            self.license
                .lock()
                .await
                .check(&context.account, role, Utc::now().timestamp())
                .map_err(|error| error.to_string())?;
            let clock = session
                .observe_clock(&operation.cancel)
                .await
                .map_err(|error| error.to_string())?;
            let now = clock
                .server_time(session)
                .map_err(|error| error.to_string())?;
            let reader = Investigation {
                service: self,
                operation: &operation,
                session,
                context,
                role,
                codec: Codec::bundled().map_err(|error| error.to_string())?,
                server_day: day(now)?,
            };
            // Demand a fresh role reply under this operation before any gameplay-state read.
            reader.current()?;
            let native_role = reader.native(10300, 10301, &json!({})).await?;
            reader.confirm_role(&native_role)?;
            let mut result = LegacyCareRead {
                server_day: reader.server_day,
                at: reader.checkpoint().await?,
                resolved: Vec::new(),
                release: false,
                detail: String::new(),
                queries: Vec::new(),
            };
            self.phase("runningTask");
            let Purpose::Reconcile { row, source } = purpose else {
                result.detail = reader.inspect(kind).await?;
                result.at = reader.final_checkpoint().await?;
                super::super::legacy_process::ensure_absent()?;
                return Ok(result);
            };
            result.detail = match kind {
                LegacyCareKind::Daily => {
                    let same_day = same_daily_day(&row, result.at)?;
                    for (key, read, command) in [
                        ("dailygift", Read::DailyGift, 21008),
                        ("sign", Read::Sign, 14100),
                    ] {
                        if row["daily_blocked"].get(key).is_some() {
                            let value = reader.query(read, &mut result).await?;
                            if daily_reward_claimed(command, &value)? && same_day {
                                result.resolved.push(key);
                            }
                        }
                    }
                    if result.resolved.is_empty() {
                        "未取得同日已完成证据，保留日常待核实记录".into()
                    } else {
                        let titles: Vec<_> = result
                            .resolved
                            .iter()
                            .map(|key| {
                                if *key == "sign" {
                                    "签到"
                                } else {
                                    "每日礼包"
                                }
                            })
                            .collect();
                        format!("已确认同日领取：{}", titles.join("、"))
                    }
                }
                LegacyCareKind::Maintenance => {
                    let first = reader.query(Read::Dispatch, &mut result).await?;
                    let order = matching_assignment(&row, &first, result.at)?;
                    let idle_clear = || {
                        source.as_deref().is_some_and(|source| {
                            crate::legacy_idle::preflight(source, role.rid, &role.server_id).is_ok()
                        })
                    };
                    if let Some(order) = order.filter(|_| idle_clear()) {
                        let second = reader.query(Read::Dispatch, &mut result).await?;
                        result.release = matching_assignment(&row, &second, result.at)?
                            == Some(order)
                            && idle_clear();
                    }
                    if result.release {
                        "已确认原派单与伙伴归属，可恢复后续派遣".into()
                    } else {
                        "已查询订单，缺少匹配的原派单证据或原领取尚待核实，保留暂停".into()
                    }
                }
                LegacyCareKind::Goldtouch => {
                    let reply = reader.query(Read::Goldtouch, &mut result).await?;
                    let (used, maximum) = crate::free_rewards::free_point_usage(reply)?;
                    format!("免费点金已用 {used}/{maximum}；原操作未确认，保留暂停")
                }
                LegacyCareKind::Interstellar | LegacyCareKind::Labyrinth => {
                    reader
                        .query(
                            if kind == LegacyCareKind::Interstellar {
                                Read::Interstellar
                            } else {
                                Read::Labyrinth
                            },
                            &mut result,
                        )
                        .await?;
                    "已查询当前探索进度，原战斗或领奖记录仍待核实".into()
                }
                LegacyCareKind::Gem => {
                    let reply = reader.query(Read::Gem, &mut result).await?;
                    crate::gemrealm::state(&reply)?;
                    let (page, hole) = crate::gemrealm::owned(&reply)?;
                    if (page, hole) == (0, 0) {
                        "当前无占领，原退坑或抢占结果仍待核实".into()
                    } else {
                        let owner = reader
                            .query(Read::GemOwner(page, hole), &mut result)
                            .await?;
                        crate::gemrealm::target(&owner)?;
                        if crate::gemrealm::location(&owner, false)? != (page, hole) {
                            return Err("当前坑位与查询目标不符".into());
                        }
                        if owner["rid"] == role.rid && owner["name"] == role.name {
                            "当前坑位仍归本号，原次数或奖励仍待核实".into()
                        } else {
                            "当前坑位归属不符，保留暂停".into()
                        }
                    }
                }
            };
            result.at = reader.final_checkpoint().await?;
            super::super::legacy_process::ensure_absent()?;
            Ok(result)
        }
        .await;
        self.finish(&operation);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_maintenance_status_uses_live_intel_pool_and_future_orders() {
        let now = DateTime::parse_from_rfc3339("2026-11-24T18:00:00+08:00")
            .unwrap()
            .timestamp();
        let assets = json!({"lev":45,"coin":0,"activity":0,"energy":42,"energy_max":2500});
        let orders = json!({"free_times":1,"coin_times":0,"order_list":[
            {"order_id":1,"order_bid":501,"status":2,"end_time":now - 5,"assign_ids":[{"partner_id":4}]},
            {"order_id":2,"order_bid":501,"status":2,"end_time":now + 600,"assign_ids":[{"partner_id":5}]},
            {"order_id":3,"order_bid":501,"status":3,"end_time":now - 1,"assign_ids":[{"partner_id":6}]}
        ]});
        let pool = json!({"hook_time":10,"list":[{"bid":7,"num":14},{"bid":1,"num":300}]});
        let status = dispatch_status(&assets, orders.clone(), pool.clone(), now).unwrap();
        assert!(status.contains("当前情报 42/2500，挂机待领情报 14"));
        assert!(status.contains("派遣进行中 2 单、可领取 1 单，最早预计完成 11-24 18:10"));
        let mut invalid = assets;
        invalid["energy_max"] = json!(0);
        assert!(dispatch_status(&invalid, orders, pool, now).is_err());
    }

    #[test]
    fn daily_reward_states_are_confirmed_only_for_the_original_service_day() {
        let midnight = DateTime::parse_from_rfc3339("2026-11-23T00:00:00+08:00")
            .unwrap()
            .timestamp();
        let row = json!({"daily_day": "2026-11-23"});
        assert!(same_daily_day(&row, midnight).unwrap());
        assert!(!same_daily_day(&row, midnight - 1).unwrap());
        for (command, status, expected) in [
            (14100, 1, true),
            (14100, 2, true),
            (14100, 0, false),
            (21008, 1, true),
            (21008, 0, false),
        ] {
            assert_eq!(
                daily_reward_claimed(command, &json!({"status": status})),
                Ok(expected)
            );
        }
        assert!(daily_reward_claimed(21008, &json!({"status": 2})).is_err());
        assert!(daily_reward_claimed(14100, &json!({"status": true})).is_err());
    }

    #[test]
    fn dispatch_requires_original_day_order_and_exact_assignment() {
        let now = DateTime::parse_from_rfc3339("2026-11-23T11:00:00+08:00")
            .unwrap()
            .timestamp();
        let row = json!({"maintenance_evidence": {"phases": [{"pendingDispatch": {
            "target": {"order_id": 37, "order_bid": 501}, "partners": [9, 7], "at": now - 5
        }}]}});
        let response = json!({"free_times": 1, "coin_times": 2, "order_list": [
            {"order_id": 37, "order_bid": 501, "status": 2, "end_time": now + 1,
             "assign_ids": [{"partner_id": 7}, {"partner_id": 9}]}
        ]});
        assert!(matching_assignment(&row, &response, now).unwrap().is_some());
        assert!(matching_assignment(&row, &response, now + 86400)
            .unwrap()
            .is_none());
        let mut changed = response.clone();
        changed["order_list"][0]["order_bid"] = json!(502);
        assert!(matching_assignment(&row, &changed, now).unwrap().is_none());
        let mut changed = response;
        changed["order_list"][0]["assign_ids"][0]["partner_id"] = json!(8);
        assert!(matching_assignment(&row, &changed, now).unwrap().is_none());
    }
}
