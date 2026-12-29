use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    login::gateway::Role,
    receipts::FreeAction,
    run_scope::{Constraints, RunScope},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Contract {
    schema: u8,
    rules: Vec<(u32, u32)>,
}
fn rules() -> Result<BTreeMap<u32, u32>, String> {
    let contract: Contract =
        serde_json::from_str(include_str!("../../../../data/drama-rewards.json"))
            .map_err(|_| "副本通關獎勵配置不可用")?;
    if contract.schema != 1 || contract.rules.len() != 72 {
        return Err("副本通關獎勵配置版本或数量无效".into());
    }
    let mut rows = BTreeMap::new();
    let mut previous_threshold = 0;
    for (index, (id, threshold)) in contract.rules.into_iter().enumerate() {
        if id != index as u32 + 1
            || threshold <= previous_threshold
            || rows.insert(id, threshold).is_some()
        {
            return Err("副本通關獎勵配置身份、关卡或重复条目无效".into());
        }
        previous_threshold = threshold;
    }
    Ok(rows)
}
pub(crate) fn valid_reward_id(id: u32) -> bool {
    rules().is_ok_and(|rows| rows.contains_key(&id))
}
fn claimed(value: Value, rules: &BTreeMap<u32, u32>) -> Result<BTreeSet<u32>, String> {
    #[derive(Deserialize)]
    struct State {
        list: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        id: u8,
    }
    let state: State = serde_json::from_value(value).map_err(|_| "副本通關獎勵已领列表不完整")?;
    let mut ids = BTreeSet::new();
    for row in state.list {
        let id = u32::from(row.id);
        if !rules.contains_key(&id) || !ids.insert(id) {
            return Err("副本通關獎勵已领身份未知或重复".into());
        }
    }
    Ok(ids)
}
fn progress(value: &Value) -> Result<u32, String> {
    serde_json::from_value(value.get("max_dun_id").cloned().unwrap_or(Value::Null))
        .map_err(|_| "副本通关进度未确认")
        .map_err(Into::into)
}
fn ready(maximum: u32, claimed: &BTreeSet<u32>, rules: &BTreeMap<u32, u32>) -> Vec<u32> {
    rules
        .iter()
        .filter(|(id, threshold)| maximum >= **threshold && !claimed.contains(*id))
        .map(|(id, _)| *id)
        .collect()
}
fn snapshot(maximum: u32, claimed: &BTreeSet<u32>) -> Value {
    json!({"max_dun_id":maximum,"list":claimed.iter().map(|id|json!({"id":id})).collect::<Vec<_>>()})
}
fn protects(
    maximum: u32,
    current: &BTreeSet<u32>,
    fresh_maximum: u32,
    fresh: &BTreeSet<u32>,
) -> Result<(), String> {
    if fresh_maximum < maximum || current != fresh {
        return Err("副本通關獎勵原定已领集合或通关进度变化，未发送".into());
    }
    Ok(())
}
impl Engine<'_> {
    async fn drama_snapshot(
        &self,
        scope: &RunScope,
        constraints: &Constraints,
        rules: &BTreeMap<u32, u32>,
    ) -> Result<(u32, BTreeSet<u32>), String> {
        let have = claimed(self.basic_read(scope, constraints, 13008).await?, rules)?;
        let maximum = progress(&self.basic_read(scope, constraints, 13000).await?)?;
        Ok((maximum, have))
    }
    pub async fn drama(&self, dry: bool, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("dramabox");
        let work = async {
            if !dry {
                self.journal.ensure_clear_with_approval(self.identity, "dramabox", self.full_approval)?;
            }
            let (scope, constraints) = self.basic_scope(role).await?;
            let rules = rules()?;
            let (mut maximum, mut current) = self.drama_snapshot(&scope, &constraints, &rules).await?;
            let mut checked = self.basic_guard(&scope, &constraints).await?;
            let due = ready(maximum, &current, &rules);
            result.remaining_rewards = due.len();
            result.evidence.push(json!({"command":13008,
                "reply":snapshot(maximum,&current),"progressCommand":13000,"remainingReady":due}));
            result.observations.push(Observation {
                label: "副本通關獎勵".into(),
                state: if due.is_empty() {
                    ObservationState::Info
                } else {
                    ObservationState::Ready
                },
                detail: format!(
                    "最高通关 {maximum}；已领 {} 项，可领 {} 项",
                    current.len(),
                    due.len()
                ),
            });
            if dry {
                result.kind = Kind::Queried;
                result.remaining_rewards = due.len();
                result.detail = format!("副本通關獎勵可领 {} 项；仅查询", due.len());
                return Ok::<(), String>(());
            }
            for id in due {
                let now = checked.server_time();
                let before = snapshot(maximum, &current);
                #[cfg(test)]
                guarded_fixture::durable_boundary(guarded_fixture::Mode::Drama, false);
                let mut permit = self.journal.reserve(
                    self.identity,
                    FreeAction::DramaReward(id),
                    "permanent",
                    now,
                    &before,
                )?;
                #[cfg(test)]
                guarded_fixture::durable_boundary(guarded_fixture::Mode::Drama, true);
                permit.prepare_send(now)?;
                let preflight = async {
                    let (fresh_maximum, fresh) = self.drama_snapshot(&scope, &constraints, &rules).await?;
                    protects(maximum, &current, fresh_maximum, &fresh)?;
                    if !ready(fresh_maximum, &fresh, &rules).contains(&id) {
                        return Err("副本通關獎勵原定目标已不可领，未发送".into());
                    }
                    let guard = self.basic_guard(&scope, &constraints).await?;
                    Ok::<_,String>((fresh_maximum, fresh, guard))
                }.await;
                let (protected_maximum, protected, guard) = match preflight {
                    Ok(checked) => checked,
                    Err(cause) => return Err(Self::basic_unsent(&mut permit, &mut result, 13009, cause)),
                };
                result
                    .evidence
                    .push(json!({"command":13009,"id":id,"limitDungeon":rules[&id],
                    "attempted":true,"confirmed":false}));
                let index = result.evidence.len()-1;
                #[cfg(test)]
                guarded_fixture::handoff_boundary(guarded_fixture::Mode::Drama);
                let packet = match permit.send_prepared_guarded(self.session, &guard, self.cancel).await {
                    Ok(packet) => packet,
                    Err(cause) => {
                        result.evidence[index]["notSent"] = json!(cause.not_sent);
                        result.evidence[index]["attempted"] = json!(!cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack = Self::ack(packet)?;
                if ack["id"].as_u64() != Some(u64::from(id)) {
                    return Err("副本通關獎勵应答身份不符，未重发".into());
                }
                if ack["code"].as_u64() == Some(0) {
                    let (after_maximum, fresh) = self.drama_snapshot(&scope, &constraints, &rules).await?;
                    protects(protected_maximum, &protected, after_maximum, &fresh)?;
                    let observed = self.basic_guard(&scope, &constraints).await?;
                    permit.reject(&json!({"before":before,"preflight":snapshot(protected_maximum,&protected),
                        "ack":ack,"after":snapshot(after_maximum,&fresh),"wireScope":observed.evidence()}))?;
                    return Err("副本通關獎勵领取被拒绝，未继续".into());
                }
                if ack["code"].as_u64() != Some(1) {
                    return Err("副本通關獎勵领取结果未确认，未重发".into());
                }
                let (after_maximum, fresh) = self.drama_snapshot(&scope, &constraints, &rules).await?;
                checked = self.basic_guard(&scope, &constraints).await?;
                let mut expected = protected.clone();
                expected.insert(id);
                if fresh != expected || after_maximum < protected_maximum {
                    return Err("副本通關獎勵新已领列表未确认或其他条目变化，未重发".into());
                }
                let after = snapshot(after_maximum, &fresh);
                permit.confirm(&json!({"before":before,"preflight":snapshot(protected_maximum,&protected),
                    "ack":ack,"after":after,"wireScope":checked.evidence()}))?;
                *result.evidence.last_mut().unwrap() = json!({"command":13009,"id":id,
                    "attempted":true,"confirmed":true,"after":after});
                current = fresh;
                maximum = after_maximum;
                result.done += 1;
                result.remaining_rewards -= 1;
                result.observations[0].state = if result.remaining_rewards > 0 {
                    ObservationState::Ready
                } else {
                    ObservationState::Info
                };
                result.observations[0].detail = format!(
                    "最高通关 {maximum}；已领 {} 项，可领 {} 项",
                    current.len(),
                    result.remaining_rewards
                );
            }
            let remaining=ready(maximum,&current,&rules);
            result.remaining_rewards=remaining.len();
            result.kind = if !remaining.is_empty() {
                Kind::Pending
            } else if result.done > 0 {
                Kind::Completed
            } else {
                Kind::Ready
            };
            result.detail = format!("副本通關獎勵独立确认 {} 项", result.done);
            result.observations[0].state = if remaining.is_empty() {ObservationState::Info}else{ObservationState::Ready};
            result.observations[0].detail =
                format!("最高通关 {maximum}；已领 {} 项，仍可领 {} 项", current.len(),remaining.len());
            if !remaining.is_empty() {result.detail.push_str("；新增通关奖励保留到下一轮，未扩大本轮目标");}
            result.evidence.push(json!({"remainingReady":remaining}));
            Ok(())
        }
        .await;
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

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        WrongId,
        Reject,
        NoProgress,
        RegressPrior,
        ExtraReward,
        Partial,
        Eof,
        NewDay,
        CancelSecond,
        Duplicate,
        Unknown,
        Already,
        CancelBefore,
    }
    const NOW: u32 = 1793621877;
    async fn fixture(
        fault: Fault,
        dry: bool,
    ) -> (ResultSummary, Vec<u32>, tempfile::TempDir, Journal) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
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
            let mut commands = vec![];
            let mut received = vec![];
            let mut claims = match fault {
                Fault::Already => vec![1, 2],
                Fault::RegressPrior => vec![1],
                Fault::Duplicate => vec![1, 1],
                Fault::Unknown => vec![250],
                _ => vec![],
            };
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let Some((command, _)) =
                    guarded_fixture::decode(&codec, &bytes, &mut signature, &mut index)
                else {
                    continue;
                };
                commands.push(command);
                let value = match command {
                    1199 => json!({"time":NOW+anchor.elapsed().as_secs() as u32}),
                    13008 => {
                        json!({"list":claims.iter().map(|id|json!({"id":id})).collect::<Vec<_>>()})
                    }
                    13000 => json!({"mode":1,"chapter_id":1,"dun_id":10100,"status":1,
                        "is_first":0,"cool_time":0,"max_dun_id":10100,"auto_num":0,"auto_num_max":0,"mode_list":[]}),
                    13009 => {
                        let mut position = 0;
                        let body = codec::decode_fields(
                            &codec.schema.send["13009"],
                            &bytes[2..],
                            &mut position,
                            0,
                        )
                        .unwrap();
                        assert_eq!(position, bytes.len() - 2);
                        let id = body["id"].as_u64().unwrap() as u32;
                        received.push(id);
                        if fault == Fault::Eof {
                            break;
                        }
                        if fault == Fault::CancelSecond && received.len() == 2 {
                            server_cancel.cancel();
                            break;
                        }
                        if ![Fault::Reject, Fault::NoProgress].contains(&fault)
                            && !(fault == Fault::Partial && received.len() > 1)
                        {
                            claims.push(id);
                        }
                        if fault == Fault::RegressPrior {
                            claims.retain(|id| *id != 1);
                        }
                        if fault == Fault::ExtraReward {
                            claims.push(3);
                        }
                        json!({"code":if fault == Fault::Reject {0}else{1},"msg":"",
                            "id":if fault == Fault::WrongId {id+1}else{id}})
                    }
                    _ => panic!("unexpected command {command}"),
                };
                if fault == Fault::NewDay && !received.is_empty() {
                    stream
                        .write_all(&codec::frame(1199, &(NOW + 86400).to_be_bytes()).unwrap())
                        .await
                        .unwrap();
                }
                let body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .unwrap();
            }
            (commands, received)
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
        let result = engine.drama(dry, &guarded_fixture::role()).await;
        if result.kind == Kind::Failed
            && ![
                Fault::Reject,
                Fault::Duplicate,
                Fault::Unknown,
                Fault::CancelBefore,
            ]
            .contains(&fault)
            && !dry
        {
            let reopened = Journal::new(&folder.path().join("receipts.sqlite3"));
            let restarted = Engine::new(&session, &reopened, &identity, &cancel)
                .unwrap()
                .drama(false, &guarded_fixture::role())
                .await;
            assert_eq!(restarted.kind, Kind::Failed);
            assert_eq!(restarted.done, 0);
            assert!(restarted.detail.contains("未确认"));
        }
        session.close().await;
        let (commands, received) = server.await.unwrap();
        assert!(commands
            .iter()
            .all(|id| [1199, 13008, 13000, 13009].contains(id)));
        assert_eq!(
            commands.iter().filter(|id| **id == 13009).count(),
            received.len()
        );
        (result, received, folder, journal)
    }
    #[test]
    fn python_threshold_plans_and_invalid_lists_match() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../../data/drama-contract.json")).unwrap();
        let rules = rules().unwrap();
        assert_eq!(rules.len(), 72);
        assert_eq!(rules[&1], 10010);
        assert_eq!(rules[&72], 150400);
        for case in contract["plans"].as_array().unwrap() {
            let ids = claimed(json!({"list":case["claimed"]}), &rules).unwrap();
            let expected: Vec<u32> = serde_json::from_value(case["ready"].clone()).unwrap();
            assert_eq!(
                ready(case["maximum"].as_u64().unwrap() as u32, &ids, &rules),
                expected,
                "{case}"
            );
        }
        for case in contract["rejected"].as_array().unwrap() {
            assert!(claimed(case.clone(), &rules).is_err(), "{case}");
        }
        assert!(claimed(json!({"list":[{"id":250}]}), &rules).is_err());
        assert!(progress(&json!({})).is_err());
        assert!(progress(&json!({"max_dun_id":true})).is_err());
        assert!(progress(&json!({"max_dun_id":-1})).is_err());
        assert_eq!(progress(&json!({"max_dun_id":0})).unwrap(), 0);
        assert!(valid_reward_id(1));
        assert!(!valid_reward_id(0));
        assert!(!valid_reward_id(73));
    }
    #[tokio::test]
    async fn fresh_claim_difference_is_used_and_every_reward_is_independently_confirmed() {
        let (result, received, _folder, journal) = fixture(Fault::None, false).await;
        assert_eq!(result.kind, Kind::Completed);
        assert_eq!(result.done, 2);
        assert_eq!(received, vec![1, 2]);
        assert!(journal
            .ensure_clear(
                &crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap(),
                "dramabox"
            )
            .is_ok());
    }
    #[tokio::test]
    async fn preview_already_claimed_and_invalid_lists_never_write() {
        for (fault, dry, kind) in [
            (Fault::None, true, Kind::Queried),
            (Fault::Already, false, Kind::Ready),
            (Fault::Duplicate, false, Kind::Failed),
            (Fault::Unknown, false, Kind::Failed),
            (Fault::CancelBefore, false, Kind::Failed),
        ] {
            let (result, received, folder, _) = fixture(fault, dry).await;
            assert_eq!(result.kind, kind);
            assert_eq!(result.done, 0);
            assert!(received.is_empty());
            assert!(!folder.path().join("receipts.sqlite3").exists());
        }
    }
    #[tokio::test]
    async fn ambiguous_attempts_block_restart_and_partial_progress_is_preserved() {
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        for fault in [
            Fault::WrongId,
            Fault::NoProgress,
            Fault::RegressPrior,
            Fault::ExtraReward,
            Fault::Partial,
            Fault::Eof,
            Fault::NewDay,
            Fault::CancelSecond,
        ] {
            let (result, received, folder, _) = fixture(fault, false).await;
            let partial = [Fault::Partial, Fault::CancelSecond].contains(&fault);
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, usize::from(partial));
            assert_eq!(
                result.remaining_rewards,
                if partial || fault == Fault::RegressPrior {
                    1
                } else {
                    2
                }
            );
            assert_eq!(received.len(), if partial { 2 } else { 1 });
            let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
            assert!(journal.ensure_clear(&identity, "dramabox").is_err());
        }
        let (result, received, _folder, journal) = fixture(Fault::Reject, false).await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(received.len(), 1);
        assert!(journal.ensure_clear(&identity, "dramabox").is_ok());
    }
}

#[cfg(test)]
pub(super) mod guarded_fixture {
    use super::*;
    use crate::{
        codec::{self, Codec},
        receipts::Journal,
        transport::{Effect, RequestSpec, Session},
    };
    use std::{cell::RefCell, sync::Arc, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;

    pub(in crate::free_rewards) const NOW: u32 = 1793621877;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::free_rewards) enum Mode {
        Drama,
        Hallows,
        SevenTask,
        SevenLevel,
    }
    impl Mode {
        fn task(self) -> &'static str {
            match self {
                Self::Drama => "dramabox",
                Self::Hallows => "hallows",
                Self::SevenTask => "7goal",
                Self::SevenLevel => "7goallev",
            }
        }
        fn action(self) -> FreeAction {
            match self {
                Self::Drama => FreeAction::DramaReward(1),
                Self::Hallows => FreeAction::HallowsTask(101),
                Self::SevenTask => FreeAction::SevenGoalTask(2, 211),
                Self::SevenLevel => FreeAction::SevenGoalLevel(2, 2),
            }
        }
        fn queries(self) -> &'static [u16] {
            match self {
                Self::Drama => &[13008, 13000],
                Self::Hallows => &[24100, 24120, 24128],
                Self::SevenTask => &[13604],
                Self::SevenLevel => &[13604, 13607],
            }
        }
        async fn run(self, engine: &Engine<'_>, role: &Role) -> ResultSummary {
            match self {
                Self::Drama => engine.drama(false, role).await,
                Self::Hallows => engine.hallows(false, true, 2, role).await,
                Self::SevenTask => engine.seven_goals(false, 2, false, role).await,
                Self::SevenLevel => engine.seven_goals(false, 2, true, role).await,
            }
        }
    }
    type Hook = Box<dyn FnOnce()>;
    std::thread_local! {
        static DURABLE:RefCell<Option<(Mode,bool,Hook)>>=const {RefCell::new(None)};
        static HANDOFF:RefCell<Option<(Mode,Hook)>>=const {RefCell::new(None)};
    }
    pub(in crate::free_rewards) fn durable_boundary(mode: Mode, prepared: bool) {
        DURABLE.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot
                .as_ref()
                .is_some_and(|(wanted, stage, _)| *wanted == mode && *stage == prepared)
            {
                let (_, _, hook) = slot.take().unwrap();
                hook();
            }
        });
    }
    pub(in crate::free_rewards) fn handoff_boundary(mode: Mode) {
        HANDOFF.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|(wanted, _)| *wanted == mode) {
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
            level: 70,
        }
    }
    pub(in crate::free_rewards) fn role_data(codec: &Codec) -> Value {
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
    pub(in crate::free_rewards) fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap(),
        )
        .unwrap()
    }
    pub(in crate::free_rewards) fn decode(
        codec: &Codec,
        bytes: &[u8],
        signature: &mut Option<Value>,
        index: &mut u32,
    ) -> Option<(u16, Value)> {
        let command = u16::from_be_bytes([bytes[0], bytes[1]]);
        let mut at = 0;
        let values = codec::decode_fields(
            &codec.schema.send[&command.to_string()],
            &bytes[2..],
            &mut at,
            0,
        )
        .unwrap();
        assert_eq!(at, bytes.len() - 2);
        if command == 1197 {
            *index += 1;
            assert_eq!(values["idx"], *index);
            assert!(signature.replace(values).is_none());
            return None;
        }
        let signed = signature.take().expect("signed progress reward request");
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
    pub(in crate::free_rewards) fn adapted(frames: &[Value], queries: &[u16]) -> Vec<Value> {
        let mut output = Vec::new();
        let mut current: BTreeMap<u16, Value> = BTreeMap::new();
        for step in frames {
            let command = step["command"].as_u64().unwrap() as u16;
            if [24122, 24130, 13606, 13608].contains(&command) {
                for query in queries {
                    output.push(
                        current
                            .get(query)
                            .expect("original preclaim snapshot")
                            .clone(),
                    );
                }
            }
            output.push(step.clone());
            if queries.contains(&command) {
                current.insert(command, step.clone());
            }
            if [24122, 24130, 13606, 13608].contains(&command)
                && (step["reply"]["code"] == 0 || step["reply"]["flag"] == 0)
            {
                for query in queries {
                    output.push(current.get(query).unwrap().clone());
                }
            }
        }
        output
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
        Back,
        BadClock,
        Selected,
        Context,
        NewRows,
        Natural,
        Period,
        EndTime,
        Goal,
        Regress,
        MovingClock,
        FrozenClock,
        Cancel,
        CancelSave,
        CancelPreflight,
        QueueRole,
        QueueDay,
        QueueCancel,
        Expiry,
        QueueExpiry,
        SetupDelay,
        Reject,
        RefusalContext,
        RefusalRole,
        Eof,
        Prefix,
        CancelAfter,
        Second,
        OldClaimedStable,
        OldClaimedRegression,
        Crash { prepared: bool, next_day: bool },
    }
    impl Change {
        fn queued(self) -> bool {
            matches!(
                self,
                Self::QueueRole | Self::QueueDay | Self::QueueCancel | Self::QueueExpiry
            )
        }
        fn short(self) -> bool {
            matches!(self, Self::Expiry | Self::QueueExpiry | Self::SetupDelay)
        }
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    type Stored = (
        String,
        String,
        String,
        String,
        String,
        i64,
        String,
        String,
        Option<String>,
        i64,
        i64,
    );
    fn rows(path: &std::path::Path, owner: &str) -> Vec<Stored> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut query=db.prepare("SELECT id,identity,task,action,cycle,day,state,before_json,after_json,created,updated FROM free_reward_receipts WHERE identity=? ORDER BY id").unwrap();
        let output = query
            .query_map([owner], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                ))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        output
    }
    fn initial(mode: Mode, maximum: u32, expiry: u32) -> BTreeMap<u16, Value> {
        match mode {
            Mode::Drama => BTreeMap::from([
                (13008, json!({"list":[]})),
                (
                    13000,
                    json!({"mode":1,"chapter_id":1,"dun_id":maximum,"status":1,"is_first":0,"cool_time":0,
                    "max_dun_id":maximum,"auto_num":0,"auto_num_max":0,"mode_list":[]}),
                ),
            ]),
            Mode::Hallows => {
                let config: Value =
                    serde_json::from_str(include_str!("../../../../data/hallows-task-rules.json"))
                        .unwrap();
                let row = |branch: &str| {
                    let target = config[branch]["101"]["target"].as_u64().unwrap();
                    json!({"list":[{"id":101,"finish":1,"target_val":target,"value":target}]})
                };
                BTreeMap::from([
                    (
                        24100,
                        json!({"hallows":(1..=3).map(|id|json!({"id":id,"step":1,"lucky":0,"lucky_endtime":0,"seal":0,
                        "add_attr":[],"skill":[],"look_id":0,"refine_lev":0})).collect::<Vec<_>>()}),
                    ),
                    (24120, row("tasks")),
                    (24128, row("magic")),
                ])
            }
            Mode::SevenTask | Mode::SevenLevel => BTreeMap::from([
                (
                    13604,
                    json!({"period":2,"cur_day":1,"end_time":expiry,"lev":3,"exp":100,
                    "list":[{"id":211,"finish":1,"target_val":1,"value":1},
                    {"id":212,"finish":if mode==Mode::SevenTask {1}else{0},"target_val":1,"value":1}]}),
                ),
                (13607, json!({"lev":3,"reward_list":[{"id":1}]})),
            ]),
        }
    }
    fn alter(mode: Mode, change: Change, state: &mut BTreeMap<u16, Value>) {
        if matches!(mode, Mode::SevenTask | Mode::SevenLevel)
            && matches!(change, Change::Period | Change::EndTime)
        {
            state.get_mut(&13604).unwrap()[if change == Change::Period {
                "period"
            } else {
                "end_time"
            }] = json!(if change == Change::Period {
                3
            } else {
                NOW + 200_000
            });
            return;
        }
        match mode {
            Mode::Drama => match change {
                Change::Selected => state.get_mut(&13008).unwrap()["list"] = json!([{"id":1}]),
                Change::NewRows => state.get_mut(&13008).unwrap()["list"] = json!([{"id":2}]),
                Change::Natural => state.get_mut(&13000).unwrap()["max_dun_id"] = json!(10100),
                _ => state.get_mut(&13000).unwrap()["max_dun_id"] = json!(0),
            },
            Mode::Hallows => match change {
                Change::Selected => state.get_mut(&24120).unwrap()["list"][0]["finish"] = json!(2),
                Change::NewRows => state.get_mut(&24120).unwrap()["list"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":102,"finish":0,"target_val":5,"value":0})),
                Change::Natural => state.get_mut(&24100).unwrap()["hallows"]
                    .as_array_mut()
                    .unwrap()
                    .reverse(),
                _ => state.get_mut(&24100).unwrap()["hallows"][0]["step"] = json!(2),
            },
            Mode::SevenTask => match change {
                Change::Selected => state.get_mut(&13604).unwrap()["list"][0]["finish"] = json!(2),
                Change::NewRows => state.get_mut(&13604).unwrap()["list"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":213,"finish":0,"target_val":1,"value":0})),
                Change::Goal => state.get_mut(&13604).unwrap()["list"][0]["target_val"] = json!(2),
                Change::Regress => state.get_mut(&13604).unwrap()["list"][0]["value"] = json!(0),
                Change::Natural => {
                    state.get_mut(&13604).unwrap()["list"][0]["value"] = json!(2);
                }
                _ => state.get_mut(&13604).unwrap()["cur_day"] = json!(2),
            },
            Mode::SevenLevel => match change {
                Change::Selected => state.get_mut(&13607).unwrap()["reward_list"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":2})),
                Change::NewRows => state.get_mut(&13607).unwrap()["reward_list"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":3})),
                Change::Natural => state.get_mut(&13604).unwrap()["exp"] = json!(101),
                _ => {
                    state.get_mut(&13604).unwrap()["lev"] = json!(4);
                    state.get_mut(&13607).unwrap()["lev"] = json!(4);
                }
            },
        }
    }
    fn expected_before(mode: Mode, change: Change, action: &FreeAction, expiry: u32) -> Value {
        let maximum = if change == Change::Second {
            10100
        } else {
            10010
        };
        let mut state = initial(mode, maximum, expiry);
        if mode == Mode::SevenTask && change == Change::Natural {
            state.get_mut(&13604).unwrap()["list"][1]["finish"] = json!(0);
        }
        if mode == Mode::SevenTask
            && matches!(
                change,
                Change::OldClaimedStable | Change::OldClaimedRegression
            )
        {
            state.get_mut(&13604).unwrap()["list"][0]["finish"] = json!(2);
        }
        let second = matches!(
            action,
            FreeAction::DramaReward(2)
                | FreeAction::HallowsMagic(101)
                | FreeAction::SevenGoalTask(2, 212)
                | FreeAction::SevenGoalLevel(2, 3)
        );
        if second {
            if matches!(change, Change::Natural | Change::NewRows) && mode != Mode::Hallows {
                alter(mode, change, &mut state);
            }
            match mode {
                Mode::Drama => state.get_mut(&13008).unwrap()["list"] = json!([{"id":1}]),
                Mode::Hallows => state.get_mut(&24120).unwrap()["list"][0]["finish"] = json!(2),
                Mode::SevenTask => {
                    state.get_mut(&13604).unwrap()["list"][0]["finish"] = json!(2);
                    if change == Change::Natural {
                        state.get_mut(&13604).unwrap()["list"][1]["finish"] = json!(1);
                    }
                }
                Mode::SevenLevel => state.get_mut(&13607).unwrap()["reward_list"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":2})),
            }
        }
        match mode {
            Mode::Drama => json!({"max_dun_id":maximum,"list":state[&13008]["list"]}),
            Mode::Hallows => {
                json!({"availability":state[&24100],"tasks":state[&24120],"magic":state[&24128]})
            }
            Mode::SevenTask | Mode::SevenLevel => {
                let id = match action {
                    FreeAction::SevenGoalTask(_, id) => *id,
                    FreeAction::SevenGoalLevel(_, id) => u32::from(*id),
                    _ => unreachable!(),
                };
                let due: Vec<u32> = if mode == Mode::SevenTask {
                    state[&13604]["list"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|row| row["finish"] == 1)
                        .map(|row| row["id"].as_u64().unwrap() as u32)
                        .collect()
                } else if second {
                    vec![3]
                } else {
                    vec![2, 3]
                };
                json!({"base":state[&13604],"levels":if mode==Mode::SevenLevel {state[&13607].clone()}else{Value::Null},
                    "selectedId":id,"remainingReady":due})
            }
        }
    }
    struct Run {
        result: ResultSummary,
        writes: Vec<(u16, u32)>,
        rows: Vec<Stored>,
        before: Vec<Stored>,
    }
    async fn fixture(mode: Mode, prepared: bool, change: Change) -> Run {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("progress.sqlite3");
        let journal = Journal::new(&path);
        let foreign = crate::spending::identity("other", "gjx", 8, "ns_301").unwrap();
        let mut old = journal
            .reserve(
                &foreign,
                FreeAction::Sign,
                "foreign-original",
                NOW.into(),
                &json!({"immutable":"foreign"}),
            )
            .unwrap();
        old.prepare_send(NOW.into()).unwrap();
        drop(old);
        let original = rows(&path, &foreign);
        if let Change::Crash { prepared, .. } = change {
            let mut owned = journal
                .reserve(
                    &identity(),
                    mode.action(),
                    "crash-original",
                    NOW.into(),
                    &json!({"immutable":"owned"}),
                )
                .unwrap();
            if prepared {
                owned.prepare_send(NOW.into()).unwrap();
            }
            drop(owned);
        }
        let before = rows(&path, &identity());
        if change == Change::CancelSave {
            rusqlite::Connection::open(&path).unwrap().execute_batch(
                "CREATE TRIGGER reject_unsent BEFORE UPDATE OF state ON free_reward_receipts WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'save-fault'); END;"
            ).unwrap();
        }
        let (start, started) = std::sync::mpsc::channel();
        let (ready, wait_ready) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (notice, mut noticed) = tokio::sync::oneshot::channel();
        let lock_path = path.clone();
        let lock = std::thread::spawn(move || {
            if started.recv().is_err() {
                return false;
            }
            let db = rusqlite::Connection::open(lock_path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            let count: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE identity=?",
                    [identity()],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(count, i64::from(prepared));
            if prepared {
                let value: String = db
                    .query_row(
                        "SELECT state FROM free_reward_receipts WHERE identity=?",
                        [identity()],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(value, "reserved");
            }
            ready.send(()).unwrap();
            notice.send(()).unwrap();
            let signaled = released.recv().is_ok();
            db.execute_batch("COMMIT").unwrap();
            assert!(signaled, "owned SQLite lock did not receive release");
            true
        });
        let (queue_ready, wait_queue) = std::sync::mpsc::channel();
        let (queue_done, queue_finished) = tokio::sync::oneshot::channel();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            if !matches!(change, Change::Crash { .. }) {
                stream
                    .write_all(&frame(&codec, 10301, &role_data(&codec)))
                    .await
                    .unwrap();
            }
            let anchor = std::time::Instant::now();
            let maximum = if change == Change::Second {
                10100
            } else {
                10010
            };
            let mut state = initial(mode, maximum, NOW + 100_000);
            if mode == Mode::SevenTask && change == Change::Natural {
                state.get_mut(&13604).unwrap()["list"][1]["finish"] = json!(0);
            }
            if mode == Mode::SevenTask
                && matches!(
                    change,
                    Change::OldClaimedStable | Change::OldClaimedRegression
                )
            {
                state.get_mut(&13604).unwrap()["list"][0]["finish"] = json!(2);
            }
            let mut changed = false;
            let mut released = Some(release);
            let mut signature = None;
            let mut index = 0;
            let mut writes = Vec::new();
            let mut short_expiry = None;
            let mut last_clock = NOW;
            let mut last_clock_at = None;
            let mut frozen = None;
            let mut resampled_clock = false;
            let mut queue_reached = false;
            let mut first_queries_after_write = 0;
            loop {
                let size = tokio::select! {
                    size=stream.read_u32()=>match size {Ok(size)=>size,Err(_)=>break},
                    held=&mut noticed,if !changed=>{
                        if held.is_err() {break;}
                        changed=true;
                        if change==Change::FrozenClock {frozen=Some(last_clock);}
                        let mut push=vec![];
                        match change {
                            Change::Rid|Change::Server|Change::Name=>{
                                let mut role=role_data(&codec);
                                match change {Change::Rid=>role["rid"]=json!(8),Change::Server=>role["srv_id"]=json!("ns_301"),_=>role["name"]=json!("Changed")};
                                push=frame(&codec,10301,&role);
                            },
                            Change::BadRole=>push=codec::frame(10301,&[0]).unwrap(),
                            Change::TailRole=>{
                                let mut body=codec::encode_fields(&codec.schema.recv["10301"],&role_data(&codec),0).unwrap();
                                body.push(99);push=codec::frame(10301,&body).unwrap();
                            },
                            Change::Day=>push=frame(&codec,1199,&json!({"time":NOW+86400})),
                            Change::Back=>push=frame(&codec,1199,&json!({"time":NOW-20})),
                            Change::BadClock=>push=codec::frame(1199,&[0]).unwrap(),
                            Change::Cancel|Change::CancelSave=>remote_cancel.cancel(),
                            Change::Selected|Change::Context|Change::NewRows|Change::Natural|
                                Change::Period|Change::EndTime|Change::Goal|Change::Regress=>alter(mode,change,&mut state),
                            _=>{},
                        }
                        if !push.is_empty() {let _=stream.write_all(&push).await;}
                        let delay=if change==Change::Expiry {
                            let expiry=short_expiry.expect("original base pins its absolute expiry");
                            Duration::from_secs(u64::from(expiry-NOW)).saturating_sub(anchor.elapsed())+Duration::from_millis(1050)
                        } else if matches!(change,Change::MovingClock|Change::FrozenClock) {Duration::from_millis(1100)}
                            else {Duration::from_millis(80)};
                        tokio::time::sleep(delay).await;
                        if matches!(change,Change::MovingClock|Change::FrozenClock) {
                            let first_at:std::time::Instant=last_clock_at.expect("initial native clock reply");
                            assert!(first_at.elapsed()>=Duration::from_secs(1));
                            let next=if change==Change::FrozenClock {last_clock}
                                else {NOW+anchor.elapsed().as_secs() as u32};
                            if change==Change::MovingClock {assert!(next>last_clock);}
                            stream.write_all(&frame(&codec,1199,&json!({"time":next}))).await.unwrap();
                            resampled_clock=true;
                        }
                        released.take().unwrap().send(()).unwrap();continue;
                    }
                };
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let Some((command, values)) = decode(&codec, &bytes, &mut signature, &mut index)
                else {
                    continue;
                };
                let now = NOW + anchor.elapsed().as_secs() as u32;
                let value = if command == 1199 {
                    let value = if matches!(change, Change::Crash { next_day: true, .. })
                        || changed && change == Change::Day
                    {
                        NOW + 86400
                    } else if changed && change == Change::Back {
                        NOW - 20
                    } else {
                        frozen.unwrap_or(now)
                    };
                    last_clock = value;
                    json!({"time":value})
                } else if command == 10905 {
                    assert!(change.queued());
                    queue_reached = true;
                    queue_ready.send(()).unwrap();
                    let delay = if change == Change::QueueExpiry {
                        let expiry = short_expiry.unwrap();
                        Duration::from_secs(u64::from(expiry - NOW))
                            .saturating_sub(anchor.elapsed())
                            + Duration::from_millis(1050)
                    } else {
                        Duration::from_millis(150)
                    };
                    tokio::time::sleep(delay).await;
                    if change == Change::QueueCancel {
                        remote_cancel.cancel();
                    }
                    let mut outgoing = frame(&codec, 10905, &json!({"world_lev":70}));
                    if change == Change::QueueRole {
                        let mut role = role_data(&codec);
                        role["rid"] = json!(8);
                        outgoing.extend(frame(&codec, 10301, &role));
                    }
                    if change == Change::QueueDay {
                        outgoing.extend(frame(&codec, 1199, &json!({"time":NOW+86400})));
                    }
                    let _ = stream.write_all(&outgoing).await;
                    continue;
                } else if mode.queries().contains(&command) {
                    assert_eq!(values, json!({}));
                    if command == 13604 && change.short() && short_expiry.is_none() {
                        if change == Change::SetupDelay {
                            tokio::time::sleep(Duration::from_millis(2300)).await;
                        }
                        let remaining = if change == Change::SetupDelay { 30 } else { 2 };
                        let expiry = NOW + anchor.elapsed().as_secs() as u32 + remaining;
                        short_expiry = Some(expiry);
                        state.get_mut(&13604).unwrap()["end_time"] = json!(expiry);
                    }
                    if changed && change == Change::CancelPreflight {
                        remote_cancel.cancel();
                    }
                    if writes.len() == 1 && command == mode.queries()[0] {
                        first_queries_after_write += 1;
                        if change == Change::Second && first_queries_after_write == 2 {
                            match mode {
                                Mode::Drama => state.get_mut(&13008).unwrap()["list"]
                                    .as_array_mut()
                                    .unwrap()
                                    .push(json!({"id":2})),
                                Mode::Hallows => {
                                    state.get_mut(&24128).unwrap()["list"][0]["finish"] = json!(2)
                                }
                                Mode::SevenTask => {
                                    state.get_mut(&13604).unwrap()["list"][1]["finish"] = json!(2)
                                }
                                Mode::SevenLevel => state.get_mut(&13607).unwrap()["reward_list"]
                                    .as_array_mut()
                                    .unwrap()
                                    .push(json!({"id":3})),
                            }
                        }
                    }
                    state[&command].clone()
                } else if [13009, 24122, 24130, 13606, 13608].contains(&command) {
                    let id = values["id"].as_u64().unwrap() as u32;
                    assert_eq!(values, json!({"id":id}));
                    writes.push((command, id));
                    if change == Change::Eof {
                        break;
                    }
                    if change == Change::CancelAfter {
                        remote_cancel.cancel();
                        break;
                    }
                    let rejected = matches!(
                        change,
                        Change::Reject | Change::RefusalContext | Change::RefusalRole
                    );
                    if rejected {
                        if change == Change::RefusalContext {
                            alter(mode, Change::Context, &mut state);
                        }
                        if change == Change::RefusalRole {
                            let mut role = role_data(&codec);
                            role["rid"] = json!(8);
                            stream
                                .write_all(&frame(&codec, 10301, &role))
                                .await
                                .unwrap();
                        }
                    } else {
                        match command {
                            13009 => state.get_mut(&13008).unwrap()["list"]
                                .as_array_mut()
                                .unwrap()
                                .push(json!({"id":id})),
                            24122 | 24130 => {
                                state
                                    .get_mut(&if command == 24122 { 24120 } else { 24128 })
                                    .unwrap()["list"][0]["finish"] = json!(2)
                            }
                            13606 => {
                                let list = state.get_mut(&13604).unwrap()["list"]
                                    .as_array_mut()
                                    .unwrap();
                                list.iter_mut().find(|row| row["id"] == id).unwrap()["finish"] =
                                    json!(2);
                                if change == Change::Natural && id == 211 {
                                    list[1]["finish"] = json!(1);
                                }
                                if change == Change::OldClaimedRegression && id == 212 {
                                    list[0]["finish"] = json!(1);
                                }
                            }
                            13608 => state.get_mut(&13607).unwrap()["reward_list"]
                                .as_array_mut()
                                .unwrap()
                                .push(json!({"id":id})),
                            _ => unreachable!(),
                        }
                    }
                    let ack = if command == 13009 {
                        json!({"id":id,"code":if rejected {0}else{1},"msg":""})
                    } else {
                        json!({if command==13608 {"flag"}else{"code"}:if rejected {0}else{1},"msg":""})
                    };
                    if change == Change::Prefix {
                        let packet = frame(&codec, command, &ack);
                        stream.write_all(&packet[..packet.len() - 1]).await.unwrap();
                        break;
                    }
                    ack
                } else {
                    panic!("unexpected {mode:?} native command {command}")
                };
                let mut outgoing = frame(&codec, command, &value);
                if changed && change == Change::BadClock && command == 1199 {
                    outgoing = codec::frame(1199, &[0]).unwrap();
                }
                if stream.write_all(&outgoing).await.is_err() {
                    break;
                }
                if command == 1199 {
                    last_clock_at = Some(std::time::Instant::now());
                }
            }
            assert!(
                signature.is_none(),
                "native signature was sent without its registered request"
            );
            (writes, queue_reached, short_expiry, resampled_clock)
        });
        let session = Arc::new(
            Session::connect(
                addr,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap(),
        );
        let connection = session.clone();
        let run_journal = journal.clone();
        let run_cancel = cancel.clone();
        let queued = session.clone();
        let queue_cancel = cancel.clone();
        let result = tokio::task::spawn_blocking(move || {
            if !matches!(change, Change::Crash { .. }) {
                DURABLE.with(|slot| {
                    *slot.borrow_mut() = Some((
                        mode,
                        prepared,
                        Box::new(move || {
                            start.send(()).unwrap();
                            wait_ready.recv().unwrap();
                        }),
                    ))
                });
            } else {
                drop(start);
            }
            if change.queued() {
                HANDOFF.with(|slot| {
                    *slot.borrow_mut() = Some((
                        mode,
                        Box::new(move || {
                            tokio::runtime::Handle::current().spawn(async move {
                                let result = queued
                                    .request(
                                        &Codec::new(crate::PROTOCOL).unwrap(),
                                        RequestSpec {
                                            command: 10905,
                                            expected: 10905,
                                            effect: Effect::ReadOnly,
                                            timeout: Duration::from_secs(6),
                                        },
                                        &json!({}),
                                        &queue_cancel,
                                    )
                                    .await;
                                let valid = if change == Change::QueueCancel {
                                    result.is_err()
                                } else {
                                    result.is_ok()
                                };
                                let _ = queue_done.send(valid);
                            });
                            wait_queue.recv().unwrap();
                        }),
                    ))
                });
            }
            let result = tokio::runtime::Handle::current().block_on(async {
                mode.run(
                    &Engine::new(&connection, &run_journal, &identity(), &run_cancel).unwrap(),
                    &role(),
                )
                .await
            });
            DURABLE.with(|slot| *slot.borrow_mut() = None);
            HANDOFF.with(|slot| *slot.borrow_mut() = None);
            result
        })
        .await
        .unwrap();
        if change.queued() {
            assert!(
                queue_finished.await.unwrap_or_else(|_| {
                    panic!(
                        "{mode:?}/{change:?} did not complete its actual queued read; \
                         kind={:?}; detail={}; evidence={:?}",
                        result.kind, result.detail, result.evidence
                    )
                }),
                "{mode:?}/{change:?} queued read did not finish with its expected outcome; \
                 detail={}; evidence={:?}",
                result.detail,
                result.evidence
            );
        }
        session.close().await;
        let lock_reached = lock.join().unwrap();
        let (writes, queue_reached, short_expiry, resampled_clock) = server.await.unwrap();
        assert_eq!(
            resampled_clock,
            matches!(change, Change::MovingClock | Change::FrozenClock),
            "{mode:?}/{change:?} did not publish its real later native clock"
        );
        assert_eq!(rows(&path, &foreign), original);
        if matches!(change, Change::Crash { .. }) {
            assert!(!lock_reached);
            assert_eq!(rows(&path, &identity()), before);
        } else {
            assert!(
                lock_reached,
                "{mode:?}/{change:?} missed actual SQL wait: {}",
                result.detail
            );
            if change.queued() {
                assert!(queue_reached, "actual socket actor was never occupied");
            }
        }
        let owned = rows(&path, &identity());
        assert!(owned.iter().all(|row| row.2 == mode.task()));
        for row in &owned {
            if matches!(change, Change::Crash { .. }) {
                continue;
            }
            let proof: Value = serde_json::from_str(&row.7).unwrap();
            let action: FreeAction = serde_json::from_str(&row.3).unwrap();
            assert_eq!(
                proof,
                expected_before(mode, change, &action, short_expiry.unwrap_or(NOW + 100_000)),
                "{mode:?}/{change:?}: original before proof changed"
            );
            assert_eq!(row.5, crate::spending::server_day(NOW.into()).unwrap());
            match mode {
                Mode::Drama => {
                    assert_eq!(row.4, "permanent");
                    assert!(proof.get("max_dun_id").is_some());
                }
                Mode::Hallows => {
                    assert_eq!(row.4, "daily");
                    assert_eq!(proof["availability"]["hallows"][0]["step"], 1);
                }
                Mode::SevenTask | Mode::SevenLevel => {
                    let expiry = short_expiry.unwrap_or(NOW + 100_000);
                    assert_eq!(proof["base"]["end_time"], expiry);
                    assert_eq!(
                        row.4,
                        if mode == Mode::SevenTask {
                            format!("period-2-day-1-ends-{expiry}")
                        } else {
                            format!("period-2-ends-{expiry}")
                        }
                    );
                }
            }
        }
        Run {
            result,
            writes,
            rows: owned,
            before,
        }
    }
    fn unsent(run: Run) {
        assert_eq!(run.result.kind, Kind::Failed, "{}", run.result.detail);
        assert_eq!(run.result.done, 0);
        assert!(run.writes.is_empty());
        assert_eq!(run.rows.len(), 1);
        assert_eq!(run.rows[0].6, "not_sent");
        assert!(run
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true && row["attempted"] == false));
    }
    #[tokio::test]
    async fn progress_consumers_recheck_role_clock_and_target_at_both_actual_sql_waits() {
        for mode in [
            Mode::Drama,
            Mode::Hallows,
            Mode::SevenTask,
            Mode::SevenLevel,
        ] {
            for prepared in [false, true] {
                for change in [
                    Change::Rid,
                    Change::Server,
                    Change::Name,
                    Change::BadRole,
                    Change::TailRole,
                    Change::Day,
                    Change::Back,
                    Change::BadClock,
                    Change::Selected,
                    Change::Context,
                    Change::Cancel,
                ] {
                    unsent(fixture(mode, prepared, change).await);
                }
                for change in [Change::Stable, Change::MovingClock] {
                    let run = fixture(mode, prepared, change).await;
                    assert_eq!(
                        run.result.kind,
                        Kind::Completed,
                        "{mode:?}/{change:?}: {}",
                        run.result.detail
                    );
                    assert_eq!(run.result.done, if mode == Mode::Drama { 1 } else { 2 });
                    assert!(run.rows.iter().all(|row| row.6 == "confirmed"));
                }
                unsent(fixture(mode, prepared, Change::FrozenClock).await);
            }
        }
    }
    #[tokio::test]
    async fn progress_native_growth_and_normalization_do_not_expand_a_reserved_target() {
        for prepared in [false, true] {
            for mode in [
                Mode::Drama,
                Mode::Hallows,
                Mode::SevenTask,
                Mode::SevenLevel,
            ] {
                let run = fixture(mode, prepared, Change::Natural).await;
                assert!(
                    [Kind::Completed, Kind::Pending].contains(&run.result.kind),
                    "{mode:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.writes.len(), if mode == Mode::Drama { 1 } else { 2 });
                if mode == Mode::Drama {
                    assert_eq!(run.result.kind, Kind::Pending);
                    assert_eq!(run.result.remaining_rewards, 1);
                }
            }
            for mode in [Mode::Drama, Mode::Hallows, Mode::SevenLevel] {
                unsent(fixture(mode, prepared, Change::NewRows).await);
            }
            let run = fixture(Mode::SevenTask, prepared, Change::NewRows).await;
            assert_eq!(run.result.kind, Kind::Completed, "{}", run.result.detail);
            assert_eq!(run.result.done, 2);
        }
    }
    #[tokio::test]
    async fn progress_busy_actor_queue_rechecks_observable_role_day_and_cancel() {
        for mode in [
            Mode::Drama,
            Mode::Hallows,
            Mode::SevenTask,
            Mode::SevenLevel,
        ] {
            for change in [Change::QueueRole, Change::QueueDay, Change::QueueCancel] {
                unsent(fixture(mode, true, change).await);
            }
        }
    }
    #[tokio::test]
    async fn seven_absolute_expiry_is_pinned_once_and_checked_after_sql_and_actual_queue() {
        for mode in [Mode::SevenTask, Mode::SevenLevel] {
            for prepared in [false, true] {
                unsent(fixture(mode, prepared, Change::Expiry).await);
                let delayed = fixture(mode, prepared, Change::SetupDelay).await;
                assert_eq!(
                    delayed.result.kind,
                    Kind::Completed,
                    "{}",
                    delayed.result.detail
                );
                assert_eq!(delayed.result.done, 2);
                let before: Value = serde_json::from_str(&delayed.rows[0].7).unwrap();
                assert!(before["base"]["end_time"].as_u64().unwrap() > u64::from(NOW + 2));
            }
            unsent(fixture(mode, true, Change::QueueExpiry).await);
        }
    }
    #[tokio::test]
    async fn seven_period_deadline_and_selected_goal_drift_refuse_at_both_sql_boundaries() {
        for prepared in [false, true] {
            for mode in [Mode::SevenTask, Mode::SevenLevel] {
                for change in [Change::Period, Change::EndTime] {
                    unsent(fixture(mode, prepared, change).await);
                }
            }
            for change in [Change::Goal, Change::Regress] {
                unsent(fixture(Mode::SevenTask, prepared, change).await);
            }
        }
    }
    #[tokio::test]
    async fn progress_unknown_refusal_partial_and_cancel_save_keep_durable_evidence() {
        for mode in [
            Mode::Drama,
            Mode::Hallows,
            Mode::SevenTask,
            Mode::SevenLevel,
        ] {
            for change in [
                Change::Eof,
                Change::Prefix,
                Change::CancelAfter,
                Change::RefusalContext,
                Change::RefusalRole,
            ] {
                let run = fixture(mode, true, change).await;
                assert_eq!(run.result.kind, Kind::Failed);
                assert_eq!(run.result.done, 0);
                assert_eq!(run.writes.len(), 1);
                assert_eq!(
                    run.rows[0].6, "attempted",
                    "{mode:?}/{change:?}: {}",
                    run.result.detail
                );
            }
            let reject = fixture(mode, true, Change::Reject).await;
            assert_eq!(reject.rows[0].6, "rejected");
            let partial = fixture(mode, true, Change::Second).await;
            assert_eq!(
                partial.result.done, 1,
                "{mode:?}: {}",
                partial.result.detail
            );
            assert_eq!(partial.writes.len(), 1);
            assert_eq!(
                partial
                    .rows
                    .iter()
                    .filter(|row| row.6 == "confirmed")
                    .count(),
                1
            );
            assert_eq!(
                partial
                    .rows
                    .iter()
                    .filter(|row| row.6 == "not_sent")
                    .count(),
                1
            );
            unsent(fixture(mode, true, Change::CancelPreflight).await);
            let abort = fixture(mode, true, Change::CancelSave).await;
            assert!(abort.writes.is_empty());
            assert_eq!(abort.rows[0].6, "attempted");
            assert!(abort.result.detail.contains("保存失败"));
        }
    }
    #[tokio::test]
    async fn progress_crashed_capabilities_survive_reopen_and_a_new_service_day() {
        for mode in [
            Mode::Drama,
            Mode::Hallows,
            Mode::SevenTask,
            Mode::SevenLevel,
        ] {
            for prepared in [false, true] {
                for next_day in [false, true] {
                    let run = fixture(mode, true, Change::Crash { prepared, next_day }).await;
                    assert_eq!(run.result.kind, Kind::Failed);
                    assert!(run.writes.is_empty());
                    assert_eq!(run.rows, run.before);
                    assert_eq!(
                        run.rows[0].6,
                        if prepared { "attempted" } else { "reserved" }
                    );
                }
            }
        }
    }
    #[tokio::test]
    async fn seven_old_claimed_tasks_stay_claimed_after_success_before_any_successor_replanning() {
        for prepared in [false, true] {
            let stable = fixture(Mode::SevenTask, prepared, Change::OldClaimedStable).await;
            assert_eq!(
                stable.result.kind,
                Kind::Completed,
                "{}",
                stable.result.detail
            );
            assert_eq!(stable.result.done, 1);
            assert_eq!(stable.result.remaining_rewards, 0);
            assert_eq!(stable.writes, vec![(13606, 212)]);
            assert_eq!(stable.rows.len(), 1);
            assert_eq!(stable.rows[0].6, "confirmed");
            let regressed = fixture(Mode::SevenTask, prepared, Change::OldClaimedRegression).await;
            assert_eq!(regressed.result.kind, Kind::Failed);
            assert_eq!(regressed.result.done, 0);
            assert_eq!(regressed.writes, vec![(13606, 212)]);
            assert_eq!(regressed.rows.len(), 1);
            assert_eq!(regressed.rows[0].6, "attempted");
            let before: Value = serde_json::from_str(&regressed.rows[0].7).unwrap();
            assert_eq!(before["base"]["list"][0]["finish"], 2);
            assert_eq!(before["selectedId"], 212);
        }
    }
}
