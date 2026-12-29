//! Current native festival tasks, without generic activity or purchase routes.
use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    assets::SessionNonce,
    codec::{Codec, Field},
    login::gateway::Role,
    receipts::FreeAction,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

const BID: u32 = 93018;
const CURRENT_SOURCE: &str = "0b5f9a6f397edb240343aa5f3e98e1d9060562dadf383e55985f60977b7cc2ff";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    maximum: u16,
    dry: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            maximum: 60,
            dry: false,
        }
    }
}
impl Options {
    pub fn from_saved(value: &Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("盛典活躍挑戰设置必须为对象")?;
        if object.len() != 2
            || object
                .keys()
                .any(|key| !["max_claim", "dry_run"].contains(&key.as_str()))
        {
            return Err("盛典活躍挑戰设置必须完整保留 max_claim 和 dry_run".into());
        }
        Ok(Self {
            maximum: value["max_claim"]
                .as_u64()
                .and_then(|number| u16::try_from(number).ok())
                .filter(|number| *number <= 200)
                .ok_or("盛典活躍挑戰本轮上限必须为0至200")?,
            dry: value["dry_run"]
                .as_bool()
                .ok_or("盛典活躍挑戰预览开关必须为布尔值")?,
        })
    }
    pub fn enabled(self) -> bool {
        self.maximum > 0
    }
    pub fn preview(self) -> bool {
        self.dry || !self.enabled()
    }
    pub fn dry(self) -> bool {
        self.dry
    }
    pub fn maximum(self) -> u16 {
        self.maximum
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct QuestConfig {
    camp_id: u32,
    id: u32,
    f_id: u32,
    s_id: u32,
    title: String,
    desc: String,
    award: Vec<[u32; 2]>,
    #[serde(skip)]
    observation_text: OnceLock<ObservationText>,
}

#[derive(Clone, Debug)]
struct ObservationText {
    description: String,
    rewards: String,
}

impl QuestConfig {
    fn observation_text(&self) -> &ObservationText {
        self.observation_text.get_or_init(|| ObservationText {
            description: scraper::Html::parse_fragment(&self.desc)
                .root_element()
                .text()
                .collect(),
            rewards: self.award
                .iter()
                .map(|pair| format!("{} × {}", crate::inventory::item_name(pair[0]), pair[1]))
                .collect::<Vec<_>>()
                .join("、"),
        })
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Provenance {
    schema: u8,
    source_sha256: String,
    quests_sha256: String,
    quest_count: usize,
    camp_count: usize,
    declared_literals: usize,
    duplicate_keys_last_wins: Vec<String>,
    source_hashes: BTreeMap<String, String>,
}
struct Config {
    rows: BTreeMap<String, QuestConfig>,
    camps: BTreeSet<u32>,
}
fn config() -> Result<&'static Config, String> {
    static CONFIG: OnceLock<Result<Config, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let provenance: Provenance =
                serde_json::from_str(include_str!("../../../../data/festival-rules.json"))
                    .map_err(|_| "盛典活躍挑戰当前原生配置来源不完整")?;
            let raw = crate::embedded_json::festival_quests_str()
                .map_err(|_| "盛典活躍挑戰任务配置不完整")?;
            let digest = format!("{:x}", Sha256::digest(raw.as_bytes()));
            if provenance.schema != 1
                || provenance.source_sha256 != CURRENT_SOURCE
                || provenance.quests_sha256 != digest
                || provenance.quest_count != 5949
                || provenance.camp_count != 163
                || provenance.declared_literals != 5953
                || provenance.duplicate_keys_last_wins.len() != 4
                || provenance
                    .source_hashes
                    .get("reports/native-festival-current-20261029.lua")
                    .map(String::as_str)
                    != Some(CURRENT_SOURCE)
                || provenance.source_hashes.values().any(|hash| {
                    hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
            {
                return Err("盛典活躍挑戰配置不是当前5949条原生版本".into());
            }
            let rows: BTreeMap<String, QuestConfig> =
                serde_json::from_str(raw).map_err(|_| "盛典活躍挑戰任务配置不完整")?;
            let mut camps = BTreeSet::new();
            for (key, row) in &rows {
                if row.camp_id == 0
                    || row.id == 0
                    || row.f_id == 0
                    || key != &format!("{}_{}", row.camp_id, row.id)
                    || row.desc.trim().is_empty()
                    || row.award.is_empty()
                    || row.award.iter().any(|pair| pair[0] == 0 || pair[1] == 0)
                {
                    return Err("盛典活躍挑戰配置身份、条件或奖励无效".into());
                }
                camps.insert(row.camp_id);
            }
            if rows.len() != provenance.quest_count || camps.len() != provenance.camp_count {
                return Err("盛典活躍挑戰原生配置数量不符，未使用旧批次替代".into());
            }
            Ok(Config { rows, camps })
        })
        .as_ref()
        .map_err(Clone::clone)
}
fn configured(camp: u32, id: u32) -> Result<&'static QuestConfig, String> {
    config()?
        .rows
        .get(&format!("{camp}_{id}"))
        .filter(|row| row.camp_id == camp && row.id == id)
        .ok_or_else(|| "盛典活躍挑戰任务缺少精确批次的原生配置".into())
}

// New rotations of the same 93018 page can precede the next client data
// release. A missing row in a *known* rotation is still an identity error.
fn rotation(camp: u32) -> bool {
    (80_000..81_000).contains(&camp)
}

fn quest_config(camp: u32, id: u32) -> Result<Option<&'static QuestConfig>, String> {
    if id == 0 {
        return Err("盛典活躍挑戰任务编号无效".into());
    }
    if rotation(camp) && !config()?.camps.contains(&camp) {
        return Ok(None);
    }
    configured(camp, id).map(Some)
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "TargetFields")]
pub struct Target {
    camp: u32,
    id: u32,
    task_end: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TargetFields {
    camp: u32,
    id: u32,
    task_end: u32,
}
impl TryFrom<TargetFields> for Target {
    type Error = String;
    fn try_from(fields: TargetFields) -> Result<Self, Self::Error> {
        quest_config(fields.camp, fields.id)?;
        Ok(Self {
            camp: fields.camp,
            id: fields.id,
            task_end: fields.task_end,
        })
    }
}
impl Target {
    fn select(camp: u32, quest: &Quest, now: i64) -> Result<Self, String> {
        if !quest.ready(now) {
            return Err("盛典活躍挑戰原定任务尚未完成或已过期".into());
        }
        Self::try_from(TargetFields {
            camp,
            id: quest.id,
            task_end: quest.end_time,
        })
    }
    pub(crate) fn values(&self) -> Result<Value, String> {
        quest_config(self.camp, self.id)?;
        Ok(json!({"id":self.id}))
    }
    fn cycle(&self) -> String {
        format!(
            "festival-camp-{}-task-{}-end-{}",
            self.camp, self.id, self.task_end
        )
    }
    fn current<'a>(&self, state: &'a Snapshot, require_ready: bool) -> Result<&'a Quest, String> {
        let row = state
            .quests
            .get(&self.id)
            .ok_or("盛典活躍挑戰原定任务已消失，未重发")?;
        if state.event.camp_id != self.camp
            || row.end_time != self.task_end
            || row.end_time > 0 && i64::from(row.end_time) <= state.now
            || require_ready && !row.ready(state.now)
        {
            return Err("盛典活躍挑戰批次、任务截止或可领状态已变化，未重发".into());
        }
        Ok(row)
    }
}

fn fields_valid(fields: &[Field], value: &Value, depth: usize) -> Result<(), String> {
    let object = value.as_object().ok_or("盛典活躍挑戰回包对象缺失")?;
    if depth > 32
        || object.len() != fields.len()
        || fields.iter().any(|field| !object.contains_key(&field.name))
    {
        return Err("盛典活躍挑戰回包字段缺失或含未知字段".into());
    }
    for field in fields {
        let value = &object[&field.name];
        let valid = match field.kind.as_str() {
            "uint8" => value
                .as_u64()
                .is_some_and(|number| u8::try_from(number).is_ok()),
            "uint16" => value
                .as_u64()
                .is_some_and(|number| u16::try_from(number).is_ok()),
            "uint32" => value
                .as_u64()
                .is_some_and(|number| u32::try_from(number).is_ok()),
            "int32" => value
                .as_i64()
                .is_some_and(|number| i32::try_from(number).is_ok()),
            "string" => value.as_str().is_some_and(|text| text.len() <= 65535),
            "array" => {
                let rows = value.as_array().ok_or("盛典活躍挑戰回包列表缺失")?;
                if rows.len() > 65535 {
                    return Err("盛典活躍挑戰列表超出协议范围".into());
                }
                for row in rows {
                    fields_valid(&field.fields, row, depth + 1)?;
                }
                true
            }
            _ => false,
        };
        if !valid {
            return Err(format!("盛典活躍挑戰字段 {} 类型或范围无效", field.name));
        }
    }
    Ok(())
}
fn schema(codec: &Codec, command: u16, value: &Value) -> Result<(), String> {
    fields_valid(
        codec
            .schema
            .recv
            .get(&command.to_string())
            .filter(|fields| !fields.is_empty())
            .ok_or("盛典活躍挑戰原生字段表缺失")?,
        value,
        0,
    )
}
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Event {
    bid: u32,
    camp_id: u32,
    panel_type: u8,
    cli_type: u32,
    title: String,
    remain_sec: u32,
}
impl Event {
    fn same_identity(&self, other: &Self) -> bool {
        self.bid == other.bid
            && self.camp_id == other.camp_id
            && self.panel_type == other.panel_type
            && self.cli_type == other.cli_type
            && self.title == other.title
    }
}
fn catalog(codec: &Codec, value: &Value) -> Result<Option<Event>, String> {
    schema(codec, 16601, value)?;
    let mut seen = BTreeSet::new();
    let mut selected = None;
    for row in value["holiday_list"].as_array().unwrap() {
        let event: Event =
            serde_json::from_value(row.clone()).map_err(|_| "盛典活动目录身份不完整")?;
        if event.bid == 0 || !seen.insert(event.bid) {
            return Err("盛典当前活动目录编号无效或重复".into());
        }
        if event.bid == BID {
            if event.camp_id == 0
                || event.panel_type != 102
                || event.cli_type != 55
                || event.title.trim().is_empty()
                || event.remain_sec == 0
            {
                return Err("盛典活躍挑戰页面身份或有效期不匹配".into());
            }
            if !config()?.camps.contains(&event.camp_id)
                && !(rotation(event.camp_id) && event.title.trim() == "盛典活躍挑戰")
            {
                return Err(format!("盛典活躍挑戰未识别的活动批次 {}",event.camp_id));
            }
            selected = Some(event);
        }
    }
    Ok(selected)
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Progress {
    id: u16,
    finish: u8,
    target: u32,
    target_val: u32,
    value: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Quest {
    id: u32,
    finish: u8,
    end_time: u32,
    finish_time: u32,
    progress: Vec<Progress>,
}
impl Quest {
    fn ready(&self, now: i64) -> bool {
        self.finish == 1 && (self.end_time == 0 || i64::from(self.end_time) > now)
    }
}
fn quests(codec: &Codec, value: &Value, camp: u32) -> Result<BTreeMap<u32, Quest>, String> {
    schema(codec, 24810, value)?;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Tasks {
        camp_id: u32,
        quest_list: Vec<Quest>,
    }
    let current: Tasks =
        serde_json::from_value(value.clone()).map_err(|_| "盛典活躍挑戰任务快照不完整")?;
    if current.camp_id == 0 || current.camp_id != camp {
        return Err("盛典活躍挑戰当前任务批次已变化".into());
    }
    let mut result = BTreeMap::new();
    for row in current.quest_list {
        quest_config(camp, row.id)?;
        let progress: BTreeSet<_> = row.progress.iter().map(|part| part.id).collect();
        if row.finish > 3
            || result.contains_key(&row.id)
            || progress.len() != row.progress.len()
            || row.progress.iter().any(|part| part.finish > 3)
        {
            return Err("盛典活躍挑戰任务或进度身份、状态无效或重复".into());
        }
        result.insert(row.id, row);
    }
    Ok(result)
}
#[derive(Clone, Debug, Serialize)]
struct Snapshot {
    event: Event,
    catalog: Value,
    quests: BTreeMap<u32, Quest>,
    now: i64,
}
impl Snapshot {
    fn ready(&self) -> Vec<u32> {
        self.quests
            .iter()
            .filter_map(|(id, row)| row.ready(self.now).then_some(*id))
            .collect()
    }
    fn preserves(&self, confirmed: &BTreeMap<u32, u32>) -> bool {
        confirmed.iter().all(|(id, deadline)| {
            self.quests
                .get(id)
                .is_some_and(|row| row.finish == 2 && row.end_time == *deadline)
        })
    }
    fn observations(&self) -> Result<Vec<Observation>, String> {
        self.quests
            .values()
            .map(|row| {
                let cfg = quest_config(self.event.camp_id, row.id)?;
                let progress = row
                    .progress
                    .iter()
                    .map(|part| format!("{}/{}", part.value, part.target_val))
                    .collect::<Vec<_>>()
                    .join("、");
                let status =
                    if row.finish != 2 && row.end_time > 0 && i64::from(row.end_time) <= self.now {
                        "已过期"
                    } else {
                        match row.finish {
                            0 => "未达成",
                            1 => "可领取",
                            2 => "已领取",
                            _ => "已过期",
                        }
                    };
                let Some(cfg) = cfg else {
                    return Ok(Observation {
                        label: format!("盛典任务 {}", row.id),
                        state: if row.ready(self.now) {ObservationState::Ready} else {ObservationState::Info},
                        detail: if progress.is_empty() {status.to_owned()} else {format!("{progress}；{status}")},
                    });
                };
                let ObservationText { description, rewards } = cfg.observation_text();
                Ok(Observation {
                    label: if cfg.title.trim().is_empty() {
                        description.clone()
                    } else {
                        cfg.title.clone()
                    },
                    state: if row.ready(self.now) {
                        ObservationState::Ready
                    } else {
                        ObservationState::Info
                    },
                    detail: format!(
                        "{}{}；{}；奖励：{}",
                        description,
                        if progress.is_empty() {
                            String::new()
                        } else {
                            format!(" ({progress})")
                        },
                        status,
                        rewards
                    ),
                })
            })
            .collect()
    }
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    code: u8,
    msg: String,
    id: u32,
}
impl Ack {
    fn parse(value: Value, target: &Target) -> Result<Self, String> {
        let ack: Self =
            serde_json::from_value(value).map_err(|_| "盛典活躍挑戰应答结构未确认，未重发")?;
        if ack.id != target.id || ![0, 1].contains(&ack.code) {
            return Err("盛典活躍挑戰应答任务或结果未确认，未重发".into());
        }
        Ok(ack)
    }
}
struct Scope {
    started: i64,
    nonce: SessionNonce,
    role_sequence: u64,
    epoch: u64,
    event: Option<Event>,
    deadline: Option<i64>,
    wire_deadline: Option<tokio::time::Instant>,
}
#[derive(Clone, Copy, Default)]
enum ClosedFestival {
    #[default]
    Fail,
    Ready,
    Skip,
}
#[derive(Clone, Copy, Default)]
struct CallerContext {
    closed: ClosedFestival,
    expected_camp: Option<u32>,
}

impl Engine<'_> {
    async fn festival_scope(
        &self,
        scope: &mut Scope,
        role: &Role,
        task_end: Option<u32>,
    ) -> Result<i64, String> {
        self.check()?;
        let current = self
            .session
            .wallet_snapshot()
            .await
            .ok_or("盛典活躍挑戰当前连接不可用")?;
        if current.session_nonce() != scope.nonce {
            return Err("盛典活躍挑戰原连接身份已变化".into());
        }
        let packet = self
            .session
            .latest_role()
            .await
            .ok_or("盛典活躍挑戰当前角色资料缺失")?;
        if !packet.tail.is_empty() || packet.sequence < scope.role_sequence {
            return Err("盛典活躍挑戰最新角色资料结构或序号无效".into());
        }
        let value = packet.data.ok_or("盛典活躍挑戰最新角色资料不完整")?;
        schema(&self.codec, 10301, &value)?;
        if value["rid"].as_u64() != Some(u64::from(role.rid))
            || value["srv_id"].as_str() != Some(role.server_id.as_str())
            || value["name"].as_str() != Some(role.name.as_str())
        {
            return Err("盛典活躍挑戰角色、区服或名字已变化".into());
        }
        scope.role_sequence = packet.sequence;
        let now = self.same_day(scope.started).await?;
        if self.session.activity_epoch() != scope.epoch
            || scope.deadline.is_some_and(|end| now >= end)
            || scope
                .wire_deadline
                .is_some_and(|end| tokio::time::Instant::now() >= end)
            || task_end.is_some_and(|end| end > 0 && now >= i64::from(end))
        {
            return Err("盛典活躍挑戰目录已刷新或活动、任务已过期，未继续".into());
        }
        self.check()?;
        Ok(now)
    }
    async fn festival_read(
        &self,
        scope: &mut Scope,
        role: &Role,
        command: u16,
        result: &mut ResultSummary,
    ) -> Result<Value, String> {
        self.festival_scope(scope, role, None).await?;
        let index = result.evidence.len();
        result.evidence.push(json!({
            "command":command,"values":{},"queried":true,"confirmed":false
        }));
        let work = async {
            let value = self.read(command).await?;
            result.evidence[index]["reply"] = value.clone();
            schema(&self.codec, command, &value)?;
            self.festival_scope(scope, role, None).await?;
            result.evidence[index]["confirmed"] = json!(true);
            Ok::<_, String>(value)
        }
        .await;
        if let Err(cause) = &work {
            result.evidence[index]["error"] = json!(cause);
        }
        work
    }
    async fn festival_snapshot(
        &self,
        scope: &mut Scope,
        role: &Role,
        result: &mut ResultSummary,
    ) -> Result<Option<Snapshot>, String> {
        let raw = self.festival_read(scope, role, 16601, result).await?;
        let event = catalog(&self.codec, &raw)?;
        let Some(event) = event else {
            if scope.event.is_some() {
                return Err("盛典活躍挑戰活动已从当前目录消失，未重发".into());
            }
            return Ok(None);
        };
        let now = self.festival_scope(scope, role, None).await?;
        if scope
            .event
            .as_ref()
            .is_some_and(|prior| !event.same_identity(prior) || event.remain_sec > prior.remain_sec)
        {
            return Err("盛典活躍挑戰页面批次、标题或有效期已重置，未重发".into());
        }
        let deadline = now
            .checked_add(i64::from(event.remain_sec))
            .ok_or("盛典活躍挑戰活动截止时间超出范围")?;
        scope.deadline = Some(scope.deadline.map_or(deadline, |prior| prior.min(deadline)));
        let wire_deadline = tokio::time::Instant::now()
            .checked_add(std::time::Duration::from_secs(u64::from(event.remain_sec)))
            .ok_or("盛典活躍挑戰活动倒计时超出范围")?;
        scope.wire_deadline = Some(
            scope
                .wire_deadline
                .map_or(wire_deadline, |prior| prior.min(wire_deadline)),
        );
        scope.event = Some(event.clone());
        let rows = quests(
            &self.codec,
            &self.festival_read(scope, role, 24810, result).await?,
            event.camp_id,
        )?;
        let now = self.festival_scope(scope, role, None).await?;
        Ok(Some(Snapshot {
            event,
            catalog: raw,
            quests: rows,
            now,
        }))
    }
    pub(super) async fn festival_complete_v8(&self,options:Options,step:&crate::daily_complete::DailyStep,role:&Role)->Result<ResultSummary,String>{
        if step.key()!="festival"{return Err("Foreign complete DAILY festival producer".into());}step.read_current(self.session.scope_nonce())?;
        let params=step.parameters()?;let allow_closed=params.get("allow_closed").map_or(Ok(false),|v|v.as_bool().ok_or("Original festival allow_closed must be boolean"))?;
        let expected_camp=params.get("expected_camp").map(|v|v.as_u64().and_then(|n|u32::try_from(n).ok()).filter(|n|*n>0).ok_or("Original festival expected camp invalid")).transpose()?;
        let closed = if allow_closed { ClosedFestival::Ready } else { ClosedFestival::Fail };
        Ok(self.festival_run(options,role,CallerContext{closed,expected_camp}).await)
    }
    pub async fn festival(&self, options: Options, role: &Role) -> ResultSummary {
        self.festival_run(options, role, CallerContext::default())
            .await
    }
    pub(crate) async fn festival_in_batch(&self, options: Options, role: &Role) -> ResultSummary {
        self.festival_run(options, role, CallerContext {
            closed: ClosedFestival::Skip,
            expected_camp: None,
        }).await
    }
    async fn festival_run(
        &self,
        options: Options,
        role: &Role,
        context: CallerContext,
    ) -> ResultSummary {
        let mut result = ResultSummary::new("festival");
        result.evidence.push(json!({
            "kind":"festival","processed":0,"remaining":0,"remainingKnown":false,
            "maximum":options.maximum(),"preview":options.preview(),
            "rewardDeliveryVerified":false
        }));
        let work = async {
            if role.rid == 0
                || !crate::login::directory::valid_server_id(&role.server_id)
                || role.name.trim().is_empty()
            {
                return Err("盛典活躍挑戰所选角色身份不完整".into());
            }
            config()?;
            if !options.preview() {
                self.receipt_journal().ensure_clear_with_approval(self.identity, "festival", self.full_approval)?;
            }
            let started = self.clock().await?;
            let wire_scope = self.mutation_scope(role, started)?;
            let nonce = self
                .session
                .wallet_snapshot()
                .await
                .ok_or("盛典活躍挑戰当前连接不可用")?
                .session_nonce();
            let mut scope = Scope {
                started,
                nonce,
                role_sequence: 0,
                epoch: self.session.activity_epoch(),
                event: None,
                deadline: None,
                wire_deadline: None,
            };
            let Some(mut state) = self
                .festival_snapshot(&mut scope, role, &mut result)
                .await?
            else {
                result.evidence[0]["closed"] = json!(true);
                result.observations.push(Observation {
                    label: "盛典活躍挑戰".into(),
                    state: ObservationState::Info,
                    detail: "当前活动目录没有此活动，未查询任务或领取其它活动".into(),
                });
                result.kind = match context.closed {
                    ClosedFestival::Fail => return Err("盛典活躍挑戰当前未开放，未执行领取".into()),
                    ClosedFestival::Ready => Kind::Ready,
                    ClosedFestival::Skip => Kind::Skipped,
                };
                result.detail = "盛典活躍挑戰当前未开放，未执行领取".into();
                return Ok(());
            };
            if context
                .expected_camp
                .is_some_and(|expected| expected != state.event.camp_id)
            {
                return Err("所选盛典活躍挑戰批次已变化，未领取新批次奖励".into());
            }
            let ready = state.ready();
            let plan: Vec<Target> = ready
                .iter()
                .take(usize::from(options.maximum()))
                .map(|id| Target::select(state.event.camp_id, &state.quests[id], state.now))
                .collect::<Result<_, _>>()?;
            self.daily_remaining("festival",ready.len())?;
            result.remaining_rewards = ready.len();
            result.evidence[0]["initialReady"] = json!(ready);
            result.evidence[0]["plan"] = json!(plan);
            result.evidence[0]["remaining"] = json!(ready.len());
            result.evidence[0]["remainingKnown"] = json!(true);
            result.evidence[0]["initial"] = json!(state);
            result.observations = state.observations()?;
            if options.preview() {
                result.kind = Kind::Skipped;
                result.detail = format!(
                    "{}：当前可领 {} 项，本轮上限 {}；仅查看",
                    state.event.title,
                    ready.len(),
                    options.maximum()
                );
                return Ok(());
            }
            let mut confirmed = BTreeMap::new();
            for target in plan {
                let before = self
                    .festival_snapshot(&mut scope, role, &mut result)
                    .await?
                    .ok_or("盛典活躍挑戰当前批次未确认")?;
                target.current(&before, true)?;
                if !before.preserves(&confirmed) {
                    return Err("盛典活躍挑戰此前已确认的任务已变化，未继续".into());
                }
                let remaining = before.ready().len();
                self.daily_remaining("festival", remaining)?;
                result.remaining_rewards = remaining;
                result.evidence[0]["remaining"] = json!(result.remaining_rewards);
                let now = self
                    .festival_scope(&mut scope, role, Some(target.task_end))
                    .await?;
                let configuration = quest_config(target.camp, target.id)?;
                if configuration.is_none() && self.composite.is_some() {
                    return Err("盛典新批次缺少物品奖励配置，未启动需要核对物品的组合领取".into());
                }
                let proof = json!({
                    "before":before,"target":target,
                    "configuration":configuration,
                    "confirmedEarlier":confirmed,
                    "role":{"rid":role.rid,"srv_id":role.server_id,"name":role.name},
                    "roleSequence":scope.role_sequence,"activityEpoch":scope.epoch,
                    "sessionPinned":true,"serviceDay":crate::spending::server_day(now).map_err(|cause|cause.to_string())?
                });
                let mut constraints = crate::run_scope::Constraints::role_day();
                let composite_inventory=self.composite_baseline(role).await?;
                constraints.pin_catalog(scope.epoch)?;
                if let Some(deadline) = scope.wire_deadline {
                    constraints.bound_deadline(deadline);
                }
                if let Some(deadline) = scope.deadline {
                    constraints.bound_absolute_expiry(
                        u32::try_from(deadline).map_err(|_| "盛典活动期限超出协议范围")?,
                    )?;
                }
                if target.task_end > 0 {
                    constraints.bound_absolute_expiry(target.task_end)?;
                }
                #[cfg(test)]
                tests::prepare_boundary(false);
                let mut permit = self.receipt_journal().reserve(
                    self.identity,
                    FreeAction::FestivalQuest(target.clone()),
                    &target.cycle(),
                    now,
                    &proof,
                )?;
                #[cfg(test)]
                tests::prepare_boundary(true);
                permit.prepare_send(now)?;
                let preflight = async {
                    let fresh = self
                        .festival_snapshot(&mut scope, role, &mut result)
                        .await?
                        .ok_or("盛典活躍挑戰准备发送后活动目录未确认")?;
                    target.current(&fresh, true)?;
                    if !fresh.preserves(&confirmed) {
                        return Err("盛典活躍挑戰准备发送期间已确认任务发生变化，未发送".into());
                    }
                    self.festival_scope(&mut scope, role, Some(target.task_end))
                        .await?;
                    // Leave room for the original ledger check before the fixed send deadline.
                    self.mutation_guard_with_clock(
                        &wire_scope,
                        &constraints,
                        crate::run_scope::NativeClockUse::JournalMutationPreparation,
                    ).await
                }
                .await;
                let guard = match preflight {
                    Ok(guard) => guard,
                    Err(cause) => {
                        permit.cancel_prepared_unsent()?;
                        result.evidence.push(json!({
                            "command":24812,"target":target,"attempted":false,
                            "notSent":true,"reason":cause
                        }));
                        return Err(cause);
                    }
                };
                let index = result.evidence.len();
                result.evidence.push(json!({
                    "command":24812,"values":target.values()?,"target":target,
                    "attempted":true,"confirmed":false,"wireScope":guard.evidence()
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
                let composite_ack=packet.clone();
                let ack = Ack::parse(Self::ack(packet)?, &target)?;
                result.evidence[index]["ack"] = json!(ack);
                self.festival_scope(&mut scope, role, Some(target.task_end))
                    .await?;
                let after = self
                    .festival_snapshot(&mut scope, role, &mut result)
                    .await?
                    .ok_or("盛典活躍挑戰领取后活动目录未确认")?;
                let selected = target.current(&after, false)?;
                if !after.preserves(&confirmed) {
                    return Err("盛典活躍挑戰此前已确认任务回退，未重发".into());
                }
                self.festival_scope(&mut scope, role, Some(target.task_end))
                    .await?;
                if ack.code == 0 {
                    permit.reject(&json!({
                        "before":proof,"ack":ack,"after":after,
                        "rejection":"explicit-matching-refusal"
                    }))?;
                    result.evidence[index]["rejected"] = json!(true);
                    return Err(format!(
                        "盛典活躍挑戰任务 {} 被明确拒绝，未重发：{}",
                        target.id, ack.msg
                    ));
                }
                if selected.finish != 2 {
                    return Err("盛典活躍挑戰同批次、同任务的已领状态未独立确认，未重发".into());
                }
                let mut awards=BTreeMap::<u32,u64>::new();
                for [bid,count] in configuration.into_iter().flat_map(|cfg| &cfg.award) {
                    let total=awards.entry(*bid).or_default();
                    *total=total.checked_add(u64::from(*count)).ok_or("原盛典奖励溢出")?;
                }
                let delivery=self.composite_credit(&composite_inventory,role,&composite_ack,&awards).await?;
                let mut confirmation=json!({
                    "before":proof,"ack":ack,"after":after,
                    "taskClaimConfirmed":true,"rewardDeliveryVerified":false
                });if let Some(delivery)=delivery{confirmation["rewardDeliveryVerified"]=json!(true);confirmation["compositeDelivery"]=delivery;}
                permit.confirm(&confirmation)?;
                result.evidence[index]["confirmed"] = json!(true);
                result.evidence[index]["after"] = json!(after);
                confirmed.insert(target.id, target.task_end);
                result.done += 1;
                let remaining = after.ready().len();
                self.daily_remaining("festival", remaining)?;
                result.remaining_rewards = remaining;
                result.evidence[0]["processed"] = json!(result.done);
                result.evidence[0]["remaining"] = json!(result.remaining_rewards);
                state = after;
                result.observations = state.observations()?;
            }
            self.festival_scope(&mut scope, role, None).await?;
            result.kind = if result.remaining_rewards > 0 {
                Kind::Pending
            } else if result.done > 0 {
                Kind::Completed
            } else {
                Kind::Ready
            };
            result.detail = format!(
                "{}：独立确认领取 {} 项，当前可领 {} 项；本轮只处理起始清单",
                state.event.title, result.done, result.remaining_rewards
            );
            Ok::<(), String>(())
        }
        .await;
        self.daily_end("festival",work.is_ok());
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
        codec,
        receipts::Journal,
        transport::{Session, PREAMBLE},
    };
    use rusqlite::OptionalExtension;
    use std::{
        path::Path,
        sync::{Arc, Mutex},
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;

    const NOW: u32 = 1793621877;
    fn contract() -> &'static Value {
        static CONTRACT: OnceLock<Value> = OnceLock::new();
        CONTRACT.get_or_init(|| {
            serde_json::from_str(include_str!("../../../../data/festival-contract.json")).unwrap()
        })
    }
    fn fixture(command: u16) -> Value {
        contract()["nativeFixtures"]["values"][command.to_string()].clone()
    }
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 90,
        }
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    fn fill_fields(fields: &[Field], value: &Value) -> Value {
        fields
            .iter()
            .map(|field| {
                let current = &value[&field.name];
                let value = if field.kind == "array" {
                    json!(current
                        .as_array()
                        .map(|rows| rows
                            .iter()
                            .map(|row| fill_fields(&field.fields, row))
                            .collect::<Vec<_>>())
                        .unwrap_or_default())
                } else if !current.is_null() {
                    current.clone()
                } else if field.kind == "string" {
                    json!("")
                } else {
                    json!(0)
                };
                (field.name.clone(), value)
            })
            .collect()
    }
    fn adapt_tasks(mut value: Value) -> Value {
        if let Some(rows) = value["quest_list"].as_array_mut() {
            for row in rows {
                let end = row["end_time"].as_u64().unwrap();
                if end > 0 {
                    row["end_time"] = json!(u64::from(NOW) + end - 100);
                }
            }
        }
        value
    }
    fn frame(codec: &Codec, command: u16, value: &Value) -> Vec<u8> {
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap(),
        )
        .unwrap()
    }
    fn receipt_counts(path: &Path) -> (usize, usize, usize) {
        if !path.exists() {
            return (0, 0, 0);
        }
        let db = rusqlite::Connection::open(path).unwrap();
        let count = |state: &str| {
            db.query_row(
                "SELECT COUNT(*) FROM free_reward_receipts WHERE state=?",
                [state],
                |row| row.get(0),
            )
            .unwrap()
        };
        (count("confirmed"), count("attempted"), count("rejected"))
    }
    fn receipt_proofs(path: &Path) -> Vec<Value> {
        let db = rusqlite::Connection::open(path).unwrap();
        let mut query = db
            .prepare("SELECT before_json FROM free_reward_receipts ORDER BY created,id")
            .unwrap();
        query
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|value| serde_json::from_str(&value.unwrap()).unwrap())
            .collect()
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum Fault {
        #[default]
        None,
        Eof,
        Timeout,
        Cancel,
        CancelAfterAck,
        Tail,
        Truncated,
        Reject,
        Code2,
        Code255,
        WrongId,
        NoProgress,
        Removed,
        DeadlineReset,
        Camp,
        CampHeader,
        Title,
        Lifetime,
        ExpiredActivity,
        ExpiredTask,
        CatalogRemoved,
        PriorRegression,
        NewReady,
        UnrelatedProgress,
        Countdown,
        Role,
        Server,
        Name,
        RoleTail,
        RoleTruncated,
        NewDay,
        ClockBack,
        Epoch,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum InitialRole {
        #[default]
        Good,
        Missing,
        Wrong,
        Tail,
        Truncated,
    }
    #[derive(Clone)]
    struct Scenario {
        catalog: Value,
        tasks: Value,
        options: Options,
        source: Option<Value>,
        fault: Fault,
        at: u16,
        occurrence: usize,
        reject_ack: bool,
        initial_role: InitialRole,
        stale_ack: Option<u8>,
        cancel_before: bool,
        server_now: u32,
        context: CallerContext,
        wrong_nonce: bool,
    }
    impl Default for Scenario {
        fn default() -> Self {
            Self {
                catalog: fixture(16601),
                tasks: fixture(24810),
                options: Options::default(),
                source: None,
                fault: Fault::None,
                at: 24812,
                occurrence: 1,
                reject_ack: false,
                initial_role: InitialRole::Good,
                stale_ack: None,
                cancel_before: false,
                server_now: NOW,
                context: CallerContext::default(),
                wrong_nonce: false,
            }
        }
    }
    impl Scenario {
        fn source(value: &Value) -> Self {
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            Self {
                catalog: fill_fields(&codec.schema.recv["16601"], &value["before"]["catalog"]),
                tasks: adapt_tasks(value["before"]["tasks"].clone()),
                options: Options::from_saved(&json!({
                    "max_claim":value["sourceOptions"]["max_claim"].as_u64().unwrap_or(60),
                    "dry_run":value["sourceOptions"]["dry_run"].as_bool().unwrap_or(false)
                }))
                .unwrap(),
                context: CallerContext {
                    closed: if value["sourceOptions"]["allow_closed"] == true {
                        ClosedFestival::Ready
                    } else {
                        ClosedFestival::Fail
                    },
                    expected_camp: value["sourceOptions"]["expected_camp"]
                        .as_u64()
                        .map(|number| number as u32),
                },
                source: Some(value.clone()),
                ..Self::default()
            }
        }
    }
    struct Run {
        result: ResultSummary,
        calls: Vec<(u16, Value)>,
        complete_acks: Vec<Value>,
    }
    impl Run {
        fn commands(&self) -> Vec<u16> {
            self.calls.iter().map(|(command, _)| *command).collect()
        }
        fn writes(&self) -> Vec<u32> {
            self.calls
                .iter()
                .filter(|(command, _)| *command == 24812)
                .map(|(_, value)| value["id"].as_u64().unwrap() as u32)
                .collect()
        }
    }
    type DurableHook = Option<(bool, Box<dyn FnOnce()>)>;
    thread_local! {
        static PREPARE_BOUNDARY: std::cell::RefCell<DurableHook> =
            const { std::cell::RefCell::new(None) };
    }
    pub(super) fn prepare_boundary(attempt: bool) {
        PREPARE_BOUNDARY.with(|hook| {
            let selected = hook
                .borrow()
                .as_ref()
                .is_some_and(|(point, _)| *point == attempt);
            if !selected {
                return;
            }
            if let Some((_, hook)) = hook.borrow_mut().take() {
                hook();
            }
        });
    }

    #[tokio::test]
    async fn actual_attempted_transition_wait_rechecks_role_day_task_and_campaign() {
        let faults = [
            Fault::Role,
            Fault::NewDay,
            Fault::ExpiredTask,
            Fault::Camp,
            Fault::None,
        ];
        for (attempt, fault) in [false, true]
            .into_iter()
            .flat_map(|attempt| faults.into_iter().map(move |fault| (attempt, fault)))
        {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let journal = Journal::new(&path);
            journal
                .reserve(
                    &identity(),
                    FreeAction::Sign,
                    "schema",
                    i64::from(NOW),
                    &json!({"seed":true}),
                )
                .unwrap()
                .cancel_unsent()
                .unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (signal, mut boundary) = tokio::sync::oneshot::channel();
            let server_path = path.clone();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                stream.set_nodelay(true).unwrap();
                let codec = Codec::new(crate::PROTOCOL).unwrap();
                let mut preamble = vec![0; PREAMBLE.len()];
                stream.read_exact(&mut preamble).await.unwrap();
                assert_eq!(preamble, PREAMBLE);
                let mut tasks = fixture(24810);
                let mut catalog = fixture(16601);
                let mut time = NOW;
                let mut initial = true;
                let mut injected = false;
                let mut writes = vec![];
                let mut signature = None;
                loop {
                    let size = tokio::select! {
                        held = &mut boundary, if !injected => {
                            let (release, writer): (
                                std::sync::mpsc::Sender<()>,
                                std::thread::JoinHandle<()>,
                            ) = held.unwrap();
                            injected = true;
                            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                            let db = rusqlite::Connection::open(&server_path).unwrap();
                            let state: Option<String> = db.query_row(
                                "SELECT state FROM free_reward_receipts WHERE task='festival'",
                                [], |row| row.get(0),
                            ).optional().unwrap();
                            assert_eq!(state.as_deref(), attempt.then_some("reserved"),
                                "selected durable transition must still be blocked");
                            let mut push = match fault {
                                Fault::Role => {
                                    let mut role = contract()["nativeFixtures"]["role"].clone();
                                    role["rid"] = json!(8);
                                    frame(&codec, 10301, &role)
                                }
                                Fault::NewDay | Fault::ExpiredTask => {
                                    time = if fault == Fault::NewDay { NOW + 86400 } else {
                                        tasks["quest_list"][0]["end_time"].as_u64().unwrap() as u32
                                    };
                                    frame(&codec, 1199, &json!({"time":time}))
                                }
                                Fault::Camp => {
                                    catalog["holiday_list"][0]["camp_id"] = json!(80635);
                                    vec![]
                                }
                                Fault::None => vec![],
                                _ => unreachable!(),
                            };
                            push.extend(codec::frame(12741, &[]).unwrap());
                            stream.write_all(&push).await.unwrap();
                            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                            release.send(()).unwrap();
                            writer.join().unwrap();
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
                    let mut consumed = 0;
                    let values = codec::decode_fields(
                        &codec.schema.send[&command.to_string()],
                        &bytes[2..],
                        &mut consumed,
                        0,
                    )
                    .unwrap();
                    assert_eq!(consumed, bytes.len() - 2);
                    if command == 1197 {
                        assert!(signature.replace(values).is_none());
                        continue;
                    }
                    if crate::transport::needs_signature(command) {
                        assert!(signature.take().is_some());
                    } else {
                        assert!(signature.is_none());
                    }
                    let mut push = vec![];
                    let reply = match command {
                        1199 => {
                            if initial {
                                push.extend(frame(
                                    &codec,
                                    10301,
                                    &contract()["nativeFixtures"]["role"],
                                ));
                                initial = false;
                            }
                            json!({"time":time})
                        }
                        16601 => catalog.clone(),
                        24810 => tasks.clone(),
                        24812 => {
                            writes.push(values["id"].as_u64().unwrap());
                            assert_eq!(receipt_counts(&server_path).1, 1);
                            for task in tasks["quest_list"].as_array_mut().unwrap() {
                                if task["id"] == values["id"] {
                                    task["finish"] = json!(2);
                                }
                            }
                            json!({"code":1,"msg":"","id":values["id"]})
                        }
                        _ => panic!("unexpected request {command}"),
                    };
                    push.extend(frame(&codec, command, &reply));
                    for chunk in push.chunks(17) {
                        if stream.write_all(chunk).await.is_err() {
                            return writes;
                        }
                    }
                }
                writes
            });
            let cancel = CancellationToken::new();
            let session = Arc::new(
                Session::connect(
                    address,
                    Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                    &cancel,
                )
                .await
                .unwrap(),
            );
            let engine_session = session.clone();
            let engine_path = path.clone();
            let result = tokio::task::spawn_blocking(move || {
                PREPARE_BOUNDARY.with(|hook| {
                    *hook.borrow_mut() = Some((
                        attempt,
                        Box::new(move || {
                            let (held_tx, held_rx) = std::sync::mpsc::channel();
                            let (release_tx, release_rx) = std::sync::mpsc::channel();
                            let writer = std::thread::spawn(move || {
                                let db = rusqlite::Connection::open(engine_path).unwrap();
                                db.execute_batch("BEGIN IMMEDIATE").unwrap();
                                held_tx.send(()).unwrap();
                                release_rx.recv().unwrap();
                                db.execute_batch("COMMIT").unwrap();
                            });
                            held_rx.recv().unwrap();
                            signal.send((release_tx, writer)).unwrap();
                        }),
                    ));
                });
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(async {
                        Engine::new(&engine_session, &journal, &identity(), &cancel)
                            .unwrap()
                            .festival(Options::default(), &role())
                            .await
                    })
            })
            .await
            .unwrap();
            session.close().await;
            let writes = server.await.unwrap();
            let db = rusqlite::Connection::open(path).unwrap();
            let state: String = db
                .query_row(
                    "SELECT state FROM free_reward_receipts WHERE task='festival'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            if fault == Fault::None {
                assert_eq!(result.done, 1, "{}", result.detail);
                assert_eq!(writes, vec![13890]);
                assert_eq!(state, "confirmed");
            } else {
                assert_eq!(result.kind, Kind::Failed, "{fault:?}:{}", result.detail);
                assert!(writes.is_empty(), "{fault:?}:{writes:?}");
                assert_eq!(state, "not_sent", "{fault:?}");
            }
        }
    }

    async fn run(scenario: Scenario, path: &Path) -> Run {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let calls = Arc::new(Mutex::new(vec![]));
        let seen = calls.clone();
        let complete_acks = Arc::new(Mutex::new(vec![]));
        let server_acks = complete_acks.clone();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server_scenario = scenario.clone();
        let server_path = path.to_path_buf();
        let server = tokio::spawn(async move {
            let scenario = server_scenario;
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let mut preamble = vec![0; PREAMBLE.len()];
            if stream.read_exact(&mut preamble).await.is_err() {
                return;
            }
            assert_eq!(preamble, PREAMBLE);
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut catalog = scenario.catalog;
            let mut tasks = scenario.tasks;
            let mut counts = BTreeMap::<u16, usize>::new();
            let mut writes = vec![];
            let mut signature = None;
            let mut signature_index = 0u32;
            let anchor = std::time::Instant::now();
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                if stream.read_exact(&mut bytes).await.is_err() {
                    break;
                }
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
                    assert_eq!(index, signature_index + 1);
                    signature_index = index;
                    assert!(signature.replace(values).is_none());
                    continue;
                }
                if crate::transport::needs_signature(command) {
                    let signed = signature.take().expect("festival request must be signed");
                    assert_eq!(
                        signed,
                        crate::transport::signing_fields(
                            command,
                            signed["idx"].as_u64().unwrap() as u32,
                            signed["time"].as_u64().unwrap() as u32
                        )
                    );
                } else {
                    assert!(signature.is_none(), "native16601 has no signing prefix");
                }
                assert!([1199, 16601, 24810, 24812].contains(&command));
                seen.lock().unwrap().push((command, values.clone()));
                let count = counts.entry(command).or_default();
                *count += 1;
                let fault = if command == scenario.at && *count == scenario.occurrence {
                    scenario.fault
                } else {
                    Fault::None
                };
                let mut pushes = vec![];
                if command == 1199 {
                    if scenario.initial_role != InitialRole::Missing {
                        let mut role = contract()["nativeFixtures"]["role"].clone();
                        if scenario.initial_role == InitialRole::Wrong {
                            role["rid"] = json!(8);
                        }
                        pushes.extend(frame(&codec, 10301, &role));
                        if [InitialRole::Tail, InitialRole::Truncated]
                            .contains(&scenario.initial_role)
                        {
                            let mut body =
                                codec::encode_fields(&codec.schema.recv["10301"], &role, 0)
                                    .unwrap();
                            if scenario.initial_role == InitialRole::Tail {
                                body.push(99);
                            } else {
                                body.pop();
                            }
                            pushes.extend(codec::frame(10301, &body).unwrap());
                            for _ in 0..140 {
                                pushes.extend(codec::frame(12741, &[]).unwrap());
                            }
                        }
                    }
                    if let Some(code) = scenario.stale_ack {
                        let mut ack = fixture(24812);
                        ack["code"] = json!(code);
                        pushes.extend(frame(&codec, 24812, &ack));
                    }
                }
                if command == 24812 {
                    assert_eq!(
                        receipt_counts(&server_path).1,
                        1,
                        "attempt must be durable before wire"
                    );
                    assert_eq!(values.as_object().unwrap().len(), 1);
                    writes.push(values["id"].as_u64().unwrap() as u32);
                } else {
                    assert_eq!(values, json!({}));
                }
                if [Fault::Eof, Fault::Cancel].contains(&fault) {
                    if fault == Fault::Cancel {
                        server_cancel.cancel();
                    }
                    break;
                }
                if fault == Fault::Timeout {
                    continue;
                }
                let mut reply = match command {
                    1199 => json!({"time":scenario.server_now
                        + u32::try_from(anchor.elapsed().as_secs()).unwrap()}),
                    16601 => catalog.clone(),
                    24810 => tasks.clone(),
                    24812 => {
                        let mut ack = json!({"code":1,"msg":"","id":values["id"]});
                        let mut post = vec![];
                        if let Some(source) = &scenario.source {
                            let rows = source["transcript"].as_array().unwrap();
                            let position = rows
                                .iter()
                                .enumerate()
                                .filter(|(_, row)| row["command"] == 24812)
                                .nth(writes.len() - 1)
                                .map(|(index, _)| index)
                                .expect("native run must not extend the original initial plan");
                            assert_eq!(rows[position]["values"], values);
                            ack = rows[position]["reply"].clone();
                            if ack.is_null() {
                                break;
                            }
                            post = rows[position + 1..]
                                .iter()
                                .take_while(|row| row["command"] != 24812)
                                .cloned()
                                .collect();
                        }
                        if !scenario.reject_ack
                            && ack["code"] != 0
                            && ![Fault::Reject, Fault::NoProgress].contains(&fault)
                        {
                            for row in tasks["quest_list"].as_array_mut().unwrap() {
                                if row["id"] == values["id"] {
                                    row["finish"] = json!(2);
                                }
                            }
                        }
                        for row in post {
                            if row["command"] == 16601 {
                                catalog = fill_fields(&codec.schema.recv["16601"], &row["reply"]);
                            } else if row["command"] == 24810 {
                                tasks = adapt_tasks(row["reply"].clone());
                            }
                        }
                        ack
                    }
                    _ => unreachable!(),
                };
                match fault {
                    Fault::Reject => reply["code"] = json!(0),
                    Fault::Code2 => reply["code"] = json!(2),
                    Fault::Code255 => reply["code"] = json!(255),
                    Fault::WrongId => reply["id"] = json!(99),
                    Fault::Removed => {
                        tasks["quest_list"]
                            .as_array_mut()
                            .unwrap()
                            .retain(|row| row["id"] != values["id"]);
                    }
                    Fault::DeadlineReset | Fault::ExpiredTask => {
                        for row in tasks["quest_list"].as_array_mut().unwrap() {
                            if row["id"] == values["id"] {
                                row["end_time"] = json!(if fault == Fault::ExpiredTask {
                                    NOW
                                } else {
                                    NOW + 1900
                                });
                            }
                        }
                    }
                    Fault::Camp
                    | Fault::Title
                    | Fault::Lifetime
                    | Fault::ExpiredActivity
                    | Fault::CatalogRemoved
                    | Fault::Countdown => {
                        match fault {
                            Fault::Camp => catalog["holiday_list"][0]["camp_id"] = json!(80635),
                            Fault::Title => catalog["holiday_list"][0]["title"] = json!("Other"),
                            Fault::Lifetime => {
                                let remain =
                                    catalog["holiday_list"][0]["remain_sec"].as_u64().unwrap();
                                catalog["holiday_list"][0]["remain_sec"] = json!(remain + 1);
                            }
                            Fault::ExpiredActivity => {
                                catalog["holiday_list"][0]["remain_sec"] = json!(0)
                            }
                            Fault::CatalogRemoved => catalog["holiday_list"] = json!([]),
                            Fault::Countdown => {
                                let remain =
                                    catalog["holiday_list"][0]["remain_sec"].as_u64().unwrap();
                                catalog["holiday_list"][0]["remain_sec"] = json!(remain - 1);
                            }
                            _ => unreachable!(),
                        }
                        if command == 16601 {
                            reply = catalog.clone();
                        }
                    }
                    Fault::CampHeader => {
                        tasks["camp_id"] = json!(80635);
                        if command == 24810 {
                            reply = tasks.clone();
                        }
                    }
                    Fault::PriorRegression => tasks["quest_list"][0]["finish"] = json!(1),
                    Fault::NewReady => tasks["quest_list"][1]["finish"] = json!(1),
                    Fault::UnrelatedProgress => {
                        tasks["quest_list"][1]["progress"][0]["value"] = json!(99)
                    }
                    Fault::Role
                    | Fault::Server
                    | Fault::Name
                    | Fault::RoleTail
                    | Fault::RoleTruncated => {
                        let mut role = contract()["nativeFixtures"]["role"].clone();
                        match fault {
                            Fault::Role => role["rid"] = json!(8),
                            Fault::Server => role["srv_id"] = json!("ns_301"),
                            Fault::Name => role["name"] = json!("Other"),
                            _ => {}
                        }
                        let mut body =
                            codec::encode_fields(&codec.schema.recv["10301"], &role, 0).unwrap();
                        if fault == Fault::RoleTail {
                            body.push(99);
                        }
                        if fault == Fault::RoleTruncated {
                            body.pop();
                        }
                        pushes.extend(codec::frame(10301, &body).unwrap());
                    }
                    Fault::NewDay | Fault::ClockBack => pushes.extend(frame(
                        &codec,
                        1199,
                        &json!({"time":if fault==Fault::NewDay {NOW+86400}else{NOW-100}}),
                    )),
                    Fault::Epoch => pushes.extend(frame(&codec, 16607, &json!({"type":0}))),
                    _ => {}
                }
                if scenario.reject_ack && command == 24812 && *count == scenario.occurrence {
                    reply["code"] = json!(0);
                }
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &reply, 0)
                        .unwrap();
                if fault == Fault::Tail {
                    body.push(99);
                }
                if fault == Fault::Truncated {
                    body.pop();
                }
                pushes.extend(codec::frame(command, &body).unwrap());
                let mut complete = true;
                for chunk in pushes.chunks(17) {
                    if stream.write_all(chunk).await.is_err() {
                        complete = false;
                        break;
                    }
                    tokio::task::yield_now().await;
                }
                if !complete {
                    break;
                }
                if command == 24812 {
                    server_acks.lock().unwrap().push(reply);
                }
                if fault == Fault::CancelAfterAck {
                    server_cancel.cancel();
                }
            }
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        if scenario.cancel_before {
            cancel.cancel();
        }
        let journal = Journal::new(path);
        let identity = identity();
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        let result = if scenario.wrong_nonce {
            let mut scope = Scope {
                started: NOW.into(),
                nonce: SessionNonce::generate(),
                role_sequence: 0,
                epoch: session.activity_epoch(),
                event: None,
                deadline: None,
                wire_deadline: None,
            };
            let cause = engine
                .festival_scope(&mut scope, &role(), None)
                .await
                .unwrap_err();
            ResultSummary::failure("festival", cause)
        } else {
            engine
                .festival_run(scenario.options, &role(), scenario.context)
                .await
        };
        session.close().await;
        server.await.unwrap();
        let calls = calls.lock().unwrap().clone();
        let complete_acks = complete_acks.lock().unwrap().clone();
        Run {
            result,
            calls,
            complete_acks,
        }
    }

    #[test]
    fn exact_saved_settings_keep_default60_and_the_full_u16_budget() {
        assert_eq!(Options::default().maximum(), 60);
        for maximum in [0, 1, 60, 200] {
            for dry in [false, true] {
                let options =
                    Options::from_saved(&json!({"max_claim":maximum,"dry_run":dry})).unwrap();
                assert_eq!(options.maximum(), maximum);
                assert_eq!(options.enabled(), maximum > 0);
                assert_eq!(options.dry(), dry);
                assert_eq!(options.preview(), dry || maximum == 0);
            }
        }
        for value in [
            Value::Null,
            json!([]),
            json!({}),
            json!({"max_claim":true,"dry_run":false}),
            json!({"max_claim":-1,"dry_run":false}),
            json!({"max_claim":201,"dry_run":false}),
            json!({"max_claim":65536,"dry_run":false}),
            json!({"max_claim":"60","dry_run":false}),
            json!({"max_claim":60,"dry_run":0}),
            json!({"max_claim":60,"dry_run":null}),
            json!({"max_claim":60,"dry_run":false,"allow_closed":true}),
            json!({"max_claim":60,"dry_run":false,"expected_camp":80638}),
        ] {
            assert!(Options::from_saved(&value).is_err(), "{value}");
        }
    }

    #[test]
    fn complete_current_config_and_private_target_preserve_native_identity() {
        let config = config().unwrap();
        assert_eq!(config.rows.len(), 5949);
        assert_eq!(config.camps.len(), 163);
        let row = configured(80638, 13890).unwrap();
        assert_eq!(row.desc, "每日登錄游戲");
        assert_eq!(row.award, vec![[3, 50], [714703, 200]]);
        assert_eq!(config.rows.values().filter(|row| row.s_id == 0).count(), 2);
        assert_eq!(configured(80209, 9121).unwrap().s_id, 9);
        assert_eq!(configured(80209, 9121).unwrap().award, vec![[3, 180]]);
        assert!(configured(80638, 13790).is_err());
        let target: Target =
            serde_json::from_value(json!({"camp":80638,"id":13890,"task_end":0})).unwrap();
        assert_eq!(target.values().unwrap(), json!({"id":13890}));
        assert!(target.cycle().ends_with("-end-0"));
        for value in [
            json!({"camp":0,"id":13890,"task_end":0}),
            json!({"camp":80638,"id":13790,"task_end":0}),
            json!({"camp":80638,"id":13890,"task_end":true}),
            json!({"camp":80638,"id":13890,"task_end":0,"command":24812}),
            json!({"camp":80638,"id":13890}),
        ] {
            assert!(serde_json::from_value::<Target>(value).is_err());
        }
        assert_eq!(FreeAction::FestivalQuest(target).command(), 24812);
    }

    #[test]
    fn original_python_transcripts_remain_original_and_codec_equivalent() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let cases = contract()["originalPythonBaselines"].as_array().unwrap();
        assert_eq!(cases.len(), 25);
        for case in cases {
            assert_eq!(case["sourceServerTime"], 100);
            for row in case["transcript"].as_array().unwrap() {
                let command = row["command"].as_u64().unwrap() as u16;
                assert!([16601, 24810, 24812].contains(&command));
                assert_eq!(
                    hex::encode(codec.encode(command, &row["values"]).unwrap()),
                    row["requestHex"]
                );
                if !row["reply"].is_null() {
                    let normalized =
                        fill_fields(&codec.schema.recv[&command.to_string()], &row["reply"]);
                    let bytes = codec::encode_fields(
                        &codec.schema.recv[&command.to_string()],
                        &normalized,
                        0,
                    )
                    .unwrap();
                    assert_eq!(hex::encode(&bytes), row["replyHex"]);
                    assert_eq!(codec.decode(command, &bytes).unwrap().data, normalized);
                }
            }
        }
        let prior = cases
            .iter()
            .find(|case| case["name"] == "prior-regression")
            .unwrap();
        assert_eq!(prior["pythonResult"]["done"], 2);
    }

    #[tokio::test]
    async fn all_original_synthetic_runs_replay_through_native_signed_fragmented_tcp() {
        let folder = tempfile::tempdir().unwrap();
        for source in contract()["originalPythonBaselines"].as_array().unwrap() {
            let name = source["name"].as_str().unwrap();
            let path = folder.path().join(format!("{name}.sqlite3"));
            let outcome = run(Scenario::source(source), &path).await;
            if name == "prior-regression" {
                assert_eq!(outcome.result.kind, Kind::Failed);
                assert_eq!(outcome.result.done, 1);
                assert_eq!(receipt_counts(&path), (1, 1, 0));
            } else {
                assert_eq!(
                    outcome.result.kind != Kind::Failed,
                    source["pythonResult"]["ok"].as_bool().unwrap(),
                    "{name}: {}",
                    outcome.result.detail
                );
                assert_eq!(
                    outcome.result.done as u64,
                    source["pythonResult"]["done"].as_u64().unwrap(),
                    "{name}"
                );
            }
            if name.starts_with("closed-") {
                assert!(!outcome.commands().contains(&24810));
            }
        }
    }

    #[tokio::test]
    async fn exact_claim_proof_keeps_full_task_config_without_inventing_wallet_credit() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("normal.sqlite3");
        let outcome = run(Scenario::default(), &path).await;
        assert_eq!(
            outcome.result.kind,
            Kind::Completed,
            "{}",
            outcome.result.detail
        );
        assert_eq!(outcome.result.done, 1);
        assert_eq!(outcome.result.remaining_rewards, 0);
        assert_eq!(outcome.writes(), vec![13890]);
        assert_eq!(receipt_counts(&path), (1, 0, 0));
        let proofs = receipt_proofs(&path);
        assert_eq!(
            proofs[0]["configuration"]["award"],
            json!([[3, 50], [714703, 200]])
        );
        assert_eq!(
            proofs[0]["before"]["quests"]["13890"]["progress"][0]["id"],
            0
        );
        assert_eq!(proofs[0]["target"]["camp"], 80638);
        assert_eq!(outcome.result.evidence[0]["rewardDeliveryVerified"], false);
        assert!(outcome.result.observations[0]
            .detail
            .contains("每日登錄游戲"));
    }

    #[tokio::test]
    async fn festival_new_rotation_requires_matching_live_tasks_and_rechecks_claims() {
        let folder = tempfile::tempdir().unwrap();
        let mut scenario = Scenario::default();
        scenario.catalog["holiday_list"][0]["camp_id"] = json!(80668);
        scenario.catalog["holiday_list"][0]["title"] = json!("盛典活躍挑戰");
        scenario.tasks["camp_id"] = json!(80668);
        scenario.tasks["quest_list"][0]["id"] = json!(15123);
        let path = folder.path().join("rotation.sqlite3");
        let ok = run(scenario.clone(), &path).await;
        assert_eq!(ok.result.kind, Kind::Completed, "{}",ok.result.detail);
        assert_eq!(ok.writes(), [15123]);
        let proofs = receipt_proofs(&path);
        assert_eq!(proofs[0]["target"]["camp"], 80668);
        assert!(proofs[0]["configuration"].is_null());
        assert_eq!(ok.result.evidence[0]["rewardDeliveryVerified"], false);
        Journal::new(&path).ensure_clear(&identity(), "festival").unwrap();
        let mut mismatched = scenario.clone();
        mismatched.tasks["camp_id"] = json!(80667);
        let bad = run(mismatched, &folder.path().join("wrong.sqlite3")).await;
        assert_eq!(bad.result.kind, Kind::Failed);
        assert!(bad.writes().is_empty());
        scenario.fault = Fault::NoProgress;
        let path=folder.path().join("unchanged.sqlite3");
        let unconfirmed=run(scenario,&path).await;
        assert_eq!(unconfirmed.result.done,0);
        assert_eq!(unconfirmed.writes(),[15123]);
        assert!(Journal::new(&path).ensure_clear(&identity(),"festival").is_err());
    }

    #[test]
    fn exact_native_catalog_task_and_progress_schemas_reject_partial_or_coerced_data() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        assert!(catalog(&codec, &json!({"holiday_list":[]}))
            .unwrap()
            .is_none());
        for mode in 0..10 {
            let mut value = fixture(16601);
            match mode {
                0 => value["holiday_list"][0]["camp_id"] = json!(0),
                1 => value["holiday_list"][0]["camp_id"] = json!(999999),
                2 => value["holiday_list"][0]["panel_type"] = json!(16),
                3 => value["holiday_list"][0]["cli_type"] = json!(56),
                4 => value["holiday_list"][0]["title"] = json!(" "),
                5 => value["holiday_list"][0]["remain_sec"] = json!(0),
                6 => value["holiday_list"][0]["remain_sec"] = json!(true),
                7 => {
                    let row = value["holiday_list"][0].clone();
                    value["holiday_list"].as_array_mut().unwrap().push(row);
                }
                8 => {
                    value
                        .as_object_mut()
                        .unwrap()
                        .insert("_tail".into(), json!(1));
                }
                _ => {
                    value["holiday_list"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("time_str");
                }
            }
            assert!(catalog(&codec, &value).is_err(), "catalog mode{mode}");
        }
        assert!(
            quests(&codec, &json!({"camp_id":80638,"quest_list":[]}), 80638)
                .unwrap()
                .is_empty()
        );
        let mut zero = fixture(24810);
        zero["quest_list"][0]["progress"][0]["id"] = json!(0);
        assert!(quests(&codec, &zero, 80638).is_ok());
        zero["quest_list"][0]["progress"][0]["id"] = json!(65535);
        assert!(quests(&codec, &zero, 80638).is_ok());
        for mode in 0..15 {
            let mut value = fixture(24810);
            match mode {
                0 => value["camp_id"] = json!(80635),
                1 => value["quest_list"][0]["id"] = json!(0),
                2 => value["quest_list"][0]["id"] = json!(13790),
                3 => value["quest_list"][0]["finish"] = json!(4),
                4 => value["quest_list"][0]["finish"] = json!(true),
                5 => value["quest_list"][0]["end_time"] = json!(-1),
                6 => value["quest_list"][0]["finish_time"] = json!("1"),
                7 => value["quest_list"][0]["progress"] = Value::Null,
                8 => {
                    let row = value["quest_list"][0]["progress"][0].clone();
                    value["quest_list"][0]["progress"]
                        .as_array_mut()
                        .unwrap()
                        .push(row);
                }
                9 => value["quest_list"][0]["progress"][0]["id"] = json!(65536),
                10 => value["quest_list"][0]["progress"][0]["finish"] = json!(4),
                11 => {
                    value["quest_list"][0]["progress"][0]["value"] = json!(u64::from(u32::MAX) + 1)
                }
                12 => value["quest_list"][0]["progress"][0]["target"] = json!(true),
                13 => {
                    let row = value["quest_list"][0].clone();
                    value["quest_list"].as_array_mut().unwrap().push(row);
                }
                _ => {
                    value["quest_list"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("end_time");
                }
            }
            assert!(quests(&codec, &value, 80638).is_err(), "task mode{mode}");
        }
    }

    #[tokio::test]
    async fn known_closed_empty_tasks_and_invalid_catalog_are_distinct_without_fallback_queries() {
        let folder = tempfile::tempdir().unwrap();
        for mode in 0..13 {
            let mut scenario = Scenario::default();
            match mode {
                0 | 1 => scenario.catalog["holiday_list"] = json!([]),
                2 => scenario.tasks["quest_list"] = json!([]),
                3 => scenario.catalog["holiday_list"][0]["camp_id"] = json!(999999),
                4 => scenario.catalog["holiday_list"][0]["panel_type"] = json!(16),
                5 => scenario.catalog["holiday_list"][0]["cli_type"] = json!(56),
                6 => scenario.catalog["holiday_list"][0]["title"] = json!(""),
                7 => scenario.catalog["holiday_list"][0]["remain_sec"] = json!(0),
                8 => {
                    let row = scenario.catalog["holiday_list"][0].clone();
                    scenario.catalog["holiday_list"]
                        .as_array_mut()
                        .unwrap()
                        .push(row);
                }
                9 => {
                    scenario.at = 16601;
                    scenario.fault = Fault::Tail;
                }
                10 => {
                    scenario.at = 16601;
                    scenario.fault = Fault::Truncated;
                }
                11 => {
                    scenario.at = 16601;
                    scenario.fault = Fault::Eof;
                }
                _ => scenario.tasks["quest_list"][0]["id"] = json!(13790),
            }
            if mode == 1 {
                scenario.context.closed = ClosedFestival::Ready;
            }
            let path = folder.path().join(format!("catalog-{mode}.sqlite3"));
            let outcome = run(scenario, &path).await;
            assert!(outcome.writes().is_empty(), "mode{mode}");
            assert_eq!(
                outcome.result.kind == Kind::Failed,
                mode != 1 && mode != 2,
                "mode{mode}: {}",
                outcome.result.detail
            );
            if mode != 2 && mode != 12 {
                assert!(!outcome.commands().contains(&24810), "mode{mode}");
            }
            assert!(!path.exists(), "no reserve for mode{mode}");
        }
    }

    #[tokio::test]
    async fn unfinished_claimed_over_expired_and_zero_limit_never_send() {
        let folder = tempfile::tempdir().unwrap();
        for mode in 0..7 {
            let mut scenario = Scenario::default();
            match mode {
                0 => scenario.tasks["quest_list"][0]["finish"] = json!(0),
                1 => scenario.tasks["quest_list"][0]["finish"] = json!(2),
                2 => scenario.tasks["quest_list"][0]["finish"] = json!(3),
                3 => scenario.tasks["quest_list"][0]["end_time"] = json!(NOW),
                4 => scenario.options.maximum = 0,
                5 => scenario.options.dry = true,
                _ => {
                    scenario.tasks["quest_list"][0]["finish"] = json!(0);
                    scenario.tasks["quest_list"][0]["progress"][0]["value"] = json!(999);
                }
            }
            let path = folder.path().join(format!("no-write-{mode}.sqlite3"));
            let outcome = run(scenario, &path).await;
            assert!(outcome.writes().is_empty());
            assert_ne!(
                outcome.result.kind,
                Kind::Failed,
                "{}",
                outcome.result.detail
            );
            assert_eq!(
                outcome.result.remaining_rewards,
                usize::from([4, 5].contains(&mode))
            );
            assert!(!path.exists());
        }
        for deadline in [0, NOW + 1800] {
            let mut scenario = Scenario::default();
            scenario.tasks["quest_list"][0]["end_time"] = json!(deadline);
            scenario.tasks["quest_list"][0]["finish_time"] = json!(NOW + 10000);
            let outcome = run(
                scenario,
                &folder.path().join(format!("time-{deadline}.sqlite3")),
            )
            .await;
            assert_eq!(
                outcome.result.done, 1,
                "finish_time is not an expiry: {}",
                outcome.result.detail
            );
        }
    }

    #[tokio::test]
    async fn initial_plan_limits_leave_new_arrivals_pending_and_allow_unrelated_progress_countdown()
    {
        let folder = tempfile::tempdir().unwrap();
        let mut limited = Scenario::default();
        limited.tasks["quest_list"][1]["finish"] = json!(1);
        limited.options.maximum = 1;
        let outcome = run(limited, &folder.path().join("limit.sqlite3")).await;
        assert_eq!(outcome.writes(), vec![13890]);
        assert_eq!(outcome.result.done, 1);
        assert_eq!(outcome.result.remaining_rewards, 1);
        assert_eq!(outcome.result.kind, Kind::Pending);
        for fault in [Fault::NewReady, Fault::UnrelatedProgress, Fault::Countdown] {
            let scenario = Scenario {
                fault,
                ..Scenario::default()
            };
            let outcome = run(scenario, &folder.path().join(format!("{fault:?}.sqlite3"))).await;
            assert_eq!(outcome.writes(), vec![13890]);
            assert_eq!(
                outcome.result.done, 1,
                "{fault:?}: {}",
                outcome.result.detail
            );
            assert_eq!(
                outcome.result.remaining_rewards,
                usize::from(fault == Fault::NewReady)
            );
        }
    }

    #[tokio::test]
    async fn default60_and_max200_are_not_silently_capped_at_generic50() {
        let folder = tempfile::tempdir().unwrap();
        let rows: Vec<_> = config()
            .unwrap()
            .rows
            .values()
            .filter(|row| row.camp_id == 46017)
            .map(|row| {
                let mut task = fixture(24810)["quest_list"][0].clone();
                task["id"] = json!(row.id);
                task
            })
            .collect();
        assert_eq!(rows.len(), 229);
        for maximum in [60, 200] {
            let mut scenario = Scenario::default();
            scenario.options.maximum = maximum;
            scenario.catalog["holiday_list"][0]["camp_id"] = json!(46017);
            scenario.tasks = json!({"camp_id":46017,"quest_list":rows});
            let path = folder.path().join(format!("budget-{maximum}.sqlite3"));
            let outcome = run(scenario, &path).await;
            assert_eq!(
                outcome.result.done,
                usize::from(maximum),
                "{}",
                outcome.result.detail
            );
            assert_eq!(outcome.writes().len(), usize::from(maximum));
            assert!(outcome.writes().windows(2).all(|pair| pair[0] < pair[1]));
            assert_eq!(outcome.result.remaining_rewards, 229 - usize::from(maximum));
            assert_eq!(outcome.result.kind, Kind::Pending);
            assert_eq!(receipt_counts(&path), (usize::from(maximum), 0, 0));
        }
    }

    #[tokio::test]
    async fn malformed_unknown_or_unproved_mutation_results_stay_attempted_without_retry() {
        let folder = tempfile::tempdir().unwrap();
        for fault in [
            Fault::Eof,
            Fault::Timeout,
            Fault::Cancel,
            Fault::CancelAfterAck,
            Fault::Tail,
            Fault::Truncated,
            Fault::Code2,
            Fault::Code255,
            Fault::WrongId,
            Fault::NoProgress,
            Fault::Removed,
            Fault::DeadlineReset,
            Fault::Camp,
            Fault::CampHeader,
            Fault::Title,
            Fault::Lifetime,
            Fault::ExpiredActivity,
            Fault::ExpiredTask,
            Fault::CatalogRemoved,
        ] {
            let path = folder.path().join(format!("{fault:?}.sqlite3"));
            let outcome = run(
                Scenario {
                    fault,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(outcome.result.kind, Kind::Failed, "{fault:?}");
            assert_eq!(outcome.result.done, 0, "{fault:?}");
            assert_eq!(outcome.writes(), vec![13890], "{fault:?}");
            assert_eq!(outcome.result.remaining_rewards, 1, "{fault:?}");
            assert_eq!(receipt_counts(&path), (0, 1, 0), "{fault:?}");
        }
    }

    #[tokio::test]
    async fn matching_code0_rejects_only_with_same_role_day_catalog_task_and_epoch_context() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("matched.sqlite3");
        let outcome = run(
            Scenario {
                fault: Fault::Reject,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(outcome.writes(), vec![13890]);
        assert_eq!(receipt_counts(&path), (0, 0, 1));
        assert_eq!(outcome.result.kind, Kind::Failed);
        assert!(
            outcome
                .commands()
                .iter()
                .filter(|command| **command == 16601)
                .count()
                >= 3
        );
        for fault in [
            Fault::Role,
            Fault::Server,
            Fault::Name,
            Fault::RoleTail,
            Fault::RoleTruncated,
            Fault::NewDay,
            Fault::ClockBack,
            Fault::Epoch,
            Fault::CancelAfterAck,
            Fault::Camp,
            Fault::Title,
            Fault::Lifetime,
            Fault::ExpiredActivity,
            Fault::ExpiredTask,
            Fault::CatalogRemoved,
            Fault::DeadlineReset,
        ] {
            let path = folder.path().join(format!("code0-{fault:?}.sqlite3"));
            let outcome = run(
                Scenario {
                    fault,
                    reject_ack: true,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(outcome.writes(), vec![13890], "{fault:?}");
            assert_eq!(
                outcome.complete_acks.len(),
                1,
                "complete ACK sent: {fault:?}"
            );
            assert_eq!(
                outcome.complete_acks[0],
                json!({"code":0,"msg":"","id":13890})
            );
            assert_eq!(outcome.result.kind, Kind::Failed, "{fault:?}");
            assert_eq!(outcome.result.done, 0, "{fault:?}");
            assert_eq!(receipt_counts(&path), (0, 1, 0), "{fault:?}");
        }
    }

    #[tokio::test]
    async fn current_role_identity_and_preflight_changes_stop_before_reservation_or_write() {
        let folder = tempfile::tempdir().unwrap();
        for initial_role in [
            InitialRole::Missing,
            InitialRole::Wrong,
            InitialRole::Tail,
            InitialRole::Truncated,
        ] {
            let path = folder
                .path()
                .join(format!("initial-{initial_role:?}.sqlite3"));
            let outcome = run(
                Scenario {
                    initial_role,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert!(outcome.writes().is_empty());
            assert!(!outcome.commands().contains(&16601));
            assert!(!path.exists());
        }
        for (at, fault) in [
            (16601, Fault::Role),
            (16601, Fault::Server),
            (16601, Fault::Name),
            (16601, Fault::NewDay),
            (16601, Fault::ClockBack),
            (16601, Fault::Epoch),
            (16601, Fault::Camp),
            (16601, Fault::Title),
            (16601, Fault::Lifetime),
            (16601, Fault::ExpiredActivity),
            (16601, Fault::CatalogRemoved),
            (24810, Fault::CampHeader),
        ] {
            let path = folder.path().join(format!("pre-{at}-{fault:?}.sqlite3"));
            let outcome = run(
                Scenario {
                    at,
                    fault,
                    occurrence: 2,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(outcome.result.kind, Kind::Failed, "{at}/{fault:?}");
            assert!(outcome.writes().is_empty(), "{at}/{fault:?}");
            assert!(!path.exists(), "{at}/{fault:?}");
        }
        for mode in 0..2 {
            let path = folder.path().join(format!("early-{mode}.sqlite3"));
            let scenario = Scenario {
                cancel_before: mode == 0,
                wrong_nonce: mode == 1,
                ..Scenario::default()
            };
            let outcome = run(scenario, &path).await;
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert!(outcome.calls.is_empty());
            assert!(!path.exists());
        }
    }

    #[tokio::test]
    async fn partial_confirmed_counts_survive_unknowns_and_prior_confirmed_rows_cannot_regress() {
        let folder = tempfile::tempdir().unwrap();
        for fault in [
            Fault::Eof,
            Fault::NoProgress,
            Fault::PriorRegression,
            Fault::Role,
            Fault::NewDay,
        ] {
            let path = folder.path().join(format!("partial-{fault:?}.sqlite3"));
            let mut scenario = Scenario {
                fault,
                occurrence: 2,
                ..Scenario::default()
            };
            scenario.tasks["quest_list"][1]["finish"] = json!(1);
            let outcome = run(scenario, &path).await;
            assert_eq!(outcome.writes(), vec![13890, 13891]);
            assert_eq!(
                outcome.result.done, 1,
                "{fault:?}: {}",
                outcome.result.detail
            );
            assert_eq!(outcome.result.remaining_rewards, 1);
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert_eq!(receipt_counts(&path), (1, 1, 0));
        }
    }

    #[tokio::test]
    async fn unknowns_persist_across_restart_and_new_day_before_any_game_query() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("restart.sqlite3");
        let first = run(
            Scenario {
                fault: Fault::NoProgress,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(first.writes(), vec![13890]);
        let original = receipt_proofs(&path);
        for server_now in [NOW, NOW + 86400] {
            let outcome = run(
                Scenario {
                    server_now,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert!(outcome.calls.is_empty());
            assert_eq!(receipt_counts(&path), (0, 1, 0));
            assert_eq!(receipt_proofs(&path), original);
        }
    }

    #[tokio::test]
    async fn stale_unsolicited_ack_never_rejects_or_confirms_a_later_claim() {
        let folder = tempfile::tempdir().unwrap();
        let outcome = run(
            Scenario {
                stale_ack: Some(0),
                ..Scenario::default()
            },
            &folder.path().join("stale-zero.sqlite3"),
        )
        .await;
        assert_eq!(outcome.result.done, 1, "{}", outcome.result.detail);
        let path = folder.path().join("stale-one.sqlite3");
        let outcome = run(
            Scenario {
                stale_ack: Some(1),
                fault: Fault::Eof,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(outcome.writes(), vec![13890]);
        assert_eq!(outcome.result.done, 0);
        assert_eq!(outcome.result.kind, Kind::Failed);
        assert_eq!(receipt_counts(&path), (0, 1, 0));
    }
}
