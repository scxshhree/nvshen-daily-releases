//! Fixed read-only shop routes. Optional egg data is never probed before its catalog entry.
use super::{Engine, Kind, Observation, ObservationState, ResultSummary};
use crate::{
    codec::{Codec, Field},
    login::{gateway::Role, Channel},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

const DETAILS: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Exchange,
    Gifts,
    Guild,
    Treasure,
    Dial,
    Fireworks,
    Eggs,
}
const ROUTES: [Route; 7] = [
    Route::Exchange,
    Route::Gifts,
    Route::Guild,
    Route::Treasure,
    Route::Dial,
    Route::Fireworks,
    Route::Eggs,
];
/// The original saved `only` list selects read routes; it never grants writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    selected: u8,
}
impl Default for Options {
    fn default() -> Self { Self { selected: 0x7f } }
}
impl Options {
    pub fn from_saved(value: &Value) -> Result<Self, String> {
        // Python treats absent/null task parameters as the default all-route query.
        if value.is_null() { return Ok(Self::default()); }
        let object = value.as_object().ok_or("商店合集设置必须为对象")?;
        let Some(only) = object.get("only") else { return Ok(Self::default()); };
        let names = only.as_array().ok_or("商店合集选查项必须为名称列表")?;
        let mut selected = 0u8;
        for name in names {
            let name = name.as_str().ok_or("商店合集选查项必须为名称列表")?;
            let canonical = match name {
                "活动商城" => "活動商城", "自选礼包" => "自選禮包",
                "公会宝库" => "公會寶庫", "羽翼商店" => "奪寶",
                "转盘" => "轉盤", "花火大会" => "花火大會", other => other,
            };
            let index = ROUTES.iter().position(|route| route.label() == canonical)
                .ok_or("商店合集含未知或重复选查项，未查询")?;
            let bit = 1u8 << index;
            if selected & bit != 0 { return Err("商店合集含未知或重复选查项，未查询".into()); }
            selected |= bit;
        }
        Ok(if selected == 0 { Self::default() } else { Self { selected } })
    }
    fn includes(self, route: Route) -> bool {
        ROUTES.iter().position(|candidate| *candidate == route)
            .is_some_and(|index| self.selected & (1u8 << index) != 0)
    }
    fn len(self) -> usize { self.selected.count_ones() as usize }
}

impl Route {
    fn command(self) -> u16 {
        match self {
            Self::Exchange => 16660,
            Self::Gifts => 27800,
            Self::Guild => 26900,
            Self::Treasure => 30801,
            Self::Dial => 16670,
            Self::Fireworks => 27000,
            Self::Eggs => 16680,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Exchange => "活動商城",
            Self::Gifts => "自選禮包",
            Self::Guild => "公會寶庫",
            Self::Treasure => "奪寶",
            Self::Dial => "轉盤",
            Self::Fireworks => "花火大會",
            Self::Eggs => "砸蛋",
        }
    }
}

fn fields_valid(fields: &[Field], value: &Value, depth: usize) -> Result<(), String> {
    let object = value.as_object().ok_or("商店回包不是完整对象")?;
    if depth > 32
        || object.len() != fields.len()
        || fields.iter().any(|field| !object.contains_key(&field.name))
    {
        return Err("商店回包字段缺失、重复或含未知字段".into());
    }
    for field in fields {
        let value = &object[&field.name];
        let good = match field.kind.as_str() {
            "uint8" => value.as_u64().is_some_and(|n| n <= u8::MAX.into()),
            "uint16" => value.as_u64().is_some_and(|n| n <= u16::MAX.into()),
            "uint32" => value.as_u64().is_some_and(|n| n <= u32::MAX.into()),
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
        if !good {
            return Err(format!("商店字段 {} 的类型或范围无效", field.name));
        }
    }
    Ok(())
}

fn validate(codec: &Codec, command: u16, value: &Value) -> Result<(), String> {
    if command != 16601 && !ROUTES.iter().any(|route| route.command() == command) {
        return Err("不是商店合集的只读查询".into());
    }
    let fields = codec
        .schema
        .recv
        .get(&command.to_string())
        .filter(|fields| !fields.is_empty())
        .ok_or("商店协议字段表缺失")?;
    fields_valid(fields, value, 0)
}

fn rows<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().expect("validated shop list")
}
fn number(value: &Value, key: &str) -> u64 {
    value[key].as_u64().expect("validated shop number")
}
fn text(value: &Value, key: &str) -> String {
    scraper::Html::parse_fragment(value[key].as_str().expect("validated shop text"))
        .root_element()
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .chars()
        .take(240)
        .collect()
}
fn eggs_advertised(codec: &Codec, value: &Value) -> Result<bool, String> {
    validate(codec, 16601, value)?;
    let mut seen = BTreeSet::new();
    let mut advertised = false;
    for row in rows(value, "holiday_list") {
        let id = number(row, "bid");
        let panel = number(row, "panel_type");
        if id == 0 || !seen.insert(id) || id == 93024 && panel != 109 {
            return Err("当前活动目录身份重复、无效或砸蛋入口不符".into());
        }
        advertised |= panel == 109;
    }
    Ok(advertised)
}

fn item(id: u64) -> String {
    static NAMES: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            serde_json::from_str(include_str!("../../../../data/item-names.json"))
                .expect("public item names")
        })
        .get(&id.to_string())
        .cloned()
        .unwrap_or_else(|| format!("道具 {id}（名称未收录）"))
}
fn rewards(values: &[Value], id: &str, quantity: &str) -> String {
    if values.is_empty() {
        return "回包未提供奖励".into();
    }
    let mut result = values
        .iter()
        .take(12)
        .map(|row| format!("{} x {}", item(number(row, id)), number(row, quantity)))
        .collect::<Vec<_>>()
        .join("、");
    if values.len() > 12 {
        result.push_str(&format!("，共 {} 种", values.len()));
    }
    result
}
fn money(value: u64, channel: Channel) -> String {
    if value == 0 {
        return "免费".into();
    }
    match channel {
        Channel::Gjx => format!("${}", value.div_ceil(7)),
        Channel::H365 => format!("{} H币", value * 100 / 7),
        Channel::Lsj => format!("{} 车票", value * 30 / 7),
        Channel::Jgg => format!("{} OP币", if value == 7 { 58 } else { value * 50 / 7 }),
        Channel::Gk => format!("{} HoneyP", value * 10),
        Channel::Erolabs => format!("{} ECoin", value * 10),
        _ => format!("{value}（原始金额，当前渠道单位未收录）"),
    }
}
fn end_time(value: u64) -> String {
    if value == 0 {
        return "未提供结束时间".into();
    }
    chrono::DateTime::from_timestamp(value as i64, 0)
        .map(|time| {
            time.with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap())
                .format("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| value.to_string())
}
fn info(label: impl Into<String>, detail: impl Into<String>) -> Observation {
    Observation {
        label: label.into(),
        state: ObservationState::Info,
        detail: detail.into(),
    }
}
fn free_flag(value: u64) -> String {
    match value {
        0 => "当前可免费抽取".into(),
        1 => "当前抽取需消耗".into(),
        other => format!("免费状态标志 {other}（未识别）"),
    }
}
fn award_status(value: u64) -> String {
    match value {
        0 => "未达成".into(),
        1 => "可领取".into(),
        2 => "已领取".into(),
        other => format!("状态 {other}"),
    }
}
pub(crate) fn treasure_progress(value: &Value) -> Result<(Vec<Observation>, Vec<(u32, String)>), String> {
    #[derive(serde::Deserialize)]
    struct Progress {
        num: u32,
        is_free: u8,
        holiday_lev: u32,
        left_diamond_cnt: u32,
        award_list: Vec<Award>,
    }
    #[derive(serde::Deserialize)]
    struct Award {
        id: u32,
        status: u32,
    }
    let progress: Progress = serde::Deserialize::deserialize(value).map_err(|_| "奪寶奇兵状态不完整")?;
    let mut ids = BTreeSet::new();
    if progress.award_list.len() > 1000
        || progress.award_list.iter().any(|row| row.id == 0 || !ids.insert(row.id))
    {
        return Err("奪寶奇兵奖励档位无效或重复".into());
    }
    let fields = vec![
        info("累计抽取次数", progress.num.to_string()),
        info("活动等级", progress.holiday_lev.to_string()),
        info("免费抽取", free_flag(u64::from(progress.is_free))),
        info("今日剩余钻石抽取次数", progress.left_diamond_cnt.to_string()),
    ];
    let awards = progress
        .award_list
        .into_iter()
        .map(|row| (row.id, award_status(u64::from(row.status))))
        .collect();
    Ok((fields, awards))
}
fn observations(route: Route, value: &Value, channel: Channel) -> Vec<Observation> {
    let mut result = Vec::new();
    match route {
        Route::Exchange => {
            let groups = rows(value, "holiday_exchanges");
            let count: usize = groups
                .iter()
                .map(|row| rows(row, "exchange_list").len())
                .sum();
            result.push(info(
                route.label(),
                format!("{} 组兑换，{count} 项商品", groups.len()),
            ));
            for (group, product) in groups
                .iter()
                .flat_map(|group| {
                    rows(group, "exchange_list")
                        .iter()
                        .map(move |row| (group, row))
                })
                .take(DETAILS)
            {
                let name = text(product, "aim_str");
                let title = text(group, "exchange_name");
                result.push(info(
                    format!(
                        "{} · {}",
                        if title.is_empty() {
                            route.label()
                        } else {
                            &title
                        },
                        if name.is_empty() {
                            format!("商品 {}", number(product, "aim"))
                        } else {
                            name
                        }
                    ),
                    format!(
                        "消耗 {} x {}；已购 {}，限购 {}；奖励：{}",
                        item(number(product, "expend_id")),
                        number(product, "expend_num"),
                        number(product, "buy_count"),
                        number(product, "limit_buy"),
                        rewards(rows(product, "item_list"), "bid", "num")
                    ),
                ));
            }
        }
        Route::Gifts => {
            let products = rows(value, "list");
            result.push(info(route.label(), format!("{} 项礼包", products.len())));
            for product in products.iter().take(DETAILS) {
                let label = text(product, "res_name");
                let period = match number(product, "limit_type") {
                    1 => "日限购",
                    2 => "周限购",
                    3 => "月限购",
                    4 => "永久限购",
                    _ => "限购周期未识别",
                };
                result.push(info(
                    if label.is_empty() {
                        format!("礼包 {}", number(product, "id"))
                    } else {
                        label
                    },
                    format!(
                        "售价 {}，原价 {}；{period}，已购 {} / {}；奖励：{}；结束 {}",
                        money(number(product, "price"), channel),
                        money(number(product, "original_price"), channel),
                        number(product, "buy_num"),
                        number(product, "limit_num"),
                        rewards(rows(product, "award_list"), "item_id", "item_num"),
                        end_time(number(product, "end_time"))
                    ),
                ));
            }
        }
        Route::Guild => {
            let products = rows(value, "item_list");
            result.push(info(
                route.label(),
                format!(
                    "{} 项库存，{} 类今日兑换记录",
                    products.len(),
                    rows(value, "day_buy").len()
                ),
            ));
            for product in products.iter().take(DETAILS) {
                let id = number(product, "base_id");
                let bought: u64 = rows(value, "day_buy")
                    .iter()
                    .filter(|row| number(row, "base_id") == id)
                    .map(|row| number(row, "num"))
                    .sum();
                result.push(info(item(id), format!(
                    "库存 {}，今日已兑 {bought}；宝库评分 {}；属性 {} 条，额外属性 {} 条；兑换消耗未在回包中提供",
                    number(product, "num"), number(product, "score"),
                    rows(product, "attr").len(), rows(product, "holy_eqm_attr").len())));
            }
        }
        Route::Treasure | Route::Dial => {
            result.push(info(
                route.label(),
                format!(
                    "积分 {}，奖池 {}，活动等级 {}；{}；进度奖励 {} 档{}",
                    number(value, "num"),
                    number(value, "gold"),
                    number(value, "holiday_lev"),
                    free_flag(number(value, "is_free")),
                    rows(value, "award_list").len(),
                    if route == Route::Treasure {
                        format!("；剩余钻石抽取次数 {}", number(value, "left_diamond_cnt"))
                    } else {
                        String::new()
                    }
                ),
            ));
            for award in rows(value, "award_list").iter().take(DETAILS) {
                result.push(info(
                    format!("{} · 进度档 {}", route.label(), number(award, "id")),
                    award_status(number(award, "status")),
                ));
            }
        }
        Route::Fireworks => {
            result.push(info(
                route.label(),
                format!(
                    "总积分 {}，当前等级积分 {}，进度奖励 {} 档；结束 {}",
                    number(value, "score"),
                    number(value, "lev_score"),
                    rows(value, "score_award").len(),
                    end_time(number(value, "end_time"))
                ),
            ));
            for award in rows(value, "score_award").iter().take(DETAILS) {
                result.push(info(
                    format!("花火 · 进度档 {}", number(award, "id")),
                    award_status(number(award, "status")),
                ));
            }
        }
        Route::Eggs => {
            result.push(info(
                route.label(),
                format!(
                    "幸运值 {}，剩余免费刷新 {} 次，金蛋 {} 个；结束 {}",
                    number(value, "lucky"),
                    number(value, "free_num"),
                    rows(value, "egg_status").len(),
                    end_time(number(value, "endtime"))
                ),
            ));
            for egg in rows(value, "egg_status").iter().take(DETAILS) {
                result.push(info(
                    format!("金蛋位置 {}", number(egg, "pos")),
                    format!(
                        "类型 {}，{}；展示奖励：{}",
                        number(egg, "type"),
                        match number(egg, "status") {
                            0 => "未砸开".into(),
                            1 => "已砸开".into(),
                            other => format!("状态 {other}"),
                        },
                        rewards(rows(egg, "show_reward"), "item_id", "num")
                    ),
                ));
            }
        }
    }
    result
}

impl Engine<'_> {
    async fn shop_role(&self, role: &Role) -> Result<(), String> {
        self.check()?;
        if role.rid == 0
            || !crate::login::directory::valid_server_id(&role.server_id)
            || role.name.is_empty()
        {
            return Err("商店查询角色身份缺失".into());
        }
        for packet in self
            .session
            .cached()
            .await
            .into_iter()
            .filter(|row| row.command == 10301)
        {
            let same = packet.data.as_ref().is_some_and(|value| {
                value["rid"].as_u64() == Some(role.rid.into())
                    && value["srv_id"].as_str() == Some(role.server_id.as_str())
            });
            if !same {
                self.session.disconnect();
                return Err("商店查询角色推送已变化，未混用不同角色数据".into());
            }
        }
        self.check()
    }
    async fn shop_scope(&self, role: &Role, started: i64, epoch: u64) -> Result<(), String> {
        self.shop_role(role).await?;
        self.same_day(started).await?;
        if self.session.activity_epoch() != epoch {
            return Err("商店查询期间活动目录已热更新，请重新查询".into());
        }
        Ok(())
    }

    pub async fn shops(&self, role: &Role, channel: Channel) -> ResultSummary {
        self.shops_with_options(Options::default(), role, channel).await
    }

    pub async fn shops_with_options(&self, options: Options, role: &Role, channel: Channel) -> ResultSummary {
        let sections = options.len();
        let mut result = ResultSummary::new("shops");
        let mut confirmed = 0usize;
        let mut unavailable = 0usize;
        let mut failures = 0usize;
        let work = async {
            self.shop_role(role).await?;
            let started = self.clock().await?;
            let epoch = self.session.activity_epoch();
            self.shop_scope(role, started, epoch).await?;
            // Only the current catalog, never a timeout or cached old reply, establishes closure.
            // Unselected egg data must not make another independently selected shop depend on it.
            let eggs = if options.includes(Route::Eggs) {
                let catalog = self.read(16601).await?;
                self.shop_scope(role, started, epoch).await?;
                result.evidence.push(json!({"command":16601,"queried":true,"confirmed":false,
                    "reply":catalog}));
                let advertised = eggs_advertised(&self.codec, &catalog)?;
                result.evidence.last_mut().unwrap()["confirmed"] = json!(true);
                result.evidence.last_mut().unwrap()["eggsAdvertised"] = json!(advertised);
                advertised
            } else { false };
            for route in ROUTES.into_iter().filter(|route| options.includes(*route)) {
                self.shop_scope(role, started, epoch).await?;
                if route == Route::Eggs && !eggs {
                    unavailable += 1;
                    result.observations.push(info(route.label(), "当前活动目录未开放，未发送查询"));
                    result.evidence.push(json!({"command":route.command(),"queried":false,
                        "confirmed":false,"availability":"not-advertised"}));
                    continue;
                }
                let attempt = result.evidence.len();
                result.evidence.push(json!({"command":route.command(),"queried":true,
                    "confirmed":false,"availability":"unconfirmed"}));
                let reply = self.read(route.command()).await;
                if let Err(cause) = &reply {
                    result.evidence[attempt]["error"] = json!(cause);
                }
                self.shop_scope(role, started, epoch).await?;
                let read = reply.and_then(|value| {
                    validate(&self.codec, route.command(), &value)?;
                    Ok(value)
                });
                match read {
                    Ok(value) => {
                        confirmed += 1;
                        result.observations.extend(observations(route, &value, channel));
                        result.evidence[attempt] = json!({"command":route.command(),"queried":true,
                            "confirmed":true,"availability":"query-confirmed","reply":value});
                    }
                    Err(cause) => {
                        failures += 1;
                        result.observations.push(Observation {
                            label: route.label().into(),
                            state: ObservationState::Failed,
                            detail: cause.clone(),
                        });
                        result.evidence[attempt] = json!({"command":route.command(),"queried":true,
                            "confirmed":false,"availability":"unconfirmed","error":cause});
                    }
                }
            }
            self.shop_scope(role, started, epoch).await?;
            result.kind = if failures == 0 { Kind::Queried } else { Kind::Failed };
            result.detail = format!("商店只读查询确认 {confirmed}/{sections} 项，当前未开放 {unavailable} 项，读取失败 {failures} 项；未购买、刷新或领奖");
            Ok::<(), String>(())
        }.await;
        result
            .evidence
            .push(json!({"gameplayWrites":0,"confirmedQueries":confirmed,
            "unavailable":unavailable,"failedQueries":failures,"sections":sections,
            "role":{"rid":role.rid,"serverId":role.server_id}}));
        match work {
            Ok(()) => result,
            Err(cause) => {
                result.observations.clear();
                result.failed(format!("商店已确认读取 {confirmed}/{sections} 项；{cause}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{codec, receipts::Journal, transport::Session};
    use std::sync::{Arc, Mutex};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tokio_util::sync::CancellationToken;

    const NOW: u32 = 1793621877;
    fn contract() -> Value {
        serde_json::from_str(include_str!("../../../../data/shops-contract.json")).unwrap()
    }
    fn value(command: u16, prefix: &str) -> Value {
        contract()["replies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == format!("{prefix}-{command}"))
            .unwrap()["value"]
            .clone()
    }
    fn catalog(open: bool) -> Value {
        contract()["catalog"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == if open { "advertised" } else { "closed" })
            .unwrap()["value"]
            .clone()
    }
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 67,
        }
    }
    #[test]
    fn saved_shop_selection_preserves_default_aliases_order_and_unknown_fields() {
        for value in [Value::Null, json!({}), json!({"only":[]}), json!({"unknown":{"old":true}})] {
            assert_eq!(Options::from_saved(&value).unwrap(), Options::default());
        }
        let options = Options::from_saved(&json!({"only":["砸蛋", "活动商城"]})).unwrap();
        let selected = ROUTES.into_iter().filter(|route| options.includes(*route))
            .map(Route::command).collect::<Vec<_>>();
        assert_eq!(selected, vec![16660, 16680]);
        assert_eq!(options.len(), 2);
        for (old, current) in [
            ("活动商城", "活動商城"), ("自选礼包", "自選禮包"),
            ("公会宝库", "公會寶庫"), ("羽翼商店", "奪寶"),
            ("转盘", "轉盤"), ("花火大会", "花火大會"),
        ] {
            assert_eq!(Options::from_saved(&json!({"only":[old]})).unwrap(),
                Options::from_saved(&json!({"only":[current]})).unwrap());
        }
    }

    #[test]
    fn invalid_shop_selection_is_rejected_instead_of_expanding_to_all_routes() {
        for value in [json!(false),json!([]),json!(""),json!({"only":null}),
            json!({"only":"砸蛋"}),json!({"only":[1]}),json!({"only":["bad"]}),
            json!({"only":["砸蛋","砸蛋"]}),json!({"only":["羽翼商店","奪寶"]})] {
            assert!(Options::from_saved(&value).is_err(), "{value}");
        }
    }

    #[tokio::test]
    async fn selected_shop_subset_queries_only_original_order_without_unselected_catalog() {
        let options = Options::from_saved(&json!({"only":["羽翼商店", "自选礼包"]})).unwrap();
        // A deliberately invalid egg catalog must have no effect when egg data was not selected.
        let (result, commands, connected, _) = fixture_with_options(Fault::BadCatalog, options).await;
        assert_eq!(result.kind, Kind::Queried, "{}", result.detail);
        assert_eq!(result.done, 0);
        assert_eq!(commands, vec![1199,27800,30801]);
        assert!(connected);
        assert!(result.detail.contains("2/2"));
        assert_eq!(result.evidence.last().unwrap()["sections"], 2);
        assert_eq!(result.evidence.last().unwrap()["gameplayWrites"], 0);
        assert!(!result.evidence.iter().any(|row|row["command"]==16601));
    }

    #[tokio::test]
    async fn selected_closed_egg_is_unavailable_with_actual_denominator_and_no_egg_query() {
        let options = Options::from_saved(&json!({"only":["砸蛋"]})).unwrap();
        let (result, commands, connected, _) = fixture_with_options(Fault::ClosedEggs, options).await;
        assert_eq!(result.kind, Kind::Queried, "{}", result.detail);
        assert_eq!(commands, vec![1199,16601]);
        assert!(connected);
        assert!(result.detail.contains("0/1"));
        assert_eq!(result.evidence.last().unwrap()["sections"], 1);
        assert_eq!(result.evidence.last().unwrap()["unavailable"], 1);
        assert_eq!(result.done, 0);
    }

    #[tokio::test]
    async fn selected_shop_malformed_page_keeps_independent_valid_page_and_actual_counts() {
        let options = Options::from_saved(&json!({"only":["奪寶", "自選禮包"]})).unwrap();
        let (result, commands, _, _) = fixture_with_options(Fault::Tail, options).await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(commands, vec![1199,27800,30801]);
        assert!(result.detail.contains("1/2"));
        assert_eq!(result.evidence.last().unwrap()["failedQueries"], 1);
        assert!(result.observations.iter().any(|row|row.label=="奪寶"));
    }

    #[tokio::test]
    async fn selected_shop_scope_change_stops_before_the_next_selected_route() {
        let options = Options::from_saved(&json!({"only":["奪寶", "自選禮包"]})).unwrap();
        for fault in [Fault::CrossDay,Fault::ChangedEpoch,Fault::WrongRole,Fault::Cancelled] {
            let (result, commands, _, _) = fixture_with_options(fault, options).await;
            assert_eq!(result.kind, Kind::Failed);
            assert!(!commands.contains(&30801));
            assert_eq!(result.done, 0);
            assert!(result.observations.is_empty());
        }
    }

    #[test]
    fn original_python_shop_and_catalog_validation_and_bytes_match() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let contract = contract();
        assert_eq!(
            ROUTES
                .iter()
                .map(|route| (route.label(), route.command()))
                .collect::<Vec<_>>(),
            contract["routes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| (
                    row["label"].as_str().unwrap(),
                    row["command"].as_u64().unwrap() as u16
                ))
                .collect::<Vec<_>>()
        );
        for row in contract["replies"].as_array().unwrap() {
            let command = row["command"].as_u64().unwrap() as u16;
            let result = validate(&codec, command, &row["value"]);
            assert_eq!(
                result.is_ok(),
                row["accepted"].as_bool().unwrap(),
                "{}",
                row["name"]
            );
            if result.is_ok() {
                let fields = &codec.schema.recv[&command.to_string()];
                let bytes = codec::encode_fields(fields, &row["value"], 0).unwrap();
                assert_eq!(hex::encode(&bytes), row["hex"].as_str().unwrap());
                assert_eq!(codec.decode(command, &bytes).unwrap().data, row["value"]);
            }
        }
        for row in contract["catalog"].as_array().unwrap() {
            let result = eggs_advertised(&codec, &row["value"]);
            let expected = row["expected"].as_str().unwrap();
            assert_eq!(result.is_err(), expected == "invalid", "{}", row["name"]);
            if let Ok(open) = result {
                assert_eq!(open, expected == "advertised");
                let bytes =
                    codec::encode_fields(&codec.schema.recv["16601"], &row["value"], 0).unwrap();
                assert_eq!(hex::encode(bytes), row["hex"].as_str().unwrap());
            }
        }
    }
    #[test]
    fn named_rewards_costs_limits_and_native_free_refresh_semantics_are_displayed() {
        let exchange = observations(Route::Exchange, &value(16660, "named"), Channel::Gjx);
        assert!(exchange
            .iter()
            .any(|row| row.detail.contains("鑽石 x 50") && row.detail.contains("金幣 x 1000")));
        let gifts = observations(Route::Gifts, &value(27800, "named"), Channel::H365);
        assert!(gifts
            .iter()
            .any(|row| row.detail.contains("100 H币") && row.detail.contains("已购 1 / 3")));
        let guild = observations(Route::Guild, &value(26900, "named"), Channel::Gjx);
        assert!(guild
            .iter()
            .any(|row| row.detail.contains("库存 3") && row.detail.contains("宝库评分 20")));
        let eggs = observations(Route::Eggs, &value(16680, "named"), Channel::Gjx);
        assert!(eggs[0].detail.contains("免费刷新 1"));
        assert!(
            observations(Route::Treasure, &value(30801, "named"), Channel::Gjx)[0]
                .detail
                .contains("可免费抽取")
        );
    }
    #[test]
    fn shop_details_are_bounded_even_for_a_large_valid_reply() {
        let mut data = value(27800, "named");
        let row = data["list"][0].clone();
        data["list"] = json!(vec![row; 1000]);
        let result = observations(Route::Gifts, &data, Channel::Gjx);
        assert_eq!(result.len(), DETAILS + 1);
        assert!(result[0].detail.contains("1000"));
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault {
        None,
        ClosedEggs,
        Tail,
        Eof,
        CrossDay,
        ChangedEpoch,
        WrongRole,
        Cancelled,
        BeforeCancel,
        BadCatalog,
        MissingReply,
    }
    async fn fixture(fault: Fault) -> (ResultSummary, Vec<u16>, bool, tempfile::TempDir) {
        fixture_with_options(fault, Options::default()).await
    }
    async fn fixture_with_options(fault: Fault, options: Options) -> (ResultSummary, Vec<u16>, bool, tempfile::TempDir) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let cancel = CancellationToken::new();
        let server_cancel = cancel.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            while let Ok(size) = stream.read_u32().await {
                let mut bytes = vec![0; size as usize];
                if stream.read_exact(&mut bytes).await.is_err() {
                    break;
                }
                let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                if command == 1197 {
                    continue;
                }
                seen.lock().unwrap().push(command);
                assert!(
                    [1199, 16601, 16660, 27800, 26900, 30801, 16670, 27000, 16680]
                        .contains(&command)
                );
                assert_eq!(bytes.len(), 2, "shop queries have empty bodies");
                if fault == Fault::Eof && command == 27800 {
                    break;
                }
                if fault == Fault::MissingReply && command == 27800 {
                    continue;
                }
                if fault == Fault::Cancelled && command == 27800 {
                    server_cancel.cancel();
                    break;
                }
                let value = match command {
                    1199 => json!({"time":NOW}),
                    16601 if fault == Fault::BadCatalog => {
                        let mut value = catalog(true);
                        let row = value["holiday_list"][0].clone();
                        value["holiday_list"].as_array_mut().unwrap().push(row);
                        value
                    }
                    16601 => catalog(fault != Fault::ClosedEggs),
                    _ => value(command, "named"),
                };
                if fault == Fault::MissingReply && command == 1199 {
                    let old = self::value(27800, "named");
                    let body = codec::encode_fields(&codec.schema.recv["27800"], &old, 0).unwrap();
                    stream
                        .write_all(&codec::frame(27800, &body).unwrap())
                        .await
                        .unwrap();
                }
                if command == 27800 {
                    let push = match fault {
                        Fault::CrossDay => Some((1199, json!({"time":NOW+86400}))),
                        Fault::ChangedEpoch => Some((16607, json!({"type":0}))),
                        Fault::WrongRole => {
                            Some((10301, json!({"rid":8,"srv_id":"ns_300","name":"Other"})))
                        }
                        _ => None,
                    };
                    if let Some((id, data)) = push {
                        let body =
                            codec::encode_fields(&codec.schema.recv[&id.to_string()], &data, 0)
                                .unwrap();
                        stream
                            .write_all(&codec::frame(id, &body).unwrap())
                            .await
                            .unwrap();
                    }
                }
                let mut body =
                    codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0)
                        .unwrap();
                if fault == Fault::Tail && command == 27800 {
                    body.push(0);
                }
                if stream
                    .write_all(&codec::frame(command, &body).unwrap())
                    .await
                    .is_err()
                {
                    break;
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
        if fault == Fault::BeforeCancel {
            cancel.cancel();
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let identity = "a".repeat(64);
        let engine = Engine::new(&session, &journal, &identity, &cancel).unwrap();
        let summary = engine.shops_with_options(options, &role(), Channel::Gjx).await;
        let connected = session.is_connected();
        session.close().await;
        server.await.unwrap();
        let commands = calls.lock().unwrap().clone();
        assert!(
            !path.exists(),
            "read-only shops must not create gameplay receipts"
        );
        (summary, commands, connected, folder)
    }
    #[tokio::test]
    async fn all_seven_real_codec_tcp_queries_are_reads_not_completed_actions() {
        let (result, commands, connected, _) = fixture(Fault::None).await;
        assert_eq!(result.kind, Kind::Queried, "{}", result.detail);
        assert_eq!(result.done, 0);
        assert_eq!(result.remaining_rewards, 0);
        assert_eq!(
            commands,
            vec![1199, 16601, 16660, 27800, 26900, 30801, 16670, 27000, 16680]
        );
        assert!(connected);
        assert!(result.detail.contains("7/7"));
    }
    #[tokio::test]
    async fn closed_egg_entry_is_skipped_before_query_without_closing_connection() {
        let (result, commands, connected, _) = fixture(Fault::ClosedEggs).await;
        assert_eq!(result.kind, Kind::Queried, "{}", result.detail);
        assert!(!commands.contains(&16680));
        assert!(connected);
        assert!(result.detail.contains("6/7"));
        assert!(result
            .observations
            .iter()
            .any(|row| row.label == "砸蛋" && row.detail.contains("未开放")));
        assert!(result
            .evidence
            .iter()
            .any(|row| row["availability"] == "not-advertised" && row["confirmed"] == false));
    }
    #[tokio::test]
    async fn malformed_shop_section_fails_but_preserves_other_independently_valid_reads() {
        let (result, commands, _, _) = fixture(Fault::Tail).await;
        assert_eq!(result.kind, Kind::Failed);
        assert!(result.detail.contains("6/7"));
        assert!(commands.contains(&16680));
        assert!(result
            .observations
            .iter()
            .any(|row| row.label == "自選禮包" && row.state == ObservationState::Failed));
    }
    #[tokio::test]
    async fn invalid_catalog_never_probes_optional_or_other_shop_routes() {
        let (result, commands, _, _) = fixture(Fault::BadCatalog).await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(commands, vec![1199, 16601]);
        assert!(result.observations.is_empty());
    }
    #[tokio::test]
    async fn disconnect_or_stop_does_not_reuse_the_closed_session_or_cached_pages() {
        for fault in [Fault::Eof, Fault::Cancelled, Fault::BeforeCancel] {
            let (result, commands, _, _) = fixture(fault).await;
            assert_eq!(result.kind, Kind::Failed);
            assert_eq!(result.done, 0);
            assert!(!commands.contains(&26900));
            if fault == Fault::BeforeCancel {
                assert!(commands.is_empty());
            }
        }
    }
    #[tokio::test]
    async fn missing_fresh_reply_is_not_satisfied_by_old_matching_cached_data() {
        let (result, commands, connected, _) = fixture(Fault::MissingReply).await;
        assert_eq!(result.kind, Kind::Failed);
        assert_eq!(result.done, 0);
        assert!(!connected);
        assert!(!commands.contains(&26900));
        assert!(result.evidence.iter().any(|row| row["command"] == 27800
            && row["confirmed"] == false
            && row["error"].is_string()));
    }
    #[tokio::test]
    async fn new_day_hot_update_or_changed_role_invalidates_the_visible_snapshot() {
        for fault in [Fault::CrossDay, Fault::ChangedEpoch, Fault::WrongRole] {
            let (result, commands, _, _) = fixture(fault).await;
            assert_eq!(result.kind, Kind::Failed, "{}", result.detail);
            assert_eq!(result.done, 0);
            assert!(!commands.contains(&26900));
            assert!(result.observations.is_empty());
        }
    }
}
