//! Free native pet notices, bound to one pet, role, session and server day.
use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    assets::SessionNonce, codec::Field, login::gateway::Role, receipts::FreeAction,
    run_scope::Constraints,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    claim: bool,
    maximum: u8,
    dry: bool,
}
impl Options {
    pub fn from_saved(value: &Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("萌寵设置必须为对象")?;
        if object.len() != 3
            || object
                .keys()
                .any(|key| !["claim", "max_events", "dry_run"].contains(&key.as_str()))
        {
            return Err("萌寵设置必须完整保留 claim、max_events 和 dry_run".into());
        }
        Ok(Self {
            claim: value["claim"].as_bool().ok_or("萌寵领取开关必须为布尔值")?,
            maximum: value["max_events"]
                .as_u64()
                .and_then(|number| u8::try_from(number).ok())
                .filter(|number| *number <= 50)
                .ok_or("萌寵本轮事件上限必须为0至50")?,
            dry: value["dry_run"]
                .as_bool()
                .ok_or("萌寵预览开关必须为布尔值")?,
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
    open_level: u16,
    events: BTreeMap<u32, EventRule>,
    source_hashes: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventRule {
    s_id: u32,
    #[serde(rename = "type")]
    kind: u8,
    is_notice: u8,
    is_award: u8,
}
fn rules() -> Result<&'static Rules, String> {
    static RULES: OnceLock<Result<Rules, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let rules: Rules =
                serde_json::from_str(include_str!("../../../../data/homepet-rules.json"))
                    .map_err(|_| "萌寵公开事件配置缺失")?;
            if rules.schema != 1
                || rules.open_level == 0
                || rules.events.is_empty()
                || rules.events.iter().any(|(id, rule)| {
                    *id == 0
                        || *id != rule.s_id
                        || rule.kind > 12
                        || rule.is_notice > 1
                        || rule.is_award > 1
                })
                || rules.source_hashes.is_empty()
                || rules.source_hashes.values().any(|hash| {
                    hash.len() != 64 || !hash.bytes().all(|value| value.is_ascii_hexdigit())
                })
            {
                return Err("萌寵公开事件身份、开放条件或来源无效".into());
            }
            Ok(rules)
        })
        .as_ref()
        .map_err(Clone::clone)
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct IdRow {
    id: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct HomeGate {
    use_id: u32,
    max_soft: u32,
    list: Vec<IdRow>,
    is_finish: u8,
}
impl HomeGate {
    fn parse(value: Value) -> Result<Self, String> {
        let gate: Self = serde_json::from_value(value).map_err(|_| "萌寵家園开放状态不完整")?;
        let ids: BTreeSet<_> = gate.list.iter().map(|row| row.id).collect();
        if gate.is_finish > 1 || ids.len() != gate.list.len() || ids.iter().any(|id| *id == 0) {
            return Err("萌寵家園开放状态或形象列表无效".into());
        }
        Ok(gate)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct BagSlot {
    key: u8,
    id: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Pet {
    pet_id: u32,
    name: String,
    state: u8,
    vigor: u32,
    vigor_time: u32,
    set_item: Vec<BagSlot>,
    rename_count: u32,
    day_talk: u8,
    day_feed: u8,
}
impl Pet {
    fn parse(value: Value) -> Result<Self, String> {
        let pet: Self = serde_json::from_value(value).map_err(|_| "萌寵基础状态不完整")?;
        let keys: BTreeSet<_> = pet.set_item.iter().map(|row| row.key).collect();
        if pet.state > 2
            || keys.len() != pet.set_item.len()
            || keys.iter().any(|key| !(1..=4).contains(key))
        {
            return Err("萌寵出行状态或行囊位置未知、重复".into());
        }
        Ok(pet)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Award {
    id: u32,
    num: u32,
}
fn awards(rows: &[Award]) -> Result<BTreeMap<u32, u64>, String> {
    let mut result: BTreeMap<u32, u64> = BTreeMap::new();
    for row in rows {
        if row.id == 0 || row.num == 0 {
            return Err("萌寵事件奖励身份或数量无效".into());
        }
        let total = result.entry(row.id).or_default();
        *total = total
            .checked_add(u64::from(row.num))
            .ok_or("萌寵事件奖励合计超出范围")?;
    }
    Ok(result)
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Event {
    evt_id: u32,
    time: u32,
    evt_sid: u32,
    award: Vec<Award>,
}
type Events = BTreeMap<u32, Event>;
fn events(value: Value) -> Result<Events, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct List {
        evt_list: Vec<Event>,
    }
    let list: List = serde_json::from_value(value).map_err(|_| "萌寵事件列表不完整")?;
    let rules = rules()?;
    let mut events = BTreeMap::new();
    for event in list.evt_list {
        if event.evt_id == 0
            || !rules.events.contains_key(&event.evt_sid)
            || events.contains_key(&event.evt_id)
        {
            return Err("萌寵事件身份未知或重复".into());
        }
        awards(&event.award)?;
        events.insert(event.evt_id, event);
    }
    Ok(events)
}
fn ready(events: &Events) -> Result<Vec<u32>, String> {
    let rules = rules()?;
    events
        .iter()
        .filter_map(|(id, event)| match rules.events.get(&event.evt_sid) {
            Some(rule) if rule.is_notice == 1 => Some(Ok(*id)),
            Some(_) => None,
            None => Some(Err("萌寵事件配置已变化".into())),
        })
        .collect()
}
fn removed(before: &Events, after: &Events, id: u32, closed: &BTreeSet<u32>) -> bool {
    before.contains_key(&id)
        && !after.contains_key(&id)
        && before
            .iter()
            .filter(|(key, _)| **key != id)
            .all(|(key, row)| after.get(key) == Some(row))
        && closed.iter().all(|key| !after.contains_key(key))
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    code: u8,
    msg: String,
    flag: u8,
    award: Vec<Award>,
    evt_id: u32,
}
impl Ack {
    fn parse(value: Value, id: u32) -> Result<Self, String> {
        let ack: Self =
            serde_json::from_value(value).map_err(|_| "萌寵事件应答结构未确认，未重发")?;
        if ack.evt_id != id || ![0, 1].contains(&ack.code) {
            return Err("萌寵事件应答编号或结果未确认，未重发".into());
        }
        awards(&ack.award)?;
        Ok(ack)
    }
}
fn validate_fields(fields: &[Field], value: &Value, depth: usize) -> Result<(), String> {
    let object = value.as_object().ok_or("萌寵当前角色资料缺失")?;
    if depth > 32
        || object.len() != fields.len()
        || fields.iter().any(|field| !object.contains_key(&field.name))
    {
        return Err("萌寵当前角色资料字段缺失或含未知字段".into());
    }
    for field in fields {
        let value = &object[&field.name];
        let valid = match field.kind.as_str() {
            "uint8" => value.as_u64().is_some_and(|n| u8::try_from(n).is_ok()),
            "uint16" => value.as_u64().is_some_and(|n| u16::try_from(n).is_ok()),
            "uint32" => value.as_u64().is_some_and(|n| u32::try_from(n).is_ok()),
            "string" => value.as_str().is_some_and(|text| text.len() <= 65535),
            "array" => {
                let rows = value.as_array().ok_or("萌寵当前角色资料列表缺失")?;
                if rows.len() > 65535 {
                    return Err("萌寵当前角色资料列表超出范围".into());
                }
                for row in rows {
                    validate_fields(&field.fields, row, depth + 1)?;
                }
                true
            }
            _ => false,
        };
        if !valid {
            return Err("萌寵当前角色资料类型或数值范围无效".into());
        }
    }
    Ok(())
}
struct Scope {
    started: i64,
    nonce: SessionNonce,
    role_sequence: u64,
    pet_id: Option<u32>,
    require_level: bool,
}
impl Engine<'_> {
    async fn homepet_scope(&self, scope: &mut Scope, role: &Role) -> Result<u16, String> {
        self.check()?;
        self.same_day(scope.started).await?;
        let current = self
            .session
            .wallet_snapshot()
            .await
            .ok_or("萌寵当前连接已断开")?;
        if current.session_nonce() != scope.nonce {
            return Err("萌寵连接身份已变化，未继续".into());
        }
        let packet = self
            .session
            .latest_role()
            .await
            .ok_or("萌寵当前连接缺少完整角色资料")?;
        if !packet.tail.is_empty() || packet.sequence < scope.role_sequence {
            return Err("萌寵当前角色资料结构或序号已变化".into());
        }
        let data = packet.data.ok_or("萌寵最新角色资料无效")?;
        validate_fields(&self.codec.schema.recv["10301"], &data, 0)?;
        if data["rid"].as_u64() != Some(u64::from(role.rid))
            || data["srv_id"].as_str() != Some(role.server_id.as_str())
            || data["name"].as_str() != Some(role.name.as_str())
        {
            return Err("萌寵当前角色、区服或名字已变化，未继续".into());
        }
        scope.role_sequence = packet.sequence;
        let assets = self
            .session
            .latest_assets()
            .await
            .and_then(|snapshot| snapshot.data)
            .filter(crate::login::gateway::valid_assets)
            .ok_or("萌寵当前连接角色等级未确认")?;
        let level = assets["lev"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or("萌寵当前连接角色等级无效")?;
        if scope.require_level && level < rules()?.open_level {
            return Err("萌寵家園开放等级已变化，未继续".into());
        }
        self.check()?;
        Ok(level)
    }
    async fn homepet_read(
        &self,
        scope: &mut Scope,
        role: &Role,
        command: u16,
    ) -> Result<Value, String> {
        self.homepet_scope(scope, role).await?;
        let value = self.read(command).await?;
        self.homepet_scope(scope, role).await?;
        Ok(value)
    }
    async fn homepet_pet(&self, scope: &mut Scope, role: &Role) -> Result<Pet, String> {
        let pet = Pet::parse(self.homepet_read(scope, role, 26100).await?)?;
        if scope.pet_id.is_some_and(|id| pet.pet_id != id) {
            return Err("萌寵身份已变化，已确认部分保留，未继续".into());
        }
        Ok(pet)
    }
    pub async fn homepet(&self, options: Options, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("homepet");
        result.evidence.push(json!({
            "kind":"homepet","processed":0,"rewardEvents":0,
            "remaining":0,"remainingKnown":false,"maxEvents":options.maximum,
            "preview":options.preview(),"rewardDeliveryVerified":false
        }));
        let work = async {
            if role.rid == 0
                || !crate::login::directory::valid_server_id(&role.server_id)
                || role.name.is_empty()
            {
                return Err("萌寵选定角色身份不完整".into());
            }
            let rules = rules()?;
            if !options.preview() {
                self.journal.ensure_clear_with_approval(self.identity, "homepet", self.full_approval)?;
            }
            let started = self.clock().await?;
            let wire_scope = self.mutation_scope(role, started)?;
            let nonce = self
                .session
                .wallet_snapshot()
                .await
                .ok_or("萌寵当前连接不可用")?
                .session_nonce();
            let mut scope = Scope {
                started,
                nonce,
                role_sequence: 0,
                pet_id: None,
                require_level: false,
            };
            let level = self.homepet_scope(&mut scope, role).await?;
            if level < rules.open_level {
                result.kind = Kind::Ready;
                result.detail = format!(
                    "萌寵所属家園在 {} 级开放，当前 {} 级",
                    rules.open_level, level
                );
                result.observations.push(Observation {
                    label: "萌寵".into(),
                    state: ObservationState::Info,
                    detail: result.detail.clone(),
                });
                return Ok::<(), String>(());
            }
            scope.require_level = true;
            let gate = HomeGate::parse(self.homepet_read(&mut scope, role, 26004).await?)?;
            result.evidence[0]["homeGate"] = json!(gate);
            if gate.is_finish == 0 || gate.use_id == 0 {
                result.kind = if gate.is_finish == 0 {
                    Kind::Ready
                } else {
                    Kind::Deferred
                };
                result.detail = if gate.is_finish == 0 {
                    "家園尚未解锁，未处理萌寵通知".into()
                } else {
                    "家園尚未选择初始形象，请在游戏中选择后再处理萌寵通知".into()
                };
                result.observations.push(Observation {
                    label: "萌寵".into(),
                    state: if gate.is_finish == 0 {
                        ObservationState::Info
                    } else {
                        ObservationState::Pending
                    },
                    detail: result.detail.clone(),
                });
                return Ok(());
            }
            let pet = self.homepet_pet(&mut scope, role).await?;
            scope.pet_id = Some(pet.pet_id);
            let mut before = events(self.homepet_read(&mut scope, role, 26105).await?)?;
            let initial = ready(&before)?;
            result.remaining_rewards = initial.len();
            result.evidence[0]["remaining"] = json!(initial.len());
            result.evidence[0]["remainingKnown"] = json!(true);
            result.evidence[0]["initialPet"] = json!(pet);
            result.evidence[0]["initialReady"] = json!(initial);
            result.observations.push(Observation {
                label: "萌寵".into(),
                state: if initial.is_empty() {
                    ObservationState::Info
                } else {
                    ObservationState::Ready
                },
                detail: format!(
                    "当前通知 {} 个；本轮上限 {}",
                    initial.len(),
                    options.maximum
                ),
            });
            if options.preview() {
                result.kind = Kind::Skipped;
                result.detail = format!("萌寵当前有 {} 个通知；仅查看", initial.len());
                return Ok(());
            }
            let mut closed = BTreeSet::new();
            let mut reward_events = 0usize;
            for id in initial.into_iter().take(usize::from(options.maximum)) {
                let selected = before.get(&id).cloned().ok_or("萌寵原定通知已变化")?;
                let current_pet = self.homepet_pet(&mut scope, role).await?;
                let now = self.same_day(started).await?;
                self.homepet_scope(&mut scope, role).await?;
                let prior = json!({
                    "pet":current_pet,"events":before,"event":selected,
                    "role":{"rid":role.rid,"srv_id":role.server_id,"name":role.name},
                    "roleSequence":scope.role_sequence,"sessionPinned":true,
                    "closed":closed
                });
                let cycle = format!(
                    "pet-{}-event-{}-time-{}-template-{}",
                    pet.pet_id, selected.evt_id, selected.time, selected.evt_sid
                );
                let constraints = Constraints::role_day();
                #[cfg(test)]
                tests::durable_boundary(false);
                let mut permit = self.journal.reserve(
                    self.identity,
                    FreeAction::HomePetEvent(id),
                    &cycle,
                    now,
                    &prior,
                )?;
                #[cfg(test)]
                tests::durable_boundary(true);
                permit.prepare_send(now)?;
                let preflight = async {
                    let current_gate =
                        HomeGate::parse(self.homepet_read(&mut scope, role, 26004).await?)?;
                    if current_gate.is_finish != 1 || current_gate.use_id != gate.use_id {
                        return Err("萌寵家園配置在保留期间已变化，未发送".into());
                    }
                    self.homepet_pet(&mut scope, role).await?;
                    let fresh = events(self.homepet_read(&mut scope, role, 26105).await?)?;
                    if before.iter().any(|(key, event)| fresh.get(key) != Some(event))
                        || closed.iter().any(|key| fresh.contains_key(key))
                    {
                        return Err("萌寵选定通知、旧事件或已处理事件在保留期间已变化，未发送".into());
                    }
                    self.homepet_scope(&mut scope, role).await?;
                    let guard = self.mutation_guard(&wire_scope, &constraints).await?;
                    Ok::<_, String>((fresh, guard))
                }
                .await;
                let (protected, guard) = match preflight {
                    Ok(checked) => checked,
                    Err(cause) => {
                        permit.cancel_prepared_unsent()?;
                        result.evidence.push(json!({
                            "command":26106,"evtId":id,"attempted":false,"prepared":true,
                            "notSent":true,"reason":cause,"cycle":cycle,
                        }));
                        return Err(cause);
                    }
                };
                let index = result.evidence.len();
                result.evidence.push(json!({
                    "command":26106,"evtId":id,"event":selected,
                    "attempted":true,"confirmed":false,"cycle":cycle
                }));
                let packet = match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                    Ok(packet)=>packet,
                    Err(cause)=>{
                        result.evidence[index]["notSent"]=json!(cause.not_sent);
                        return Err(cause.detail);
                    }
                };
                let ack=Ack::parse(Self::ack(packet)?,id)?;
                result.evidence[index]["ack"] = json!(ack);
                self.homepet_scope(&mut scope, role).await?;
                if ack.code == 0 {
                    let checked_pet = self.homepet_pet(&mut scope, role).await?;
                    self.homepet_scope(&mut scope, role).await?;
                    permit.reject(&json!({
                        "before":prior,"ack":ack,"pet":checked_pet,
                        "rejection":"explicit-matching-refusal"
                    }))?;
                    result.evidence[index]["rejected"] = json!(true);
                    return Err(format!(
                        "萌寵事件 {} 被明确拒绝，未重试或继续：{}",
                        id, ack.msg
                    ));
                }
                let after = events(self.homepet_read(&mut scope, role, 26105).await?)?;
                result.remaining_rewards = ready(&after)?.len();
                result.evidence[0]["remaining"] = json!(result.remaining_rewards);
                result.evidence[index]["afterEvents"] = json!(after);
                if !removed(&protected, &after, id, &closed) {
                    return Err("萌寵事件移除、其它旧事件或此前已处理事件未独立确认，未重发".into());
                }
                if awards(&ack.award)? != awards(&selected.award)? {
                    return Err("萌寵事件已消失但奖励明细不匹配，未重发或继续".into());
                }
                let checked_pet = self.homepet_pet(&mut scope, role).await?;
                self.homepet_scope(&mut scope, role).await?;
                permit.confirm(&json!({
                    "before":prior,"preflightEvents":protected,"ack":ack,"afterEvents":after,"pet":checked_pet,
                    "eventRemoved":true,"awardDetailsMatched":true,
                    "rewardDeliveryVerified":false
                }))?;
                result.evidence[index]["confirmed"] = json!(true);
                result.evidence[index]["pet"] = json!(checked_pet);
                closed.insert(id);
                result.done += 1;
                reward_events += usize::from(!ack.award.is_empty());
                result.evidence[0]["processed"] = json!(result.done);
                result.evidence[0]["rewardEvents"] = json!(reward_events);
                before = after;
            }
            self.homepet_scope(&mut scope, role).await?;
            result.kind = if result.remaining_rewards > 0 {
                Kind::Pending
            } else if result.done > 0 {
                Kind::Completed
            } else {
                Kind::Ready
            };
            result.detail = format!(
                "萌寵已独立确认 {} 个通知，其中含奖励明细 {} 个；剩余 {} 个",
                result.done, reward_events, result.remaining_rewards,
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
        match work {
            Ok(()) => result,
            Err(cause) => result.failed(cause),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    type DurableHook = Option<(bool, Box<dyn FnOnce()>)>;
    std::thread_local! {
        static DURABLE_BOUNDARY: std::cell::RefCell<DurableHook> =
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
    fn contract() -> &'static Value {
        static CONTRACT: OnceLock<Value> = OnceLock::new();
        CONTRACT.get_or_init(|| {
            serde_json::from_str(include_str!("../../../../data/homepet-contract.json")).unwrap()
        })
    }
    fn case(name: &str) -> Value {
        contract()["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["name"] == name)
            .unwrap()
            .clone()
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
        let mut value = zero_fields(&codec.schema.recv["10301"]);
        value["rid"] = json!(7);
        value["srv_id"] = json!("ns_300");
        value["name"] = json!("Fixture");
        value["lev"] = json!(70);
        value
    }
    fn assets_data(codec: &Codec, level: u16) -> Value {
        let mut value = zero_fields(&codec.schema.recv["10302"]);
        value["lev"] = json!(level);
        value["coin"] = json!(100);
        value["gold"] = json!(500);
        value
    }
    fn server_frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        let body =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap();
        codec::frame(command, &body).unwrap()
    }
    fn bad_role_frames(codec: &Codec, tail: bool) -> Vec<u8> {
        let body = if tail {
            let mut bytes =
                codec::encode_fields(&codec.schema.recv["10301"], &role_data(codec), 0).unwrap();
            bytes.push(99);
            bytes
        } else {
            vec![0]
        };
        let mut frames = codec::frame(10301, &body).unwrap();
        for _ in 0..140 {
            frames.extend(codec::frame(12741, &[]).unwrap());
        }
        frames.extend(server_frame(codec, 10302, &assets_data(codec, 70)));
        frames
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
        CachedRejection,
        CachedAcceptanceEof,
        BadGate,
        TailGate,
        BadPet,
        TailPet,
        BadEvents,
        TailEvents,
        PetBefore,
        PetAfter,
        SecondPetAfter,
        WrongRoleAfter,
        WrongServerAfter,
        WrongNameAfter,
        BadRoleAfter,
        RoleTailAfter,
        LevelAfter,
        NewDay,
        ClockBack,
        Eof,
        SecondEof,
        Cancel,
        CancelBefore,
        TruncatedAck,
        TailAck,
        TailAfterEvents,
        BadAfterEvents,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum WaitChange {
        Role,
        Day,
        Home,
        Pet,
        EventTime,
        EventAward,
        OldEvent,
        NewEvent,
        Stable,
    }
    #[derive(Clone)]
    struct Scenario {
        source: Value,
        level: u16,
        gate: Value,
        fault: Fault,
        wait: Option<(bool, WaitChange)>,
    }
    impl Scenario {
        fn named(name: &str) -> Self {
            Self {
                source: case(name),
                level: 70,
                gate: json!({"use_id":1,"max_soft":0,"list":[],"is_finish":1}),
                fault: Fault::None,
                wait: None,
            }
        }
        fn fault(fault: Fault) -> Self {
            Self {
                fault,
                ..Self::named("normal")
            }
        }
    }
    struct Run {
        result: ResultSummary,
        commands: Vec<u16>,
        writes: Vec<u32>,
        last_events: Option<Value>,
        _folder: tempfile::TempDir,
        journal: Journal,
    }
    async fn run(scenario: Scenario, journal: Option<Journal>) -> Run {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let remote_cancel = cancel.clone();
        let options = Options::from_saved(&scenario.source["options"]).unwrap();
        let fault = scenario.fault;
        let wait = scenario.wait;
        let folder = tempfile::tempdir().unwrap();
        let journal_path = folder.path().join("receipts.sqlite3");
        let journal = journal.unwrap_or_else(|| Journal::new(&journal_path));
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        if wait.is_some() {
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
        let (lock_start, start_lock) = std::sync::mpsc::channel();
        let (lock_held, wait_lock) = std::sync::mpsc::channel();
        let (lock_release, release_lock) = std::sync::mpsc::channel();
        let (signal, mut started) = tokio::sync::oneshot::channel();
        let lock_thread = wait.map(|_| {
            std::thread::spawn(move || {
                if start_lock.recv().is_err() {
                    return;
                }
                let db = rusqlite::Connection::open(journal_path).unwrap();
                db.execute_batch("BEGIN IMMEDIATE").unwrap();
                lock_held.send(()).unwrap();
                signal.send(()).unwrap();
                let _ = release_lock.recv();
                db.execute_batch("COMMIT").unwrap();
            })
        });
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let transcript = scenario.source["transcript"].as_array().unwrap();
            let queries: Vec<_> = transcript
                .iter()
                .filter(|row| row["command"] == 26105)
                .collect();
            let replies: Vec<_> = transcript
                .iter()
                .filter(|row| row["command"] == 26106)
                .collect();
            let mut commands = vec![];
            let mut writes = vec![];
            let mut pet_reads = 0;
            let mut last_events = None;
            let mut signature = None;
            let mut last_signature_index = 0;
            let mut changed = false;
            let mut release = Some(lock_release);
            let anchor = std::time::Instant::now();
            loop {
                let size = tokio::select! {
                    size=stream.read_u32()=>match size {
                        Ok(size)=>size,
                        Err(_)=>break,
                    },
                    boundary=&mut started,if wait.is_some() && !changed=>{
                        boundary.unwrap();
                        changed=true;
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        let mut push=match wait.unwrap().1 {
                            WaitChange::Role=>{
                                let mut data=role_data(&codec);
                                data["rid"]=json!(8);
                                server_frame(&codec,10301,&data)
                            },
                            WaitChange::Day=>server_frame(&codec,1199,&json!({"time":NOW+86400})),
                            _=>vec![],
                        };
                        if !push.is_empty() {
                            push.extend(server_frame(&codec,12741,&json!({"msg":"homepet-wait"})));
                            let _=stream.write_all(&push).await;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                        release.take().unwrap().send(()).unwrap();
                        continue;
                    }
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
                assert_eq!(position, bytes.len() - 2);
                if command == 1197 {
                    let index = values["idx"].as_u64().unwrap() as u32;
                    assert_eq!(index, last_signature_index + 1);
                    last_signature_index = index;
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                let signed = signature.take().expect("every pet request must be signed");
                assert_eq!(
                    signed,
                    crate::transport::signing_fields(
                        command,
                        signed["idx"].as_u64().unwrap() as u32,
                        signed["time"].as_u64().unwrap() as u32,
                    )
                );
                commands.push(command);
                assert!(
                    [1199, 26004, 26100, 26105, 26106].contains(&command),
                    "no setup, feed, rename, bag, inventory or purchase: {command}"
                );
                if command != 26106 {
                    assert_eq!(values, json!({}));
                }
                let mut pushes = vec![];
                let mut reply = match command {
                    1199 => {
                        if [Fault::CachedRejection, Fault::CachedAcceptanceEof].contains(&fault) {
                            pushes.extend(server_frame(
                                &codec,
                                26106,
                                &json!({
                                    "code":u8::from(fault == Fault::CachedAcceptanceEof),
                                    "msg":"stale synthetic reply","flag":0,"award":[],"evt_id":100,
                                }),
                            ));
                        }
                        if fault != Fault::MissingRole {
                            let mut data = role_data(&codec);
                            if fault == Fault::WrongRoleInitial {
                                data["rid"] = json!(8);
                            }
                            pushes.extend(server_frame(&codec, 10301, &data));
                        }
                        pushes.extend(server_frame(
                            &codec,
                            10302,
                            &assets_data(&codec, scenario.level),
                        ));
                        if [Fault::BadRoleInitial, Fault::RoleTailInitial].contains(&fault) {
                            pushes.extend(bad_role_frames(&codec, fault == Fault::RoleTailInitial));
                        }
                        if fault == Fault::BadAssetsInitial {
                            pushes.extend(codec::frame(10302, &[0]).unwrap());
                            for _ in 0..140 {
                                pushes.extend(codec::frame(12741, &[]).unwrap());
                            }
                            pushes.extend(server_frame(
                                &codec,
                                10305,
                                &json!({"assets":[{"label":1,"val":300}]}),
                            ));
                        }
                        json!({"time":NOW+anchor.elapsed().as_secs() as u32})
                    }
                    26004 => {
                        let mut gate = scenario.gate.clone();
                        if fault == Fault::BadGate {
                            gate["is_finish"] = json!(2);
                        }
                        if changed && wait.is_some_and(|(_, change)| change == WaitChange::Home) {
                            gate["use_id"] = json!(2);
                        }
                        gate
                    }
                    26100 => {
                        pet_reads += 1;
                        let mut pet = scenario.source["base"].clone();
                        if fault == Fault::BadPet {
                            pet["state"] = json!(3);
                        }
                        if fault == Fault::PetBefore && pet_reads >= 2
                            || fault == Fault::PetAfter && !writes.is_empty()
                            || fault == Fault::SecondPetAfter && writes.len() >= 2
                        {
                            pet["pet_id"] = json!(2);
                        }
                        if changed && wait.is_some_and(|(_, change)| change == WaitChange::Pet) {
                            pet["pet_id"] = json!(2);
                        }
                        pet
                    }
                    26105 => {
                        let mut reply = queries.get(writes.len()).unwrap_or_else(|| {
                            panic!(
                                "unexpected full list after {} writes in {}",
                                writes.len(),
                                scenario.source["name"]
                            )
                        })["reply"]
                            .clone();
                        if changed {
                            match wait.unwrap().1 {
                                WaitChange::EventTime => {
                                    reply["evt_list"][0]["time"] = json!(99999)
                                }
                                WaitChange::EventAward => {
                                    reply["evt_list"][0]["award"] = json!([{"id":3,"num":1}])
                                }
                                WaitChange::OldEvent => {
                                    reply["evt_list"].as_array_mut().unwrap().pop();
                                }
                                WaitChange::NewEvent => {
                                    reply["evt_list"].as_array_mut().unwrap().push(json!({
                                        "evt_id":200,"time":1002,"evt_sid":1,"award":[],
                                    }));
                                }
                                _ => {}
                            }
                        }
                        if fault == Fault::BadEvents && writes.is_empty() {
                            json!({"evt_list":[{"evt_id":1,"time":0,"evt_sid":999,"award":[]}]})
                        } else if fault == Fault::BadAfterEvents && !writes.is_empty() {
                            json!({"evt_list":[{"evt_id":0,"time":0,"evt_sid":1,"award":[]}]})
                        } else {
                            reply
                        }
                    }
                    26106 => {
                        let id = values["evt_id"].as_u64().unwrap() as u32;
                        assert_eq!(values, json!({"evt_id":id}));
                        let row = replies.get(writes.len()).unwrap();
                        assert_eq!(row["values"], values);
                        writes.push(id);
                        if [Fault::Eof, Fault::CachedAcceptanceEof].contains(&fault)
                            || fault == Fault::SecondEof && writes.len() == 2
                        {
                            break;
                        }
                        if fault == Fault::Cancel {
                            remote_cancel.cancel();
                            break;
                        }
                        if [
                            Fault::WrongRoleAfter,
                            Fault::WrongServerAfter,
                            Fault::WrongNameAfter,
                        ]
                        .contains(&fault)
                        {
                            let mut role = role_data(&codec);
                            match fault {
                                Fault::WrongRoleAfter => role["rid"] = json!(8),
                                Fault::WrongServerAfter => role["srv_id"] = json!("ns_301"),
                                _ => role["name"] = json!("OtherFixture"),
                            }
                            pushes.extend(server_frame(&codec, 10301, &role));
                        }
                        if [Fault::BadRoleAfter, Fault::RoleTailAfter].contains(&fault) {
                            pushes.extend(bad_role_frames(&codec, fault == Fault::RoleTailAfter));
                        }
                        if fault == Fault::LevelAfter {
                            pushes.extend(server_frame(&codec, 10302, &assets_data(&codec, 69)));
                        }
                        if [Fault::NewDay, Fault::ClockBack].contains(&fault) {
                            pushes.extend(server_frame(
                                &codec,
                                1199,
                                &json!({"time":
                                if fault == Fault::NewDay {NOW + 86400} else {NOW - 10}}),
                            ));
                        }
                        row["reply"].clone()
                    }
                    _ => unreachable!(),
                };
                if command == 26105 {
                    last_events = Some(reply.clone());
                }
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &reply, 0)
                        .unwrap();
                if command == 26004 && fault == Fault::TailGate
                    || command == 26100 && fault == Fault::TailPet
                    || command == 26105 && fault == Fault::TailEvents
                    || command == 26106 && fault == Fault::TailAck
                    || command == 26105 && !writes.is_empty() && fault == Fault::TailAfterEvents
                {
                    body.push(99);
                }
                if command == 26106 && fault == Fault::TruncatedAck {
                    body.truncate(1);
                }
                pushes.extend(codec::frame(command, &body).unwrap());
                for chunk in pushes.chunks(17) {
                    if stream.write_all(chunk).await.is_err() {
                        return (commands, writes, last_events);
                    }
                    tokio::task::yield_now().await;
                }
                // Keep original transcript objects immutable throughout every adaptation.
                reply.take();
            }
            (commands, writes, last_events)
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
        let result = if let Some((prepared, _)) = wait {
            let session = Arc::clone(&session);
            let journal = journal.clone();
            let identity = identity.clone();
            let cancel = cancel.clone();
            tokio::task::spawn_blocking(move || {
                DURABLE_BOUNDARY.with(|slot| {
                    *slot.borrow_mut() = Some((
                        prepared,
                        Box::new(move || {
                            lock_start.send(()).unwrap();
                            wait_lock.recv().unwrap();
                        }),
                    ))
                });
                let result = tokio::runtime::Handle::current().block_on(async {
                    Engine::new(&session, &journal, &identity, &cancel)
                        .unwrap()
                        .homepet(options, &role())
                        .await
                });
                DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
                result
            })
            .await
            .unwrap()
        } else {
            Engine::new(&session, &journal, &identity, &cancel)
                .unwrap()
                .homepet(options, &role())
                .await
        };
        if journal.ensure_clear(&identity, "homepet").is_err() {
            let reopened = journal.clone();
            let restarted = Engine::new(&session, &reopened, &identity, &CancellationToken::new())
                .unwrap()
                .homepet(
                    Options::from_saved(&case("normal")["options"]).unwrap(),
                    &role(),
                )
                .await;
            assert_eq!(restarted.kind, Kind::Failed);
            assert_eq!(restarted.done, 0);
            assert!(restarted.detail.contains("未确认"), "{}", restarted.detail);
            assert!(reopened
                .reserve(
                    &identity,
                    FreeAction::HomePetEvent(999),
                    "new-pet-next-day",
                    i64::from(NOW) + 86400,
                    &json!({"synthetic":true}),
                )
                .is_err());
        }
        session.close().await;
        let (commands, writes, last_events) = server.await.unwrap();
        if let Some(thread) = lock_thread {
            thread.join().unwrap();
        }
        Run {
            result,
            commands,
            writes,
            last_events,
            _folder: folder,
            journal,
        }
    }

    #[tokio::test]
    async fn guarded_homepet_revalidates_both_database_waits_and_protects_new_events() {
        for prepared in [false, true] {
            for change in [
                WaitChange::Role,
                WaitChange::Day,
                WaitChange::Home,
                WaitChange::Pet,
                WaitChange::EventTime,
                WaitChange::EventAward,
                WaitChange::OldEvent,
                WaitChange::NewEvent,
                WaitChange::Stable,
            ] {
                let observed = run(
                    Scenario {
                        wait: Some((prepared, change)),
                        ..Scenario::named("normal")
                    },
                    None,
                )
                .await;
                let control = matches!(change, WaitChange::NewEvent | WaitChange::Stable);
                assert_eq!(
                    observed.result.kind != Kind::Failed,
                    control,
                    "{prepared}/{change:?}:{}",
                    observed.result.detail
                );
                let db =
                    rusqlite::Connection::open(observed._folder.path().join("receipts.sqlite3"))
                        .unwrap();
                let states:Vec<String>=db.prepare(
                    "SELECT state FROM free_reward_receipts WHERE task='homepet' ORDER BY rowid"
                ).unwrap().query_map([],|row|row.get(0)).unwrap()
                    .collect::<Result<_,_>>().unwrap();
                if control {
                    assert_eq!(observed.writes, [100, 101, 102]);
                    assert_eq!(observed.result.done, 3);
                    assert_eq!(states, vec!["confirmed"; 3]);
                    assert_eq!(
                        observed.result.remaining_rewards,
                        usize::from(change == WaitChange::NewEvent)
                    );
                } else {
                    assert!(observed.writes.is_empty(), "{prepared}/{change:?}");
                    assert_eq!(states, ["not_sent"]);
                    assert_eq!(observed.result.done, 0);
                }
            }
        }
    }
    #[tokio::test]
    async fn guarded_homepet_crash_reserved_or_prepared_never_rewrites_original_proof() {
        for prepared in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let journal = Journal::new(&path);
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            let proof = json!({"synthetic":"original-homepet-crash","evt":100});
            let mut permit = journal
                .reserve(
                    &identity,
                    FreeAction::HomePetEvent(100),
                    "old-event",
                    i64::from(NOW),
                    &proof,
                )
                .unwrap();
            if prepared {
                permit.prepare_send(i64::from(NOW)).unwrap();
            }
            drop(permit);
            let original = std::fs::read(&path).unwrap();
            let run = run(Scenario::named("normal"), Some(journal.clone())).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert!(run.commands.is_empty());
            assert!(run.writes.is_empty());
            assert_eq!(std::fs::read(&path).unwrap(), original);
            assert!(journal
                .reserve(
                    &identity,
                    FreeAction::HomePetEvent(999),
                    "new-day-pet",
                    i64::from(NOW) + 86400,
                    &json!({"synthetic":"new"})
                )
                .is_err());
        }
    }

    #[test]
    fn saved_options_are_exact_and_preserve_the_six_event_default() {
        let defaults = &case("normal")["options"];
        let options = Options::from_saved(defaults).unwrap();
        assert!(options.enabled());
        assert!(!options.preview());
        assert_eq!(options.maximum(), 6);
        for name in ["preview", "claim-off", "zero-limit"] {
            assert!(Options::from_saved(&case(name)["options"])
                .unwrap()
                .preview());
        }
        for value in [
            Value::Null,
            json!([]),
            json!({}),
            json!({"claim":true}),
            json!({"claim":1,"max_events":6,"dry_run":false}),
            json!({"claim":true,"max_events":true,"dry_run":false}),
            json!({"claim":true,"max_events":-1,"dry_run":false}),
            json!({"claim":true,"max_events":51,"dry_run":false}),
            json!({"claim":true,"max_events":6,"dry_run":"false"}),
            json!({"claim":true,"max_events":6,"dry_run":false,"extra":0}),
        ] {
            assert!(Options::from_saved(&value).is_err(), "{value}");
        }
    }
    #[test]
    fn python_helper_boundaries_and_native_notice_semantics_match() {
        let rules = rules().unwrap();
        assert_eq!(rules.open_level, 70);
        assert_eq!(rules.events.len(), 206);
        assert_eq!(
            rules
                .events
                .values()
                .filter(|rule| rule.is_notice == 1)
                .count(),
            20
        );
        for row in contract()["states"].as_array().unwrap() {
            assert_eq!(
                Pet::parse(row["value"].clone()).is_ok(),
                row["accepted"] == true,
                "{row}"
            );
        }
        for row in contract()["eventLists"].as_array().unwrap() {
            let parsed = events(row["value"].clone());
            assert_eq!(parsed.is_ok(), row["accepted"] == true, "{row}");
            if let Ok(parsed) = parsed {
                assert_eq!(json!(ready(&parsed).unwrap()), row["ready"]);
            }
        }
        let source = case("normal");
        let parsed = events(json!({"evt_list":source["events"]})).unwrap();
        assert_eq!(ready(&parsed).unwrap(), vec![100, 101, 102]);
        assert_eq!(rules.events[&1020101].is_award, 1);
        assert_eq!(rules.events[&1020101].is_notice, 0);
        assert_eq!(rules.events[&1060101].is_award, 0);
        assert_eq!(
            awards(&[
                Award {
                    id: 1,
                    num: u32::MAX
                },
                Award {
                    id: 1,
                    num: u32::MAX
                },
            ])
            .unwrap()[&1],
            2 * u64::from(u32::MAX)
        );
    }
    #[test]
    fn ack_requires_complete_native_identity_but_does_not_invent_flag_semantics() {
        assert!(Ack::parse(
            json!({"code":1,"msg":"","flag":255,"award":[],"evt_id":1}),
            1
        )
        .is_ok());
        assert_eq!(
            Ack::parse(json!({"code":0,"msg":"","flag":0,"award":[],"evt_id":1}), 1)
                .unwrap()
                .code,
            0
        );
        for value in [
            json!({}),
            json!({"code":true,"msg":"","flag":0,"award":[],"evt_id":1}),
            json!({"code":255,"msg":"","flag":0,"award":[],"evt_id":1}),
            json!({"code":1,"msg":"","flag":0,"award":[],"evt_id":2}),
            json!({"code":0,"msg":"","flag":0,"award":[{"id":0,"num":1}],"evt_id":1}),
            json!({"code":1,"msg":"","flag":0,"award":[],"evt_id":1,"extra":0}),
        ] {
            assert!(Ack::parse(value, 1).is_err());
        }
    }
    #[tokio::test]
    async fn original_python_transcripts_are_separately_adapted_over_real_codec_tcp() {
        assert_eq!(contract()["provenance"]["nativeAvailabilityAdded"], false);
        for source in contract()["cases"].as_array().unwrap() {
            let name = source["name"].as_str().unwrap();
            assert_eq!(source["transcript"][0]["command"], 26100);
            let observed = run(Scenario::named(name), None).await;
            let result = &observed.result;
            let expected = &source["pythonResult"];
            assert_eq!(
                result.kind != Kind::Failed,
                expected["ok"] == true,
                "{name}: {}",
                result.detail
            );
            assert_eq!(
                result.done as u64,
                expected["done"].as_u64().unwrap(),
                "{name}: {}",
                result.detail
            );
            assert_eq!(
                result.kind == Kind::Skipped,
                expected["skipped"] == true,
                "{name}"
            );
            assert_eq!(
                result.evidence[0]["rewardEvents"], expected["rewardEvents"],
                "{name}"
            );
            let writes: Vec<_> = source["transcript"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["command"] == 26106)
                .map(|row| row["values"]["evt_id"].as_u64().unwrap() as u32)
                .collect();
            assert_eq!(observed.writes, writes, "{name}");
            if expected["ok"] == true {
                assert_eq!(
                    result.remaining_rewards as u64,
                    expected["remaining"].as_u64().unwrap(),
                    "{name}"
                );
            } else if let Some(latest) = observed.last_events {
                assert_eq!(
                    result.remaining_rewards,
                    ready(&events(latest).unwrap()).unwrap().len(),
                    "{name}"
                );
            }
            assert!(observed.commands.contains(&26004));
            assert!(result
                .evidence
                .iter()
                .all(|row| row["rewardDeliveryVerified"] != true));
        }
    }
    #[tokio::test]
    async fn native_home_gates_and_current_asset_level_prevent_unavailable_writes() {
        for level in [1, 69] {
            let observed = run(
                Scenario {
                    level,
                    ..Scenario::named("normal")
                },
                None,
            )
            .await;
            assert_eq!(
                observed.result.kind,
                Kind::Ready,
                "{}",
                observed.result.detail
            );
            assert_eq!(observed.commands, vec![1199]);
            assert!(observed.writes.is_empty());
            assert_eq!(observed.result.evidence[0]["remainingKnown"], false);
        }
        for (gate, kind) in [
            (
                json!({"use_id":0,"max_soft":0,"list":[],"is_finish":0}),
                Kind::Ready,
            ),
            (
                json!({"use_id":0,"max_soft":0,"list":[],"is_finish":1}),
                Kind::Deferred,
            ),
        ] {
            let observed = run(
                Scenario {
                    gate,
                    ..Scenario::named("normal")
                },
                None,
            )
            .await;
            assert_eq!(observed.result.kind, kind);
            assert_eq!(observed.commands, vec![1199, 26004]);
            assert!(observed.writes.is_empty());
        }
        let observed = run(Scenario::named("normal"), None).await;
        assert_eq!(observed.result.kind, Kind::Completed);
        assert_eq!(observed.writes, [100, 101, 102]);
    }
    #[tokio::test]
    async fn malformed_latest_role_assets_gates_base_and_lists_never_become_empty_success() {
        for fault in [
            Fault::MissingRole,
            Fault::BadRoleInitial,
            Fault::RoleTailInitial,
            Fault::WrongRoleInitial,
            Fault::BadAssetsInitial,
            Fault::BadGate,
            Fault::TailGate,
            Fault::BadPet,
            Fault::TailPet,
            Fault::BadEvents,
            Fault::TailEvents,
            Fault::PetBefore,
            Fault::CancelBefore,
        ] {
            let observed = run(Scenario::fault(fault), None).await;
            assert_eq!(
                observed.result.kind,
                Kind::Failed,
                "{fault:?}: {}",
                observed.result.detail
            );
            assert_eq!(observed.result.done, 0, "{fault:?}");
            assert!(observed.writes.is_empty(), "{fault:?}");
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            assert!(
                observed.journal.ensure_clear(&identity, "homepet").is_ok(),
                "{fault:?}"
            );
        }
    }
    #[tokio::test]
    async fn post_send_unknowns_remain_pending_across_restart_and_day() {
        for fault in [
            Fault::PetAfter,
            Fault::WrongRoleAfter,
            Fault::WrongServerAfter,
            Fault::WrongNameAfter,
            Fault::BadRoleAfter,
            Fault::RoleTailAfter,
            Fault::LevelAfter,
            Fault::NewDay,
            Fault::ClockBack,
            Fault::Eof,
            Fault::Cancel,
            Fault::TruncatedAck,
            Fault::TailAck,
            Fault::TailAfterEvents,
            Fault::BadAfterEvents,
        ] {
            let observed = run(Scenario::fault(fault), None).await;
            assert_eq!(
                observed.result.kind,
                Kind::Failed,
                "{fault:?}: {}",
                observed.result.detail
            );
            assert_eq!(observed.result.done, 0, "{fault:?}");
            assert_eq!(observed.writes, vec![100], "{fault:?}");
            let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
            assert!(
                observed.journal.ensure_clear(&identity, "homepet").is_err(),
                "{fault:?}"
            );
        }
    }
    #[tokio::test]
    async fn second_unknown_keeps_only_the_first_confirmed_notice_and_last_known_remaining() {
        for fault in [Fault::SecondEof, Fault::SecondPetAfter] {
            let observed = run(Scenario::fault(fault), None).await;
            assert_eq!(
                observed.result.kind,
                Kind::Failed,
                "{fault:?}: {}",
                observed.result.detail
            );
            assert_eq!(observed.result.done, 1, "{fault:?}");
            assert_eq!(observed.writes, vec![100, 101], "{fault:?}");
            assert_eq!(observed.result.evidence[0]["processed"], 1);
            assert_eq!(observed.result.evidence[0]["rewardEvents"], 0);
            assert_eq!(
                observed.result.remaining_rewards,
                if fault == Fault::SecondEof { 2 } else { 1 }
            );
        }
    }
    #[tokio::test]
    async fn explicit_matching_rejection_is_audited_and_allows_only_a_later_requested_run() {
        let rejected = run(Scenario::named("reject"), None).await;
        assert_eq!(rejected.result.kind, Kind::Failed);
        assert_eq!(rejected.result.done, 0);
        assert_eq!(rejected.writes, vec![100]);
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        assert!(rejected.journal.ensure_clear(&identity, "homepet").is_ok());
        let later = run(Scenario::named("normal"), Some(rejected.journal.clone())).await;
        assert_eq!(
            later.result.kind,
            Kind::Completed,
            "{}",
            later.result.detail
        );
        assert_eq!(later.writes, vec![100, 101, 102]);
        let path = rejected._folder.path().join("receipts.sqlite3");
        let db = rusqlite::Connection::open(path).unwrap();
        let rejected_count: i64 = db.query_row(
            "SELECT COUNT(*) FROM free_reward_receipts WHERE task='homepet' AND state='rejected'",
            [], |row| row.get(0),
        ).unwrap();
        let confirmed_count: i64 = db.query_row(
            "SELECT COUNT(*) FROM free_reward_receipts WHERE task='homepet' AND state='confirmed'",
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!((rejected_count, confirmed_count), (1, 3));
    }
    #[tokio::test]
    async fn old_unsolicited_ack_cannot_reject_or_confirm_a_new_event_write() {
        let rejected = run(Scenario::fault(Fault::CachedRejection), None).await;
        assert_eq!(
            rejected.result.kind,
            Kind::Completed,
            "{}",
            rejected.result.detail
        );
        assert_eq!(rejected.writes, vec![100, 101, 102]);
        let accepted = run(Scenario::fault(Fault::CachedAcceptanceEof), None).await;
        assert_eq!(
            accepted.result.kind,
            Kind::Failed,
            "{}",
            accepted.result.detail
        );
        assert_eq!(accepted.result.done, 0);
        assert_eq!(accepted.writes, vec![100]);
        assert_eq!(accepted.result.remaining_rewards, 3);
        let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        assert!(accepted.journal.ensure_clear(&identity, "homepet").is_err());
    }
}
