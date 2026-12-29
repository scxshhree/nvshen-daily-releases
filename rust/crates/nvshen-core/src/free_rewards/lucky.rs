use super::*;
use std::sync::OnceLock;

#[derive(Debug, Deserialize)]
struct Rule {
    id: u32,
    threshold: u32,
    awards: Vec<(u32, u32)>,
}
#[derive(Deserialize)]
struct Config {
    schema: u8,
    pages: BTreeMap<String, BTreeMap<String, Rule>>,
}
type Rules = BTreeMap<u32, BTreeMap<u32, Rule>>;
fn parse_rules(value: Value) -> Result<Rules, String> {
    let config: Config = serde_json::from_value(value).map_err(|_| "幸運轉盤进度奖励配置不完整")?;
    if config.schema != 1 || config.pages.keys().map(String::as_str).ne(["1", "2"]) {
        return Err("幸運轉盤进度奖励配置页面无效".into());
    }
    let mut result = BTreeMap::new();
    for (page, rows) in config.pages {
        let mut tiers = BTreeMap::new();
        let mut thresholds = BTreeSet::new();
        if rows.is_empty() {
            return Err("幸運轉盤进度奖励档位为空".into());
        }
        for (key, row) in rows {
            if key != row.id.to_string()
                || row.id == 0
                || row.threshold == 0
                || !thresholds.insert(row.threshold)
                || row.awards.is_empty()
                || row
                    .awards
                    .iter()
                    .any(|(bid, count)| *bid == 0 || *count == 0)
            {
                return Err("幸運轉盤进度奖励身份、门槛或内容无效".into());
            }
            tiers.insert(row.id, row);
        }
        result.insert(page.parse().map_err(|_| "幸運轉盤页面无效")?, tiers);
    }
    Ok(result)
}
fn rules() -> Result<&'static Rules, String> {
    static RULES: OnceLock<Result<Rules, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let value = serde_json::from_str(include_str!("../../../../data/lucky-rules.json"))
                .map_err(|_| "幸運轉盤进度奖励配置缺失")?;
            parse_rules(value)
        })
        .as_ref()
        .map_err(Clone::clone)
}
pub(crate) fn valid_reward_id(page: u32, id: u32) -> bool {
    rules().is_ok_and(|rules| {
        rules
            .get(&page)
            .is_some_and(|tiers| tiers.contains_key(&id))
    })
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Claimed {
    lucky: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Pool {
    pos: u8,
    id: u32,
    status: u8,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Log {
    role_name: String,
    bid: u32,
    num: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Page {
    #[serde(rename = "type")]
    kind: u32,
    count: u32,
    lucky: u32,
    frist_type: u32,
    lucky_award: Vec<Claimed>,
    end_time: u32,
    rand_lists: Vec<Pool>,
    log_list: Vec<Log>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct State {
    dial_data: Vec<Page>,
}
fn state(value: Value, rules: &Rules) -> Result<State, String> {
    let mut state: State =
        serde_json::from_value(value).map_err(|_| "幸運轉盤页面、进度、奖池或公共记录不完整")?;
    let mut seen = BTreeSet::new();
    for page in &mut state.dial_data {
        let known = rules.get(&page.kind).ok_or("幸運轉盤页面未知")?;
        let mut claimed = BTreeSet::new();
        let mut positions = BTreeSet::new();
        if !seen.insert(page.kind)
            || page
                .lucky_award
                .iter()
                .any(|row| !known.contains_key(&row.lucky) || !claimed.insert(row.lucky))
            || page.rand_lists.iter().any(|row| !positions.insert(row.pos))
        {
            return Err("幸運轉盤页面、已领档位或奖池位置重复、无效".into());
        }
        page.lucky_award.sort_by_key(|row| row.lucky);
        page.rand_lists.sort_by_key(|row| row.pos);
    }
    state.dial_data.sort_by_key(|page| page.kind);
    Ok(state)
}
impl State {
    fn ready(&self, rules: &Rules) -> Vec<(u32, u32)> {
        self.dial_data
            .iter()
            .flat_map(|page| {
                rules[&page.kind]
                    .iter()
                    .filter(|(id, rule)| {
                        page.lucky >= rule.threshold
                            && !page.lucky_award.iter().any(|row| row.lucky == **id)
                    })
                    .map(move |(id, _)| (page.kind, *id))
            })
            .collect()
    }
    fn page(&self, kind: u32) -> Result<&Page, String> {
        self.dial_data
            .iter()
            .find(|page| page.kind == kind)
            .ok_or("幸運轉盤目标页面缺失")
            .map_err(Into::into)
    }
    fn expected(&self, kind: u32, id: u32, rules: &Rules) -> Result<Self, String> {
        if !self.ready(rules).contains(&(kind, id)) {
            return Err("幸運轉盤不是当前已达标未领档位".into());
        }
        let mut expected = self.clone();
        let page = expected
            .dial_data
            .iter_mut()
            .find(|page| page.kind == kind)
            .ok_or("幸運轉盤目标页面缺失")?;
        let tiers = &rules[&kind];
        let final_tier = tiers
            .values()
            .max_by_key(|tier| tier.threshold)
            .ok_or("幸運轉盤末档缺失")?;
        if id == final_tier.id {
            let lower: BTreeSet<_> = tiers.keys().copied().filter(|key| *key != id).collect();
            let claimed: BTreeSet<_> = page.lucky_award.iter().map(|row| row.lucky).collect();
            if claimed != lower {
                return Err("幸運轉盤本轮其他进度奖励尚未领齐，未领取末档".into());
            }
            page.lucky = page
                .lucky
                .checked_sub(final_tier.threshold)
                .ok_or("幸運轉盤末档进度不足")?;
            page.lucky_award.clear();
        } else {
            page.lucky_award.push(Claimed { lucky: id });
            page.lucky_award.sort_by_key(|row| row.lucky);
        }
        Ok(expected)
    }
    fn same_personal_state(&self, other: &Self) -> bool {
        let personal = |value: &Self| {
            let mut value = value.clone();
            // Native public draw logs update independently of this player's progress rewards.
            for page in &mut value.dial_data {
                page.log_list.clear();
            }
            value
        };
        personal(self) == personal(other)
    }
    fn observations(&self, rules: &Rules) -> Vec<Observation> {
        let ready = self.ready(rules);
        self.dial_data
            .iter()
            .map(|page| {
                let count = ready.iter().filter(|(kind, _)| *kind == page.kind).count();
                Observation {
                    label: if page.kind == 1 {
                        "幸運轉盤"
                    } else {
                        "高級轉盤"
                    }
                    .into(),
                    state: if count > 0 {
                        ObservationState::Ready
                    } else {
                        ObservationState::Info
                    },
                    detail: format!("进度值 {}；可领取 {count} 档", page.lucky),
                }
            })
            .collect()
    }
}
impl Engine<'_> {
    pub async fn lucky(&self, dry: bool, claim: bool, maximum: u8, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("lucky");
        let work=async {
            if maximum>50{return Err("幸運轉盤本轮领取上限必须为0至50".into());}
            let rules=rules()?;
            let preview=dry || !claim || maximum==0;
            if !preview{self.journal.ensure_clear_with_approval(self.identity,"lucky",self.full_approval)?;}
            let (scope,constraints)=self.basic_scope(role).await?;
            let mut current=state(self.basic_read(&scope,&constraints,16637).await?,rules)?;
            let mut checked=self.basic_guard(&scope,&constraints).await?;
            let mut due=current.ready(rules);
            result.remaining_rewards=due.len();
            result.observations=current.observations(rules);
            result.evidence.push(json!({"command":16637,"state":current,
                "remainingReady":due,"maxClaim":maximum,"claim":claim}));
            if preview{
                result.kind=Kind::Queried;
                result.detail=format!("幸運轉盤进度奖励可领 {} 档；仅查询",due.len());
                return Ok::<(),String>(());
            }
            let mut confirmed=BTreeSet::new();
            while let Some(&(kind,id))=due.first().filter(|_|result.done<usize::from(maximum)) {
                let page=current.page(kind)?;
                let token=(kind,id,page.lucky,page.end_time);
                if confirmed.contains(&token){return Err("幸運轉盤本轮已确认档位重新出现，未重复领取".into());}
                let expected=current.expected(kind,id,rules)?;
                let now=checked.server_time();
                // end_time identifies the free-refresh epoch, not an activity expiry.
                let cycle=format!("refresh-{}-luck-{}",page.end_time,page.lucky);
                let before=serde_json::to_value(&current).map_err(|_|"幸運轉盤状态不可用")?;
                #[cfg(test)]
                tests::durable_boundary(false);
                let mut permit=self.journal.reserve(self.identity,FreeAction::LuckyReward(kind,id),&cycle,now,&before)?;
                #[cfg(test)]
                tests::durable_boundary(true);
                permit.prepare_send(now)?;
                let preflight=async {
                    let protected=state(self.basic_read(&scope,&constraints,16637).await?,rules)?;
                    if !protected.same_personal_state(&current)
                        || !protected.ready(rules).contains(&(kind,id))
                        || !protected.expected(kind,id,rules)?.same_personal_state(&expected) {
                        return Err("幸運轉盤原定页面、个人进度、刷新批次或奖池已变化，未发送".into());
                    }
                    let guard=self.basic_guard(&scope,&constraints).await?;
                    Ok::<_,String>((protected,guard))
                }.await;
                let (protected,guard)=match preflight {
                    Ok(checked)=>checked,
                    Err(cause)=>return Err(Self::basic_unsent(&mut permit,&mut result,16640,cause)),
                };
                result.evidence.push(json!({"command":16640,"page":kind,"id":id,"cycle":cycle,
                    "attempted":true,"confirmed":false}));
                let index=result.evidence.len()-1;
                #[cfg(test)]
                tests::handoff_boundary();
                let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                    Ok(packet)=>packet,
                    Err(cause)=>{
                        result.evidence[index]["notSent"]=json!(cause.not_sent);
                        result.evidence[index]["attempted"]=json!(!cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack=Self::ack(packet)?;
                if ack["code"].as_u64()==Some(0) && ack["type"].as_u64()==Some(kind.into())
                    && ack["msg"].as_str().is_some() {
                    let fresh=state(self.basic_read(&scope,&constraints,16637).await?,rules)?;
                    let observed=self.basic_guard(&scope,&constraints).await?;
                    if !fresh.same_personal_state(&current) {
                        return Err("幸運轉盤拒绝后的原定个人状态未确认，保留发送记录".into());
                    }
                    permit.reject(&json!({"before":before,"preflight":protected,"ack":ack,
                        "after":fresh,"wireScope":observed.evidence()}))?;
                    return Err("幸運轉盤进度奖励领取被拒绝，未重发".into());
                }
                if ack["code"].as_u64()!=Some(1) || ack["type"].as_u64()!=Some(kind.into()) || ack["msg"].as_str().is_none() {
                    return Err("幸運轉盤进度奖励应答结果或页面未确认，未重发".into());
                }
                let fresh=state(self.basic_read(&scope,&constraints,16637).await?,rules)?;
                checked=self.basic_guard(&scope,&constraints).await?;
                if !fresh.same_personal_state(&expected){
                    return Err("幸運轉盤进度奖励新状态、换轮进度或奖池未确认，未重发".into());
                }
                permit.confirm(&json!({"before":before,"preflight":protected,"ack":ack,
                    "after":fresh,"wireScope":checked.evidence()}))?;
                *result.evidence.last_mut().unwrap()=json!({"command":16640,"page":kind,"id":id,
                    "cycle":cycle,"threshold":rules[&kind][&id].threshold,"attempted":true,"confirmed":true,"after":fresh});
                confirmed.insert(token);
                result.done+=1;current=fresh;due=current.ready(rules);
                result.remaining_rewards=due.len();
                result.observations=current.observations(rules);
            }
            result.kind=if !due.is_empty(){Kind::Pending}else if result.done>0{Kind::Completed}else{Kind::Ready};
            result.detail=format!("幸運轉盤进度奖励独立确认 {} 档",result.done);
            if !due.is_empty(){result.detail.push_str(&format!("；仍有 {} 档可领",due.len()));}
            result.evidence.push(json!({"remainingReady":due,"lastState":current}));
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
    use super::*;
    use std::{collections::VecDeque, sync::Arc};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    type DurableHook = Option<(bool, Box<dyn FnOnce()>)>;
    std::thread_local! {
        static DURABLE_BOUNDARY: std::cell::RefCell<DurableHook> =
            const { std::cell::RefCell::new(None) };
        static HANDOFF_BOUNDARY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::RefCell::new(None) };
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
    pub(super) fn handoff_boundary() {
        HANDOFF_BOUNDARY.with(|slot| {
            if let Some(hook) = slot.borrow_mut().take() {
                hook();
            }
        });
    }
    const NOW: i64 = 1793621877;
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 70,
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
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    fn cases() -> Vec<Value> {
        let value: Value =
            serde_json::from_str(include_str!("../../../../data/lucky-contract.json")).unwrap();
        serde_json::from_value(value["cases"].clone()).unwrap()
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
        TrailingAck,
        ExistingFence,
    }
    async fn replay(case: &Value, journal: &Journal, fault: Fault) -> (ResultSummary, Vec<u16>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut script: VecDeque<Value> =
            serde_json::from_value(case["transcript"].clone()).unwrap();
        let case_name = case["name"].as_str().unwrap().to_owned();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut commands = vec![];
            let mut writes = 0;
            let anchor = std::time::Instant::now();
            let mut current = None;
            let mut post = false;
            let mut initialized = false;
            let mut signature = None;
            let mut index = 0;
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
                let signed = signature.take().expect("signed lucky request");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                if !initialized {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                    initialized = true;
                }
                let mut value = if command == 1199 {
                    json!({"time":NOW+anchor.elapsed().as_secs() as i64})
                } else if command == 16637 && current.is_some() && !post {
                    current.clone().unwrap()
                } else {
                    commands.push(command);
                    let step = script
                        .pop_front()
                        .expect("unexpected lucky progress request");
                    assert_eq!(u64::from(command), step["command"].as_u64().unwrap());
                    assert_eq!(bytes[2..], codec.encode(command, &step["values"]).unwrap());
                    step["reply"].clone()
                };
                if command == 16637 {
                    current = Some(value.clone());
                    post = false;
                }
                if command == 16640 {
                    writes += 1;
                    post = value["code"] == 1;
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
                if fault == Fault::NewDay && writes > 0 {
                    stream
                        .write_all(
                            &crate::codec::frame(1199, &((NOW + 86400) as u32).to_be_bytes())
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                }
                let mut raw = crate::codec::encode_fields(
                    &codec.schema.recv[&command.to_string()],
                    &value,
                    0,
                )
                .unwrap();
                if fault == Fault::TrailingAck && command == 16640 {
                    raw.push(0);
                }
                stream
                    .write_all(&crate::codec::frame(command, &raw).unwrap())
                    .await
                    .unwrap();
            }
            if fault == Fault::None {
                assert!(
                    script.is_empty(),
                    "unused Python lucky transcript requests: {case_name}; observed={commands:?}; remaining={script:?}"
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
            .lucky(
                case["options"]["dry_run"].as_bool().unwrap(),
                case["options"]["claim"].as_bool().unwrap(),
                case["options"]["max_claim"].as_u64().unwrap() as u8,
                &role(),
            )
            .await;
        session.close().await;
        let commands = server.await.unwrap_or_else(|cause| {
            panic!(
                "{}: kind={:?}; done={}; detail={}; lucky fixture server failed: {cause}",
                case["name"], result.kind, result.done, result.detail
            )
        });
        (result, commands)
    }
    #[test]
    fn rules_and_bound_actions_validate_page_specific_tiers_before_store_creation() {
        let value: Value =
            serde_json::from_str(include_str!("../../../../data/lucky-rules.json")).unwrap();
        for alter in 0..5 {
            let mut bad = value.clone();
            match alter {
                0 => bad["schema"] = json!(2),
                1 => bad["pages"] = json!({}),
                2 => bad["pages"]["1"]["1"]["awards"] = json!([[1, 0]]),
                3 => bad["pages"]["1"]["2"]["threshold"] = json!(100),
                _ => bad["pages"]["1"]["1"]["id"] = json!(6),
            }
            assert!(parse_rules(bad).is_err());
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("lucky.sqlite3");
        let journal = Journal::new(&path);
        for (page, id) in [(0, 1), (1, 0), (1, 6), (2, 1), (3, 1), (2, 11)] {
            assert!(!valid_reward_id(page, id));
            assert!(journal
                .reserve(
                    &identity(),
                    FreeAction::LuckyReward(page, id),
                    "fixture",
                    NOW,
                    &json!({"synthetic":true})
                )
                .is_err());
        }
        assert!(!path.exists());
        assert!(valid_reward_id(1, 1));
        assert!(valid_reward_id(2, 6));
        assert_eq!(FreeAction::LuckyReward(2, 6).command(), 16640);
    }
    #[test]
    fn final_claim_requires_all_lower_tiers_and_public_logs_stay_typed() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        let mut before = normal["before"].clone();
        before["dial_data"][0]["lucky"] = json!(1000);
        let state = state(before.clone(), rules().unwrap()).unwrap();
        assert!(state.expected(1, 5, rules().unwrap()).is_err());
        for bad in [
            json!({}),
            json!({"dial_data":null}),
            json!({"dial_data":[],"_trailing":0}),
            {
                let mut v = before.clone();
                v["dial_data"][0]["lucky"] = json!(true);
                v
            },
            {
                let mut v = before.clone();
                v["dial_data"][0]["log_list"] = json!([{"role_name":"partial"}]);
                v
            },
        ] {
            assert!(super::state(bad, rules().unwrap()).is_err());
        }
    }
    #[tokio::test]
    async fn python_progress_transcripts_match_codec_payloads_rounds_and_confirmed_counts() {
        for case in cases() {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("lucky.sqlite3");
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
                .all(|command| [16637, 16640].contains(command)));
            if !commands.contains(&16640) {
                assert!(!path.exists());
            } else {
                assert_eq!(
                    Journal::new(&path)
                        .ensure_clear(&identity(), "lucky")
                        .is_ok(),
                    case["ok"] == true || case["name"] == "reject",
                    "{}",
                    case["name"]
                );
            }
            if case["ok"] == true {
                assert_eq!(
                    result.remaining_rewards as u64,
                    case["remaining"].as_u64().unwrap(),
                    "{}",
                    case["name"]
                );
            }
            if case["name"] == "multiple-rounds" {
                let db = rusqlite::Connection::open(&path).unwrap();
                assert_eq!(result.done, 11);
                assert_eq!(db.query_row("SELECT COUNT(DISTINCT cycle) FROM free_reward_receipts WHERE state='confirmed'",[],|row|row.get::<_,usize>(0)).unwrap(),3);
            }
            if case["name"] == "public-logs" {
                assert_eq!(
                    result.evidence.last().unwrap()["lastState"]["dial_data"][0]["log_list"]
                        .as_array()
                        .unwrap()
                        .len(),
                    3
                );
            }
        }
    }
    #[tokio::test]
    async fn unknown_disconnection_stop_day_or_ack_never_replays_after_reopening_store() {
        let cases = cases();
        let case = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for fault in [
            Fault::EofFirst,
            Fault::EofSecond,
            Fault::CancelFirst,
            Fault::CancelSecond,
            Fault::NewDay,
            Fault::WrongAck,
            Fault::TrailingAck,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("lucky.sqlite3");
            let (result, commands) = replay(case, &Journal::new(&path), fault).await;
            let partial = [Fault::EofSecond, Fault::CancelSecond].contains(&fault);
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, usize::from(partial));
            assert_eq!(result.remaining_rewards, if partial { 2 } else { 3 });
            assert_eq!(
                commands.iter().filter(|command| **command == 16640).count(),
                if partial { 2 } else { 1 }
            );
            assert!(Journal::new(&path)
                .ensure_clear(&identity(), "lucky")
                .is_err());
            let (again, replayed) = replay(case, &Journal::new(&path), Fault::ExistingFence).await;
            assert_eq!(again.kind, Kind::Failed);
            assert!(replayed.is_empty());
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

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Change {
        Stable,
        Logs,
        Reorder,
        RefreshZero,
        Count,
        Luck,
        FirstType,
        Claimed,
        Refresh,
        PoolId,
        PoolStatus,
        PoolPosition,
        OtherPage,
        RemovedPage,
        DuplicatePage,
        NativeTail,
        NativeShort,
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
        Cancel,
        CancelSaveFailure,
        QueuedRole,
        QueuedDay,
        QueuedCancel,
        CancelHandoff,
        Eof,
        CancelAfter,
        Reject,
        RefusalNative,
        RefusalRole,
        WrongAck,
        SecondNative,
    }
    fn guarded_identity() -> String {
        crate::spending::identity("guarded-lucky", "gjx", 7, "ns_300").unwrap()
    }
    fn base_state(change: Change) -> State {
        let normal = cases()
            .into_iter()
            .find(|case| case["name"] == "normal")
            .unwrap();
        let mut value = normal["before"].clone();
        if change == Change::RefreshZero {
            for page in value["dial_data"].as_array_mut().unwrap() {
                page["end_time"] = json!(0);
            }
        }
        state(value, rules().unwrap()).unwrap()
    }
    fn changed_state(
        current: &State,
        change: Change,
        changed: bool,
        claims: usize,
        reads: usize,
    ) -> Value {
        let mut value = serde_json::to_value(current).unwrap();
        if changed {
            match change {
                Change::Logs => {
                    for page in value["dial_data"].as_array_mut().unwrap() {
                        page["log_list"] =
                            json!([{"role_name":"Public","bid":100,"num":reads as u32}]);
                    }
                }
                Change::Reorder => {
                    value["dial_data"].as_array_mut().unwrap().reverse();
                    for page in value["dial_data"].as_array_mut().unwrap() {
                        page["lucky_award"].as_array_mut().unwrap().reverse();
                        page["rand_lists"].as_array_mut().unwrap().reverse();
                    }
                }
                Change::Count => value["dial_data"][0]["count"] = json!(21),
                Change::Luck => value["dial_data"][0]["lucky"] = json!(301),
                Change::FirstType => value["dial_data"][0]["frist_type"] = json!(1),
                Change::Claimed => value["dial_data"][0]["lucky_award"] = json!([{"lucky":1}]),
                Change::Refresh => value["dial_data"][0]["end_time"] = json!(1793200001),
                Change::PoolId => value["dial_data"][0]["rand_lists"][0]["id"] = json!(102),
                Change::PoolStatus => value["dial_data"][0]["rand_lists"][0]["status"] = json!(1),
                Change::PoolPosition => value["dial_data"][0]["rand_lists"][0]["pos"] = json!(2),
                Change::OtherPage => value["dial_data"][1]["count"] = json!(21),
                Change::RemovedPage => {
                    value["dial_data"].as_array_mut().unwrap().pop();
                }
                Change::DuplicatePage => {
                    let page = value["dial_data"][0].clone();
                    value["dial_data"].as_array_mut().unwrap().push(page);
                }
                Change::SecondNative if reads >= 4 => value["dial_data"][0]["count"] = json!(21),
                Change::RefusalNative if claims > 0 => value["dial_data"][0]["count"] = json!(21),
                _ => {}
            }
        }
        value
    }
    type Rows = Vec<(String, String, String, String, i64)>;
    fn rows(path: &std::path::Path) -> Rows {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement=db.prepare(
            "SELECT state,before_json,COALESCE(after_json,''),cycle,day FROM free_reward_receipts WHERE identity=? ORDER BY rowid"
        ).unwrap();
        statement
            .query_map([guarded_identity()], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    fn foreign_rows(path: &std::path::Path) -> Vec<Vec<rusqlite::types::Value>> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement = db
            .prepare("SELECT * FROM free_reward_receipts WHERE identity<>? ORDER BY id")
            .unwrap();
        statement
            .query_map([guarded_identity()], |row| {
                (0..11)
                    .map(|index| row.get(index))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
    struct GuardRun {
        result: ResultSummary,
        claims: Vec<(u32, u32)>,
        commands: Vec<u16>,
        rows: Rows,
    }
    async fn guarded_fixture(prepared: bool, change: Change) -> GuardRun {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("guarded.sqlite3");
        let journal = Journal::new(&path);
        let foreign = crate::spending::identity("original", "gjx", 8, "ns_300").unwrap();
        let mut old = journal
            .reserve(
                &foreign,
                FreeAction::Sign,
                "original-cycle",
                NOW,
                &json!({"original":"immutable"}),
            )
            .unwrap();
        old.prepare_send(NOW).unwrap();
        drop(old);
        let original = foreign_rows(&path);
        if change == Change::CancelSaveFailure {
            rusqlite::Connection::open(&path).unwrap().execute_batch(
                "CREATE TRIGGER refuse_unsent BEFORE UPDATE OF state ON free_reward_receipts WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'test-save-fault'); END;"
            ).unwrap();
        }
        let (start, started) = std::sync::mpsc::channel();
        let (ready, wait_ready) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (notice, mut noticed) = tokio::sync::oneshot::channel();
        let lock_path = path.clone();
        let lock = std::thread::spawn(move || {
            started
                .recv_timeout(std::time::Duration::from_secs(6))
                .expect("lucky durable hook reached");
            let db = rusqlite::Connection::open(lock_path).unwrap();
            db.execute_batch("BEGIN IMMEDIATE").unwrap();
            let owned: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM free_reward_receipts WHERE identity=?",
                    [guarded_identity()],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(owned, i64::from(prepared));
            if prepared {
                let state: String = db
                    .query_row(
                        "SELECT state FROM free_reward_receipts WHERE identity=?",
                        [guarded_identity()],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(state, "reserved");
            }
            ready.send(()).unwrap();
            notice.send(()).unwrap();
            released
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("lucky actual SQL wait released");
            db.execute_batch("COMMIT").unwrap();
        });
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let (queue_ready, wait_queue) = std::sync::mpsc::channel();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let anchor = std::time::Instant::now();
            let mut initialized = false;
            let mut changed = false;
            let mut release = Some(release);
            let mut signature = None;
            let mut index = 0;
            let mut commands = vec![];
            let mut claims = vec![];
            let mut current = base_state(change);
            let mut reads = 0;
            let mut last_clock: Option<(i64, std::time::Instant)> = None;
            let mut durable_clock_observed = false;
            loop {
                let len = tokio::select! {
                    incoming=stream.read_u32()=>match incoming {Ok(len)=>len,Err(_)=>break},
                    held=&mut noticed,if !changed=>{
                        held.expect("lucky lock notification");
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        changed=true;
                        let mut push=vec![];
                        match change {
                            Change::Rid|Change::Server|Change::Name=>{
                                let mut data=role_data(&codec);
                                match change {
                                    Change::Rid=>data["rid"]=json!(8),
                                    Change::Server=>data["srv_id"]=json!("ns_301"),
                                    _=>data["name"]=json!("Other"),
                                }
                                push.extend(frame(&codec,10301,&data));
                            }
                            Change::BadRole=>push.extend(crate::codec::frame(10301,&[0]).unwrap()),
                            Change::TailRole=>{
                                let mut body=crate::codec::encode_fields(&codec.schema.recv["10301"],&role_data(&codec),0).unwrap();
                                body.push(9);push.extend(crate::codec::frame(10301,&body).unwrap());
                            }
                            Change::Day=>push.extend(frame(&codec,1199,&json!({"time":NOW+86400}))),
                            Change::ClockBack=>push.extend(frame(&codec,1199,&json!({"time":NOW-20}))),
                            Change::BadClock=>push.extend(crate::codec::frame(1199,&[0]).unwrap()),
                            Change::Cancel|Change::CancelSaveFailure=>remote_cancel.cancel(),
                            _=>{}
                        }
                        if !push.is_empty() {stream.write_all(&push).await.unwrap();}
                        tokio::time::sleep(if matches!(change,Change::FrozenClock|Change::MovingClock) {
                            std::time::Duration::from_millis(1200)
                        }else{std::time::Duration::from_millis(80)}).await;
                        if matches!(change,Change::FrozenClock|Change::MovingClock) {
                            let (previous,observed_at)=last_clock.expect("native lucky clock before SQL wait");
                            assert!(observed_at.elapsed()>=std::time::Duration::from_secs(1));
                            let time=if change==Change::FrozenClock {
                                previous
                            }else{
                                NOW+anchor.elapsed().as_secs() as i64
                            };
                            if change==Change::MovingClock {assert!(time>previous);}
                            else {assert_eq!(time,previous);}
                            stream.write_all(&frame(&codec,1199,&json!({"time":time}))).await.unwrap();
                            last_clock=Some((time,std::time::Instant::now()));
                            durable_clock_observed=true;
                        }
                        release.take().unwrap().send(()).unwrap();continue;
                    }
                };
                let mut bytes = vec![0; len as usize];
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
                let signed = signature.take().expect("every lucky command is signed");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                commands.push(command);
                if !initialized {
                    stream
                        .write_all(&frame(&codec, 10301, &role_data(&codec)))
                        .await
                        .unwrap();
                    initialized = true;
                }
                let value = match command {
                    1199 => {
                        let time = if changed && change == Change::Day {
                            NOW + 86400
                        } else if changed && change == Change::ClockBack {
                            NOW - 20
                        } else if changed && change == Change::FrozenClock {
                            last_clock.expect("native lucky frozen sample").0
                        } else {
                            NOW + anchor.elapsed().as_secs() as i64
                        };
                        json!({"time":time})
                    }
                    16637 => {
                        reads += 1;
                        changed_state(&current, change, changed, claims.len(), reads)
                    }
                    10905 => {
                        queue_ready.send(()).unwrap();
                        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                        match change {
                            Change::QueuedRole => {
                                let mut value = role_data(&codec);
                                value["rid"] = json!(8);
                                stream
                                    .write_all(&frame(&codec, 10301, &value))
                                    .await
                                    .unwrap();
                            }
                            Change::QueuedDay => stream
                                .write_all(&frame(&codec, 1199, &json!({"time":NOW+86400})))
                                .await
                                .unwrap(),
                            Change::QueuedCancel => remote_cancel.cancel(),
                            _ => panic!("unexpected lucky actor queue"),
                        }
                        json!({"world_lev":70})
                    }
                    16640 => {
                        let kind = values["type"].as_u64().unwrap() as u32;
                        let id = values["id"].as_u64().unwrap() as u32;
                        assert_eq!(values, json!({"type":kind,"id":id}));
                        claims.push((kind, id));
                        if change == Change::Eof {
                            break;
                        }
                        if change == Change::CancelAfter {
                            remote_cancel.cancel();
                            break;
                        }
                        let refusal = matches!(
                            change,
                            Change::Reject | Change::RefusalNative | Change::RefusalRole
                        );
                        if !refusal {
                            current = current.expected(kind, id, rules().unwrap()).unwrap();
                        }
                        if change == Change::RefusalRole {
                            let mut value = role_data(&codec);
                            value["rid"] = json!(8);
                            stream
                                .write_all(&frame(&codec, 10301, &value))
                                .await
                                .unwrap();
                        }
                        json!({"code":if refusal {0}else{1},"msg":"",
                            "type":if change==Change::WrongAck {3}else{kind}})
                    }
                    _ => panic!("unexpected guarded lucky command {command}"),
                };
                let mut raw = crate::codec::encode_fields(
                    &codec.schema.recv[&command.to_string()],
                    &value,
                    0,
                )
                .unwrap();
                if changed
                    && command == 16637
                    && matches!(change, Change::NativeTail | Change::NativeShort)
                {
                    if change == Change::NativeTail {
                        raw.push(9);
                    } else {
                        raw.pop();
                    }
                }
                if changed && command == 1199 && change == Change::BadClock {
                    raw.truncate(1);
                }
                if stream
                    .write_all(&crate::codec::frame(command, &raw).unwrap())
                    .await
                    .is_err()
                {
                    break;
                }
                if command == 1199 {
                    last_clock = Some((value["time"].as_i64().unwrap(), std::time::Instant::now()));
                }
            }
            assert!(signature.is_none(), "no orphan gameplay signature");
            assert_eq!(
                durable_clock_observed,
                matches!(change, Change::FrozenClock | Change::MovingClock),
                "lucky native sample at the held SQL boundary"
            );
            (commands, claims)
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
        let queued_session = Arc::clone(&session);
        let run_cancel = cancel.clone();
        let queued_cancel = cancel.clone();
        let run_journal = journal.clone();
        let result = tokio::task::spawn_blocking(move || {
            DURABLE_BOUNDARY.with(|slot| {
                *slot.borrow_mut() = Some((
                    prepared,
                    Box::new(move || {
                        start.send(()).unwrap();
                        wait_ready.recv().unwrap();
                    }),
                ))
            });
            if matches!(
                change,
                Change::QueuedRole
                    | Change::QueuedDay
                    | Change::QueuedCancel
                    | Change::CancelHandoff
            ) {
                HANDOFF_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some(Box::new(move || {
                        if change == Change::CancelHandoff {
                            queued_cancel.cancel();
                            return;
                        }
                        tokio::runtime::Handle::current().spawn(async move {
                            let result = queued_session
                                .request(
                                    &Codec::new(crate::PROTOCOL).unwrap(),
                                    crate::transport::RequestSpec {
                                        command: 10905,
                                        expected: 10905,
                                        effect: crate::transport::Effect::ReadOnly,
                                        timeout: std::time::Duration::from_secs(6),
                                    },
                                    &json!({}),
                                    &queued_cancel,
                                )
                                .await;
                            if change != Change::QueuedCancel {
                                result.unwrap();
                            }
                        });
                        wait_queue.recv().unwrap();
                    }))
                });
            }
            let result = tokio::runtime::Handle::current().block_on(async {
                Engine::new(&run_session, &run_journal, &guarded_identity(), &run_cancel)
                    .unwrap()
                    .lucky(false, true, 50, &role())
                    .await
            });
            DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            HANDOFF_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            result
        })
        .await
        .unwrap();
        session.close().await;
        lock.join().unwrap();
        let (commands, claims) = server.await.unwrap();
        assert_eq!(foreign_rows(&path), original);
        let own = rows(&path);
        let mut expected = base_state(change);
        for (position, row) in own.iter().enumerate() {
            let before: Value = serde_json::from_str(&row.1).unwrap();
            let before = state(before, rules().unwrap()).unwrap();
            assert!(before.same_personal_state(&expected));
            let page = expected.page(if position < 2 { 1 } else { 2 }).unwrap();
            assert_eq!(
                row.3,
                format!("refresh-{}-luck-{}", page.end_time, page.lucky)
            );
            assert_eq!(row.4, crate::spending::server_day(NOW).unwrap());
            if let Some(&(kind, id)) = claims.get(position) {
                if row.0 == "confirmed" {
                    expected = expected.expected(kind, id, rules().unwrap()).unwrap();
                }
            }
        }
        GuardRun {
            result,
            claims,
            commands,
            rows: own,
        }
    }
    fn unsent(run: GuardRun, change: Change) {
        assert_eq!(
            run.result.kind,
            Kind::Failed,
            "{change:?}: {}",
            run.result.detail
        );
        assert_eq!(run.result.done, 0);
        assert!(run.claims.is_empty(), "{change:?}");
        assert_eq!(run.rows.len(), 1);
        assert_eq!(run.rows[0].0, "not_sent", "{change:?}");
        assert!(run
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true && row["attempted"] == false));
    }
    #[tokio::test]
    async fn actual_lucky_sql_waits_pin_full_personal_state_role_clock_and_refresh_identity() {
        for prepared in [false, true] {
            for change in [
                Change::Count,
                Change::Luck,
                Change::FirstType,
                Change::Claimed,
                Change::Refresh,
                Change::PoolId,
                Change::PoolStatus,
                Change::PoolPosition,
                Change::OtherPage,
                Change::RemovedPage,
                Change::DuplicatePage,
                Change::NativeTail,
                Change::NativeShort,
                Change::Rid,
                Change::Server,
                Change::Name,
                Change::BadRole,
                Change::TailRole,
                Change::Day,
                Change::ClockBack,
                Change::BadClock,
                Change::FrozenClock,
                Change::Cancel,
            ] {
                unsent(guarded_fixture(prepared, change).await, change);
            }
        }
    }
    #[tokio::test]
    async fn lucky_actual_sql_waits_allow_only_public_logs_order_normalization_and_nonexpiry_refresh(
    ) {
        for prepared in [false, true] {
            for change in [
                Change::Stable,
                Change::Logs,
                Change::Reorder,
                Change::RefreshZero,
                Change::MovingClock,
            ] {
                let run = guarded_fixture(prepared, change).await;
                assert_eq!(
                    run.result.kind,
                    Kind::Completed,
                    "{change:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.result.done, 3);
                assert_eq!(run.claims, vec![(1, 1), (1, 2), (2, 6)]);
                assert!(run.rows.iter().all(|row| row.0 == "confirmed"));
                assert!(run
                    .commands
                    .iter()
                    .all(|command| [1199, 16637, 16640].contains(command)));
            }
        }
    }
    #[tokio::test]
    async fn lucky_queued_scope_and_handoff_cancellation_never_emit_a_claim_or_signature() {
        for change in [
            Change::QueuedRole,
            Change::QueuedDay,
            Change::QueuedCancel,
            Change::CancelHandoff,
        ] {
            unsent(guarded_fixture(true, change).await, change);
        }
        let run = guarded_fixture(true, Change::CancelSaveFailure).await;
        assert_eq!(run.result.kind, Kind::Failed);
        assert!(run.claims.is_empty());
        assert_eq!(run.rows[0].0, "attempted");
        assert!(run.result.detail.contains("保存失败"));
    }
    #[tokio::test]
    async fn lucky_negative_ack_requires_original_context_and_wire_unknowns_stay_attempted() {
        for change in [
            Change::Reject,
            Change::RefusalNative,
            Change::RefusalRole,
            Change::WrongAck,
            Change::Eof,
            Change::CancelAfter,
        ] {
            let run = guarded_fixture(true, change).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert_eq!(run.result.done, 0);
            assert_eq!(run.claims, vec![(1, 1)]);
            assert_eq!(
                run.rows[0].0,
                if change == Change::Reject {
                    "rejected"
                } else {
                    "attempted"
                }
            );
        }
    }
    #[tokio::test]
    async fn lucky_second_preflight_drift_preserves_confirmed_prefix_and_remaining_budget() {
        let run = guarded_fixture(true, Change::SecondNative).await;
        assert_eq!(run.result.kind, Kind::Failed);
        assert_eq!(run.result.done, 1);
        assert_eq!(run.result.remaining_rewards, 2);
        assert_eq!(run.claims, vec![(1, 1)]);
        assert_eq!(
            run.rows
                .iter()
                .map(|row| row.0.as_str())
                .collect::<Vec<_>>(),
            vec!["confirmed", "not_sent"]
        );
    }
    #[tokio::test]
    async fn lucky_crash_reserved_and_prepared_remain_fenced_on_reopen_and_next_day() {
        for prepared in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("crash.sqlite3");
            let journal = Journal::new(&path);
            let before = serde_json::to_value(base_state(Change::Stable)).unwrap();
            let mut permit = journal
                .reserve(
                    &guarded_identity(),
                    FreeAction::LuckyReward(1, 1),
                    "refresh-1793200000-luck-300",
                    NOW,
                    &before,
                )
                .unwrap();
            if prepared {
                permit.prepare_send(NOW).unwrap();
            }
            drop(permit);
            let original = rows(&path);
            let reopened = Journal::new(&path);
            assert!(reopened.ensure_clear(&guarded_identity(), "lucky").is_err());
            assert!(reopened
                .reserve(
                    &guarded_identity(),
                    FreeAction::LuckyReward(1, 2),
                    "new-next-day",
                    NOW + 86400,
                    &before
                )
                .is_err());
            assert_eq!(rows(&path), original);
        }
    }
}
