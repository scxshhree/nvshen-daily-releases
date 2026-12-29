use super::{Engine, Kind, ResultSummary};
use crate::{
    login::gateway::Role,
    receipts::FreeAction,
    run_scope::{Constraints, RunScope},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Extra {
    key: u8,
    value: u32,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Progress {
    id: i32,
    finish: u8,
    target: u32,
    target_val: u32,
    value: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    ext_data: Option<Vec<Extra>>,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
struct Row {
    id: u32,
    finish: u8,
    progress: Vec<Progress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    accept_time: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end_time: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    finish_time: Option<u32>,
}
fn state(value: Value, achievements: bool) -> Result<BTreeMap<u32, Row>, String> {
    let field = if achievements {
        "feat_list"
    } else {
        "quest_list"
    };
    let list: Vec<Row> = serde_json::from_value(value.get(field).cloned().unwrap_or(Value::Null))
        .map_err(|_| "任务奖励列表、时间或进度不完整")?;
    let mut rows = BTreeMap::new();
    for mut row in list {
        if row.id == 0
            || row.finish > 3
            || if achievements {
                row.end_time.is_none() || row.finish_time.is_none()
            } else {
                row.accept_time.is_none()
            }
        {
            return Err("任务奖励身份或状态无效".into());
        }
        let mut seen = BTreeSet::new();
        for progress in &row.progress {
            let range = if achievements {
                0..=65535
            } else {
                -32768..=32767
            };
            if !range.contains(&progress.id)
                || !seen.insert(progress.id)
                || progress.finish > 1
                || !achievements && progress.ext_data.is_none()
            {
                return Err("任务奖励进度身份或状态无效".into());
            }
        }
        for progress in &mut row.progress {
            if let Some(extra) = &mut progress.ext_data {
                extra.sort_by_key(|entry| (entry.key, entry.value));
            }
        }
        row.progress.sort_by_key(|progress| progress.id);
        if rows.insert(row.id, row).is_some() {
            return Err("任务奖励身份重复".into());
        }
    }
    Ok(rows)
}
fn ready(rows: &BTreeMap<u32, Row>, achievements: bool) -> Vec<u32> {
    let daily = crate::tasks::daily_task_ids();
    rows.values()
        .filter(|row| row.finish == 1 && (achievements || daily.contains(&row.id)))
        .map(|row| row.id)
        .collect()
}
pub(super) fn credited_activity(value: Value) -> Result<(u16, usize), String> {
    let rows = state(value, false)?;
    let contract: Value =
        serde_json::from_str(include_str!("../../../../data/task-reward-contract.json"))
            .map_err(|_| "日常任务活跃奖励配置不可用")?;
    let points: BTreeMap<u32, u16> = serde_json::from_value(contract["dailyPoints"].clone())
        .map_err(|_| "日常任务活跃奖励配置不完整")?;
    if points.keys().copied().collect::<BTreeSet<_>>() != crate::tasks::daily_task_ids()
        || points.values().any(|value| *value == 0)
    {
        return Err("日常任务活跃奖励身份或数值无效".into());
    }
    let mut found = 0;
    let mut credited = 0u16;
    for (id, row) in rows {
        let Some(points) = points.get(&id) else {
            continue;
        };
        found += 1;
        if row.finish > 2 || row.progress.iter().any(|progress| progress.target_val == 0) {
            return Err("日常任务提交状态或进度无效，未推算已到账活跃".into());
        }
        if row.finish == 2 {
            credited = credited
                .checked_add(*points)
                .ok_or("日常任务活跃奖励超出范围")?;
        }
    }
    if found == 0 {
        return Err("没有已知日常任务，未把空列表当作活跃为零".into());
    }
    Ok((credited, points.len() - found))
}
pub(super) fn preserves_credited(before: &Value, after: &Value) -> Result<(u16, usize), String> {
    let old = state(before.clone(), false)?;
    let fresh = state(after.clone(), false)?;
    let known = crate::tasks::daily_task_ids();
    for (id, row) in old
        .iter()
        .filter(|(id, row)| known.contains(id) && row.finish == 2)
    {
        let Some(new) = fresh.get(id) else {
            return Err("已到账活跃的原日常任务已消失，未继续领取".into());
        };
        let mut selected = row.clone();
        selected.finish = 1;
        let mut current = new.clone();
        current.finish = 1;
        if new.finish != 2 || !preserves_ready(&selected, &current) {
            return Err("已到账活跃的原日常身份、提交时间或进度已变化，未继续领取".into());
        }
    }
    credited_activity(after.clone())
}
pub(super) struct DailyOverview {
    pub observations: Vec<super::Observation>,
    pub missing: usize,
    pub quick_battle_only: bool,
}
pub(super) fn daily_overview(value: Value) -> Result<DailyOverview, String> {
    let rows = state(value, false)?;
    let contract: Value =
        serde_json::from_str(include_str!("../../../../data/task-reward-contract.json"))
            .map_err(|_| "日常任务名称目录不可用")?;
    let names: BTreeMap<u32, String> = serde_json::from_value(contract["dailyNames"].clone())
        .map_err(|_| "日常任务名称目录不可用")?;
    if names.keys().copied().collect::<BTreeSet<_>>() != crate::tasks::daily_task_ids()
        || names.values().any(String::is_empty)
    {
        return Err("日常任务名称或身份配置无效".into());
    }
    let mut found = 0;
    let mut quick_battle_unmet = false;
    let mut observations = vec![];
    for (id, row) in rows {
        let Some(name) = names.get(&id) else {
            continue;
        };
        found += 1;
        if row.finish > 2 || row.progress.iter().any(|progress| progress.target_val == 0) {
            return Err("日常任务状态或目标进度无效".into());
        }
        if row.finish == 2 {
            continue;
        }
        if id==90007 && row.finish==0 && row.progress.len()==1 {
            let p=&row.progress[0];
            quick_battle_unmet=p.target_val==5 && p.value<p.target_val;
        }
        let (state, detail) = if row.finish == 1 {
            (super::ObservationState::Ready, "可领取".into())
        } else {
            let progress = row
                .progress
                .iter()
                .map(|value| format!("{}/{}", value.value, value.target_val))
                .collect::<Vec<_>>()
                .join("，");
            (
                super::ObservationState::Pending,
                if progress.is_empty() {
                    "未完成".into()
                } else {
                    format!("进度 {progress}")
                },
            )
        };
        observations.push(super::Observation {
            label: name.clone(),
            state,
            detail,
        });
    }
    if found == 0 {
        return Err("回包没有已知日常任务，未将空列表视为完成".into());
    }
    let missing = names.len() - found;
    if missing > 0 {
        observations.push(super::Observation {
            label: "日常列表完整性".into(),
            state: super::ObservationState::Pending,
            detail: format!("本次列表未返回 {missing} 项日常，进度未确认"),
        });
    }
    Ok(DailyOverview {
        quick_battle_only: missing==0 && quick_battle_unmet && observations.len()==1,
        observations,
        missing,
    })
}
fn snapshot(rows: &BTreeMap<u32, Row>, achievements: bool) -> Value {
    let field = if achievements {
        "feat_list"
    } else {
        "quest_list"
    };
    json!({field:rows.values().collect::<Vec<_>>()})
}
fn confirmed_after(
    before: &BTreeMap<u32, Row>,
    after: &BTreeMap<u32, Row>,
    id: u32,
    prior: &BTreeSet<u32>,
    achievements: bool,
) -> bool {
    let claimed = after.get(&id).is_some_and(|row| row.finish == 2);
    let removed = achievements
        && !after.contains_key(&id)
        && before
            .keys()
            .filter(|old| **old != id)
            .all(|old| after.contains_key(old));
    let prior_valid = prior
        .iter()
        .all(|old| after.get(old).map_or(achievements, |row| row.finish == 2));
    let target_valid = after.get(&id).is_none_or(|row| {
        before.get(&id).is_some_and(|old| {
            if row.finish == 2 {
                old.id == row.id
                    && old.accept_time == row.accept_time
                    && old.end_time == row.end_time
                    && row.finish_time >= old.finish_time
                    && (row.progress.is_empty() || {
                        let mut ready = row.clone();
                        ready.finish = 1;
                        ready.finish_time = old.finish_time;
                        preserves_ready(old, &ready)
                    })
            } else {
                let mut ready = row.clone();
                ready.finish = 1;
                preserves_ready(old, &ready)
            }
        })
    });
    (claimed || removed) && prior_valid && target_valid
}
fn preserves_ready(before: &Row, after: &Row) -> bool {
    before.id == after.id
        && after.finish == 1
        && before.accept_time == after.accept_time
        && before.end_time == after.end_time
        && before.finish_time == after.finish_time
        && before.progress.len() == after.progress.len()
        && before
            .progress
            .iter()
            .zip(&after.progress)
            .all(|(old, new)| {
                old.id == new.id
                    && old.target == new.target
                    && old.target_val == new.target_val
                    && old.ext_data == new.ext_data
                    && new.finish >= old.finish
                    && new.value >= old.value
            })
}
fn preserves_prior(rows: &BTreeMap<u32, Row>, prior: &BTreeSet<u32>, achievements: bool) -> bool {
    prior
        .iter()
        .all(|id| rows.get(id).map_or(achievements, |row| row.finish == 2))
}
impl Engine<'_> {
    pub async fn task_rewards(
        &self,
        dry: bool,
        maximum: u8,
        achievements: bool,
        role: &Role,
    ) -> ResultSummary {
        let task = if achievements { "feat" } else { "mainquest" };
        let scope = async {
            if maximum > 50 {
                return Err("任务奖励每轮领取上限必须为0至50".into());
            }
            let allow_heal = self.full_approval || crate::spending::is_full_approval_active();
            if !dry && maximum > 0 && (achievements || !allow_heal) {
                self.receipt_journal().ensure_clear_with_approval(self.identity, task, allow_heal)?;
            }
            self.basic_scope(role).await
        }
        .await;
        match scope {
            Ok((scope, constraints)) => {
                self.task_rewards_in_scope(dry, maximum, achievements, &scope, &constraints)
                    .await
            }
            Err(cause) => {self.daily_end(task,false);ResultSummary::failure(task, cause)},
        }
    }
    pub(super) async fn task_rewards_in_scope(
        &self,
        dry: bool,
        maximum: u8,
        achievements: bool,
        scope: &RunScope,
        constraints: &Constraints,
    ) -> ResultSummary {
        let task = if achievements { "feat" } else { "mainquest" };
        let name = if achievements {
            "成就獎勵"
        } else {
            "日常任務"
        };
        let query = if achievements { 16400 } else { 10400 };
        let command = if achievements { 16402 } else { 10406 };
        let mut result = ResultSummary::new(task);
        let work = async {
            if maximum > 50 {
                return Err("任务奖励每轮领取上限必须为0至50".into());
            }
            let preview = dry || maximum == 0;
            let allow_heal = self.full_approval || crate::spending::is_full_approval_active();
            if !preview && (achievements || !allow_heal) {
                self.receipt_journal().ensure_clear_with_approval(self.identity, task, allow_heal)?;
            }
            let mut current = state(self.basic_read(scope,constraints,query).await?,achievements)?;
            let mut checked = self.basic_guard(scope,constraints).await?;
            if !preview && !achievements && allow_heal {
                let current_day = crate::spending::server_day(checked.server_time())
                    .map_err(|e| e.to_string())?;
                if self.daily.is_some() && self.receipt_journal().daily_claim_readback_needed(self.identity,current_day)? {
                    let at=checked.server_time();
                    let prior=snapshot(&current,false);
                    current=state(self.basic_read(scope,constraints,10400).await?,false)?;
                    checked=self.basic_guard(scope,constraints).await?;
                    self.receipt_journal().reconcile_ready_daily(self.identity,at,checked.server_time(),&prior,&snapshot(&current,false))?;
                }
                let confirmed_ids: BTreeSet<u32> = current
                    .iter()
                    .filter(|(_, row)| row.finish == 2)
                    .map(|(id, _)| *id)
                    .collect();
                self.receipt_journal().heal_mainquest_stale_or_confirmed(
                    self.identity,
                    current_day,
                    &confirmed_ids,
                )?;
                self.receipt_journal().ensure_clear_with_approval(self.identity, task, allow_heal)?;
            }
            let mut due = ready(&current,achievements);
            result.evidence.push(json!({"command":query,"reply":snapshot(&current,achievements),
                "remainingReady":due,"maxClaim":maximum}));
            if preview {
                result.kind = Kind::Queried;
                result.detail = format!("{name}可领 {} 项；仅查询",due.len());
                return Ok::<(),String>(());
            }
            let mut confirmed = BTreeSet::new();
            while let Some(&id) = due.first().filter(|_|result.done<usize::from(maximum)) {
                if confirmed.contains(&id) {
                    return Err("已确认任务再次显示可领，未重复提交".into());
                }
                let now = checked.server_time();
                let action = if achievements {FreeAction::Achievement(id)} else {FreeAction::DailyTask(id)};
                let before = snapshot(&current,achievements);
                let selected=current.get(&id).ok_or("原定任务已消失")?.clone();
                #[cfg(test)]
                tests::durable_boundary(false);
                let mut permit = self.receipt_journal().reserve(self.identity,action,"daily",now,&before)?;
                #[cfg(test)]
                tests::durable_boundary(true);
                permit.prepare_send(now)?;
                let preflight=async {
                    let protected=state(self.basic_read(scope,constraints,query).await?,achievements)?;
                    if !protected.get(&id).is_some_and(|row|preserves_ready(&selected,row))
                        || !preserves_prior(&protected,&confirmed,achievements) {
                        return Err("原定任务的身份、时间、进度或此前已领状态在等待期间变化，未发送".into());
                    }
                    let guard=self.basic_guard(scope,constraints).await?;
                    Ok::<_,String>((protected,guard))
                }.await;
                let (protected,guard)=match preflight {
                    Ok(checked)=>checked,
                    Err(cause)=>return Err(Self::basic_unsent(&mut permit,&mut result,command,cause)),
                };
                result.evidence.push(json!({"command":command,"id":id,"attempted":true,"confirmed":false}));
                let evidence=result.evidence.len()-1;
                let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                    Ok(packet)=>packet,
                    Err(cause)=>{
                        result.evidence[evidence]["notSent"]=json!(cause.not_sent);
                        result.evidence[evidence]["attempted"]=json!(!cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack = Self::ack(packet)?;
                let code = ack[if achievements {"code"}else{"flag"}].as_i64();
                if ack["id"].as_u64()!=Some(u64::from(id)) {
                    return Err("任务领奖应答身份不符，未重发".into());
                }
                if code == Some(0) {
                    let refused=state(self.basic_read(scope,constraints,query).await?,achievements)?;
                    if !refused.get(&id).is_some_and(|row|preserves_ready(&protected[&id],row))
                        || !preserves_prior(&refused,&confirmed,achievements) {
                        return Err("任务拒绝后的原定上下文未确认，保留发送记录".into());
                    }
                    let observed=self.basic_guard(scope,constraints).await?;
                    permit.reject(&json!({"before":before,"preflight":snapshot(&protected,achievements),"ack":ack,"after":snapshot(&refused,achievements),"wireScope":observed.evidence()}))?;
                    result.evidence[evidence]["rejected"]=json!(true);
                    return Err("任务领奖被拒绝，未继续".into());
                }
                if code != Some(1) {
                    return Err("任务领奖结果未确认，未重发".into());
                }
                let fresh = state(self.basic_read(scope,constraints,query).await?,achievements)?;
                checked=self.basic_guard(scope,constraints).await?;
                if !confirmed_after(&protected,&fresh,id,&confirmed,achievements) {
                    return Err("任务领奖已受理，但新已领状态未确认，未重发".into());
                }
                let after = snapshot(&fresh,achievements);
                permit.confirm(&json!({"before":before,"preflight":snapshot(&protected,achievements),"ack":ack,"after":after,"wireScope":checked.evidence()}))?;
                *result.evidence.last_mut().unwrap() = json!({"command":command,"id":id,
                    "attempted":true,"confirmed":true,
                    "confirmation":if fresh.contains_key(&id) {"claimedStatus"}else{"removedFromActiveList"},
                    "after":after});
                confirmed.insert(id);
                result.done += 1;
                current = fresh;
                due = ready(&current,achievements);
            }
            result.kind = if result.done>0 {Kind::Completed}else{Kind::Ready};
            result.detail = format!("{name}独立确认 {} 项",result.done);
            if !due.is_empty() {
                result.kind=Kind::Pending;
                self.daily_remaining(task,due.len())?;
            result.remaining_rewards=due.len();
                result.detail.push_str(&format!("；达到本轮上限，仍有 {} 项可领",due.len()));
            }
            result.evidence.push(json!({"remainingReady":due}));
            Ok(())
        }.await;
        self.daily_end(task,work.is_ok());
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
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
    pub(in crate::free_rewards) type DurableHook = Option<(bool, Box<dyn FnOnce()>)>;
    std::thread_local! {
        pub(in crate::free_rewards) static DURABLE_BOUNDARY: std::cell::RefCell<DurableHook> =
            const { std::cell::RefCell::new(None) };
    }
    pub(in crate::free_rewards) fn durable_boundary(prepared: bool) {
        DURABLE_BOUNDARY.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|(wanted, _)| *wanted == prepared) {
                let (_, hook) = slot.take().unwrap();
                hook();
            }
        });
    }
    pub(in crate::free_rewards) fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        }
    }
    pub(in crate::free_rewards) fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap(),
        )
        .unwrap()
    }
    fn role_data(codec: &Codec) -> Value {
        let mut value: Value = codec.schema.recv["10301"]
            .iter()
            .map(|field| {
                (
                    field.name.clone(),
                    match field.kind.as_str() {
                        "string" => json!(""),
                        "array" => json!([]),
                        _ => json!(0),
                    },
                )
            })
            .collect();
        value["rid"] = json!(7);
        value["srv_id"] = json!("ns_300");
        value["name"] = json!("Fixture");
        value["lev"] = json!(67);
        value
    }
    pub(in crate::free_rewards) fn role_frame(codec: &Codec) -> Vec<u8> {
        frame(codec, 10301, &role_data(codec))
    }
    pub(in crate::free_rewards) fn signed(
        codec: &Codec,
        bytes: &[u8],
        signature: &mut Option<Value>,
        index: &mut u32,
    ) -> Option<(u16, Value)> {
        let command = u16::from_be_bytes([bytes[0], bytes[1]]);
        let mut position = 0;
        let values = codec::decode_fields(
            &codec.schema.send[&command.to_string()],
            &bytes[2..],
            &mut position,
            0,
        )
        .unwrap();
        assert_eq!(position, bytes.len() - 2);
        if command == 1197 {
            *index += 1;
            assert_eq!(values["idx"], *index);
            assert!(signature.replace(values).is_none());
            return None;
        }
        let signed = signature
            .take()
            .expect("every request has its native signature");
        assert_eq!(
            signed,
            crate::transport::signing_fields(
                command,
                *index,
                signed["time"].as_u64().unwrap() as u32
            )
        );
        Some((command, values))
    }
    const NOW: u32 = 1793621877;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        Daily,
        Achievement,
        Chest,
    }
    impl Mode {
        fn query(self) -> u16 {
            match self {
                Self::Daily | Self::Chest => 10400,
                Self::Achievement => 16400,
            }
        }
        fn command(self) -> u16 {
            match self {
                Self::Daily => 10406,
                Self::Achievement => 16402,
                Self::Chest => 20301,
            }
        }
        fn task(self) -> &'static str {
            match self {
                Self::Daily => "mainquest",
                Self::Achievement => "feat",
                Self::Chest => "actbox",
            }
        }
        fn action(self) -> FreeAction {
            match self {
                Self::Daily => FreeAction::DailyTask(90000),
                Self::Achievement => FreeAction::Achievement(10010),
                Self::Chest => FreeAction::ActivityChest(25),
            }
        }
        fn initial(self) -> u32 {
            if self == Self::Achievement {
                10010
            } else {
                90000
            }
        }
    }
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
        Native,
        NativeTail,
        NativeTruncated,
        Time,
        FinishTime,
        ProgressTarget,
        ProgressGrowth,
        ProgressRegression,
        Unrelated,
        Reorder,
        Successor,
        CreditReset,
        CreditSwap,
        CreditGrowth,
        CreditCross,
        CreditRollback,
        MissingUncredited,
        Claimed,
        Cancel,
        CancelSaveFail,
        CancelPreflight,
        FrozenClock,
        MovingClock,
        Reject,
        RejectWrongId,
        RejectRole,
        RejectNative,
        PrefixAck,
        SecondNative,
    }
    struct Run {
        result: ResultSummary,
        writes: Vec<Value>,
        path: std::path::PathBuf,
        _folder: tempfile::TempDir,
    }
    fn snapshot_value(mode: Mode, rows: &[Value]) -> Value {
        json!({if mode==Mode::Achievement {"feat_list"}else{"quest_list"}:rows})
    }
    fn progressed_row(id: u32, status: u8, achievements: bool) -> Value {
        let mut value = row(id, status, achievements);
        value["progress"] = json!([{"id":1,"finish":1,"target":1,"target_val":1,"value":1}]);
        if !achievements {
            value["progress"][0]["ext_data"] = json!([]);
        }
        value
    }
    fn seed_rows(mode: Mode) -> Vec<Value> {
        if mode == Mode::Chest {
            crate::tasks::daily_task_ids()
                .into_iter()
                .map(|id| {
                    progressed_row(
                        id,
                        if [90000, 90003, 90012].contains(&id) {
                            2
                        } else {
                            0
                        },
                        false,
                    )
                })
                .collect()
        } else {
            vec![
                progressed_row(mode.initial(), 1, mode == Mode::Achievement),
                progressed_row(
                    mode.initial() + if mode == Mode::Achievement { 10 } else { 1 },
                    1,
                    mode == Mode::Achievement,
                ),
            ]
        }
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    fn rows_for(path: &std::path::Path, who: &str) -> Vec<Vec<rusqlite::types::Value>> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement = db
            .prepare("SELECT * FROM free_reward_receipts WHERE identity=? ORDER BY id")
            .unwrap();
        statement
            .query_map([who], |row| (0..11).map(|column| row.get(column)).collect())
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    fn states(run: &Run) -> Vec<String> {
        let db = rusqlite::Connection::open(&run.path).unwrap();
        let mut statement = db
            .prepare("SELECT state FROM free_reward_receipts WHERE identity=? ORDER BY id")
            .unwrap();
        statement
            .query_map([identity()], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    async fn invoke(engine: &Engine<'_>, mode: Mode, change: Change) -> ResultSummary {
        match mode {
            Mode::Chest => engine.chests(false, 100, &role()).await,
            _ => {
                engine
                    .task_rewards(
                        false,
                        if change == Change::Successor {
                            3
                        } else if change == Change::SecondNative {
                            2
                        } else {
                            1
                        },
                        mode == Mode::Achievement,
                        &role(),
                    )
                    .await
            }
        }
    }
    async fn wait_fixture(mode: Mode, prepared: bool, change: Change) -> Run {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let who = identity();
        let foreign = crate::spending::identity("original", "gjx", 9, "ns_300").unwrap();
        let mut old = journal
            .reserve(
                &foreign,
                FreeAction::DailyTask(90000),
                "original-cycle",
                NOW.into(),
                &json!({"original":"proof"}),
            )
            .unwrap();
        old.prepare_send(NOW.into()).unwrap();
        drop(old);
        let original = rows_for(&path, &foreign);
        if change == Change::CancelSaveFail {
            rusqlite::Connection::open(&path).unwrap().execute_batch("CREATE TRIGGER reject_not_sent BEFORE UPDATE OF state ON free_reward_receipts WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'synthetic cancel-save'); END;").unwrap();
        }
        let (lock_start, start_lock) = std::sync::mpsc::channel();
        let (lock_ready, wait_ready) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (notify, mut notified) = tokio::sync::oneshot::channel();
        let lock_path = path.clone();
        let lock_thread = std::thread::spawn(move || {
            start_lock.recv().unwrap();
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
            let mut signature = None;
            let mut index = 0;
            let mut changed = false;
            let mut release = Some(release);
            let mut writes = vec![];
            let mut rows = seed_rows(mode);
            let mut have = vec![];
            let anchor = std::time::Instant::now();
            let mut native_reads = 0;
            let mut last_clock: Option<(u32, std::time::Instant)> = None;
            let mut durable_clock_observed = false;
            loop {
                let len = tokio::select! {
                    len=stream.read_u32()=>match len {Ok(len)=>len,Err(_)=>break},
                    held=&mut notified,if !changed=>{
                        held.unwrap();
                        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                        changed=true;
                        let mut pushes=vec![];
                        match change {
                            Change::Rid|Change::Server|Change::Name=>{
                                let mut value=role_data(&codec);
                                match change {
                                    Change::Rid=>value["rid"]=json!(8),
                                    Change::Server=>value["srv_id"]=json!("ns_301"),
                                    _=>value["name"]=json!("OtherFixture"),
                                }
                                pushes.extend(frame(&codec,10301,&value));
                            }
                            Change::BadRole=>pushes.extend(codec::frame(10301,&[0]).unwrap()),
                            Change::TailRole=>{
                                let mut bytes=codec::encode_fields(&codec.schema.recv["10301"],&role_data(&codec),0).unwrap();
                                bytes.push(99);pushes.extend(codec::frame(10301,&bytes).unwrap());
                            }
                            Change::Day=>pushes.extend(frame(&codec,1199,&json!({"time":NOW+86400}))),
                            Change::ClockBack=>pushes.extend(frame(&codec,1199,&json!({"time":NOW-20}))),
                            Change::BadClock=>pushes.extend(codec::frame(1199,&[0]).unwrap()),
                            Change::Cancel|Change::CancelSaveFail=>remote_cancel.cancel(),
                            _=>{}
                        }
                        if !pushes.is_empty() {stream.write_all(&pushes).await.unwrap();}
                        tokio::time::sleep(if [Change::FrozenClock,Change::MovingClock].contains(&change) {
                            std::time::Duration::from_millis(1100)
                        }else{std::time::Duration::from_millis(80)}).await;
                        if [Change::FrozenClock,Change::MovingClock].contains(&change) {
                            let (previous,observed_at)=last_clock.expect("native task/chest clock before SQL wait");
                            assert!(observed_at.elapsed()>=std::time::Duration::from_secs(1));
                            let time=if change==Change::FrozenClock {
                                previous
                            }else{
                                NOW+anchor.elapsed().as_secs() as u32
                            };
                            if change==Change::MovingClock {assert!(time>previous);}
                            else {assert_eq!(time,previous);}
                            stream.write_all(&frame(&codec,1199,&json!({"time":time}))).await.unwrap();
                            last_clock=Some((time,std::time::Instant::now()));
                            durable_clock_observed=true;
                        }
                        release.take().unwrap().send(()).unwrap();
                        continue;
                    }
                };
                let mut bytes = vec![0; len as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let Some((command, values)) = signed(&codec, &bytes, &mut signature, &mut index)
                else {
                    continue;
                };
                assert!([1199, 10302, 10400, 16400, 20300, 10406, 16402, 20301].contains(&command));
                let mut value = if command == 1199 {
                    if index == 1 {
                        stream.write_all(&role_frame(&codec)).await.unwrap();
                    }
                    stream
                        .write_all(&frame(
                            &codec,
                            10302,
                            &json!({"lev":67,"coin":0,"activity":25}),
                        ))
                        .await
                        .unwrap();
                    let time = if changed && change == Change::Day {
                        NOW + 86400
                    } else if changed && change == Change::ClockBack {
                        NOW - 20
                    } else if changed && change == Change::FrozenClock {
                        last_clock.expect("native task/chest frozen sample").0
                    } else {
                        NOW + anchor.elapsed().as_secs() as u32
                    };
                    json!({"time":time})
                } else if command == 20300 {
                    let mut list = have.clone();
                    if changed && change == Change::Claimed && list.is_empty() {
                        list.push(25);
                    }
                    json!({"activity_box":list.iter().map(|tier|json!({"activity":tier})).collect::<Vec<_>>()})
                } else if command == mode.query() {
                    native_reads += 1;
                    if changed && change == Change::CancelPreflight {
                        remote_cancel.cancel();
                    }
                    let mut fresh = rows.clone();
                    if changed {
                        let selected = fresh
                            .iter()
                            .position(|row| row["id"] == mode.initial())
                            .unwrap_or(0);
                        match change {
                            Change::Native => {
                                fresh[selected]["finish"] =
                                    json!(if mode == Mode::Chest { 0 } else { 2 })
                            }
                            Change::Time => {
                                fresh[selected][if mode == Mode::Achievement {
                                    "end_time"
                                } else {
                                    "accept_time"
                                }] = json!(99)
                            }
                            Change::FinishTime => fresh[selected]["finish_time"] = json!(99),
                            Change::ProgressTarget => {
                                fresh[selected]["progress"][0]["target"] = json!(99)
                            }
                            Change::ProgressGrowth => {
                                fresh[selected]["progress"][0]["value"] = json!(2)
                            }
                            Change::ProgressRegression => {
                                fresh[selected]["progress"][0]["value"] = json!(0)
                            }
                            Change::Unrelated => {
                                fresh.push(progressed_row(123456, 0, mode == Mode::Achievement))
                            }
                            Change::Reorder => fresh.reverse(),
                            Change::CreditReset => {
                                fresh.iter_mut().find(|row| row["id"] == 90000).unwrap()
                                    ["accept_time"] = json!(99)
                            }
                            Change::CreditSwap => {
                                fresh.iter_mut().find(|row| row["id"] == 90000).unwrap()
                                    ["finish"] = json!(0);
                                fresh.iter_mut().find(|row| row["id"] == 90025).unwrap()
                                    ["finish"] = json!(2);
                            }
                            Change::CreditGrowth => {
                                fresh.iter_mut().find(|row| row["id"] == 90001).unwrap()["finish"] =
                                    json!(2)
                            }
                            Change::CreditCross | Change::CreditRollback => {
                                if writes.is_empty() || change == Change::CreditCross {
                                    for row in &mut fresh {
                                        row["finish"] = json!(2);
                                    }
                                }
                            }
                            Change::MissingUncredited => fresh.retain(|row| row["id"] != 90025),
                            Change::RejectNative if !writes.is_empty() => {
                                fresh[selected][if mode == Mode::Achievement {
                                    "end_time"
                                } else {
                                    "accept_time"
                                }] = json!(99)
                            }
                            Change::SecondNative if native_reads >= 4 => {
                                fresh.iter_mut().find(|row| row["finish"] == 1).unwrap()["finish"] =
                                    json!(2)
                            }
                            _ => {}
                        }
                    }
                    snapshot_value(mode, &fresh)
                } else if command == mode.command() {
                    let expected = if mode == Mode::Chest {
                        json!({"activity":25})
                    } else {
                        json!({"id":values["id"]})
                    };
                    assert_eq!(values, expected);
                    writes.push(values.clone());
                    let rejection = [
                        Change::Reject,
                        Change::RejectWrongId,
                        Change::RejectRole,
                        Change::RejectNative,
                    ]
                    .contains(&change);
                    if !rejection {
                        if mode == Mode::Chest {
                            have.push(25);
                        } else {
                            let id = values["id"].as_u64().unwrap();
                            rows.iter_mut().find(|row| row["id"] == id).unwrap()["finish"] =
                                json!(2);
                            if change == Change::Successor && writes.len() == 1 {
                                rows.push(progressed_row(10030, 1, true));
                            }
                        }
                    }
                    if change == Change::RejectRole {
                        let mut value = role_data(&codec);
                        value["rid"] = json!(8);
                        stream
                            .write_all(&frame(&codec, 10301, &value))
                            .await
                            .unwrap();
                    }
                    if mode == Mode::Chest {
                        json!({"code":u8::from(!rejection),"msg":"","activity":if change==Change::RejectWrongId {0}else{25}})
                    } else {
                        json!({if mode==Mode::Achievement {"code"}else{"flag"}:u8::from(!rejection),"msg":"","id":if change==Change::RejectWrongId {0}else{values["id"].as_u64().unwrap()}})
                    }
                } else {
                    panic!("unexpected native query {command}")
                };
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if changed && command == mode.query() {
                    if change == Change::NativeTail {
                        body.push(99);
                    }
                    if change == Change::NativeTruncated {
                        body.truncate(body.len() - 1);
                    }
                }
                if changed && change == Change::BadClock && command == 1199 {
                    body.truncate(1);
                }
                let response = codec::frame(command, &body).unwrap();
                if command == mode.command() && change == Change::PrefixAck {
                    stream
                        .write_all(&response[..response.len() - 1])
                        .await
                        .unwrap();
                    break;
                }
                if stream.write_all(&response).await.is_err() {
                    break;
                }
                if command == 1199 {
                    last_clock = Some((
                        value["time"].as_u64().unwrap() as u32,
                        std::time::Instant::now(),
                    ));
                }
                value.take();
            }
            assert_eq!(
                durable_clock_observed,
                [Change::FrozenClock, Change::MovingClock].contains(&change),
                "task/chest native sample at the held SQL boundary"
            );
            writes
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
        let result = tokio::task::spawn_blocking(move || {
            DURABLE_BOUNDARY.with(|slot| {
                *slot.borrow_mut() = Some((
                    prepared,
                    Box::new(move || {
                        lock_start.send(()).unwrap();
                        wait_ready.recv().unwrap();
                    }),
                ))
            });
            let result = tokio::runtime::Handle::current().block_on(async {
                invoke(
                    &Engine::new(&run_session, &run_journal, &who, &cancel).unwrap(),
                    mode,
                    change,
                )
                .await
            });
            DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            result
        })
        .await
        .unwrap();
        session.close().await;
        lock_thread.join().unwrap();
        let writes = server.await.unwrap();
        assert_eq!(
            rows_for(&path, &foreign),
            original,
            "all11 foreign receipt columns stay byte-equal"
        );
        Run {
            result,
            writes,
            path,
            _folder: folder,
        }
    }
    fn assert_unsent(run: &Run, mode: Mode, change: Change) {
        assert_eq!(
            run.result.kind,
            Kind::Failed,
            "{mode:?} {change:?}: {}",
            run.result.detail
        );
        assert_eq!(run.result.done, 0, "{mode:?} {change:?}");
        assert!(run.writes.is_empty(), "{mode:?} {change:?}");
        assert_eq!(states(run), vec!["not_sent"], "{mode:?} {change:?}");
        assert!(run
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true && row["attempted"] == false));
        assert!(Journal::new(&run.path)
            .ensure_clear(&identity(), mode.task())
            .is_ok());
    }
    #[tokio::test]
    async fn real_sqlite_reserve_and_attempted_waits_protect_each_native_reward_scope() {
        for mode in [Mode::Daily, Mode::Achievement, Mode::Chest] {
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
                    assert_unsent(&wait_fixture(mode, prepared, change).await, mode, change);
                }
                let run = wait_fixture(mode, prepared, Change::Stable).await;
                assert_ne!(
                    run.result.kind,
                    Kind::Failed,
                    "{mode:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.result.done, 1);
                assert_eq!(run.writes.len(), 1);
                assert_eq!(states(&run), vec!["confirmed"]);
            }
        }
    }
    #[tokio::test]
    async fn selected_task_time_progress_and_dynamic_successors_are_not_retargeted_while_waiting() {
        for mode in [Mode::Daily, Mode::Achievement] {
            for prepared in [false, true] {
                for change in [
                    Change::Time,
                    Change::ProgressTarget,
                    Change::ProgressRegression,
                ] {
                    assert_unsent(&wait_fixture(mode, prepared, change).await, mode, change);
                }
                for change in [Change::ProgressGrowth, Change::Unrelated, Change::Reorder] {
                    let run = wait_fixture(mode, prepared, change).await;
                    assert_ne!(
                        run.result.kind,
                        Kind::Failed,
                        "{mode:?} {change:?}: {}",
                        run.result.detail
                    );
                    assert_eq!(run.result.done, 1);
                    assert_eq!(run.writes.len(), 1);
                }
            }
        }
        for prepared in [false, true] {
            assert_unsent(
                &wait_fixture(Mode::Achievement, prepared, Change::FinishTime).await,
                Mode::Achievement,
                Change::FinishTime,
            );
            let run = wait_fixture(Mode::Achievement, prepared, Change::Successor).await;
            assert_eq!(run.result.kind, Kind::Completed, "{}", run.result.detail);
            assert_eq!(run.result.done, 3);
            assert_eq!(
                run.writes,
                vec![
                    json!({"id":10010}),
                    json!({"id":10020}),
                    json!({"id":10030})
                ]
            );
        }
    }
    #[tokio::test]
    async fn credited_rows_cannot_reset_behind_equal_totals_or_expand_the_initial_chest_plan() {
        for prepared in [false, true] {
            for change in [Change::CreditReset, Change::CreditSwap, Change::Claimed] {
                assert_unsent(
                    &wait_fixture(Mode::Chest, prepared, change).await,
                    Mode::Chest,
                    change,
                );
            }
            for change in [
                Change::CreditGrowth,
                Change::CreditCross,
                Change::MissingUncredited,
            ] {
                let run = wait_fixture(Mode::Chest, prepared, change).await;
                assert_ne!(
                    run.result.kind,
                    Kind::Failed,
                    "{change:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.result.done, 1);
                assert_eq!(run.writes, vec![json!({"activity":25})]);
                if change == Change::MissingUncredited {
                    assert_eq!(run.result.kind, Kind::Deferred);
                }
            }
        }
        let run = wait_fixture(Mode::Chest, true, Change::CreditRollback).await;
        assert_eq!(run.result.kind, Kind::Failed);
        assert_eq!(run.result.done, 0);
        assert_eq!(run.writes.len(), 1);
        assert_eq!(states(&run), vec!["attempted"]);
    }
    #[tokio::test]
    async fn matched_refusals_need_original_context_and_incomplete_acks_remain_attempted() {
        for mode in [Mode::Daily, Mode::Achievement, Mode::Chest] {
            for change in [
                Change::Reject,
                Change::RejectWrongId,
                Change::RejectRole,
                Change::RejectNative,
                Change::PrefixAck,
            ] {
                let run = wait_fixture(mode, true, change).await;
                assert_eq!(run.result.kind, Kind::Failed, "{mode:?} {change:?}");
                assert_eq!(run.result.done, 0);
                assert_eq!(run.writes.len(), 1);
                assert_eq!(run.result.basic_write_unresolved(), change != Change::Reject);
                assert_eq!(
                    states(&run),
                    vec![if change == Change::Reject {
                        "rejected"
                    } else {
                        "attempted"
                    }],
                    "{mode:?} {change:?}: {}",
                    run.result.detail
                );
            }
        }
    }
    #[tokio::test]
    async fn cancellation_and_monotonic_clock_waits_keep_live_capabilities_and_prior_counts() {
        for mode in [Mode::Daily, Mode::Achievement, Mode::Chest] {
            assert_unsent(
                &wait_fixture(mode, true, Change::CancelPreflight).await,
                mode,
                Change::CancelPreflight,
            );
            assert_unsent(
                &wait_fixture(mode, true, Change::FrozenClock).await,
                mode,
                Change::FrozenClock,
            );
            let stable = wait_fixture(mode, true, Change::MovingClock).await;
            assert_ne!(stable.result.kind, Kind::Failed, "{}", stable.result.detail);
            assert_eq!(stable.result.done, 1);
            let unsaved = wait_fixture(mode, true, Change::CancelSaveFail).await;
            assert_eq!(unsaved.result.kind, Kind::Failed);
            assert!(unsaved.writes.is_empty());
            assert_eq!(states(&unsaved), vec!["attempted"]);
            assert!(unsaved.result.detail.contains("未发送凭据保存失败"));
        }
        for mode in [Mode::Daily, Mode::Achievement] {
            let run = wait_fixture(mode, true, Change::SecondNative).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert_eq!(run.result.done, 1);
            assert_eq!(run.writes.len(), 1);
            let states = states(&run);
            assert_eq!(
                states
                    .iter()
                    .filter(|state| state.as_str() == "confirmed")
                    .count(),
                1
            );
            assert_eq!(
                states
                    .iter()
                    .filter(|state| state.as_str() == "not_sent")
                    .count(),
                1
            );
        }
    }
    #[tokio::test]
    async fn reopened_reserved_or_prepared_reward_rows_keep_original_cycle_and_day_fences() {
        for mode in [Mode::Daily, Mode::Achievement, Mode::Chest] {
            for prepared in [false, true] {
                for next_day in [false, true] {
                    let folder = tempfile::tempdir().unwrap();
                    let path = folder.path().join("receipts.sqlite3");
                    let journal = Journal::new(&path);
                    let who = identity();
                    let before = snapshot_value(mode, &seed_rows(mode));
                    let time = NOW - if next_day { 86400 } else { 0 };
                    let mut permit = journal
                        .reserve(&who, mode.action(), "original-cycle", time.into(), &before)
                        .unwrap();
                    if prepared {
                        permit.prepare_send(time.into()).unwrap();
                    }
                    drop(permit);
                    let saved = rows_for(&path, &who);
                    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let address = listener.local_addr().unwrap();
                    let server = tokio::spawn(async move {
                        let (mut stream, _) = listener.accept().await.unwrap();
                        let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
                        stream.read_exact(&mut preamble).await.unwrap();
                        let mut rest = vec![];
                        stream.read_to_end(&mut rest).await.unwrap();
                        rest
                    });
                    let cancel = CancellationToken::new();
                    let session = Session::connect(
                        address,
                        Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                        &cancel,
                    )
                    .await
                    .unwrap();
                    let reopened = Journal::new(&path);
                    let engine = Engine::new(&session, &reopened, &who, &cancel).unwrap();
                    let result = invoke(&engine, mode, Change::Stable).await;
                    assert_eq!(result.kind, Kind::Failed);
                    assert_eq!(result.done, 0);
                    session.close().await;
                    assert!(server.await.unwrap().is_empty());
                    assert_eq!(rows_for(&path, &who), saved);
                }
            }
        }
    }
    #[tokio::test]
    async fn already_cancelled_or_invalid_options_stop_before_reads_or_receipt_creation() {
        for mode in [Mode::Daily, Mode::Achievement, Mode::Chest] {
            for invalid in [false, true] {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("receipts.sqlite3");
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = listener.local_addr().unwrap();
                let server = tokio::spawn(async move {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
                    stream.read_exact(&mut preamble).await.unwrap();
                    let mut rest = vec![];
                    stream.read_to_end(&mut rest).await.unwrap();
                    rest
                });
                let cancel = CancellationToken::new();
                let session = Session::connect(
                    address,
                    Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                    &cancel,
                )
                .await
                .unwrap();
                if !invalid {
                    cancel.cancel();
                }
                let journal = Journal::new(&path);
                let who = identity();
                let engine = Engine::new(&session, &journal, &who, &cancel).unwrap();
                let result = if invalid {
                    if mode == Mode::Chest {
                        engine.chests(false, 25, &role()).await
                    } else {
                        engine
                            .task_rewards(false, 51, mode == Mode::Achievement, &role())
                            .await
                    }
                } else {
                    invoke(&engine, mode, Change::Stable).await
                };
                assert_eq!(result.kind, Kind::Failed);
                assert_eq!(result.done, 0);
                session.close().await;
                assert!(server.await.unwrap().is_empty());
                assert!(!path.exists());
            }
        }
    }
    #[test]
    fn native_target_progress_is_normalized_but_cycle_and_credited_identity_never_regress() {
        let old = state(
            snapshot_value(Mode::Daily, &[progressed_row(90000, 1, false)]),
            false,
        )
        .unwrap();
        let before = &old[&90000];
        let mut grown = before.clone();
        grown.progress[0].value += 1;
        assert!(preserves_ready(before, &grown));
        grown.accept_time = Some(99);
        assert!(!preserves_ready(before, &grown));
        let mut credited = progressed_row(90000, 2, false);
        let before = json!({"quest_list":[credited.clone()]});
        credited["accept_time"] = json!(99);
        assert!(preserves_credited(&before, &json!({"quest_list":[credited]})).is_err());
        let mut future = progressed_row(10010, 1, true);
        for time in [0, 1, NOW - 1, NOW + 86400] {
            future["end_time"] = json!(time);
            assert_eq!(
                ready(
                    &state(json!({"feat_list":[future.clone()]}), true).unwrap(),
                    true
                ),
                vec![10010]
            );
        }
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        RemoveTarget,
        RemoveOthers,
        WrongId,
        NoProgress,
        RegressPrior,
        Partial,
        Eof,
        Reject,
    }
    fn row(id: u32, finish: u8, achievements: bool) -> Value {
        let mut row = json!({"id":id,"finish":finish,"progress":[]});
        if achievements {
            row["end_time"] = json!(0);
            row["finish_time"] = json!(10);
        } else {
            row["accept_time"] = json!(10);
        }
        row
    }
    async fn fixture(
        achievements: bool,
        fault: Fault,
        dry: bool,
        maximum: u8,
    ) -> (ResultSummary, Vec<u32>, tempfile::TempDir) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut claimed = vec![];
            let mut signature = None;
            let mut index = 0;
            let anchor = std::time::Instant::now();
            let initial = if achievements { 10010 } else { 90000 };
            let query = if achievements { 16400 } else { 10400 };
            let command = if achievements { 16402 } else { 10406 };
            let mut rows = vec![
                row(initial, 1, achievements),
                row(initial + 1, 1, achievements),
            ];
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let Some((cmd, values)) = signed(&codec, &bytes, &mut signature, &mut index) else {
                    continue;
                };
                let value = if cmd == 1199 {
                    if index == 1 {
                        stream.write_all(&role_frame(&codec)).await.unwrap();
                    }
                    json!({"time":1793621877u32+anchor.elapsed().as_secs() as u32})
                } else if cmd == query {
                    json!({if achievements {"feat_list"}else{"quest_list"}:rows})
                } else if cmd == command {
                    let id = u32::from_be_bytes(bytes[2..6].try_into().unwrap());
                    assert_eq!(values, json!({"id":id}));
                    claimed.push(id);
                    if fault == Fault::Eof {
                        break;
                    }
                    if fault != Fault::NoProgress
                        && fault != Fault::Reject
                        && !(fault == Fault::Partial && claimed.len() > 1)
                    {
                        rows.iter_mut().find(|row| row["id"] == id).unwrap()["finish"] = json!(2);
                    }
                    if fault == Fault::RemoveTarget {
                        rows.retain(|row| row["id"] != id);
                    }
                    if fault == Fault::RemoveOthers {
                        rows.clear();
                    }
                    if fault == Fault::RegressPrior && claimed.len() > 1 {
                        rows[0]["finish"] = json!(1);
                    }
                    json!({if achievements {"code"}else{"flag"}:if fault==Fault::Reject {0}else{1},
                            "id":if fault==Fault::WrongId {id+10}else{id},"msg":""})
                } else {
                    panic!("unexpected {cmd}")
                };
                let body =
                    codec::encode_fields(&codec.schema.recv[&cmd.to_string()], &value, 0).unwrap();
                stream
                    .write_all(&codec::frame(cmd, &body).unwrap())
                    .await
                    .unwrap();
            }
            claimed
        });
        let cancel = CancellationToken::new();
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
        let result = engine
            .task_rewards(dry, maximum, achievements, &role())
            .await;
        session.close().await;
        (result, server.await.unwrap(), folder)
    }
    #[test]
    fn python_task_boundaries_and_known_daily_ids_match() {
        let data: Value =
            serde_json::from_str(include_str!("../../../../data/task-reward-contract.json"))
                .unwrap();
        for case in data["fixtures"].as_array().unwrap() {
            assert_eq!(
                state(case["value"].clone(), case["achievements"] == true).is_ok(),
                case["accepted"] == true,
                "{case}"
            );
        }
        let rows = state(
            json!({"quest_list":[row(12345,1,false),row(90000,1,false)]}),
            false,
        )
        .unwrap();
        assert_eq!(ready(&rows, false), vec![90000]);
    }
    #[test]
    fn activity_eligibility_uses_only_fresh_submitted_native_daily_rewards() {
        assert_eq!(
            credited_activity(json!({"quest_list":[
                row(90000,2,false),row(90001,1,false),row(90003,0,false),row(12345,2,false)
            ]}))
            .unwrap(),
            (5, 10)
        );
        for value in [
            json!({"quest_list":[]}),
            json!({"quest_list":[row(12345,2,false)]}),
            json!({"quest_list":[row(90000,3,false)]}),
            json!({"quest_list":[row(90000,2,false),row(90000,2,false)]}),
        ] {
            assert!(credited_activity(value).is_err());
        }
    }
    #[tokio::test]
    async fn reward_claims_are_bounded_and_readonly_or_zero_limit_has_no_receipts() {
        for achievements in [false, true] {
            for (dry, maximum, expected) in
                [(false, 5, 2), (false, 1, 1), (true, 5, 0), (false, 0, 0)]
            {
                let (result, claims, folder) =
                    fixture(achievements, Fault::None, dry, maximum).await;
                assert_eq!(result.done, expected);
                assert_eq!(claims.len(), expected);
                if !dry && maximum == 1 {
                    assert_eq!(result.kind, Kind::Pending);
                    assert_eq!(result.remaining_rewards, 1);
                }
                assert_ne!(result.kind, Kind::Failed);
                if expected == 0 {
                    assert!(!folder.path().join("receipts.sqlite3").exists());
                }
            }
        }
    }
    #[tokio::test]
    async fn unknown_replies_and_state_regressions_never_replay_or_erase_prior_count() {
        for achievements in [false, true] {
            for fault in [
                Fault::WrongId,
                Fault::NoProgress,
                Fault::RegressPrior,
                Fault::Partial,
                Fault::Eof,
                Fault::Reject,
            ] {
                let (result, claims, folder) = fixture(achievements, fault, false, 5).await;
                assert_eq!(result.kind, Kind::Failed);
                let partial = matches!(fault, Fault::RegressPrior | Fault::Partial);
                assert_eq!(result.done, usize::from(partial));
                assert_eq!(claims.len(), if partial { 2 } else { 1 });
                let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
                let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
                assert_eq!(
                    journal
                        .ensure_clear(&identity, if achievements { "feat" } else { "mainquest" })
                        .is_ok(),
                    fault == Fault::Reject
                );
            }
        }
    }
    #[tokio::test]
    async fn only_achievement_target_can_disappear_without_losing_other_active_ids() {
        let (result, claims, _) = fixture(true, Fault::RemoveTarget, false, 5).await;
        assert_eq!(result.kind, Kind::Completed);
        assert_eq!(result.done, 2);
        assert_eq!(claims.len(), 2);
        for (achievements, fault) in [(false, Fault::RemoveTarget), (true, Fault::RemoveOthers)] {
            let (result, claims, _) = fixture(achievements, fault, false, 5).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 0);
            assert_eq!(claims.len(), 1);
        }
        let before = state(json!({"feat_list":[row(10010,1,true)]}), true).unwrap();
        let after = state(json!({"feat_list":[]}), true).unwrap();
        assert!(confirmed_after(
            &before,
            &after,
            10010,
            &BTreeSet::new(),
            true
        ));
    }
    #[test]
    fn confirmed_after_allows_cleared_progress_when_daily_task_finishes() {
        let before = state(
            json!({"quest_list":[{"id":90000,"finish":1,"accept_time":100,"progress":[{"id":1,"finish":1,"target":1,"target_val":1,"value":1,"ext_data":[]}]}]}),
            false,
        )
        .unwrap();
        let after = state(
            json!({"quest_list":[{"id":90000,"finish":2,"accept_time":100,"finish_time":200,"progress":[]}]}),
            false,
        )
        .unwrap();
        assert!(confirmed_after(
            &before,
            &after,
            90000,
            &BTreeSet::new(),
            false
        ));
    }
}

#[path = "dispatch_read_daily.rs"]
pub(crate) mod dispatch_actor_read;
