//! Separate, protected preferences; imports never touch transaction or scheduler state.
use crate::{accounts::no_redirect, care, credentials};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

const MAX_BYTES: usize = 4 * 1024 * 1024;
const PARAMETER_PRESET_PREFIX:&str="parameters:";
const LEGACY_DESKTOP_SETTINGS: &str = "desktop_settings.json";
const LEGACY_PRESET_FILES: [&str; 2] = ["daily_presets.json", "task_param_presets.json"];

#[cfg(windows)]
pub(crate) fn legacy_import_files() -> impl Iterator<Item = &'static str> {
    source_files::CONFIGS.into_iter().chain([LEGACY_DESKTOP_SETTINGS, desktop::LEGACY_UPDATE_SETTINGS])
}
#[path="settings/parameter_preset_scope.rs"]
mod parameter_preset_scope;
pub use parameter_preset_scope::ParameterPresetScope;
pub const CONTRACT: &str = include_str!("../../../data/settings-contract.json");
#[path="settings/migration_transfer.rs"]
pub(crate) mod migration_transfer;
#[path = "settings/local_workspace.rs"]
mod local_workspace;
#[path="settings/formation_settings.rs"]
pub mod formation;
pub type Result<T> = std::result::Result<T, String>;
fn storage_error() -> String {
    "设置文件不可用，原设置未覆盖".into()
}

#[cfg(test)]
pub(crate) mod guildwar_box;
pub(crate) fn contract() -> &'static Value {
    static CONTRACT_VALUE: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    CONTRACT_VALUE.get_or_init(|| {
        let mut value: Value = serde_json::from_str(CONTRACT).unwrap();
        let field = serde_json::from_str(include_str!("../../../data/stonedun-local-paid-field.json")).unwrap();
        value["params"]["stonedun"]["fields"].as_array_mut().unwrap().push(field);
        let field = serde_json::from_str(include_str!("../../../data/guildboss-local-paid-field.json")).unwrap();
        value["params"]["guildboss"]["fields"].as_array_mut().unwrap().push(field);
        let field = serde_json::from_str(include_str!("../../../data/tower-local-paid-field.json")).unwrap();
        value["params"]["tower"]["fields"].as_array_mut().unwrap().push(field);
        let field = serde_json::from_str(include_str!("../../../data/giftcode-directory-field.json")).unwrap();
        value["params"]["giftcode"]["fields"].as_array_mut().unwrap().push(field);
        value
    })
}

#[path = "settings/dispatch_saved_edits.rs"]
mod dispatch_saved_edits;
#[path = "settings/settings_publication.rs"]
mod publication;
#[path = "settings/stonedun_files.rs"]
mod source_files;
#[path = "settings/legacy_caretaker_pin.rs"]
pub(crate) mod legacy_caretaker_pin;
pub(crate) fn strict_config_object(raw:&[u8])->Result<Value>{source_files::object(raw)}
pub(crate) fn diagnostic_file(path:&Path,maximum:u64)->Result<Option<Zeroizing<Vec<u8>>>>{
    source_files::SourceFile::capture(path,maximum)?.map(|held|Ok(Zeroizing::new(held.diagnostic_raw()?.to_vec()))).transpose()
}
pub(crate) fn diagnostic_object(raw:&[u8])->Result<Value>{
    let value=source_files::strict_value_budget(raw,Some(&std::cell::Cell::new(150_000)))?;
    if !value.is_object(){return Err(storage_error());}Ok(value)
}
pub(crate) fn strict_json_value(raw:&[u8])->Result<Value>{source_files::strict_value(raw)}
#[cfg(windows)]
pub(crate) fn legacy_caretaker_state(file: &File) -> Result<Value> {
    source_files::legacy_caretaker_state(file)
}
#[path = "settings/owned_role_bindings.rs"]
pub(crate) mod owned_role_bindings;
#[path="settings/source_lock_settings.rs"]
pub(crate) mod source_initialization;
#[path = "settings/settings_account_source.rs"]
pub(crate) mod account_source;
#[path="settings/holy_refine_settings.rs"]
mod holy_refine_settings;
#[path="settings/desktop_preferences.rs"]
pub mod desktop;
#[path="settings/first_attach_preferences.rs"]
mod first_attach_preferences;
#[path="settings/backup_store.rs"]
mod backup_store;
#[path="settings/daily_preset_undo.rs"]
mod daily_preset_undo;
pub use daily_preset_undo::Summary as DailyPresetUndo;
#[path = "settings/recruit_settings.rs"]
pub(crate) mod recruit;
#[path="settings/arena235_settings.rs"]
pub(crate) mod arena235;
#[path="settings/guildboss_settings.rs"]
pub(crate) mod guildboss;
pub use guildboss::ReplacementGuard as GuildbossReplacementGuard;
#[path="settings/usegift_settings.rs"]
pub(crate) mod usegift;
#[path="settings/helper_settings.rs"]
pub(crate) mod helper;
#[path="settings/daily_complete_settings.rs"]
pub(crate) mod daily_complete;
#[path="settings/heaven_settings.rs"]
pub(crate) mod heaven;
#[path="settings/bossrealm_settings.rs"]
pub(crate) mod bossrealm;
#[path="settings/endless2_settings.rs"]
pub(crate) mod endless2;
#[path="settings/guildbox_settings.rs"]
pub(crate) mod guildbox;
#[path="settings/element_settings.rs"]
pub(crate) mod element;
#[path="settings/story_sweep_settings.rs"]
pub(crate) mod story_sweep;
#[path="settings/pyramid_settings.rs"]
pub(crate) mod pyramid;
#[path="settings/blackshop_settings.rs"]
pub(crate) mod blackshop;
#[path = "settings/recruit_policy.rs"]
pub(crate) mod recruit_policy;
#[path = "settings/stonedun_settings.rs"]
pub(crate) mod stonedun;
#[path = "settings/stonedun_legacy_owner.rs"]
pub(crate) mod stonedun_legacy_owner;
#[cfg(all(test, windows))]
#[path = "settings/stonedun_persist_windows_tests.rs"]
mod stonedun_persist_windows_tests;
pub(crate) mod hotel_date;
#[path = "settings/hotel_date_editor.rs"]
mod hotel_date_editor;
pub use hotel_date_editor::{DateTierEdit, HotelDateEditorState};

const ACTIVITY_DISCOVERY_ENABLED: &str = "nvshen_activity_discovery_enabled";
const LAST_LOGIN_NAME: &str = "nvshen_last_login_name";
const LEGACY_LOGIN_CHANNEL: &str = "nvshen_legacy_login_channel";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Workspace {
    pub dense: bool,
    pub auto_reconnect: bool,
    #[serde(default)]
    pub full_approval: bool,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            dense: true,
            auto_reconnect: true,
            full_approval: false,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preset {
    pub name: String,
    pub tasks: Vec<String>,
    pub params: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dispatch_origin: Option<dispatch_saved_edits::PresetOrigin>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    schema: u8,
    #[serde(default,skip_serializing_if="Option::is_none")]
    global_formation: Option<u8>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    holy_refine_options: Option<Value>,
    #[serde(default="desktop::defaults")]
    desktop: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    optional_update_download: Option<bool>,
    workspace: Workspace,
    selected: Vec<String>,
    params: BTreeMap<String, Value>,
    care: Value,
    presets: BTreeMap<String, Preset>,
    archive: BTreeMap<String, Value>,
    #[serde(default)]
    legacy_source: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_workspace: Option<local_workspace::Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dispatch_saved_edits: Option<dispatch_saved_edits::Saved>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stonedun_import: Option<stonedun::ImportProof>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recruit_saved_care: Option<recruit_policy::Saved>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    daily_preset_undo: Option<daily_preset_undo::Undo>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskSource {
    Legacy,
    Local,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(skip_serializing_if="Option::is_none")]
    pub daily_preset_undo:Option<DailyPresetUndo>,
    pub revision: Option<String>,
    pub first_legacy_attach: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_source: Option<TaskSource>,
    pub workspace: Workspace,
    pub activity_discovery_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_login_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_login_channel: Option<crate::login::Channel>,
    pub batch_concurrency: u8,
    pub selected: Vec<String>,
    pub params: BTreeMap<String, Value>,
    pub care: Value,
    pub presets: BTreeMap<String, Preset>,
    pub issues: Vec<String>,
}

impl Snapshot {
    pub fn require_preset_run(&self, revision: Option<&str>, key: &str, keys: &[String]) -> Result<()> {
        let saved = self.presets.get(key).filter(|_| !key.starts_with(PARAMETER_PRESET_PREFIX));
        if revision.is_none() || self.revision.as_deref() != revision || self.task_source.is_none()
            || saved.is_none_or(|preset| preset.tasks.iter().filter(|task| *task != "guildrace").ne(keys.iter())) {
            return Err("预设、任务顺序或设置已变化，未执行任务".into());
        }
        Ok(())
    }
}

fn default_document() -> Document {
    let contract = contract();
    let params = contract["params"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, spec)| {
            let row: Map<_, _> = spec["fields"]
                .as_array()
                .unwrap()
                .iter()
                .map(|field| {
                    (
                        field["name"].as_str().unwrap().into(),
                        field["default"].clone(),
                    )
                })
                .collect();
            (key.clone(), Value::Object(row))
        })
        .collect();
    let selected = crate::tasks()
        .unwrap()
        .into_iter()
        .filter(|t| t.selected_by_default)
        .map(|t| t.key)
        .collect();
    Document {
        schema: 1,
        global_formation: None,
        holy_refine_options: None,
        desktop: desktop::defaults(),
        optional_update_download: None,
        workspace: Workspace::default(),
        selected,
        params,
        care: care::defaults(),
        presets: serde_json::from_value(contract["presets"].clone()).unwrap(),
        archive: BTreeMap::new(),
        legacy_source: None,
        local_workspace: None,
        dispatch_saved_edits: None,
        stonedun_import: None,
        recruit_saved_care: None,
        daily_preset_undo:None,
    }
}

fn canonical_selection(keys: &[String]) -> Result<Vec<String>> {
    let known: HashSet<_> = crate::tasks()
        .map_err(|_| storage_error())?
        .into_iter()
        .map(|t| t.key)
        .collect();
    let mut output = Vec::new();
    let mut seen = HashSet::new();
    let grouped = keys.iter().any(|key| key == "reset_2day");
    for key in keys {
        if grouped && ["heroexpedit", "interstellar", "labyrinth"].contains(&key.as_str()) {
            continue;
        }
        let expanded: Vec<&str> = match key.as_str() {
            "heroexpedit" => vec!["interstellar"],
            "endless" => vec!["endless2"],
            "reset_2day" => vec!["reset_2day"],
            other => vec![other],
        };
        for key in expanded {
            if known.contains(key) && seen.insert(key.to_owned()) {
                output.push(key.to_owned());
            }
        }
    }
    Ok(output)
}

pub fn validate_field(field: &Value, value: &Value) -> bool {
    match field["kind"].as_str() {
        Some("bool") => value.is_boolean(),
        Some("int") => value.as_i64().is_some_and(|v| {
            v >= field
                .get("min")
                .and_then(Value::as_i64)
                .unwrap_or(i32::MIN as i64)
                && v <= field
                    .get("max")
                    .and_then(Value::as_i64)
                    .unwrap_or(i32::MAX as i64)
        }),
        Some("choice") => field["options"]
            .as_array()
            .is_some_and(|options| options.iter().any(|option| option["value"] == *value)),
        Some("text" | "str") => value
            .as_str()
            .is_some_and(|s| s.len() <= 65536 && !s.contains('\0')),
        _ => false,
    }
}

fn task_patch<'a>(key:&str,patch:&'a Value)->Result<(&'static [Value],&'a Map<String,Value>)>{
    let spec=contract()["params"].get(key).ok_or("该任务暂无参数定义")?;
    let fields=spec["fields"].as_array().ok_or_else(storage_error)?;
    let row=patch.as_object().ok_or("任务参数须为对象")?;
    for (name,value) in row{
        let field=fields.iter().find(|field|field["name"].as_str()==Some(name))
            .ok_or("未知任务参数，未保存")?;
        if !validate_field(field,value){return Err(format!("{}无效，未保存",field["label"].as_str().unwrap()));}
        if key=="dispatch" && matches!(name.as_str(),"want_ids"|"block_ids"){
            crate::dispatch_plan::editor_ids(Some(value))?;
        }
    }
    Ok((fields,row))
}

fn view(document: Document, revision: Option<String>) -> Result<Snapshot> {
    recruit_policy::verify(&document)?;
    if let Some(whitelist)=backup_store::restored_whitelist(&document){
        crate::settings_backup::validate_restored_whitelist(whitelist)?;
    }
    if document.schema != 1
        || document.params.len() > 1000
        || document.presets.len() > 100
        || document.archive.len() > 16
        || (document.local_workspace.is_some() && (document.legacy_source.is_none()
            || document.stonedun_import.is_some()
            || source_files::CONFIGS.iter().any(|name| document.archive.contains_key(*name))))
    {
        return Err(storage_error());
    }
    let care = care::validate(&document.care)?;
    let specs = contract();
    let mut params = BTreeMap::new();
    let mut issues = Vec::new();
    for (key, spec) in specs["params"].as_object().unwrap() {
        let saved = document.params.get(key).and_then(Value::as_object);
        let workspace_bet = (key=="labyrinth" &&
            (document.legacy_source.is_none() || document.local_workspace.is_some()))
            .then(||json!(labyrinth::workspace_bet(saved)));
        let workspace_pass_activation = (key == "battlepass"
            && (document.legacy_source.is_none() || document.local_workspace.is_some()))
            .then(|| json!(battlepass::workspace_activation_saved(saved)));
        let workspace_quick_buy = (key == "fastcombat"
            && (document.legacy_source.is_none() || document.local_workspace.is_some())
            && saved.and_then(|row| row.get("buy_50")).is_none_or(Value::is_boolean))
            .then(|| json!(quickbattle::workspace_buy_saved(saved)));
        let workspace_shop_preview = shop_purchase::workspace_preview(&document, key);
        let helper_display=if key=="helper" {
            let raw=shop_purchase::effective_workspace_plan(&document,key);
            crate::helper::Options::parse(Some(&raw)).ok().map(|options|options.editable())
        }else{None};
        if document.params.contains_key(key) && saved.is_none() && helper_display.is_none()
            && !(key == "shops" && document.params[key].is_null()) {
            issues.push(format!("{}：参数不是对象", spec["title"].as_str().unwrap()));
        }
        let mut values = if matches!(key.as_str(),"homeworld"|"halidom"|"yanfu")||key=="heavenruins"||key=="actchain"||key=="actclaim"||key=="starup"||key=="pvp"||key=="guildrace"||key=="guildwar"||key=="exchange"||key=="mallbuy"||key=="mallbuy_daily"||key=="blackshop"||key=="crossarena"||key=="arenateam"||key=="arenamany"||crate::cycle_groups::KEYS.contains(&key.as_str())||key=="crossladder"||key=="elitematch"||key=="stargodup"||key=="wish"||key=="trial"||key=="training"||key=="practise"||key=="primus"||key=="gemrealm" {saved.cloned().unwrap_or_default()}else{Map::new()};
        if workspace_shop_preview.is_some() {
            values.remove(shop_purchase::WORKSPACE_PURCHASE);
        }
        for field in spec["fields"].as_array().unwrap() {
            let name = field["name"].as_str().unwrap();
            let value = helper_display.as_ref().and_then(|row|row.get(name))
                .or_else(||if name=="mora_bet"{workspace_bet.as_ref()}else{None})
                .or_else(||if name=="unlock_profitable"{workspace_pass_activation.as_ref()}else{None})
                .or_else(||if name=="buy_50"{workspace_quick_buy.as_ref()}else{None})
                .or_else(||if name=="dry_run"{workspace_shop_preview.as_ref()}else{None})
                .or_else(||saved.and_then(|row| row.get(name)))
                .unwrap_or(&field["default"]);
            if !validate_field(field, value) {
                issues.push(format!(
                    "{}：{}需要重新设置",
                    spec["title"].as_str().unwrap(),
                    field["label"].as_str().unwrap()
                ));
            }
            // Invalid imported values stay protected in the document, not coerced into authorization.
            values.insert(
                name.into(),
                if validate_field(field, value) {
                    value.clone()
                } else {
                    Value::Null
                },
            );
        }
        if key == "shops" {
            // `only` is an original read selection although the legacy editor has no fields.
            // Preserve invalid rows too so execution rejects them instead of querying all shops.
            let row = document.params.get(key).cloned().unwrap_or_else(|| json!({}));
            if let Err(error) = crate::free_rewards::ShopOptions::from_saved(&row) {
                issues.push(error);
            }
            params.insert(key.clone(), row);
        } else {
            params.insert(key.clone(), Value::Object(values));
        }
    }
    let first_legacy_attach = first_attach_preferences::eligible(&document);
    let last_login_name = last_login_name(&document);
    let mut presets = BTreeMap::new();
    for (key, preset) in document.presets {
        if key.is_empty()
            || key.len() > 256
            || preset.name.trim().is_empty()
            || preset.name.len() > 512
            || preset.tasks.len() > 1000
        {
            return Err(storage_error());
        }
        let mut exposed = BTreeMap::new();
        for (task, values) in &preset.params {
            if task == "shops" {
                exposed.insert(task.clone(), values.clone());
                continue;
            }
            if let (Some(spec), Some(values)) = (specs["params"].get(task), values.as_object()) {
                let filtered: Map<_, _> = spec["fields"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|field| {
                        let name = field["name"].as_str().unwrap();
                        values
                            .get(name)
                            .or_else(|| (task == "giftcode" && name == "read_directory_codes")
                                .then_some(&field["default"]))
                            .filter(|value| validate_field(field, value))
                            .map(|value| (name.into(), value.clone()))
                    })
                    .collect();
                exposed.insert(task.clone(), Value::Object(filtered));
            }
        }
        let tasks = if key.starts_with(PARAMETER_PRESET_PREFIX) {
            canonical_selection(&preset.tasks)?
        } else {
            crate::cycle_groups::canonical_keys(preset.tasks)
        };
        presets.insert(
            key,
            Preset {
                name: preset.name,
                tasks,
                params: exposed,
                dispatch_origin: None,
            },
        );
    }
    Ok(Snapshot {
        daily_preset_undo:daily_preset_undo::summary(&document.daily_preset_undo)?,
        revision,
        first_legacy_attach,
        task_source: document.legacy_source.as_ref().map(|_| {
            if document.local_workspace.is_some() { TaskSource::Local } else { TaskSource::Legacy }
        }),
        last_login_name,
        default_login_channel: stored_login_channel(&document.desktop),
        workspace: document.workspace,
        activity_discovery_enabled: activity_discovery_setting(&document.desktop),
        batch_concurrency: legacy_batch_concurrency(&document.archive),
        selected: canonical_selection(&document.selected)?,
        params,
        care,
        presets,
        issues,
    })
}

fn read(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    publication::check_clear(path)?;
    let result = read_unchecked(path);
    publication::check_clear(path)?;
    result
}
fn read_unchecked(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    no_redirect(path).map_err(|_| storage_error())?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(storage_error()),
    };
    if !file.metadata().map_err(|_| storage_error())?.is_file() {
        return Err(storage_error());
    }
    let mut raw = Zeroizing::new(Vec::new());
    file.take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| storage_error())?;
    if raw.len() > MAX_BYTES {
        return Err(storage_error());
    }
    Ok(Some(raw))
}
fn digest(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}
fn decode(raw: Option<&[u8]>) -> Result<Document> {
    #[cfg(test)]
    stonedun_legacy_owner::decoded_document();
    let Some(raw) = raw else {
        return Ok(default_document());
    };
    let text = std::str::from_utf8(raw).map_err(|_| storage_error())?;
    let plain = credentials::unprotect(text).map_err(|error| {
        #[cfg(test)]
        eprintln!("[settings-test] stage=unprotect error={error:?}");
        let _ = error;
        storage_error()
    })?;
    serde_json::from_slice(&plain).map_err(|error| {
        #[cfg(test)]
        eprintln!("[settings-test] stage=decode error={error:?}");
        let _ = error;
        storage_error()
    })
}

fn merge_legacy_task_row(
    task: &str, previous: Option<&Value>, saved: Option<&Value>, incoming: &Value,
) -> Option<Value> {
    if previous == Some(incoming) {
        return None;
    }
    let independent: &[&str] = match task {
        "bag" => &["pages", "min_num"],
        "giftcode" => &["dry_run"],
        "lucky" => &["claim", "max_claim", "dry_run"],
        // Keep filters, refresh controls and spending switches together.
        "dispatch" => &["max_orders", "quality_min", "prefer"],
        _ => return Some(incoming.clone()),
    };
    let (Some(current), Some(next)) = (saved.and_then(Value::as_object), incoming.as_object()) else {
        return Some(incoming.clone());
    };
    let defaults;
    let before = match previous {
        Some(row) => match row.as_object() {
            Some(row) => row,
            None => return Some(incoming.clone()),
        },
        None => {
            defaults = default_document();
            defaults.params[task].as_object().unwrap()
        }
    };
    let grouped = |key: &str| !independent.contains(&key)
        && !(task == "giftcode" && key == "read_directory_codes" && !next.contains_key(key));
    let grouped_change = before.iter().filter(|(key, _)| grouped(key))
        .ne(next.iter().filter(|(key, _)| grouped(key)));
    let mut combined = if grouped_change { next.clone() } else { current.clone() };
    for &field in independent {
        let was = before.get(field);
        let now = next.get(field);
        let saved = current.get(field);
        if let Some(value) = if (now.is_some() && now != was) || saved == was {
            now
        } else {
            saved
        } {
            combined.insert(field.into(), value.clone());
        } else {
            combined.remove(field);
        }
    }
    Some(Value::Object(combined))
}

fn apply_legacy_desktop(document: &mut Document, incoming: &Value, reread: bool) -> Result<()> {
    let defaults;
    let previous = if reread {
        defaults = desktop::defaults();
        Some(document.archive.get(LEGACY_DESKTOP_SETTINGS).unwrap_or(&defaults))
    } else {
        None
    };
    let target = document.desktop.as_object_mut().ok_or_else(storage_error)?;
    for (key, value) in incoming.as_object().ok_or_else(storage_error)? {
        if matches!(key.as_str(), ACTIVITY_DISCOVERY_ENABLED | LAST_LOGIN_NAME | LEGACY_LOGIN_CHANNEL
            | backup_store::RESTORED_WHITELIST | backup_store::RETAINED_DESKTOP_SOURCE)
        {
            continue;
        }
        if previous.and_then(|row| row.get(key)) != Some(value) {
            target.insert(key.clone(), value.clone());
        }
    }
    Ok(())
}

fn legacy_presets(files: &BTreeMap<String, Value>) -> Result<BTreeMap<String, Preset>> {
    let mut result = BTreeMap::new();
    if let Some(presets) = files.get(LEGACY_PRESET_FILES[0]) {
        for (key, value) in presets.as_object().ok_or("旧日常预设格式无效")? {
            if key.starts_with(PARAMETER_PRESET_PREFIX) {
                return Err("旧日常方案使用了保留的参数预设编号，未导入".into());
            }
            result.insert(key.clone(), Preset {
                name: value.get("name").and_then(Value::as_str).unwrap_or(key).to_owned(),
                tasks: serde_json::from_value(value.get("tasks").cloned().unwrap_or(json!([])))
                    .map_err(|_| "旧预设任务格式无效")?,
                params: serde_json::from_value(value.get("params").cloned().unwrap_or(json!({})))
                    .map_err(|_| "旧预设参数格式无效")?,
                dispatch_origin: None,
            });
        }
    }
    if let Some(presets) = files.get(LEGACY_PRESET_FILES[1]) {
        for (name, params) in presets.as_object().ok_or("旧参数预设格式无效")? {
            let params: BTreeMap<String, Value> =
                serde_json::from_value(params.clone()).map_err(|_| "旧参数预设格式无效")?;
            result.insert(format!("{PARAMETER_PRESET_PREFIX}{name}"), Preset {
                name: name.clone(),
                tasks: params.keys().cloned().collect(),
                params,
                dispatch_origin: None,
            });
        }
    }
    Ok(result)
}

fn merge_legacy_presets(
    document: &mut Document, incoming: BTreeMap<String, Preset>, same_source: bool,
    previous: Option<&BTreeMap<String, Preset>>, foreign_source: Option<&Path>,
) -> Result<bool> {
    let mut changed = false;
    'incoming: for (key, mut preset) in incoming {
        if let Some(source) = foreign_source {
            if let Some(row) = preset.params.get_mut("giftcode") {
                if let Some(path) = row.get("codes_file") {
                    let path = path.as_str().ok_or("预设的礼包码文件路径格式无效")?;
                    let path = crate::giftcode_sources::migration_file_path(path)?;
                    if !path.is_empty() && !Path::new(path).is_absolute() {
                        return Err(format!("预设「{}」引用了相对礼包码文件，请先在原目录将码表保存为文本", preset.name));
                    }
                }
                crate::giftcode_sources::freeze_directory_codes(source, row)?;
            }
        }
        let is_parameter = key.starts_with(PARAMETER_PRESET_PREFIX);
        if previous.is_none() && is_parameter && parameter_preset_scope::preset_key(&preset.name)?.1 != key {
            return Err("旧参数预设名称无效，未导入".into());
        }
        let same_content = |row: &Preset| row.tasks == preset.tasks && row.params == preset.params;
        if let Some(previous) = previous {
            let current = document.presets.get(&key);
            let base = previous.get(&key);
            if same_source && base.is_some_and(|old| old.name == preset.name && same_content(old)) {
                continue;
            }
            if current.zip(base).is_some_and(|(saved, old)| {
                saved.dispatch_origin.is_none() && saved.name == old.name
                    && saved.tasks == old.tasks && saved.params == old.params
            }) {
                document.presets.insert(key, preset);
                changed = true;
                continue;
            }
        }
        let matching = |name: &str| {
            document.presets.iter().filter(|(id, row)| {
                id.starts_with(PARAMETER_PRESET_PREFIX) == is_parameter && row.name == name
            }).fold((false, false), |(_, same), (_, row)| {
                (true, same || same_content(row))
            })
        };
        let (name_exists, duplicate) = matching(&preset.name);
        if duplicate {
            continue;
        }
        // A full import has already staged its new archive for dispatch source checks.
        let archived_key = !is_parameter && previous.map_or_else(
            || document.archive.get(LEGACY_PRESET_FILES[0]).is_some_and(|rows| rows.get(&key).is_some()),
            |prior| prior.contains_key(&key),
        );
        let target = if document.presets.contains_key(&key) || (!same_source && archived_key) || name_exists {
            let mut copy = None;
            for number in 1..=100 {
                let name = if number == 1 { format!("{}（旧版）", preset.name) }
                    else { format!("{}（旧版 {}）", preset.name, number) };
                let (exists, duplicate) = matching(&name);
                if duplicate {
                    continue 'incoming;
                }
                if !exists {
                    let id = if is_parameter { parameter_preset_scope::preset_key(&name)?.1 }
                        else { format!("user-{}", uuid::Uuid::new_v4()) };
                    if !document.presets.contains_key(&id) {
                        copy = Some((name, id));
                        break;
                    }
                }
            }
            let (name, id) = copy.ok_or("没有可用的预设副本名称，未导入")?;
            if (same_source || previous.is_some()) && !is_parameter {
                preset.dispatch_origin = dispatch_saved_edits::imported_preset_origin(
                    document, &key, &preset,
                )?;
            }
            preset.name = name;
            id
        } else {
            key
        };
        document.presets.insert(target, preset);
        changed = true;
    }
    Ok(changed)
}

fn require_no_legacy_records(source: &Path) -> Result<()> {
    let unavailable = || "原旧版目录无法核对，未更换来源；可使用「只导入旧版预设」".to_owned();
    let retained = || "原目录有钻石账本、执行历史、任务收据、定时计划或托管进度，未更换来源；可使用「只导入旧版预设」".to_owned();
    no_redirect(source).map_err(|_| unavailable())?;
    for entry in fs::read_dir(source).map_err(|_| unavailable())? {
        let entry = entry.map_err(|_| unavailable())?;
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let base = ["-wal", "-shm", "-journal"].iter()
            .find_map(|suffix| name.strip_suffix(*suffix)).unwrap_or(&name);
        if matches!(base, "diamond_spending.sqlite3" | "free_reward_receipts.sqlite3"
            | "arena_daily_wins.sqlite3" | "gem_claims.json"
            | "gem_claims.json.publication-pending.json" | "schedule.json" | "unattended.json")
        {
            return Err(retained());
        }
        if matches!(base, "result_history" | "care_reconciliation") || base.ends_with("_receipts") {
            let path = entry.path();
            no_redirect(&path).map_err(|_| unavailable())?;
            if !entry.file_type().map_err(|_| unavailable())?.is_dir()
                || fs::read_dir(path).map_err(|_| unavailable())?.next().is_some()
            {
                return Err(retained());
            }
        }
    }
    Ok(())
}

fn activity_discovery_setting(desktop: &Value) -> bool {
    desktop
        .get(ACTIVITY_DISCOVERY_ENABLED)
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

fn valid_login_name(name: &str) -> Option<&str> {
    let name = name.trim();
    if name.is_empty() || name.len() > 256 || name.contains(['\0', '\r', '\n']) {
        return None;
    }
    Some(name)
}

fn last_login_name(document: &Document) -> Option<String> {
    document.desktop.get(LAST_LOGIN_NAME).and_then(Value::as_str).and_then(valid_login_name)
        .or_else(|| valid_login_name(document.archive.get("gui_state.json")?.get("account")?.as_str()?))
        .map(str::to_owned)
}

fn stored_login_channel(desktop: &Value) -> Option<crate::login::Channel> {
    serde_json::from_value(desktop.get(LEGACY_LOGIN_CHANNEL)?.clone()).ok()
}

fn read_legacy_login_channel(folder: &Path) -> Option<crate::login::Channel> {
    let raw = read_unchecked(&folder.join("config.json")).ok()??;
    let config = strict_json_value(&raw).ok()?;
    let channel = config.get("channel")?;
    if channel.as_str()?.trim().is_empty() {
        return None;
    }
    crate::accounts::legacy_channel(Some(channel), crate::login::Channel::Gjx).ok()
}

fn legacy_batch_concurrency(archive: &BTreeMap<String, Value>) -> u8 {
    let saved = archive.get("gui_state.json").and_then(|gui| gui.get("concurrency"));
    // The old spin box used int(value or 12), then applied its 1..=12 range.
    let value = match saved {
        Some(Value::Number(value)) => value.as_f64().filter(|n| *n != 0.0).map(|n| n as i64),
        Some(Value::String(value)) => value.trim().parse::<i64>().ok(),
        Some(Value::Bool(true)) => Some(1),
        _ => None,
    };
    value.map_or(12, |n| n.clamp(1, 12) as u8)
}

pub(crate) fn probe_update_document(input: impl Read, stamp: &str) -> Result<()> {
    let mut bytes = Zeroizing::new(Vec::new());
    input.take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| storage_error())?;
    if bytes.len() > MAX_BYTES {
        return Err(storage_error());
    }
    let raw = if stamp == "absent" && bytes.is_empty() {
        None
    } else if !bytes.is_empty() && digest(&bytes) == stamp {
        Some(bytes.as_slice())
    } else {
        return Err("更新自检设置与原版本不一致，未替换".into());
    };
    let document = decode(raw)?;
    dispatch_saved_edits::verify(&document)?;
    view(document, None).map(drop)
}

#[derive(Clone)]
pub struct Store {
    path: PathBuf,
}
impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        let raw = read(&self.path)?;
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        let source = self.selected_source(&document)?;
        let external_legacy = document.local_workspace.is_none();
        let mut snapshot = view(document, raw.as_ref().map(|r| digest(r)))?;
        // Earlier imports did not store this display preference. Read only
        // the channel from the already selected source in that case.
        if external_legacy && snapshot.default_login_channel.is_none() {
            snapshot.default_login_channel = source.as_deref().and_then(read_legacy_login_channel);
        }
        Ok(snapshot)
    }
    /// Test-only external writer: deliberately bypasses cooperative publication
    /// to inject a real protected-byte change while an original execution owns
    /// its lease. A rejected GUI save never counts as an injected fault.
    #[cfg(test)]
    pub(crate) fn inject_external_change_for_test(&self,expected:Option<&str>,change:impl FnOnce(&mut Value))->Result<()> {
        let raw=read(&self.path)?.ok_or_else(storage_error)?;
        if Some(digest(&raw)).as_deref()!=expected{return Err("fixture original settings revision changed before fault".into());}
        let mut value=serde_json::to_value(decode(Some(&raw))?).map_err(|_|storage_error())?;
        let before=value.clone();change(&mut value);
        if value==before{return Err("fixture did not inject a settings change".into());}
        let document:Document=serde_json::from_value(value).map_err(|_|storage_error())?;
        let plain=Zeroizing::new(serde_json::to_vec(&document).map_err(|_|storage_error())?);
        let output=credentials::protect(&plain).map_err(|_|storage_error())?;
        let mut file=OpenOptions::new().write(true).truncate(true).open(&self.path).map_err(|_|storage_error())?;
        file.write_all(output.as_bytes()).and_then(|_|file.sync_all()).map_err(|_|storage_error())?;
        let after=read(&self.path)?.ok_or_else(storage_error)?;
        if after.as_slice()!=output.as_bytes()||digest(&after)==digest(&raw){return Err("fixture settings fault was not published".into());}Ok(())
    }
    #[cfg(test)]
    pub(crate) fn inject_external_care_for_test(&self,expected:Option<&str>,care_value:Value)->Result<()> {
        let raw=read(&self.path)?.ok_or_else(storage_error)?;
        if Some(digest(&raw)).as_deref()!=expected{return Err("fixture original care revision changed".into());}
        let mut document=decode(Some(&raw))?;
        let policy=recruit_policy::prepare(&document)?;
        let input=recruit_policy::SaveInput::capture(None,&care_value)?;
        document.care=care::validate(&care_value)?;
        policy.record_save(&mut document,input)?;
        let changed=serde_json::to_value(document).map_err(|_|storage_error())?;
        self.inject_external_change_for_test(expected,move|current|*current=changed)
    }
    pub fn legacy_source(&self) -> Result<Option<PathBuf>> {
        let raw = read(&self.path)?;
        self.selected_source(&decode(raw.as_deref().map(Vec::as_slice))?)
    }
    pub(crate) fn activity_cadence_override(&self) -> Result<Option<Value>> {
        let Some(source) = self.legacy_source()? else { return Ok(None) };
        let file = source_files::SourceFile::capture(
            &source.join("activity_cadence.json"), MAX_BYTES as u64,
        )?;
        file.map(|file| source_files::object(file.raw())).transpose()
    }
    /// The host holds the current data generation while this explicit maintenance action runs.
    pub fn archive_legacy_history(&self, revision: &str) -> Result<crate::legacy_history::ArchiveReport> {
        let current_source = || {
            let raw = read(&self.path)?.ok_or("没有已导入的旧版记录目录")?;
            if digest(&raw) != revision {
                return Err("旧版目录设置已变化，请重新读取记录".to_owned());
            }
            let document = decode(Some(raw.as_slice()))?;
            if document.local_workspace.is_some() { return Err("本机工作区没有已导入的旧版记录目录".into()); }
            document.legacy_source.ok_or_else(|| "没有已导入的旧版记录目录".to_owned())
        };
        let source = current_source()?;
        #[cfg(target_os = "android")]
        {
            let generation = self.path.parent().ok_or_else(storage_error)?;
            if generation.parent().and_then(Path::file_name).and_then(|name| name.to_str()) != Some("data-generations")
                || source.canonicalize().map_err(|_| storage_error())?
                    != generation.join("legacy").canonicalize().map_err(|_| storage_error())?
            {
                return Err("手机端只能归档已迁入应用的旧版历史".into());
            }
            crate::accounts::no_redirect(&source).map_err(|_| storage_error())?;
            crate::accounts::no_redirect(&generation.join("legacy")).map_err(|_| storage_error())?;
        }
        let _lock = self.lock_for_update()?;
        publication::check_clear(&self.path)?;
        if current_source()? != source {
            return Err("旧版目录设置已变化，请重新读取记录".into());
        }
        crate::login::legacy_process::ensure_absent()
            .map_err(|_| "无法确认旧版已退出，未归档旧版执行记录".to_owned())?;
        crate::legacy_history::Store::new(&source.join("result_history"))
            .archive_old(chrono::Utc::now(), &Default::default(),
                || current_source().is_ok_and(|current| current == source))
            .map_err(|_| "旧版执行记录归档未完成".to_owned())
    }
    pub fn task_admission(&self, expected: Option<&str>) -> Result<(Snapshot, Option<PathBuf>)> {
        let raw = read(&self.path)?;
        let revision = raw.as_ref().map(|r| digest(r));
        if revision.as_deref() != expected {
            return Err("任务参数已变化，请重新读取设置".into());
        }
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        let source = self.selected_source(&document)?;
        Ok((view(document, revision)?, source))
    }
    fn update(
        &self,
        expected: Option<&str>,
        change: impl FnOnce(&mut Document) -> Result<()>,
    ) -> Result<Snapshot> {
        self.update_checked(expected, change, || Ok(()))
    }
    fn update_checked(
        &self,
        expected: Option<&str>,
        change: impl FnOnce(&mut Document) -> Result<()>,
        before_commit: impl FnOnce() -> Result<()>,
    ) -> Result<Snapshot> {
        self.update_if_changed(expected, |document| {
            change(document)?;
            Ok(true)
        }, before_commit)
    }
    fn lock_for_update(&self) -> Result<File> {
        no_redirect(&self.path).map_err(|_| storage_error())?;
        let parent = self.path.parent().filter(|p| !p.as_os_str().is_empty()).ok_or_else(storage_error)?;
        fs::create_dir_all(parent).map_err(|_| storage_error())?;
        let lockpath = self.path.with_extension("lock");
        no_redirect(&lockpath).map_err(|_| storage_error())?;
        let lock = OpenOptions::new().read(true).write(true).create(true).truncate(false)
            .open(lockpath).map_err(|_| storage_error())?;
        lock.try_lock_exclusive()
            .map_err(|_| "设置正在其他窗口中保存，请稍后重试".to_owned())?;
        Ok(lock)
    }
    fn update_if_changed(
        &self,
        expected: Option<&str>,
        change: impl FnOnce(&mut Document) -> Result<bool>,
        before_commit: impl FnOnce() -> Result<()>,
    ) -> Result<Snapshot> {
        let _transfer = crate::migration::generation::write_lease(&self.path)?;
        publication::check_clear(&self.path)?;
        let _lock = self.lock_for_update()?;
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(storage_error)?;
        let _transfer_after_lock = crate::migration::generation::write_lease(&self.path)?;
        let raw = read(&self.path)?;
        if raw.as_ref().map(|r| digest(r)).as_deref() != expected {
            return Err("设置已被其他操作修改，请刷新后重试".into());
        }
        let mut document = decode(raw.as_deref().map(Vec::as_slice))?;
        self.selected_source(&document)?;
        if !change(&mut document)? {
            return view(document, expected.map(str::to_owned));
        }
        let _ = view(document.clone(), None)?;
        let plain = Zeroizing::new(serde_json::to_vec(&document).map_err(|_| storage_error())?);
        let output = credentials::protect(&plain).map_err(|_| storage_error())?;
        if output.len() > MAX_BYTES {
            return Err("设置文件过大，未保存".into());
        }
        if let Some(raw) = &raw {
            let backup = parent.join(format!("settings-{}.recovery", digest(raw)));
            no_redirect(&backup).map_err(|_| storage_error())?;
            if backup.exists() {
                if read(&backup)?.as_deref().map(Vec::as_slice) != Some(raw.as_slice()) {
                    return Err(storage_error());
                }
            } else {
                let mut file = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(backup)
                    .map_err(|_| storage_error())?;
                file.write_all(raw)
                    .and_then(|_| file.sync_all())
                    .map_err(|_| storage_error())?;
            }
        }
        let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|_| storage_error())?;
        staged
            .write_all(output.as_bytes())
            .and_then(|_| staged.as_file().sync_all())
            .map_err(|_| storage_error())?;
        let source_transition=stonedun::prepare_settings_transition(self,expected,&document,staged.path())?;
        let publication = publication::prepare(
            staged,
            &self.path,
            raw.as_deref().map(Vec::as_slice),
            output.as_bytes(),
        )?;
        if read(&self.path)?.as_ref().map(|r| digest(r)).as_deref() != expected {
            return Err("设置已被其他操作修改，请刷新后重试".into());
        }
        before_commit()?;
        let source_transition=source_transition.map(|transition|transition.release_stage_for_publication()).transpose()?;
        publication.publish()?;
        if let Some(transition)=source_transition {transition.finish()?;}
        view(document, Some(digest(output.as_bytes())))
    }
    pub fn save_workspace(
        &self,
        revision: Option<&str>,
        workspace: Workspace,
        selected: Vec<String>,
    ) -> Result<Snapshot> {
        let checked = canonical_selection(&selected)?;
        if checked.len() != selected.len() || selected.len() > 1000 {
            return Err("任务选择无效，未保存".into());
        }
        self.update(revision, |document| {
            document.workspace = workspace;
            document.selected = selected;
            Ok(())
        })
    }
    pub fn remember_task_selection(
        &self,
        revision: Option<&str>,
        selected: &[String],
        before_commit: impl FnOnce() -> Result<()>,
    ) -> Result<Snapshot> {
        if selected.is_empty()
            || selected.len() > 1000
            || selected.iter().any(|key| key == "guildrace")
            || canonical_selection(selected)? != selected
        {
            return Err("任务选择无效，未保存或执行".into());
        }
        let current = self.snapshot()?;
        if current.revision.as_deref() != revision {
            return Err("设置已被其他操作修改，请刷新后重试".into());
        }
        if current.selected.iter().filter(|key| key.as_str() != "guildrace").eq(selected) {
            before_commit()?;
            return Ok(current);
        }
        self.update_checked(revision, |document| {
            let retired = document.selected.iter().position(|key| key == "guildrace");
            document.selected = selected.to_vec();
            if let Some(index) = retired {
                document.selected.insert(index.min(selected.len()), "guildrace".into());
            }
            Ok(())
        }, before_commit)
    }
    pub fn save_activity_discovery_enabled(
        &self,
        revision: Option<&str>,
        enabled: bool,
    ) -> Result<Snapshot> {
        self.update_if_changed(
            revision,
            |document| {
                desktop::parse(&document.desktop)?;
                if activity_discovery_setting(&document.desktop) == enabled {
                    return Ok(false);
                }
                // Keep this in the extensible preferences object so rollback builds can read it.
                document.desktop[ACTIVITY_DISCOVERY_ENABLED] = json!(enabled);
                Ok(true)
            },
            || Ok(()),
        )
    }
    pub fn save_last_login_name(&self, revision: Option<&str>, account: &str) -> Result<Snapshot> {
        let name = valid_login_name(account).ok_or("上次登录账号格式无效")?;
        self.update_if_changed(revision, |document| {
            desktop::parse(&document.desktop)?;
            if last_login_name(document).as_deref() == Some(name) {
                return Ok(false);
            }
            let row = document.desktop.as_object_mut().ok_or_else(storage_error)?;
            row.insert(LAST_LOGIN_NAME.into(), name.into());
            Ok(true)
        }, || Ok(()))
    }
    pub fn save_task(&self, revision: Option<&str>, key: &str, patch: Value) -> Result<Snapshot> {
        let (fields,row)=task_patch(key,&patch)?;
        self.update(revision, |document| {
            if key == "tower"
                && row.get(tower_free::LOCAL_PAID) == Some(&Value::Bool(true))
                && document.local_workspace.is_none()
            {
                return Err("通天塔本机购买授权只能在本机工作区保存".into());
            }
            let shop_purchase_saved = shop_purchase::workspace_purchase_saved(document, key);
            Self::edit_task_values(document,key,fields,row)?;
            if key == "battlepass" {
                battlepass::record_workspace_activation(document, row);
            }
            if key == "fastcombat" {
                quickbattle::record_workspace_buy(document, row);
            }
            if key == "labyrinth" && (document.legacy_source.is_none() || document.local_workspace.is_some()) {
                let saved = document.params.get_mut(key).and_then(Value::as_object_mut).ok_or_else(storage_error)?;
                labyrinth::record_workspace_bet(saved, row);
            }
            shop_purchase::record_workspace_purchase(document, key, row, shop_purchase_saved)?;
            Self::validate_edited_task(document,key)
        })
    }
    fn edit_task_values(document:&mut Document,key:&str,fields:&[Value],row:&Map<String,Value>)->Result<()> {
            if key == "dispatch" {
                dispatch_saved_edits::verify(document)?;
            }
            let saved = document
                .params
                .entry(key.into())
                .or_insert_with(|| json!({}));
            // Python helper:null is a legal default row. Only an explicit
            // helper edit materializes that same effective row; loading and
            // editing other tasks retain the original raw null unchanged.
            if key=="helper"&&saved.is_null() {
                *saved=crate::helper::Options::parse(Some(&*saved))?.editable();
            }
            if !saved.is_object() {
                return Err("旧参数不是对象，原值保留，未覆盖".into());
            }
            if matches!(key,"homeworld"|"halidom"|"yanfu")||key=="heavenruins"||key=="actchain"||key=="actclaim"||key=="starup"||key=="pvp"||key=="guildrace"||key=="guildwar"||key=="mallbuy"||key=="mallbuy_daily"||key=="crossarena"||key=="arenateam"||key=="arenamany"||crate::cycle_groups::KEYS.contains(&key)||key=="crossladder"||key=="elitematch"||key=="stargodup"||key=="wish"||matches!(key,"trial"|"training"|"practise"|"primus"|"chains"|"valentine"|"totem") {
                let object=saved.as_object_mut().unwrap();
                for field in fields {
                    object.entry(field["name"].as_str().unwrap().to_owned()).or_insert_with(||field["default"].clone());
                }
            }
            let saved=saved.as_object_mut().unwrap();
            if key == "fastcombat" && row.contains_key("buy_50")
                && (document.legacy_source.is_none() || document.local_workspace.is_some())
            {
                saved.remove(quickbattle::WORKSPACE_BUY_50);
            }
            if key == "labyrinth" {
                labyrinth::discard_replaced_workspace_bet(saved, row);
            }
            saved.extend(row.clone());
            if key == "dispatch" {
                dispatch_saved_edits::record(document)?;
            }
            shop_purchase::discard_stale_workspace_purchase(document, key);
            Ok(())
    }
    fn validate_edited_task(document:&Document,key:&str)->Result<()> {
            let saved=document.params.get(key).ok_or_else(storage_error)?;
            if key=="blackshop" {crate::blackshop::Options::parse(Some(saved))?;}
            if key=="heavenruins"{crate::heaven::Options::parse_for_route(Some(saved),crate::heaven::Route::Ruins)?;}
            if matches!(key,"exchange"|"mallbuy"|"mallbuy_daily"){crate::shop_purchase::Options::for_task(key,Some(saved))?;}
            if matches!(key,"guildrace"|"guildwar"){crate::guild_modes::Options::for_task(key,Some(saved))?;}
            if key=="pvp"{crate::free_rewards::PvpOptions::from_saved(saved)?;}
            if matches!(key,"homeworld"|"halidom"|"yanfu"){crate::home_progression::Options::for_task(key,Some(saved))?;}
            if key=="crossarena" {crate::crossarena::Options::parse(Some(saved))?;}
            if key=="arenateam"||key=="arenamany" {crate::arena_team::Options::parse(crate::arena_team::Task::parse(key)?,Some(saved))?;}
            if key=="gemrealm" {crate::gemrealm::Options::parse(crate::gemrealm::Task::Gem,Some(&crate::gemrealm::effective(saved,None)?))?;}
            if key=="crossladder" {crate::crossladder::Options::parse(Some(saved))?;}
            if ["actclaim","starup"].contains(&key){crate::activity_entries::Options::parse(key,Some(saved))?;}
            if crate::cycle_groups::KEYS.contains(&key){crate::cycle_groups::Options::parse(key,Some(saved))?;}
            if key=="elitematch"{crate::elitematch::Options::parse(Some(saved))?;}
            if matches!(key,"stargodup"|"wish") {crate::stargod_draw::Options::parse(key,Some(saved))?;}
            if matches!(key,"trial"|"training"){crate::trial_training::Options::parse(crate::trial_training::Task::parse(key)?,Some(saved))?;}
            if matches!(key,"practise"|"primus"){crate::practise_primus::Options::parse(crate::practise_primus::Task::parse(key)?,Some(saved))?;}
            if matches!(key,"chains"|"valentine"|"totem"){crate::additional_play::Options::parse(crate::additional_play::Task::parse(key)?,Some(saved))?;}
            if key=="actchain"{let tasks=serde_json::to_value(&document.params).map_err(|_|"一条龙参数无效")?;crate::actchain::Options::parse(&tasks)?;}
            Ok(())
    }
    pub fn save_care(
        &self,
        revision: Option<&str>,
        identity: Option<&str>,
        value: Value,
    ) -> Result<Snapshot> {
        let recruit_input = recruit_policy::SaveInput::capture(identity, &value)?;
        let mut checked = care::validate(&value)?;
        self.update(revision, |document| {
            dispatch_saved_edits::verify(document)?;
            let recruit_update = recruit_policy::prepare(document)?;
            if let Some(identity) = identity {
                if identity.len() != 64
                    || !identity
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                {
                    return Err("单号方案身份无效".into());
                }
                checked.as_object_mut().unwrap().remove("roles");
                document.care["roles"][identity] = checked;
            } else {
                // Global edit cannot remove or rewrite independent role profiles.
                checked["roles"] = document.care["roles"].clone();
                document.care = checked;
            }
            dispatch_saved_edits::record(document)?;
            recruit_update.record_save(document, recruit_input)?;
            Ok(())
        })
    }
    pub fn clear_profile(&self, revision: Option<&str>, identity: &str) -> Result<Snapshot> {
        self.update(revision, |document| {
            dispatch_saved_edits::verify(document)?;
            let recruit_update = recruit_policy::prepare(document)?;
            document.care["roles"]
                .as_object_mut()
                .ok_or("单号设置无效")?
                .remove(identity);
            dispatch_saved_edits::record(document)?;
            recruit_update.record_clear(document, identity)?;
            Ok(())
        })
    }
    fn reward_journal_absent(&self)->Result<()>{
        let path=std::path::absolute(&self.path).map_err(|_|storage_error())?;let parent=path.parent().ok_or("Original settings parent missing")?;
        for suffix in["","-journal","-wal","-shm"]{let file=parent.join(format!("free-rewards-v1.sqlite3{suffix}"));no_redirect(&file).map_err(|_|storage_error())?;match fs::symlink_metadata(file){Err(e)if e.kind()==std::io::ErrorKind::NotFound=>{},_=>return Err("Original absent reward journal appeared during source switch".into())}}
        Ok(())
    }
    pub(crate) fn reward_replacement_fence(&self)->Result<Option<crate::receipts::replacement::Fence>>{
        let absolute=std::path::absolute(&self.path).map_err(|_|storage_error())?;let parent=absolute.parent().ok_or("Original settings parent missing")?;
        no_redirect(parent).map_err(|_|storage_error())?;
        if !parent.try_exists().map_err(|_|storage_error())?{if self.path.try_exists().map_err(|_|storage_error())?{return Err(storage_error());}self.reward_journal_absent()?;return Ok(None);}
        crate::receipts::replacement::Fence::capture(&parent.join("free-rewards-v1.sqlite3")).map(Some)
    }
    pub fn import_folder(&self, revision: Option<&str>, folder: &Path) -> Result<Snapshot> {
        self.import_folder_with_first_attach_preferences(revision, folder, false, |_| Ok(()))
    }
    pub fn import_folder_preserving_records(&self, revision: Option<&str>, folder: &Path) -> Result<Snapshot> {
        self.import_folder_with_first_attach_preferences(revision, folder, true, |_| Ok(()))
    }
    pub fn import_legacy_presets(&self, revision: Option<&str>, folder: &Path) -> Result<Snapshot> {
        no_redirect(folder).map_err(|_| storage_error())?;
        let folder = folder.canonicalize().map_err(|_| "旧版目录不可用")?;
        let changed = || "旧版预设在导入时已变化，请重试".to_owned();
        let directory = source_files::Directory::capture(&folder).map_err(|_| "旧版目录不可用")?;
        let mut files = BTreeMap::new();
        let mut held = Vec::new();
        for name in LEGACY_PRESET_FILES {
            let path = folder.join(name);
            let file = source_files::SourceFile::capture(&path, MAX_BYTES as u64)
                .map_err(|_| format!("无法读取 {name}，未导入"))?;
            if let Some(file) = &file {
                let value = source_files::object(file.raw())
                    .map_err(|_| format!("{name} 格式无效，未导入"))?;
                files.insert(name.to_owned(), value);
            }
            held.push((path, file));
        }
        let presets = legacy_presets(&files)?;
        if presets.is_empty() {
            return Err("此目录没有可导入的旧版预设".into());
        }
        self.update_if_changed(revision, |document| {
            let source = document.legacy_source.as_deref().ok_or("请先接入旧版数据或创建本机工作区")?;
            let foreign = (source != folder.as_path()).then_some(folder.as_path());
            merge_legacy_presets(document, presets, foreign.is_none(), None, foreign)
        }, || {
            directory.recheck().map_err(|_| changed())?;
            for (path, file) in &held {
                source_files::recheck_file(path, file.as_ref()).map_err(|_| changed())?;
            }
            Ok(())
        })
    }
    fn import_folder_with_first_attach_preferences(
        &self, revision: Option<&str>, folder: &Path, preserve_records: bool,
        retain_preferences: impl FnOnce(&mut Document) -> Result<()>,
    ) -> Result<Snapshot> {
        no_redirect(folder).map_err(|_| storage_error())?;
        let canonical = folder.canonicalize().map_err(|_| "旧版目录不可用")?;
        let mut files = BTreeMap::new();
        let mut hashes = BTreeMap::new();
        for name in source_files::CONFIGS {
            if let Some(raw) = read(&folder.join(name))? {
                let bytes = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw);
                let value: Value =
                    serde_json::from_slice(bytes).map_err(|_| format!("{name}格式无效，未导入"))?;
                if !value.is_object() {
                    return Err(format!("{name}须为对象，未导入"));
                }
                hashes.insert(name, digest(&raw));
                files.insert(name.to_owned(), value);
            }
        }
        let desktop_raw=read(&folder.join(LEGACY_DESKTOP_SETTINGS))?;
        let updater_path = folder.join(desktop::LEGACY_UPDATE_SETTINGS);
        let updater_raw = read(&updater_path)?;
        let updater_hash = updater_raw.as_ref().map(|bytes| digest(bytes));
        let imported_updater = updater_raw.as_ref()
            .map(|raw| desktop::legacy_update_enabled(raw)).transpose()?;
        let desktop_hash=desktop_raw.as_ref().map(|bytes|digest(bytes));
        let imported_desktop=desktop_raw.as_ref().map(|raw|{
            let raw=raw.strip_prefix(&[0xef,0xbb,0xbf]).unwrap_or(raw);let value:Value=serde_json::from_slice(raw).map_err(|_|"旧桌面常驻设置格式无效")?;desktop::parse(&value)?;Ok::<_,String>(value)
        }).transpose()?;
        let check_desktop = || {
            if read(&folder.join(LEGACY_DESKTOP_SETTINGS))?.as_ref().map(|raw| digest(raw)) != desktop_hash {
                return Err("旧桌面常驻设置导入时已变化".into());
            }
            if read(&updater_path)?.as_ref().map(|raw| digest(raw)) != updater_hash {
                return Err("旧更新设置导入时已变化".into());
            }
            Ok(())
        };
        if files.is_empty() {
            if imported_desktop.is_none() && imported_updater.is_none() {
                return Err("此目录没有可导入的旧设置".into());
            }
            // Desktop-only files do not select the legacy source used by the ledger.
            return self.update_checked(revision, |document| {
                if let Some(imported) = &imported_desktop {
                    apply_legacy_desktop(document, imported,
                        preserve_records && document.legacy_source.as_deref() == Some(canonical.as_path()))?;
                }
                if let Some(enabled) = imported_updater.filter(|_| {
                    !preserve_records || document.optional_update_download.is_none()
                }) {
                    document.optional_update_download = Some(enabled);
                }
                Ok(())
            }, check_desktop);
        }
        let raw = read(&self.path)?;
        let previous = decode(raw.as_deref().map(Vec::as_slice))?;
        if previous.local_workspace.is_some() {
            return Err("本机工作区已建立，不能切换旧版任务来源；原设置和账本未改动".into());
        }
        let changing_source = previous.legacy_source.as_deref()
            .filter(|source| preserve_records && *source != canonical.as_path());
        if let Some(source) = changing_source {
            require_no_legacy_records(source)?;
        }
        let imported_presets = legacy_presets(&files)?;
        let incoming_params = files.get("task_params.json");
        let incoming_care = files.get("unattended_settings.json").map(care::validate)
            .or_else(|| incoming_params.map(care::from_legacy_params)).transpose()?;
        let reward_fence=self.reward_replacement_fence()?;
        let free_previous=reward_fence.as_ref();
        let stonedun_previous = stonedun::capture_previous_controlled(self, revision)?;
        let source_switch_error = |error| match error {
            crate::economic::Error::Pending => "原目录有待核实的扣款或任务结果，未更换来源".to_owned(),
            error => format!("原目录的账本或任务收据无法核对，未更换来源：{error}"),
        };
        let gift_previous=self.legacy_source()?.map(|folder|crate::economic::usegift::SourceSwitchGuard::capture(&folder).map_err(source_switch_error)).transpose()?;
        let login_channel = read_legacy_login_channel(&canonical);
        let stonedun_capture = stonedun::capture_import(&canonical, &files, &hashes)?;
        let stonedun_proof = stonedun_capture.proof();
        self.update_checked(revision, |document| {
            if let Some(source) = changing_source {
                require_no_legacy_records(source)?;
                migration_transfer::keep_original_gift_codes(document,
                    incoming_params.and_then(|row| row.get("giftcode")).is_some())?;
            }
            if let Some(guard)=&free_previous{guard.recheck()?;}
            let same_source = document.legacy_source.as_deref() == Some(canonical.as_path());
            let reread = preserve_records && same_source;
            let archived_current = |name: &str| document.archive.get(name).filter(|_| {
                document.stonedun_import.as_ref().is_none_or(|proof| proof.config_was_present(name))
            });
            let original_params = archived_current("task_params.json");
            let original_care_file = archived_current("unattended_settings.json");
            let params_were_bound = original_params.is_some();
            let gui_was_bound = archived_current("gui_state.json").is_some();
            let previous_care = if reread && incoming_care.is_some() {
                Some(original_care_file.map(care::validate)
                    .or_else(|| original_params.map(care::from_legacy_params)).transpose()?
                    .unwrap_or_else(care::defaults))
            } else { None };
            let keep_recruit = reread && document.stonedun_import.is_some()
                && original_params.and_then(|row| row.get("recruit"))
                    == incoming_params.and_then(|row| row.get("recruit"));
            let previous_raw_care = keep_recruit.then(|| original_care_file.cloned()).flatten();
            let recruit_update = recruit_policy::prepare(document)?;
            let retained_recruit = if keep_recruit { Some(recruit_update) } else {
                recruit_update.clear_for_import(document)?;
                None
            };
            let retained_dispatch = document.dispatch_saved_edits.take().filter(|saved| {
                (incoming_params.is_none() || reread)
                    && dispatch_saved_edits::validate(
                        saved, &document.archive, document.params.get("dispatch"), &document.care,
                    ).is_ok()
            });
            let prior_presets = if preserve_records && !imported_presets.is_empty() {
                Some(if document.legacy_source.is_some() {
                    legacy_presets(&document.archive)?
                } else {
                    default_document().presets
                })
            } else {
                None
            };
            document.legacy_source = Some(canonical);
            document.daily_preset_undo=None;
            document.stonedun_import = Some(stonedun_proof);
            check_desktop()?;
            if let Some(value) = &imported_desktop {
                apply_legacy_desktop(document, value, reread)?;
                document.archive.insert(LEGACY_DESKTOP_SETTINGS.into(), value.clone());
            }
            let retained_desktop = imported_desktop.is_none()
                && document.archive.contains_key(LEGACY_DESKTOP_SETTINGS);
            let desktop = document.desktop.as_object_mut().ok_or_else(storage_error)?;
            desktop.remove(backup_store::RETAINED_DESKTOP_SOURCE);
            if retained_desktop {
                desktop.insert(backup_store::RETAINED_DESKTOP_SOURCE.into(), json!(true));
            }
            desktop.remove(LEGACY_LOGIN_CHANNEL);
            if let Some(channel) = login_channel {
                desktop.insert(LEGACY_LOGIN_CHANNEL.into(), json!(channel));
            }
            if let Some(enabled) = imported_updater {
                let previous = document.archive.get(desktop::LEGACY_UPDATE_SETTINGS)
                    .and_then(Value::as_bool);
                if !preserve_records || document.optional_update_download.is_none()
                    || reread && previous.is_some_and(|old| old != enabled)
                        && document.optional_update_download == previous
                {
                    document.optional_update_download = Some(enabled);
                }
                // Retain only the original switch for comparison, never its download source.
                document.archive.insert(desktop::LEGACY_UPDATE_SETTINGS.into(), json!(enabled));
            } else {
                document.archive.remove(desktop::LEGACY_UPDATE_SETTINGS);
            }
            retain_preferences(document)?;
            if let Some(params) = incoming_params {
                let archived = params_were_bound.then(|| document.archive.get("task_params.json")).flatten();
                for (key, value) in params.as_object().unwrap() {
                    let next = if reread {
                        merge_legacy_task_row(
                            key, archived.and_then(|row| row.get(key)), document.params.get(key), value,
                        )
                    } else {
                        Some(value.clone())
                    };
                    if let Some(next) = next {
                        document.params.insert(key.clone(), next);
                    }
                }
            }
            if let Some(gui) = files.get("gui_state.json") {
                let archived = gui_was_bound.then(|| document.archive.get("gui_state.json")).flatten();
                if let Some(checked) = gui.get("checked") {
                    let keys: Vec<String> = serde_json::from_value(checked.clone())
                        .map_err(|_| "旧任务选择格式无效")?;
                    let selected = canonical_selection(&keys)?;
                    if !reread || archived.and_then(|row| row.get("checked")) != Some(checked) {
                        document.selected = selected;
                    }
                }
                if !reread || archived.and_then(|row| row.get("formation_no")) != gui.get("formation_no") {
                    document.global_formation = None;
                }
            }
            if let Some(incoming) = incoming_care {
                document.care = if let Some(previous) = previous_care {
                    care::merge_legacy_reread(&previous, &document.care, &incoming)?
                } else {
                    incoming
                };
            }
            for (name, value) in &files {
                document.archive.insert(name.clone(), value.clone());
            }
            if let Some(prior) = &prior_presets {
                merge_legacy_presets(document, imported_presets, same_source, Some(prior), None)?;
            } else {
                document.presets.extend(imported_presets);
            }
            dispatch_saved_edits::rebind_retained_import(document, retained_dispatch, reread)?;
            if let Some(recruit) = retained_recruit {
                recruit.retain_same_source_import(document, previous_raw_care.as_ref(),
                    files.get("unattended_settings.json"))?;
            }
            for (name, hash) in &hashes {
                if read(&folder.join(name))?
                    .as_ref()
                    .map(|raw| digest(raw))
                    .as_deref()
                    != Some(hash.as_str())
                {
                    return Err("旧设置在导入时已变化，请重试".into());
                }
            }
            stonedun_capture.recheck()?;
            stonedun_previous.recheck()?;
            Ok(())
        }, || {
            check_desktop()?;
            if let Some(guard)=&free_previous{guard.recheck()?;}
            if let Some(guard)=&gift_previous {guard.check().map_err(source_switch_error)?;}
            if let Some(fence)=&reward_fence{fence.current()?;}else{self.reward_journal_absent()?;}
            stonedun::check_final(&stonedun_previous, &stonedun_capture)?;
            if let Some(source) = changing_source {
                require_no_legacy_records(source)?;
            }
            Ok(())
        })
    }
    pub fn apply_preset(&self, revision: Option<&str>, key: &str) -> Result<Snapshot> {
        self.apply_preset_with_selection(revision, key, true)
    }
    pub fn apply_preset_parameters(&self, revision: Option<&str>, key: &str) -> Result<Snapshot> {
        self.apply_preset_with_selection(revision, key, false)
    }
    fn apply_preset_with_selection(
        &self,
        revision: Option<&str>,
        key: &str,
        apply_selection: bool,
    ) -> Result<Snapshot> {
        if key.starts_with(PARAMETER_PRESET_PREFIX){return Err("单项参数预设不能应用为日常方案".into());}
        self.update(revision, |document| {
            let preset = document.presets.get(key).cloned().ok_or("预设不存在")?;
            let before=daily_preset_undo::Capture::new(document,&preset)?;
            if apply_selection {
                document.selected = canonical_selection(&preset.tasks)?;
            }
            for (task, patch) in preset.params {
                if task == "guildrace" {
                    continue;
                }
                let mut patch = patch.as_object().ok_or("预设任务参数须为对象")?.clone();
                if task == "giftcode" {
                    patch.entry("read_directory_codes").or_insert(json!(true));
                }
                if task == "guildboss" {
                    patch.remove(guildboss::LOCAL_PAID);
                }
                patch.retain(|name, _| !parameter_preset_scope::retired_parameter(&task, name));
                if task == "tower" {
                    tower_free::strip_preset_authority(&mut patch, document.local_workspace.is_some());
                }
                // Preserve this preset's alias intent before merging an older current key.
                if task == "donate" && !patch.contains_key("do_donate") {
                    if let Some(alias) = patch.get("donate").cloned() {
                        patch.insert("do_donate".into(), alias);
                    }
                }
                if task == "battlepass" && document.local_workspace.is_some() {
                    patch.remove(battlepass::WORKSPACE_UNLOCK_CAP);
                    if patch.contains_key("unlock_profitable") || patch.contains_key("max_unlock_cost") {
                        if let Some(saved) = document.params.get_mut(&task).and_then(Value::as_object_mut) {
                            if patch.iter().any(|(name, value)| {
                                matches!(name.as_str(), "unlock_profitable" | "max_unlock_cost")
                                    && saved.get(name) != Some(value)
                            }) {
                                saved.remove(battlepass::WORKSPACE_UNLOCK_CAP);
                            }
                        }
                    }
                }
                if task == "fastcombat" && (document.legacy_source.is_none() || document.local_workspace.is_some()) {
                    patch.remove(quickbattle::WORKSPACE_BUY_50);
                    if let Some(requested) = patch.get("buy_50") {
                        if let Some(saved) = document.params.get_mut(&task).and_then(Value::as_object_mut) {
                            if saved.get("buy_50") != Some(requested) {
                                saved.remove(quickbattle::WORKSPACE_BUY_50);
                            }
                        }
                    }
                }
                if shop_purchase::is_workspace_shop(document, &task) {
                    patch.remove(shop_purchase::WORKSPACE_PURCHASE);
                }
                let saved = document.params.entry(task.clone()).or_insert(json!({}))
                    .as_object_mut()
                    .ok_or("旧任务参数不是对象，未覆盖")?;
                if task == "labyrinth" {
                    labyrinth::strip_preset_authority(&mut patch);
                    labyrinth::discard_replaced_workspace_bet(saved, &patch);
                }
                saved.extend(patch);
                shop_purchase::discard_stale_workspace_purchase(document, &task);
            }
            before.finish(document,key)?;
            Ok(())
        })
    }
    pub fn save_preset(&self, revision: Option<&str>, name: String) -> Result<Snapshot> {
        if name.trim().is_empty() || name.len() > 512 {
            return Err("预设名称无效".into());
        }
        self.update(revision, |document| {
            if document.presets.iter().any(|(key,preset)|!key.starts_with(PARAMETER_PRESET_PREFIX) && preset.name == name) {
                return Err("已存在同名预设，未覆盖".into());
            }
            let key = format!("user-{}", uuid::Uuid::new_v4());
            let dispatch_origin = dispatch_saved_edits::capture_preset_origin(document)?;
            let mut params = document.params.clone();
            if let Some(row) = params.get_mut("guildboss").and_then(Value::as_object_mut) {
                row.remove(guildboss::LOCAL_PAID);
            }
            if let Some(row) = params.get_mut("tower").and_then(Value::as_object_mut) {
                tower_free::strip_preset_authority(row, document.local_workspace.is_some());
            }
            if let Some(row) = params.get_mut("labyrinth").and_then(Value::as_object_mut) {
                labyrinth::strip_preset_authority(row);
            }
            for (task, row) in &mut params {
                if let Some(row)=row.as_object_mut() {
                    if shop_purchase::is_workspace_shop(document,task) {row.remove(shop_purchase::WORKSPACE_PURCHASE);}
                }
            }
            document.presets.insert(
                key,
                Preset {
                    name,
                    tasks: document.selected.clone(),
                    params,
                    dispatch_origin,
                },
            );
            Ok(())
        })
    }
    pub fn save_parameter_preset(&self,revision:Option<&str>,name:&str,task:&str,patch:Value)->Result<Snapshot>{
        let (_,row)=task_patch(task,&patch)?;
        if row.is_empty(){return Err("没有可保存的任务参数".into());}
        let (name,key)=parameter_preset_scope::preset_key(name)?;
        self.update(revision,|document|{
            parameter_preset_scope::merge(document,name,&key,task,row)?;
            Ok(())
        })
    }
    pub fn delete_preset(&self, revision: Option<&str>, key: &str) -> Result<Snapshot> {
        self.update(revision, |document| {
            document.presets.remove(key).ok_or("预设不存在")?;
            Ok(())
        })
    }
}

#[derive(Clone)]
struct TowerPaidOrigin {
    source: PathBuf,
    params_sha256: String,
    care_sha256: String,
    tower: crate::tower::TowerOptions,
    care: Value,
}

fn tower_origin_error() -> String {
    "The original explicit Tower purchase settings or spending policy are unavailable".into()
}

fn explicit_tower_policy(care: &Value, identity: &str) -> Result<crate::spending::Policy> {
    let root = care.as_object().ok_or_else(tower_origin_error)?;
    let profile = match root.get("roles") {
        Some(roles) => roles
            .as_object()
            .ok_or_else(tower_origin_error)?
            .get(identity),
        None => None,
    };
    let selected = profile.unwrap_or(care);
    let mut policy = selected
        .as_object()
        .ok_or_else(tower_origin_error)?
        .get("spending")
        .ok_or_else(tower_origin_error)?
        .clone();
    let categories = policy.get_mut("categories")
        .and_then(Value::as_object_mut)
        .ok_or_else(tower_origin_error)?;
    // Older care files omitted these two unrelated categories. Never default
    // the Tower allowance, daily limit, reserve or an absent role policy.
    let defaults = crate::spending::Policy::default();
    for key in ["stargod", "quickbattle"] {
        categories.entry(key).or_insert_with(|| json!(defaults.categories[key]));
    }
    let policy: crate::spending::Policy =
        serde_json::from_value(policy).map_err(|_| tower_origin_error())?;
    policy.validate().map_err(|_| tower_origin_error())?;
    Ok(policy)
}

impl TowerPaidOrigin {
    fn check_source(source: &Path) -> Result<()> {
        no_redirect(source).map_err(|_| tower_origin_error())?;
        let canonical = source.canonicalize().map_err(|_| tower_origin_error())?;
        if !source.is_absolute() || canonical.as_path() != source {
            return Err(tower_origin_error());
        }
        Ok(())
    }

    fn original_file(source: &Path, name: &str) -> Result<(String, Value)> {
        let raw = read(&source.join(name))?.ok_or_else(tower_origin_error)?;
        let sha256 = digest(&raw);
        let bytes = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw);
        let value: Value = serde_json::from_slice(bytes).map_err(|_| tower_origin_error())?;
        if !value.is_object() {
            return Err(tower_origin_error());
        }
        Ok((sha256, value))
    }

    fn capture(document: &Document) -> Result<Self> {
        let source = document
            .legacy_source
            .as_ref()
            .ok_or_else(tower_origin_error)?;
        Self::check_source(source)?;
        let (params_sha256, params) = Self::original_file(source, "task_params.json")?;
        let (care_sha256, care) = Self::original_file(source, "unattended_settings.json")?;
        if document.archive.get("task_params.json") != Some(&params)
            || document.archive.get("unattended_settings.json") != Some(&care)
        {
            return Err(tower_origin_error());
        }
        let row = params.get("tower").ok_or_else(tower_origin_error)?;
        let fields = ["times", "max_buy", "daily_only", "sweep_to", "dry_run", "mode"];
        if !fields.iter().any(|key| row.get(*key).is_some()) {
            return Err(tower_origin_error());
        }
        let tower = crate::tower::TowerOptions::parse(Some(row)).map_err(|error| error.to_string())?;
        if !tower.permits_first_purchase() {
            return Err(tower_origin_error());
        }
        Ok(Self {
            source: source.clone(),
            params_sha256,
            care_sha256,
            tower,
            care,
        })
    }

    fn recheck(&self) -> Result<()> {
        Self::check_source(&self.source)?;
        for (name, expected) in [
            ("task_params.json", &self.params_sha256),
            ("unattended_settings.json", &self.care_sha256),
        ] {
            let raw = read(&self.source.join(name))?.ok_or_else(tower_origin_error)?;
            if digest(&raw) != *expected {
                return Err(tower_origin_error());
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct EconomicAdmission {
    revision: Option<String>,
    full_approval: bool,
    donation: Option<Value>,
    equipment: Option<Value>,
    equipment_daily_origin: Result<Option<equipment_daily_selected::EquipmentDailyOrigin>>,
    local_workspace_lock: Result<Option<Arc<(source_files::Directory, source_files::SourceFile)>>>,
    tower: Option<Value>,
    tower_care: Value,
    tower_origin: Result<TowerPaidOrigin>,
    tower_free_origin: Result<tower_free::TowerFreeOrigin>,
    tower_workspace_policy: Option<Result<Arc<recruit_policy::Captured>>>,
}

impl EconomicAdmission {
    fn from_document(document: &Document, revision: Option<String>, path: &Path) -> Self {
        let local_workspace_lock = document.local_workspace.as_ref().map(|binding| {
            let source = document.legacy_source.as_deref().ok_or_else(storage_error)?;
            let directory = source_files::Directory::capture(source)?;
            let lock = binding.retain_lock(&directory)?;
            Ok(Arc::new((directory, lock)))
        }).transpose();
        let tower_workspace_policy = document.local_workspace.as_ref().map(|_| {
            if !document.workspace.full_approval
                && document.params.get("tower").and_then(|row| row.get(tower_free::LOCAL_PAID))
                    != Some(&Value::Bool(true))
            {
                return Err("通天塔本机购买未开启".into());
            }
            let path = std::path::absolute(path).map_err(|_| storage_error())?;
            recruit_policy::Captured::capture(document, &path, revision.as_deref()).map(Arc::new)
        });
        Self {
            revision,
            full_approval: document.workspace.full_approval,
            donation: document.params.get("donate").cloned(),
            equipment: document.params.get("equipmake").cloned(),
            equipment_daily_origin: equipment_daily_selected::EquipmentDailyOrigin::capture(
                document,
            ),
            local_workspace_lock,
            tower: document.params.get("tower").cloned(),
            tower_care: document.care.clone(),
            tower_origin: TowerPaidOrigin::capture(document),
            tower_free_origin: tower_free::TowerFreeOrigin::capture(document),
            tower_workspace_policy,
        }
    }

    pub(crate) fn matches_revision(&self, expected: Option<&str>) -> bool {
        self.revision.as_deref() == expected
    }

    pub(crate) fn check_local_workspace_owner(
        &self,
        owner: &source_files::LegacyCustody,
    ) -> Result<()> {
        let (directory, lock) = self.local_workspace_lock.as_ref().map_err(Clone::clone)?
            .as_deref().ok_or_else(storage_error)?;
        if !owner.matches_workspace(directory, lock) {
            return Err("本机工作区锁已变化".into());
        }
        owner.current()
    }

    pub(crate) fn first_tower_buy(
        &self,
        expected: Option<&str>,
        identity: &str,
    ) -> Result<(crate::tower::TowerOptions, crate::spending::Policy)> {
        if !self.matches_revision(expected) {
            return Err("Tower settings belong to another saved revision".into());
        }
        if let Some(policy) = &self.tower_workspace_policy {
            let options = self.tower_options(expected)?;
            if !options.permits_first_purchase() {
                return Err("通天塔当前设置不购买次数".into());
            }
            if self.full_approval {
                let policy = policy
                    .as_ref()
                    .ok()
                    .and_then(|captured| captured.select(identity).ok().flatten())
                    .map(|origin| origin.policy().clone())
                    .unwrap_or_default();
                return Ok((options, policy));
            }
            let origin = policy.as_ref().map_err(Clone::clone)?.select(identity)?
                .filter(|origin| origin.kind() == recruit_policy::OriginKind::ExplicitGuiSave)
                .ok_or("当前角色没有直接保存的钻石预算")?;
            let policy = origin.policy();
            if policy.day_limit < 20 || policy.categories["tower"] < 20 {
                return Err("当前角色的通天塔或当日钻石预算不足 20".into());
            }
            return Ok((options, policy.clone()));
        }
        let origin = self.tower_origin.as_ref().map_err(|error| error.clone())?;
        origin.recheck()?;
        let row = self.tower.as_ref().ok_or_else(tower_origin_error)?;
        let options = crate::tower::TowerOptions::parse(Some(row)).map_err(|error| error.to_string())?;
        if options != origin.tower {
            return Err(tower_origin_error());
        }
        let policy = explicit_tower_policy(&origin.care, identity)?;
        let saved_policy = explicit_tower_policy(&self.tower_care, identity)?;
        if policy != saved_policy {
            return Err(tower_origin_error());
        }
        Ok((options, policy))
    }

    pub(crate) fn donation(
        &self,
        expected: Option<&str>,
    ) -> Result<crate::economic_options::DonationOptions> {
        if !self.matches_revision(expected) {
            return Err("Economic options belong to another settings revision".into());
        }
        crate::economic_options::DonationOptions::parse(self.donation.as_ref())
    }

    pub(crate) fn equipment(
        &self,
        expected: Option<&str>,
    ) -> Result<crate::economic_options::EquipmentOptions> {
        if !self.matches_revision(expected) {
            return Err("Economic options belong to another settings revision".into());
        }
        let roots = crate::economic_options::ValidatedEquipmentRoots::bundled()?;
        crate::economic_options::EquipmentOptions::parse(self.equipment.as_ref(), &roots)
    }
}

#[path = "settings/equipment_daily_selected.rs"]
mod equipment_daily_selected;

pub struct ExecutionSettings {
    snapshot: Snapshot,
    legacy_source: Option<PathBuf>,
    economic: EconomicAdmission,
}

#[path = "settings_daily_submission.rs"]
mod daily_submission;
pub(crate) mod dispatch_claim;
#[path = "settings_tower_free.rs"]
mod tower_free;

impl ExecutionSettings {
    pub fn into_parts(self) -> (Snapshot, Option<PathBuf>, EconomicAdmission) {
        (self.snapshot, self.legacy_source, self.economic)
    }
}

fn apply_full_approval_param_overrides(params: &mut BTreeMap<String, Value>) {
    // Only overrides conservative read-only defaults and free core action switches in memory;
    // never writes back to disk and never forces paid diamond sub-switches on.
    const DRY_FALSE_KEYS: &[&str] = &[
        "totem",
        "stargodup",
        "wish",
        "giftcode",
        "arenateam",
        "arenamany",
        "training",
        "halidom",
        "equipmake",
        "usegift",
        "exchange",
        "sweep",
        "actclaim",
        "festivalclaim",
    ];
    for key in DRY_FALSE_KEYS {
        if let Some(obj) = params.get_mut(*key).and_then(Value::as_object_mut) {
            if obj.contains_key("dry_run") {
                obj.insert("dry_run".into(), Value::Bool(false));
            }
        }
    }
    const FREE_ACTION_OVERRIDES: &[(&str, &[&str])] = &[
        ("donate", &["do_donate"]),
        ("guildsecret", &["start", "challenge"]),
        ("pvp", &["fight"]),
        ("guildwar", &["fight"]),
        ("guildbox", &["add_buff"]),
        ("homeworld", &["visit"]),
        ("heaven", &["do_challenge", "sweep"]),
        ("heavenruins", &["sweep"]),
        ("element", &["sweep"]),
        ("practise", &["fight"]),
        ("trial", &["fight"]),
        ("gemrealm", &["do_occupy"]),
    ];
    for (key, fields) in FREE_ACTION_OVERRIDES {
        if let Some(obj) = params.get_mut(*key).and_then(Value::as_object_mut) {
            for field in *fields {
                if obj.contains_key(*field) {
                    obj.insert((*field).into(), Value::Bool(true));
                }
            }
        }
    }
}

fn preserve_original_execution_options(document: &Document, snapshot: &mut Snapshot) {
    daily_submission::preserve_original_row(document, snapshot);
    // The old direct idle runner reads this optional field even though its editor does not expose it.
    if let Some(headroom) = document.params.get("hangji").and_then(|row| row.get("idle_headroom")) {
        if let Some(row) = snapshot.params.get_mut("hangji").and_then(Value::as_object_mut) {
            row.insert("idle_headroom".into(), headroom.clone());
        }
    }
}

impl Store {
    fn read_execution_document(&self, expected: Option<&str>) -> Result<(Document, Option<String>)> {
        let raw = read(&self.path)?;
        let revision = raw.as_ref().map(|bytes| digest(bytes));
        if revision.as_deref() != expected {
            return Err("Task settings changed; reload saved settings".into());
        }
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        Ok((document, revision))
    }

    // The caller already validated this exact protected revision. Recheck the
    // current directory binding without rebuilding the UI settings snapshot.
    pub(crate) fn recheck_execution_source(&self, expected: Option<&str>) -> Result<Option<PathBuf>> {
        let (document, _) = self.read_execution_document(expected)?;
        self.selected_source(&document)
    }

    #[cfg(test)]
    fn recheck_execution_snapshot(&self, expected: Option<&str>) -> Result<(Snapshot, Option<PathBuf>)> {
        let (document, revision) = self.read_execution_document(expected)?;
        let legacy_source = self.selected_source(&document)?;
        let mut snapshot = view(document.clone(), revision)?;
        preserve_original_execution_options(&document, &mut snapshot);
        Ok((snapshot, legacy_source))
    }

    pub fn execution_admission(&self, expected: Option<&str>) -> Result<ExecutionSettings> {
        #[cfg(all(test,windows))]
        let _settings_execution_cost_at = std::time::Instant::now();
        let raw = read(&self.path)?;
        #[cfg(all(test,windows))]
        let _settings_execution_read_us = _settings_execution_cost_at.elapsed().as_micros();
        let revision = raw.as_ref().map(|bytes| digest(bytes));
        if revision.as_deref() != expected {
            return Err("Task settings changed; reload saved settings".into());
        }
        let mut document = decode(raw.as_deref().map(Vec::as_slice))?;
        #[cfg(all(test,windows))]
        let _settings_execution_decode_us = _settings_execution_cost_at.elapsed().as_micros();
        let legacy_source = self.selected_source(&document)?;
        if document.workspace.full_approval {
            apply_full_approval_param_overrides(&mut document.params);
        }
        let economic = EconomicAdmission::from_document(&document, revision.clone(), &self.path);
        #[cfg(all(test,windows))]
        let _settings_execution_economic_us = _settings_execution_cost_at.elapsed().as_micros();
        let mut snapshot = view(document.clone(), revision)?;
        #[cfg(all(test,windows))]
        let _settings_execution_view_us = _settings_execution_cost_at.elapsed().as_micros();
        preserve_original_execution_options(&document, &mut snapshot);
        #[cfg(all(test,windows))]
        eprintln!("[settings-execution-cost] read_us={} decode_us={} economic_us={} view_us={} total_us={}",_settings_execution_read_us,_settings_execution_decode_us,_settings_execution_economic_us,_settings_execution_view_us,_settings_execution_cost_at.elapsed().as_micros());
        Ok(ExecutionSettings {
            snapshot,
            legacy_source,
            economic,
        })
    }
}

#[cfg(test)]
mod economic_admission_tests {
    use super::*;
    use crate::economic_options::EquipmentSelection;

    #[cfg(windows)]
    fn imported(params: Value) -> (tempfile::TempDir, tempfile::TempDir, Store, Snapshot) {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&params).unwrap(),
        )
        .unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let snapshot = store.import_folder(None, source.path()).unwrap();
        (source, destination, store, snapshot)
    }

    #[cfg(windows)]
    fn imported_preset(
        initial: Option<Value>,
        params: Value,
    ) -> (tempfile::TempDir, tempfile::TempDir, Store, Snapshot) {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        if let Some(initial) = initial {
            fs::write(
                source.path().join("task_params.json"),
                serde_json::to_vec(&initial).unwrap(),
            )
            .unwrap();
        }
        fs::write(
            source.path().join("daily_presets.json"),
            serde_json::to_vec(&json!({
                "economic-fixture":{
                    "name":"Economic fixture",
                    "tasks":["donate","date"],
                    "params":params
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let snapshot = store.import_folder(None, source.path()).unwrap();
        (source, destination, store, snapshot)
    }

    #[test]
    fn shops_original_selection_and_preset_survive_public_projection_without_mutating_document() {
        let mut document = default_document();
        let original = json!({"only":["羽翼商店","自选礼包"],"unknown":{"keep":true}});
        document.params.insert("shops".into(), original.clone());
        document.presets.insert("shops-preset".into(), Preset {
            name:"Shop preset".into(), tasks:vec!["shops".into()],
            params:BTreeMap::from([("shops".into(), original.clone())]),
            dispatch_origin:None,
        });
        let before = serde_json::to_vec(&document).unwrap();
        let snapshot = view(document.clone(), Some("saved".into())).unwrap();
        assert_eq!(snapshot.params["shops"], original);
        assert_eq!(snapshot.presets["shops-preset"].params["shops"], original);
        assert_eq!(serde_json::to_vec(&document).unwrap(), before);
        assert_eq!(crate::free_rewards::ShopOptions::from_saved(&snapshot.params["shops"]).unwrap(),
            crate::free_rewards::ShopOptions::from_saved(&json!({"only":["奪寶","自選禮包"]})).unwrap());
    }

    #[test]
    fn shops_invalid_original_selection_survives_projection_and_stays_invalid() {
        for original in [json!(false),json!({"only":null}),json!({"only":["bad"]}),
            json!({"only":["羽翼商店","奪寶"]})] {
            let mut document=default_document();
            document.params.insert("shops".into(),original.clone());
            let snapshot=view(document,None).unwrap();
            assert_eq!(snapshot.params["shops"],original);
            assert!(crate::free_rewards::ShopOptions::from_saved(&snapshot.params["shops"]).is_err());
            assert!(snapshot.issues.iter().any(|issue|issue.contains("商店合集")));
        }
    }

    #[cfg(windows)]
    #[test]
    fn execution_source_recheck_keeps_revision_and_workspace_lock_guards() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let saved = store.create_local_workspace(None).unwrap();
        let revision = saved.revision.as_deref();
        let (_, source, _) = store.execution_admission(revision).unwrap().into_parts();
        assert_eq!(store.recheck_execution_source(revision).unwrap(), source);
        assert!(store.recheck_execution_source(None).is_err());

        let lock = source.unwrap().join("unattended.lock");
        fs::rename(&lock, lock.with_extension("retained")).unwrap();
        fs::write(&lock, b"").unwrap();
        assert!(store.recheck_execution_source(revision).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn shops_imported_only_survives_protected_execution_recheck_and_preset_roundtrip() {
        let original=json!({"only":["羽翼商店","自选礼包"],"extra":{"retain":1}});
        let (source,_destination,store,saved)=imported(json!({"shops":original}));
        let source_before=fs::read(source.path().join("task_params.json")).unwrap();
        let protected_before=fs::read(&store.path).unwrap();
        let (execution,_,_)=store.execution_admission(saved.revision.as_deref()).unwrap().into_parts();
        let (rechecked,_)=store.recheck_execution_snapshot(saved.revision.as_deref()).unwrap();
        assert_eq!(saved.params["shops"],original);
        assert_eq!(execution.params["shops"],original);
        assert_eq!(rechecked.params["shops"],original);
        assert_eq!(fs::read(&store.path).unwrap(),protected_before);
        assert_eq!(fs::read(source.path().join("task_params.json")).unwrap(),source_before);
        let preset=store.save_preset(saved.revision.as_deref(),"Shop compatibility".into()).unwrap();
        let key=preset.presets.iter().find(|(_,p)|p.name=="Shop compatibility").unwrap().0.clone();
        assert_eq!(preset.presets[&key].params["shops"],original);
        let applied=store.apply_preset(preset.revision.as_deref(),&key).unwrap();
        assert_eq!(applied.params["shops"],original);
        assert_eq!(store.snapshot().unwrap().params["shops"],original);
        assert_eq!(fs::read(source.path().join("task_params.json")).unwrap(),source_before);
    }

    #[test]
    fn absent_store_is_read_only_and_keeps_standalone_defaults() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().join("settings.protected"));
        let (snapshot, source, economic) = store.execution_admission(None).unwrap().into_parts();
        assert_eq!(source, None);
        assert_eq!(snapshot.revision, None);
        let donation = economic.donation(None).unwrap();
        assert!(!donation.donation_enabled());
        assert!(donation.claim());
        assert!(!donation.dry_run());
        let equipment = economic.equipment(None).unwrap();
        assert!(equipment.dry_run());
        assert!(matches!(
            equipment.selection(),
            EquipmentSelection::Automatic
        ));
        let cloned = economic.clone();
        assert!(cloned.matches_revision(None));
        assert_eq!(cloned.donation(None).unwrap(), donation);
        assert_eq!(cloned.equipment(None).unwrap(), equipment);
        assert!(cloned.donation(Some("another-revision")).is_err());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn original_alias_is_parsed_before_public_default_projection() {
        let (source, _destination, store, saved) = imported(json!({
            "donate":{"donate":true,"claim":false,"dry_run":false,"types":[1]}
        }));
        let original = fs::read(source.path().join("task_params.json")).unwrap();
        let protected = fs::read(&store.path).unwrap();
        let (snapshot, legacy, economic) = store
            .execution_admission(saved.revision.as_deref())
            .unwrap()
            .into_parts();
        assert_eq!(snapshot.revision, saved.revision);
        assert_eq!(legacy, Some(source.path().canonicalize().unwrap()));
        assert_eq!(snapshot.params["donate"]["do_donate"], false);
        assert!(snapshot.params["donate"].get("donate").is_none());
        assert!(snapshot.params["donate"].get("types").is_none());
        let options = economic.donation(saved.revision.as_deref()).unwrap();
        assert!(options.donation_enabled());
        assert!(!options.claim());
        assert!(options.requests_coin_donation());
        assert!(!options.requests_box_claims());
        assert_eq!(fs::read(&store.path).unwrap(), protected);
        assert_eq!(
            fs::read(source.path().join("task_params.json")).unwrap(),
            original
        );
    }

    #[cfg(windows)]
    #[test]
    fn losing_alias_and_hidden_bulk_request_remain_visible_to_execution_only() {
        let (_source, _destination, store, saved) = imported(json!({
            "donate":{"do_donate":false,"donate":"invalid"},
            "equipmake":{"num":0,"one_key":true}
        }));
        let (snapshot, _legacy, economic) = store
            .execution_admission(saved.revision.as_deref())
            .unwrap()
            .into_parts();
        assert_eq!(snapshot.params["donate"]["do_donate"], false);
        assert!(snapshot.params["donate"].get("donate").is_none());
        assert!(snapshot.params["equipmake"].get("one_key").is_none());
        assert!(economic.donation(saved.revision.as_deref()).is_err());
        assert!(economic.equipment(saved.revision.as_deref()).is_err());
        // Invalid options on an unrelated task do not stop settings admission itself.
        assert_eq!(snapshot.params["equipmake"]["num"], 0);
    }

    #[cfg(windows)]
    #[test]
    fn nonobject_rows_and_ignored_aliases_are_not_repaired_into_permission() {
        for row in [Value::Null, json!(false), json!([1]), json!("invalid")] {
            let (_source, _destination, store, saved) = imported(json!({
                "donate":row,"equipmake":row
            }));
            let (_, _, economic) = store
                .execution_admission(saved.revision.as_deref())
                .unwrap()
                .into_parts();
            assert!(economic.donation(saved.revision.as_deref()).is_err());
            assert!(economic.equipment(saved.revision.as_deref()).is_err());
        }
        for row in [
            json!({"do_donate":false,"donate":1}),
            json!({"do_donate":false,"types":[true]}),
            json!({"do_donate":false,"types":[2]}),
        ] {
            let (_source, _destination, store, saved) = imported(json!({"donate":row}));
            let (_, _, economic) = store
                .execution_admission(saved.revision.as_deref())
                .unwrap()
                .into_parts();
            assert!(economic.donation(saved.revision.as_deref()).is_err());
        }
    }

    #[cfg(windows)]
    #[test]
    fn zero_bounds_are_retained_before_root_membership_and_do_not_hide_bulk() {
        let (_source, _destination, store, saved) = imported(json!({
            "equipmake":{"base_id":40103,"num":0,"times":1,"dry_run":false,"one_key":false}
        }));
        let (_, _, economic) = store
            .execution_admission(saved.revision.as_deref())
            .unwrap()
            .into_parts();
        let options = economic.equipment(saved.revision.as_deref()).unwrap();
        assert!(options.is_idle_before_reads());
        assert!(!options.requests_synthesis());
        assert_eq!(options.requested_base_id(), 40103);
    }

    #[cfg(windows)]
    #[test]
    fn stale_revision_and_later_save_do_not_rebind_an_earlier_projection() {
        let (_source, _destination, store, saved) = imported(json!({
            "donate":{"donate":true,"claim":false}
        }));
        let (_, _, before) = store
            .execution_admission(saved.revision.as_deref())
            .unwrap()
            .into_parts();
        let new = store
            .save_task(
                saved.revision.as_deref(),
                "donate",
                json!({"do_donate":false}),
            )
            .unwrap();
        assert!(store
            .execution_admission(saved.revision.as_deref())
            .is_err());
        assert!(before.donation(new.revision.as_deref()).is_err());
        assert!(before
            .donation(saved.revision.as_deref())
            .unwrap()
            .donation_enabled());
        let (_, _, after) = store
            .execution_admission(new.revision.as_deref())
            .unwrap()
            .into_parts();
        assert!(!after
            .donation(new.revision.as_deref())
            .unwrap()
            .donation_enabled());
        assert!(after.donation(saved.revision.as_deref()).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn preset_application_keeps_compatibility_fields_private_and_canonical() {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let raw = json!({
            "legacy-economic":{
                "name":"Legacy economic",
                "tasks":["donate","equipmake"],
                "params":{
                    "donate":{"donate":true,"types":[],"claim":true},
                    "equipmake":{"one_key":true,"num":1,"times":1,"dry_run":false}
                }
            }
        });
        fs::write(
            source.path().join("daily_presets.json"),
            serde_json::to_vec(&raw).unwrap(),
        )
        .unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let imported = store.import_folder(None, source.path()).unwrap();
        let saved = store
            .apply_preset(imported.revision.as_deref(), "legacy-economic")
            .unwrap();
        let (_, _, economic) = store
            .execution_admission(saved.revision.as_deref())
            .unwrap()
            .into_parts();
        let donation = economic.donation(saved.revision.as_deref()).unwrap();
        assert!(!donation.donation_enabled());
        assert!(donation.requests_box_claims());
        assert!(economic.equipment(saved.revision.as_deref()).is_err());
        let exposed = serde_json::to_value(store.snapshot().unwrap()).unwrap();
        assert!(exposed["params"]["donate"].get("donate").is_none());
        assert!(exposed["params"]["equipmake"].get("one_key").is_none());
        assert_eq!(
            serde_json::from_slice::<Value>(
                &fs::read(source.path().join("daily_presets.json")).unwrap()
            )
            .unwrap(),
            raw
        );
    }

    #[cfg(windows)]
    #[test]
    fn legacy_preset_positive_types_enable_donation_from_synthesized_current_default() {
        let (source, _destination, store, imported) = imported_preset(
            None,
            json!({"donate":{"donate":true,"types":[1],"claim":false,"dry_run":false}}),
        );
        let original = fs::read(source.path().join("daily_presets.json")).unwrap();
        assert_eq!(imported.params["donate"]["do_donate"], false);
        let saved = store
            .apply_preset(imported.revision.as_deref(), "economic-fixture")
            .unwrap();
        assert_eq!(saved.params["donate"]["do_donate"], true);
        let (_, _, economic) = store
            .execution_admission(saved.revision.as_deref())
            .unwrap()
            .into_parts();
        let options = economic.donation(saved.revision.as_deref()).unwrap();
        assert!(options.requested_donation());
        assert!(options.donation_enabled());
        assert!(options.requests_coin_donation());
        assert!(!options.requests_box_claims());
        let bytes = read(&store.path).unwrap().unwrap();
        let document = decode(Some(&bytes)).unwrap();
        assert_eq!(document.params["donate"]["do_donate"], true);
        assert_eq!(document.params["donate"]["donate"], true);
        assert_eq!(document.params["donate"]["types"], json!([1]));
        assert!(document.presets["economic-fixture"].params["donate"]
            .get("do_donate")
            .is_none());
        assert_eq!(
            document.archive["daily_presets.json"],
            serde_json::from_slice::<Value>(&original).unwrap()
        );
        assert_eq!(
            fs::read(source.path().join("daily_presets.json")).unwrap(),
            original
        );
    }

    #[cfg(windows)]
    #[test]
    fn preset_explicit_current_false_wins_legacy_true_and_an_earlier_current_true() {
        let (_source, _destination, store, imported) = imported_preset(
            Some(json!({"donate":{"do_donate":true,"claim":false}})),
            json!({"donate":{"do_donate":false,"donate":true,"types":[1],"claim":false}}),
        );
        let saved = store
            .apply_preset(imported.revision.as_deref(), "economic-fixture")
            .unwrap();
        let (_, _, economic) = store
            .execution_admission(saved.revision.as_deref())
            .unwrap()
            .into_parts();
        let options = economic.donation(saved.revision.as_deref()).unwrap();
        assert!(!options.requested_donation());
        assert!(!options.donation_enabled());
        assert!(!options.requests_coin_donation());
        let bytes = read(&store.path).unwrap().unwrap();
        let document = decode(Some(&bytes)).unwrap();
        assert_eq!(document.params["donate"]["do_donate"], false);
        assert_eq!(document.params["donate"]["donate"], true);
    }

    #[cfg(windows)]
    #[test]
    fn malformed_preset_alias_is_copied_exactly_and_never_hidden_by_current_key() {
        for alias in [
            Value::Null,
            json!(1),
            json!("false"),
            json!([]),
            json!({"value":true}),
        ] {
            for explicit in [false, true] {
                let mut row = json!({"donate":alias,"types":[1],"claim":false});
                if explicit {
                    row["do_donate"] = json!(false);
                }
                let (_source, _destination, store, imported) =
                    imported_preset(None, json!({"donate":row}));
                let saved = store
                    .apply_preset(imported.revision.as_deref(), "economic-fixture")
                    .unwrap();
                let (_, _, economic) = store
                    .execution_admission(saved.revision.as_deref())
                    .unwrap()
                    .into_parts();
                assert!(economic.donation(saved.revision.as_deref()).is_err());
                let bytes = read(&store.path).unwrap().unwrap();
                let document = decode(Some(&bytes)).unwrap();
                let current = if explicit {
                    json!(false)
                } else {
                    alias.clone()
                };
                assert_eq!(document.params["donate"]["do_donate"], current);
                assert_eq!(document.params["donate"]["donate"], alias);
                assert_eq!(
                    document.presets["economic-fixture"].params["donate"]["donate"],
                    alias
                );
                if !explicit {
                    assert_eq!(saved.params["donate"]["do_donate"], Value::Null);
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn selected_legacy_preset_intent_overrides_every_earlier_explicit_current_value() {
        for earlier in [false, true] {
            for selected in [false, true] {
                let (source, _destination, store, imported) = imported_preset(
                    Some(json!({"donate":{
                        "do_donate":earlier,"claim":false,"types":[1],"preserved":"original-extra"
                    }})),
                    json!({"donate":{"donate":selected}}),
                );
                let original = fs::read(source.path().join("task_params.json")).unwrap();
                let saved = store
                    .apply_preset(imported.revision.as_deref(), "economic-fixture")
                    .unwrap();
                let (_, _, economic) = store
                    .execution_admission(saved.revision.as_deref())
                    .unwrap()
                    .into_parts();
                let options = economic.donation(saved.revision.as_deref()).unwrap();
                assert_eq!(options.requested_donation(), selected);
                assert_eq!(options.requests_coin_donation(), selected);
                assert!(!options.claim());
                let bytes = read(&store.path).unwrap().unwrap();
                let document = decode(Some(&bytes)).unwrap();
                assert_eq!(document.params["donate"]["do_donate"], selected);
                assert_eq!(document.params["donate"]["donate"], selected);
                assert_eq!(document.params["donate"]["preserved"], "original-extra");
                assert_eq!(document.params["donate"]["types"], json!([1]));
                assert_eq!(
                    document.archive["task_params.json"],
                    serde_json::from_slice::<Value>(&original).unwrap()
                );
                assert_eq!(
                    fs::read(source.path().join("task_params.json")).unwrap(),
                    original
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn unrelated_preset_and_alias_absence_keep_existing_merge_archive_and_public_saves() {
        let initial = json!({
            "donate":{"do_donate":true,"claim":false,"preserved":"original-extra"},
            "date":{"times":1,"preserved":"date-extra"}
        });
        let patch = json!({
            "donate":{"claim":true},
            "date":{"times":2,"donate":"unrelated-extra"}
        });
        let (source, _destination, store, imported) = imported_preset(Some(initial), patch);
        let original = fs::read(source.path().join("daily_presets.json")).unwrap();
        let saved = store
            .apply_preset(imported.revision.as_deref(), "economic-fixture")
            .unwrap();
        assert_eq!(saved.params["donate"]["do_donate"], true);
        assert_eq!(saved.params["donate"]["claim"], true);
        assert_eq!(saved.params["date"]["times"], 2);
        let bytes = read(&store.path).unwrap().unwrap();
        let document = decode(Some(&bytes)).unwrap();
        assert_eq!(document.params["donate"]["preserved"], "original-extra");
        assert!(document.params["donate"].get("donate").is_none());
        assert_eq!(document.params["date"]["preserved"], "date-extra");
        assert_eq!(document.params["date"]["donate"], "unrelated-extra");
        assert!(document.params["date"].get("do_donate").is_none());
        assert_eq!(
            document.archive["daily_presets.json"],
            serde_json::from_slice::<Value>(&original).unwrap()
        );
        assert!(store
            .save_task(saved.revision.as_deref(), "donate", json!({"donate":true}))
            .is_err());
        assert_eq!(fs::read(&store.path).unwrap().as_slice(), bytes.as_slice());
        assert_eq!(
            fs::read(source.path().join("daily_presets.json")).unwrap(),
            original
        );
        let exposed = serde_json::to_string(&store.snapshot().unwrap()).unwrap();
        assert!(!exposed.contains("original-extra"));
        assert!(!exposed.contains("unrelated-extra"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schema21_shared_contract_matches_every_original_field() {
        let original: Value = serde_json::from_str(CONTRACT).unwrap();
        let mut current = contract().clone();
        for (key, added) in [
            ("stonedun", include_str!("../../../data/stonedun-local-paid-field.json")),
            ("guildboss", include_str!("../../../data/guildboss-local-paid-field.json")),
            ("tower", include_str!("../../../data/tower-local-paid-field.json")),
        ] {
            let extra = current["params"][key]["fields"].as_array_mut().unwrap().pop().unwrap();
            assert_eq!(extra, serde_json::from_str::<Value>(added).unwrap());
            assert_eq!(extra["name"], "allow_local_paid");
            assert_eq!(extra["default"], false);
        }
        let gift = current["params"]["giftcode"]["fields"].as_array_mut().unwrap().pop().unwrap();
        assert_eq!(gift, serde_json::from_str::<Value>(include_str!("../../../data/giftcode-directory-field.json")).unwrap());
        assert_eq!(gift["name"], "read_directory_codes");
        assert_eq!(gift["default"], true);
        assert_eq!(current, original);
        assert!(std::ptr::eq(contract(), contract()));
        std::thread::scope(|scope| {
            let shared = scope.spawn(contract);
            assert!(std::ptr::eq(contract(), shared.join().unwrap()));
        });
    }
    #[test]
    fn legacy_admission_path_is_persisted_privately_not_exposed_as_frontend_settings() {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(source.path().join("task_params.json"), b"{}").unwrap();
        let store = store(&destination);
        assert_eq!(store.legacy_source().unwrap(), None);
        let snapshot = store.import_folder(None, source.path()).unwrap();
        assert_eq!(
            store.legacy_source().unwrap(),
            Some(source.path().canonicalize().unwrap())
        );
        let exposed = serde_json::to_string(&snapshot).unwrap();
        assert!(!exposed.contains("legacySource"));
        assert!(!exposed.contains("legacy_source"));
        assert!(!exposed.contains(&source.path().to_string_lossy().replace('\\', "\\\\")));
    }
    fn store(folder: &tempfile::TempDir) -> Store {
        Store::new(folder.path().join("settings.protected"))
    }
    #[test]
    fn legacy_login_name_projects_only_the_previous_valid_text() {
        let mut document = default_document();
        let original = view(document.clone(), None).unwrap();
        assert!(serde_json::to_value(original).unwrap().get("lastLoginName").is_none());
        for invalid in [Value::Null, json!(7), json!("  "), json!("a\nb"), json!("x".repeat(257))] {
            document.archive.insert("gui_state.json".into(), json!({"account":invalid}));
            assert_eq!(view(document.clone(), None).unwrap().last_login_name, None);
        }
        document.archive.insert("gui_state.json".into(), json!({
            "account":"  legacy@example.invalid  ",
            "password":"fixture-secret",
            "role":{"rid":42,"name":"fixture-role"}
        }));
        let exposed = serde_json::to_string(&view(document, None).unwrap()).unwrap();
        assert!(exposed.contains(r#""lastLoginName":"legacy@example.invalid""#));
        assert!(!exposed.contains("fixture-secret"));
        assert!(!exposed.contains("fixture-role"));
    }

    #[cfg(windows)]
    #[test]
    fn guarded_legacy_import_refuses_business_records_but_preserves_same_directory_reread() {
        for leaf in ["diamond_spending.sqlite3", "diamond_spending.sqlite3-wal",
            "free_reward_receipts.sqlite3", "result_history/old.json", "mall_receipts/old.json",
            "gem_claims.json", "schedule.json", "unattended.json"]
        {
            let source = tempfile::tempdir().unwrap();
            let alternate = tempfile::tempdir().unwrap();
            let destination = tempfile::tempdir().unwrap();
            let store = store(&destination);
            let gui = source.path().join("gui_state.json");
            fs::write(&gui, br#"{"checked":["sign"]}"#).unwrap();
            fs::write(alternate.path().join("gui_state.json"), br#"{"checked":["mail"]}"#).unwrap();
            let initial = store.import_folder_preserving_records(None, source.path()).unwrap();
            let record = source.path().join(leaf);
            fs::create_dir_all(record.parent().unwrap()).unwrap();
            if leaf == "diamond_spending.sqlite3" {
                let db = rusqlite::Connection::open(&record).unwrap();
                db.execute_batch("CREATE TABLE entries (state TEXT); INSERT INTO entries VALUES ('confirmed');").unwrap();
            } else {
                fs::write(&record, b"legacy-record").unwrap();
            }
            let before = fs::read(&record).unwrap();
            let settings = fs::read(&store.path).unwrap();
            let error = store.import_folder_preserving_records(initial.revision.as_deref(), alternate.path()).unwrap_err();
            assert!(error.contains("只导入旧版预设"), "{leaf}: {error}");
            assert_eq!(fs::read(&store.path).unwrap(), settings);
            assert_eq!(fs::read(&record).unwrap(), before);
            assert_eq!(store.legacy_source().unwrap().unwrap(), source.path().canonicalize().unwrap());
        }

        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let store = store(&destination);
        let gui = source.path().join("gui_state.json");
        fs::write(&gui, br#"{"checked":["sign"]}"#).unwrap();
        let initial = store.import_folder_preserving_records(None, source.path()).unwrap();
        let history = source.path().join("result_history");
        fs::create_dir(&history).unwrap();
        fs::write(history.join("old.json"), b"legacy-history").unwrap();
        fs::write(&gui, br#"{"checked":["mail"]}"#).unwrap();
        let reread = store.import_folder_preserving_records(initial.revision.as_deref(), source.path()).unwrap();
        assert_eq!(reread.selected, ["mail"]);
        assert_eq!(fs::read(history.join("old.json")).unwrap(), b"legacy-history");
    }

    #[cfg(windows)]
    #[test]
    fn guarded_legacy_reread_keeps_native_task_care_formation_and_desktop_edits() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let store = store(&target);
        let root = source.path();
        let gui = br#"{"checked":["sign"],"formation_no":4}"#;
        let tasks = br#"{"bag":{"pages":2,"min_num":1},"date":{"times":2},"dispatch":{"quality_min":2}}"#;
        let care = serde_json::to_vec(&care::defaults()).unwrap();
        let desktop = br#"{"schema":1,"close_to_tray":true,"prevent_sleep":false}"#;
        let updater = br#"{"enabled":true,"source":"original-fixture-url"}"#;
        for (name, raw) in [
            ("gui_state.json", gui.as_slice()), ("task_params.json", tasks.as_slice()),
            ("unattended_settings.json", care.as_slice()), (LEGACY_DESKTOP_SETTINGS, desktop.as_slice()),
            (desktop::LEGACY_UPDATE_SETTINGS, updater.as_slice()),
        ] {
            fs::write(root.join(name), raw).unwrap();
        }
        let initial = store.import_folder_preserving_records(None, root).unwrap();
        let saved = store.save_workspace(initial.revision.as_deref(), initial.workspace, vec!["mail".into()]).unwrap();
        let saved = store.save_task(saved.revision.as_deref(), "bag", json!({"pages":3,"min_num":2})).unwrap();
        let saved = store.save_task(saved.revision.as_deref(), "dispatch", json!({"quality_min":4})).unwrap();
        let formation = store.save_formation_plan(saved.revision.as_deref(), 9).unwrap();
        let desktop_saved = store.save_desktop_preferences(formation.revision.as_deref(),
            desktop::Options { close_to_tray: false, prevent_sleep: false }).unwrap();
        let mut profile = saved.care;
        profile["daily"]["time"] = json!("07:15");
        let saved = store.save_care(desktop_saved.revision.as_deref(), None, profile).unwrap();
        assert!(store.update_download_preference().unwrap().optional_auto_download);
        let update = store.save_update_download_preference(saved.revision.as_deref(), false).unwrap();
        let first = store.import_folder_preserving_records(update.revision.as_deref(), root).unwrap();
        assert_eq!(first.selected, ["mail"]);
        assert_eq!(first.params["bag"], saved.params["bag"]);
        assert_eq!(first.params["dispatch"], saved.params["dispatch"]);
        assert_eq!(first.care, saved.care);
        assert_eq!(store.formation_plan().unwrap().plan, 9);
        assert_eq!(store.desktop_preferences().unwrap().options, desktop_saved.options);
        assert!(!store.update_download_preference().unwrap().optional_auto_download);

        let changed = br#"{"bag":{"pages":2,"min_num":5},"date":{"times":5},"dispatch":{"quality_min":2,"max_orders":5}}"#;
        fs::write(root.join("task_params.json"), changed).unwrap();
        let reread = store.import_folder_preserving_records(first.revision.as_deref(), root).unwrap();
        assert_eq!(reread.params["date"]["times"], 5);
        assert_eq!(reread.params["bag"]["pages"], 3);
        assert_eq!(reread.params["bag"]["min_num"], 5);
        assert_eq!(reread.params["dispatch"]["max_orders"], 5);
        assert_eq!(reread.care, saved.care);
        let mut legacy_care = care::defaults();
        legacy_care["dispatch"]["interval_min"] = json!(21);
        legacy_care["daily"]["retry_min"] = json!(19);
        let revised_care = serde_json::to_vec(&legacy_care).unwrap();
        let revised_desktop = br#"{"schema":1,"close_to_tray":true,"prevent_sleep":true}"#;
        fs::write(root.join("unattended_settings.json"), &revised_care).unwrap();
        fs::write(root.join(LEGACY_DESKTOP_SETTINGS), revised_desktop).unwrap();
        let reread = store.import_folder_preserving_records(reread.revision.as_deref(), root).unwrap();
        assert_eq!(reread.care["dispatch"]["interval_min"], 21);
        assert_eq!(reread.care["daily"]["time"], "07:15");
        assert_eq!(reread.care["daily"]["retry_min"], 19);
        assert_eq!(reread.params["dispatch"]["max_orders"], 5);
        let desktop = store.desktop_preferences().unwrap().options;
        assert!(!desktop.close_to_tray);
        assert!(desktop.prevent_sleep);
        let dispatch = store.dispatch_editor_fields(reread.revision.as_deref()).unwrap();
        assert_eq!(dispatch["quality_min"], 4);
        let raw = read(&store.path).unwrap().unwrap();
        let document = decode(Some(&raw)).unwrap();
        assert!(document.dispatch_saved_edits.is_some());
        assert!(document.recruit_saved_care.is_some());
        dispatch_saved_edits::verify(&document).unwrap();
        recruit_policy::verify(&document).unwrap();
        assert_eq!(document.archive[desktop::LEGACY_UPDATE_SETTINGS], true);
        assert!(!serde_json::to_string(&document).unwrap().contains("original-fixture-url"));
        assert_eq!(fs::read(root.join(desktop::LEGACY_UPDATE_SETTINGS)).unwrap(), updater);
        assert_eq!(fs::read(root.join("gui_state.json")).unwrap(), gui);
        assert_eq!(fs::read(root.join("task_params.json")).unwrap(), changed);
        assert_eq!(fs::read(root.join("unattended_settings.json")).unwrap(), revised_care);
        assert_eq!(fs::read(root.join(LEGACY_DESKTOP_SETTINGS)).unwrap(), revised_desktop);
    }

    #[cfg(windows)]
    #[test]
    fn guarded_legacy_reread_merges_late_partial_task_file() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let store = store(&target);
        let root = source.path();
        fs::write(root.join("gui_state.json"), br#"{"checked":["sign"]}"#).unwrap();
        let initial = store.import_folder_preserving_records(None, root).unwrap();
        let saved = store.save_task(initial.revision.as_deref(), "bag", json!({"min_num":4})).unwrap();
        let mut profile = saved.care;
        profile["daily"]["time"] = json!("07:15");
        let saved = store.save_care(saved.revision.as_deref(), None, profile).unwrap();
        fs::write(root.join("task_params.json"), br#"{"bag":{"pages":2}}"#).unwrap();
        let reread = store.import_folder_preserving_records(saved.revision.as_deref(), root).unwrap();
        assert_eq!(reread.params["bag"], json!({"pages":2,"min_num":4}));
        assert_eq!(reread.care, saved.care);
        let reopened = Store::new(store.path.clone()).snapshot().unwrap();
        assert_eq!(reopened.params["bag"], reread.params["bag"]);
        assert_eq!(reopened.care, reread.care);
    }

    #[cfg(windows)]
    #[test]
    fn guarded_legacy_reread_keeps_lucky_query_only_when_claim_limit_changes() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let store = store(&target);
        let tasks = source.path().join("task_params.json");
        fs::write(&tasks, br#"{"lucky":{"claim":true,"max_claim":10,"dry_run":false}}"#).unwrap();
        let initial = store.import_folder_preserving_records(None, source.path()).unwrap();
        let saved = store.save_task(initial.revision.as_deref(), "lucky", json!({"dry_run":true})).unwrap();

        let changed = br#"{"lucky":{"claim":true,"max_claim":3,"dry_run":false}}"#;
        fs::write(&tasks, changed).unwrap();
        let reread = store.import_folder_preserving_records(saved.revision.as_deref(), source.path()).unwrap();
        assert_eq!(reread.params["lucky"], json!({"claim":true,"max_claim":3,"dry_run":true}));
        let reopened = Store::new(store.path.clone()).snapshot().unwrap();
        assert_eq!(reopened.params["lucky"], reread.params["lucky"]);
        assert_eq!(fs::read(tasks).unwrap(), changed);
    }

    #[cfg(windows)]
    #[test]
    fn guarded_legacy_source_switch_keeps_original_relative_gift_paths() {
        use crate::giftcode_sources::{load_plan, Options};

        let original = tempfile::tempdir().unwrap();
        let alternate = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let store = store(&target);
        let task = br#"{"giftcode":{"codes":"","codes_file":"giftcodes.txt","dry_run":true}}"#;
        let preset = br#"{"day":{"name":"Gift day","tasks":["giftcode"],"params":{"giftcode":{"codes":"","codes_file":"giftcodes.txt","dry_run":true}}}}"#;
        fs::write(original.path().join("task_params.json"), task).unwrap();
        fs::write(original.path().join("daily_presets.json"), preset).unwrap();
        fs::write(original.path().join("giftcodes.txt"), b"ORIGINAL_CODE").unwrap();
        fs::write(alternate.path().join("task_params.json"), br#"{"bag":{"pages":1}}"#).unwrap();
        fs::write(alternate.path().join("giftcodes.txt"), b"UNRELATED_CODE").unwrap();
        let initial = store.import_folder_preserving_records(None, original.path()).unwrap();
        let switched = store.import_folder_preserving_records(initial.revision.as_deref(), alternate.path()).unwrap();
        let new_root = alternate.path().canonicalize().unwrap();
        assert_eq!(store.legacy_source().unwrap(), Some(new_root.clone()));
        assert_eq!(switched.params["bag"]["pages"], 1);
        let assert_codes = |row: &Value, expected: &str, excluded: &str| {
            let plan = load_plan(&new_root, &Options::from_saved(row).unwrap()).unwrap();
            assert!(plan.codes().iter().any(|code| code.as_str() == expected));
            assert!(!plan.codes().iter().any(|code| code.as_str() == excluded));
        };
        assert_codes(&switched.params["giftcode"], "ORIGINAL_CODE", "UNRELATED_CODE");
        assert_codes(&switched.presets["day"].params["giftcode"], "ORIGINAL_CODE", "UNRELATED_CODE");

        fs::write(alternate.path().join("task_params.json"), task).unwrap();
        let reread = store.import_folder_preserving_records(switched.revision.as_deref(), alternate.path()).unwrap();
        assert_codes(&reread.params["giftcode"], "UNRELATED_CODE", "ORIGINAL_CODE");
        assert_codes(&reread.presets["day"].params["giftcode"], "ORIGINAL_CODE", "UNRELATED_CODE");
        assert_eq!(fs::read(original.path().join("daily_presets.json")).unwrap(), preset);
        assert_eq!(fs::read(original.path().join("task_params.json")).unwrap(), task);
    }

    #[cfg(windows)]
    #[test]
    fn guarded_legacy_source_switch_keeps_implicit_gift_tables_in_settings_and_presets() {
        use crate::giftcode_sources::{load_plan, Options};

        let original = tempfile::tempdir().unwrap();
        let alternate = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let store = store(&target);
        let original_json = br#"{"codes":["OLD_JSON"]}"#;
        for (source, json, text, second) in [
            (original.path(), original_json.as_slice(), b"OLD_TEXT\nOLD_JSON".as_slice(), b"OLD_SECOND".as_slice()),
            (alternate.path(), br#"{"codes":["NEW_JSON"]}"#.as_slice(), b"NEW_TEXT".as_slice(), b"NEW_SECOND".as_slice()),
        ] {
            fs::write(source.join("gift_codes.json"), json).unwrap();
            fs::write(source.join("giftcodes.txt"), text).unwrap();
            fs::write(source.join("gift_codes.txt"), second).unwrap();
        }
        fs::write(original.path().join("task_params.json"), br#"{"giftcode":{"codes":"CURRENT","codes_file":"","dry_run":true}}"#).unwrap();
        fs::write(original.path().join("daily_presets.json"), br#"{"day":{"name":"Gift day","tasks":["giftcode"],"params":{"giftcode":{"codes":"DAY"}}}}"#).unwrap();
        fs::write(original.path().join("task_param_presets.json"), br#"{"Gift":{"giftcode":{"codes":"SINGLE"}}}"#).unwrap();
        fs::write(alternate.path().join("gui_state.json"), br#"{"checked":["giftcode"]}"#).unwrap();
        let initial = store.import_folder_preserving_records(None, original.path()).unwrap();
        let switched = store.import_folder_preserving_records(initial.revision.as_deref(), alternate.path()).unwrap();
        let (saved, root) = store.task_admission(switched.revision.as_deref()).unwrap();
        let root = root.unwrap();
        let check = |row: &Value, extra| {
            assert_eq!(row["read_directory_codes"], false);
            assert_eq!(row["codes_file"], "");
            let plan = load_plan(&root, &Options::from_saved(row).unwrap()).unwrap();
            let codes: Vec<_> = plan.codes().iter().map(|code| code.as_str()).collect();
            assert!(codes.ends_with(&["OLD_JSON", "OLD_TEXT", "OLD_SECOND", extra]), "{codes:?}");
            assert!(!codes.iter().any(|code| code.starts_with("NEW_")));
            assert!(plan.sources().is_empty());
        };
        check(&saved.params["giftcode"], "CURRENT");
        let daily = store.apply_preset_parameters(saved.revision.as_deref(), "day").unwrap();
        check(&daily.params["giftcode"], "DAY");
        let single = store.apply_parameter_preset_scope(daily.revision.as_deref(), "parameters:Gift", &["giftcode".into()]).unwrap();
        check(&single.settings.params["giftcode"], "SINGLE");
        let reopened = Store::new(store.path.clone()).snapshot().unwrap();
        check(&reopened.params["giftcode"], "SINGLE");
        let imported = store.import_legacy_presets(reopened.revision.as_deref(), original.path()).unwrap();
        assert_eq!(imported.revision, reopened.revision);
        assert_eq!(fs::read(original.path().join("gift_codes.json")).unwrap(), original_json);
    }

    #[cfg(windows)]
    #[test]
    fn legacy_presets_only_preserve_current_document_and_same_name_saves() {
        let source = tempfile::tempdir().unwrap();
        let alternate = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let store = store(&destination);
        let files = source.path();
        fs::write(files.join("gui_state.json"), br#"{"checked":["sign"]}"#).unwrap();
        fs::write(files.join("daily_presets.json"),
            br#"{"custom":{"name":"My daily","tasks":["sign"],"params":{}}}"#).unwrap();
        let initial = store.import_folder_preserving_records(None, files).unwrap();
        assert_eq!(initial.presets["custom"].name, "My daily");
        let daily = alternate.path().join("daily_presets.json");
        let parameters = alternate.path().join("task_param_presets.json");
        let daily_raw = br#"{"custom":{"name":"My daily","tasks":["mail","sign"],"params":{"sign":{"dry_run":true}}}}"#;
        fs::write(&daily, daily_raw).unwrap();
        fs::write(&parameters, br#"{"Mail":{"mail":{"dry_run":true}}}"#).unwrap();
        fs::write(alternate.path().join("gui_state.json"), b"not valid JSON").unwrap();
        fs::write(alternate.path().join("task_params.json"), b"also ignored").unwrap();
        let before = read(&store.path).unwrap().unwrap();
        let snapshot = store.import_legacy_presets(initial.revision.as_deref(), alternate.path()).unwrap();
        let after = read(&store.path).unwrap().unwrap();
        let mut before_doc = serde_json::to_value(decode(Some(&before)).unwrap()).unwrap();
        let mut after_doc = serde_json::to_value(decode(Some(&after)).unwrap()).unwrap();
        before_doc.as_object_mut().unwrap().remove("presets");
        after_doc.as_object_mut().unwrap().remove("presets");
        assert_eq!(before_doc, after_doc);
        assert_eq!(snapshot.selected, ["sign"]);
        assert_eq!(snapshot.presets["custom"].tasks, ["sign"]);
        let imported = snapshot.presets.values().find(|p| p.name == "My daily（旧版）").unwrap();
        assert_eq!(imported.tasks, ["mail", "sign"]);
        assert_eq!(snapshot.presets["parameters:Mail"].params["mail"]["dry_run"], true);
        assert_eq!(fs::read(&daily).unwrap(), daily_raw);
        assert!(store.import_legacy_presets(initial.revision.as_deref(), alternate.path()).is_err());
        let duplicate = store.import_legacy_presets(snapshot.revision.as_deref(), alternate.path()).unwrap();
        assert_eq!(duplicate.revision, snapshot.revision);
        assert_eq!(read(&store.path).unwrap().unwrap().as_slice(), after.as_slice());
    }

    #[cfg(windows)]
    #[test]
    fn legacy_preset_reread_merges_updates_without_overwriting_local_copies() {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let store = store(&destination);
        let presets = source.path().join("task_param_presets.json");
        fs::write(&presets, br#"{"Edited":{"date":{"times":3}},"Untouched":{"date":{"times":3}}}"#).unwrap();
        let saved = store.import_folder_preserving_records(None, source.path()).unwrap();
        let edited = store.save_parameter_preset(
            saved.revision.as_deref(), "Edited", "date", json!({"times":1}),
        ).unwrap();
        let reread = store.import_folder_preserving_records(edited.revision.as_deref(), source.path()).unwrap();
        assert_eq!(reread.presets.len(), edited.presets.len());
        assert_eq!(reread.presets["parameters:Edited"].params["date"]["times"], 1);
        let changed = br#"{"Edited":{"date":{"times":2}},"Untouched":{"date":{"times":2}}}"#;
        fs::write(&presets, changed).unwrap();
        let merged = store.import_folder_preserving_records(reread.revision.as_deref(), source.path()).unwrap();
        assert_eq!(merged.presets["parameters:Edited"].params["date"]["times"], 1);
        assert_eq!(merged.presets["parameters:Untouched"].params["date"]["times"], 2);
        assert_eq!(merged.presets["parameters:Edited（旧版）"].params["date"]["times"], 2);
        let repeat = store.import_folder_preserving_records(merged.revision.as_deref(), source.path()).unwrap();
        assert_eq!(repeat.presets.len(), merged.presets.len());
        assert_eq!(fs::read(&presets).unwrap(), changed);
    }

    #[cfg(windows)]
    #[test]
    fn legacy_presets_only_does_not_rebind_a_foreign_relative_gift_file() {
        let source = tempfile::tempdir().unwrap();
        let alternate = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let store = store(&destination);
        fs::write(source.path().join("gui_state.json"), b"{}").unwrap();
        let daily = br#"{"gift":{"name":"Gift","tasks":["giftcode"],"params":{"giftcode":{"codes_file":"custom.txt"}}}}"#;
        fs::write(alternate.path().join("daily_presets.json"), daily).unwrap();
        assert!(store.import_legacy_presets(None, alternate.path()).is_err());
        assert!(store.snapshot().unwrap().first_legacy_attach);
        let saved = store.import_folder_preserving_records(None, source.path()).unwrap();
        fs::write(source.path().join("custom.txt"), b"WRONG_SOURCE").unwrap();
        fs::write(alternate.path().join("custom.txt"), b"ORIGINAL").unwrap();
        let before = fs::read(&store.path).unwrap();
        let error = store.import_legacy_presets(saved.revision.as_deref(), alternate.path()).unwrap_err();
        assert!(error.contains("相对礼包码"), "{error}");
        assert_eq!(fs::read(&store.path).unwrap(), before);
        fs::write(source.path().join("daily_presets.json"), daily).unwrap();
        let imported = store.import_legacy_presets(saved.revision.as_deref(), source.path()).unwrap();
        assert_eq!(imported.presets["gift"].params["giftcode"]["codes_file"], "custom.txt");
    }

    #[cfg(windows)]
    #[test]
    fn legacy_login_name_survives_import_and_reopen_without_touching_source() {
        let original = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let gui = original.path().join("gui_state.json");
        let raw = br#"{"checked":["sign"],"account":"legacy-account"}"#;
        fs::write(&gui, raw).unwrap();
        let imported = store(&destination).import_folder(None, original.path()).unwrap();
        let reopened = store(&destination).snapshot().unwrap();
        assert_eq!(imported.last_login_name.as_deref(), Some("legacy-account"));
        assert_eq!(reopened.last_login_name, imported.last_login_name);
        assert_eq!(reopened.revision, imported.revision);
        assert_eq!(fs::read(&gui).unwrap(), raw);
    }

    #[cfg(windows)]
    #[test]
    fn legacy_login_channel_survives_first_read_and_transfer_without_exporting_config() {
        use crate::login::Channel;

        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let gui = br#"{"checked":["sign"],"account":"legacy-account"}"#;
        fs::write(source.path().join("gui_state.json"), gui).unwrap();
        let config = source.path().join("config.json");
        let old = store(&destination);
        let original = old.import_folder(None, source.path()).unwrap();
        assert_eq!(original.default_login_channel, None);

        let options = br#"{"channel":"H365Game","other":"private-config"}"#;
        fs::write(&config, options).unwrap();
        let current = old.snapshot().unwrap();
        assert_eq!(current.default_login_channel, Some(Channel::H365));
        assert_eq!(current.revision, original.revision);
        assert!(!serde_json::to_string(&current).unwrap().contains("private-config"));
        let earlier = migration_transfer::capture(&old, current.revision.as_deref()).unwrap();
        let imported = old.import_folder(current.revision.as_deref(), source.path()).unwrap();
        assert_eq!(imported.default_login_channel, Some(Channel::H365));
        assert_eq!(fs::read(&config).unwrap(), options);
        assert_eq!(fs::read(source.path().join("gui_state.json")).unwrap(), gui);

        fs::write(&config, br#"{"channel":"not-supported"}"#).unwrap();
        assert_eq!(old.snapshot().unwrap().default_login_channel, Some(Channel::H365));
        let current = migration_transfer::capture(&old, imported.revision.as_deref()).unwrap();
        for portable in [earlier, current] {
            assert!(!std::str::from_utf8(&portable).unwrap().contains("private-config"));
            let receiver = tempfile::tempdir().unwrap();
            let legacy = receiver.path().join("legacy");
            fs::create_dir(&legacy).unwrap();
            fs::write(legacy.join("gui_state.json"), gui).unwrap();
            let path = receiver.path().join("settings-v1.protected");
            migration_transfer::install(&path, &legacy, &portable).unwrap();
            let restored = Store::new(path);
            let snapshot = restored.snapshot().unwrap();
            assert_eq!(snapshot.default_login_channel, Some(Channel::H365));
            let backup = restored.backup_files(snapshot.revision.as_deref()).unwrap();
            let desktop: Value = serde_json::from_slice(&backup[LEGACY_DESKTOP_SETTINGS]).unwrap();
            assert_eq!(desktop, desktop::defaults());
        }
    }

    #[cfg(windows)]
    #[test]
    fn last_login_name_preference_is_local_revisioned_and_excluded_from_legacy_zip() {
        let original = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let gui = original.path().join("gui_state.json");
        let legacy_desktop = original.path().join(LEGACY_DESKTOP_SETTINGS);
        let raw = br#"{"checked":["sign"],"account":"legacy-account"}"#;
        let desktop_raw = br#"{"schema":1,"close_to_tray":false,"prevent_sleep":false,"nvshen_last_login_name":"foreign"}"#;
        fs::write(&gui, raw).unwrap();
        fs::write(&legacy_desktop, desktop_raw).unwrap();
        let store = store(&target);
        let imported = store.import_folder(None, original.path()).unwrap();
        assert_eq!(imported.last_login_name.as_deref(), Some("legacy-account"));
        let same = store.save_last_login_name(imported.revision.as_deref(), "legacy-account").unwrap();
        assert_eq!(same.revision, imported.revision);
        let saved = store.save_last_login_name(imported.revision.as_deref(), " recent-account ").unwrap();
        assert_eq!(saved.last_login_name.as_deref(), Some("recent-account"));
        assert_eq!(saved.selected, imported.selected);
        assert_eq!(saved.care, imported.care);
        assert_ne!(saved.revision, imported.revision);
        let bytes = fs::read(&store.path).unwrap();
        assert!(store.save_last_login_name(imported.revision.as_deref(), "stale-login").is_err());
        assert!(store.save_last_login_name(saved.revision.as_deref(), "invalid\nlogin").is_err());
        let unchanged = store.save_last_login_name(saved.revision.as_deref(), "recent-account").unwrap();
        assert_eq!(unchanged.revision, saved.revision);
        assert_eq!(fs::read(&store.path).unwrap(), bytes);

        let reopened = Store::new(store.path.clone());
        assert_eq!(reopened.snapshot().unwrap().last_login_name, saved.last_login_name);
        let backup = reopened.backup_files(saved.revision.as_deref()).unwrap();
        let backup_desktop: Value = serde_json::from_slice(&backup[LEGACY_DESKTOP_SETTINGS]).unwrap();
        assert_eq!(backup_desktop, json!({"schema":1,"close_to_tray":false,"prevent_sleep":false}));
        let reimported = reopened.import_folder(saved.revision.as_deref(), original.path()).unwrap();
        assert_eq!(reimported.last_login_name, saved.last_login_name);
        assert_eq!(fs::read(&gui).unwrap(), raw);
        assert_eq!(fs::read(&legacy_desktop).unwrap(), desktop_raw);
    }

    #[test]
    fn legacy_batch_concurrency_remains_independent_of_caretaker_preferences() {
        let mut document = default_document();
        document.care["concurrency"] = json!(2);
        assert_eq!(view(document.clone(), None).unwrap().batch_concurrency, 12);
        for (saved, expected) in [
            (json!(3), 3),
            (json!(" 7 "), 7),
            (json!(-1), 1),
            (json!(20), 12),
            (json!(0), 12),
            (Value::Null, 12),
            (json!("invalid"), 12),
        ] {
            document.archive.insert("gui_state.json".into(), json!({"concurrency":saved}));
            let snapshot = view(document.clone(), None).unwrap();
            assert_eq!(snapshot.care["concurrency"], 2);
            assert_eq!(serde_json::to_value(snapshot).unwrap()["batchConcurrency"], expected);
            assert!(serde_json::to_value(&document).unwrap().get("batchConcurrency").is_none());
        }
    }

    #[cfg(windows)]
    #[test]
    fn legacy_batch_concurrency_is_read_back_from_import_without_writing_original_settings() {
        let original = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let gui = original.path().join("gui_state.json");
        let raw = br#"{"checked":["sign"],"concurrency":4}"#;
        fs::write(&gui, raw).unwrap();
        let mut caretaker = care::defaults();
        caretaker["concurrency"] = json!(9);
        fs::write(
            original.path().join("unattended_settings.json"),
            serde_json::to_vec(&caretaker).unwrap(),
        ).unwrap();
        let imported = store(&target).import_folder(None, original.path()).unwrap();
        assert_eq!(imported.batch_concurrency, 4);
        let reopened = store(&target).snapshot().unwrap();
        assert_eq!(reopened.batch_concurrency, 4);
        assert_eq!(reopened.care["concurrency"], 9);
        assert_eq!(reopened.revision, imported.revision);
        assert_eq!(fs::read(gui).unwrap(), raw);
    }

    #[test]
    fn activity_discovery_setting_defaults_on_without_changing_legacy_serialization() {
        let raw = serde_json::to_value(default_document()).unwrap();
        assert!(raw["desktop"].get(ACTIVITY_DISCOVERY_ENABLED).is_none());
        let old: Document = serde_json::from_value(raw).unwrap();
        let snapshot = view(old, None).unwrap();
        assert!(snapshot.activity_discovery_enabled);
        assert_eq!(
            serde_json::to_value(snapshot).unwrap()["activityDiscoveryEnabled"],
            true
        );
    }
    #[cfg(windows)]
    #[test]
    fn activity_discovery_setting_preserves_saved_options_and_rejects_stale_revision() {
        let destination = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let old_state = source.path().join("gui_state.json");
        let old_bytes = br#"{"checked":["sign"]}"#;
        fs::write(&old_state, old_bytes).unwrap();
        let desktop_bytes = br#"{"schema":1,"close_to_tray":false,"prevent_sleep":true,"nvshen_activity_discovery_enabled":true}"#;
        let desktop = source.path().join("desktop_settings.json");
        fs::write(&desktop, desktop_bytes).unwrap();
        let store = store(&destination);
        let original = store.import_folder(None, source.path()).unwrap();
        let original_raw = fs::read(&store.path).unwrap();
        let mut expected = serde_json::to_value(decode(Some(&original_raw)).unwrap()).unwrap();
        expected["desktop"][ACTIVITY_DISCOVERY_ENABLED] = json!(false);

        let off = store.save_activity_discovery_enabled(original.revision.as_deref(), false).unwrap();
        assert!(!off.activity_discovery_enabled);
        let off_raw = fs::read(&store.path).unwrap();
        assert_eq!(
            serde_json::to_value(decode(Some(&off_raw)).unwrap()).unwrap(),
            expected
        );
        assert!(store.save_activity_discovery_enabled(original.revision.as_deref(), true).is_err());
        let unchanged = store.save_activity_discovery_enabled(off.revision.as_deref(), false).unwrap();
        assert_eq!(unchanged.revision, off.revision);
        assert_eq!(fs::read(&store.path).unwrap(), off_raw);

        let reopened = Store::new(store.path.clone());
        assert!(!reopened.snapshot().unwrap().activity_discovery_enabled);
        let imported = reopened.import_folder(off.revision.as_deref(), source.path()).unwrap();
        assert!(!imported.activity_discovery_enabled);
        assert_eq!(fs::read(&old_state).unwrap(), old_bytes);
        assert_eq!(fs::read(&desktop).unwrap(), desktop_bytes);

        let transfer = migration_transfer::capture(&reopened, imported.revision.as_deref()).unwrap();
        let receiver = tempfile::tempdir().unwrap();
        let legacy = receiver.path().join("legacy");
        fs::create_dir(&legacy).unwrap();
        fs::write(legacy.join("gui_state.json"), old_bytes).unwrap();
        fs::write(legacy.join("desktop_settings.json"), desktop_bytes).unwrap();
        let target = receiver.path().join("settings-v1.protected");
        migration_transfer::install(&target, &legacy, &transfer).unwrap();
        assert!(!Store::new(target).snapshot().unwrap().activity_discovery_enabled);

        let on = reopened.save_activity_discovery_enabled(imported.revision.as_deref(), true).unwrap();
        assert!(on.activity_discovery_enabled);
    }
    #[test]
    fn defaults_do_not_write_or_start_caretaker() {
        let folder = tempfile::tempdir().unwrap();
        let state = store(&folder).snapshot().unwrap();
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        assert_eq!(state.care["concurrency"], 12);
        assert!(state.workspace.auto_reconnect);
        assert!(state.issues.is_empty());
    }
    #[cfg(windows)]
    #[test]
    fn theme_preview_import_keeps_explicit_booleans_and_invalid_values_visible() {
        for value in [json!(true), json!(false), json!("invalid")] {
            let folder = tempfile::tempdir().unwrap();
            let source = tempfile::tempdir().unwrap();
            let store = store(&folder);
            let path = source.path().join("task_params.json");
            let raw = json!({"ts":{"dry_run":value}}).to_string();
            fs::write(&path, &raw).unwrap();
            let imported = store.import_folder(None, source.path()).unwrap();
            if value.is_boolean() {
                assert_eq!(imported.params["ts"]["dry_run"], value);
                assert!(imported.issues.is_empty());
            } else {
                assert_eq!(imported.params["ts"]["dry_run"], Value::Null);
                assert_eq!(imported.issues.len(), 1);
            }
            let reopened = store.snapshot().unwrap();
            assert_eq!(reopened.params["ts"], imported.params["ts"]);
            assert_eq!(fs::read_to_string(path).unwrap(), raw);
        }
        let folder = tempfile::tempdir().unwrap();
        let state = store(&folder).snapshot().unwrap();
        assert_eq!(state.params["ts"]["dry_run"], false);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }
    #[test]
    fn grouped_exploration_retains_original_group_position_without_duplicate_children() {
        let keys = vec![
            "interstellar",
            "sign",
            "labyrinth",
            "reset_2day",
            "mail",
            "heroexpedit",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        assert_eq!(
            canonical_selection(&keys).unwrap(),
            vec!["sign", "reset_2day", "mail"]
        );
    }
    #[cfg(windows)]
    #[test]
    fn remembering_active_tasks_preserves_the_retired_guildrace_selection() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let initial = store
            .save_workspace(None, Workspace::default(), vec!["sign".into(), "guildrace".into()])
            .unwrap();
        let revision = initial.revision.as_deref();
        let same = store.remember_task_selection(revision, &["sign".into()], || Ok(())).unwrap();
        assert_eq!(same.revision, initial.revision);
        assert!(store
            .remember_task_selection(revision, &["guildrace".into()], || Ok(()))
            .is_err());
        let saved = store
            .remember_task_selection(revision, &["mail".into(), "sign".into()], || Ok(()))
            .unwrap();
        assert_eq!(saved.selected, ["mail", "guildrace", "sign"]);
        let reopened = store.snapshot().unwrap();
        assert_eq!(reopened.selected, saved.selected);
        assert_eq!(reopened.params["guildrace"], initial.params["guildrace"]);
    }
    #[cfg(windows)]
    #[test]
    fn task_admission_pairs_revision_params_and_private_source_from_one_document() {
        let folder = tempfile::tempdir().unwrap();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let store = store(&folder);
        fs::write(
            first.path().join("task_params.json"),
            json!({"sign":{"dry_run":true}}).to_string(),
        )
        .unwrap();
        fs::write(
            second.path().join("task_params.json"),
            json!({"sign":{"dry_run":false}}).to_string(),
        )
        .unwrap();
        let old = store.import_folder(None, first.path()).unwrap();
        let (snapshot, source) = store.task_admission(old.revision.as_deref()).unwrap();
        assert_eq!(snapshot.params["sign"]["dry_run"], true);
        assert_eq!(source, Some(first.path().canonicalize().unwrap()));
        let new = store
            .import_folder(old.revision.as_deref(), second.path())
            .unwrap();
        assert!(store.task_admission(old.revision.as_deref()).is_err());
        let (snapshot, source) = store.task_admission(new.revision.as_deref()).unwrap();
        assert_eq!(snapshot.params["sign"]["dry_run"], false);
        assert_eq!(source, Some(second.path().canonicalize().unwrap()));
        assert!(!serde_json::to_string(&snapshot)
            .unwrap()
            .contains("legacySource"));
    }
    #[cfg(windows)]
    #[test]
    fn ordinary_daily_partial_source_keeps_options_but_rejects_late_config() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("full");
        let second = temp.path().join("partial");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        let params = br#"{"date":{"times":0,"tiers":[],"dry_run":true},"guildwar":{"claim_box":false,"dry_run":true}}"#;
        fs::write(first.join("task_params.json"), params).unwrap();
        fs::write(second.join("gui_state.json"), br#"{"checked":["date","guildwar"]}"#).unwrap();
        let store = Store::new(temp.path().join("settings.protected"));
        let initial = store.import_folder(None, &first).unwrap();
        let current = store.import_folder(initial.revision.as_deref(), &second).unwrap();
        let source = second.canonicalize().unwrap();
        let revision = current.revision.as_deref();
        let date = || hotel_date::Original::capture(&store, revision, Some(&source));
        let guild = || guildwar_box::Original::capture(&store, revision, Some(&source), guildwar_box::Route::GuildWar);
        let date_before = date().unwrap();
        let guild_before = guild().unwrap();
        let load = || store.execution_admission(revision).unwrap().into_parts().2;
        let economic = load();
        assert!(date_before.plan().dry && date_before.plan().tiers.is_empty());
        assert!(guild_before.options().dry && !guild_before.options().enabled);
        assert_eq!(economic.tower_free_source(revision).unwrap().0, source);
        date_before.recheck().unwrap();
        guild_before.recheck().unwrap();
        fs::write(second.join("task_params.json"), params).unwrap();
        assert!(date_before.recheck().is_err() && date().is_err());
        assert!(guild_before.recheck().is_err() && guild().is_err());
        assert!(economic.tower_free_source(revision).is_err());
        assert!(load().tower_free_source(revision).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn explicit_save_roundtrip_revision_conflicts_and_secret_isolation() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let state = store.snapshot().unwrap();
        let next = store
            .save_workspace(
                None,
                Workspace {
                    dense: false,
                    auto_reconnect: false,
                    full_approval: false,
                },
                state.selected,
            )
            .unwrap();
        assert!(!store.snapshot().unwrap().workspace.dense);
        assert!(store.save_task(None, "date", json!({"times":2})).is_err());
        let after = store
            .save_task(next.revision.as_deref(), "date", json!({"times":2}))
            .unwrap();
        assert_eq!(after.params["date"]["times"], 2);
        assert!(store
            .save_task(after.revision.as_deref(), "date", json!({"times":true}))
            .is_err());
        assert!(store
            .save_task(
                after.revision.as_deref(),
                "date",
                json!({"secret":"private"})
            )
            .is_err());
        let protected = String::from_utf8(fs::read(&store.path).unwrap()).unwrap();
        assert!(protected.starts_with("dpapi-user-v1:"));
        assert!(!protected.contains("\"date\""));
    }
    #[cfg(windows)]
    #[test]
    fn hidden_daily_chest_switch_is_preserved_and_dead_legacy_options_are_not_erased() {
        let folder = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let raw = json!({
            "actdaily":{"dry_run":false,"claim_chest":false},
            "dailytask":{"only_ready":false,"stop_at":120}
        })
        .to_string();
        let path = source.path().join("task_params.json");
        fs::write(&path, &raw).unwrap();
        let imported = store.import_folder(None, source.path()).unwrap();
        assert_eq!(imported.params["actdaily"]["claim_chest"], false);
        assert_eq!(imported.params["dailytask"]["only_ready"], false);
        assert_eq!(imported.params["dailytask"]["stop_at"], 120);
        let saved = store
            .save_task(
                imported.revision.as_deref(),
                "actdaily",
                json!({"dry_run":true,"claim_chest":false}),
            )
            .unwrap();
        let reopened = store.snapshot().unwrap();
        assert_eq!(reopened.params["actdaily"], saved.params["actdaily"]);
        assert_eq!(reopened.params["dailytask"], imported.params["dailytask"]);
        assert_eq!(fs::read_to_string(path).unwrap(), raw);
    }
    #[cfg(windows)]
    #[test]
    fn import_preserves_unknown_fields_and_explicit_readonly_without_source_changes() {
        let folder = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let params = json!({"date":{"times":2,"unknown":"private-extra"},"interstellar":{"dry_run":true},"future-task":{"password":"private-value"}});
        fs::write(source.path().join("task_params.json"), params.to_string()).unwrap();
        fs::write(
            source.path().join("gui_state.json"),
            json!({"checked":["heroexpedit","interstellar","labyrinth"],"username":"private-user"})
                .to_string(),
        )
        .unwrap();
        let snapshot = store.import_folder(None, source.path()).unwrap();
        assert_eq!(snapshot.params["interstellar"]["dry_run"], true);
        assert_eq!(snapshot.selected, vec!["interstellar", "labyrinth"]);
        let json = serde_json::to_string(&snapshot).unwrap();
        assert!(!json.contains("private-"));
        assert!(!json.contains("unknown"));
        let next = store
            .save_task(snapshot.revision.as_deref(), "date", json!({"times":3}))
            .unwrap();
        let raw = read(&store.path).unwrap().unwrap();
        let document = decode(Some(&raw)).unwrap();
        assert_eq!(document.params["date"]["unknown"], "private-extra");
        assert_eq!(document.params["future-task"]["password"], "private-value");
        assert_eq!(
            serde_json::from_slice::<Value>(
                &fs::read(source.path().join("task_params.json")).unwrap()
            )
            .unwrap(),
            params
        );
        assert_eq!(next.params["date"]["times"], 3);
    }
    #[cfg(windows)]
    #[test]
    fn invalid_imports_remain_visible_as_issues_and_do_not_become_defaults() {
        let folder = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let store = store(&folder);
        fs::write(
            source.path().join("task_params.json"),
            json!({"date":{"times":true}}).to_string(),
        )
        .unwrap();
        let snapshot = store.import_folder(None, source.path()).unwrap();
        assert_eq!(snapshot.params["date"]["times"], Value::Null);
        assert_eq!(snapshot.issues.len(), 1);
        let fixed = store
            .save_task(snapshot.revision.as_deref(), "date", json!({"times":1}))
            .unwrap();
        assert!(fixed.issues.is_empty());
        fs::write(&store.path, b"corrupt").unwrap();
        assert!(store.snapshot().is_err());
        assert_eq!(fs::read(&store.path).unwrap(), b"corrupt");
    }
    #[cfg(windows)]
    #[test]
    fn global_edit_preserves_single_account_override() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let mut value = care::defaults();
        value["dispatch"]["unlimited"] = json!(false);
        let state = store.save_care(None, Some(&"a".repeat(64)), value).unwrap();
        let mut global = care::defaults();
        global["concurrency"] = json!(6);
        let state = store
            .save_care(state.revision.as_deref(), None, global)
            .unwrap();
        assert_eq!(
            state.care["roles"]["a".repeat(64)]["dispatch"]["unlimited"],
            false
        );
        assert_eq!(state.care["concurrency"], 6);
    }
    #[cfg(windows)]
    #[test]
    fn preset_roundtrip_does_not_execute_and_preserves_independent_role_preferences() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let state = store.save_task(None, "date", json!({"times":2})).unwrap();
        let saved = store
            .save_preset(state.revision.as_deref(), "Fixture preset".into())
            .unwrap();
        let key = saved
            .presets
            .iter()
            .find(|(_, preset)| preset.name == "Fixture preset")
            .unwrap()
            .0
            .clone();
        let edited = store
            .save_task(saved.revision.as_deref(), "date", json!({"times":1}))
            .unwrap();
        let applied = store
            .apply_preset(edited.revision.as_deref(), &key)
            .unwrap();
        assert_eq!(applied.params["date"]["times"], 2);
        assert!(store
            .save_preset(applied.revision.as_deref(), "Fixture preset".into())
            .is_err());
        let removed = store
            .delete_preset(applied.revision.as_deref(), &key)
            .unwrap();
        assert!(!removed.presets.contains_key(&key));
        assert_eq!(removed.care, care::defaults());
    }
    #[cfg(windows)]
    #[test]
    fn imports_parameter_presets_and_old_target_name_without_id() {
        let folder = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let store = store(&folder);
        fs::write(source.path().join("task_params.json"),json!({"gemrealm":{"assassinate":true,"nemesis_name":"Fixture","nemesis_id":0},"dispatch":{"stop_on_coin":false}}).to_string()).unwrap();
        fs::write(
            source.path().join("task_param_presets.json"),
            json!({"Fixture":{"date":{"times":3}}}).to_string(),
        )
        .unwrap();
        let saved = store.import_folder(None, source.path()).unwrap();
        assert_eq!(saved.care["gem"]["target_name"], "Fixture");
        assert_eq!(saved.care["gem"]["target_rid"], 0);
        assert_eq!(saved.care["dispatch"]["diamond_refresh"], true);
        assert_eq!(saved.presets["parameters:Fixture"].params["date"]["times"],3);
        let original=fs::read(&store.path).unwrap();
        assert!(store.apply_preset(saved.revision.as_deref(), "parameters:Fixture").is_err());
        assert_eq!(fs::read(&store.path).unwrap(),original);
        let current=store.snapshot().unwrap();
        assert_eq!((current.revision,current.selected),(saved.revision,saved.selected));
    }
    #[cfg(windows)]
    #[test]
    fn preset121_imported_parameter_fields_merge_without_changing_active_task_or_daily_preset(){
        let folder=tempfile::tempdir().unwrap();let source=tempfile::tempdir().unwrap();let store=store(&folder);
        let params=json!({"date":{"times":2,"dry_run":true},"goldtouch":{"dry_run":true}});
        let original=json!({"Fixture":{"date":{"times":3,"dry_run":true,"opaque":{"flag":false,"zero":0}},
            "goldtouch":{"dry_run":true},"future-task":{"opaque":true}}});
        fs::write(source.path().join("task_params.json"),serde_json::to_vec(&params).unwrap()).unwrap();
        let old_bytes=serde_json::to_vec(&original).unwrap();
        fs::write(source.path().join("task_param_presets.json"),&old_bytes).unwrap();
        let initial=store.import_folder(None,source.path()).unwrap();
        let daily=store.save_preset(initial.revision.as_deref(),"Fixture".into()).unwrap();
        let daily_key=daily.presets.iter().find(|(k,v)|v.name=="Fixture"&&!k.starts_with(PARAMETER_PRESET_PREFIX)).unwrap().0.clone();
        let saved=store.save_parameter_preset(daily.revision.as_deref()," Fixture ","date",json!({"dry_run":false})).unwrap();
        let merged=store.save_parameter_preset(saved.revision.as_deref(),"Fixture","dispatch",json!({"max_orders":0})).unwrap();
        let reopened=Store::new(store.path.clone()).snapshot().unwrap();
        assert_eq!(merged.revision,reopened.revision);
        assert_eq!(reopened.selected,initial.selected);assert_eq!(reopened.params,initial.params);
        assert_eq!(reopened.presets["parameters:Fixture"].params["date"],json!({"times":3,"dry_run":false}));
        assert_eq!(reopened.presets["parameters:Fixture"].params["dispatch"]["max_orders"],0);
        assert!(reopened.presets.contains_key(&daily_key));
        let raw=read(&store.path).unwrap().unwrap();let doc=decode(Some(&raw)).unwrap();
        let mut expected=original["Fixture"].clone();
        expected["date"]["dry_run"]=json!(false);expected["dispatch"]=json!({"max_orders":0});
        assert_eq!(serde_json::to_value(&doc.presets["parameters:Fixture"].params).unwrap(),expected);
        assert_eq!(fs::read(source.path().join("task_param_presets.json")).unwrap(),old_bytes);
        assert!(store.delete_preset(daily.revision.as_deref(),"parameters:Fixture").is_err());
        let removed=store.delete_preset(merged.revision.as_deref(),"parameters:Fixture").unwrap();
        assert!(!removed.presets.contains_key("parameters:Fixture")&&removed.presets.contains_key(&daily_key));
        assert_eq!(removed.selected,initial.selected);assert_eq!(removed.params,initial.params);
    }
    #[cfg(windows)]
    #[test]
    fn preset121_invalid_scope_patch_stale_and_name_conflict_leave_exact_store_bytes(){
        let folder=tempfile::tempdir().unwrap();let store=store(&folder);
        let initial=store.save_parameter_preset(None,"One","date",json!({"times":2,"dry_run":false})).unwrap();
        let raw=fs::read(&store.path).unwrap();
        for (name,task,patch) in [("","date",json!({"times":2})),("bad\nname","date",json!({"times":2})),
            ("One","unknown",json!({"times":2})),("One","date",json!({"unknown":true})),
            ("One","date",json!({"times":false})),("One","date",json!({})),
            ("One","dispatch",json!({"want_ids":"bad-id"}))]{
            assert!(store.save_parameter_preset(initial.revision.as_deref(),name,task,patch).is_err());
        }
        assert!(store.save_parameter_preset(None,"One","date",json!({"times":1})).is_err());
        assert!(store.apply_preset(initial.revision.as_deref(),"parameters:One").is_err());
        assert_eq!(fs::read(&store.path).unwrap(),raw);
        let daily=store.save_preset(initial.revision.as_deref(),"One".into()).unwrap();
        assert!(store.save_preset(daily.revision.as_deref(),"One".into()).is_err());
        assert!(daily.presets.contains_key("parameters:One"));
    }
    #[cfg(windows)]
    #[test]
    fn preset121_reserved_legacy_daily_key_never_overwrites_the_parameter_namespace(){
        let folder=tempfile::tempdir().unwrap();let source=tempfile::tempdir().unwrap();let store=store(&folder);
        let saved=store.save_parameter_preset(None,"One","date",json!({"times":2})).unwrap();
        let raw=fs::read(&store.path).unwrap();
        fs::write(source.path().join("daily_presets.json"),br#"{"parameters:One":{"name":"Legacy Daily","tasks":["date"],"params":{}}}"#).unwrap();
        assert!(store.import_folder(saved.revision.as_deref(),source.path()).is_err());
        assert_eq!(fs::read(&store.path).unwrap(),raw);
        assert!(store.legacy_source().unwrap().is_none());
    }
    #[cfg(windows)]
    #[test]
    fn failed_caretaker_validation_and_lock_do_not_modify_saved_settings() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let snapshot = store.snapshot().unwrap();
        let saved = store
            .save_workspace(None, snapshot.workspace, snapshot.selected)
            .unwrap();
        let before = fs::read(&store.path).unwrap();
        let mut bad = care::defaults();
        bad["gem"]["assassinate"] = json!(true);
        assert!(store
            .save_care(saved.revision.as_deref(), None, bad)
            .is_err());
        assert_eq!(fs::read(&store.path).unwrap(), before);
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(store.path.with_extension("lock"))
            .unwrap();
        lock.lock_exclusive().unwrap();
        assert!(store
            .save_task(saved.revision.as_deref(), "date", json!({"times":1}))
            .is_err());
        assert_eq!(fs::read(&store.path).unwrap(), before);
    }
}

// Append to settings.rs after the reviewed economic settings additions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DonationParameterState {
    pub revision: Option<String>,
    pub do_donate: bool,
    pub coin_type_enabled: bool,
    pub claim: bool,
    pub dry_run: bool,
}

impl Store {
    pub fn donation_parameter_state(
        &self,
        expected: Option<&str>,
    ) -> Result<DonationParameterState> {
        let (snapshot, _source, economic) = self.execution_admission(expected)?.into_parts();
        let options = economic.donation(snapshot.revision.as_deref())?;
        Ok(DonationParameterState {
            revision: snapshot.revision,
            do_donate: options.requested_donation(),
            coin_type_enabled: options.types() == crate::economic_options::DonationTypes::CoinOnly,
            claim: options.claim(),
            dry_run: options.dry_run(),
        })
    }
}

#[cfg(test)]
#[path = "settings/donation_parameters_tests.rs"]
mod donation_parameters_tests;

#[cfg(all(test, windows))]
mod tower_paid_origin_tests {
    use super::*;

    #[test]
    fn local_tower_paid_requires_saved_switch_and_role_budget() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        assert!(store.save_task(None, "tower", json!({"allow_local_paid":true})).is_err());
        let workspace = store.create_local_workspace(None).unwrap();
        let funding = |saved: &Snapshot, role: &str| {
            store.execution_admission(saved.revision.as_deref()).unwrap().into_parts().2
                .first_tower_buy(saved.revision.as_deref(), role)
        };
        let mut budget = original_care();
        budget["spending"]["categories"]["tower"] = json!(20);
        let budget_saved = store.save_care(workspace.revision.as_deref(), None, budget.clone()).unwrap();
        assert!(funding(&budget_saved, &identity()).is_err());
        let allowed = store.save_task(
            budget_saved.revision.as_deref(), "tower", json!({"allow_local_paid":true,"max_buy":1}),
        ).unwrap();
        assert_eq!(funding(&allowed, &identity()).unwrap().1.categories["tower"], 20);

        budget["spending"]["categories"]["tower"] = json!(0);
        let denied = store.save_care(allowed.revision.as_deref(), Some(&identity()), budget).unwrap();
        assert!(funding(&denied, &identity()).is_err());
        let other = crate::spending::identity("other", "gjx", 8, "ns_300").unwrap();
        assert!(funding(&denied, &other).is_ok());
        assert!(!root.path().join("legacy/diamond_spending.sqlite3").exists());
    }

    #[test]
    fn local_tower_paid_cannot_be_granted_by_settings_restore_or_presets() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let saved = store.create_local_workspace(None).unwrap();
        let denied = store.save_task(
            saved.revision.as_deref(), "tower", json!({"allow_local_paid":false}),
        ).unwrap();
        let archive = BTreeMap::from([(
            "task_params.json".into(),
            serde_json::to_vec(&json!({"tower":{"allow_local_paid":true}})).unwrap(),
        )]);
        assert!(store.preview_backup_restore(denied.revision.as_deref(), &archive).is_err());
        let saved = store.save_parameter_preset(
            denied.revision.as_deref(), "Tower", "tower", json!({"allow_local_paid":true,"times":2}),
        ).unwrap();
        assert!(saved.presets.values().find(|row| row.name == "Tower").unwrap()
            .params["tower"].get("allow_local_paid").is_none());
        store.inject_external_change_for_test(saved.revision.as_deref(), |doc| {
            doc["presets"]["parameters:Tower"]["params"]["tower"]["allow_local_paid"] = json!(true);
            doc["presets"]["preset2"]["params"]["tower"] = json!({"allow_local_paid":true});
        }).unwrap();
        let saved = store.snapshot().unwrap();
        let applied = store.apply_parameter_preset_scope(
            saved.revision.as_deref(), "parameters:Tower", &["tower".into()],
        ).unwrap().settings;
        assert_eq!(applied.params["tower"]["times"], 2);
        assert_eq!(applied.params["tower"]["allow_local_paid"], false);
        let applied = store.apply_preset(applied.revision.as_deref(), "preset2").unwrap();
        assert_eq!(applied.params["tower"]["allow_local_paid"], false);

        let saved = store.save_task(applied.revision.as_deref(), "tower",
            json!({"allow_local_paid":true,"max_buy":0})).unwrap();
        store.inject_external_change_for_test(saved.revision.as_deref(), |doc| {
            doc["presets"]["parameters:Tower"]["params"]["tower"]["max_buy"] = json!(1);
            doc["presets"]["preset2"]["params"]["tower"]["max_buy"] = json!(1);
        }).unwrap();
        let saved = store.snapshot().unwrap();
        let from_parameter = store.apply_parameter_preset_scope(
            saved.revision.as_deref(), "parameters:Tower", &["tower".into()],
        ).unwrap().settings;
        assert_eq!(from_parameter.params["tower"]["max_buy"], 0);
        let from_daily = store.apply_preset(from_parameter.revision.as_deref(), "preset2").unwrap();
        assert_eq!(from_daily.params["tower"]["max_buy"], 0);
    }

    struct Fixture {
        source: tempfile::TempDir,
        _destination: tempfile::TempDir,
        store: Store,
        saved: Snapshot,
    }

    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }

    fn tower_row() -> Value {
        json!({
            "times":3,"max_buy":1,"daily_only":true,
            "sweep_to":0,"dry_run":false,"mode":"sweep"
        })
    }

    fn original_care() -> Value {
        let mut value = care::defaults();
        value["spending"]["day_limit"] = json!(721);
        value["spending"]["reserve"] = json!(111);
        value
    }

    impl Fixture {
        fn new(params: Option<Value>, original_care: Option<Value>) -> Self {
            let source = tempfile::tempdir().unwrap();
            let destination = tempfile::tempdir().unwrap();
            if let Some(params) = params {
                fs::write(
                    source.path().join("task_params.json"),
                    serde_json::to_vec(&params).unwrap(),
                )
                .unwrap();
            }
            if let Some(care) = original_care {
                fs::write(
                    source.path().join("unattended_settings.json"),
                    serde_json::to_vec(&care).unwrap(),
                )
                .unwrap();
            }
            fs::write(source.path().join("daily_presets.json"), b"{}").unwrap();
            let store = Store::new(destination.path().join("settings.protected"));
            let saved = store.import_folder(None, source.path()).unwrap();
            Self {
                source,
                _destination: destination,
                store,
                saved,
            }
        }

        fn explicit() -> Self {
            Self::new(Some(json!({"tower":tower_row()})), Some(original_care()))
        }

        fn economic(&self, saved: &Snapshot) -> EconomicAdmission {
            self.store
                .execution_admission(saved.revision.as_deref())
                .unwrap()
                .into_parts()
                .2
        }

        fn assert_refused(&self, saved: &Snapshot) {
            let protected = fs::read(&self.store.path).unwrap();
            let admission = self.economic(saved);
            assert!(admission
                .first_tower_buy(saved.revision.as_deref(), &identity())
                .is_err());
            assert_eq!(fs::read(&self.store.path).unwrap(), protected);
            assert!(!self.source.path().join("diamond_spending.sqlite3").exists());
        }
    }

    #[test]
    fn tower_paid_origin_unrelated_or_missing_rows_never_authorize_default_purchase() {
        for (params, care) in [
            (None, None),
            (
                Some(json!({"sign":{"dry_run":false}})),
                Some(original_care()),
            ),
            (None, Some(original_care())),
        ] {
            let fixture = Fixture::new(params, care);
            assert_eq!(fixture.saved.params["tower"]["max_buy"], 1);
            assert_eq!(fixture.saved.params["tower"]["dry_run"], false);
            fixture.assert_refused(&fixture.saved);
        }
    }

    #[test]
    fn tower_paid_origin_requires_a_valid_saved_row_before_defaulting_missing_fields() {
        for row in [json!({}), Value::Null, json!(false), json!([]), json!({"unknown":1})] {
            let fixture = Fixture::new(Some(json!({"tower":row})), Some(original_care()));
            fixture.assert_refused(&fixture.saved);
        }
    }

    #[test]
    fn tower_paid_origin_sparse_rows_keep_legacy_defaults_and_exact_category_budget() {
        let mut care = original_care();
        for key in ["stargod", "quickbattle"] {
            care["spending"]["categories"].as_object_mut().unwrap().remove(key);
        }
        let fixture = Fixture::new(Some(json!({"tower":{"mode":"sweep","sweep_to":0}})), Some(care));
        let first_buy = |saved: &Snapshot| {
            fixture.economic(saved).first_tower_buy(saved.revision.as_deref(), &identity())
        };
        let (options, policy) = first_buy(&fixture.saved).unwrap();
        assert_eq!(options.saved_values(), tower_row());
        assert_eq!(policy.categories["tower"], 20);
        assert_eq!(policy.day_limit, 721);
        assert_eq!(policy.reserve, 111);
        let materialized = fixture.store.save_task(
            fixture.saved.revision.as_deref(), "tower",
            json!({"times":3,"max_buy":1,"daily_only":true,"dry_run":false}),
        ).unwrap();
        assert_eq!(first_buy(&materialized).unwrap(), (options, policy));

        for key in [
            "times",
            "max_buy",
            "daily_only",
            "sweep_to",
            "dry_run",
            "mode",
        ] {
            let mut row = tower_row();
            row.as_object_mut().unwrap().remove(key);
            let fixture = Fixture::new(Some(json!({"tower":row})), Some(original_care()));
            let (options, _) = fixture.economic(&fixture.saved)
                .first_tower_buy(fixture.saved.revision.as_deref(), &identity()).unwrap();
            assert_eq!(options.saved_values(), tower_row(), "missing {key}");
        }
    }

    #[test]
    fn tower_paid_origin_missing_original_selected_policy_never_uses_care_defaults() {
        let mut missing_root = original_care();
        missing_root.as_object_mut().unwrap().remove("spending");
        let mut missing_role = original_care();
        let mut profile = original_care();
        profile.as_object_mut().unwrap().remove("roles");
        profile.as_object_mut().unwrap().remove("spending");
        missing_role["roles"][identity().as_str()] = profile;
        for care in [
            None,
            Some(missing_root),
            Some(missing_role),
        ] {
            let fixture = Fixture::new(Some(json!({"tower":{"mode":"sweep","sweep_to":0}})), care);
            fixture.assert_refused(&fixture.saved);
        }
        for key in ["tower", "day_limit", "reserve"] {
            let mut care = original_care();
            if key == "tower" {
                care["spending"]["categories"].as_object_mut().unwrap().remove(key);
            } else {
                care["spending"].as_object_mut().unwrap().remove(key);
            }
            assert!(explicit_tower_policy(&care, &identity()).is_err(), "missing {key}");
        }
    }

    #[test]
    fn tower_paid_origin_explicit_zero_or_read_only_modes_refuse_paid_admission() {
        for (key, value) in [
            ("times", json!(0)),
            ("max_buy", json!(0)),
            ("dry_run", json!(true)),
            ("mode", json!("challenge")),
        ] {
            let mut row = tower_row();
            row[key] = value;
            let fixture = Fixture::new(Some(json!({"tower":row})), Some(original_care()));
            fixture.assert_refused(&fixture.saved);
        }
    }

    #[test]
    fn tower_paid_origin_explicit_original_policy_and_role_override_are_selected_without_defaults()
    {
        let mut care = original_care();
        care["spending"]["categories"]["tower"] = json!(0);
        let global_policy = care["spending"].clone();
        let mut profile = care.clone();
        profile.as_object_mut().unwrap().remove("roles");
        profile["spending"]["categories"]["tower"] = json!(20);
        profile["spending"]["day_limit"] = json!(222);
        profile["spending"]["reserve"] = json!(42);
        let role_policy = profile["spending"].clone();
        care["roles"][identity().as_str()] = profile;
        let fixture = Fixture::new(Some(json!({"tower":tower_row()})), Some(care));
        let params = fs::read(fixture.source.path().join("task_params.json")).unwrap();
        let original = fs::read(fixture.source.path().join("unattended_settings.json")).unwrap();
        let admission = fixture.economic(&fixture.saved);
        let (options, policy) = admission
            .first_tower_buy(fixture.saved.revision.as_deref(), &identity())
            .unwrap();
        assert_eq!(options.saved_values(), tower_row());
        assert_eq!(serde_json::to_value(policy).unwrap(), role_policy);
        let other = crate::spending::identity("other", "gjx", 8, "ns_300").unwrap();
        let (_, policy) = admission
            .first_tower_buy(fixture.saved.revision.as_deref(), &other)
            .unwrap();
        assert_eq!(serde_json::to_value(policy).unwrap(), global_policy);
        assert_eq!(
            fs::read(fixture.source.path().join("task_params.json")).unwrap(),
            params
        );
        assert_eq!(
            fs::read(fixture.source.path().join("unattended_settings.json")).unwrap(),
            original
        );
    }

    #[test]
    fn tower_paid_origin_protected_only_edits_cannot_create_or_change_permission() {
        for edit in [
            "new-row",
            "enable-zero",
            "different-row",
            "different-policy",
            "new-policy",
            "missing-saved-row",
            "missing-saved-policy",
        ] {
            let mut row = tower_row();
            if edit == "enable-zero" {
                row["max_buy"] = json!(0);
            }
            let params = if edit == "new-row" {
                json!({"sign":{}})
            } else {
                json!({"tower":row})
            };
            let mut care = original_care();
            if edit == "new-policy" {
                care.as_object_mut().unwrap().remove("spending");
            }
            let fixture = Fixture::new(Some(params), Some(care));
            let saved = fixture
                .store
                .update(fixture.saved.revision.as_deref(), |document| {
                    match edit {
                        "new-row" | "enable-zero" => {
                            document.params.insert("tower".into(), tower_row());
                        }
                        "different-row" => {
                            document.params.get_mut("tower").unwrap()["sweep_to"] = json!(1);
                        }
                        "different-policy" => {
                            document.care["spending"]["reserve"] = json!(112);
                        }
                        "new-policy" => {
                            document.care["spending"] = original_care()["spending"].clone();
                        }
                        "missing-saved-row" => {
                            document.params.remove("tower");
                        }
                        "missing-saved-policy" => {
                            document.care.as_object_mut().unwrap().remove("spending");
                        }
                        _ => unreachable!(),
                    }
                    Ok(())
                })
                .unwrap();
            fixture.assert_refused(&saved);
        }
    }

    #[test]
    fn tower_paid_origin_source_content_or_bytes_drift_after_admission_refuses() {
        for name in ["task_params.json", "unattended_settings.json"] {
            for change in ["content", "bytes", "missing"] {
                let fixture = Fixture::explicit();
                let admission = fixture.economic(&fixture.saved);
                assert!(admission
                    .first_tower_buy(fixture.saved.revision.as_deref(), &identity(),)
                    .is_ok());
                let protected = fs::read(&fixture.store.path).unwrap();
                let path = fixture.source.path().join(name);
                let mut original = fs::read(&path).unwrap();
                match change {
                    "bytes" => {
                        original.extend_from_slice(b"\n");
                        fs::write(&path, original).unwrap();
                    }
                    "content" => {
                        fs::write(&path, b"{}").unwrap();
                    }
                    "missing" => {
                        fs::remove_file(&path).unwrap();
                    }
                    _ => unreachable!(),
                }
                assert!(admission
                    .first_tower_buy(fixture.saved.revision.as_deref(), &identity(),)
                    .is_err());
                assert_eq!(fs::read(&fixture.store.path).unwrap(), protected);
                assert!(!fixture
                    .source
                    .path()
                    .join("diamond_spending.sqlite3")
                    .exists());
            }
        }
    }

    #[test]
    fn tower_paid_origin_missing_archive_or_changed_or_oversized_source_is_refused() {
        for failure in [
            "missing-params-archive",
            "missing-care-archive",
            "changed-archive",
            "changed-source",
            "oversized-source",
            "nonfile-source",
        ] {
            let fixture = Fixture::explicit();
            let mut saved = fixture.saved.revision.clone();
            if failure.ends_with("archive") {
                let changed = fixture
                    .store
                    .update(saved.as_deref(), |document| {
                        match failure {
                            "missing-params-archive" => {
                                document.archive.remove("task_params.json");
                            }
                            "missing-care-archive" => {
                                document.archive.remove("unattended_settings.json");
                            }
                            "changed-archive" => {
                                document.archive.get_mut("task_params.json").unwrap()["tower"]
                                    ["max_buy"] = json!(0);
                            }
                            _ => unreachable!(),
                        }
                        Ok(())
                    })
                    .unwrap();
                saved = changed.revision;
            } else {
                let path = fixture.source.path().join("task_params.json");
                match failure {
                    "changed-source" => {
                        fs::write(&path, b"{}").unwrap();
                    }
                    "oversized-source" => {
                        fs::write(&path, vec![b' '; MAX_BYTES + 1]).unwrap();
                    }
                    "nonfile-source" => {
                        fs::remove_file(&path).unwrap();
                        fs::create_dir(&path).unwrap();
                    }
                    _ => unreachable!(),
                }
            }
            let (_, _, admission) = fixture
                .store
                .execution_admission(saved.as_deref())
                .unwrap()
                .into_parts();
            assert!(admission
                .first_tower_buy(saved.as_deref(), &identity())
                .is_err());
            assert!(!fixture
                .source
                .path()
                .join("diamond_spending.sqlite3")
                .exists());
        }
    }
}

#[path = "settings/dispatch_settings.rs"]
pub(crate) mod dispatch_plan;

pub(crate) mod quickbattle;

#[path = "pass_settings.rs"]
pub(crate) mod battlepass;
#[path="settings/festivalclaim_settings.rs"]
pub(crate) mod festivalclaim;

#[path = "settings/stargod_paths.rs"]
pub(crate) mod stargod_paths;

#[path="settings/guildsecret_settings.rs"]
pub(crate) mod guildsecret;

pub(crate) use source_files::{GuildsecretCrossOrigin,GuildsecretCrossLock};
#[path="settings/interstellar_settings.rs"]pub(crate) mod interstellar;
#[path="settings/interstellar_legacy.rs"]pub(crate) mod interstellar_legacy;
pub(crate) use source_files::{InterstellarCrossOrigin,InterstellarCrossLock};

#[path="settings/crossarena_settings.rs"]pub(crate) mod crossarena;

#[path="settings/labyrinth_settings.rs"]pub(crate) mod labyrinth;
#[path="settings/labyrinth_legacy.rs"]pub(crate) mod labyrinth_legacy;
#[path="settings/labyrinth_exploration.rs"]pub(crate) mod labyrinth_exploration;
#[path="settings/crossladder_settings.rs"]pub(crate) mod crossladder;

#[path="settings/trial_training_settings.rs"]pub(crate) mod trial_training;

#[path="settings/stargod_draw_settings.rs"]pub(crate) mod stargod_draw;
#[path="settings/shop_purchase_settings.rs"]pub(crate) mod shop_purchase;

#[path="settings/arena_team_settings.rs"]pub(crate) mod arena_team;
#[path="settings/practise_primus_settings.rs"]pub(crate) mod practise_primus;

#[path="settings/gemrealm_settings.rs"]pub(crate) mod gemrealm;
#[path="settings/gemrealm_legacy.rs"]pub(crate) mod gemrealm_legacy;
#[path="settings/elitematch_settings.rs"]pub(crate) mod elitematch;

#[path="settings/home_progression_settings.rs"]pub(crate) mod home_progression;
#[path="settings/cycle_groups_settings.rs"]pub(crate) mod cycle_groups;
#[path="settings/additional_play_settings.rs"]pub(crate) mod additional_play;

#[path="settings/guild_modes_settings.rs"]pub(crate) mod guild_modes;
