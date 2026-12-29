use super::*;
use std::{sync::OnceLock, time::Instant};

#[derive(Debug, Deserialize)]
struct Rule {
    id: u16,
    name: String,
    award: Vec<(u32, u32)>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    schema: u8,
    rank_levels: BTreeMap<String, Rule>,
    availability: Availability,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Availability {
    personal_level: u16,
    world_level: u16,
}
struct Rules {
    rank_levels: BTreeMap<u16, Rule>,
    availability: Availability,
}
fn parse_rules(value: Value) -> Result<Rules, String> {
    let config: Config = serde_json::from_value(value).map_err(|_| "精英賽段位奖励配置不完整")?;
    if config.schema != 2
        || config.rank_levels.is_empty()
        || config.availability.personal_level == 0
        || config.availability.world_level == 0
    {
        return Err("精英賽段位奖励配置缺失".into());
    }
    let mut result = BTreeMap::new();
    for (key, row) in config.rank_levels {
        if row.id == 0
            || key != row.id.to_string()
            || row.name.is_empty()
            || row
                .award
                .iter()
                .any(|(bid, count)| *bid == 0 || *count == 0)
        {
            return Err("精英賽段位奖励身份或内容无效".into());
        }
        result.insert(row.id, row);
    }
    Ok(Rules {
        rank_levels: result,
        availability: config.availability,
    })
}
fn rules() -> Result<&'static Rules, String> {
    static RULES: OnceLock<Result<Rules, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let value =
                serde_json::from_str(include_str!("../../../../data/elite-rank-rules.json"))
                    .map_err(|_| "精英賽段位奖励配置不可用")?;
            parse_rules(value)
        })
        .as_ref()
        .map_err(Clone::clone)
}
pub(crate) fn valid_rank_level(level: u32) -> bool {
    u16::try_from(level).ok().is_some_and(|level| {
        rules().is_ok_and(|rules| {
            rules
                .rank_levels
                .get(&level)
                .is_some_and(|rule| !rule.award.is_empty())
        })
    })
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct RankRow {
    lev: u16,
    flag: u8,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Promotion {
    count: u8,
    flag: u8,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct State {
    lev: u32,
    score: i32,
    day_combat_count: u32,
    day_buy_count: u32,
    match_cd_time: u32,
    rank: u16,
    is_king: u8,
    promoted_info: Vec<Promotion>,
    state: u8,
    period: u32,
    start_time: u32,
    end_time: u32,
    state_time: u32,
    lev_reward: Vec<RankRow>,
    zone_id: i32,
    day_max_buy_count: u32,
    is_skip: u32,
    rmb_status: u8,
}
fn rank_rows(rows: &[RankRow], rules: &Rules) -> Result<BTreeMap<u16, u8>, String> {
    let mut result = BTreeMap::new();
    for row in rows {
        let rule = rules
            .rank_levels
            .get(&row.lev)
            .ok_or("精英賽段位奖励身份未知")?;
        if row.flag > 2
            || result.insert(row.lev, row.flag).is_some()
            || row.flag == 1 && rule.award.is_empty()
        {
            return Err("精英賽段位奖励状态重复、无效或没有奖励".into());
        }
    }
    Ok(result)
}
fn state(value: Value, rules: &Rules) -> Result<State, String> {
    let mut state: State =
        serde_json::from_value(value).map_err(|_| "精英賽段位状态、计时或有符号分数不完整")?;
    if state.lev != 0
        && !u16::try_from(state.lev)
            .ok()
            .is_some_and(|level| rules.rank_levels.contains_key(&level))
        || state.is_king > 1
        || state.rmb_status > 1
    {
        return Err("精英賽当前段位、身份或特权状态无效".into());
    }
    let rows = rank_rows(&state.lev_reward, rules)?;
    if state.period == 0 && rows.values().any(|flag| *flag == 1) {
        return Err("精英賽可领奖赛季未确认".into());
    }
    state.lev_reward.sort_by_key(|row| row.lev);
    Ok(state)
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    code: u8,
    msg: String,
    lev_reward: Vec<RankRow>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Status {
    state: u8,
    end_time: u32,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WorldLevel {
    world_lev: u16,
}
fn world_level(value: Value) -> Result<WorldLevel, String> {
    let result: WorldLevel =
        serde_json::from_value(value).map_err(|_| "精英賽世界等级状态不完整")?;
    if result.world_lev == 0 {
        return Err("精英賽世界等级无效".into());
    }
    Ok(result)
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Power {
    order: u8,
    power: u32,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    best_mvp: u32,
    my_score: u32,
    my_elite_lev: u32,
    period: u32,
    max_lev: u16,
    max_score: u32,
    combat_win_count1: u32,
    combat_all_count1: u32,
    combat_win_count2: u8,
    combat_all_count2: u32,
    max_dps: u32,
    winning_streak: u32,
    rid: u32,
    srv_id: String,
    name: String,
    lev: u32,
    sex: u32,
    g_rid: u32,
    g_srv_id: String,
    gname: String,
    power: Vec<Power>,
    face: u32,
    score: u32,
    elite_lev: u32,
    avatar_id: u32,
    face_update_time: u32,
    face_file: String,
    log_zone_id: u32,
    log_rank: u32,
    use_skin: u32,
}
impl State {
    fn ready(&self) -> Vec<u16> {
        self.lev_reward
            .iter()
            .filter(|row| row.flag == 1)
            .map(|row| row.lev)
            .collect()
    }
    fn expected(&self, level: u16) -> Result<Self, String> {
        let mut result = self.clone();
        result
            .lev_reward
            .iter_mut()
            .find(|row| row.lev == level && row.flag == 1)
            .ok_or("精英賽目标不是当前可领段位")?
            .flag = 2;
        Ok(result)
    }
    fn same_context(&self, after: &Self, elapsed: Duration) -> bool {
        if !self
            .state_time
            .checked_sub(after.state_time)
            .is_some_and(|decrease| f64::from(decrease) <= elapsed.as_secs_f64() + 2.0)
        {
            return false;
        }
        let mut expected = self.clone();
        expected.state_time = after.state_time;
        expected == *after
    }
    fn confirms(
        &self,
        ack: &Ack,
        after: &Self,
        level: u16,
        elapsed: Duration,
        rules: &Rules,
    ) -> Result<bool, String> {
        let expected = self.expected(level)?;
        if ack.code != 1
            || rank_rows(&ack.lev_reward, rules)? != rank_rows(&expected.lev_reward, rules)?
        {
            return Ok(false);
        }
        Ok(expected.same_context(after, elapsed))
    }
    fn observation(&self, rules: &Rules) -> Observation {
        let count = self.ready().len();
        let name = u16::try_from(self.lev)
            .ok()
            .and_then(|level| rules.rank_levels.get(&level))
            .map(|row| row.name.as_str())
            .unwrap_or("未定段");
        Observation {
            label: "精英賽領獎".into(),
            state: if count > 0 {
                ObservationState::Ready
            } else {
                ObservationState::Info
            },
            detail: format!("第 {} 期；当前段位 {name}；可领 {count} 项", self.period),
        }
    }
}
impl Engine<'_> {
    async fn elite_personal_level(&self) -> Result<(u16, u64), String> {
        self.check()?;
        let assets = self
            .session
            .latest_assets()
            .await
            .ok_or("精英賽当前连接缺少角色等级状态")?;
        let level = assets
            .data
            .as_ref()
            .filter(|value| crate::login::gateway::valid_assets(value))
            .and_then(|value| value.get("lev"))
            .and_then(Value::as_u64)
            .and_then(|value| u16::try_from(value).ok())
            .filter(|value| *value > 0)
            .ok_or("精英賽当前连接角色等级无效")?;
        Ok((level, assets.sequence))
    }
    pub async fn elite_ranks(
        &self,
        dry: bool,
        claim: bool,
        maximum: u8,
        role: &Role,
    ) -> ResultSummary {
        let mut result = ResultSummary::new("eliteclaim");
        let work=async {
            if maximum>50{return Err("精英賽本轮领取上限必须为0至50".into());}
            let rules=rules()?;
            let preview=dry || !claim || maximum==0;
            if !preview{self.journal.ensure_clear_with_approval(self.identity,"eliteclaim",self.full_approval)?;}
            let (scope,constraints)=self.basic_scope(role).await?;
            let (level,asset_sequence)=self.elite_personal_level().await?;
            self.basic_guard(&scope,&constraints).await?;
            result.evidence.push(json!({"availability":"personal-level","sourceCommand":10302,
                "assetSequence":asset_sequence,"roleLevel":level,"required":rules.availability}));
            if level<rules.availability.personal_level{
                result.kind=Kind::Deferred;
                result.detail=format!("精英賽尚未解锁：当前角色等级{level}，需要{}级；未查询比赛或领取",
                    rules.availability.personal_level);
                result.observations.push(Observation{label:"精英賽开放条件".into(),
                    state:ObservationState::Info,detail:result.detail.clone()});
                return Ok(());
            }
            let world=world_level(self.basic_read(&scope,&constraints,10905).await?)?;
            self.basic_guard(&scope,&constraints).await?;
            result.evidence.push(json!({"command":10905,"values":{},"reply":world,
                "required":rules.availability,"roleLevel":level}));
            if world.world_lev<rules.availability.world_level{
                result.kind=Kind::Deferred;
                result.detail=format!("精英賽尚未解锁：当前世界等级{}，需要{}级；未查询比赛或领取",
                    world.world_lev,rules.availability.world_level);
                result.observations.push(Observation{label:"精英賽开放条件".into(),
                    state:ObservationState::Info,detail:result.detail.clone()});
                return Ok(());
            }
            let mut current=state(self.basic_read(&scope,&constraints,24900).await?,rules)?;
            let mut observed=Instant::now();
            self.basic_guard(&scope,&constraints).await?;
            let mut due=current.ready();
            result.remaining_rewards=due.len();
            result.observations.push(current.observation(rules));
            result.evidence.push(json!({"command":24900,"state":current,"remainingReady":due,
                "maxClaim":maximum,"claim":claim}));
            if current.state==0{
                result.kind=Kind::Deferred;
                result.detail=format!("精英賽当前赛季未开放；保留{}项已知可领状态，未领取或查询比赛",due.len());
                return Ok(());
            }
            let mut confirmed=BTreeSet::new();
            while let Some(&level)=due.first().filter(|_|!preview && result.done<usize::from(maximum)) {
                if !confirmed.insert(level){return Err("精英賽已确认段位再次显示可领，未重复领取".into());}
                let now=self.basic_guard(&scope,&constraints).await?.server_time();
                let cycle=format!("season-{}-start-{}-end-{}-zone-{}",
                    current.period,current.start_time,current.end_time,current.zone_id);
                let before=serde_json::to_value(&current).map_err(|_|"精英賽段位状态不可用")?;
                #[cfg(test)]
                tests::durable_boundary(false);
                let mut permit=self.journal.reserve(self.identity,FreeAction::EliteRank(level.into()),&cycle,now,&before)?;
                #[cfg(test)]
                tests::durable_boundary(true);
                permit.prepare_send(now)?;
                let preflight=async {
                    let (personal,asset_sequence)=self.elite_personal_level().await?;
                    let mut send_constraints=Constraints::role_day();
                    send_constraints.require_personal_level(rules.availability.personal_level)?;
                    let world=world_level(self.basic_read(&scope,&send_constraints,10905).await?)?;
                    let protected=state(self.basic_read(&scope,&send_constraints,24900).await?,rules)?;
                    let protected_at=Instant::now();
                    if personal<rules.availability.personal_level || world.world_lev<rules.availability.world_level
                        || protected.state==0 || !current.same_context(&protected,observed.elapsed())
                        || !protected.ready().contains(&level) {
                        return Err("精英賽原定开放条件、赛季或可领奖状态已变化，未发送".into());
                    }
                    let guard=self.basic_guard(&scope,&send_constraints).await?;
                    Ok::<_,String>((protected,protected_at,personal,asset_sequence,world,guard))
                }.await;
                let (protected,protected_at,personal,asset_sequence,protected_world,guard)=match preflight {
                    Ok(value)=>value,
                    Err(cause)=>return Err(Self::basic_unsent(&mut permit,&mut result,24915,cause)),
                };
                result.evidence.push(json!({"command":24915,"lev":level,"cycle":cycle,"attempted":true,"confirmed":false}));
                let index=result.evidence.len()-1;
                #[cfg(test)]
                tests::handoff_boundary();
                let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                    Ok(packet)=>packet,
                    Err(cause)=>{
                        result.evidence[index]["attempted"]=json!(!cause.not_sent);
                        result.evidence[index]["notSent"]=json!(cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack:Ack=serde_json::from_value(Self::ack(packet)?)
                    .map_err(|_|"精英賽段位奖励应答不完整，未重发")?;
                if ack.code==0{
                    let (fresh_personal,_)=self.elite_personal_level().await?;
                    let fresh_world=world_level(self.basic_read(&scope,&constraints,10905).await?)?;
                    let fresh=state(self.basic_read(&scope,&constraints,24900).await?,rules)?;
                    let checked=self.basic_guard(&scope,&constraints).await?;
                    if fresh_personal<rules.availability.personal_level || fresh_world.world_lev<rules.availability.world_level
                        || !protected.same_context(&fresh,protected_at.elapsed()) {
                        return Err("精英賽拒绝后的原定赛季、开放条件或目标状态未确认，保留发送记录".into());
                    }
                    permit.reject(&json!({"before":before,"protected":protected,"ack":ack,"after":fresh,
                        "roleLevel":fresh_personal,"world":fresh_world,"wireScope":checked.evidence()}))?;
                    return Err("精英賽段位奖励领取被拒绝，未重发或继续".into());
                }
                if ack.code!=1{return Err("精英賽段位奖励应答结果未确认，未重发".into());}
                let fresh=state(self.basic_read(&scope,&constraints,24900).await?,rules)?;
                let after_observed=Instant::now();
                let elapsed=protected_at.elapsed();
                let checked=self.basic_guard(&scope,&constraints).await?;
                if !protected.confirms(&ack,&fresh,level,elapsed,rules)?{
                    return Err("精英賽段位奖励应答、新已领状态、倒计时或赛季身份未确认，未重发".into());
                }
                permit.confirm(&json!({"before":before,"protected":protected,"ack":ack,"after":fresh,
                    "roleLevel":personal,"assetSequence":asset_sequence,"world":protected_world,
                    "elapsedSeconds":elapsed.as_secs_f64(),"wireScope":checked.evidence()}))?;
                result.evidence[index]=json!({"command":24915,"lev":level,"cycle":cycle,
                    "attempted":true,"confirmed":true,"after":fresh,"name":rules.rank_levels[&level].name});
                result.done+=1;current=fresh;observed=after_observed;due=current.ready();
                result.remaining_rewards=due.len();
                result.observations[0]=current.observation(rules);
            }
            self.basic_guard(&scope,&constraints).await?;
            let status:Status=serde_json::from_value(self.basic_read(&scope,&constraints,24905).await?)
                .map_err(|_|"精英賽开战状态或倒计时不完整")?;
            result.evidence.push(json!({"command":24905,"reply":status}));
            self.basic_guard(&scope,&constraints).await?;
            let record:Record=serde_json::from_value(self.read_values(24940,json!({"period":0})).await?)
                .map_err(|_|"精英賽个人记录不完整")?;
            self.basic_guard(&scope,&constraints).await?;
            result.evidence.push(json!({"command":24940,"values":{"period":0},"reply":record}));
            result.kind=if preview{Kind::Queried}else if !due.is_empty(){Kind::Pending}
                else if result.done>0{Kind::Completed}else{Kind::Ready};
            result.detail=format!("精英賽段位奖励独立确认 {} 项；已查开战状态和个人记录",result.done);
            if !due.is_empty(){result.detail.push_str(&format!("；仍有 {} 项可领",due.len()));}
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
    const NOW: i64 = 1793621877;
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
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 90,
        }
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
        value["lev"] = json!(90);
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
    fn adapted_transcript(case: &Value) -> VecDeque<Value> {
        let original: Vec<Value> = serde_json::from_value(case["transcript"].clone()).unwrap();
        let mut script = VecDeque::new();
        let mut current = None;
        for step in original {
            let command = step["command"].as_u64().unwrap();
            if command == 24915 {
                script.push_back(json!({"command":24900,"values":{},
                    "reply":current.as_ref().unwrap()}));
            }
            script.push_back(step.clone());
            if command == 24900 {
                current = Some(step["reply"].clone());
            }
            if command == 24915 && step["reply"]["code"] == 0 {
                script.push_back(json!({"command":24900,"values":{},
                    "reply":current.as_ref().unwrap()}));
            }
        }
        script
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    fn cases() -> Vec<Value> {
        let value: Value =
            serde_json::from_str(include_str!("../../../../data/elite-contract.json")).unwrap();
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
        CountdownIncrease,
        CountdownJump,
        StateChanged,
        RankChanged,
        SeasonChanged,
        MissingAckRows,
        UnknownAckTier,
        TruncatedState,
        AuxStatusEof,
        AuxRecordEof,
        ExistingFence,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum AssetInput {
        Level(u16),
        Missing,
        Truncated,
        Trailing,
        Invalidated,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum WorldInput {
        Level(u16),
        Truncated,
        Trailing,
        Eof,
        Cancel,
        NewDay,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Preflight {
        assets: AssetInput,
        world: WorldInput,
        open_season: bool,
    }
    impl Default for Preflight {
        fn default() -> Self {
            Self {
                assets: AssetInput::Level(90),
                world: WorldInput::Level(90),
                open_season: true,
            }
        }
    }
    async fn replay(case: &Value, journal: &Journal, fault: Fault) -> (ResultSummary, Vec<u16>) {
        replay_with_preflight(case, journal, fault, Preflight::default()).await
    }
    async fn replay_with_preflight(
        case: &Value,
        journal: &Journal,
        fault: Fault,
        preflight: Preflight,
    ) -> (ResultSummary, Vec<u16>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut script = adapted_transcript(case);
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut commands = vec![];
            let mut writes = 0;
            let anchor = Instant::now();
            let mut initialized = false;
            let mut index = 0;
            let mut signature = None;
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                if command == 1197 {
                    let mut at = 0;
                    let signed = crate::codec::decode_fields(
                        &codec.schema.send["1197"],
                        &bytes[2..],
                        &mut at,
                        0,
                    )
                    .unwrap();
                    assert_eq!(at, bytes.len() - 2);
                    index += 1;
                    assert_eq!(signed["idx"], index);
                    assert!(signature.replace(signed).is_none());
                    continue;
                }
                let signed = signature.take().unwrap();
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
                    if preflight.assets != AssetInput::Missing {
                        let level = match preflight.assets {
                            AssetInput::Level(level) => level,
                            _ => 90,
                        };
                        let mut body = crate::codec::encode_fields(
                            &codec.schema.recv["10302"],
                            &json!({"lev":level,"coin":0,"activity":0}),
                            0,
                        )
                        .unwrap();
                        if preflight.assets == AssetInput::Truncated {
                            body.pop();
                        }
                        if preflight.assets == AssetInput::Trailing {
                            body.push(99);
                        }
                        stream
                            .write_all(&crate::codec::frame(10302, &body).unwrap())
                            .await
                            .unwrap();
                        if preflight.assets == AssetInput::Invalidated {
                            stream
                                .write_all(&crate::codec::frame(10305, &[0]).unwrap())
                                .await
                                .unwrap();
                        }
                    }
                    json!({"time":NOW+anchor.elapsed().as_secs() as i64})
                } else if command == 10905 {
                    commands.push(command);
                    assert_eq!(bytes[2..], codec.encode(10905, &json!({})).unwrap());
                    if [WorldInput::Eof, WorldInput::Cancel].contains(&preflight.world) {
                        if preflight.world == WorldInput::Cancel {
                            server_cancel.cancel();
                        }
                        break;
                    }
                    let level = match preflight.world {
                        WorldInput::Level(level) => level,
                        _ => 90,
                    };
                    json!({"world_lev":level})
                } else {
                    commands.push(command);
                    let step = script
                        .pop_front()
                        .expect("unexpected elite rank-reward request");
                    assert_eq!(u64::from(command), step["command"].as_u64().unwrap());
                    assert_eq!(bytes[2..], codec.encode(command, &step["values"]).unwrap());
                    step["reply"].clone()
                };
                if command == 24915 {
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
                    if fault == Fault::MissingAckRows {
                        value["lev_reward"] = json!([]);
                    }
                    if fault == Fault::UnknownAckTier {
                        value["lev_reward"][0]["lev"] = json!(99);
                    }
                }
                if (fault == Fault::AuxStatusEof && command == 24905)
                    || (fault == Fault::AuxRecordEof && command == 24940)
                {
                    break;
                }
                if command == 24900 {
                    // Legacy Python fixtures defaulted state to zero before availability existed.
                    if preflight.open_season {
                        value["state"] = json!(2);
                    }
                    if fault == Fault::CountdownJump {
                        value["state_time"] = json!(if writes > 0 { 0 } else { 100 });
                    }
                    if fault == Fault::CountdownIncrease && writes > 0 {
                        value["state_time"] = json!(100);
                    }
                    if fault == Fault::StateChanged && writes > 0 {
                        value["state"] = json!(1);
                    }
                    if fault == Fault::RankChanged && writes > 0 {
                        value["rank"] = json!(5);
                    }
                    if fault == Fault::SeasonChanged && writes > 0 {
                        value["period"] = json!(6);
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
                if preflight.world == WorldInput::NewDay && command == 10905 {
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
                if fault == Fault::TrailingAck && command == 24915 {
                    raw.push(0);
                }
                if fault == Fault::TruncatedState && command == 24900 {
                    raw.pop();
                }
                if preflight.world == WorldInput::Truncated && command == 10905 {
                    raw.pop();
                }
                if preflight.world == WorldInput::Trailing && command == 10905 {
                    raw.push(99);
                }
                stream
                    .write_all(&crate::codec::frame(command, &raw).unwrap())
                    .await
                    .unwrap();
            }
            if fault == Fault::None && preflight == Preflight::default() {
                assert!(script.is_empty(), "unused Python elite transcript requests");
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
            .elite_ranks(
                case["options"]["dry_run"].as_bool().unwrap(),
                case["options"]["claim"].as_bool().unwrap(),
                case["options"]["max_claim"].as_u64().unwrap() as u8,
                &role(),
            )
            .await;
        session.close().await;
        (result, server.await.unwrap())
    }
    #[test]
    fn public_rules_and_bound_level_actions_validate_native_field_range_and_nonempty_awards() {
        let base: Value =
            serde_json::from_str(include_str!("../../../../data/elite-rank-rules.json")).unwrap();
        assert_eq!(rules().unwrap().rank_levels.len(), 22);
        assert_eq!(rules().unwrap().rank_levels[&1].name, "實習尖兵");
        assert_eq!(rules().unwrap().availability.personal_level, 90);
        assert_eq!(rules().unwrap().availability.world_level, 90);
        for mode in 0..9 {
            let mut bad = base.clone();
            match mode {
                0 => bad["schema"] = json!(3),
                1 => bad["rankLevels"] = json!({}),
                2 => bad["rankLevels"]["2"]["id"] = json!(65536),
                3 => bad["rankLevels"]["2"]["name"] = json!(""),
                4 => bad["rankLevels"]["2"]["award"] = json!([[1, 0]]),
                5 => bad["availability"]["personalLevel"] = json!(0),
                6 => bad["availability"]["worldLevel"] = json!(65536),
                7 => bad["availability"]["personalLevel"] = json!(true),
                _ => {
                    bad.as_object_mut().unwrap().remove("availability");
                }
            }
            assert!(parse_rules(bad).is_err());
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("elite.sqlite3");
        let journal = Journal::new(&path);
        for level in [0, 1, 23, 65536, u32::MAX] {
            assert!(!valid_rank_level(level));
            assert!(journal
                .reserve(
                    &identity(),
                    FreeAction::EliteRank(level),
                    "fixture",
                    NOW,
                    &json!({"synthetic":true})
                )
                .is_err());
        }
        assert!(!path.exists());
        assert!(valid_rank_level(2));
        assert_eq!(FreeAction::EliteRank(2).command(), 24915);
    }
    #[test]
    fn signed_fields_complete_state_and_elapsed_countdown_are_not_coerced_or_ignored() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        let before = state(normal["before"].clone(), rules().unwrap()).unwrap();
        assert_eq!(before.score, -20);
        for bad in [
            json!({}),
            json!({"lev":2}),
            {
                let mut value = normal["before"].clone();
                value["score"] = json!(true);
                value
            },
            {
                let mut value = normal["before"].clone();
                value["zone_id"] = json!(2147483648u64);
                value
            },
        ] {
            assert!(state(bad, rules().unwrap()).is_err());
        }
        let mut before = before;
        before.state_time = 100;
        let mut after = before.expected(2).unwrap();
        let ack = Ack {
            code: 1,
            msg: String::new(),
            lev_reward: after.lev_reward.clone(),
        };
        after.state_time = 97;
        assert!(before
            .confirms(&ack, &after, 2, Duration::from_secs(3), rules().unwrap())
            .unwrap());
        for changed in [101, 80] {
            after.state_time = changed;
            assert!(!before
                .confirms(&ack, &after, 2, Duration::from_secs(3), rules().unwrap())
                .unwrap());
        }
    }
    #[tokio::test]
    async fn python_rank_transcripts_match_full_codec_requests_results_and_partial_remainders() {
        for case in cases() {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("elite.sqlite3");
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
                .all(|command| [10905, 24900, 24915, 24905, 24940].contains(command)));
            if !commands.contains(&24915) {
                assert!(!path.exists());
            } else {
                assert_eq!(
                    Journal::new(&path)
                        .ensure_clear(&identity(), "eliteclaim")
                        .is_ok(),
                    case["ok"] == true
                        || ["reject", "partial-reject"].contains(&case["name"].as_str().unwrap()),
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
                assert_eq!(&commands[commands.len() - 2..], &[24905, 24940]);
            }
            if case["name"] == "partial-progress" || case["name"] == "partial-reject" {
                assert_eq!(result.done, 1);
                assert_eq!(result.remaining_rewards, 1);
            }
        }
    }
    #[tokio::test]
    async fn unknown_mutations_preserve_confirmed_prefix_and_restart_fence_without_replay() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for fault in [
            Fault::EofFirst,
            Fault::EofSecond,
            Fault::CancelFirst,
            Fault::CancelSecond,
            Fault::NewDay,
            Fault::WrongAck,
            Fault::TrailingAck,
            Fault::CountdownIncrease,
            Fault::CountdownJump,
            Fault::StateChanged,
            Fault::RankChanged,
            Fault::SeasonChanged,
            Fault::MissingAckRows,
            Fault::UnknownAckTier,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("elite.sqlite3");
            let (result, commands) = replay(normal, &Journal::new(&path), fault).await;
            let partial = [Fault::EofSecond, Fault::CancelSecond].contains(&fault);
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, usize::from(partial));
            assert_eq!(result.remaining_rewards, if partial { 1 } else { 2 });
            assert_eq!(
                commands.iter().filter(|command| **command == 24915).count(),
                if partial { 2 } else { 1 }
            );
            assert!(Journal::new(&path)
                .ensure_clear(&identity(), "eliteclaim")
                .is_err());
            let (again, replayed) =
                replay(normal, &Journal::new(&path), Fault::ExistingFence).await;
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
    #[tokio::test]
    async fn incomplete_native_base_frame_cannot_create_a_reward_permit() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("elite.sqlite3");
        let (result, commands) = replay(normal, &Journal::new(&path), Fault::TruncatedState).await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(result.done, 0);
        assert_eq!(commands, vec![10905, 24900]);
        assert!(!path.exists());
    }
    #[tokio::test]
    async fn same_season_confirmed_rewards_rerun_as_queries_without_rewriting_receipts() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("elite.sqlite3");
        let journal = Journal::new(&path);
        let (first, _) = replay(normal, &journal, Fault::None).await;
        assert_eq!(first.done, 2);
        let script = normal["transcript"].as_array().unwrap();
        let rerun = json!({"options":normal["options"],"transcript":[
            {"command":24900,"values":{},"reply":normal["after"]},
            script[script.len()-2],script[script.len()-1]]});
        let (second, commands) = replay(&rerun, &Journal::new(&path), Fault::None).await;
        assert_eq!(second.kind, Kind::Ready);
        assert_eq!(second.done, 0);
        assert_eq!(commands, vec![10905, 24900, 24905, 24940]);
        let db = rusqlite::Connection::open(path).unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM free_reward_receipts", [], |row| row
                .get::<_, usize>(
                0
            ))
            .unwrap(),
            2
        );
    }
    #[tokio::test]
    async fn native_level_boundaries_defer_before_any_elite_read_without_receipts() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for (level, world, expected_commands) in [
            (1, 90, vec![]),
            (89, 90, vec![]),
            (90, 89, vec![10905]),
            (65535, 1, vec![10905]),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("elite.sqlite3");
            let (result, commands) = replay_with_preflight(
                normal,
                &Journal::new(&path),
                Fault::None,
                Preflight {
                    assets: AssetInput::Level(level),
                    world: WorldInput::Level(world),
                    ..Preflight::default()
                },
            )
            .await;
            assert_eq!(result.kind, Kind::Deferred, "{}", result.detail);
            assert_eq!(result.done, 0);
            assert_eq!(result.remaining_rewards, 0);
            assert_eq!(commands, expected_commands);
            assert_eq!(result.evidence[0]["roleLevel"], level);
            assert_eq!(result.evidence[0]["required"]["personalLevel"], 90);
            assert_eq!(result.evidence[0]["required"]["worldLevel"], 90);
            assert_eq!(result.observations.len(), 1);
            assert!(!path.exists());
        }
    }
    #[tokio::test]
    async fn eligible_levels_keep_reward_collection_when_the_match_window_is_closed() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for level in [90, 65535] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("elite.sqlite3");
            let (result, commands) = replay_with_preflight(
                normal,
                &Journal::new(&path),
                Fault::None,
                Preflight {
                    assets: AssetInput::Level(level),
                    world: WorldInput::Level(level),
                    ..Preflight::default()
                },
            )
            .await;
            assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
            assert_eq!(result.done, 2);
            assert_eq!(result.remaining_rewards, 0);
            assert_eq!(commands[0..2], [10905, 24900]);
            assert_eq!(
                commands.iter().filter(|command| **command == 24915).count(),
                2
            );
            assert!(result
                .evidence
                .iter()
                .any(|row| row["command"] == 24905 && row["reply"]["state"] == 0));
            assert!(Journal::new(&path)
                .ensure_clear(&identity(), "eliteclaim")
                .is_ok());
        }
    }
    #[tokio::test]
    async fn missing_invalid_or_invalidated_session_assets_fail_without_world_or_elite_queries() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for assets in [
            AssetInput::Missing,
            AssetInput::Level(0),
            AssetInput::Truncated,
            AssetInput::Trailing,
            AssetInput::Invalidated,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("elite.sqlite3");
            let (result, commands) = replay_with_preflight(
                normal,
                &Journal::new(&path),
                Fault::None,
                Preflight {
                    assets,
                    ..Preflight::default()
                },
            )
            .await;
            assert_eq!(result.kind, Kind::Failed, "{assets:?}: {}", result.detail);
            assert_eq!(result.done, 0);
            assert!(commands.is_empty(), "{assets:?}: {commands:?}");
            assert!(!path.exists());
        }
    }
    #[test]
    fn world_level_decoder_requires_positive_exact_native_u16() {
        assert_eq!(world_level(json!({"world_lev":90})).unwrap().world_lev, 90);
        for value in [
            json!({}),
            json!({"world_lev":0}),
            json!({"world_lev":-1}),
            json!({"world_lev":65536}),
            json!({"world_lev":true}),
            json!({"world_lev":"90"}),
            json!({"world_lev":90,"open_day":99}),
        ] {
            assert!(world_level(value).is_err());
        }
    }
    #[tokio::test]
    async fn malformed_interrupted_or_cross_day_world_queries_fail_once_without_any_elite_request()
    {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for world in [
            WorldInput::Level(0),
            WorldInput::Truncated,
            WorldInput::Trailing,
            WorldInput::Eof,
            WorldInput::Cancel,
            WorldInput::NewDay,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("elite.sqlite3");
            let (result, commands) = replay_with_preflight(
                normal,
                &Journal::new(&path),
                Fault::None,
                Preflight {
                    world,
                    ..Preflight::default()
                },
            )
            .await;
            assert_eq!(result.kind, Kind::Failed, "{world:?}: {}", result.detail);
            assert_eq!(result.done, 0);
            assert_eq!(commands, [10905], "{world:?}");
            assert!(!path.exists());
        }
    }
    #[tokio::test]
    async fn native_closed_season_retains_known_rewards_without_claim_or_auxiliary_queries() {
        let cases = cases();
        for (name, ready) in [("normal", 2), ("inactive", 0)] {
            let case = cases.iter().find(|case| case["name"] == name).unwrap();
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("elite.sqlite3");
            let (result, commands) = replay_with_preflight(
                case,
                &Journal::new(&path),
                Fault::None,
                Preflight {
                    open_season: false,
                    ..Preflight::default()
                },
            )
            .await;
            assert_eq!(result.kind, Kind::Deferred, "{}", result.detail);
            assert_eq!(result.done, 0);
            assert_eq!(result.remaining_rewards, ready);
            assert_eq!(result.observations.len(), 1);
            assert_eq!(commands, [10905, 24900]);
            assert!(result
                .evidence
                .iter()
                .any(|row| row["command"] == 24900 && row["state"]["state"] == 0));
            assert!(!path.exists());
        }
    }
    #[tokio::test]
    async fn locked_or_missing_level_does_not_bypass_or_rewrite_an_existing_attempted_receipt() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("elite.sqlite3");
        let (failed, _) = replay(normal, &Journal::new(&path), Fault::EofFirst).await;
        assert_eq!(failed.kind, Kind::Failed);
        let before = std::fs::read(&path).unwrap();
        for preflight in [
            Preflight {
                assets: AssetInput::Level(89),
                ..Preflight::default()
            },
            Preflight {
                world: WorldInput::Level(89),
                ..Preflight::default()
            },
            Preflight {
                assets: AssetInput::Missing,
                ..Preflight::default()
            },
        ] {
            let (result, commands) = replay_with_preflight(
                normal,
                &Journal::new(&path),
                Fault::ExistingFence,
                preflight,
            )
            .await;
            assert_eq!(result.kind, Kind::Failed);
            assert!(commands.is_empty());
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
    }
    #[tokio::test]
    async fn auxiliary_query_failure_does_not_erase_confirmed_rewards_or_leave_mutation_unknown() {
        let cases = cases();
        let normal = cases.iter().find(|case| case["name"] == "normal").unwrap();
        for fault in [Fault::AuxStatusEof, Fault::AuxRecordEof] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("elite.sqlite3");
            let (result, commands) = replay(normal, &Journal::new(&path), fault).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 2);
            assert_eq!(result.remaining_rewards, 0);
            assert_eq!(
                commands.iter().filter(|command| **command == 24915).count(),
                2
            );
            assert!(Journal::new(&path)
                .ensure_clear(&identity(), "eliteclaim")
                .is_ok());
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
        PersonalLow,
        WorldLow,
        BadAssets,
        Native(u8),
        CountdownIncrease,
        CountdownJump,
        MovingClock,
        FrozenClock,
        PastSeason,
        ZeroSeasonDates,
        Reject,
        RejectContext,
        RejectRole,
        Eof,
        NoProgress,
        QueueRid,
        QueueDay,
        Cancel,
        CancelHandoff,
        CancelSaveFail,
        LateWorldLow,
        LateWorldInvalid,
        LateStateLow,
        LateStateInvalid,
        LateClockLow,
        LateClockInvalid,
        LateClockGrowth,
        LateWorldUnrelated,
        QueueLow,
        QueueInvalid,
        QueueGrowth,
        QueueUnrelated,
    }
    impl Change {
        fn late_command(self) -> Option<u16> {
            match self {
                Self::LateWorldLow | Self::LateWorldInvalid | Self::LateWorldUnrelated => {
                    Some(10905)
                }
                Self::LateStateLow | Self::LateStateInvalid => Some(24900),
                Self::LateClockLow | Self::LateClockInvalid | Self::LateClockGrowth => Some(1199),
                _ => None,
            }
        }
        fn queued(self) -> bool {
            matches!(
                self,
                Self::QueueRid
                    | Self::QueueDay
                    | Self::QueueLow
                    | Self::QueueInvalid
                    | Self::QueueGrowth
                    | Self::QueueUnrelated
            )
        }
    }
    fn late_asset_push(codec: &Codec, change: Change) -> Vec<u8> {
        match change {
            Change::LateWorldLow
            | Change::LateStateLow
            | Change::LateClockLow
            | Change::QueueLow => frame(codec, 10302, &json!({"lev":89,"coin":0,"activity":0})),
            Change::LateWorldInvalid
            | Change::LateStateInvalid
            | Change::LateClockInvalid
            | Change::QueueInvalid => crate::codec::frame(10302, &[0]).unwrap(),
            Change::LateClockGrowth | Change::QueueGrowth => {
                frame(codec, 10302, &json!({"lev":91,"coin":0,"activity":0}))
            }
            Change::LateWorldUnrelated | Change::QueueUnrelated => {
                frame(codec, 10305, &json!({"assets":[{"label":3,"val":99}]}))
            }
            _ => panic!("not a late elite asset case {change:?}"),
        }
    }
    struct GuardRun {
        result: ResultSummary,
        writes: Vec<u32>,
        rows: Vec<(String, String, String, i64)>,
    }
    fn own_rows(path: &std::path::Path) -> Vec<(String, String, String, i64)> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement=db.prepare(
            "SELECT state,before_json,cycle,day FROM free_reward_receipts WHERE identity=? ORDER BY id").unwrap();
        let rows = statement
            .query_map([identity()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        rows
    }
    fn foreign_rows(path: &std::path::Path) -> Vec<Vec<rusqlite::types::Value>> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut statement = db
            .prepare("SELECT * FROM free_reward_receipts WHERE identity<>? ORDER BY id")
            .unwrap();
        let rows = statement
            .query_map([identity()], |row| {
                (0..11)
                    .map(|column| row.get(column))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        rows
    }
    fn native_change(value: &mut Value, field: u8) {
        match field {
            0 => value["period"] = json!(value["period"].as_u64().unwrap() + 1),
            1 => value["start_time"] = json!(value["start_time"].as_u64().unwrap() + 1),
            2 => value["end_time"] = json!(value["end_time"].as_u64().unwrap() + 1),
            3 => value["zone_id"] = json!(value["zone_id"].as_i64().unwrap() + 1),
            4 => value["state"] = json!(0),
            5 => {
                value["lev_reward"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|row| row["flag"] == 1)
                    .unwrap()["flag"] = json!(2)
            }
            6 => value["score"] = json!(value["score"].as_i64().unwrap() + 1),
            7 => value["day_combat_count"] = json!(value["day_combat_count"].as_u64().unwrap() + 1),
            8 => value["day_buy_count"] = json!(value["day_buy_count"].as_u64().unwrap() + 1),
            9 => value["promoted_info"] = json!([{"count":1,"flag":1}]),
            10 => value["match_cd_time"] = json!(value["match_cd_time"].as_u64().unwrap() + 1),
            11 => value["rank"] = json!(value["rank"].as_u64().unwrap() + 1),
            12 => value["is_king"] = json!(1 - value["is_king"].as_u64().unwrap()),
            13 => value["rmb_status"] = json!(1 - value["rmb_status"].as_u64().unwrap()),
            14 => {
                value["day_max_buy_count"] = json!(value["day_max_buy_count"].as_u64().unwrap() + 1)
            }
            15 => value["is_skip"] = json!(value["is_skip"].as_u64().unwrap() + 1),
            _ => value["lev"] = json!(value["lev"].as_u64().unwrap() + 1),
        }
    }
    async fn guarded_fixture(prepared: bool, change: Change) -> GuardRun {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("elite.sqlite3");
        let journal = Journal::new(&path);
        let foreign = crate::spending::identity("original", "gjx", 9, "ns_300").unwrap();
        let mut original = journal
            .reserve(
                &foreign,
                FreeAction::EliteRank(2),
                "original-cycle",
                NOW,
                &json!({"original":"immutable"}),
            )
            .unwrap();
        original.prepare_send(NOW).unwrap();
        drop(original);
        let foreign_before = foreign_rows(&path);
        if change == Change::CancelSaveFail {
            rusqlite::Connection::open(&path).unwrap().execute_batch(
                "CREATE TRIGGER refuse_unsent BEFORE UPDATE OF state ON free_reward_receipts WHEN NEW.state='not_sent' BEGIN SELECT RAISE(ABORT,'fixture-save-fault'); END;").unwrap();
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
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, i64::from(prepared));
            if prepared {
                let state: String = db
                    .query_row(
                        "SELECT state FROM free_reward_receipts WHERE identity=?",
                        [identity()],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(state, "reserved");
            }
            ready.send(()).unwrap();
            notice.send(()).unwrap();
            let released = released.recv().is_ok();
            db.execute_batch("COMMIT").unwrap();
            assert!(released, "actual elite SQLite wait was not released");
            true
        });
        let all = cases();
        let case = all.iter().find(|case| case["name"] == "normal").unwrap();
        let mut initial = case["before"].clone();
        initial["state"] = json!(2);
        initial["state_time"] = json!(100);
        if change == Change::PastSeason {
            initial["start_time"] = json!(NOW - 100_000);
            initial["end_time"] = json!(NOW - 100);
        }
        if change == Change::ZeroSeasonDates {
            initial["start_time"] = json!(0);
            initial["end_time"] = json!(0);
        }
        let initial_typed = state(initial.clone(), rules().unwrap()).unwrap();
        let selected = initial_typed.ready()[0];
        let tail = case["transcript"].as_array().unwrap();
        let aux_status = tail[tail.len() - 2]["reply"].clone();
        let aux_record = tail[tail.len() - 1]["reply"].clone();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let queued = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server_queued = Arc::clone(&queued);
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
            let anchor = Instant::now();
            let mut current = initial;
            let mut changed = false;
            let mut release = Some(release);
            let mut initialized = false;
            let mut last_clock = NOW;
            let mut last_clock_at = None;
            let mut frozen = None;
            let mut resampled_clock = false;
            let mut state_anchor = None;
            let mut index = 0;
            let mut signature = None;
            let mut writes = vec![];
            let mut queue_reached = false;
            let mut state_reads = 0;
            let mut late_reached = false;
            loop {
                let length = tokio::select! {
                    value=stream.read_u32()=>match value {Ok(value)=>value,Err(_)=>break},
                    held=&mut noticed,if !changed=>{
                        if held.is_err(){break;}
                        changed=true;
                        if change==Change::FrozenClock {frozen=Some(last_clock);}
                        let mut push=vec![];
                        match change {
                            Change::Rid|Change::Server|Change::Name=>{
                                let mut value=role_data(&codec);
                                match change {Change::Rid=>value["rid"]=json!(8),
                                    Change::Server=>value["srv_id"]=json!("ns_301"),
                                    _=>value["name"]=json!("OtherFixture")}
                                push.extend(frame(&codec,10301,&value));
                            },
                            Change::BadRole=>push.extend(crate::codec::frame(10301,&[0]).unwrap()),
                            Change::TailRole=>{
                                let mut body=crate::codec::encode_fields(&codec.schema.recv["10301"],&role_data(&codec),0).unwrap();
                                body.push(1);push.extend(crate::codec::frame(10301,&body).unwrap());
                            },
                            Change::Day=>push.extend(frame(&codec,1199,&json!({"time":NOW+86400}))),
                            Change::ClockBack=>push.extend(frame(&codec,1199,&json!({"time":NOW-20}))),
                            Change::BadClock=>push.extend(crate::codec::frame(1199,&[0]).unwrap()),
                            Change::PersonalLow=>push.extend(frame(&codec,10302,&json!({"lev":89,"coin":0,"activity":0}))),
                            Change::BadAssets=>push.extend(crate::codec::frame(10302,&[0]).unwrap()),
                            Change::Native(field)=>native_change(&mut current,field),
                            Change::CountdownIncrease=>current["state_time"]=json!(101),
                            Change::CountdownJump=>current["state_time"]=json!(0),
                            Change::Cancel|Change::CancelSaveFail=>remote_cancel.cancel(),
                            _=>{}
                        }
                        if !push.is_empty(){stream.write_all(&push).await.unwrap();}
                        tokio::time::sleep(Duration::from_millis(
                            if matches!(change,Change::MovingClock|Change::FrozenClock){1100}else{120})).await;
                        if matches!(change,Change::MovingClock|Change::FrozenClock) {
                            let first_at:Instant=last_clock_at.expect("initial native clock reply");
                            assert!(first_at.elapsed()>=Duration::from_secs(1));
                            let next=if change==Change::FrozenClock {last_clock}
                                else {NOW+anchor.elapsed().as_secs() as i64};
                            if change==Change::MovingClock {assert!(next>last_clock);}
                            stream.write_all(&frame(&codec,1199,&json!({"time":next}))).await.unwrap();
                            resampled_clock=true;
                        }
                        release.take().unwrap().send(()).unwrap();continue;
                    }
                };
                let mut bytes = vec![0; length as usize];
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
                let signed = signature.take().unwrap();
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        index,
                        signed["time"].as_u64().unwrap() as u32
                    )
                );
                if !initialized {
                    let mut push = frame(&codec, 10301, &role_data(&codec));
                    push.extend(frame(
                        &codec,
                        10302,
                        &json!({"lev":90,"coin":0,"activity":0}),
                    ));
                    stream.write_all(&push).await.unwrap();
                    initialized = true;
                }
                let value = match command {
                    1199 => {
                        let time = frozen.unwrap_or(NOW + anchor.elapsed().as_secs() as i64);
                        last_clock = time;
                        json!({"time":time})
                    }
                    10905 => {
                        if server_queued.load(std::sync::atomic::Ordering::SeqCst) && !queue_reached
                        {
                            queue_reached = true;
                            queue_ready.send(()).unwrap();
                            let push = if change == Change::QueueRid {
                                let mut value = role_data(&codec);
                                value["rid"] = json!(8);
                                frame(&codec, 10301, &value)
                            } else if change == Change::QueueDay {
                                frame(&codec, 1199, &json!({"time":NOW+86400}))
                            } else {
                                late_asset_push(&codec, change)
                            };
                            stream.write_all(&push).await.unwrap();
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                        json!({"world_lev":if changed && change==Change::WorldLow {89}else{90}})
                    }
                    24900 => {
                        state_reads += 1;
                        let observed = state_anchor.get_or_insert_with(Instant::now);
                        if !matches!(change, Change::CountdownIncrease | Change::CountdownJump) {
                            current["state_time"] =
                                json!(100u32.saturating_sub(observed.elapsed().as_secs() as u32));
                        }
                        current.clone()
                    }
                    24915 => {
                        assert_eq!(values, json!({"lev":selected}));
                        writes.push(u32::from(selected));
                        if change == Change::Eof {
                            break;
                        }
                        if matches!(
                            change,
                            Change::Reject | Change::RejectContext | Change::RejectRole
                        ) {
                            if change == Change::RejectContext {
                                native_change(&mut current, 6);
                            }
                            if change == Change::RejectRole {
                                let mut value = role_data(&codec);
                                value["rid"] = json!(8);
                                stream
                                    .write_all(&frame(&codec, 10301, &value))
                                    .await
                                    .unwrap();
                            }
                            json!({"code":0,"msg":"","lev_reward":current["lev_reward"]})
                        } else {
                            let mut expected = state(current.clone(), rules().unwrap())
                                .unwrap()
                                .expected(selected)
                                .unwrap();
                            expected.state_time = current["state_time"].as_u64().unwrap() as u32;
                            if change != Change::NoProgress {
                                current = serde_json::to_value(&expected).unwrap();
                            }
                            json!({"code":1,"msg":"","lev_reward":expected.lev_reward})
                        }
                    }
                    24905 => aux_status.clone(),
                    24940 => {
                        assert_eq!(values, json!({"period":0}));
                        aux_record.clone()
                    }
                    _ => panic!("unexpected guarded elite command {command}"),
                };
                if changed
                    && writes.is_empty()
                    && !late_reached
                    && change.late_command() == Some(1199)
                    && command == 24900
                    && state_reads >= 2
                {
                    let mut outgoing = frame(&codec, command, &value);
                    outgoing.extend(frame(
                        &codec,
                        1199,
                        &json!({"time":NOW+anchor.elapsed().as_secs() as i64}),
                    ));
                    outgoing.extend(late_asset_push(&codec, change));
                    stream.write_all(&outgoing).await.unwrap();
                    late_reached = true;
                    continue;
                }
                if changed
                    && writes.is_empty()
                    && !late_reached
                    && change.late_command() == Some(command)
                    && (command != 1199 || state_reads >= 2)
                {
                    late_reached = true;
                    stream
                        .write_all(&late_asset_push(&codec, change))
                        .await
                        .unwrap();
                }
                if stream
                    .write_all(&frame(&codec, command, &value))
                    .await
                    .is_err()
                {
                    break;
                }
                if command == 1199 {
                    last_clock_at = Some(Instant::now());
                }
            }
            assert!(
                signature.is_none(),
                "a rejected elite mutation emitted its signature"
            );
            (writes, queue_reached, late_reached, resampled_clock)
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
        let connection = Arc::clone(&session);
        let run_journal = journal.clone();
        let run_cancel = cancel.clone();
        let queued_session = Arc::clone(&session);
        let queued_cancel = cancel.clone();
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
            if change.queued() || change == Change::CancelHandoff {
                HANDOFF_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some(Box::new(move || {
                        if change == Change::CancelHandoff {
                            queued_cancel.cancel();
                            return;
                        }
                        queued.store(true, std::sync::atomic::Ordering::SeqCst);
                        tokio::runtime::Handle::current().spawn(async move {
                            queued_session
                                .request(
                                    &Codec::new(crate::PROTOCOL).unwrap(),
                                    RequestSpec {
                                        command: 10905,
                                        expected: 10905,
                                        effect: Effect::ReadOnly,
                                        timeout: Duration::from_secs(6),
                                    },
                                    &json!({}),
                                    &queued_cancel,
                                )
                                .await
                                .unwrap();
                        });
                        wait_queue.recv().unwrap();
                    }))
                });
            }
            let result = tokio::runtime::Handle::current().block_on(async {
                Engine::new(&connection, &run_journal, &identity(), &run_cancel)
                    .unwrap()
                    .elite_ranks(false, true, 1, &role())
                    .await
            });
            DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            HANDOFF_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
            result
        })
        .await
        .unwrap();
        session.close().await;
        assert!(
            lock.join().unwrap(),
            "elite actual SQLite wait was never reached: {change:?}: {}",
            result.detail
        );
        let (writes, queue_reached, late_reached, resampled_clock) = server.await.unwrap();
        assert_eq!(
            resampled_clock,
            matches!(change, Change::MovingClock | Change::FrozenClock),
            "{change:?} did not publish its real later native clock"
        );
        assert_eq!(foreign_rows(&path), foreign_before);
        if change.queued() {
            assert!(queue_reached, "actual elite asset queue was never reached");
        }
        if change.late_command().is_some() {
            assert!(
                late_reached,
                "late elite asset response barrier was never reached"
            );
        }
        let rows = own_rows(&path);
        assert_eq!(rows.len(), 1);
        let before: Value = serde_json::from_str(&rows[0].1).unwrap();
        assert_eq!(before, serde_json::to_value(&initial_typed).unwrap());
        assert_eq!(
            rows[0].2,
            format!(
                "season-{}-start-{}-end-{}-zone-{}",
                initial_typed.period,
                initial_typed.start_time,
                initial_typed.end_time,
                initial_typed.zone_id
            )
        );
        assert_eq!(rows[0].3, crate::spending::server_day(NOW).unwrap());
        GuardRun {
            result,
            writes,
            rows,
        }
    }
    fn assert_unsent(run: GuardRun, change: Change) {
        assert_eq!(
            run.result.kind,
            Kind::Failed,
            "{change:?}: {}",
            run.result.detail
        );
        assert_eq!(run.result.done, 0);
        assert_eq!(run.result.remaining_rewards, 2);
        assert!(run.writes.is_empty());
        assert_eq!(
            run.rows[0].0, "not_sent",
            "{change:?}: {}",
            run.result.detail
        );
        assert!(run
            .result
            .evidence
            .iter()
            .any(|row| row["notSent"] == true && row["attempted"] == false));
    }
    #[tokio::test]
    async fn elite_real_sqlite_waits_pin_role_clock_availability_and_complete_original_season() {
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
                Change::PersonalLow,
                Change::WorldLow,
                Change::BadAssets,
                Change::CountdownIncrease,
                Change::CountdownJump,
                Change::Cancel,
            ] {
                assert_unsent(guarded_fixture(prepared, change).await, change);
            }
            for field in 0..17 {
                assert_unsent(
                    guarded_fixture(prepared, Change::Native(field)).await,
                    Change::Native(field),
                );
            }
        }
    }
    #[tokio::test]
    async fn elite_stable_countdown_and_past_or_zero_season_dates_do_not_invent_claim_expiry() {
        for prepared in [false, true] {
            for change in [
                Change::Stable,
                Change::MovingClock,
                Change::PastSeason,
                Change::ZeroSeasonDates,
            ] {
                let run = guarded_fixture(prepared, change).await;
                assert_eq!(
                    run.result.kind,
                    Kind::Pending,
                    "{change:?}: {}",
                    run.result.detail
                );
                assert_eq!(run.result.done, 1);
                assert_eq!(run.result.remaining_rewards, 1);
                assert_eq!(run.rows[0].0, "confirmed");
                assert_eq!(run.writes.len(), 1);
                assert!(run
                    .result
                    .evidence
                    .iter()
                    .any(|row| row["command"] == 24905));
                assert!(run
                    .result
                    .evidence
                    .iter()
                    .any(|row| row["command"] == 24940));
            }
            assert_unsent(
                guarded_fixture(prepared, Change::FrozenClock).await,
                Change::FrozenClock,
            );
        }
    }
    #[tokio::test]
    async fn elite_no_id_rejections_need_original_native_scope_and_unknowns_stay_attempted() {
        for change in [
            Change::Reject,
            Change::RejectContext,
            Change::RejectRole,
            Change::Eof,
            Change::NoProgress,
        ] {
            let run = guarded_fixture(true, change).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert_eq!(run.result.done, 0);
            assert_eq!(run.writes.len(), 1);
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
    async fn elite_busy_actor_and_handoff_cancellation_never_emit_gameplay_signatures() {
        for change in [Change::QueueRid, Change::QueueDay, Change::CancelHandoff] {
            assert_unsent(guarded_fixture(true, change).await, change);
        }
        let run = guarded_fixture(true, Change::CancelSaveFail).await;
        assert_eq!(run.result.kind, Kind::Failed);
        assert!(run.writes.is_empty());
        assert_eq!(run.rows[0].0, "attempted");
    }
    #[test]
    fn elite_reserved_and_prepared_crashes_keep_original_cross_day_restart_fence() {
        for prepared in [false, true] {
            for next_day in [false, true] {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("elite.sqlite3");
                let mut permit = Journal::new(&path)
                    .reserve(
                        &identity(),
                        FreeAction::EliteRank(2),
                        "season-5-start-100-end-200-zone-0",
                        NOW,
                        &json!({"original":"crash-before-proof"}),
                    )
                    .unwrap();
                if prepared {
                    permit.prepare_send(NOW).unwrap();
                }
                drop(permit);
                let before = std::fs::read(&path).unwrap();
                let reopened = Journal::new(&path);
                assert!(reopened.ensure_clear(&identity(), "eliteclaim").is_err());
                assert!(reopened
                    .reserve(
                        &identity(),
                        FreeAction::EliteRank(3),
                        "season-6-start-300-end-400-zone-0",
                        NOW + if next_day { 86400 } else { 0 },
                        &json!({"replacement":"not-authorized"})
                    )
                    .is_err());
                assert_eq!(std::fs::read(&path).unwrap(), before);
                assert_eq!(
                    own_rows(&path)[0].0,
                    if prepared { "attempted" } else { "reserved" }
                );
            }
        }
    }
    #[tokio::test]
    async fn elite_latest_assets_during_world_state_clock_and_real_actor_queue_gate_the_claim() {
        for change in [
            Change::LateWorldLow,
            Change::LateWorldInvalid,
            Change::LateStateLow,
            Change::LateStateInvalid,
            Change::LateClockLow,
            Change::LateClockInvalid,
            Change::QueueLow,
            Change::QueueInvalid,
        ] {
            assert_unsent(guarded_fixture(true, change).await, change);
        }
    }
    #[tokio::test]
    async fn elite_safe_level_growth_and_unrelated_assets_after_observation_are_not_false_refusals()
    {
        for change in [
            Change::LateClockGrowth,
            Change::LateWorldUnrelated,
            Change::QueueGrowth,
            Change::QueueUnrelated,
        ] {
            let run = guarded_fixture(true, change).await;
            assert_eq!(
                run.result.kind,
                Kind::Pending,
                "{change:?}: {}",
                run.result.detail
            );
            assert_eq!(run.result.done, 1);
            assert_eq!(run.result.remaining_rewards, 1);
            assert_eq!(run.rows[0].0, "confirmed");
            assert_eq!(run.writes.len(), 1);
        }
    }
}
