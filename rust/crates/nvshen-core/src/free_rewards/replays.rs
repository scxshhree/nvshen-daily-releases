//! Native replay likes and explicit collection; playback and deletion have no route here.
use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    codec::{Codec, Field},
    login::gateway::Role,
    receipts::FreeAction,
    run_scope::Constraints,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const DAILY_LIKES: u8 = 3;
const COLLECTION_LIMIT: usize = 30;
const PAGE_SIZE: u32 = 30;
const MAX_PAGES: u32 = 3;

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub dry: bool,
    pub like: bool,
    pub collect: bool,
    pub maximum: u8,
}
impl Options {
    pub fn from_saved(value: &Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("錄像館设置必须为对象")?;
        if object.len() != 4
            || object
                .keys()
                .any(|key| !["like", "collect", "max_like", "dry_run"].contains(&key.as_str()))
        {
            return Err("錄像館已保存设置字段不完整".into());
        }
        let boolean = |key: &str| value[key].as_bool().ok_or("錄像館开关必须为明确的布尔值");
        Ok(Self {
            dry: boolean("dry_run")?,
            like: boolean("like")?,
            collect: boolean("collect")?,
            maximum: value["max_like"]
                .as_u64()
                .filter(|n| *n <= 20)
                .ok_or("錄像館本轮点赞上限必须为0至20")? as u8,
        })
    }
    pub fn enabled(self) -> bool {
        self.collect || self.like && self.maximum > 0
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: u32,
    pub srv_id: String,
    pub combat_type: u8,
}
impl Target {
    pub(crate) fn valid(&self) -> bool {
        self.id > 0
            && self.combat_type > 0
            && !self.srv_id.trim().is_empty()
            && self.srv_id.len() <= 256
            && !self.srv_id.chars().any(char::is_control)
    }
}

#[derive(Clone, Copy)]
enum Read {
    Daily,
    Hall(u32),
    Collections,
}
impl Read {
    fn command(self) -> u16 {
        match self {
            Self::Daily => 19906,
            Self::Hall(_) => 19902,
            Self::Collections => 19901,
        }
    }
    fn values(self) -> Value {
        match self {
            Self::Daily => json!({}),
            Self::Hall(start) => json!({"type":1,"cond_type":0,"start":start,"num":PAGE_SIZE}),
            Self::Collections => json!({"type":99}),
        }
    }
}

fn fields_valid(fields: &[Field], value: &Value, depth: usize) -> Result<(), String> {
    let object = value.as_object().ok_or("錄像館回包对象缺失")?;
    if depth > 32
        || object.len() != fields.len()
        || fields.iter().any(|field| !object.contains_key(&field.name))
    {
        return Err("錄像館回包字段缺失或含未知字段".into());
    }
    for field in fields {
        let value = &object[&field.name];
        let valid = match field.kind.as_str() {
            "uint8" => value.as_u64().is_some_and(|n| n <= u8::MAX.into()),
            "uint16" => value.as_u64().is_some_and(|n| n <= u16::MAX.into()),
            "uint32" => value.as_u64().is_some_and(|n| n <= u32::MAX.into()),
            "int8" => value.as_i64().is_some_and(|n| i8::try_from(n).is_ok()),
            "string" => value.as_str().is_some_and(|text| text.len() <= 65535),
            "array" => {
                if let Some(rows) = value.as_array().filter(|rows| rows.len() <= 65535) {
                    for row in rows {
                        fields_valid(&field.fields, row, depth + 1)?;
                    }
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if !valid {
            return Err(format!("錄像館字段 {} 的类型或范围无效", field.name));
        }
    }
    Ok(())
}
fn validate(codec: &Codec, command: u16, value: &Value) -> Result<(), String> {
    if ![19901, 19902, 19903, 19904, 19906].contains(&command) {
        return Err("不是錄像館已接入的查询或互动".into());
    }
    let fields = codec
        .schema
        .recv
        .get(&command.to_string())
        .filter(|fields| !fields.is_empty())
        .ok_or("錄像館协议字段表缺失")?;
    fields_valid(fields, value, 0)
}
fn number(value: &Value, key: &str) -> u32 {
    value[key].as_u64().expect("validated replay number") as u32
}
fn daily_count(codec: &Codec, value: &Value) -> Result<u8, String> {
    validate(codec, 19906, value)?;
    let used = number(value, "like");
    if used > DAILY_LIKES.into() {
        return Err("錄像館今日点赞数超过原生每日上限".into());
    }
    Ok(used as u8)
}

#[derive(Clone)]
struct Row {
    target: Target,
    flag: i8,
    raw: Value,
}
struct Page {
    rows: Vec<Row>,
    total: u32,
    raw: Value,
}
fn page(codec: &Codec, read: Read, value: Value) -> Result<Page, String> {
    validate(codec, read.command(), &value)?;
    let (kind, start) = match read {
        Read::Hall(start) if [1, 31, 61].contains(&start) => (1, start),
        Read::Collections => (99, 1),
        _ => return Err("錄像館页面请求不属于已验证范围".into()),
    };
    if number(&value, "type") != kind {
        return Err("錄像館返回了其它页面，未混用名单".into());
    }
    let native_rows = value["replay_list"].as_array().unwrap();
    let total = match read {
        Read::Hall(_) => {
            if number(&value, "cond_type") != 0
                || number(&value, "start") != start
                || number(&value, "num") != PAGE_SIZE
                || native_rows.len() > PAGE_SIZE as usize
                || number(&value, "len") < start - 1 + native_rows.len() as u32
            {
                return Err("錄像館分页、筛选条件或录像总数不匹配".into());
            }
            if native_rows.len() < PAGE_SIZE as usize
                && start - 1 + (native_rows.len() as u32) < number(&value, "len")
            {
                return Err("錄像館分页返回不完整，未跳过未读取录像".into());
            }
            number(&value, "len")
        }
        _ => native_rows.len() as u32,
    };
    if matches!(read, Read::Collections) && native_rows.len() > COLLECTION_LIMIT {
        return Err("錄像館收藏数量超过原生上限".into());
    }
    let mut unique = BTreeSet::new();
    let mut rows = Vec::new();
    for row in native_rows {
        let combat = number(row, "combat_type") as u8;
        let mut server = row["a_srv_id"].as_str().unwrap();
        if combat == 31 {
            let routes = row["ext"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|extension| number(extension, "key") == 1)
                .collect::<Vec<_>>();
            if routes.len() != 1 {
                return Err("錄像館跨服冠军录像路由未确认".into());
            }
            let routed = routes[0]["str"].as_str().unwrap();
            if routed.is_empty() {
                return Err("錄像館跨服冠军录像主机路由为空，未替换为参战者服务器".into());
            }
            server = routed;
        }
        let target = Target {
            id: number(row, "id"),
            srv_id: server.into(),
            combat_type: combat,
        };
        let flag = row["flag"].as_i64().unwrap() as i8;
        let collect = row["is_collect"].as_i64().unwrap();
        if !target.valid()
            || !unique.insert(target.clone())
            || ![0, 1].contains(&flag)
            || ![0, 1].contains(&collect)
            || matches!(read, Read::Collections) && collect != 1
        {
            return Err("錄像館录像身份重复、缺失或互动状态无效".into());
        }
        rows.push(Row {
            target,
            flag,
            raw: row.clone(),
        });
    }
    Ok(Page {
        rows,
        total,
        raw: value,
    })
}
fn daily_observation(current: u8, likes: usize, collections: usize) -> Observation {
    Observation {
        label: "錄像館".into(),
        state: ObservationState::Info,
        detail: format!(
            "今日点赞 {current}/{DAILY_LIKES}，剩余 {} 次；本轮确认点赞 {likes} 次、收藏 {collections} 条",
            DAILY_LIKES - current
        ),
    }
}

impl Engine<'_> {
    async fn replay_scope(&self, role: &Role, started: Option<i64>) -> Result<i64, String> {
        self.check()?;
        if role.rid == 0
            || !crate::login::directory::valid_server_id(&role.server_id)
            || role.name.is_empty()
        {
            return Err("錄像館当前角色身份缺失".into());
        }
        let now = match started {
            Some(started) => self.same_day(started).await?,
            None => self.clock().await?,
        };
        let packet = self
            .session
            .latest_role()
            .await
            .ok_or("錄像館缺少当前完整角色资料")?;
        if !packet.tail.is_empty() {
            return Err("錄像館当前角色资料含未知字段".into());
        }
        let data = packet.data.ok_or("錄像館当前角色资料无效")?;
        fields_valid(&self.codec.schema.recv["10301"], &data, 0)?;
        if data["rid"].as_u64() != Some(role.rid.into())
            || data["srv_id"].as_str() != Some(role.server_id.as_str())
            || data["name"].as_str() != Some(role.name.as_str())
        {
            return Err("錄像館角色、区服或名字已变化，未继续互动".into());
        }
        self.check()?;
        Ok(now)
    }
    async fn replay_read(&self, read: Read, role: &Role, started: i64) -> Result<Value, String> {
        self.replay_scope(role, Some(started)).await?;
        let value = self.read_values(read.command(), read.values()).await?;
        self.replay_scope(role, Some(started)).await?;
        validate(&self.codec, read.command(), &value)?;
        Ok(value)
    }

    pub async fn replays(&self, options: Options, role: &Role) -> ResultSummary {
        let mut result = ResultSummary::new("vediolike");
        let mut likes = 0usize;
        let mut collections = 0usize;
        let mut current = None;
        let work = async {
            if options.maximum > 20 {
                return Err("錄像館本轮点赞上限必须为0至20".into());
            }
            self.check()?;
            if !options.like && !options.collect {
                result.kind = Kind::Skipped;
                result.detail = "錄像館互动已关闭，未查询或操作".into();
                return Ok(());
            }
            if !options.dry && options.enabled() {
                self.journal.ensure_clear_with_approval(self.identity, "vediolike", self.full_approval)?;
            }
            let started = self.replay_scope(role, None).await?;
            let wire_scope = self.mutation_scope(role, started)?;
            let before_count = self.replay_read(Read::Daily, role, started).await?;
            let mut used = daily_count(&self.codec, &before_count)?;
            current = Some(used);
            result
                .evidence
                .push(json!({"command":19906,"reply":before_count,
                "confirmed":true,"dailyBefore":used}));
            let mut budget = if options.like {
                options.maximum.min(DAILY_LIKES - used)
            } else {
                0
            };
            if budget == 0 && !options.collect {
                result.kind = if options.dry {
                    Kind::Queried
                } else {
                    Kind::Ready
                };
                result.detail = format!("錄像館今日点赞 {used}/{DAILY_LIKES}，未重复提交");
                return Ok(());
            }
            let mut seen = BTreeSet::new();
            let mut first = None;
            let mut exhausted = false;
            for index in 0..MAX_PAGES {
                let start = 1 + index * PAGE_SIZE;
                let snapshot = page(
                    &self.codec,
                    Read::Hall(start),
                    self.replay_read(Read::Hall(start), role, started).await?,
                )?;
                if snapshot.rows.is_empty() && start - 1 < snapshot.total {
                    return Err("錄像館尚有录像但本次页面为空，未当作全部完成".into());
                }
                if first.is_none() {
                    first = snapshot.rows.first().cloned();
                }
                result
                    .evidence
                    .push(json!({"command":19902,"values":Read::Hall(start).values(),
                    "reply":snapshot.raw,"confirmed":true}));
                for row in &snapshot.rows {
                    if !seen.insert(row.target.clone())
                        || options.dry
                        || budget == 0
                        || row.flag != 0
                    {
                        continue;
                    }
                    let now = self.replay_scope(role, Some(started)).await?;
                    let before = json!({"dailyCount":used,"pageStart":start,"hall":snapshot.raw,
                        "target":row.target,"row":row.raw});
                    let constraints = Constraints::role_day();
                    #[cfg(test)]
                    tests::durable_boundary(false);
                    let mut permit = self.journal.reserve(
                        self.identity,
                        FreeAction::ReplayLike(row.target.clone()),
                        "replay-like",
                        now,
                        &before,
                    )?;
                    #[cfg(test)]
                    tests::durable_boundary(true);
                    permit.prepare_send(now)?;
                    let preflight = async {
                        let fresh_count = daily_count(
                            &self.codec,
                            &self.replay_read(Read::Daily, role, started).await?,
                        )?;
                        let fresh = page(
                            &self.codec,
                            Read::Hall(start),
                            self.replay_read(Read::Hall(start), role, started).await?,
                        )?;
                        if fresh_count != used
                            || fresh_count >= DAILY_LIKES
                            || !fresh
                                .rows
                                .iter()
                                .any(|fresh| fresh.target == row.target && fresh.flag == 0)
                        {
                            return Err("錄像館点赞次数或原定页面目标在保留期间变化，未发送".into());
                        }
                        self.replay_scope(role, Some(started)).await?;
                        self.mutation_guard(&wire_scope, &constraints).await
                    }
                    .await;
                    let guard = match preflight {
                        Ok(guard) => guard,
                        Err(cause) => {
                            permit.cancel_prepared_unsent()?;
                            result.evidence.push(json!({
                                "command":19903,"target":row.target,"prepared":true,
                                "attempted":false,"notSent":true,"reason":cause,
                            }));
                            return Err(cause);
                        }
                    };
                    let attempt = result.evidence.len();
                    result
                        .evidence
                        .push(json!({"command":19903,"target":row.target,
                        "beforeCount":used,"attempted":true,"confirmed":false}));
                    let packet = match permit
                        .send_prepared_guarded(self.session, &guard, self.cancel)
                        .await
                    {
                        Ok(packet) => packet,
                        Err(cause) => {
                            result.evidence[attempt]["notSent"] = json!(cause.not_sent);
                            return Err(cause.detail);
                        }
                    };
                    let ack = Self::ack(packet)?;
                    self.replay_scope(role, Some(started)).await?;
                    validate(&self.codec, 19903, &ack)?;
                    result.evidence[attempt]["ack"] = ack.clone();
                    if number(&ack, "id") != row.target.id {
                        return Err("錄像館点赞应答不是目标录像，未重发".into());
                    }
                    if number(&ack, "code") == 0 {
                        permit.reject(&json!({"ack":ack}))?;
                        return Err("錄像館点赞被拒绝，未重发或继续".into());
                    }
                    if number(&ack, "code") != 1 {
                        return Err("錄像館点赞应答未确认，未重发".into());
                    }
                    let after = self.replay_read(Read::Daily, role, started).await?;
                    let next = daily_count(&self.codec, &after)?;
                    result.evidence[attempt]["afterCount"] = json!(next);
                    if used.checked_add(1) != Some(next) {
                        return Err("錄像館点赞后今日次数未精确增加一，未重发".into());
                    }
                    self.replay_scope(role, Some(started)).await?;
                    permit.confirm(&json!({"before":before,"ack":ack,"after":after,
                        "target":row.target,"confirmedCount":next}))?;
                    result.evidence[attempt]["confirmed"] = json!(true);
                    used = next;
                    current = Some(used);
                    budget -= 1;
                    likes += 1;
                    result.done += 1;
                }
                exhausted = start - 1 + snapshot.rows.len() as u32 >= snapshot.total;
                if options.dry || budget == 0 || exhausted {
                    break;
                }
            }
            if budget > 0 && !exhausted && !options.dry {
                return Err("錄像館本轮分页上限已到，仍有未检查录像；确认部分保留".into());
            }
            if options.collect && !options.dry {
                if let Some(first) = first {
                    let before = page(
                        &self.codec,
                        Read::Collections,
                        self.replay_read(Read::Collections, role, started).await?,
                    )?;
                    let old_keys: BTreeSet<_> =
                        before.rows.iter().map(|row| row.target.clone()).collect();
                    result
                        .evidence
                        .push(json!({"command":19901,"values":{"type":99},
                        "reply":before.raw,"confirmed":true}));
                    if !old_keys.contains(&first.target) {
                        if old_keys.len() >= COLLECTION_LIMIT {
                            return Err("錄像館收藏已满，未删除现有收藏或继续提交".into());
                        }
                        let now = self.replay_scope(role, Some(started)).await?;
                        let proof = json!({"collection":before.raw,"target":first.target,
                            "hallRow":first.raw});
                        let constraints = Constraints::role_day();
                        #[cfg(test)]
                        tests::durable_boundary(false);
                        let mut permit = self.journal.reserve(
                            self.identity,
                            FreeAction::ReplayCollect(first.target.clone()),
                            "replay-collection",
                            now,
                            &proof,
                        )?;
                        #[cfg(test)]
                        tests::durable_boundary(true);
                        permit.prepare_send(now)?;
                        let preflight = async {
                            let fresh = page(
                                &self.codec,
                                Read::Collections,
                                self.replay_read(Read::Collections, role, started).await?,
                            )?;
                            let keys: BTreeSet<_> =
                                fresh.rows.iter().map(|row| row.target.clone()).collect();
                            if keys != old_keys
                                || keys.len() >= COLLECTION_LIMIT
                                || keys.contains(&first.target)
                            {
                                return Err(
                                    "錄像館原收藏、剩余位置或目标状态在保留期间变化，未发送".into(),
                                );
                            }
                            self.replay_scope(role, Some(started)).await?;
                            self.mutation_guard(&wire_scope, &constraints).await
                        }
                        .await;
                        let guard = match preflight {
                            Ok(guard) => guard,
                            Err(cause) => {
                                permit.cancel_prepared_unsent()?;
                                result.evidence.push(json!({
                                    "command":19904,"target":first.target,"prepared":true,
                                    "attempted":false,"notSent":true,"reason":cause,
                                }));
                                return Err(cause);
                            }
                        };
                        let attempt = result.evidence.len();
                        result
                            .evidence
                            .push(json!({"command":19904,"target":first.target,
                            "type":1,"attempted":true,"confirmed":false}));
                        let packet = match permit
                            .send_prepared_guarded(self.session, &guard, self.cancel)
                            .await
                        {
                            Ok(packet) => packet,
                            Err(cause) => {
                                result.evidence[attempt]["notSent"] = json!(cause.not_sent);
                                return Err(cause.detail);
                            }
                        };
                        let ack = Self::ack(packet)?;
                        self.replay_scope(role, Some(started)).await?;
                        validate(&self.codec, 19904, &ack)?;
                        result.evidence[attempt]["ack"] = ack.clone();
                        if number(&ack, "id") != first.target.id {
                            return Err("錄像館收藏应答不是目标录像，未重发".into());
                        }
                        if number(&ack, "type") != 1 {
                            return Err("錄像館收藏应答不是新增操作，未重发".into());
                        }
                        if number(&ack, "code") == 0 {
                            permit.reject(&json!({"ack":ack}))?;
                            return Err("錄像館收藏被拒绝，未重发或继续".into());
                        }
                        if number(&ack, "code") != 1 {
                            return Err("錄像館收藏应答未确认新增，未重发".into());
                        }
                        let after = page(
                            &self.codec,
                            Read::Collections,
                            self.replay_read(Read::Collections, role, started).await?,
                        )?;
                        let new_keys: BTreeSet<_> =
                            after.rows.iter().map(|row| row.target.clone()).collect();
                        let mut expected = old_keys.clone();
                        expected.insert(first.target.clone());
                        if new_keys != expected {
                            return Err(
                                "錄像館收藏名单未精确增加目标，或原收藏发生变化，未重发".into()
                            );
                        }
                        self.replay_scope(role, Some(started)).await?;
                        permit.confirm(&json!({"before":proof,"ack":ack,"after":after.raw}))?;
                        result.evidence[attempt]["confirmed"] = json!(true);
                        result.evidence[attempt]["after"] = after.raw;
                        collections = 1;
                        result.done += 1;
                    }
                }
            }
            result.kind = if options.dry {
                Kind::Queried
            } else if result.done > 0 {
                Kind::Completed
            } else {
                Kind::Ready
            };
            result.detail = format!(
                "錄像館确认点赞 {likes} 次、收藏 {collections} 条；今日点赞 {used}/{DAILY_LIKES}"
            );
            if budget > 0 && !options.dry {
                result.detail.push_str("；当前页面没有更多未点赞录像");
            }
            Ok::<(), String>(())
        }
        .await;
        if work.is_ok() {
            if let Some(used) = current {
                result
                    .observations
                    .push(daily_observation(used, likes, collections));
            }
        }
        result
            .evidence
            .push(json!({"kind":"replayInteractions","likes":likes,
            "collections":collections,"dailyAfter":current,"confirmedActions":result.done,
            "playbackRequests":0,"purchaseRequests":0,"deleteRequests":0}));
        match work {
            Ok(()) => result,
            Err(cause) if result.done > 0 => result.failed(format!(
                "錄像館已确认点赞 {likes} 次、收藏 {collections} 条；{cause}"
            )),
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
    use crate::{codec, receipts::Journal, transport::Session};
    use std::{collections::VecDeque, sync::Arc};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };
    use tokio_util::sync::CancellationToken;

    const NOW: u32 = 1793621877;

    fn contract() -> Value {
        serde_json::from_str(include_str!("../../../../data/replay-contract.json")).unwrap()
    }
    fn case(name: &str) -> Value {
        contract()["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap()
            .clone()
    }
    fn identity() -> String {
        "a".repeat(64)
    }
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 67,
        }
    }
    fn total(result: &ResultSummary) -> &Value {
        result.evidence.last().unwrap()
    }
    fn states(path: &std::path::Path) -> Vec<String> {
        if !path.exists() {
            return vec![];
        }
        let connection = rusqlite::Connection::open(path).unwrap();
        let mut statement = connection
            .prepare("SELECT state FROM free_reward_receipts ORDER BY rowid")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }
    fn replace_reply(step: &mut Value, reply: Value) {
        let command = step["command"].as_u64().unwrap() as u16;
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let bytes =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], &reply, 0).unwrap();
        step["reply"] = reply;
        step["replyHex"] = json!(hex::encode(bytes));
    }
    fn full_role(codec: &Codec, selected: &Value) -> Value {
        let mut data: Value = codec.schema.recv["10301"]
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
        for key in ["rid", "srv_id", "name"] {
            data[key] = selected[key].clone();
        }
        data
    }
    fn find_step(case: &Value, command: u16, occurrence: usize) -> usize {
        case["transcript"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, row)| row["command"] == command)
            .nth(occurrence)
            .unwrap()
            .0
    }
    fn cut_after(case: &mut Value, index: usize) {
        case["transcript"]
            .as_array_mut()
            .unwrap()
            .truncate(index + 1);
    }
    async fn write_reply(stream: &mut TcpStream, codec: &Codec, command: u16, value: &Value) {
        let bytes =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap();
        stream
            .write_all(&codec::frame(command, &bytes).unwrap())
            .await
            .unwrap();
    }
    struct Run {
        result: ResultSummary,
        commands: Vec<u16>,
        unused: usize,
        connected: bool,
        adapted_queries: Vec<u16>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum WaitChange {
        Role,
        Day,
        Quota,
        Target,
        Collected,
        Capacity,
        Reorder,
        Stable,
    }
    async fn replay(case: &Value, journal: &Journal, precancel: bool) -> Run {
        replay_wait(case, journal, precancel, None).await
    }
    async fn replay_wait(
        case: &Value,
        journal: &Journal,
        precancel: bool,
        wait: Option<(bool, WaitChange, std::path::PathBuf)>,
    ) -> Run {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let script: Vec<Value> = serde_json::from_value(case["transcript"].clone()).unwrap();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        if wait.is_some() {
            let mut seed = journal
                .reserve(
                    &identity(),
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
        let lock_thread = wait.as_ref().map(|(_, _, path)| {
            let path = path.clone();
            std::thread::spawn(move || {
                if start_lock.recv().is_err() {
                    return;
                }
                let db = rusqlite::Connection::open(path).unwrap();
                db.execute_batch("BEGIN IMMEDIATE").unwrap();
                lock_held.send(()).unwrap();
                signal.send(()).unwrap();
                let _ = release_lock.recv();
                db.execute_batch("COMMIT").unwrap();
            })
        });
        let wait_change = wait.as_ref().map(|(_, change, _)| *change);
        let server_journal = journal.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let mut script: VecDeque<_> = script.into();
            let mut commands = vec![];
            let mut adapted_queries = vec![];
            let mut time = u64::from(NOW);
            let mut native_at = std::time::Instant::now();
            let mut current_role = json!({"rid":7,"srv_id":"ns_300","name":"Fixture"});
            let mut current_daily: Option<Value> = None;
            let mut current_hall: std::collections::BTreeMap<u32, Value> =
                std::collections::BTreeMap::new();
            let mut current_collection: Option<Value> = None;
            let mut wire_writes = 0usize;
            let mut changed = false;
            let mut release = Some(lock_release);
            loop {
                let size = tokio::select! {
                    size=stream.read_u32()=>match size{Ok(size)=>size,Err(_)=>break},
                    boundary=&mut started,if wait_change.is_some() && !changed=>{
                        boundary.unwrap();changed=true;
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        match wait_change.unwrap() {
                            WaitChange::Role=>{
                                current_role["rid"]=json!(8);
                                write_reply(&mut stream,&codec,10301,&full_role(&codec,&current_role)).await;
                            },
                            WaitChange::Day=>{
                                time=u64::from(NOW+86400);
                                native_at=std::time::Instant::now();
                                write_reply(&mut stream,&codec,1199,&json!({"time":time})).await;
                            },
                            _=>{}
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                        release.take().unwrap().send(()).unwrap();
                        continue;
                    }
                };
                let mut bytes = vec![0; size as usize];
                if stream.read_exact(&mut bytes).await.is_err() {
                    break;
                }
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                if command == 1197 {
                    continue;
                }
                if command == 1199 {
                    assert_eq!(bytes.len(), 2);
                    write_reply(
                        &mut stream,
                        &codec,
                        10301,
                        &full_role(&codec, &current_role),
                    )
                    .await;
                    let observed = time + native_at.elapsed().as_secs();
                    write_reply(&mut stream, &codec, command, &json!({"time":observed})).await;
                    continue;
                }
                assert!(
                    [19906, 19902, 19901, 19903, 19904].contains(&command),
                    "unregistered replay, gameplay or purchase request {command}"
                );
                let final_preflight = if [19903, 19904].contains(&command) {
                    wire_writes += 1;
                    false
                } else {
                    let rows = server_journal
                        .ensure_clear(&identity(), "vediolike")
                        .is_err();
                    if !rows {
                        false
                    } else {
                        // The fixture's separate new native reads precede its next scripted write.
                        script.front().is_some_and(|step| {
                            [19903, 19904].contains(&(step["command"].as_u64().unwrap() as u16))
                        })
                    }
                };
                if final_preflight {
                    adapted_queries.push(command);
                    let mut position = 0;
                    let values = codec::decode_fields(
                        &codec.schema.send[&command.to_string()],
                        &bytes[2..],
                        &mut position,
                        0,
                    )
                    .unwrap();
                    assert_eq!(position, bytes.len() - 2);
                    let mut value = match command {
                        19906 => current_daily.clone().unwrap(),
                        19902 => current_hall[&(values["start"].as_u64().unwrap() as u32)].clone(),
                        19901 => current_collection.clone().unwrap(),
                        _ => panic!("unexpected preflight {command} after {wire_writes} writes"),
                    };
                    if changed {
                        match wait_change.unwrap() {
                            WaitChange::Quota if command == 19906 => value["like"] = json!(3),
                            WaitChange::Target if command == 19902 => {
                                value["replay_list"][0]["id"] = json!(99999)
                            }
                            WaitChange::Collected if command == 19901 => {
                                let mut row = current_hall[&1]["replay_list"][0].clone();
                                row["is_collect"] = json!(1);
                                value["replay_list"].as_array_mut().unwrap().push(row);
                            }
                            WaitChange::Capacity if command == 19901 => {
                                let base = current_hall[&1]["replay_list"][0].clone();
                                value["replay_list"] = json!((0..30)
                                    .map(|offset| {
                                        let mut row = base.clone();
                                        row["id"] = json!(9000 + offset);
                                        row["is_collect"] = json!(1);
                                        row
                                    })
                                    .collect::<Vec<_>>());
                            }
                            WaitChange::Reorder if command == 19902 => {
                                value["replay_list"].as_array_mut().unwrap().reverse();
                            }
                            _ => {}
                        }
                    }
                    write_reply(&mut stream, &codec, command, &value).await;
                    continue;
                }
                commands.push(command);
                let step = script
                    .pop_front()
                    .expect("unexpected or repeated replay request");
                assert_eq!(u64::from(command), step["command"].as_u64().unwrap());
                assert_eq!(
                    hex::encode(&bytes[2..]),
                    step["requestHex"].as_str().unwrap(),
                    "Python request bytes differ for {command}"
                );
                let mut position = 0;
                let values = codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut position,
                    0,
                )
                .unwrap();
                assert_eq!(position, bytes.len() - 2);
                assert_eq!(values, step["values"]);
                if command == 19904 {
                    assert_eq!(values["type"], 1, "no collection deletion path");
                }
                if step["cancelled"] == true {
                    server_cancel.cancel();
                    break;
                }
                if step["serverTime"].as_u64().is_some_and(|next| next != time) {
                    time = step["serverTime"].as_u64().unwrap();
                    native_at = std::time::Instant::now();
                    write_reply(&mut stream, &codec, 1199, &json!({"time":time})).await;
                }
                if step["role"].is_object() && step["role"] != current_role {
                    current_role = step["role"].clone();
                    write_reply(
                        &mut stream,
                        &codec,
                        10301,
                        &full_role(&codec, &current_role),
                    )
                    .await;
                }
                if step["reply"].is_null() {
                    break;
                }
                match command {
                    19906 => current_daily = Some(step["reply"].clone()),
                    19902 => {
                        current_hall.insert(
                            step["values"]["start"].as_u64().unwrap() as u32,
                            step["reply"].clone(),
                        );
                    }
                    19901 => current_collection = Some(step["reply"].clone()),
                    _ => {}
                }
                let mut body = hex::decode(step["replyHex"].as_str().unwrap()).unwrap();
                if step["tail"] == true {
                    body.push(0);
                }
                if step["truncated"] == true {
                    body.pop().unwrap();
                }
                if stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .is_err()
                {
                    break;
                }
            }
            (commands, script.len(), adapted_queries)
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
        if precancel {
            cancel.cancel();
        }
        let id = identity();
        let options = Options::from_saved(&case["options"]).unwrap();
        let result = if let Some((prepared, _, _)) = wait {
            let session = Arc::clone(&session);
            let journal = journal.clone();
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
                    Engine::new(&session, &journal, &id, &cancel)
                        .unwrap()
                        .replays(options, &role())
                        .await
                });
                DURABLE_BOUNDARY.with(|slot| *slot.borrow_mut() = None);
                result
            })
            .await
            .unwrap()
        } else {
            Engine::new(&session, journal, &id, &cancel)
                .unwrap()
                .replays(options, &role())
                .await
        };
        let connected = session.is_connected();
        session.close().await;
        let (commands, unused, adapted_queries) = server.await.unwrap();
        if let Some(thread) = lock_thread {
            thread.join().unwrap();
        }
        Run {
            result,
            commands,
            unused,
            connected,
            adapted_queries,
        }
    }
    #[tokio::test]
    async fn guarded_replays_revalidate_both_waits_and_allow_page_reordering_without_reselection() {
        for prepared in [false, true] {
            for collect in [false, true] {
                for change in if collect {
                    vec![
                        WaitChange::Role,
                        WaitChange::Day,
                        WaitChange::Collected,
                        WaitChange::Capacity,
                        WaitChange::Stable,
                    ]
                } else {
                    vec![
                        WaitChange::Role,
                        WaitChange::Day,
                        WaitChange::Quota,
                        WaitChange::Target,
                        WaitChange::Reorder,
                        WaitChange::Stable,
                    ]
                } {
                    let folder = tempfile::tempdir().unwrap();
                    let path = folder.path().join("receipts.sqlite3");
                    let fixture = case(if collect { "collect-only" } else { "bounded" });
                    let run = replay_wait(
                        &fixture,
                        &Journal::new(&path),
                        false,
                        Some((prepared, change, path.clone())),
                    )
                    .await;
                    let control = matches!(change, WaitChange::Stable | WaitChange::Reorder);
                    assert_eq!(
                        run.result.kind != Kind::Failed,
                        control,
                        "{prepared}/{collect}/{change:?}:{}",
                        run.result.detail
                    );
                    let writes = run
                        .commands
                        .iter()
                        .filter(|command| [19903, 19904].contains(command))
                        .count();
                    let receipt_states = states(&path).into_iter().skip(1).collect::<Vec<_>>();
                    if control {
                        assert_eq!(writes, 1);
                        assert_eq!(run.result.done, 1);
                        assert_eq!(receipt_states, ["confirmed"]);
                    } else {
                        assert_eq!(writes, 0);
                        assert_eq!(run.result.done, 0);
                        assert_eq!(receipt_states, ["not_sent"]);
                    }
                }
            }
        }
    }
    #[tokio::test]
    async fn guarded_replays_crash_both_action_namespaces_keep_original_receipts() {
        for prepared in [false, true] {
            for collect in [false, true] {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("receipts.sqlite3");
                let journal = Journal::new(&path);
                let target = Target {
                    id: 100,
                    srv_id: "fixture".into(),
                    combat_type: 2,
                };
                let action = if collect {
                    FreeAction::ReplayCollect(target.clone())
                } else {
                    FreeAction::ReplayLike(target.clone())
                };
                let mut permit = journal
                    .reserve(
                        &identity(),
                        action,
                        "old-replay",
                        i64::from(NOW),
                        &json!({"synthetic":"original-replay-crash","target":target}),
                    )
                    .unwrap();
                if prepared {
                    permit.prepare_send(i64::from(NOW)).unwrap();
                }
                drop(permit);
                let original = std::fs::read(&path).unwrap();
                let run = replay(&case("normal"), &journal, false).await;
                assert_eq!(run.result.kind, Kind::Failed);
                assert!(run.commands.is_empty());
                assert_eq!(std::fs::read(&path).unwrap(), original);
                assert!(journal
                    .reserve(
                        &identity(),
                        FreeAction::ReplayLike(Target { id: 101, ..target }),
                        "new-day-target",
                        i64::from(NOW) + 86400,
                        &json!({"synthetic":"new"})
                    )
                    .is_err());
            }
        }
    }

    #[test]
    fn python_daily_counts_hall_namespaces_and_native_bytes_match() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let contract = contract();
        assert_eq!(contract["syntheticOnly"], true);
        assert_eq!(contract["accountDataIncluded"], false);
        assert_eq!(
            contract["rules"],
            json!({
                "dailyLikes":DAILY_LIKES,"collectionLimit":COLLECTION_LIMIT,
                "pageSize":PAGE_SIZE,"maxPages":MAX_PAGES
            })
        );
        for fixture in contract["counts"].as_array().unwrap() {
            let result = daily_count(&codec, &fixture["reply"]);
            assert_eq!(
                result.ok().map(|n| json!(n)),
                (!fixture["expected"].is_null()).then(|| fixture["expected"].clone()),
                "{}",
                fixture["name"]
            );
        }
        for fixture in contract["rows"].as_array().unwrap() {
            let result = page(&codec, Read::Hall(1), fixture["reply"].clone());
            // Preserve Python's old fallback fixture, but use the native host-route boundary.
            if fixture["name"] == "champion-empty-fallback" {
                assert!(!fixture["expected"].is_null());
                assert!(result.is_err());
                continue;
            }
            assert_eq!(
                result.is_ok(),
                !fixture["expected"].is_null(),
                "{}",
                fixture["name"]
            );
            if let Ok(page) = result {
                let keys = page
                    .rows
                    .iter()
                    .map(|row| json!([row.target.id, row.target.srv_id, row.target.combat_type]))
                    .collect::<Vec<_>>();
                assert_eq!(json!(keys), fixture["expected"], "{}", fixture["name"]);
            }
        }
        for case in contract["cases"].as_array().unwrap() {
            for step in case["transcript"].as_array().unwrap() {
                let command = step["command"].as_u64().unwrap() as u16;
                assert_eq!(
                    hex::encode(codec.encode(command, &step["values"]).unwrap()),
                    step["requestHex"].as_str().unwrap()
                );
                if !step["reply"].is_null() {
                    let bytes = codec::encode_fields(
                        &codec.schema.recv[&command.to_string()],
                        &step["reply"],
                        0,
                    )
                    .unwrap();
                    assert_eq!(hex::encode(&bytes), step["replyHex"].as_str().unwrap());
                    assert_eq!(codec.decode(command, &bytes).unwrap().data, step["reply"]);
                }
            }
        }
    }
    #[test]
    fn saved_options_are_exact_typed_and_maximum_zero_does_not_enable_likes() {
        let defaults = json!({"like":true,"collect":false,"max_like":3,"dry_run":false});
        let options = Options::from_saved(&defaults).unwrap();
        assert!(options.enabled());
        for invalid in [Value::Null, json!([]), json!(false), json!({})] {
            assert!(Options::from_saved(&invalid).is_err());
        }
        for key in ["like", "collect", "dry_run"] {
            for value in [json!(0), json!(1), json!("true"), Value::Null] {
                let mut settings = defaults.clone();
                settings[key] = value;
                assert!(Options::from_saved(&settings).is_err(), "{key}");
            }
        }
        for value in [
            json!(true),
            json!(-1),
            json!(21),
            json!(1.5),
            json!("3"),
            Value::Null,
        ] {
            let mut settings = defaults.clone();
            settings["max_like"] = value;
            assert!(Options::from_saved(&settings).is_err());
        }
        for key in ["like", "collect", "max_like", "dry_run"] {
            let mut settings = defaults.clone();
            settings.as_object_mut().unwrap().remove(key);
            assert!(Options::from_saved(&settings).is_err(), "{key}");
        }
        let mut extra = defaults.clone();
        extra["delete"] = json!(true);
        assert!(Options::from_saved(&extra).is_err());
        for like in [false, true] {
            let mut settings = defaults.clone();
            settings["like"] = json!(like);
            settings["max_like"] = json!(0);
            assert!(!Options::from_saved(&settings).unwrap().enabled());
            settings["collect"] = json!(true);
            assert!(Options::from_saved(&settings).unwrap().enabled());
        }
    }
    #[test]
    fn malformed_nested_rows_unknown_routes_and_signed_flags_fail_before_target_use() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let original = case("normal")["transcript"][1]["reply"].clone();
        for (key, value) in [
            ("id", json!(0)),
            ("combat_type", json!(0)),
            ("flag", json!(true)),
            ("flag", json!(-1)),
            ("is_collect", json!(-1)),
            ("a_srv_id", json!("")),
            ("a_srv_id", json!(" \t")),
            ("a_srv_id", json!("bad\nserver")),
            ("a_srv_id", json!("a".repeat(257))),
            ("ext", json!([{"key":1}])),
            ("a_plist", json!([{"id":2}])),
        ] {
            let mut value_full = original.clone();
            value_full["replay_list"][0][key] = value;
            assert!(page(&codec, Read::Hall(1), value_full).is_err(), "{key}");
        }
        let mut missing = original.clone();
        missing["replay_list"][0]
            .as_object_mut()
            .unwrap()
            .remove("a_name");
        assert!(page(&codec, Read::Hall(1), missing).is_err());
        let mut extra = original.clone();
        extra["replay_list"][0]["unknown"] = json!(0);
        assert!(page(&codec, Read::Hall(1), extra).is_err());
        for read in [Read::Hall(0), Read::Hall(2), Read::Hall(91), Read::Daily] {
            assert!(page(&codec, read, original.clone()).is_err());
        }
        let mut empty = original.clone();
        empty["replay_list"] = json!([]);
        assert!(page(&codec, Read::Hall(1), empty.clone()).is_err());
        empty["len"] = json!(0);
        assert!(page(&codec, Read::Hall(1), empty).is_ok());
    }
    #[test]
    fn collection_identity_uses_server_and_combat_and_never_only_numeric_id() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let hall = case("normal")["transcript"][1]["reply"].clone();
        let first = hall["replay_list"][0].clone();
        let mut second = first.clone();
        second["a_srv_id"] = json!("another-server");
        let mut third = first.clone();
        third["combat_type"] = json!(3);
        let mut list = json!({"type":99,"replay_list":[first,second,third]});
        for row in list["replay_list"].as_array_mut().unwrap() {
            row["is_collect"] = json!(1);
        }
        let parsed = page(&codec, Read::Collections, list.clone()).unwrap();
        assert_eq!(parsed.rows.len(), 3);
        assert_ne!(parsed.rows[0].target, parsed.rows[1].target);
        assert_ne!(parsed.rows[0].target, parsed.rows[2].target);
        list["replay_list"][0]["is_collect"] = json!(0);
        assert!(page(&codec, Read::Collections, list.clone()).is_err());
        list["replay_list"][0]["is_collect"] = json!(1);
        let row = list["replay_list"][0].clone();
        list["replay_list"] = json!(vec![row; 31]);
        assert!(page(&codec, Read::Collections, list).is_err());
    }
    #[test]
    fn durable_actions_bind_full_targets_and_collection_type_one_only() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("replays.sqlite3");
        let journal = Journal::new(&path);
        let good = Target {
            id: 100,
            srv_id: "fixture".into(),
            combat_type: 2,
        };
        let like = FreeAction::ReplayLike(good.clone());
        let collect = FreeAction::ReplayCollect(good.clone());
        assert_eq!(like.task(), "vediolike");
        assert_eq!(collect.task(), "vediolike");
        assert_eq!(like.command(), 19903);
        assert_eq!(collect.command(), 19904);
        assert_eq!(
            serde_json::to_value(&good).unwrap(),
            json!({"id":100,"srv_id":"fixture","combat_type":2})
        );
        for target in [
            Target {
                id: 0,
                ..good.clone()
            },
            Target {
                combat_type: 0,
                ..good.clone()
            },
            Target {
                srv_id: String::new(),
                ..good.clone()
            },
            Target {
                srv_id: " \t".into(),
                ..good.clone()
            },
            Target {
                srv_id: "server\n".into(),
                ..good.clone()
            },
            Target {
                srv_id: "a".repeat(257),
                ..good.clone()
            },
        ] {
            for action in [
                FreeAction::ReplayLike(target.clone()),
                FreeAction::ReplayCollect(target),
            ] {
                assert!(journal
                    .reserve(
                        &identity(),
                        action,
                        "replays",
                        i64::from(NOW),
                        &json!({"synthetic":true})
                    )
                    .is_err());
            }
        }
        assert!(!path.exists());
    }
    #[tokio::test]
    async fn all_python_transcripts_match_over_real_codec_and_local_tcp() {
        let contract = contract();
        for case in contract["cases"].as_array().unwrap() {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("replays.sqlite3");
            let run = replay(case, &Journal::new(&path), false).await;
            assert_eq!(
                run.result.kind != Kind::Failed,
                case["ok"].as_bool().unwrap(),
                "{}: {}",
                case["name"],
                run.result.detail
            );
            assert_eq!(
                run.result.done as u64,
                case["done"].as_u64().unwrap(),
                "{}",
                case["name"]
            );
            assert_eq!(
                total(&run.result)["likes"],
                case["likes"],
                "{}",
                case["name"]
            );
            assert_eq!(
                total(&run.result)["collections"],
                case["collections"],
                "{}",
                case["name"]
            );
            assert_eq!(run.result.remaining_rewards, 0);
            assert_eq!(run.unused, 0, "{}", case["name"]);
            assert_eq!(
                run.commands,
                case["transcript"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| row["command"].as_u64().unwrap() as u16)
                    .collect::<Vec<_>>()
            );
            let pending = states(&path)
                .iter()
                .any(|state| ["attempted", "reserved"].contains(&state.as_str()));
            assert_eq!(
                Journal::new(&path)
                    .ensure_clear(&identity(), "vediolike")
                    .is_err(),
                pending
            );
            let name = case["name"].as_str().unwrap();
            if [
                "disabled",
                "zero",
                "preview",
                "empty",
                "all-liked",
                "page-bound",
                "collect-existing",
                "collect-full",
                "wrong-page",
                "duplicate",
                "signed-flag",
            ]
            .contains(&name)
            {
                assert!(!path.exists(), "{name} must not create gameplay receipts");
            }
            if ["cross-day", "changed-role", "stopped"].contains(&name) {
                assert!(run.result.observations.is_empty());
                assert!(pending);
            }
            if name == "normal" {
                assert_eq!(run.result.kind, Kind::Completed);
                assert_eq!(states(&path), vec!["confirmed"; 3]);
                assert!(run.connected);
                assert_eq!(
                    run.adapted_queries,
                    [19906, 19902, 19906, 19902, 19906, 19902]
                );
            }
            if name == "rejected" {
                assert_eq!(states(&path), vec!["rejected"]);
                assert!(!pending);
            }
            if name == "partial" {
                assert_eq!(states(&path), vec!["confirmed", "attempted"]);
                assert!(run.result.detail.contains("已确认点赞 1"));
            }
        }
    }
    #[tokio::test]
    async fn malformed_or_inexact_counts_never_confirm_or_repeat_the_like() {
        for change in [
            "tail",
            "truncated",
            "unchanged",
            "jumped",
            "overflow",
            "missing",
        ] {
            let mut fixture = case("normal");
            let at = find_step(&fixture, 19906, 1);
            let step = &mut fixture["transcript"][at];
            match change {
                "tail" => step["tail"] = json!(true),
                "truncated" => step["truncated"] = json!(true),
                "unchanged" => replace_reply(step, json!({"like":0})),
                "jumped" => replace_reply(step, json!({"like":2})),
                "overflow" => replace_reply(step, json!({"like":4})),
                _ => step["reply"] = Value::Null,
            }
            cut_after(&mut fixture, at);
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("replays.sqlite3");
            let run = replay(&fixture, &Journal::new(&path), false).await;
            assert_eq!(run.result.kind, Kind::Failed, "{change}");
            assert_eq!(run.result.done, 0, "{change}");
            assert_eq!(
                run.commands
                    .iter()
                    .filter(|command| **command == 19903)
                    .count(),
                1
            );
            assert_eq!(states(&path), vec!["attempted"], "{change}");
            assert!(Journal::new(&path)
                .ensure_clear(&identity(), "vediolike")
                .is_err());
        }
    }
    #[tokio::test]
    async fn malformed_hall_or_ack_never_confirms_or_tries_another_target() {
        for command in [19902, 19903, 19904] {
            for corruption in ["tail", "truncated"] {
                let mut fixture = case(if command == 19904 {
                    "collect-only"
                } else {
                    "normal"
                });
                let at = find_step(&fixture, command, 0);
                fixture["transcript"][at][corruption] = json!(true);
                cut_after(&mut fixture, at);
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("replays.sqlite3");
                let run = replay(&fixture, &Journal::new(&path), false).await;
                assert_eq!(run.result.kind, Kind::Failed, "{command}/{corruption}");
                assert_eq!(run.result.done, 0);
                if command == 19902 {
                    assert!(!path.exists());
                } else {
                    assert_eq!(states(&path), vec!["attempted"]);
                }
                assert_eq!(run.unused, 0);
            }
        }
    }
    #[tokio::test]
    async fn collection_requires_exact_added_namespace_and_preservation_of_old_rows() {
        for changed in ["server", "combat", "id", "old-removed", "uncollected"] {
            let mut fixture = case(if changed == "old-removed" {
                "collect-removed-old"
            } else {
                "collect-only"
            });
            if changed != "old-removed" {
                let at = find_step(&fixture, 19901, 1);
                let mut value = fixture["transcript"][at]["reply"].clone();
                let target = &mut value["replay_list"][0];
                match changed {
                    "server" => target["a_srv_id"] = json!("other-server"),
                    "combat" => target["combat_type"] = json!(3),
                    "id" => target["id"] = json!(9999),
                    _ => target["is_collect"] = json!(0),
                }
                replace_reply(&mut fixture["transcript"][at], value);
            }
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("replays.sqlite3");
            let run = replay(&fixture, &Journal::new(&path), false).await;
            assert_eq!(run.result.kind, Kind::Failed, "{changed}");
            assert_eq!(run.result.done, 0);
            assert_eq!(
                run.commands
                    .iter()
                    .filter(|command| **command == 19904)
                    .count(),
                1
            );
            assert_eq!(states(&path), vec!["attempted"]);
        }
    }
    #[tokio::test]
    async fn collection_rejection_is_only_final_when_the_ack_matches_id_and_add_type() {
        for matching in [false, true] {
            let mut fixture = case("collect-only");
            let at = find_step(&fixture, 19904, 0);
            replace_reply(
                &mut fixture["transcript"][at],
                json!({
                    "id":100,"type":if matching {1}else{0},"code":0,"msg":"rejected"
                }),
            );
            cut_after(&mut fixture, at);
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("replays.sqlite3");
            let run = replay(&fixture, &Journal::new(&path), false).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert_eq!(run.result.done, 0);
            assert_eq!(
                states(&path),
                vec![if matching { "rejected" } else { "attempted" }]
            );
            assert_eq!(
                Journal::new(&path)
                    .ensure_clear(&identity(), "vediolike")
                    .is_ok(),
                matching
            );
        }
    }
    #[tokio::test]
    async fn collection_eof_stop_day_or_role_changes_remain_unknown_after_ack_or_query() {
        for stage in [19904, 19901] {
            for fault in ["eof", "stop", "day", "role"] {
                let mut fixture = case("collect-only");
                let at = find_step(&fixture, stage, if stage == 19901 { 1 } else { 0 });
                let step = &mut fixture["transcript"][at];
                match fault {
                    "eof" => step["reply"] = Value::Null,
                    "stop" => step["cancelled"] = json!(true),
                    "day" => step["serverTime"] = json!(NOW + 86400),
                    _ => step["role"]["rid"] = json!(8),
                }
                cut_after(&mut fixture, at);
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("replays.sqlite3");
                let run = replay(&fixture, &Journal::new(&path), false).await;
                assert_eq!(run.result.kind, Kind::Failed, "{stage}/{fault}");
                assert_eq!(run.result.done, 0);
                assert_eq!(run.commands.iter().filter(|cmd| **cmd == 19904).count(), 1);
                assert_eq!(states(&path), vec!["attempted"], "{stage}/{fault}");
                assert!(run.result.observations.is_empty());
                assert_eq!(run.unused, 0);
            }
        }
    }
    #[tokio::test]
    async fn collection_failure_preserves_three_independently_confirmed_likes() {
        let mut fixture = case("both");
        let at = find_step(&fixture, 19904, 0);
        fixture["transcript"][at]["reply"] = Value::Null;
        cut_after(&mut fixture, at);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("replays.sqlite3");
        let run = replay(&fixture, &Journal::new(&path), false).await;
        assert_eq!(run.result.kind, Kind::Failed);
        assert_eq!(run.result.done, 3);
        assert_eq!(total(&run.result)["likes"], 3);
        assert_eq!(total(&run.result)["collections"], 0);
        assert_eq!(
            states(&path),
            vec!["confirmed", "confirmed", "confirmed", "attempted"]
        );
        assert_eq!(run.commands.iter().filter(|cmd| **cmd == 19903).count(), 3);
        assert_eq!(run.commands.iter().filter(|cmd| **cmd == 19904).count(), 1);
        assert!(run.result.detail.contains("已确认点赞 3 次、收藏 0 条"));
        assert!(Journal::new(&path)
            .ensure_clear(&identity(), "vediolike")
            .is_err());
    }
    #[tokio::test]
    async fn empty_incomplete_hall_and_changed_nested_target_stop_before_any_write() {
        for change in ["empty", "missing-route", "duplicate-route", "empty-server"] {
            let mut fixture = case("normal");
            let at = find_step(&fixture, 19902, 0);
            let mut reply = fixture["transcript"][at]["reply"].clone();
            match change {
                "empty" => reply["replay_list"] = json!([]),
                "empty-server" => reply["replay_list"][0]["a_srv_id"] = json!(""),
                "missing-route" => {
                    reply["replay_list"][0]["combat_type"] = json!(31);
                    reply["replay_list"][0]["ext"] = json!([]);
                }
                _ => {
                    reply["replay_list"][0]["combat_type"] = json!(31);
                    reply["replay_list"][0]["ext"] = json!([
                        {"key":1,"val":0,"str":"first","ext_list":[]},
                        {"key":1,"val":0,"str":"second","ext_list":[]}
                    ]);
                }
            }
            replace_reply(&mut fixture["transcript"][at], reply);
            cut_after(&mut fixture, at);
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("replays.sqlite3");
            let run = replay(&fixture, &Journal::new(&path), false).await;
            assert_eq!(run.result.kind, Kind::Failed, "{change}");
            assert_eq!(run.commands, vec![19906, 19902]);
            assert_eq!(run.result.done, 0);
            assert!(!path.exists());
        }
    }
    #[tokio::test]
    async fn native_empty_champion_host_never_falls_back_for_likes_or_collection() {
        for mode in ["normal", "collect-only", "both"] {
            let mut fixture = case(mode);
            let at = find_step(&fixture, 19902, 0);
            let mut reply = fixture["transcript"][at]["reply"].clone();
            reply["replay_list"][0]["combat_type"] = json!(31);
            reply["replay_list"][0]["ext"] = json!([{"key":1,"val":0,"str":"","ext_list":[]}]);
            assert_eq!(reply["replay_list"][0]["a_srv_id"], "fixture");
            replace_reply(&mut fixture["transcript"][at], reply);
            cut_after(&mut fixture, at);
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("replays.sqlite3");
            let run = replay(&fixture, &Journal::new(&path), false).await;
            assert_eq!(run.result.kind, Kind::Failed, "{mode}");
            assert_eq!(run.result.done, 0);
            assert_eq!(run.commands, vec![19906, 19902], "{mode}");
            assert!(!path.exists(), "{mode}: no permit or write may be created");
            assert_eq!(run.unused, 0);
        }
    }
    #[tokio::test]
    async fn native_empty_champion_host_in_existing_collections_stops_before_permit() {
        let mut fixture = case("collect-only");
        let hall = fixture["transcript"][find_step(&fixture, 19902, 0)]["reply"].clone();
        let mut invalid = hall["replay_list"][1].clone();
        invalid["combat_type"] = json!(31);
        invalid["is_collect"] = json!(1);
        invalid["ext"] = json!([{"key":1,"val":0,"str":"","ext_list":[]}]);
        let at = find_step(&fixture, 19901, 0);
        replace_reply(
            &mut fixture["transcript"][at],
            json!({"type":99,"replay_list":[invalid]}),
        );
        cut_after(&mut fixture, at);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("replays.sqlite3");
        let run = replay(&fixture, &Journal::new(&path), false).await;
        assert_eq!(run.result.kind, Kind::Failed);
        assert_eq!(run.result.done, 0);
        assert_eq!(run.commands, vec![19906, 19902, 19901]);
        assert!(!path.exists());
        assert_eq!(run.unused, 0);
    }
    #[tokio::test]
    async fn native_short_nonfinal_page_never_skips_the_unseen_two_through_thirty_gap() {
        let original = case("second-page");
        let first_at = find_step(&original, 19902, 0);
        let second_at = find_step(&original, 19902, 1);
        let mut first = original["transcript"][first_at].clone();
        let mut second = original["transcript"][second_at].clone();
        for step in [&mut first, &mut second] {
            let mut reply = step["reply"].clone();
            reply["len"] = json!(31);
            reply["replay_list"].as_array_mut().unwrap().truncate(1);
            reply["replay_list"][0]["flag"] = json!(1);
            replace_reply(step, reply);
        }
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        assert!(page(&codec, Read::Hall(1), first["reply"].clone()).is_err());
        assert!(page(&codec, Read::Hall(31), second["reply"].clone()).is_ok());
        for (like, collect) in [(true, false), (false, true), (true, true)] {
            let fixture = json!({
                "options":{"like":like,"collect":collect,"max_like":3,"dry_run":false},
                "transcript":[original["transcript"][0],first,second]
            });
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("replays.sqlite3");
            let run = replay(&fixture, &Journal::new(&path), false).await;
            assert_eq!(run.result.kind, Kind::Failed);
            assert_eq!(run.result.done, 0);
            assert_eq!(run.commands, vec![19906, 19902]);
            assert_eq!(
                run.unused, 1,
                "the gapped start31 page must not be requested"
            );
            assert!(!path.exists());
        }
    }
    #[tokio::test]
    async fn unknown_restart_blocks_all_new_writes_but_still_allows_readonly_inspection() {
        for cause in [
            "partial",
            "no-progress",
            "wrong-target",
            "cross-day",
            "changed-role",
            "stopped",
            "collect-no-progress",
            "collect-wrong-ack",
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("replays.sqlite3");
            let first = replay(&case(cause), &Journal::new(&path), false).await;
            assert_eq!(first.result.kind, Kind::Failed, "{cause}");
            let original = states(&path);
            let retry = replay(&case("normal"), &Journal::new(&path), false).await;
            assert_eq!(retry.result.kind, Kind::Failed, "{cause}");
            assert!(
                retry.commands.is_empty(),
                "{cause}: must stop before all replay reads/writes"
            );
            assert_eq!(states(&path), original);
            let inspection = replay(&case("preview"), &Journal::new(&path), false).await;
            assert_eq!(
                inspection.result.kind,
                Kind::Queried,
                "{cause}: {}",
                inspection.result.detail
            );
            assert_eq!(inspection.commands, vec![19906, 19902]);
            assert_eq!(states(&path), original);
        }
    }
    #[tokio::test]
    async fn stop_before_start_never_queries_or_creates_a_receipt() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("replays.sqlite3");
        let run = replay(&case("normal"), &Journal::new(&path), true).await;
        assert_eq!(run.result.kind, Kind::Failed);
        assert_eq!(run.result.done, 0);
        assert!(run.commands.is_empty());
        assert!(!path.exists());
    }
}
