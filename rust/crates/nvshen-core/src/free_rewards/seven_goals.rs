use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    login::gateway::Role,
    receipts::FreeAction,
    run_scope::{Constraints, RunScope},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Deserialize)]
struct Rules {
    schema: u8,
    periods: BTreeMap<u8, Period>,
}
#[derive(Deserialize)]
struct Period {
    name: String,
    tasks: Vec<u32>,
    charges: BTreeMap<u32, u32>,
    levels: Vec<u16>,
}
fn rules() -> Result<&'static Rules, String> {
    static RULES: OnceLock<Result<Rules, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let rules: Rules =
                serde_json::from_str(include_str!("../../../../data/seven-goal-rules.json"))
                    .map_err(|_| "征戰日誌/魔盒秘密公开规则不可用")?;
            if rules.schema != 1
                || rules.periods.is_empty()
                || rules.periods.iter().any(|(period, row)| {
                    *period == 0
                        || row.name.is_empty()
                        || row.tasks.is_empty()
                        || row.levels.is_empty()
                        || row.levels.len() > usize::from(u16::MAX)
                        || row.tasks[0] == 0
                        || row.tasks.windows(2).any(|pair| pair[0] >= pair[1])
                        || row.charges.iter().any(|(id, target)| {
                            *target == 0 || row.tasks.binary_search(id).is_err()
                        })
                        || row.levels.iter().copied().ne(1..=row.levels.len() as u16)
                })
            {
                return Err("征戰日誌/魔盒秘密周期或奖励身份配置无效".into());
            }
            Ok(rules)
        })
        .as_ref()
        .map_err(Clone::clone)
}
pub(crate) fn valid_task_id(period: u8, id: u32) -> bool {
    rules().is_ok_and(|rules| {
        rules
            .periods
            .get(&period)
            .is_some_and(|row| row.tasks.binary_search(&id).is_ok())
    })
}
pub(crate) fn valid_level_id(period: u8, id: u16) -> bool {
    rules().is_ok_and(|rules| {
        rules
            .periods
            .get(&period)
            .is_some_and(|row| row.levels.binary_search(&id).is_ok())
    })
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Row {
    id: u32,
    finish: u8,
    target_val: u32,
    value: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Base {
    period: u8,
    cur_day: u32,
    end_time: u32,
    lev: u32,
    exp: u32,
    list: Vec<Row>,
}
impl Base {
    fn parse(value: Value) -> Result<Self, String> {
        let base: Self =
            serde_json::from_value(value).map_err(|_| "征戰日誌/魔盒秘密任务状态不完整")?;
        base.rows()?;
        Ok(base)
    }
    fn rows(&self) -> Result<BTreeMap<u32, &Row>, String> {
        let mut rows = BTreeMap::new();
        for row in &self.list {
            if row.id == 0 || row.finish > 2 || rows.insert(row.id, row).is_some() {
                return Err("征戰日誌/魔盒秘密任务身份重复或状态无效".into());
            }
        }
        Ok(rows)
    }
    fn same_period(&self, other: &Self) -> Result<(), String> {
        if self.period != other.period
            || self.cur_day != other.cur_day
            || self.end_time != other.end_time
        {
            return Err("征戰日誌/魔盒秘密周期、天数或结束时间变化，未继续".into());
        }
        Ok(())
    }
    fn task_ready(&self, period: &Period) -> Result<Vec<u32>, String> {
        self.list
            .iter()
            .filter(|row| row.finish == 1)
            .map(|row| {
                if period.tasks.binary_search(&row.id).is_err()
                    || row.target_val == 0
                    || row.value < row.target_val
                    || period
                        .charges
                        .get(&row.id)
                        .is_some_and(|target| *target != row.target_val)
                {
                    return Err("征戰日誌/魔盒秘密可领任务身份或达标进度未确认，未领取".into());
                }
                Ok(row.id)
            })
            .collect::<Result<BTreeSet<_>, _>>()
            .map(|rows| rows.into_iter().collect())
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct LevelState {
    lev: u32,
    reward_list: Vec<ClaimedLevel>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ClaimedLevel {
    id: u16,
}
impl LevelState {
    fn parse(value: Value) -> Result<Self, String> {
        let state: Self =
            serde_json::from_value(value).map_err(|_| "征戰日誌/魔盒秘密等级已领列表不完整")?;
        state.claimed()?;
        Ok(state)
    }
    fn claimed(&self) -> Result<BTreeSet<u16>, String> {
        let mut ids = BTreeSet::new();
        for row in &self.reward_list {
            if row.id == 0 || u32::from(row.id) > self.lev || !ids.insert(row.id) {
                return Err("征戰日誌/魔盒秘密已领等级重复或超出当前等级".into());
            }
        }
        Ok(ids)
    }
    fn ready(&self, base: &Base, period: &Period) -> Result<Vec<u32>, String> {
        let claimed = self.claimed()?;
        if self.lev != base.lev
            || claimed
                .iter()
                .any(|id| period.levels.binary_search(id).is_err())
        {
            return Err("征戰日誌/魔盒秘密等级或已领奖励身份未确认".into());
        }
        Ok(period
            .levels
            .iter()
            .filter(|id| u32::from(**id) <= self.lev && !claimed.contains(*id))
            .map(|id| u32::from(*id))
            .collect())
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
    #[serde(rename = "int_args")]
    _int_args: Vec<IntArg>,
    #[serde(rename = "ext_args")]
    _ext_args: Vec<ExtArg>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IntArg {
    #[serde(rename = "val")]
    _value: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtArg {
    #[serde(rename = "type")]
    _kind: u8,
    #[serde(rename = "val")]
    _value: u32,
    #[serde(rename = "str")]
    _text: String,
}
fn advertised(value: Value) -> Result<(bool, Value), String> {
    let icons: Icons =
        serde_json::from_value(value).map_err(|_| "征戰日誌/魔盒秘密活动入口列表不完整")?;
    let mut seen = BTreeSet::new();
    let mut statuses = BTreeMap::from([(602, 0), (603, 0)]);
    for icon in icons.act_list {
        if !seen.insert(icon.id) {
            return Err("征戰日誌/魔盒秘密活动入口重复".into());
        }
        if let Some(status) = statuses.get_mut(&icon.id) {
            *status = icon.status;
        }
    }
    Ok((
        statuses.values().any(|status| *status != 0),
        json!(statuses),
    ))
}
#[derive(Debug, PartialEq, Eq)]
enum Acknowledgment {
    Accepted,
    Rejected(String),
}
fn acknowledgment(value: Value, levels: bool) -> Result<Acknowledgment, String> {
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
    let (code, message) = if levels {
        let ack: LevelAck =
            serde_json::from_value(value).map_err(|_| "等级奖励应答结构未确认，未重发")?;
        (ack.flag, ack.msg)
    } else {
        let ack: TaskAck =
            serde_json::from_value(value).map_err(|_| "任务奖励应答结构未确认，未重发")?;
        (ack.code, ack.msg)
    };
    match code {
        1 => Ok(Acknowledgment::Accepted),
        0 => Ok(Acknowledgment::Rejected(message)),
        _ => Err(format!(
            "征戰日誌/魔盒秘密奖励应答未确认，未重发：{message}"
        )),
    }
}
fn protect_selected(
    old: &Base,
    old_levels: Option<&LevelState>,
    fresh: &Base,
    fresh_levels: Option<&LevelState>,
    period: &Period,
    id: u32,
    confirmed: &BTreeSet<u32>,
) -> Result<(), String> {
    old.same_period(fresh)?;
    if let Some(levels) = old_levels {
        let next = fresh_levels.ok_or("征戰日誌/魔盒秘密等级状态缺失")?;
        if levels.lev != next.lev
            || levels.claimed()? != next.claimed()?
            || old.lev != fresh.lev
            || !next.ready(fresh, period)?.contains(&id)
        {
            return Err("征戰日誌/魔盒秘密原定等级或已领列表变化，未发送".into());
        }
    } else {
        if fresh_levels.is_some() {
            return Err("征戰日誌/魔盒秘密奖励分支变化".into());
        }
        let old_rows = old.rows()?;
        let rows = fresh.rows()?;
        let selected = old_rows.get(&id).ok_or("征戰日誌/魔盒秘密原定任务缺失")?;
        let next = rows.get(&id).ok_or("征戰日誌/魔盒秘密原定任务已消失")?;
        if !fresh.task_ready(period)?.contains(&id)
            || selected.finish != 1
            || next.target_val != selected.target_val
            || next.value < selected.value
            || old_rows.iter().any(|(id, row)| {
                rows.get(id)
                    .is_none_or(|next| row.finish == 2 && next.finish != 2)
            })
            || confirmed
                .iter()
                .any(|id| rows.get(id).is_none_or(|row| row.finish != 2))
        {
            return Err("征戰日誌/魔盒秘密原定任务或已确认进度变化，未发送".into());
        }
    }
    Ok(())
}
impl Engine<'_> {
    async fn seven_snapshot(
        &self,
        scope: &RunScope,
        constraints: &Constraints,
        levels: bool,
    ) -> Result<(Base, Option<LevelState>), String> {
        let base = Base::parse(self.basic_read(scope, constraints, 13604).await?)?;
        let state = if levels {
            Some(LevelState::parse(
                self.basic_read(scope, constraints, 13607).await?,
            )?)
        } else {
            None
        };
        Ok((base, state))
    }
    pub async fn seven_goals(
        &self,
        dry: bool,
        maximum: u8,
        levels: bool,
        role: &Role,
    ) -> ResultSummary {
        let task = if levels { "7goallev" } else { "7goal" };
        let command = if levels { 13608 } else { 13606 };
        let mut result = ResultSummary::new(task);
        let work=async {
            if maximum>50 {return Err("征戰日誌/魔盒秘密每轮领取上限必须为0至50".into());}
            let preview=dry || maximum==0;
            if !preview {self.journal.ensure_clear_with_approval(self.identity,task,self.full_approval)?;}
            let (scope,base_constraints)=self.basic_scope(role).await?;
            let mut constraints=Constraints::role_day();
            let (mut base,mut level_state)=self.seven_snapshot(&scope,&base_constraints,levels).await?;
            let mut checked=self.basic_guard(&scope,&base_constraints).await?;
            result.evidence.push(json!({"command":13604,"reply":base,"levelCommand":if levels{Some(13607)}else{None},
                "levelState":level_state,"maxClaim":maximum}));
            let Some(period)=rules()?.periods.get(&base.period) else {
                let (open,icons)=advertised(self.basic_read(&scope,&base_constraints,10924).await?)?;
                self.basic_guard(&scope,&base_constraints).await?;
                result.evidence.push(json!({"command":10924,"activityIcons":icons,"availability":if open{"advertised"}else{"not-advertised"}}));
                if open {return Err("征戰日誌/魔盒秘密周期配置缺失，未当作无可领".into());}
                result.kind=Kind::Skipped;
                result.detail=format!("征戰日誌/魔盒秘密当前无开放入口；未尝试领取（周期 {}）",base.period);
                return Ok::<(),String>(());
            };
            let name=format!("{}{}",period.name,if levels{"等級獎勵"}else{"任務"});
            let mut due=if let Some(state)=&level_state {state.ready(&base,period)?}else{base.task_ready(period)?};
            result.remaining_rewards=due.len();
            result.observations.push(Observation{label:name.clone(),
                state:if due.is_empty(){ObservationState::Info}else{ObservationState::Ready},
                detail:format!("周期 {}，第 {} 天，等级 {}，可领 {} 项",base.period,base.cur_day,base.lev,due.len())});
            if !due.is_empty() && i64::from(base.end_time)<=checked.server_time() {
                result.kind=Kind::Skipped;
                result.detail=format!("{name}活动已结束，未领取");
                result.observations[0].state=ObservationState::Pending;
                return Ok(());
            }
            if preview {
                result.kind=Kind::Queried;
                result.detail=format!("{name}可领 {} 项；仅查询",due.len());
                result.evidence.push(json!({"remainingReady":due}));
                return Ok(());
            }
            if !due.is_empty() {
                constraints.bound_absolute_expiry(base.end_time)?;
                checked=self.basic_guard(&scope,&constraints).await?;
            }
            let mut confirmed=BTreeSet::new();
            while let Some(&id)=due.first().filter(|_|result.done<usize::from(maximum)) {
                if confirmed.contains(&id) {return Err("已确认奖励再次显示可领，未重复发送".into());}
                let now=checked.server_time();
                if i64::from(base.end_time)<=now {return Err("征戰日誌/魔盒秘密活动已结束，未领取剩余奖励".into());}
                self.check()?;
                let action=if levels {FreeAction::SevenGoalLevel(base.period,u16::try_from(id).map_err(|_|"等级奖励编号超出协议范围")?)}
                    else {FreeAction::SevenGoalTask(base.period,id)};
                let cycle=if levels {format!("period-{}-ends-{}",base.period,base.end_time)}
                    else {format!("period-{}-day-{}-ends-{}",base.period,base.cur_day,base.end_time)};
                let before=json!({"base":base,"levels":level_state,"selectedId":id,"remainingReady":due});
                #[cfg(test)]
                let mode=if levels {super::drama::guarded_fixture::Mode::SevenLevel}else{super::drama::guarded_fixture::Mode::SevenTask};
                #[cfg(test)]
                super::drama::guarded_fixture::durable_boundary(mode,false);
                let mut permit=self.journal.reserve(self.identity,action,&cycle,now,&before)?;
                #[cfg(test)]
                super::drama::guarded_fixture::durable_boundary(mode,true);
                permit.prepare_send(now)?;
                let preflight=async {
                    let (protected,protected_levels)=self.seven_snapshot(&scope,&constraints,levels).await?;
                    base.same_period(&protected)?;
                    protect_selected(&base,level_state.as_ref(),&protected,protected_levels.as_ref(),period,id,&confirmed)?;
                    let guard=self.basic_guard(&scope,&constraints).await?;
                    Ok::<_,String>((protected,protected_levels,guard))
                }.await;
                let (protected,protected_levels,guard)=match preflight {
                    Ok(checked)=>checked,
                    Err(cause)=>return Err(Self::basic_unsent(&mut permit,&mut result,command,cause)),
                };
                result.evidence.push(json!({"command":command,"id":id,"period":base.period,"attempted":true,"confirmed":false}));
                let index=result.evidence.len()-1;
                #[cfg(test)]
                super::drama::guarded_fixture::handoff_boundary(mode);
                let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                    Ok(packet)=>packet,
                    Err(cause)=>{
                        result.evidence[index]["notSent"]=json!(cause.not_sent);
                        result.evidence[index]["attempted"]=json!(!cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack=Self::ack(packet)?;
                let decision=acknowledgment(ack.clone(),levels)?;
                if let Acknowledgment::Rejected(message)=decision {
                    let (refused,refused_levels)=self.seven_snapshot(&scope,&base_constraints,levels).await?;
                    protect_selected(&protected,protected_levels.as_ref(),&refused,refused_levels.as_ref(),period,id,&confirmed)?;
                    let observed=self.basic_guard(&scope,&base_constraints).await?;
                    permit.reject(&json!({"before":before,"ack":ack,"command":command,
                        "id":id,"period":base.period,"preflight":{"base":protected,"levels":protected_levels},
                        "after":{"base":refused,"levels":refused_levels},"wireScope":observed.evidence(),"rejection":"explicit-refusal"}))?;
                    result.evidence[index]["rejected"]=json!(true);
                    result.evidence[index]["ack"]=ack;
                    return Err(format!("征戰日誌/魔盒秘密奖励领取被明确拒绝，未重试或继续：{message}"));
                }
                let fresh=Base::parse(self.basic_read(&scope,&base_constraints,13604).await?)?;
                base.same_period(&fresh)?;
                if let Some(old)=&protected_levels {
                    let new=LevelState::parse(self.basic_read(&scope,&base_constraints,13607).await?)?;
                    new.ready(&fresh,period)?;
                    let mut expected=old.claimed()?;
                    expected.insert(id as u16);
                    if new.lev!=old.lev || new.claimed()?!=expected {
                        return Err("等级奖励新已领列表或等级未独立确认，未重发".into());
                    }
                    level_state=Some(new);
                }else{
                    let old=protected.rows()?;
                    let new=fresh.rows()?;
                    if new.get(&id).is_none_or(|row|row.finish!=2
                        || row.target_val!=old[&id].target_val || row.value<old[&id].value)
                        || old.keys().any(|id|!new.contains_key(id))
                        || old.iter().any(|(id,row)|row.finish==2
                            && new.get(id).is_none_or(|fresh|fresh.finish!=2))
                        || confirmed.iter().any(|id|new.get(id).is_none_or(|row|row.finish!=2)) {
                        return Err("任务奖励新已领状态、旧条目或此前已领奖励未确认，未重发".into());
                    }
                }
                checked=self.basic_guard(&scope,&base_constraints).await?;
                let after=json!({"base":fresh,"levels":level_state});
                permit.confirm(&json!({"before":before,"preflight":{"base":protected,"levels":protected_levels},
                    "ack":ack,"after":after,"wireScope":checked.evidence()}))?;
                *result.evidence.last_mut().unwrap()=json!({"command":command,"id":id,
                    "period":base.period,"attempted":true,"confirmed":true,"after":after});
                result.done+=1;
                confirmed.insert(id);
                base=fresh;
                due=if let Some(state)=&level_state {state.ready(&base,period)?}else{base.task_ready(period)?};
                result.remaining_rewards=due.len();
            }
            result.evidence.push(json!({"remainingReady":due}));
            result.kind=if !due.is_empty(){Kind::Pending}else if result.done>0 {Kind::Completed}else{Kind::Ready};
            result.detail=format!("{name}独立确认 {} 项{}",result.done,
                if due.is_empty(){"；当前无可领".into()}else{format!("；达到本轮上限，仍可领 {} 项",due.len())});
            result.observations[0].state=if due.is_empty(){ObservationState::Info}else{ObservationState::Ready};
            result.observations[0].detail=format!("周期 {}，第 {} 天，等级 {}，已确认 {} 项，剩余 {} 项",
                base.period,base.cur_day,base.lev,result.done,due.len());
            Ok(())
        }.await;
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::drama::guarded_fixture;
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
    fn contract() -> Value {
        serde_json::from_str(include_str!("../../../../data/seven-goal-contract.json")).unwrap()
    }
    async fn transcript(
        case: Value,
        stop_after: Option<u16>,
        new_day: bool,
    ) -> (ResultSummary, Vec<u16>, tempfile::TempDir, Journal) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let (result, calls) = transcript_at(case, stop_after, new_day, &path).await;
        (result, calls, folder, Journal::new(&path))
    }
    async fn transcript_at(
        case: Value,
        stop_after: Option<u16>,
        new_day: bool,
        journal_path: &std::path::Path,
    ) -> (ResultSummary, Vec<u16>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let queries: &[u16] = if case["levels"] == true {
            &[13604, 13607]
        } else {
            &[13604]
        };
        let frames = guarded_fixture::adapted(case["transcript"].as_array().unwrap(), queries);
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            stream
                .write_all(&guarded_fixture::frame(
                    &codec,
                    10301,
                    &guarded_fixture::role_data(&codec),
                ))
                .await
                .unwrap();
            let anchor = std::time::Instant::now();
            let mut signature = None;
            let mut index = 0;
            let mut calls = vec![];
            let mut next = 0;
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let Some((command, _)) =
                    guarded_fixture::decode(&codec, &bytes, &mut signature, &mut index)
                else {
                    continue;
                };
                calls.push(command);
                let mut tail = false;
                let value = if command == 1199 {
                    json!({"time":NOW+anchor.elapsed().as_secs() as u32})
                } else {
                    let frame = frames
                        .get(next)
                        .unwrap_or_else(|| panic!("unexpected command {command} after {calls:?}"));
                    next += 1;
                    tail = frame["tail"] == true;
                    assert_eq!(frame["command"], command);
                    let mut position = 0;
                    let body = codec::decode_fields(
                        &codec.schema.send[&command.to_string()],
                        &bytes[2..],
                        &mut position,
                        0,
                    )
                    .unwrap();
                    assert_eq!(position, bytes.len() - 2);
                    assert_eq!(body, frame["values"]);
                    if stop_after == Some(command) {
                        server_cancel.cancel();
                        break;
                    }
                    if frame["reply"].is_null() {
                        break;
                    }
                    frame["reply"].clone()
                };
                if new_day && [13606, 13608].contains(&command) {
                    stream
                        .write_all(&codec::frame(1199, &(NOW + 86400).to_be_bytes()).unwrap())
                        .await
                        .unwrap();
                }
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if tail {
                    body.push(0);
                }
                stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .unwrap();
            }
            calls
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let journal = Journal::new(journal_path);
        let identity = crate::spending::identity("fixture", "gjx", 7, "fixture").unwrap();
        let levels = case["levels"] == true;
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        if case["cancelBefore"] == true {
            cancel.cancel();
        }
        let result = engine
            .seven_goals(
                case["options"]["dry_run"] == true,
                case["options"]["max_claim"].as_u64().unwrap() as u8,
                levels,
                &guarded_fixture::role(),
            )
            .await;
        if result.kind == Kind::Failed
            && result.evidence.iter().any(|row| {
                row["attempted"] == true && row["confirmed"] == false && row["rejected"] != true
            })
        {
            let reopened = Journal::new(journal_path);
            let retry = Engine::new(&session, &reopened, &identity, &cancel)
                .unwrap()
                .seven_goals(false, 5, levels, &guarded_fixture::role())
                .await;
            assert_eq!(retry.kind, Kind::Failed);
            assert_eq!(retry.done, 0);
            assert!(retry.detail.contains("未确认"));
        }
        session.close().await;
        (result, server.await.unwrap())
    }
    #[test]
    fn native_id_namespaces_python_level_boundaries_and_strict_structures_match() {
        assert!(valid_task_id(2, 211));
        assert!(valid_task_id(2, 2001));
        assert!(!valid_task_id(3, 211));
        assert!(!valid_task_id(2, 100));
        assert!(valid_level_id(2, 8));
        assert!(!valid_level_id(3, 8));
        for case in contract()["levelBoundaries"].as_array().unwrap() {
            let base = Base::parse(case["base"].clone()).unwrap();
            let levels = LevelState::parse(case["levelState"].clone()).unwrap();
            let period = &rules().unwrap().periods[&base.period];
            let expected: Vec<u32> = serde_json::from_value(case["ready"].clone()).unwrap();
            assert_eq!(levels.ready(&base, period).unwrap(), expected);
        }
        for value in [
            json!({}),
            json!({"lev":3,"reward_list":[{"id":1},{"id":1}]}),
            json!({"lev":3,"reward_list":[{"id":4}]}),
            json!({"lev":3,"reward_list":[{"id":true}]}),
        ] {
            assert!(LevelState::parse(value).is_err());
        }
        for value in [
            json!({"act_list":null}),
            json!({"act_list":[{"id":602,"status":true,"int_args":[],"ext_args":[]}]}),
            json!({"act_list":[{"id":602,"status":1,"int_args":[],"ext_args":[]},{"id":602,"status":0,"int_args":[],"ext_args":[]}]}),
        ] {
            assert!(advertised(value).is_err());
        }
        assert!(acknowledgment(json!({"flag":1,"msg":""}), false).is_err());
        assert!(acknowledgment(json!({"code":1,"msg":""}), true).is_err());
        for levels in [false, true] {
            let field = if levels { "flag" } else { "code" };
            assert_eq!(
                acknowledgment(json!({field:1,"msg":""}), levels),
                Ok(Acknowledgment::Accepted)
            );
            assert_eq!(
                acknowledgment(json!({field:0,"msg":"refused"}), levels),
                Ok(Acknowledgment::Rejected("refused".into()))
            );
            for malformed in [
                json!({field:0}),
                json!({field:0,"msg":null}),
                json!({field:0,"msg":"","extra":0}),
                json!({field:true,"msg":""}),
                json!({field:255,"msg":""}),
            ] {
                assert!(acknowledgment(malformed, levels).is_err());
            }
        }
    }
    #[tokio::test]
    async fn real_codec_tcp_replays_all_python_transcripts_with_independent_confirmation() {
        for case in contract()["cases"].as_array().unwrap() {
            let (result, calls, folder, _) = transcript(case.clone(), None, false).await;
            assert_eq!(
                result.kind != Kind::Failed,
                case["ok"] == true,
                "{} {}: {}",
                case["name"],
                case["levels"],
                result.detail
            );
            assert_eq!(
                result.done as u64,
                case["done"].as_u64().unwrap(),
                "{} {}",
                case["name"],
                case["levels"]
            );
            assert_eq!(
                result.remaining_rewards,
                case["remaining"].as_array().unwrap().len(),
                "{} {}",
                case["name"],
                case["levels"]
            );
            let queries: &[u16] = if case["levels"] == true {
                &[13604, 13607]
            } else {
                &[13604]
            };
            let frames = guarded_fixture::adapted(case["transcript"].as_array().unwrap(), queries);
            let expected = frames
                .iter()
                .map(|row| row["command"].as_u64().unwrap() as u16)
                .collect::<Vec<_>>();
            assert_eq!(
                calls
                    .iter()
                    .copied()
                    .filter(|command| *command != 1199)
                    .collect::<Vec<_>>(),
                expected
            );
            assert!(calls
                .iter()
                .all(|command| [1199, 13604, 13606, 13607, 13608, 10924].contains(command)));
            if !calls.iter().any(|command| [13606, 13608].contains(command)) {
                assert!(!folder.path().join("receipts.sqlite3").exists());
            }
        }
    }
    #[tokio::test]
    async fn stop_and_cross_day_after_send_preserve_unknown_without_postquery_or_replay() {
        for levels in [false, true] {
            let case = contract()["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|case| case["name"] == "normal" && (case["levels"] == true) == levels)
                .unwrap()
                .clone();
            let command = if levels { 13608 } else { 13606 };
            for stop in [false, true] {
                let (result, calls, _folder, journal) =
                    transcript(case.clone(), stop.then_some(command), !stop).await;
                assert_eq!(result.kind, Kind::Failed);
                assert_eq!(result.done, 0);
                assert_eq!(calls.iter().filter(|id| **id == command).count(), 1);
                assert_eq!(calls.last(), Some(&command));
                let identity = crate::spending::identity("fixture", "gjx", 7, "fixture").unwrap();
                assert!(journal
                    .ensure_clear(&identity, if levels { "7goallev" } else { "7goal" })
                    .is_err());
            }
        }
    }
    #[tokio::test]
    async fn invalid_readiness_unknown_ids_expired_stage_and_cancel_cannot_mutate() {
        for levels in [false, true] {
            let case = contract()["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|case| case["name"] == "normal" && (case["levels"] == true) == levels)
                .unwrap()
                .clone();
            for mode in [
                "expired",
                "zero-end",
                "over-limit",
                "cancel",
                "bad-identity-or-level",
            ] {
                let mut case = case.clone();
                if mode == "expired" {
                    case["transcript"][0]["reply"]["end_time"] = json!(NOW - 1);
                }
                if mode == "zero-end" {
                    case["transcript"][0]["reply"]["end_time"] = json!(0);
                }
                if mode == "over-limit" {
                    case["options"]["max_claim"] = json!(51);
                }
                if mode == "cancel" {
                    case["cancelBefore"] = json!(true);
                }
                if mode == "bad-identity-or-level" {
                    if levels {
                        case["transcript"][1]["reply"]["lev"] = json!(4);
                    } else {
                        case["transcript"][0]["reply"]["list"][0]["id"] = json!(100);
                    }
                }
                let (result, calls, folder, _) = transcript(case, None, false).await;
                assert!(
                    [Kind::Skipped, Kind::Failed].contains(&result.kind),
                    "{mode}"
                );
                assert!(
                    !calls.iter().any(|id| [13606, 13608].contains(id)),
                    "{mode}"
                );
                assert!(!folder.path().join("receipts.sqlite3").exists());
            }
        }
        for (id, target, value) in [(211, 0, 1), (211, 2, 1), (2001, 200, 200)] {
            let mut case = contract()["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|case| case["name"] == "normal" && case["levels"] == false)
                .unwrap()
                .clone();
            case["transcript"][0]["reply"]["list"][0] =
                json!({"id":id,"finish":1,"target_val":target,"value":value});
            let (result, calls, _, _) = transcript(case, None, false).await;
            assert_eq!(result.kind, Kind::Failed);
            assert!(!calls.contains(&13606));
        }
    }
    #[tokio::test]
    async fn wrong_ack_eof_and_unexpected_post_claim_identity_are_not_confirmed() {
        for levels in [false, true] {
            let case = contract()["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|case| case["name"] == "normal" && (case["levels"] == true) == levels)
                .unwrap()
                .clone();
            let mutation = if levels { 2 } else { 1 };
            for fault in ["ack", "eof", "state", "malformed"] {
                let mut case = case.clone();
                if fault == "ack" {
                    case["transcript"][mutation]["reply"] =
                        json!({if levels {"flag"}else{"code"}:255,"msg":""});
                }
                if fault == "eof" {
                    case["transcript"][mutation]["reply"] = Value::Null;
                }
                if fault == "malformed" {
                    case["transcript"][mutation]["reply"] =
                        json!({if levels {"flag"}else{"code"}:0,"msg":""});
                    case["transcript"][mutation]["tail"] = json!(true);
                }
                if fault == "state" {
                    if levels {
                        case["transcript"][4]["reply"]["reward_list"] =
                            json!([{"id":1},{"id":2},{"id":3}]);
                    } else {
                        case["transcript"][2]["reply"]["list"]
                            .as_array_mut()
                            .unwrap()
                            .remove(0);
                    }
                }
                let (result, calls, _folder, journal) = transcript(case, None, false).await;
                assert_eq!(result.kind, Kind::Failed);
                assert_eq!(result.done, 0);
                assert_eq!(
                    calls
                        .iter()
                        .filter(|id| [13606, 13608].contains(id))
                        .count(),
                    1
                );
                let identity = crate::spending::identity("fixture", "gjx", 7, "fixture").unwrap();
                assert!(journal
                    .ensure_clear(&identity, if levels { "7goallev" } else { "7goal" })
                    .is_err());
            }
        }
    }
    #[tokio::test]
    async fn explicit_rejection_is_audited_and_a_later_eligible_period_is_admitted() {
        for levels in [false, true] {
            let rejected_case = contract()["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|case| case["name"] == "reject" && (case["levels"] == true) == levels)
                .unwrap()
                .clone();
            let command = if levels { 13608 } else { 13606 };
            let task = if levels { "7goallev" } else { "7goal" };
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let (result, calls) = transcript_at(rejected_case, None, false, &path).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 0);
            assert_eq!(calls.iter().filter(|id| **id == command).count(), 1);
            assert_eq!(
                calls.iter().rev().find(|command| **command != 1199),
                Some(&if levels { 13607 } else { 13604 })
            );
            assert_eq!(result.evidence.last().unwrap()["rejected"], true);
            let identity = crate::spending::identity("fixture", "gjx", 7, "fixture").unwrap();
            assert!(Journal::new(&path).ensure_clear(&identity, task).is_ok());
            let db = rusqlite::Connection::open(&path).unwrap();
            let rejection: Value = db
                .query_row(
                    "SELECT id,task,action,state,before_json,after_json FROM free_reward_receipts",
                    [],
                    |row| {
                        Ok(
                            json!({"id":row.get::<_,String>(0)?,"task":row.get::<_,String>(1)?,
                    "action":row.get::<_,String>(2)?,"state":row.get::<_,String>(3)?,
                    "before":row.get::<_,String>(4)?,"after":row.get::<_,String>(5)?}),
                        )
                    },
                )
                .unwrap();
            assert_eq!(rejection["task"], task);
            assert_eq!(rejection["state"], "rejected");
            let old_action: FreeAction =
                serde_json::from_str(rejection["action"].as_str().unwrap()).unwrap();
            assert_eq!(
                old_action,
                if levels {
                    FreeAction::SevenGoalLevel(2, 2)
                } else {
                    FreeAction::SevenGoalTask(2, 211)
                }
            );
            let proof: Value = serde_json::from_str(rejection["after"].as_str().unwrap()).unwrap();
            assert_eq!(proof["command"], command);
            assert_eq!(proof["rejection"], "explicit-refusal");
            assert_eq!(proof["ack"][if levels { "flag" } else { "code" }], 0);
            drop(db);

            let mut later = contract()["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|case| case["name"] == "normal" && (case["levels"] == true) == levels)
                .unwrap()
                .clone();
            let rule = &rules().unwrap().periods[&3];
            let new_ids = rule
                .tasks
                .iter()
                .filter(|id| !rule.charges.contains_key(*id))
                .take(4)
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(new_ids.len(), 4);
            let map: BTreeMap<_, _> = [211u32, 212, 213, 214].into_iter().zip(new_ids).collect();
            for frame in later["transcript"].as_array_mut().unwrap() {
                if frame["command"] == 13604 {
                    frame["reply"]["period"] = json!(3);
                    frame["reply"]["end_time"] = json!(2000086400u32);
                    frame["reply"]["exp"] = json!(150);
                    for row in frame["reply"]["list"].as_array_mut().unwrap() {
                        row["id"] = json!(map[&(row["id"].as_u64().unwrap() as u32)]);
                    }
                }
                if frame["command"] == 13606 {
                    frame["values"]["id"] =
                        json!(map[&(frame["values"]["id"].as_u64().unwrap() as u32)]);
                }
            }
            let (result, calls) = transcript_at(later, None, false, &path).await;
            assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
            assert_eq!(result.done, 2);
            assert_eq!(calls.iter().filter(|id| **id == command).count(), 2);
            assert!(Journal::new(&path).ensure_clear(&identity, task).is_ok());
            let db = rusqlite::Connection::open(&path).unwrap();
            assert_eq!(
                db.query_row("SELECT COUNT(*) FROM free_reward_receipts", [], |row| row
                    .get::<_, usize>(
                    0
                ))
                .unwrap(),
                3
            );
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE state='confirmed'",
                    [],
                    |row| row.get::<_, usize>(0)
                )
                .unwrap(),
                2
            );
            let unchanged:Value=db.query_row(
                "SELECT id,task,action,state,before_json,after_json FROM free_reward_receipts WHERE id=?",
                [rejection["id"].as_str().unwrap()],|row|Ok(json!({"id":row.get::<_,String>(0)?,
                    "task":row.get::<_,String>(1)?,"action":row.get::<_,String>(2)?,
                    "state":row.get::<_,String>(3)?,"before":row.get::<_,String>(4)?,
                    "after":row.get::<_,String>(5)?}))).unwrap();
            assert_eq!(unchanged, rejection);
        }
    }
}
