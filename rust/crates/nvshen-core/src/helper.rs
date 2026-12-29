//! Pure migration model for the native helper's thirteen switches and eleven results.
//! This module grants no account, transport, receipt or spending permission.
use serde_json::{json, Map, Value};

pub const KEYS: [&str; 13] = [
    "fp_switch", "dj_1", "dj_2", "dj_3", "tower_sweep", "guild_dun_sweep",
    "guild_donate", "egg_switch", "dungeon_sweep_1", "dungeon_sweep_2",
    "dungeon_sweep_3", "dungeon_sweep_4", "dungeon_sweep_5",
];
pub const GROUP_NAMES: [&str; 11] = [
    "自動贈領友情點", "金幣點金", "通天塔掃蕩", "公會副本", "公會捐獻",
    "自動收取並鑒定科研箱", "金幣副本", "經驗副本", "夥伴副本", "星艦副本", "芯片副本",
];
const GROUP_KEYS: [&[usize]; 11] = [
    &[0], &[1, 2, 3], &[4], &[5], &[6], &[7], &[8], &[9], &[10], &[11], &[12],
];
// Product defaults from task_config.py, never the user's task_params.json values.
const DEFAULTS: [u8; 13] = [1, 1, 0, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Options {
    saved: Value,
    values: [u8; 13],
    dry_run: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Disposition {
    Preview,
    Disabled,
    RequiresNativeAdmission,
}

impl Options {
    /// None/null/{} use the old GUI defaults. Any nonempty object is an explicit
    /// partial map: its omitted switches stay off, including dry_run-only maps.
    pub fn from_saved(value: Option<&Value>) -> Result<Self, String> {
        let defaults = || Self { saved: value.cloned().unwrap_or(Value::Null), values: DEFAULTS, dry_run: false };
        let Some(value) = value else { return Ok(defaults()); };
        if value.is_null() { return Ok(defaults()); }
        let values = value.as_object().ok_or("小助手参数必须为对象")?;
        if values.is_empty() { return Ok(defaults()); }
        let dry_run = match values.get("dry_run") {
            None => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => return Err("小助手预览开关必须为布尔值".into()),
        };
        let mut result = Self { saved: value.clone(), values: [0; 13], dry_run };
        for (index, key) in KEYS.iter().enumerate() {
            let Some(value) = values.get(*key) else { continue; };
            let sweep = matches!(index, 4 | 5 | 8..=12);
            let number = match value {
                Value::Bool(value) if !sweep => u64::from(*value),
                Value::Number(value) => value.as_u64().ok_or_else(|| format!("小助手 {key} 必须为非负整数"))?,
                _ => return Err(format!("小助手 {key} 开关或次数类型无效")),
            };
            if number > if sweep { 10 } else { 1 } {
                return Err(format!("小助手 {key} 开关或次数超出范围"));
            }
            result.values[index] = number as u8;
        }
        Ok(result)
    }

    pub(crate) fn parse(value:Option<&Value>)->Result<Self,String> {Self::from_saved(value)}
    pub(crate) fn saved(&self)->&Value {&self.saved}
    pub(crate) fn writes(&self)->bool {self.disposition()==Disposition::RequiresNativeAdmission}
    pub(crate) fn options_evidence(&self)->Value {json!({"raw":self.saved,"effective":self.request_body(),"dryRun":self.dry_run})}
    pub(crate) fn editable(&self)->Value {
        let mut values=Map::new();for (index,key) in KEYS.iter().enumerate() {
            values.insert((*key).into(),if matches!(index,4|5|8..=12){json!(self.values[index])}else{json!(self.values[index]!=0)});
        }values.insert("dry_run".into(),json!(self.dry_run));Value::Object(values)
    }
    pub fn disposition(&self) -> Disposition {
        if self.dry_run { Disposition::Preview }
        else if self.values.iter().all(|value| *value == 0) { Disposition::Disabled }
        else { Disposition::RequiresNativeAdmission }
    }

    pub fn value(&self, key: &str) -> Option<u8> {
        KEYS.iter().position(|known| *known == key).map(|index| self.values[index])
    }

    pub fn dry_run(&self) -> bool { self.dry_run }

    /// The order is native protocol order. Building this body grants no right
    /// to submit it. The future closed actor must bind original saved settings.
    pub fn request_body(&self) -> Value {
        json!({"args":KEYS.iter().zip(self.values).map(|(key,value)|json!({"key":key,"val":value})).collect::<Vec<_>>()})
    }

    /// Flags only; prices and permission must come from the native admission.
    pub fn selected_paid_point_tiers(&self) -> Vec<u8> {
        [2u8, 3u8].into_iter().filter(|tier| self.values[*tier as usize] != 0).collect()
    }

    fn group_enabled(&self, group: usize) -> bool {
        GROUP_KEYS[group].iter().any(|index| self.values[*index] != 0)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemStack { pub bid: u32, pub amount: u32 }

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Category {
    pub name: &'static str,
    pub code: u8,
    pub enabled: bool,
    pub successful: bool,
    pub items: Vec<ItemStack>,
}

impl Category {
    pub fn productive(&self) -> bool { !self.items.is_empty() }
    pub fn needs_manual_damage(&self) -> bool { self.name == GROUP_NAMES[3] && self.enabled && self.code == 2 }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome { Completed, Ready, Failed }

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeReport {
    categories: Vec<Category>,
}

impl NativeReport {
    /// Strict complete 10980 result parsing. A typed item_list is a server
    /// report; no wallet/inventory-credit claim is made by this pure model.
    pub fn validate(reply: &Value, options: &Options) -> Result<Self, String> {
        if options.disposition() != Disposition::RequiresNativeAdmission {
            return Err("小助手预览或全部关闭时没有执行回包可结算".into());
        }
        let reply = object(reply, &["results"])?;
        let rows = reply["results"].as_array().ok_or("小助手结果必须为列表")?;
        if rows.len() != GROUP_NAMES.len() {
            return Err("小助手必须返回原生11类结果".into());
        }
        let mut categories = Vec::with_capacity(rows.len());
        for (index, row) in rows.iter().enumerate() {
            let row = object(row, &["code", "item_list"])?;
            let code = uint(&row["code"], u8::MAX.into())? as u8;
            let maximum = if matches!(index, 3 | 5) { 2 } else { 1 };
            if code > maximum { return Err("小助手结果码未知，未重发".into()); }
            let awards = row["item_list"].as_array().ok_or("小助手产出必须为列表")?;
            if awards.len() > u16::MAX as usize { return Err("小助手产出列表超出原生范围".into()); }
            let mut items = Vec::with_capacity(awards.len());
            for award in awards {
                let award = object(award, &["item_bid", "item_num"])?;
                let bid = uint(&award["item_bid"], u32::MAX.into())? as u32;
                let amount = uint(&award["item_num"], u32::MAX.into())? as u32;
                if bid == 0 || amount == 0 { return Err("小助手产出道具或数量无效".into()); }
                // Duplicate IDs are distinct native stacks and must be preserved.
                items.push(ItemStack { bid, amount });
            }
            let enabled = options.group_enabled(index);
            let successful = code == 1 || index == 5 && code == 2;
            if !items.is_empty() && (!enabled || !successful) {
                return Err("小助手未勾选项或失败项出现产出，结果未确认".into());
            }
            categories.push(Category { name: GROUP_NAMES[index], code, enabled, successful, items });
        }
        Ok(Self { categories })
    }

    pub fn categories(&self) -> &[Category] { &self.categories }
    pub fn productive_categories(&self) -> usize {
        self.categories.iter().filter(|category| category.productive()).count()
    }
    pub fn failed_categories(&self) -> impl Iterator<Item = &Category> {
        self.categories.iter().filter(|category| category.enabled && !category.successful)
    }
    pub fn outcome(&self) -> Outcome {
        if self.failed_categories().next().is_some() { Outcome::Failed }
        else if self.productive_categories() > 0 { Outcome::Completed }
        else { Outcome::Ready }
    }
    pub fn evidence(&self) -> Value {
        json!({"kind":"native-helper","serverResultValidated":true,"categories":self.categories.iter().map(|category|json!({
            "name":category.name,"code":category.code,"enabled":category.enabled,
            "successful":category.successful,"productive":category.productive(),
            "item_list":category.items.iter().map(|item|json!({"item_bid":item.bid,"item_num":item.amount})).collect::<Vec<_>>()
        })).collect::<Vec<_>>()})
    }
}

fn object<'a>(value: &'a Value, fields: &[&str]) -> Result<&'a Map<String, Value>, String> {
    let value = value.as_object().ok_or("小助手回包结构不完整")?;
    if value.len() != fields.len() || fields.iter().any(|field| !value.contains_key(*field)) {
        return Err("小助手回包字段缺失或包含额外字段".into());
    }
    Ok(value)
}

fn uint(value: &Value, maximum: u64) -> Result<u64, String> {
    value.as_u64().filter(|value| *value <= maximum).ok_or_else(|| "小助手回包整数类型或范围无效".into())
}

#[cfg(test)]
#[path = "helper_domain_tests.rs"]
mod tests;

#[path="helper_settlement.rs"]
mod settlement;
pub(crate) use settlement::{Plan,Snapshot,Read,native_snapshot,outbound,delivered,read_commands,READ_COMMANDS};
