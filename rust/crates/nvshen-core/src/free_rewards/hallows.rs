use super::*;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rule {
    id: u32,
    hallows_id: u32,
    title: String,
    target: u32,
    awards: Vec<(u32, u32)>,
}
#[derive(Deserialize)]
struct Rules {
    schema: u8,
    tasks: BTreeMap<String, Rule>,
    magic: BTreeMap<String, Rule>,
}
impl Rules {
    fn branch(&self, magic: bool) -> &BTreeMap<String, Rule> {
        if magic {
            &self.magic
        } else {
            &self.tasks
        }
    }
}
fn rules() -> Result<Rules, String> {
    let rules: Rules =
        serde_json::from_str(include_str!("../../../../data/hallows-task-rules.json"))
            .map_err(|_| "聖器任务配置不完整")?;
    if rules.schema != 1 {
        return Err("聖器任务配置版本无效".into());
    }
    for rows in [&rules.tasks, &rules.magic] {
        if rows.is_empty()
            || rows.iter().any(|(key, row)| {
                key.parse::<u32>().ok() != Some(row.id)
                    || key != &row.id.to_string()
                    || row.id == 0
                    || row.hallows_id == 0
                    || row.target == 0
                    || row.title.is_empty()
                    || row.awards.is_empty()
                    || row
                        .awards
                        .iter()
                        .any(|(bid, count)| *bid == 0 || *count == 0)
            })
        {
            return Err("聖器任务身份、目标或奖励配置无效".into());
        }
    }
    Ok(rules)
}
pub(crate) fn valid_task_id(id: u32, magic: bool) -> bool {
    rules().is_ok_and(|rules| rules.branch(magic).contains_key(&id.to_string()))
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
struct Branch {
    list: Vec<Row>,
}
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
struct Snapshot {
    availability: Availability,
    tasks: Branch,
    magic: Branch,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Attribute {
    attr_id: u32,
    attr_val: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Skill {
    lev: u32,
    skill_bid: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Hallows {
    id: u32,
    step: u32,
    lucky: u32,
    lucky_endtime: u32,
    seal: u32,
    add_attr: Vec<Attribute>,
    skill: Vec<Skill>,
    look_id: u32,
    refine_lev: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Availability {
    hallows: Vec<Hallows>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AvailabilityRules {
    schema: u8,
    all_ids: BTreeSet<u32>,
    normal_ids: BTreeSet<u32>,
}
fn availability_rules() -> Result<AvailabilityRules, String> {
    let rules: AvailabilityRules = serde_json::from_str(include_str!(
        "../../../../data/hallows-availability-rules.json"
    ))
    .map_err(|_| "聖器星舰序列配置不完整")?;
    if rules.schema != 1
        || rules.all_ids.is_empty()
        || rules.normal_ids.is_empty()
        || rules.all_ids.contains(&0)
        || !rules.normal_ids.is_subset(&rules.all_ids)
        || rules
            .normal_ids
            .iter()
            .copied()
            .ne(1..=rules.normal_ids.len() as u32)
    {
        return Err("聖器星舰序列配置无效".into());
    }
    Ok(rules)
}
fn availability(value: Value, rules: &AvailabilityRules) -> Result<Availability, String> {
    let mut value: Availability =
        serde_json::from_value(value).map_err(|_| "聖器已激活星舰列表不完整")?;
    let mut seen = BTreeSet::new();
    for row in &value.hallows {
        if !rules.all_ids.contains(&row.id) || !seen.insert(row.id) {
            return Err("聖器已激活星舰身份未知或重复".into());
        }
    }
    let active_normal: BTreeSet<_> = seen.intersection(&rules.normal_ids).copied().collect();
    if active_normal
        .iter()
        .copied()
        .ne(1..=active_normal.len() as u32)
    {
        return Err("聖器已激活普通星舰序列不完整，未猜测后续领取条件".into());
    }
    value.hallows.sort_by_key(|row| row.id);
    Ok(value)
}
impl Availability {
    fn current_next(&self, rules: &AvailabilityRules) -> Option<u32> {
        // The native task window exposes owned normal ships and the next normal ship.
        rules
            .normal_ids
            .iter()
            .find(|id| !self.hallows.iter().any(|row| row.id == **id))
            .copied()
    }
    fn eligible(&self, id: u32, rules: &AvailabilityRules) -> bool {
        self.hallows.iter().any(|row| row.id == id) || self.current_next(rules) == Some(id)
    }
}
impl Snapshot {
    fn branch_mut(&mut self, magic: bool) -> &mut Branch {
        if magic {
            &mut self.magic
        } else {
            &mut self.tasks
        }
    }
    fn ready(&self) -> Vec<(bool, u32)> {
        [(false, &self.tasks), (true, &self.magic)]
            .into_iter()
            .flat_map(|(magic, branch)| {
                branch
                    .list
                    .iter()
                    .filter(|row| row.finish == 1)
                    .map(move |row| (magic, row.id))
            })
            .collect()
    }
    fn eligible_ready(&self, rules: &Rules, availability: &AvailabilityRules) -> Vec<(bool, u32)> {
        self.ready()
            .into_iter()
            .filter(|(magic, id)| {
                *magic
                    || self
                        .availability
                        .eligible(rules.tasks[&id.to_string()].hallows_id, availability)
            })
            .collect()
    }
    fn expected(&self, magic: bool, id: u32) -> Result<Self, String> {
        let mut expected = self.clone();
        let row = expected
            .branch_mut(magic)
            .list
            .iter_mut()
            .find(|row| row.id == id && row.finish == 1)
            .ok_or("聖器任务不是当前可领条目，未提交")?;
        row.finish = 2;
        Ok(expected)
    }
}
fn branch(value: Value, rules: &Rules, magic: bool) -> Result<Branch, String> {
    let mut branch: Branch =
        serde_json::from_value(value).map_err(|_| "聖器任务列表或进度不完整")?;
    let known = rules.branch(magic);
    let mut seen = BTreeSet::new();
    for row in &branch.list {
        let rule = known.get(&row.id.to_string()).ok_or("聖器任务身份未知")?;
        if !seen.insert(row.id) || row.finish > 2 {
            return Err("聖器任务身份重复或状态无效".into());
        }
        if row.finish == 1 && (row.target_val != rule.target || row.value < row.target_val) {
            return Err("聖器可领任务的目标或已完成进度未确认".into());
        }
    }
    branch.list.sort_by_key(|row| row.id);
    Ok(branch)
}
fn observation(
    snapshot: &Snapshot,
    rules: &Rules,
    availability: &AvailabilityRules,
) -> Observation {
    let tasks = snapshot
        .tasks
        .list
        .iter()
        .filter(|row| row.finish == 1)
        .count();
    let magic = snapshot
        .magic
        .list
        .iter()
        .filter(|row| row.finish == 1)
        .count();
    let eligible = snapshot.eligible_ready(rules, availability).len();
    let locked = tasks + magic - eligible;
    Observation {
        label: "聖器".into(),
        state: if eligible > 0 {
            ObservationState::Ready
        } else if locked > 0 {
            ObservationState::Pending
        } else {
            ObservationState::Info
        },
        detail: format!(
            "达标 {} 项；当前可领 {eligible} 项，待激活前置星舰 {locked} 项",
            tasks + magic
        ),
    }
}
impl Engine<'_> {
    async fn hallows_snapshot(
        &self,
        scope: &RunScope,
        constraints: &Constraints,
        rules: &Rules,
        availability_rules: &AvailabilityRules,
    ) -> Result<Snapshot, String> {
        Ok(Snapshot {
            availability: availability(
                self.basic_read(scope, constraints, 24100).await?,
                availability_rules,
            )?,
            tasks: branch(
                self.basic_read(scope, constraints, 24120).await?,
                rules,
                false,
            )?,
            magic: branch(
                self.basic_read(scope, constraints, 24128).await?,
                rules,
                true,
            )?,
        })
    }
    pub async fn hallows(
        &self,
        dry: bool,
        submit: bool,
        maximum: u8,
        role: &Role,
    ) -> ResultSummary {
        let mut result = ResultSummary::new("hallows");
        let work = async {
            if maximum > 50 {
                return Err("聖器本轮提交上限必须为0至50".into());
            }
            let rules = rules()?;
            let availability_rules = availability_rules()?;
            if rules
                .tasks
                .values()
                .any(|row| !availability_rules.normal_ids.contains(&row.hallows_id))
            {
                return Err("聖器普通任务所属星舰不在原生普通星舰序列中".into());
            }
            let preview = dry || !submit || maximum == 0;
            if !preview {
                self.journal.ensure_clear_with_approval(self.identity, "hallows", self.full_approval)?;
            }
            let (scope, constraints) = self.basic_scope(role).await?;
            let mut current = self
                .hallows_snapshot(&scope, &constraints, &rules, &availability_rules)
                .await?;
            let mut checked = self.basic_guard(&scope, &constraints).await?;
            let mut due = current.eligible_ready(&rules, &availability_rules);
            result.remaining_rewards = current.ready().len();
            result
                .observations
                .push(observation(&current, &rules, &availability_rules));
            result
                .evidence
                .push(json!({"kind":"hallows-task-rewards","state":current,
                "remainingReady":current.ready().len(),"eligibleReady":due.len(),
                "lockedReady":current.ready().len()-due.len(),
                "currentNextNormal":current.availability.current_next(&availability_rules),
                "maxClaim":maximum,"submit":submit}));
            if preview {
                result.kind = Kind::Queried;
                result.detail = format!(
                    "聖器任务达标 {} 项，当前可领 {} 项、待激活 {} 项；仅查询",
                    current.ready().len(),
                    due.len(),
                    current.ready().len() - due.len()
                );
                return Ok::<(), String>(());
            }
            let mut confirmed = BTreeSet::new();
            let (mut tasks, mut magic_tasks) = (0, 0);
            while let Some(&(magic, id)) =
                due.first().filter(|_| result.done < usize::from(maximum))
            {
                if confirmed.contains(&(magic, id)) {
                    return Err("聖器已确认任务重新出现，未重复提交".into());
                }
                let expected = current.expected(magic, id)?;
                let now = checked.server_time();
                let command = if magic { 24130 } else { 24122 };
                let action = if magic {
                    FreeAction::HallowsMagic(id)
                } else {
                    FreeAction::HallowsTask(id)
                };
                let before = serde_json::to_value(&current).map_err(|_| "聖器状态不可用")?;
                #[cfg(test)]
                super::drama::guarded_fixture::durable_boundary(
                    super::drama::guarded_fixture::Mode::Hallows,
                    false,
                );
                let mut permit =
                    self.journal
                        .reserve(self.identity, action, "daily", now, &before)?;
                #[cfg(test)]
                super::drama::guarded_fixture::durable_boundary(
                    super::drama::guarded_fixture::Mode::Hallows,
                    true,
                );
                permit.prepare_send(now)?;
                let preflight = async {
                    let protected = self
                        .hallows_snapshot(&scope, &constraints, &rules, &availability_rules)
                        .await?;
                    if protected != current
                        || !protected
                            .eligible_ready(&rules, &availability_rules)
                            .contains(&(magic, id))
                    {
                        return Err("聖器原定星舰、任务分支或进度变化，未发送".into());
                    }
                    let guard = self.basic_guard(&scope, &constraints).await?;
                    Ok::<_, String>((protected, guard))
                }
                .await;
                let (protected, guard) = match preflight {
                    Ok(checked) => checked,
                    Err(cause) => {
                        return Err(Self::basic_unsent(&mut permit, &mut result, command, cause))
                    }
                };
                result
                    .evidence
                    .push(json!({"command":command,"id":id,"magic":magic,
                    "attempted":true,"confirmed":false}));
                let index = result.evidence.len() - 1;
                #[cfg(test)]
                super::drama::guarded_fixture::handoff_boundary(
                    super::drama::guarded_fixture::Mode::Hallows,
                );
                let packet = match permit
                    .send_prepared_guarded(self.session, &guard, self.cancel)
                    .await
                {
                    Ok(packet) => packet,
                    Err(cause) => {
                        result.evidence[index]["notSent"] = json!(cause.not_sent);
                        result.evidence[index]["attempted"] = json!(!cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack = Self::ack(packet)?;
                if ack["code"].as_u64() == Some(0) {
                    let refused = self
                        .hallows_snapshot(&scope, &constraints, &rules, &availability_rules)
                        .await?;
                    if refused != protected {
                        return Err("聖器拒绝后原定星舰或任务上下文未确认，保留发送记录".into());
                    }
                    let observed = self.basic_guard(&scope, &constraints).await?;
                    permit.reject(&json!({"before":before,"preflight":protected,
                        "ack":ack,"after":refused,"wireScope":observed.evidence()}))?;
                    return Err("聖器任务提交被拒绝，未重发或继续".into());
                }
                if ack["code"].as_u64() != Some(1) || ack["msg"].as_str().is_none() {
                    return Err("聖器任务提交应答未确认，未重发".into());
                }
                let fresh = self
                    .hallows_snapshot(&scope, &constraints, &rules, &availability_rules)
                    .await?;
                checked = self.basic_guard(&scope, &constraints).await?;
                if fresh != expected {
                    return Err("聖器提交后未确认目标1变2或其他任务状态变化，未重发".into());
                }
                permit.confirm(&json!({"before":before,"preflight":protected,"ack":ack,
                    "after":fresh,"wireScope":checked.evidence()}))?;
                *result.evidence.last_mut().unwrap() = json!({"command":command,"id":id,
                    "magic":magic,"attempted":true,"confirmed":true,"after":fresh,
                    "title":rules.branch(magic)[&id.to_string()].title});
                confirmed.insert((magic, id));
                result.done += 1;
                if magic {
                    magic_tasks += 1;
                } else {
                    tasks += 1;
                }
                current = fresh;
                due = current.eligible_ready(&rules, &availability_rules);
                result.remaining_rewards = current.ready().len();
                result.observations[0] = observation(&current, &rules, &availability_rules);
            }
            let locked = current.ready().len() - due.len();
            result.kind = if !due.is_empty() {
                Kind::Pending
            } else if locked > 0 {
                Kind::Deferred
            } else if result.done > 0 {
                Kind::Completed
            } else {
                Kind::Ready
            };
            result.detail = format!("聖器确认提交 {tasks} 项任务、{magic_tasks} 项幻化任务");
            if !due.is_empty() {
                result
                    .detail
                    .push_str(&format!("；仍有 {} 项可领", due.len()));
            }
            if locked > 0 {
                result
                    .detail
                    .push_str(&format!("；{locked} 项奖励须先激活前置星舰，未自动激活"));
            }
            result
                .evidence
                .push(json!({"taskClaims":tasks,"magicClaims":magic_tasks,
                "remainingReady":current.ready().len(),"eligibleReady":due.len(),
                "lockedReady":locked,"lastState":current}));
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
    use super::super::drama::guarded_fixture;
    use super::*;
    use std::{collections::VecDeque, sync::Arc};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    const NOW: i64 = 1793621877;
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    fn cases() -> Vec<Value> {
        let contract: Value = serde_json::from_str(include_str!(
            "../../../../data/hallows-availability-contract.json"
        ))
        .unwrap();
        serde_json::from_value(contract["adaptedLegacyCases"].clone()).unwrap()
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        EofFirst,
        EofSecond,
        CancelFirst,
        CancelSecond,
        NewDay,
        WrongAck,
        ExistingFence,
        AvailabilityChanged,
    }
    async fn replay(case: &Value, journal: &Journal, fault: Fault) -> (ResultSummary, Vec<u16>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let original: Vec<Value> = serde_json::from_value(case["transcript"].clone()).unwrap();
        let mut script: VecDeque<Value> =
            guarded_fixture::adapted(&original, &[24100, 24120, 24128]).into();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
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
            let mut writes = 0;
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let Some((command, _)) =
                    guarded_fixture::decode(&codec, &bytes, &mut signature, &mut index)
                else {
                    continue;
                };
                let mut value = if command == 1199 {
                    json!({"time":NOW+anchor.elapsed().as_secs() as i64})
                } else {
                    commands.push(command);
                    let step = script.pop_front().expect("unexpected hallows request");
                    assert_eq!(u64::from(command), step["command"].as_u64().unwrap());
                    assert_eq!(bytes[2..], codec.encode(command, &step["values"]).unwrap());
                    step["reply"].clone()
                };
                if [24122, 24130].contains(&command) {
                    writes += 1;
                    if (fault == Fault::EofFirst && writes == 1)
                        || (fault == Fault::EofSecond && writes == 2)
                        || (fault == Fault::CancelFirst && writes == 1)
                        || (fault == Fault::CancelSecond && writes == 2)
                    {
                        if [Fault::CancelFirst, Fault::CancelSecond].contains(&fault) {
                            server_cancel.cancel();
                        }
                        break;
                    }
                    if fault == Fault::WrongAck {
                        value["code"] = json!(2);
                    }
                }
                if fault == Fault::AvailabilityChanged && writes > 0 && command == 24100 {
                    value["hallows"][0]["step"] = json!(2);
                }
                if fault == Fault::NewDay && writes > 0 {
                    stream
                        .write_all(
                            &crate::codec::frame(1199, &((NOW + 86400) as u32).to_be_bytes())
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                let raw = crate::codec::encode_fields(
                    &codec.schema.recv[&command.to_string()],
                    &value,
                    0,
                )
                .unwrap();
                stream
                    .write_all(&crate::codec::frame(command, &raw).unwrap())
                    .await
                    .unwrap();
            }
            if fault == Fault::None {
                assert!(
                    script.is_empty(),
                    "unused Python hallows transcript requests"
                );
            }
            commands
        });
        let session = Session::connect(
            addr,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let id = identity();
        let engine = Engine::new(&session, journal, &id, &cancel).unwrap();
        let result = engine
            .hallows(
                case["options"]["dry_run"].as_bool().unwrap(),
                case["options"]["submit"].as_bool().unwrap(),
                case["options"]["max_claim"].as_u64().unwrap() as u8,
                &guarded_fixture::role(),
            )
            .await;
        session.close().await;
        (result, server.await.unwrap())
    }
    #[test]
    fn rules_and_state_validate_independent_namespaces_and_complete_progress() {
        let rules = rules().unwrap();
        assert_eq!((rules.tasks.len(), rules.magic.len()), (20, 4));
        assert!(valid_task_id(101, false));
        assert!(valid_task_id(101, true));
        assert!(valid_task_id(106, true));
        assert!(!valid_task_id(106, false));
        assert!(valid_task_id(102, false));
        assert!(!valid_task_id(102, true));
        assert!(!valid_task_id(99999, false));
        assert_ne!(rules.tasks["101"].target, rules.magic["101"].target);
        for value in [
            json!({}),
            json!({"list":null}),
            json!({"list":[],"_trailing":0}),
            json!({"list":[{"id":101,"finish":true,"target_val":1,"value":1}]}),
            json!({"list":[{"id":101,"finish":1,"target_val":1}]}),
        ] {
            assert!(branch(value, &rules, false).is_err());
        }
    }
    fn active(ids: &[u32]) -> Value {
        json!({"hallows":ids.iter().map(|id|json!({"id":id,"step":1,"lucky":0,
            "lucky_endtime":0,"seal":0,"add_attr":[],"skill":[],"look_id":0,
            "refine_lev":0})).collect::<Vec<_>>()})
    }
    #[test]
    fn availability_requires_full_known_unique_and_contiguous_native_rows() {
        let rules = availability_rules().unwrap();
        for value in [
            json!({}),
            json!({"hallows":null}),
            json!({"hallows":[{"id":1}]}),
            active(&[1, 1]),
            active(&[3]),
            active(&[0]),
            active(&[9]),
        ] {
            assert!(availability(value, &rules).is_err());
        }
        for (ids, next) in [
            (vec![], Some(1)),
            (vec![1, 2, 3], Some(4)),
            (vec![1, 2, 3, 4, 5, 6, 8], None),
            (vec![6], Some(1)),
        ] {
            let state = availability(active(&ids), &rules).unwrap();
            assert_eq!(state.current_next(&rules), next);
        }
    }
    fn availability_script(ids: &[u32], tasks: &[u32], claims: &[u32], maximum: u8) -> Value {
        let rules = rules().unwrap();
        let available = active(ids);
        let mut current: Vec<Value> = tasks
            .iter()
            .map(|id| {
                let rule = &rules.tasks[&id.to_string()];
                json!({"id":id,"finish":1,"target_val":rule.target,"value":rule.target})
            })
            .collect();
        let mut transcript = vec![];
        let snapshot = |script: &mut Vec<Value>, rows: &Vec<Value>| {
            script.push(json!({"command":24100,"values":{},"reply":available}));
            script.push(json!({"command":24120,"values":{},"reply":{"list":rows}}));
            script.push(json!({"command":24128,"values":{},"reply":{"list":[]}}));
        };
        snapshot(&mut transcript, &current);
        for id in claims {
            transcript
                .push(json!({"command":24122,"values":{"id":id},"reply":{"code":1,"msg":""}}));
            current.iter_mut().find(|row| row["id"] == *id).unwrap()["finish"] = json!(2);
            snapshot(&mut transcript, &current);
        }
        json!({"options":{"dry_run":false,"submit":true,"max_claim":maximum},"transcript":transcript})
    }
    #[tokio::test]
    async fn native_availability_claims_current_next_or_owned_but_defers_later_without_activation()
    {
        for (active, tasks, claims, maximum, expected, remaining) in [
            (
                vec![1, 2, 3],
                vec![401, 501],
                vec![401],
                24,
                Kind::Deferred,
                1,
            ),
            (vec![1, 2, 3], vec![501], vec![], 24, Kind::Deferred, 1),
            (vec![], vec![101, 201], vec![101], 24, Kind::Deferred, 1),
            (vec![1, 2, 3], vec![301], vec![301], 24, Kind::Completed, 0),
            (
                vec![1, 2, 3, 4, 5],
                vec![501],
                vec![501],
                24,
                Kind::Completed,
                0,
            ),
            (
                vec![1, 2, 3],
                vec![401, 402, 501],
                vec![401],
                1,
                Kind::Pending,
                2,
            ),
        ] {
            let case = availability_script(&active, &tasks, &claims, maximum);
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("hallows.sqlite3");
            let journal = Journal::new(&path);
            let (result, commands) = replay(&case, &journal, Fault::None).await;
            assert_eq!(result.kind, expected, "{}", result.detail);
            assert_eq!(result.done, claims.len());
            assert_eq!(result.remaining_rewards, remaining);
            assert_eq!(
                commands.iter().filter(|command| **command == 24122).count(),
                claims.len()
            );
            assert!(commands
                .iter()
                .all(|command| [24100, 24120, 24122, 24128].contains(command)));
            if claims.is_empty() {
                assert!(!path.exists());
            }
            assert!(journal.ensure_clear(&identity(), "hallows").is_ok());
            if result.kind == Kind::Deferred {
                assert!(result.detail.contains("激活前置星舰"));
            }
        }
    }
    #[tokio::test]
    async fn malformed_availability_blocks_all_reward_requests_through_native_codec() {
        let cases = cases();
        let base = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for value in [active(&[1, 1]), active(&[3]), active(&[9])] {
            let mut case = base.clone();
            case["transcript"].as_array_mut().unwrap().truncate(1);
            case["transcript"][0]["reply"] = value;
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("hallows.sqlite3");
            let (result, commands) = replay(&case, &Journal::new(&path), Fault::None).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(commands, vec![24100]);
            assert!(!path.exists());
        }
    }
    #[test]
    fn reward_permits_bind_known_branch_identity_before_creating_a_store() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("hallows.sqlite3");
        let journal = Journal::new(&path);
        for action in [
            FreeAction::HallowsTask(0),
            FreeAction::HallowsMagic(0),
            FreeAction::HallowsTask(106),
            FreeAction::HallowsMagic(102),
            FreeAction::HallowsTask(99999),
            FreeAction::HallowsMagic(99999),
        ] {
            assert!(journal
                .reserve(
                    &identity(),
                    action,
                    "daily",
                    NOW,
                    &json!({"synthetic":true})
                )
                .is_err());
        }
        assert!(!path.exists());
        for (action, expected) in [
            (FreeAction::HallowsTask(101), 24122),
            (FreeAction::HallowsMagic(101), 24130),
        ] {
            assert_eq!(action.task(), "hallows");
            assert_eq!(action.command(), expected);
        }
    }
    #[tokio::test]
    async fn python_hallows_transcripts_match_native_codec_and_durable_receipts() {
        for case in cases() {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("hallows.sqlite3");
            let journal = Journal::new(&path);
            let (result, commands) = replay(&case, &journal, Fault::None).await;
            assert_eq!(
                result.kind != Kind::Failed,
                case["ok"].as_bool().unwrap(),
                "{}: {}",
                case["name"],
                result.detail
            );
            assert_eq!(
                result.done as u64,
                case["done"].as_u64().unwrap(),
                "{}",
                case["name"]
            );
            assert!(commands
                .iter()
                .all(|cmd| [24100, 24120, 24122, 24128, 24130].contains(cmd)));
            let writes: Vec<_> = commands
                .iter()
                .copied()
                .filter(|cmd| [24122, 24130].contains(cmd))
                .collect();
            if writes.is_empty() {
                assert!(
                    !path.exists(),
                    "query-only hallows must not create receipts"
                );
            } else {
                assert_eq!(
                    Journal::new(&path)
                        .ensure_clear(&identity(), "hallows")
                        .is_ok(),
                    case["ok"] == true || case["name"] == "reject",
                    "{}",
                    case["name"]
                );
            }
            if case["name"] == "normal" {
                assert_eq!(writes, vec![24122, 24130]);
                assert_eq!(result.done, 2);
                let db = rusqlite::Connection::open(&path).unwrap();
                assert_eq!(
                    db.query_row(
                        "SELECT COUNT(DISTINCT action) FROM free_reward_receipts WHERE state='confirmed'",
                        [],
                        |row| row.get::<_, usize>(0)
                    ).unwrap(),
                    2
                );
            }
            if case["ok"] == true {
                assert_eq!(
                    result.remaining_rewards as u64,
                    case["remaining"].as_u64().unwrap()
                );
            }
        }
    }
    #[tokio::test]
    async fn unknown_stop_and_rollover_keep_a_restart_fence_and_confirmed_prefix() {
        let cases = cases();
        let case = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for fault in [
            Fault::EofFirst,
            Fault::EofSecond,
            Fault::CancelFirst,
            Fault::CancelSecond,
            Fault::NewDay,
            Fault::WrongAck,
            Fault::AvailabilityChanged,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("hallows.sqlite3");
            let (result, commands) = replay(case, &Journal::new(&path), fault).await;
            assert_eq!(result.kind, Kind::Failed);
            let partial = [Fault::EofSecond, Fault::CancelSecond].contains(&fault);
            assert_eq!(result.done, usize::from(partial));
            assert_eq!(
                commands
                    .iter()
                    .filter(|cmd| [24122, 24130].contains(cmd))
                    .count(),
                if partial { 2 } else { 1 }
            );
            assert!(Journal::new(&path)
                .ensure_clear(&identity(), "hallows")
                .is_err());
            assert!(Journal::new(&path)
                .ensure_clear(&identity(), "sign")
                .is_ok());
            let (restarted, retried) =
                replay(case, &Journal::new(&path), Fault::ExistingFence).await;
            assert_eq!(restarted.kind, Kind::Failed);
            assert!(retried.is_empty());
            let db = rusqlite::Connection::open(path).unwrap();
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE state='confirmed'",
                    [],
                    |row| row.get::<_, usize>(0)
                )
                .unwrap(),
                usize::from(partial)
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
