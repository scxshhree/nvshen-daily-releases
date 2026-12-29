//! 兌換商店 / 商城買物. Quotes come from current pages or original exchange_data.lua.
use crate::{codec::Codec, login::gateway::Role, transport::Packet};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, String>;
pub(crate) fn bad() -> String {
    "商店原始选项、报价、限购、支付或独立到账未确认".into()
}
pub(crate) fn n(v: &Value, key: &str) -> Result<u32> {
    v.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(bad)
}
pub(crate) fn list<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    v.get(key).and_then(Value::as_array).ok_or_else(bad)
}
pub(crate) fn native<'a>(codec: &Codec, p: &'a Packet) -> Result<&'a Value> {
    let bundled = Codec::bundled().map_err(|_| bad())?;
    if codec.schema.recv.get(&p.command.to_string())
        != bundled.schema.recv.get(&p.command.to_string())
    {
        return Err(bad());
    }
    crate::economic_resources::complete_native_packet(codec, p).map_err(|_| bad())
}
pub(crate) use crate::usegift::{outbound, Read};
pub(crate) const SHOPS: [u32; 7] = [4, 2, 9, 16, 34, 43, 92];
pub(crate) const MUTATIONS: [u16; 3] = [13402, 13407, 16661];
pub(crate) fn ordered_keep(text:&str)->Result<Vec<(u32,u64)>>{
    if text.len()>4096{return Err(bad());}
    if text.trim().is_empty(){return Ok(vec![]);}
    let mut seen=BTreeSet::new();let mut ordered=Vec::new();
    for part in text.split([',','，']) {
        let (bid,qty)=part.trim().split_once(':').ok_or_else(bad)?;
        if ![bid,qty].iter().all(|s|!s.is_empty() && s.bytes().all(|b|b.is_ascii_digit())) {return Err(bad());}
        let bid=bid.parse::<u32>().map_err(|_|bad())?;
        let qty=qty.parse::<u64>().map_err(|_|bad())?;
        if bid==0 || !seen.insert(bid){return Err(bad());}
        ordered.push((bid,qty));
    }
    Ok(ordered)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    saved: Value,
    pub(crate) task: String,
    pub(crate) dry: bool,
    pub(crate) maximum: u32,
    pub(crate) max_qty: u32,
    pub(crate) diamonds: u32,
    pub(crate) allow_diamonds: bool,
    pub(crate) allow_tokens: bool,
    pub(crate) allow_unlimited: bool,
    pub(crate) auto: bool,
    pub(crate) keep: BTreeMap<u32, u64>,
    pub(crate) cart: Vec<(String, u32, u32, u32)>,
    pub(crate) shops: Vec<u32>,
    pub(crate) expected: BTreeMap<String, u32>,
    pub(crate) period: String,
}
impl Options {
    pub(crate) fn for_task(task: &str, raw: Option<&Value>) -> Result<Self> {
        Self::parse(Some(
            &json!({"task":task,"params":raw.cloned().unwrap_or(Value::Null)}),
        ))
    }
    pub(crate) fn parse(raw: Option<&Value>) -> Result<Self> {
        let saved = raw.cloned().ok_or_else(bad)?;
        let task = saved["task"]
            .as_str()
            .filter(|s| ["exchange", "mallbuy", "mallbuy_daily"].contains(s))
            .ok_or_else(bad)?
            .to_owned();
        let original = &saved["params"];
        let empty = original.is_null()
            || original == &json!(false)
            || original == &json!(0)
            || original == &json!("")
            || original == &json!([]);
        let map = if empty {
            None
        } else {
            Some(original.as_object().ok_or_else(bad)?)
        };
        let flag = |k: &str, d| -> Result<bool> {
            map.and_then(|m| m.get(k))
                .map_or(Ok(d), |v| v.as_bool().ok_or_else(bad))
        };
        let num = |k: &str, d, max| -> Result<u32> {
            let n = map.and_then(|m| m.get(k)).map_or(Ok(d), |v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(bad)
            })?;
            if n > max {
                Err(bad())
            } else {
                Ok(n)
            }
        };
        let text = |k: &str| -> Result<&str> {
            map.and_then(|m| m.get(k)).map_or(Ok(""), |v| {
                v.as_str().filter(|s| s.len() <= 4096).ok_or_else(bad)
            })
        };
        let exchange = task == "exchange";
        let mut cart = vec![];
        let mut seen = BTreeSet::new();
        let mut total = 0u32;
        if exchange && !text("items")?.trim().is_empty() {
            let regex = regex::Regex::new(
                r"(?i)^\s*(?:(evt|event|a):)?([0-9]+):([0-9]+)(?:\s*[*@x]\s*([0-9]+))?\s*$",
            )
            .map_err(|_| bad())?;
            for part in text("items")?.replace(['，', '；'], ",").split(',') {
                let c = regex.captures(part).ok_or_else(bad)?;
                let kind = if c.get(1).is_some() { "evt" } else { "shelf" };
                let a = c[2].parse::<u32>().map_err(|_| bad())?;
                let b = c[3].parse::<u32>().map_err(|_| bad())?;
                let qty = c
                    .get(4)
                    .map_or(Ok(1), |v| v.as_str().parse::<u32>().map_err(|_| bad()))?;
                if a == 0
                    || b == 0
                    || !(1..=50).contains(&qty)
                    || kind == "shelf" && !SHOPS.contains(&a)
                    || !seen.insert((kind.to_owned(), a, b))
                {
                    return Err(bad());
                }
                total = total.checked_add(qty).ok_or_else(bad)?;
                cart.push((kind.into(), a, b, qty));
            }
            if cart.len() > 40 || total > 200 {
                return Err(bad());
            }
        }
        let keep=if exchange{ordered_keep(text("keep")?)?.into_iter().collect()}else{BTreeMap::new()};
        let mut shops = SHOPS.to_vec();
        if let Some(types) = map.filter(|_|exchange).and_then(|m| m.get("types")) {
            shops = types
                .as_array()
                .ok_or_else(bad)?
                .iter()
                .map(|v| {
                    v.as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .filter(|n| SHOPS.contains(n))
                        .ok_or_else(bad)
                })
                .collect::<Result<Vec<_>>>()?;
            if shops.iter().collect::<BTreeSet<_>>().len() != shops.len() {
                return Err(bad());
            }
        }
        if !cart.is_empty() {
            shops = cart
                .iter()
                .filter(|r| r.0 == "shelf")
                .map(|r| r.1)
                .collect::<Vec<_>>();
            let mut unique = BTreeSet::new();
            shops.retain(|n| unique.insert(*n));
        }
        let mut expected = BTreeMap::new();
        if let Some(raw) = map.filter(|_|exchange).and_then(|m| m.get("expected_items")) {
            for (k, v) in raw.as_object().ok_or_else(bad)? {
                let bits = k.split(':').collect::<Vec<_>>();
                if bits.len() != 2
                    || bits
                        .iter()
                        .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
                {
                    return Err(bad());
                }
                let bid = v
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n > 0)
                    .ok_or_else(bad)?;
                expected.insert(k.clone(), bid);
            }
        }
        let period = map.filter(|_|!exchange)
            .and_then(|m| m.get("plan"))
            .map_or(
                Ok(if task == "mallbuy_daily" {
                    "daily"
                } else {
                    "weekly"
                }),
                |v| {
                    v.as_str()
                        .filter(|s| ["daily", "weekly", "all"].contains(s))
                        .ok_or_else(bad)
                },
            )?
            .to_owned();
        Ok(Self {
            task,
            dry: flag("dry_run", exchange)?,
            maximum: num(
                if exchange { "max_items" } else { "max_total" },
                if exchange { 5 } else { 12 },
                if exchange { 40 } else { 12 },
            )?,
            max_qty: if exchange { num("max_qty", 1, 50)? } else { 1 },
            diamonds: num("max_diamonds", 0, if exchange { 100000 } else { 25 })?,
            allow_diamonds: flag(
                if exchange {
                    "allow_diamond"
                } else {
                    "allow_diamonds"
                },
                false,
            )?,
            allow_tokens: if exchange{true}else{flag("allow_tokens", true)?},
            allow_unlimited: if exchange{false}else{flag("allow_unlimited", false)?},
            auto: if exchange{flag("auto", true)?}else{true},
            keep,
            cart,
            shops,
            expected,
            period,
            saved,
        })
    }
    pub(crate) fn saved(&self) -> &Value {
        &self.saved
    }
    pub(crate) fn writes(&self) -> bool {
        !self.dry
            && self.maximum > 0
            && self.max_qty > 0
            && (self.task != "exchange" || self.auto || !self.cart.is_empty())
    }
    pub(crate) fn no_query(&self) -> bool {
        self.task == "exchange"
            && (self.maximum == 0 || self.max_qty == 0 || !self.auto && self.cart.is_empty())
    }
    pub(crate) fn task_key(&self) -> &'static str {
        match self.task.as_str() {
            "exchange" => "exchange",
            "mallbuy" => "mallbuy",
            _ => "mallbuy_daily",
        }
    }
}
pub(crate) fn normal_rules() -> Result<&'static Value> {
    static RULES: std::sync::OnceLock<Result<Value>> = std::sync::OnceLock::new();
    RULES
        .get_or_init(|| {
            let v: Value =
                serde_json::from_str(include_str!("../../../data/shop-purchase-rules.json"))
                    .map_err(|_| bad())?;
            let ids = list(&v, "targets")?
                .iter()
                .map(|r| n(r, "id"))
                .collect::<Result<Vec<_>>>()?;
            if v["schema"] != 1 || ids != [1009, 5009, 5014, 5015, 6006, 82010] {
                return Err(bad());
            }
            Ok(v)
        })
        .as_ref()
        .map_err(Clone::clone)
}
pub(crate) fn query_specs(options: &Options) -> Result<Vec<(u16, Value)>> {
    let mut out = vec![(1199, json!({}))];
    let mut pages = vec![];
    if options.task == "exchange" {
        for shop in &options.shops {
            pages.push((13403, json!({"type":shop})));
        }
        pages.push((16660, json!({})));
    } else {
        let mut seen = BTreeSet::new();
        for row in list(normal_rules()?, "targets")? {
            if (options.period == "all" || row["period"] == options.period)
                && seen.insert(n(row, "type")?)
            {
                pages.push((13401, json!({"type":row["type"]})));
            }
        }
    }
    out.extend(pages.clone());
    for command in [10500, 10501, 10502, 10503, 10300] {
        out.push((command, json!({})));
    }
    out.extend(pages);
    out.push((1199, json!({})));
    Ok(out)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Quote {
    pub(crate) kind: String,
    pub(crate) owner: u32,
    pub(crate) id: u32,
    pub(crate) count: u32,
    pub(crate) currency: u32,
    pub(crate) unit: u32,
    pub(crate) awards: BTreeMap<u32, u64>,
    pub(crate) left: u32,
    pub(crate) expiry: u32,
    pub(crate) source: Value,
    pub(crate) counter: u32,
    pub(crate) weekly: bool,
}
impl Quote {
    pub(crate) fn key(&self) -> String {
        format!("{}:{}:{}", self.kind, self.owner, self.id)
    }
    pub(crate) fn command(&self) -> u16 {
        match self.kind.as_str() {
            "shelf" => 13407,
            "evt" => 16661,
            _ => 13402,
        }
    }
    pub(crate) fn values(&self) -> Value {
        match self.kind.as_str() {
            "shelf" => json!({"type":self.owner,"order":self.id,"buy_type":1,"num":self.count}),
            "evt" => json!({"bid":self.owner,"aim":self.id,"num":self.count}),
            _ => json!({"eid":self.id,"num":1}),
        }
    }
}
pub(crate) fn shelf_limit(row: &Value) -> Result<u32> {
    for key in ["limit_count", "limit_month", "limit_week", "limit_day"] {
        let value = n(row, key)?;
        if value > 0 {
            return Ok(value);
        }
    }
    Ok(0)
}
pub(crate) fn page_key(command: u16, value: &Value) -> Result<String> {
    Ok(if command == 16660 {
        "16660".into()
    } else {
        format!("{command}:{}", n(value, "type")?)
    })
}
pub(crate) fn validate_page(command: u16, value: &Value) -> Result<Value> {
    let mut out = value.clone();
    match command {
        13401 => {
            if n(value, "code")? != 1 || n(value, "is_half")? > 1 {
                return Err(bad());
            }
            let mut ids = BTreeSet::new();
            for row in list(value, "item_list")? {
                if n(row, "item_id")? == 0 || !ids.insert(n(row, "item_id")?) {
                    return Err(bad());
                }
                let ext = list(row, "ext")?;
                let mut keys = BTreeSet::new();
                if ext.is_empty() {
                    return Err(bad());
                }
                for e in ext {
                    let k = n(e, "key")?;
                    n(e, "val")?;
                    if !(1..=4).contains(&k) || !keys.insert(k) {
                        return Err(bad());
                    }
                }
            }
        }
        13403 => {
            if n(value, "code")? != 1 || !SHOPS.contains(&n(value, "type")?) {
                return Err(bad());
            }
            let mut ids = BTreeSet::new();
            for row in list(value, "item_list")? {
                if n(row, "order")? == 0
                    || !ids.insert(n(row, "order")?)
                    || n(row, "item_id")? == 0
                    || n(row, "item_num")? == 0
                    || n(row, "pay_type")? == 0
                    || row.get("pay_type2").and_then(Value::as_u64).unwrap_or(0) > 0
                    || row.get("price2").and_then(Value::as_u64).unwrap_or(0) > 0
                    || n(row, "discount")? > n(row, "price")?
                    || shelf_limit(row)? > 0 && n(row, "has_buy")? > shelf_limit(row)?
                {
                    return Err(bad());
                }
            }
        }
        16660 => {
            let mut ids = BTreeSet::new();
            for event in list(value, "holiday_exchanges")? {
                if n(event, "bid")? == 0
                    || !ids.insert(n(event, "bid")?)
                    || n(event, "end_time")? == 0
                {
                    return Err(bad());
                }
                let mut aims = BTreeSet::new();
                for row in list(event, "exchange_list")? {
                    if n(row, "aim")? == 0
                        || !aims.insert(n(row, "aim")?)
                        || n(row, "expend_id")? == 0
                        || n(row, "expend_num")? == 0
                        || n(row, "buy_count")? > n(row, "limit_buy")? && n(row, "limit_buy")? > 0
                    {
                        return Err(bad());
                    }
                    let mut args = BTreeSet::new();
                    for arg in list(row, "aim_args")? {
                        if !args.insert(n(arg, "aim_args_key")?) {
                            return Err(bad());
                        }
                    }
                    if list(row, "item_list")?.is_empty() {
                        return Err(bad());
                    }
                    for item in list(row, "item_list")? {
                        if n(item, "bid")? == 0 || n(item, "num")? == 0 {
                            return Err(bad());
                        }
                    }
                }
            }
        }
        _ => return Err(bad()),
    }
    if let Some(object) = out.as_object_mut() {
        object.remove("msg");
    }
    Ok(out)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub(crate) role: Value,
    pub(crate) now: u32,
    pub(crate) resources: crate::crossladder::resources::Resources,
    pub(crate) pages: BTreeMap<String, Value>,
    pub(crate) cursor: u64,
    pub(crate) weekly_count: u32,
}
impl Snapshot {
    pub(crate) fn evidence(&self) -> Value {
        json!(self)
    }
    pub(crate) fn balance(&self) -> Result<u32> {
        n(&self.resources.wallet, "gold")
    }
    pub(crate) fn money(&self, bid: u32) -> Result<u64> {
        self.resources.total(bid)
    }
    pub(crate) fn quotes(&self, options: &Options) -> Result<Vec<Quote>> {
        let mut out = vec![];
        if options.task == "exchange" {
            for page in self.pages.values() {
                if page.get("holiday_exchanges").is_some() {
                    for event in list(page, "holiday_exchanges")? {
                        let expiry = n(event, "end_time")?;
                        if expiry <= self.now {
                            continue;
                        }
                        for row in list(event, "exchange_list")? {
                            if list(row, "aim_args")?
                                .iter()
                                .any(|a| a["aim_args_key"] == 3 && a["aim_args_val"] != 1)
                            {
                                continue;
                            }
                            let mut awards = BTreeMap::<u32, u64>::new();
                            for item in list(row, "item_list")? {
                                let e = awards.entry(n(item, "bid")?).or_default();
                                *e = e.checked_add(u64::from(n(item, "num")?)).ok_or_else(bad)?;
                            }
                            out.push(Quote {
                                kind: "evt".into(),
                                owner: n(event, "bid")?,
                                id: n(row, "aim")?,
                                count: 1,
                                currency: n(row, "expend_id")?,
                                unit: n(row, "expend_num")?,
                                awards,
                                left: n(row, "limit_buy")?.saturating_sub(n(row, "buy_count")?),
                                expiry,
                                source: row.clone(),
                                counter: 0,
                                weekly: false,
                            });
                        }
                    }
                } else {
                    let expiry = n(page, "refresh_time")?;
                    if expiry > 0 && expiry <= self.now {
                        continue;
                    }
                    for row in list(page, "item_list")? {
                        out.push(Quote {
                            kind: "shelf".into(),
                            owner: n(page, "type")?,
                            id: n(row, "order")?,
                            count: 1,
                            currency: n(row, "pay_type")?,
                            unit: if n(row, "discount")? > 0 {
                                n(row, "discount")?
                            } else {
                                n(row, "price")?
                            },
                            awards: BTreeMap::from([(
                                n(row, "item_id")?,
                                u64::from(n(row, "item_num")?),
                            )]),
                            left: shelf_limit(row)?.saturating_sub(n(row, "has_buy")?),
                            expiry,
                            source: row.clone(),
                            counter: 0,
                            weekly: false,
                        });
                    }
                }
            }
        } else {
            for row in list(normal_rules()?, "targets")? {
                if options.period != "all" && row["period"] != options.period {
                    continue;
                }
                let owner = n(row, "type")?;
                let page = self.pages.get(&format!("13401:{owner}")).ok_or_else(bad)?;
                if n(page, "is_half")? != 0 {
                    return Err("商城额外折扣未确认，未猜测价格".into());
                }
                let mut counter = 0;
                let mut limit = 0;
                for (k, field) in [
                    (4, "limit_count"),
                    (3, "limit_month"),
                    (2, "limit_week"),
                    (1, "limit_day"),
                ] {
                    let v = row.get(field).map_or(Ok(0), |_| n(row, field))?;
                    if v > 0 {
                        counter = k;
                        limit = v;
                        break;
                    }
                }
                let ext = list(page, "item_list")?
                    .iter()
                    .find(|v| v["item_id"] == row["id"]);
                let current = if counter == 0 {
                    self.weekly_count
                } else if let Some(ext) = ext {
                    n(
                        list(ext, "ext")?
                            .iter()
                            .find(|v| v["key"] == counter)
                            .ok_or_else(bad)?,
                        "val",
                    )?
                } else {
                    0
                };
                let target =
                    n(row, "wanted")?.min(if limit == 0 { n(row, "wanted")? } else { limit });
                if limit > 0 && current > limit {
                    return Err(bad());
                }
                let currency = match row["pay_type"].as_str() {
                    Some("gold") => 3,
                    Some("guild") => 10,
                    Some("arena_cent") => 8,
                    Some("secret_coin") => 42,
                    _ => return Err(bad()),
                };
                let unit = if n(row, "discount")? > 0 {
                    n(row, "discount")?
                } else {
                    n(row, "price")?
                };
                out.push(Quote {
                    kind: "mall".into(),
                    owner,
                    id: n(row, "id")?,
                    count: 1,
                    currency,
                    unit,
                    awards: BTreeMap::from([(n(row, "item_bid")?, u64::from(n(row, "item_num")?))]),
                    left: target.saturating_sub(current),
                    expiry: 0,
                    source: row.clone(),
                    counter,
                    weekly: counter == 0,
                });
            }
        }
        for (key, bid) in &options.expected {
            let mut bits = key.split(':');
            let owner = bits
                .next()
                .ok_or_else(bad)?
                .parse::<u32>()
                .map_err(|_| bad())?;
            let id = bits
                .next()
                .ok_or_else(bad)?
                .parse::<u32>()
                .map_err(|_| bad())?;
            if out
                .iter()
                .find(|q| q.kind == "shelf" && q.owner == owner && q.id == id)
                .is_none_or(|q| q.awards.keys().copied().collect::<Vec<_>>() != [*bid])
            {
                return Err("兑换货架商品已变化".into());
            }
        }
        Ok(out)
    }
    pub(crate) fn seed(&self, options: &Options) -> Result<Progress> {
        let quotes = self.quotes(options)?;
        let mut progress = Progress::initial(options);
        if options.task == "exchange" {
            if !options.cart.is_empty() {
                progress.cart = options.cart.clone();
            } else if options.auto {
                let mut scored = quotes
                    .iter()
                    .map(|q| {
                        let surplus = i128::from(self.money(q.currency).unwrap_or(0))
                            - i128::from(options.keep.get(&q.currency).copied().unwrap_or(0));
                        ((-surplus).div_euclid(i128::from(q.unit.max(1))), q)
                    })
                    .collect::<Vec<_>>();
                scored.sort_by(|(a, x), (b, y)| {
                    a.cmp(b)
                        .then_with(|| (&x.kind, x.owner, x.id).cmp(&(&y.kind, y.owner, y.id)))
                });
                progress.cart = scored
                    .into_iter()
                    .map(|(_, q)| (q.kind.clone(), q.owner, q.id, options.max_qty))
                    .collect();
            }
            // Reserve all initial allocations together. Later rewards cannot fund
            // an entry that the original initial-balance plan did not authorize.
            let requested=std::mem::take(&mut progress.cart);let mut available=self.resources.balances()?;let mut diamonds=options.diamonds;
            for(kind,owner,id,wanted)in requested{
                if progress.cart.len()>=options.maximum as usize||options.max_qty==0{continue;}
                let Some(q)=quotes.iter().find(|q|q.kind==kind&&q.owner==owner&&q.id==id)else{continue;};
                if q.unit==0||q.currency==15||[3,4].contains(&q.currency)&&!options.allow_diamonds{continue;}
                let amount=available.get(&q.currency).copied().unwrap_or(0).saturating_sub(options.keep.get(&q.currency).copied().unwrap_or(0));
                let mut count=wanted.min(q.left).min(u32::try_from(amount/u64::from(q.unit)).unwrap_or(u32::MAX));
                if [3,4].contains(&q.currency){count=count.min(diamonds/q.unit);}
                if count>0{let cost=u64::from(count)*u64::from(q.unit);let balance=available.entry(q.currency).or_default();*balance=balance.checked_sub(cost).ok_or_else(bad)?;if [3,4].contains(&q.currency){diamonds=diamonds.checked_sub(u32::try_from(cost).map_err(|_|bad())?).ok_or_else(bad)?;}progress.cart.push((kind,owner,id,count));}
            }
        } else {
            progress.cart = quotes
                .iter()
                .map(|q| (q.kind.clone(), q.owner, q.id, q.left))
                .collect();
        }
        Ok(progress)
    }
    pub(crate) fn plan(&self, options: &Options, progress: &Progress) -> Result<Option<Plan>> {
        if !options.writes() {
            return Ok(None);
        }
        let quotes = self.quotes(options)?;
        let cap = if options.task == "exchange" {
            progress.purchases
        } else {
            progress.units
        };
        if cap >= options.maximum {
            return Ok(None);
        }
        for (kind, owner, id, wanted) in &progress.cart {
            let key = format!("{kind}:{owner}:{id}");
            let used = progress.quantities.get(&key).copied().unwrap_or(0);
            if used > 0 && options.task == "exchange" {
                continue;
            }
            let Some(mut q) = quotes
                .iter()
                .find(|q| q.kind == *kind && q.owner == *owner && q.id == *id)
                .cloned()
            else {
                continue;
            };
            let mut qty =
                wanted
                    .saturating_sub(used)
                    .min(q.left)
                    .min(if options.task == "exchange" {
                        if options.cart.is_empty() {
                            options.max_qty
                        } else {
                            u32::MAX
                        }
                    } else {
                        1
                    });
            if q.unit == 0
                || q.currency == 15
                || qty == 0
                || [3, 4].contains(&q.currency) && !options.allow_diamonds
                || ![3, 4].contains(&q.currency)
                    && options.task != "exchange"
                    && !options.allow_tokens
                || q.weekly && !options.allow_unlimited
            {
                continue;
            }
            let available = self
                .money(q.currency)?
                .saturating_sub(options.keep.get(&q.currency).copied().unwrap_or(0));
            qty = qty.min(u32::try_from(available / u64::from(q.unit)).unwrap_or(u32::MAX));
            if [3, 4].contains(&q.currency) {
                qty = qty.min(options.diamonds.saturating_sub(progress.diamond_spent) / q.unit);
            }
            if qty == 0 {
                continue;
            }
            q.count = qty;
            let amount = q.unit.checked_mul(qty).ok_or_else(bad)?;
            let total = if q.currency == 3 { amount } else { 0 };
            return Ok(Some(Plan {
                quote: q,
                currency: quotes
                    .iter()
                    .find(|q| q.key() == key)
                    .ok_or_else(bad)?
                    .currency,
                amount,
                total,
                cost: if total == 0 {
                    BTreeMap::new()
                } else {
                    BTreeMap::from([("merchant".into(), total)])
                },
                progress: progress.clone(),
            }));
        }
        Ok(None)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Progress {
    pub(crate) cart: Vec<(String, u32, u32, u32)>,
    pub(crate) quantities: BTreeMap<String, u32>,
    pub(crate) purchases: u32,
    pub(crate) units: u32,
    pub(crate) diamond_spent: u32,
    pub(crate) completed: Vec<String>,
}
impl Progress {
    pub(crate) fn initial(_options: &Options) -> Self {
        Self {
            cart: vec![],
            quantities: BTreeMap::new(),
            purchases: 0,
            units: 0,
            diamond_spent: 0,
            completed: vec![],
        }
    }
    pub(crate) fn advanced(&self, plan: &Plan, id: &str) -> Result<Self> {
        if self != &plan.progress || self.completed.iter().any(|v| v == id) {
            return Err(bad());
        }
        let mut next = self.clone();
        next.completed.push(id.into());
        next.purchases += 1;
        next.units = next.units.checked_add(plan.quote.count).ok_or_else(bad)?;
        next.diamond_spent = next
            .diamond_spent
            .checked_add(if [3, 4].contains(&plan.currency) {
                plan.amount
            } else {
                0
            })
            .ok_or_else(bad)?;
        let q = next.quantities.entry(plan.quote.key()).or_default();
        *q = q.checked_add(plan.quote.count).ok_or_else(bad)?;
        Ok(next)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub(crate) quote: Quote,
    pub(crate) currency: u32,
    pub(crate) amount: u32,
    pub(crate) total: u32,
    pub(crate) cost: BTreeMap<String, u32>,
    pub(crate) progress: Progress,
}
impl Plan {
    pub(crate) fn diamond_income(&self)->Result<u64>{self.quote.awards.get(&3).copied().unwrap_or(0).checked_mul(u64::from(self.quote.count)).ok_or_else(bad)}
    pub(crate) fn command(&self) -> u16 {
        self.quote.command()
    }
    pub(crate) fn values(&self) -> Value {
        self.quote.values()
    }
    pub(crate) fn allowed(&self, before: &Snapshot, options: &Options) -> Result<()> {
        if before.plan(options, &self.progress)?.as_ref() != Some(self) {
            return Err(bad());
        }
        Ok(())
    }
}
#[path = "shop_purchase_settlement.rs"]
mod settlement;
pub(crate) use settlement::{delivered, native_snapshot};
#[path = "shop_purchase_resources.rs"]
mod resources;
#[cfg(test)]
#[path = "shop_purchase_tests.rs"]
mod tests;

#[path = "shop_purchase_legacy.rs"]
pub(crate) mod legacy;
