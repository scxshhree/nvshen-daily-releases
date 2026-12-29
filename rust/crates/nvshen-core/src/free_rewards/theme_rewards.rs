//! Advertised native theme free rewards; premium purchase and draw routes are absent.
use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    codec::{Codec, Field},
    login::{gateway::Role, Channel},
    receipts::FreeAction,
    run_scope::Constraints,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Group {
    function_id: u32,
    group_id: u8,
    holiday_id: u32,
    partner_name: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Config {
    schema: u8,
    groups: Vec<Group>,
    charge_ids: Vec<u32>,
    sources: BTreeMap<String, String>,
}
struct Rules {
    groups: BTreeMap<u32, Group>,
    charges: BTreeSet<u32>,
}
fn rules() -> Result<&'static Rules, String> {
    static RULES: OnceLock<Result<Rules, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let config: Config =
                serde_json::from_str(include_str!("../../../../data/theme-reward-rules.json"))
                    .map_err(|_| "主题原生组和充值配置不完整")?;
            let mut groups = BTreeMap::new();
            let mut ids = BTreeSet::new();
            let mut holidays = BTreeSet::new();
            if config.schema != 1
                || config.groups.is_empty()
                || config.charge_ids.is_empty()
                || config.sources.is_empty()
            {
                return Err("主题原生组和充值配置缺失".into());
            }
            for row in config.groups {
                if row.group_id == 0
                    || row.function_id == 0
                    || row.holiday_id == 0
                    || row.partner_name.is_empty()
                    || !ids.insert(row.group_id)
                    || !holidays.insert(row.holiday_id)
                    || groups.insert(row.function_id, row).is_some()
                {
                    return Err("主题原生组配置身份无效或重复".into());
                }
            }
            let charges: BTreeSet<_> = config.charge_ids.iter().copied().collect();
            if charges.contains(&0) || charges.len() != config.charge_ids.len() {
                return Err("主题充值编号配置无效或重复".into());
            }
            Ok(Rules { groups, charges })
        })
        .as_ref()
        .map_err(Clone::clone)
}
pub(crate) fn valid_group(group: u32) -> bool {
    u8::try_from(group)
        .ok()
        .filter(|group| *group > 0)
        .is_some_and(|group| {
            rules().is_ok_and(|rules| rules.groups.values().any(|row| row.group_id == group))
        })
}
#[derive(Clone, Copy)]
enum Read {
    Catalog,
    Expiry(u8),
    Stars(u8),
    Gifts(u8),
}
impl Read {
    fn command(self) -> u16 {
        match self {
            Self::Catalog => 16601,
            Self::Expiry(_) => 30400,
            Self::Stars(_) => 30401,
            Self::Gifts(_) => 30416,
        }
    }
    fn values(self) -> Value {
        match self {
            Self::Catalog => json!({}),
            Self::Expiry(group) | Self::Stars(group) | Self::Gifts(group) => {
                json!({"group_id":group})
            }
        }
    }
}
fn fields_valid(fields: &[Field], value: &Value, depth: usize) -> Result<(), String> {
    let object = value.as_object().ok_or("主题回包对象缺失")?;
    if depth > 32
        || object.len() != fields.len()
        || fields.iter().any(|field| !object.contains_key(&field.name))
    {
        return Err("主题回包字段缺失或含未知字段".into());
    }
    for field in fields {
        let value = &object[&field.name];
        let valid = match field.kind.as_str() {
            "uint8" => value
                .as_u64()
                .is_some_and(|value| u8::try_from(value).is_ok()),
            "uint16" => value
                .as_u64()
                .is_some_and(|value| u16::try_from(value).is_ok()),
            "uint32" => value
                .as_u64()
                .is_some_and(|value| u32::try_from(value).is_ok()),
            "int32" => value
                .as_i64()
                .is_some_and(|value| i32::try_from(value).is_ok()),
            "string" => value.as_str().is_some_and(|value| value.len() <= 65535),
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
            return Err(format!("主题字段 {} 类型或范围无效", field.name));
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
            .ok_or("主题原生协议字段表缺失")?,
        value,
        0,
    )
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct Stamp {
    bid: u32,
    camp_id: u32,
    cli_type: u32,
    panel_type: u8,
}
#[derive(Clone)]
struct Event {
    group: Group,
    stamp: Stamp,
}
struct Catalog {
    stamp: Vec<Stamp>,
    events: Vec<Event>,
}
fn catalog(codec: &Codec, value: &Value) -> Result<Catalog, String> {
    schema(codec, 16601, value)?;
    let rules = rules()?;
    let mut seen = BTreeSet::new();
    let mut groups = BTreeSet::new();
    let mut stamps = vec![];
    let mut events = vec![];
    for value in value["holiday_list"].as_array().unwrap() {
        let stamp: Stamp =
            serde_json::from_value(json!({"bid":value["bid"],"camp_id":value["camp_id"],
            "cli_type":value["cli_type"],"panel_type":value["panel_type"]}))
            .map_err(|_| "主题目录身份不完整")?;
        if stamp.bid == 0 || !seen.insert(stamp.bid) {
            return Err("当前活动目录编号无效或重复".into());
        }
        if let Some(group) = rules.groups.get(&stamp.cli_type) {
            if group.holiday_id != stamp.bid || !groups.insert(group.group_id) {
                return Err("当前主题入口、活动编号或组身份不匹配".into());
            }
            events.push(Event {
                group: group.clone(),
                stamp: stamp.clone(),
            });
        } else if rules
            .groups
            .values()
            .any(|group| group.holiday_id == stamp.bid)
        {
            return Err("当前主题活动编号对应了其他入口类型".into());
        }
        stamps.push(stamp);
    }
    stamps.sort();
    events.sort_by_key(|event| event.group.group_id);
    Ok(Catalog {
        stamp: stamps,
        events,
    })
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PremiumItem {
    own_itemid: u32,
    own_num: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Star {
    star: u32,
    free_itemid: u32,
    free_num: u32,
    free_state: u8,
    own_award_list: Vec<PremiumItem>,
    chagerid: u32,
    buy_state: u32,
    buy_times: u8,
    limit_buy: u8,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Stars {
    partner_star: u8,
    award_list: Vec<Star>,
}
fn stars(value: Value) -> Result<Stars, String> {
    let mut state: Stars =
        serde_json::from_value(value).map_err(|_| "主题升星及付费档位状态不完整")?;
    let mut seen = BTreeSet::new();
    for row in &state.award_list {
        if row.star == 0
            || row.star > 255
            || !seen.insert(row.star)
            || row.free_state > 2
            || row.buy_state > 2
            || row.buy_times > row.limit_buy
            || row.free_state == 1 && (row.free_itemid == 0 || row.free_num == 0)
            || row
                .own_award_list
                .iter()
                .any(|item| item.own_itemid == 0 || item.own_num == 0)
        {
            return Err("主题星级、奖励内容或付费状态无效或重复".into());
        }
    }
    state.award_list.sort_by_key(|row| row.star);
    Ok(state)
}
impl Stars {
    fn ready(&self) -> Vec<u32> {
        self.award_list
            .iter()
            .filter(|row| row.free_state == 1)
            .map(|row| row.star)
            .collect()
    }
    fn expected(&self, star: u32) -> Result<Self, String> {
        let mut state = self.clone();
        state
            .award_list
            .iter_mut()
            .find(|row| row.star == star && row.free_state == 1)
            .ok_or("主题目标星级当前不可免费领取")?
            .free_state = 2;
        Ok(state)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Item {
    item_id: u32,
    num: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Gift {
    id: u32,
    limit: u8,
    cnt: u8,
    price: u32,
    rewards: Vec<Item>,
    name: String,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Gifts {
    gift_list: Vec<Gift>,
}
fn gifts(value: Value) -> Result<Gifts, String> {
    let mut state: Gifts =
        serde_json::from_value(value).map_err(|_| "主题礼包价格、次数或内容不完整")?;
    let mut seen = BTreeSet::new();
    for row in &state.gift_list {
        if !seen.insert(row.id)
            || row.cnt > row.limit
            || row.id == 0 && row.price != 0
            || row
                .rewards
                .iter()
                .any(|item| item.item_id == 0 || item.num == 0)
        {
            return Err("主题礼包编号、次数或奖励内容无效或重复".into());
        }
    }
    state.gift_list.sort_by_key(|row| row.id);
    Ok(state)
}
impl Gifts {
    fn ready(&self) -> Result<Vec<u32>, String> {
        let rules = rules()?;
        let mut result = vec![];
        for row in &self.gift_list {
            if row.price == 0 && row.cnt < row.limit && !rules.charges.contains(&row.id) {
                if row.rewards.is_empty() {
                    return Err("主题免费礼包奖励内容缺失，未领取".into());
                }
                result.push(row.id);
            }
        }
        Ok(result)
    }
    fn expected(&self, id: u32) -> Result<Self, String> {
        if self.ready()?.as_slice() != [id] {
            return Err("主题免费礼包不能唯一定位，未猜测领取对象".into());
        }
        let mut result = self.clone();
        let row = result
            .gift_list
            .iter_mut()
            .find(|row| row.id == id)
            .ok_or("主题免费礼包身份缺失")?;
        row.cnt = row.cnt.checked_add(1).ok_or("主题免费礼包次数越界")?;
        Ok(result)
    }
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Expiry {
    end_time: u32,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    code: u8,
    msg: String,
}
fn info(label: impl Into<String>, detail: impl Into<String>, ready: bool) -> Observation {
    Observation {
        label: label.into(),
        state: if ready {
            ObservationState::Ready
        } else {
            ObservationState::Info
        },
        detail: detail.into(),
    }
}
fn cycle(event: &Event, expiry: u32) -> String {
    format!(
        "theme-group-{}-holiday-{}-campaign-{}-end-{expiry}",
        event.group.group_id, event.stamp.bid, event.stamp.camp_id
    )
}
struct Scope {
    started: i64,
    epoch: u64,
    catalog: Vec<Stamp>,
    expires_at: Option<u32>,
}
impl Engine<'_> {
    async fn theme_role(&self, role: &Role) -> Result<(), String> {
        self.check()?;
        if role.rid == 0
            || !crate::login::directory::valid_server_id(&role.server_id)
            || role.name.is_empty()
        {
            return Err("主题奖励所选角色身份不完整".into());
        }
        let packet = self
            .session
            .latest_role()
            .await
            .ok_or("主题奖励缺少当前连接角色资料")?;
        if !packet.tail.is_empty() {
            return Err("主题奖励当前角色资料含未知字段".into());
        }
        let value = packet.data.as_ref().ok_or("主题奖励当前角色资料不完整")?;
        schema(&self.codec, 10301, value)?;
        if value["rid"].as_u64() != Some(role.rid.into())
            || value["srv_id"].as_str() != Some(role.server_id.as_str())
            || value["name"].as_str() != Some(role.name.as_str())
        {
            return Err("主题奖励当前连接角色已变化".into());
        }
        self.check()
    }
    async fn theme_scope(
        &self,
        scope: &Scope,
        role: &Role,
        expiry: Option<u32>,
    ) -> Result<i64, String> {
        self.theme_role(role).await?;
        let now = self.same_day(scope.started).await?;
        if self.session.activity_epoch() != scope.epoch {
            return Err("主题奖励活动目录已热更新，未继续领取".into());
        }
        if expiry.is_some_and(|end| i64::from(end) <= now)
            || scope.expires_at.is_some_and(|end| i64::from(end) <= now)
        {
            return Err("主题活动已结束，未继续领取".into());
        }
        self.check()?;
        Ok(now)
    }
    async fn theme_read(
        &self,
        scope: &Scope,
        role: &Role,
        read: Read,
        result: &mut ResultSummary,
    ) -> Result<Value, String> {
        self.theme_scope(scope, role, None).await?;
        let index = result.evidence.len();
        result.evidence.push(json!({"command":read.command(),"values":read.values(),"queried":true,"confirmed":false}));
        let work = async {
            let value = self.read_values(read.command(), read.values()).await?;
            result.evidence[index]["reply"] = value.clone();
            schema(&self.codec, read.command(), &value)?;
            self.theme_scope(scope, role, None).await?;
            result.evidence[index]["confirmed"] = json!(true);
            Ok(value)
        }
        .await;
        if let Err(cause) = &work {
            result.evidence[index]["error"] = json!(cause);
        }
        work
    }
    async fn theme_context(
        &self,
        scope: &Scope,
        role: &Role,
        event: &Event,
        expiry: u32,
        result: &mut ResultSummary,
    ) -> Result<i64, String> {
        self.theme_scope(scope, role, Some(expiry)).await?;
        let current = catalog(
            &self.codec,
            &self.theme_read(scope, role, Read::Catalog, result).await?,
        )?;
        if current.stamp != scope.catalog
            || !current
                .events
                .iter()
                .any(|row| row.group.group_id == event.group.group_id && row.stamp == event.stamp)
        {
            return Err("主题活动目录、组或活动期次已变化，未继续领取".into());
        }
        let end: Expiry = serde_json::from_value(
            self.theme_read(scope, role, Read::Expiry(event.group.group_id), result)
                .await?,
        )
        .map_err(|_| "主题活动截止时间不完整")?;
        if end.end_time != expiry {
            return Err("主题活动截止期次已变化，未继续领取".into());
        }
        self.theme_scope(scope, role, Some(expiry)).await
    }
    pub async fn theme_rewards(&self, dry: bool, role: &Role, channel: Channel) -> ResultSummary {
        if self.composite.as_ref().is_some_and(|track|track.scope().stage().phase==crate::festivalclaim::Phase::ThemeGift){return self.theme_composite_gifts(dry,role).await;}
        let mut result = ResultSummary::new("ts");
        let mut pending = BTreeSet::new();
        let mut groups = 0;
        let mut unavailable = 0;
        let mut ambiguous = false;
        let work=async {
            rules()?;
            if !dry {self.receipt_journal().ensure_clear_with_approval(self.identity,"ts",self.full_approval)?;}
            let started=self.clock().await?;
            let wire_scope=self.mutation_scope(role,started)?;
            self.theme_role(role).await?;
            let mut scope=Scope {started,epoch:self.session.activity_epoch(),catalog:vec![],expires_at:None};
            let current=catalog(&self.codec,&self.theme_read(&scope,role,Read::Catalog,&mut result).await?)?;
            scope.catalog=current.stamp;
            groups=current.events.len();
            result.evidence.push(json!({"kind":"theme-scope","role":{"rid":role.rid,"serverId":role.server_id,"name":role.name},
                "channel":channel.id(),"catalog":scope.catalog,"groups":groups,"dryRun":dry}));
            if groups==0 {
                result.kind=Kind::Deferred;
                result.observations.push(info("升星免費獎勵","当前活动目录没有原生主题组，未扫描未开放活动",false));
                return Ok(());
            }
            for event in current.events {
                let group=event.group.group_id;
                if self.composite.as_ref().is_some_and(|track|!matches!(track.scope().stage().route,crate::festivalclaim::Route::Theme{group:held}if held==group)){continue;}
                let expiry:Expiry=serde_json::from_value(self.theme_read(&scope,role,Read::Expiry(group),&mut result).await?)
                    .map_err(|_|"主题活动截止时间不完整")?;
                if i64::from(expiry.end_time)<=self.theme_scope(&scope,role,None).await? {
                    unavailable+=1;
                    result.observations.push(info(&event.group.partner_name,"当前主题活动未开放或已结束，未查询奖励或领取",false));
                    continue;
                }
                let expiry=expiry.end_time;
                scope.expires_at=Some(scope.expires_at.map_or(expiry,|bound|bound.min(expiry)));
                let mut state=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
                let ready=if self.composite.as_ref().is_some_and(|track|track.scope().stage().phase==crate::festivalclaim::Phase::ThemeGift){Vec::new()}else{state.ready()};
                for star in &ready {pending.insert(format!("{group}-star-{star}"));}
                let stars_observation=result.observations.len();
                result.observations.push(info(format!("{} · 免费升星",event.group.partner_name),
                    format!("主题伙伴历史星级 {}；当前可领 {} 档；付费档不操作",state.partner_star,ready.len()),!ready.is_empty()));
                if !dry {
                    for star in ready {
                        self.theme_context(&scope,role,&event,expiry,&mut result).await?;
                        let before=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
                        if before!=state {return Err("主题免费或付费升星状态在领取前变化，未发送".into());}
                        let expected=before.expected(star)?;
                        let now=self.theme_scope(&scope,role,Some(expiry)).await?;
                        let proof=json!({"event":event.stamp,"expiry":expiry,"stars":before});
                        let composite_inventory=self.composite_baseline(role).await?;
                        let mut constraints=Constraints::role_day();
                        constraints.pin_catalog(scope.epoch)?;
                        constraints.bound_absolute_expiry(scope.expires_at.unwrap())?;
                        #[cfg(test)]
                        tests::durable_boundary(false);
                        let mut permit=self.receipt_journal().reserve(self.identity,FreeAction::ThemeStar(group.into(),star),&cycle(&event,expiry),now,&proof)?;
                        #[cfg(test)]
                        tests::durable_boundary(true);
                        permit.prepare_send(now)?;
                        let preflight=async {
                            self.theme_context(&scope,role,&event,expiry,&mut result).await?;
                            let fresh=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
                            if fresh!=before {return Err("主题免费或付费升星状态在保留期间变化，未发送".into());}
                            self.theme_scope(&scope,role,Some(expiry)).await?;
                            self.mutation_guard(&wire_scope,&constraints).await
                        }.await;
                        let guard=match preflight {
                            Ok(guard)=>guard,
                            Err(cause)=>{
                                permit.cancel_prepared_unsent()?;
                                result.evidence.push(json!({"command":30402,"attempted":false,"prepared":true,"notSent":true,"reason":cause}));
                                return Err(cause);
                            }
                        };
                        let index=result.evidence.len();
                        result.evidence.push(json!({"command":30402,"values":{"group_id":group,"star":star},"attempted":true,"confirmed":false}));
                        let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                            Ok(packet)=>packet,
                            Err(cause)=>{result.evidence[index]["notSent"]=json!(cause.not_sent);return Err(cause.detail);}
                        };
                        let composite_ack=packet.clone();
                        let ack:Ack=serde_json::from_value(Self::ack(packet)?)
                            .map_err(|_|"主题升星领取应答不完整，未重发")?;
                        self.theme_scope(&scope,role,Some(expiry)).await?;
                        if ack.code==0 {permit.reject(&json!({"ack":ack}))?;return Err("主题免费升星奖励被拒绝，未重发".into());}
                        if ack.code!=1 {return Err("主题免费升星应答未确认，未重发".into());}
                        let after=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
                        self.theme_context(&scope,role,&event,expiry,&mut result).await?;
                        if after!=expected {return Err("主题目标免费奖励、其他星级或付费状态未独立确认，未重发".into());}
                        let reward=before.award_list.iter().find(|row|row.star==star).ok_or("原主题星级奖励缺失")?;
                        let awards=std::collections::BTreeMap::from([(reward.free_itemid,u64::from(reward.free_num))]);
                        let delivery=self.composite_credit(&composite_inventory,role,&composite_ack,&awards).await?;
                        let mut confirmation=json!({"before":proof,"ack":ack,"after":after});if let Some(delivery)=delivery{confirmation["compositeDelivery"]=delivery;}
                        permit.confirm(&confirmation)?;
                        result.evidence[index]["confirmed"]=json!(true);
                        result.evidence[index]["after"]=json!(after);
                        state=after;result.done+=1;
                        pending.remove(&format!("{group}-star-{star}"));
                        result.observations[stars_observation]=info(format!("{} · 免费升星",event.group.partner_name),
                            format!("主题伙伴历史星级 {}；当前可领 {} 档；付费档不操作",state.partner_star,state.ready().len()),
                            !state.ready().is_empty());
                    }
                }
                self.theme_scope(&scope,role,Some(expiry)).await?;
                if self.composite.as_ref().is_some_and(|track|track.scope().stage().phase==crate::festivalclaim::Phase::ThemeStar){self.theme_context(&scope,role,&event,expiry,&mut result).await?;continue;}
                let mut gift_state=gifts(self.theme_read(&scope,role,Read::Gifts(group),&mut result).await?)?;
                let ready=gift_state.ready()?;
                for id in &ready {pending.insert(format!("{group}-gift-{id}"));}
                let paid=gift_state.gift_list.iter().filter(|row|rules().unwrap().charges.contains(&row.id) || row.price>0).count();
                let gifts_observation=result.observations.len();
                result.observations.push(info(format!("{} · 免费礼包",event.group.partner_name),
                    format!("核对原生充值表后可免费领取 {} 项；付费或非零标价 {} 项不操作",ready.len(),paid),!ready.is_empty()));
                if ready.len()>1 {
                    ambiguous=true;
                    result.observations.push(Observation {label:format!("{} · 礼包待确认",event.group.partner_name),
                        state:ObservationState::Pending,detail:"原生接口不带礼包编号，多个免费项不能唯一定位，未猜测领取".into()});
                }else if let Some(&id)=ready.first().filter(|_|!dry) {
                    self.theme_context(&scope,role,&event,expiry,&mut result).await?;
                    let fresh_stars=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
                    let before=gifts(self.theme_read(&scope,role,Read::Gifts(group),&mut result).await?)?;
                    if before!=gift_state || fresh_stars!=state {return Err("主题礼包价格、次数或星级状态在领取前变化，未发送".into());}
                    let expected=before.expected(id)?;
                    let count=before.gift_list.iter().find(|row|row.id==id).unwrap().cnt;
                    let now=self.theme_scope(&scope,role,Some(expiry)).await?;
                    let receipt_cycle=format!("{}-gift-{id}-count-{count}",cycle(&event,expiry));
                    let proof=json!({"event":event.stamp,"expiry":expiry,"stars":state,"gifts":before,"freeGiftId":id});
                    let composite_inventory=self.composite_baseline(role).await?;
                    let mut constraints=Constraints::role_day();
                    constraints.pin_catalog(scope.epoch)?;
                    constraints.bound_absolute_expiry(scope.expires_at.unwrap())?;
                    #[cfg(test)]
                    tests::durable_boundary(false);
                    let mut permit=self.receipt_journal().reserve(self.identity,FreeAction::ThemeGift(group.into()),&receipt_cycle,now,&proof)?;
                    #[cfg(test)]
                    tests::durable_boundary(true);
                    permit.prepare_send(now)?;
                    let preflight=async {
                        self.theme_context(&scope,role,&event,expiry,&mut result).await?;
                        let fresh_stars=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
                        let fresh=gifts(self.theme_read(&scope,role,Read::Gifts(group),&mut result).await?)?;
                        if fresh!=before || fresh_stars!=state {return Err("主题礼包价格、次数或升星状态在保留期间变化，未发送".into());}
                        fresh.expected(id)?;
                        self.theme_scope(&scope,role,Some(expiry)).await?;
                        self.mutation_guard(&wire_scope,&constraints).await
                    }.await;
                    let guard=match preflight {
                        Ok(guard)=>guard,
                        Err(cause)=>{
                            permit.cancel_prepared_unsent()?;
                            result.evidence.push(json!({"command":30417,"attempted":false,"prepared":true,"notSent":true,"reason":cause}));
                            return Err(cause);
                        }
                    };
                    let index=result.evidence.len();
                    result.evidence.push(json!({"command":30417,"values":{"group_id":group},"freeGiftId":id,"attempted":true,"confirmed":false}));
                    let packet=match permit.send_prepared_guarded(self.session,&guard,self.cancel).await {
                        Ok(packet)=>packet,
                        Err(cause)=>{result.evidence[index]["notSent"]=json!(cause.not_sent);return Err(cause.detail);}
                    };
                    let composite_ack=packet.clone();
                    let ack:Ack=serde_json::from_value(Self::ack(packet)?)
                        .map_err(|_|"主题免费礼包应答不完整，未重发")?;
                    self.theme_scope(&scope,role,Some(expiry)).await?;
                    if ack.code==0 {permit.reject(&json!({"ack":ack}))?;return Err("主题免费礼包被拒绝，未重发".into());}
                    if ack.code!=1 {return Err("主题免费礼包应答未确认，未重发".into());}
                    let after=gifts(self.theme_read(&scope,role,Read::Gifts(group),&mut result).await?)?;
                    let after_stars=stars(self.theme_read(&scope,role,Read::Stars(group),&mut result).await?)?;
                    self.theme_context(&scope,role,&event,expiry,&mut result).await?;
                    if after!=expected || after_stars!=state {return Err("主题唯一免费礼包次数、其他礼包或升星付费状态未独立确认，未重发".into());}
                    let reward=before.gift_list.iter().find(|row|row.id==id).ok_or("原主题免费礼包缺失")?;let mut awards=std::collections::BTreeMap::<u32,u64>::new();
                    for item in &reward.rewards{let total=awards.entry(item.item_id).or_default();*total=total.checked_add(u64::from(item.num)).ok_or("原主题奖励溢出")?;}
                    let delivery=self.composite_credit(&composite_inventory,role,&composite_ack,&awards).await?;
                    let mut confirmation=json!({"before":proof,"ack":ack,"after":after,"afterStars":after_stars});if let Some(delivery)=delivery{confirmation["compositeDelivery"]=delivery;}
                    permit.confirm(&confirmation)?;
                    result.evidence[index]["confirmed"]=json!(true);
                    result.evidence[index]["after"]=json!(after);
                    gift_state=after;result.done+=1;
                    pending.remove(&format!("{group}-gift-{id}"));
                    for id in gift_state.ready()? {pending.insert(format!("{group}-gift-{id}"));}
                    let left=gift_state.ready()?.len();
                    result.observations[gifts_observation]=info(format!("{} · 免费礼包",event.group.partner_name),
                        format!("核对原生充值表后可免费领取 {left} 项；付费或非零标价 {paid} 项不操作"),left>0);
                }
                self.theme_context(&scope,role,&event,expiry,&mut result).await?;
            }
            self.theme_scope(&scope,role,None).await?;
            result.kind=if dry {Kind::Queried}else if ambiguous && result.done==0 || unavailable==groups {Kind::Deferred}
                else if !pending.is_empty() {Kind::Pending}else if result.done>0 {Kind::Completed}else{Kind::Ready};
            self.daily_remaining("ts",pending.len())?;
            Ok::<(),String>(())
        }.await;
        self.daily_end("ts",work.is_ok());
        result.remaining_rewards = pending.len();
        result.evidence.push(
            json!({"groups":groups,"unavailableGroups":unavailable,"remaining":pending,
            "confirmedActions":result.done,"dryRun":dry,"paidRequests":0}),
        );
        let detail=format!("升星免費獎勵：检查 {groups} 个当前主题组，确认领取 {} 项，仍可领 {} 项；未购买、激活或抽取",result.done,result.remaining_rewards);
        match work {
            Ok(()) => {
                result.detail = detail;
                result
            }
            Err(cause) => result.failed(format!("{detail}；{cause}")),
        }
    }
}
#[path="festivalclaim_theme.rs"]
mod composite_festivalclaim;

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
    use std::{
        path::Path,
        sync::{Arc, Mutex},
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;
    const NOW: i64 = 1793621877;
    fn contract() -> &'static Value {
        static CONTRACT: OnceLock<Value> = OnceLock::new();
        CONTRACT.get_or_init(|| {
            serde_json::from_str(include_str!("../../../../data/theme-reward-contract.json"))
                .unwrap()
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
            level: 1,
        }
    }
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum GiftMode {
        #[default]
        Normal,
        PaidOnly,
        KnownChargeZero,
        UnknownPositivePrice,
        PositiveFreeId,
        Used,
        Ambiguous,
        EmptyRewards,
        LimitTwo,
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
        WrongAck,
        WrongRole,
        WrongServer,
        WrongName,
        RoleTail,
        RoleTruncated,
        NewDay,
        ClockBack,
        Epoch,
        CatalogCampaign,
        CatalogRemoved,
        ExpiryChanged,
        ExpiryPassed,
        StarPremium,
        StarNoProgress,
        OtherStar,
        PartnerStar,
        FreeRewardChanged,
        GiftPaidPrice,
        GiftPaidCount,
        GiftWrongRow,
        GiftJump,
        GiftNoProgress,
        StarChangedOnGift,
        GiftRewardChanged,
        PreGiftPrice,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum InitialRole {
        #[default]
        Good,
        Missing,
        Truncated,
        Tail,
        WrongName,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum WaitChange {
        Role,
        Day,
        Epoch,
        Expiry,
        ExtendedExpiry,
        Campaign,
        StarFree,
        StarPremium,
        GiftPrice,
        GiftPaidCount,
        GiftReward,
        OtherGroup,
        Stable,
    }
    #[derive(Clone, Debug)]
    struct Scenario {
        dry: bool,
        no_themes: bool,
        wrong_catalog: bool,
        reverse_catalog: bool,
        duplicate_catalog: bool,
        second_group: bool,
        second_expired: bool,
        expired: bool,
        star_ready: bool,
        two_stars: bool,
        bad_star: bool,
        bad_reward: bool,
        overflow_star: bool,
        gifts: GiftMode,
        initial_role: InitialRole,
        pre_cancel: bool,
        fault: Fault,
        at: u16,
        occurrence: usize,
        reject_ack: bool,
        wait: Option<(bool, WaitChange)>,
    }
    impl Default for Scenario {
        fn default() -> Self {
            Self {
                dry: false,
                no_themes: false,
                wrong_catalog: false,
                reverse_catalog: false,
                duplicate_catalog: false,
                second_group: false,
                second_expired: false,
                expired: false,
                star_ready: true,
                two_stars: false,
                bad_star: false,
                bad_reward: false,
                overflow_star: false,
                gifts: GiftMode::Normal,
                initial_role: InitialRole::Good,
                pre_cancel: false,
                fault: Fault::None,
                at: 30402,
                occurrence: 1,
                reject_ack: false,
                wait: None,
            }
        }
    }
    struct Outcome {
        result: ResultSummary,
        calls: Vec<(u16, Value)>,
        connected: bool,
        rejected_acks_sent: Vec<u16>,
    }
    fn commands(outcome: &Outcome) -> Vec<u16> {
        outcome.calls.iter().map(|(command, _)| *command).collect()
    }
    fn business_commands(outcome: &Outcome) -> Vec<u16> {
        commands(outcome)
            .into_iter()
            .filter(|command| *command != 1199)
            .collect()
    }
    fn writes(outcome: &Outcome) -> Vec<(u16, Value)> {
        outcome
            .calls
            .iter()
            .filter(|(command, _)| [30402, 30417].contains(command))
            .cloned()
            .collect()
    }
    async fn send_value(
        stream: &mut tokio::net::TcpStream,
        codec: &Codec,
        command: u16,
        value: &Value,
    ) -> bool {
        let body =
            codec::encode_fields(&codec.schema.recv[&command.to_string()], value, 0).unwrap();
        stream
            .write_all(&codec::frame(command, &body).unwrap())
            .await
            .is_ok()
    }
    async fn run(scenario: Scenario, path: &Path) -> Outcome {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let calls = Arc::new(Mutex::new(vec![]));
        let seen = calls.clone();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server_scenario = scenario.clone();
        let server_path = path.to_path_buf();
        let rejected_acks_sent = Arc::new(Mutex::new(vec![]));
        let server_rejected_acks = rejected_acks_sent.clone();
        let wait = scenario.wait;
        let journal = Journal::new(path);
        if wait.is_some() {
            let mut seed = journal
                .reserve(
                    &identity(),
                    FreeAction::Sign,
                    "schema-only",
                    NOW,
                    &json!({"synthetic":true}),
                )
                .unwrap();
            seed.cancel_unsent().unwrap();
        }
        let lock_path = path.to_path_buf();
        let (lock_start, start_lock) = std::sync::mpsc::channel();
        let (lock_held, wait_lock) = std::sync::mpsc::channel();
        let (lock_release, release_lock) = std::sync::mpsc::channel();
        let (signal, mut started) = tokio::sync::oneshot::channel();
        let lock_thread = wait.map(|_| {
            std::thread::spawn(move || {
                if start_lock.recv().is_err() {
                    return;
                }
                let db = rusqlite::Connection::open(lock_path).unwrap();
                db.execute_batch("BEGIN IMMEDIATE").unwrap();
                lock_held.send(()).unwrap();
                signal.send(()).unwrap();
                let _ = release_lock.recv();
                db.execute_batch("COMMIT").unwrap();
            })
        });
        let server = tokio::spawn(async move {
            let scenario = server_scenario;
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            if stream.read_exact(&mut preamble).await.is_err() {
                return;
            }
            assert_eq!(preamble, crate::transport::PREAMBLE);
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut catalog = fixture(16601);
            if scenario.no_themes {
                catalog["holiday_list"] = json!([]);
            }
            if scenario.wrong_catalog {
                catalog["holiday_list"][0]["bid"] = json!(1);
            }
            if scenario.reverse_catalog {
                catalog["holiday_list"][0]["cli_type"] = json!(1);
            }
            if scenario.duplicate_catalog {
                let row = catalog["holiday_list"][0].clone();
                catalog["holiday_list"].as_array_mut().unwrap().push(row);
            }
            if scenario.second_group {
                let mut row = catalog["holiday_list"][0].clone();
                row["bid"] = json!(997018);
                row["cli_type"] = json!(634);
                row["camp_id"] = json!(102);
                catalog["holiday_list"].as_array_mut().unwrap().push(row);
            }
            let mut states = BTreeMap::new();
            let mut gift_states = BTreeMap::new();
            for group in [3u8, 7] {
                let mut state = fixture(30401);
                if !scenario.star_ready {
                    state["award_list"][0]["free_state"] = json!(2);
                }
                if scenario.two_stars {
                    state["award_list"][1]["free_state"] = json!(1);
                }
                if scenario.bad_star {
                    state["award_list"][0]["free_state"] = json!(3);
                }
                if scenario.bad_reward {
                    state["award_list"][0]["free_num"] = json!(0);
                }
                if scenario.overflow_star {
                    state["award_list"][0]["star"] = json!(256);
                }
                states.insert(group, state);
                let mut gifts = fixture(30416);
                match scenario.gifts {
                    GiftMode::PaidOnly => {
                        gifts["gift_list"] = json!([gifts["gift_list"][1].clone()])
                    }
                    GiftMode::KnownChargeZero => {
                        let mut row = gifts["gift_list"][0].clone();
                        row["id"] = json!(3);
                        gifts["gift_list"] = json!([row]);
                    }
                    GiftMode::UnknownPositivePrice => {
                        gifts["gift_list"][0]["id"] = json!(1);
                        gifts["gift_list"][0]["price"] = json!(1);
                    }
                    GiftMode::PositiveFreeId => gifts["gift_list"][0]["id"] = json!(1),
                    GiftMode::Used => gifts["gift_list"][0]["cnt"] = json!(1),
                    GiftMode::Ambiguous => {
                        let mut row = gifts["gift_list"][0].clone();
                        row["id"] = json!(1);
                        gifts["gift_list"].as_array_mut().unwrap().push(row);
                    }
                    GiftMode::EmptyRewards => gifts["gift_list"][0]["rewards"] = json!([]),
                    GiftMode::LimitTwo => gifts["gift_list"][0]["limit"] = json!(2),
                    GiftMode::Normal => {}
                }
                gift_states.insert(group, gifts);
            }
            let mut counts = BTreeMap::new();
            let mut changed = false;
            let mut release = Some(lock_release);
            let mut current_time = NOW;
            let mut native_at = std::time::Instant::now();
            let mut initialized = false;
            let mut wire_writes = 0usize;
            loop {
                let size = tokio::select! {
                    size=stream.read_u32()=>match size {Ok(size)=>size,Err(_)=>break},
                    boundary=&mut started,if wait.is_some() && !changed=>{
                        boundary.unwrap();changed=true;
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        let mut push=match wait.unwrap().1 {
                            WaitChange::Role=>{
                                let mut role=contract()["nativeFixtures"]["role"].clone();
                                role["rid"]=json!(8);
                                let bytes=codec::encode_fields(&codec.schema.recv["10301"],&role,0).unwrap();
                                codec::frame(10301,&bytes).unwrap()
                            },
                            WaitChange::Day|WaitChange::Expiry=>{
                                current_time=NOW+if wait.unwrap().1==WaitChange::Day{86400}else{3600};
                                native_at=std::time::Instant::now();
                                let bytes=codec::encode_fields(&codec.schema.recv["1199"],&json!({"time":current_time}),0).unwrap();
                                codec::frame(1199,&bytes).unwrap()
                            },
                            WaitChange::Epoch=>{
                                let bytes=codec::encode_fields(&codec.schema.recv["16607"],&json!({"type":0}),0).unwrap();
                                codec::frame(16607,&bytes).unwrap()
                            },
                            WaitChange::Campaign=>{
                                catalog["holiday_list"][0]["camp_id"]=json!(999);vec![]
                            },
                            WaitChange::StarFree=>{
                                states.get_mut(&3).unwrap()["award_list"][0]["free_state"]=json!(0);vec![]
                            },
                            WaitChange::StarPremium=>{
                                states.get_mut(&3).unwrap()["award_list"][0]["buy_times"]=json!(1);vec![]
                            },
                            WaitChange::GiftPrice=>{
                                gift_states.get_mut(&3).unwrap()["gift_list"][0]["id"]=json!(1);
                                gift_states.get_mut(&3).unwrap()["gift_list"][0]["price"]=json!(1);vec![]
                            },
                            WaitChange::GiftPaidCount=>{
                                gift_states.get_mut(&3).unwrap()["gift_list"][1]["cnt"]=json!(1);vec![]
                            },
                            WaitChange::GiftReward=>{
                                gift_states.get_mut(&3).unwrap()["gift_list"][0]["rewards"][0]["num"]=json!(999);vec![]
                            },
                            WaitChange::OtherGroup=>{
                                states.get_mut(&7).unwrap()["partner_star"]=json!(8);vec![]
                            },
                            _=>vec![],
                        };
                        if !push.is_empty(){
                            let bytes=codec::encode_fields(&codec.schema.recv["12741"],&json!({"msg":"theme-wait"}),0).unwrap();
                            push.extend(codec::frame(12741,&bytes).unwrap());
                            let _=stream.write_all(&push).await;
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
                assert!(
                    [1199, 16601, 30400, 30401, 30402, 30416, 30417].contains(&command),
                    "unexpected write/read {command}"
                );
                let mut used = 0;
                let values = codec::decode_fields(
                    &codec.schema.send[&command.to_string()],
                    &bytes[2..],
                    &mut used,
                    0,
                )
                .unwrap();
                assert_eq!(used, bytes.len() - 2);
                if [1199, 16601].contains(&command) {
                    assert_eq!(values, json!({}));
                } else {
                    assert!([3, 7].contains(&values["group_id"].as_u64().unwrap()));
                    assert_eq!(
                        values.as_object().unwrap().len(),
                        if command == 30402 { 2 } else { 1 }
                    );
                }
                seen.lock().unwrap().push((command, values.clone()));
                if [30402, 30417].contains(&command) {
                    assert_eq!(
                        receipt_counts(&server_path).1,
                        1,
                        "mutation arrived before committed attempted receipt"
                    );
                    wire_writes += 1;
                }
                // Extra Rust final reads are not original Python transcript occurrences.
                let final_preflight = if server_path.exists() {
                    let db = rusqlite::Connection::open(&server_path).unwrap();
                    let (total,attempted):(usize,usize)=db.query_row(
                        "SELECT COUNT(*),COALESCE(SUM(state='attempted'),0) FROM free_reward_receipts WHERE task='ts'",
                        [],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
                    attempted > 0 && total > wire_writes
                } else {
                    false
                };
                let count = counts.entry(command).or_insert(0usize);
                if !final_preflight {
                    *count += 1;
                }
                let fault = if !final_preflight
                    && command == scenario.at
                    && *count == scenario.occurrence
                {
                    scenario.fault
                } else {
                    Fault::None
                };
                let reject_ack = !final_preflight
                    && scenario.reject_ack
                    && command == scenario.at
                    && *count == scenario.occurrence;
                if [Fault::Eof, Fault::Cancel].contains(&fault) {
                    if fault == Fault::Cancel {
                        server_cancel.cancel();
                    }
                    break;
                }
                if fault == Fault::Timeout {
                    continue;
                }
                if command == 1199 && !initialized {
                    initialized = true;
                    if scenario.initial_role != InitialRole::Missing {
                        let mut role = contract()["nativeFixtures"]["role"].clone();
                        if scenario.initial_role == InitialRole::WrongName {
                            role["name"] = json!("Other");
                        }
                        let mut body =
                            codec::encode_fields(&codec.schema.recv["10301"], &role, 0).unwrap();
                        if scenario.initial_role == InitialRole::Truncated {
                            body.pop();
                        }
                        if scenario.initial_role == InitialRole::Tail {
                            body.push(1);
                        }
                        if stream
                            .write_all(&codec::frame(10301, &body).unwrap())
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }
                if command == 1199 {
                    let time = current_time + native_at.elapsed().as_secs() as i64;
                    if !send_value(&mut stream, &codec, 1199, &json!({"time":time})).await {
                        break;
                    }
                    continue;
                }
                let group = values["group_id"].as_u64().unwrap_or(3) as u8;
                let mut value = match command {
                    16601 => catalog.clone(),
                    30400 => {
                        json!({"end_time":if scenario.expired || scenario.second_expired && group==7 {0}
                            else if changed && wait.is_some_and(|(_,change)|change==WaitChange::ExtendedExpiry){NOW+3700}else{NOW+3600}})
                    }
                    30401 => states[&group].clone(),
                    30416 => gift_states[&group].clone(),
                    30402 => {
                        if !reject_ack
                            && ![Fault::Reject, Fault::WrongAck, Fault::StarNoProgress]
                                .contains(&fault)
                        {
                            let star = values["star"].as_u64().unwrap();
                            states.get_mut(&group).unwrap()["award_list"]
                                .as_array_mut()
                                .unwrap()
                                .iter_mut()
                                .find(|row| row["star"].as_u64() == Some(star))
                                .unwrap()["free_state"] = json!(2);
                        }
                        fixture(30402)
                    }
                    30417 => {
                        if !reject_ack
                            && ![Fault::Reject, Fault::WrongAck, Fault::GiftNoProgress]
                                .contains(&fault)
                        {
                            let row = if fault == Fault::GiftWrongRow { 1 } else { 0 };
                            let original = gift_states[&group]["gift_list"][row]["cnt"]
                                .as_u64()
                                .unwrap();
                            gift_states.get_mut(&group).unwrap()["gift_list"][row]["cnt"] =
                                json!(original + if fault == Fault::GiftJump { 2 } else { 1 });
                            if fault == Fault::StarChangedOnGift {
                                states.get_mut(&group).unwrap()["award_list"][0]["free_state"] =
                                    json!(1);
                            }
                            if fault == Fault::GiftPaidPrice {
                                gift_states.get_mut(&group).unwrap()["gift_list"][1]["price"] =
                                    json!(8);
                            }
                            if fault == Fault::GiftPaidCount {
                                gift_states.get_mut(&group).unwrap()["gift_list"][1]["cnt"] =
                                    json!(1);
                            }
                            if fault == Fault::GiftRewardChanged {
                                gift_states.get_mut(&group).unwrap()["gift_list"][1]["rewards"]
                                    [0]["num"] = json!(999);
                            }
                        }
                        fixture(30417)
                    }
                    _ => unreachable!(),
                };
                match fault {
                    Fault::Reject => value["code"] = json!(0),
                    Fault::WrongAck => value["code"] = json!(2),
                    Fault::WrongRole
                    | Fault::WrongServer
                    | Fault::WrongName
                    | Fault::RoleTail
                    | Fault::RoleTruncated => {
                        let mut role = contract()["nativeFixtures"]["role"].clone();
                        match fault {
                            Fault::WrongRole => role["rid"] = json!(8),
                            Fault::WrongServer => role["srv_id"] = json!("ns_301"),
                            Fault::WrongName => role["name"] = json!("Other"),
                            _ => {}
                        }
                        let mut body =
                            codec::encode_fields(&codec.schema.recv["10301"], &role, 0).unwrap();
                        if fault == Fault::RoleTail {
                            body.push(1);
                        }
                        if fault == Fault::RoleTruncated {
                            body.pop();
                        }
                        if stream
                            .write_all(&codec::frame(10301, &body).unwrap())
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    Fault::NewDay | Fault::ClockBack | Fault::ExpiryPassed => {
                        let time = match fault {
                            Fault::NewDay => NOW + 86400,
                            Fault::ClockBack => NOW - 100,
                            _ => NOW + 3601,
                        };
                        current_time = time;
                        native_at = std::time::Instant::now();
                        if !send_value(&mut stream, &codec, 1199, &json!({"time":time})).await {
                            break;
                        }
                    }
                    Fault::Epoch => {
                        if !send_value(&mut stream, &codec, 16607, &json!({"type":0})).await {
                            break;
                        }
                    }
                    Fault::CatalogCampaign => value["holiday_list"][0]["camp_id"] = json!(999),
                    Fault::CatalogRemoved => value["holiday_list"] = json!([]),
                    Fault::ExpiryChanged => value["end_time"] = json!(NOW + 3700),
                    Fault::StarPremium => value["award_list"][0]["buy_times"] = json!(1),
                    Fault::OtherStar => value["award_list"][1]["free_state"] = json!(1),
                    Fault::PartnerStar => value["partner_star"] = json!(7),
                    Fault::FreeRewardChanged => value["award_list"][0]["free_num"] = json!(999),
                    Fault::PreGiftPrice => value["gift_list"][0]["price"] = json!(1),
                    _ => {}
                }
                if reject_ack {
                    value["code"] = json!(0);
                }
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if fault == Fault::Tail {
                    body.push(1);
                }
                if fault == Fault::Truncated {
                    body.pop();
                }
                if stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .is_err()
                {
                    break;
                }
                if value["code"] == 0 && [30402, 30417].contains(&command) {
                    server_rejected_acks.lock().unwrap().push(command);
                }
                if fault == Fault::CancelAfterAck {
                    server_cancel.cancel();
                }
            }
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
        if scenario.pre_cancel {
            cancel.cancel();
        }
        let identity = identity();
        let result = if let Some((prepared, _)) = wait {
            let session = Arc::clone(&session);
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
                        .theme_rewards(scenario.dry, &role(), Channel::Gjx)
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
                .theme_rewards(scenario.dry, &role(), Channel::Gjx)
                .await
        };
        let connected = session.is_connected();
        session.close().await;
        server.await.unwrap();
        if let Some(thread) = lock_thread {
            thread.join().unwrap();
        }
        let calls = calls.lock().unwrap().clone();
        let rejected_acks_sent = rejected_acks_sent.lock().unwrap().clone();
        Outcome {
            result,
            calls,
            connected,
            rejected_acks_sent,
        }
    }
    #[tokio::test]
    async fn guarded_themes_revalidate_both_waits_without_extending_expiry_or_touching_paid_rows() {
        for prepared in [false, true] {
            for gift in [false, true] {
                for change in [
                    WaitChange::Role,
                    WaitChange::Day,
                    WaitChange::Epoch,
                    WaitChange::Expiry,
                    WaitChange::ExtendedExpiry,
                    WaitChange::Campaign,
                    if gift {
                        WaitChange::GiftPrice
                    } else {
                        WaitChange::StarFree
                    },
                    if gift {
                        WaitChange::GiftPaidCount
                    } else {
                        WaitChange::StarPremium
                    },
                    WaitChange::OtherGroup,
                    WaitChange::Stable,
                ]
                .into_iter()
                .chain(gift.then_some(WaitChange::GiftReward))
                {
                    let folder = tempfile::tempdir().unwrap();
                    let path = folder.path().join("receipts.sqlite3");
                    let outcome = run(
                        Scenario {
                            star_ready: !gift,
                            second_group: change == WaitChange::OtherGroup,
                            wait: Some((prepared, change)),
                            ..Scenario::default()
                        },
                        &path,
                    )
                    .await;
                    let control = matches!(change, WaitChange::OtherGroup | WaitChange::Stable);
                    assert_eq!(
                        outcome.result.kind != Kind::Failed,
                        control,
                        "{prepared}/{gift}/{change:?}:{}",
                        outcome.result.detail
                    );
                    let db = rusqlite::Connection::open(&path).unwrap();
                    let states: Vec<String> = db
                        .prepare(
                            "SELECT state FROM free_reward_receipts WHERE task='ts' ORDER BY rowid",
                        )
                        .unwrap()
                        .query_map([], |row| row.get(0))
                        .unwrap()
                        .collect::<Result<_, _>>()
                        .unwrap();
                    if control {
                        assert!(!writes(&outcome).is_empty());
                        assert!(states.iter().all(|state| state == "confirmed"));
                    } else {
                        assert!(writes(&outcome).is_empty(), "{prepared}/{gift}/{change:?}");
                        assert_eq!(states, ["not_sent"]);
                        assert_eq!(outcome.result.done, 0);
                    }
                }
            }
        }
    }
    #[tokio::test]
    async fn guarded_themes_crash_both_action_namespaces_keep_original_receipts() {
        for prepared in [false, true] {
            for gift in [false, true] {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("receipts.sqlite3");
                let journal = Journal::new(&path);
                let action = if gift {
                    FreeAction::ThemeGift(3)
                } else {
                    FreeAction::ThemeStar(3, 5)
                };
                let mut permit = journal
                    .reserve(
                        &identity(),
                        action,
                        "old-theme",
                        NOW,
                        &json!({"synthetic":"original-theme-crash","gift":gift}),
                    )
                    .unwrap();
                if prepared {
                    permit.prepare_send(NOW).unwrap();
                }
                drop(permit);
                let original = std::fs::read(&path).unwrap();
                let outcome = run(Scenario::default(), &path).await;
                assert_eq!(outcome.result.kind, Kind::Failed);
                assert!(outcome.calls.is_empty());
                assert_eq!(std::fs::read(&path).unwrap(), original);
                assert!(journal
                    .reserve(
                        &identity(),
                        FreeAction::ThemeStar(7, 5),
                        "new-group-day",
                        NOW + 86400,
                        &json!({"synthetic":"new"})
                    )
                    .is_err());
            }
        }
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
    #[test]
    fn native_rules_bound_group_actions_and_preserve_original_python_transcripts() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        assert_eq!(rules().unwrap().groups.len(), 10);
        assert_eq!(rules().unwrap().charges.len(), 781);
        assert!(rules().unwrap().charges.contains(&3));
        assert!(!rules().unwrap().charges.contains(&0));
        assert!(!rules().unwrap().charges.contains(&1));
        for group in [0, 1, 256, u32::MAX] {
            assert!(!valid_group(group));
        }
        assert!(valid_group(3));
        let contract = contract();
        assert_eq!(
            contract["originalPythonBaselines"]
                .as_array()
                .unwrap()
                .len(),
            20
        );
        for case in contract["originalPythonBaselines"].as_array().unwrap() {
            for row in case["transcript"].as_array().unwrap() {
                let command = row["command"].as_u64().unwrap() as u16;
                assert!([16601, 30400, 30401, 30402, 30416, 30417].contains(&command));
                assert_eq!(
                    hex::encode(codec.encode(command, &row["values"]).unwrap()),
                    row["requestHex"]
                );
                if !row["reply"].is_null() {
                    let bytes = codec::encode_fields(
                        &codec.schema.recv[&command.to_string()],
                        &row["reply"],
                        0,
                    )
                    .unwrap();
                    assert_eq!(hex::encode(&bytes), row["replyHex"]);
                    assert_eq!(codec.decode(command, &bytes).unwrap().data, row["reply"]);
                }
            }
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("invalid.sqlite3");
        let journal = Journal::new(&path);
        for action in [
            FreeAction::ThemeStar(0, 5),
            FreeAction::ThemeStar(1, 5),
            FreeAction::ThemeStar(3, 0),
            FreeAction::ThemeStar(3, 256),
            FreeAction::ThemeGift(256),
            FreeAction::ThemeGift(1),
        ] {
            assert!(journal
                .reserve(
                    &identity(),
                    action,
                    "fixture",
                    NOW,
                    &json!({"synthetic":true})
                )
                .is_err());
        }
        assert!(!path.exists());
        assert_eq!(FreeAction::ThemeStar(3, 5).command(), 30402);
        assert_eq!(FreeAction::ThemeGift(3).command(), 30417);
    }
    #[test]
    fn complete_star_gift_nested_reward_and_namespace_validation_never_coerces() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for mode in 0..9 {
            let mut value = fixture(30401);
            match mode {
                0 => value["partner_star"] = json!(true),
                1 => value["award_list"][0]["star"] = json!(256),
                2 => value["award_list"][0]["free_state"] = json!(3),
                3 => value["award_list"][0]["free_num"] = json!(0),
                4 => value["award_list"][0]["buy_times"] = json!(2),
                5 => {
                    value["award_list"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("chagerid");
                }
                6 => value["award_list"][0]["own_award_list"][0]["own_num"] = json!(0),
                7 => value["award_list"][0]["own_award_list"][0]["extra"] = json!(0),
                _ => {
                    let row = value["award_list"][0].clone();
                    value["award_list"].as_array_mut().unwrap().push(row);
                }
            }
            assert!(schema(&codec, 30401, &value).is_err() || stars(value).is_err());
        }
        for mode in 0..6 {
            let mut value = fixture(30416);
            match mode {
                0 => value["gift_list"][0]["price"] = json!(true),
                1 => {
                    value["gift_list"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("price");
                }
                2 => value["gift_list"][0]["cnt"] = json!(2),
                3 => value["gift_list"][0]["rewards"][0]["num"] = json!(0),
                4 => value["gift_list"][0]["rewards"][0]["extra"] = json!(0),
                _ => value["gift_list"][0]["price"] = json!(1),
            }
            assert!(schema(&codec, 30416, &value).is_err() || gifts(value).is_err());
        }
        let mut before = stars(fixture(30401)).unwrap();
        assert_eq!(before.ready(), vec![5]);
        let mut after = before.expected(5).unwrap();
        after.award_list[0].buy_times = 1;
        assert_ne!(after, before.expected(5).unwrap());
        before.award_list[0].free_state = 0;
        assert!(before.expected(5).is_err());
    }
    #[tokio::test]
    async fn native_star_and_free_gift_confirm_only_after_exact_independent_state() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let outcome = run(Scenario::default(), &path).await;
        assert_eq!(
            outcome.result.kind,
            Kind::Completed,
            "{}",
            outcome.result.detail
        );
        assert_eq!(outcome.result.done, 2);
        assert_eq!(outcome.result.remaining_rewards, 0);
        assert!(outcome.connected);
        assert_eq!(
            writes(&outcome),
            vec![
                (30402, json!({"group_id":3,"star":5})),
                (30417, json!({"group_id":3}))
            ]
        );
        assert_eq!(receipt_counts(&path), (2, 0, 0));
        assert!(outcome
            .result
            .observations
            .iter()
            .all(|row| row.state != ObservationState::Ready));
        assert!(outcome
            .result
            .evidence
            .iter()
            .filter(|row| row["attempted"] == true)
            .all(|row| row["confirmed"] == true));
    }
    #[tokio::test]
    async fn preview_is_read_only_and_does_not_touch_existing_unknown_or_create_receipts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let preview = run(
            Scenario {
                dry: true,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(
            preview.result.kind,
            Kind::Queried,
            "{}",
            preview.result.detail
        );
        assert_eq!(preview.result.done, 0);
        assert_eq!(preview.result.remaining_rewards, 2);
        assert!(writes(&preview).is_empty());
        assert!(!path.exists());
        let unknown = run(
            Scenario {
                fault: Fault::Eof,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(unknown.result.kind, Kind::Failed);
        let original = std::fs::read(&path).unwrap();
        let again = run(
            Scenario {
                dry: true,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(again.result.kind, Kind::Queried);
        assert!(writes(&again).is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    #[tokio::test]
    async fn unadvertised_expired_or_mismatched_theme_groups_are_not_probed_as_open() {
        for scenario in [
            Scenario {
                no_themes: true,
                ..Scenario::default()
            },
            Scenario {
                expired: true,
                ..Scenario::default()
            },
            Scenario {
                wrong_catalog: true,
                ..Scenario::default()
            },
            Scenario {
                reverse_catalog: true,
                ..Scenario::default()
            },
            Scenario {
                duplicate_catalog: true,
                ..Scenario::default()
            },
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let expected =
                if scenario.wrong_catalog || scenario.reverse_catalog || scenario.duplicate_catalog
                {
                    Kind::Failed
                } else {
                    Kind::Deferred
                };
            let outcome = run(scenario, &path).await;
            assert_eq!(outcome.result.kind, expected, "{}", outcome.result.detail);
            assert!(writes(&outcome).is_empty());
            assert!(!commands(&outcome).contains(&30401));
            assert!(!commands(&outcome).contains(&30416));
            assert!(!path.exists());
        }
    }
    #[tokio::test]
    async fn gift_route_requires_missing_native_charge_zero_price_remaining_limit_and_real_rewards()
    {
        for mode in [
            GiftMode::PaidOnly,
            GiftMode::KnownChargeZero,
            GiftMode::UnknownPositivePrice,
            GiftMode::Used,
            GiftMode::PositiveFreeId,
            GiftMode::EmptyRewards,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let outcome = run(
                Scenario {
                    star_ready: false,
                    gifts: mode,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(
                outcome.result.done,
                usize::from(mode == GiftMode::PositiveFreeId),
                "{mode:?}:{}",
                outcome.result.detail
            );
            if mode == GiftMode::EmptyRewards {
                assert_eq!(outcome.result.kind, Kind::Failed);
            } else {
                assert_ne!(
                    outcome.result.kind,
                    Kind::Failed,
                    "{mode:?}:{}",
                    outcome.result.detail
                );
            }
            assert_eq!(
                writes(&outcome).len(),
                usize::from(mode == GiftMode::PositiveFreeId)
            );
            if mode != GiftMode::PositiveFreeId {
                assert!(!path.exists());
            }
        }
    }
    #[tokio::test]
    async fn ambiguous_free_rows_are_deferred_and_a_multi_limit_row_advances_once_per_run() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let ambiguous = run(
            Scenario {
                star_ready: false,
                gifts: GiftMode::Ambiguous,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(
            ambiguous.result.kind,
            Kind::Deferred,
            "{}",
            ambiguous.result.detail
        );
        assert_eq!(ambiguous.result.remaining_rewards, 2);
        assert!(writes(&ambiguous).is_empty());
        assert!(!path.exists());
        let bounded = run(
            Scenario {
                star_ready: false,
                gifts: GiftMode::LimitTwo,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(
            bounded.result.kind,
            Kind::Pending,
            "{}",
            bounded.result.detail
        );
        assert_eq!(bounded.result.done, 1);
        assert_eq!(bounded.result.remaining_rewards, 1);
        assert_eq!(writes(&bounded).len(), 1);
        assert_eq!(receipt_counts(&path), (1, 0, 0));
    }
    #[tokio::test]
    async fn malformed_star_identity_or_ready_content_never_creates_a_permit() {
        for scenario in [
            Scenario {
                bad_star: true,
                ..Scenario::default()
            },
            Scenario {
                bad_reward: true,
                ..Scenario::default()
            },
            Scenario {
                overflow_star: true,
                ..Scenario::default()
            },
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let outcome = run(scenario, &path).await;
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert!(writes(&outcome).is_empty());
            assert!(!path.exists());
        }
    }
    #[tokio::test]
    async fn catalog_expiry_and_ready_state_are_rechecked_before_any_reservation() {
        for (fault, at, occurrence) in [
            (Fault::CatalogCampaign, 16601, 2),
            (Fault::CatalogRemoved, 16601, 2),
            (Fault::ExpiryChanged, 30400, 2),
            (Fault::ExpiryPassed, 30400, 2),
            (Fault::StarPremium, 30401, 2),
            (Fault::OtherStar, 30401, 2),
            (Fault::Epoch, 30401, 2),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let outcome = run(
                Scenario {
                    fault,
                    at,
                    occurrence,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}:{}",
                outcome.result.detail
            );
            assert!(writes(&outcome).is_empty());
            assert!(!path.exists());
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("gift.sqlite3");
        let changed = run(
            Scenario {
                star_ready: false,
                fault: Fault::PreGiftPrice,
                at: 30416,
                occurrence: 2,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(changed.result.kind, Kind::Failed);
        assert!(writes(&changed).is_empty());
        assert!(!path.exists());
    }
    #[tokio::test]
    async fn unknown_star_outcomes_stay_attempted_and_restart_never_queries_or_replays() {
        for (fault, at, occurrence) in [
            (Fault::Eof, 30402, 1),
            (Fault::Cancel, 30402, 1),
            (Fault::Timeout, 30402, 1),
            (Fault::Tail, 30402, 1),
            (Fault::Truncated, 30402, 1),
            (Fault::WrongAck, 30402, 1),
            (Fault::StarNoProgress, 30402, 1),
            (Fault::Eof, 30401, 3),
            (Fault::StarPremium, 30401, 3),
            (Fault::OtherStar, 30401, 3),
            (Fault::PartnerStar, 30401, 3),
            (Fault::FreeRewardChanged, 30401, 3),
            (Fault::CatalogCampaign, 16601, 3),
            (Fault::ExpiryChanged, 30400, 3),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let outcome = run(
                Scenario {
                    fault,
                    at,
                    occurrence,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}@{at}:{}",
                outcome.result.detail
            );
            assert_eq!(outcome.result.done, 0);
            assert_eq!(writes(&outcome).len(), 1);
            assert_eq!(receipt_counts(&path), (0, 1, 0));
            let original = std::fs::read(&path).unwrap();
            let again = run(Scenario::default(), &path).await;
            assert_eq!(again.result.kind, Kind::Failed);
            assert!(again.calls.is_empty());
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }
    #[tokio::test]
    async fn gift_after_proof_requires_exactly_one_free_count_and_all_other_paid_star_fields_equal()
    {
        for fault in [
            Fault::GiftWrongRow,
            Fault::GiftJump,
            Fault::GiftNoProgress,
            Fault::GiftPaidPrice,
            Fault::GiftPaidCount,
            Fault::GiftRewardChanged,
            Fault::StarChangedOnGift,
            Fault::Eof,
            Fault::Tail,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let outcome = run(
                Scenario {
                    gifts: GiftMode::LimitTwo,
                    fault,
                    at: 30417,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{fault:?}:{}",
                outcome.result.detail
            );
            assert_eq!(outcome.result.done, 1);
            assert_eq!(receipt_counts(&path), (1, 1, 0));
            assert_eq!(writes(&outcome).len(), 2);
            assert!(outcome
                .result
                .evidence
                .iter()
                .any(|row| row["command"] == 30402 && row["confirmed"] == true));
        }
    }
    #[tokio::test]
    async fn explicit_rejections_leave_no_unknown_receipt_and_preserve_earlier_confirmed_progress()
    {
        for at in [30402, 30417] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let outcome = run(
                Scenario {
                    fault: Fault::Reject,
                    at,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert_eq!(receipt_counts(&path), (usize::from(at == 30417), 0, 1));
            assert_eq!(outcome.result.done, usize::from(at == 30417));
            assert!(Journal::new(&path).ensure_clear(&identity(), "ts").is_ok());
        }
    }
    #[tokio::test]
    async fn complete_code_zero_with_changed_scope_stays_attempted_for_star_and_gift() {
        for at in [30402, 30417] {
            for fault in [
                Fault::WrongRole,
                Fault::WrongServer,
                Fault::WrongName,
                Fault::RoleTail,
                Fault::RoleTruncated,
                Fault::NewDay,
                Fault::ClockBack,
                Fault::Epoch,
                Fault::ExpiryPassed,
                Fault::CancelAfterAck,
            ] {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("receipts.sqlite3");
                let outcome = run(
                    Scenario {
                        reject_ack: true,
                        fault,
                        at,
                        ..Scenario::default()
                    },
                    &path,
                )
                .await;
                assert_eq!(
                    outcome.result.kind,
                    Kind::Failed,
                    "{fault:?}@{at}:{}",
                    outcome.result.detail
                );
                assert_eq!(
                    outcome.rejected_acks_sent,
                    vec![at],
                    "complete code0 was not transmitted"
                );
                let confirmed = usize::from(at == 30417);
                assert_eq!(outcome.result.done, confirmed);
                assert_eq!(receipt_counts(&path), (confirmed, 1, 0), "{fault:?}@{at}");
                assert_eq!(business_commands(&outcome).last(), Some(&at));
                assert_eq!(writes(&outcome).len(), confirmed + 1);
                let original = std::fs::read(&path).unwrap();
                let restart = run(Scenario::default(), &path).await;
                assert_eq!(restart.result.kind, Kind::Failed);
                assert!(restart.calls.is_empty());
                assert_eq!(std::fs::read(&path).unwrap(), original);
            }
        }
    }
    #[tokio::test]
    async fn partial_second_star_or_later_group_never_erases_confirmed_prefix() {
        for scenario in [
            Scenario {
                two_stars: true,
                fault: Fault::Eof,
                at: 30402,
                occurrence: 2,
                ..Scenario::default()
            },
            Scenario {
                second_group: true,
                fault: Fault::Eof,
                at: 30402,
                occurrence: 2,
                ..Scenario::default()
            },
        ] {
            let group = scenario.second_group;
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let outcome = run(scenario, &path).await;
            assert_eq!(
                outcome.result.kind,
                Kind::Failed,
                "{}",
                outcome.result.detail
            );
            assert_eq!(outcome.result.done, if group { 2 } else { 1 });
            assert_eq!(receipt_counts(&path), (outcome.result.done, 1, 0));
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("groups.sqlite3");
        let outcome = run(
            Scenario {
                second_group: true,
                second_expired: true,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(
            outcome.result.kind,
            Kind::Completed,
            "{}",
            outcome.result.detail
        );
        assert_eq!(outcome.result.done, 2);
        assert!(!writes(&outcome)
            .iter()
            .any(|(_, value)| value["group_id"] == 7));
    }
    #[tokio::test]
    async fn changed_role_server_name_day_clock_or_epoch_halts_before_later_actions() {
        for fault in [
            Fault::WrongRole,
            Fault::WrongServer,
            Fault::WrongName,
            Fault::RoleTail,
            Fault::RoleTruncated,
            Fault::NewDay,
            Fault::ClockBack,
            Fault::Epoch,
        ] {
            for occurrence in [2, 3] {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("receipts.sqlite3");
                let outcome = run(
                    Scenario {
                        fault,
                        at: 30401,
                        occurrence,
                        ..Scenario::default()
                    },
                    &path,
                )
                .await;
                assert_eq!(
                    outcome.result.kind,
                    Kind::Failed,
                    "{fault:?}#{occurrence}:{}",
                    outcome.result.detail
                );
                assert_eq!(outcome.result.done, 0);
                assert_eq!(writes(&outcome).len(), usize::from(occurrence == 3));
                if occurrence == 2 {
                    assert!(!path.exists());
                } else {
                    assert_eq!(receipt_counts(&path), (0, 1, 0));
                }
            }
        }
    }
    #[tokio::test]
    async fn initial_missing_or_invalid_current_role_and_pre_cancel_do_not_probe_theme_groups() {
        for initial_role in [
            InitialRole::Missing,
            InitialRole::Truncated,
            InitialRole::Tail,
            InitialRole::WrongName,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let outcome = run(
                Scenario {
                    initial_role,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert_eq!(commands(&outcome), vec![1199]);
            assert!(!path.exists());
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("cancel.sqlite3");
        let outcome = run(
            Scenario {
                pre_cancel: true,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(outcome.result.kind, Kind::Failed);
        assert!(outcome.calls.is_empty());
        assert!(!path.exists());
    }
    #[tokio::test]
    async fn malformed_or_missing_read_is_not_closed_and_no_read_retry_reuses_a_dead_socket() {
        for fault in [
            Fault::Eof,
            Fault::Timeout,
            Fault::Cancel,
            Fault::Tail,
            Fault::Truncated,
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let outcome = run(
                Scenario {
                    fault,
                    at: 30400,
                    ..Scenario::default()
                },
                &path,
            )
            .await;
            assert_eq!(outcome.result.kind, Kind::Failed);
            assert_eq!(
                commands(&outcome)
                    .iter()
                    .filter(|command| **command == 30400)
                    .count(),
                1
            );
            assert!(writes(&outcome).is_empty());
            assert!(!path.exists());
            if [Fault::Eof, Fault::Timeout, Fault::Cancel].contains(&fault) {
                assert!(!outcome.connected);
            }
        }
    }
    #[tokio::test]
    async fn rerun_of_confirmed_current_states_is_queries_only_without_new_receipts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let first = run(Scenario::default(), &path).await;
        assert_eq!(first.result.done, 2);
        let original = std::fs::read(&path).unwrap();
        let second = run(
            Scenario {
                star_ready: false,
                gifts: GiftMode::Used,
                ..Scenario::default()
            },
            &path,
        )
        .await;
        assert_eq!(second.result.kind, Kind::Ready, "{}", second.result.detail);
        assert_eq!(second.result.done, 0);
        assert!(writes(&second).is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    #[tokio::test]
    async fn original_python_wire_baselines_replay_without_native_adaptation_rewrites() {
        use crate::transport::{Effect, RequestSpec};
        use std::time::Duration;
        for case in contract()["originalPythonBaselines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|case| {
                [
                    "star-and-gift",
                    "two-stars",
                    "preview",
                    "known-charge-zero",
                    "positive-free-id",
                ]
                .contains(&case["name"].as_str().unwrap())
            })
        {
            let transcript = case["transcript"].as_array().unwrap().clone();
            let expected = transcript.clone();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                stream.set_nodelay(true).unwrap();
                let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
                stream.read_exact(&mut preamble).await.unwrap();
                for row in transcript {
                    let bytes = loop {
                        let size = stream.read_u32().await.unwrap();
                        let mut bytes = vec![0; size as usize];
                        stream.read_exact(&mut bytes).await.unwrap();
                        if u16::from_be_bytes([bytes[0], bytes[1]]) != 1197 {
                            break bytes;
                        }
                    };
                    assert_eq!(
                        u16::from_be_bytes([bytes[0], bytes[1]]) as u64,
                        row["command"].as_u64().unwrap()
                    );
                    assert_eq!(
                        hex::encode(&bytes[2..]),
                        row["requestHex"].as_str().unwrap()
                    );
                    let body = hex::decode(row["replyHex"].as_str().unwrap()).unwrap();
                    stream
                        .write_all(
                            &codec::frame(row["command"].as_u64().unwrap() as u16, &body).unwrap(),
                        )
                        .await
                        .unwrap();
                }
                let mut byte = [0; 1];
                let _ = stream.read(&mut byte).await;
            });
            let cancel = CancellationToken::new();
            let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
            let session = Session::connect(address, codec.clone(), &cancel)
                .await
                .unwrap();
            for row in expected {
                let command = row["command"].as_u64().unwrap() as u16;
                let packet = session
                    .request(
                        &codec,
                        RequestSpec {
                            command,
                            expected: command,
                            effect: Effect::ReadOnly,
                            timeout: Duration::from_secs(1),
                        },
                        &row["values"],
                        &cancel,
                    )
                    .await
                    .unwrap();
                assert_eq!(packet.data.as_ref(), Some(&row["reply"]));
                assert!(packet.tail.is_empty());
            }
            session.close().await;
            server.await.unwrap();
        }
    }
}
