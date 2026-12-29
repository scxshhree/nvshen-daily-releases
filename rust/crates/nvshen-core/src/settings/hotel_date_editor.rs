//! The offline editor only accepts original catalog IDs and counts, never paths.
use super::*;
use crate::free_rewards::hotel_date::rules::Plan;
use std::{collections::BTreeSet, sync::OnceLock};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    id: String,
    plot: u32,
    dia: u32,
    steps: usize,
    path: Vec<u32>,
    label: String,
    choices: Vec<String>,
    #[serde(rename = "default")]
    default_enabled: bool,
}

impl Definition {
    fn saved(&self, times: u8) -> Value {
        json!({"id":self.id,"plot":self.plot,"dia":self.dia,"path":self.path,"label":self.label,"times":times})
    }
}

struct CatalogRow {
    def: Definition,
    accepts_default_path: bool,
}

fn catalog() -> Result<&'static [CatalogRow]> {
    static CATALOG: OnceLock<Result<Vec<CatalogRow>>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let source: Vec<Definition> = serde_json::from_str(include_str!("hotel_date_tiers.json"))
            .map_err(|_| "原酒店約會档位表无效")?;
        let mut ids = HashSet::new();
        let mut rows = Vec::new();
        for def in source {
            if !ids.insert(def.id.clone()) || def.id != format!("{}_{}", def.plot, def.dia)
                || def.steps != def.path.len() || def.label.is_empty() || def.choices.is_empty()
            {
                return Err("原酒店約會档位表无效".into());
            }
            Plan::parse(Some(&json!({"tiers":[def.saved(1)]})))?;
            let default = Plan::parse(Some(&json!({"plot":def.plot,"times":1})))?;
            let accepts_default_path = default.tiers.first().is_some_and(|tier| tier.path == def.path);
            rows.push(CatalogRow { def, accepts_default_path });
        }
        if rows.len() != 6 {
            return Err("原酒店約會档位不完整".into());
        }
        Ok(rows)
    }).as_deref().map_err(Clone::clone)
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum Mode { Single, Tiers }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EditorChoice {
    id: &'static str,
    plot: u32,
    diamonds: u32,
    steps: usize,
    choices: &'static [String],
    default_enabled: bool,
    enabled: bool,
    times: u8,
    locked: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotelDateEditorState {
    revision: Option<String>,
    mode: Mode,
    choices: Vec<EditorChoice>,
    retained_rows: usize,
    retained_runs: u32,
    retained_diamonds: u32,
    daily_limit: u8,
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub enum DateTierEdit {
    Single,
    Tiers { choices: Vec<DateTierSelection> },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DateTierSelection {
    id: String,
    enabled: bool,
    times: u8,
}

fn enabled(row: &Value) -> bool {
    row.get("enabled").and_then(Value::as_bool).unwrap_or(true)
}

fn times(row: &Value) -> u8 {
    row.get("times").and_then(Value::as_u64).unwrap_or(0) as u8
}

enum Slot {
    Empty,
    Editable(usize),
    Locked,
}

fn slot(rows: &[Value], cat: &CatalogRow) -> Slot {
    let def = &cat.def;
    let mut candidates = rows.iter().enumerate()
        .filter(|(_, row)| row.get("id").and_then(Value::as_str) == Some(def.id.as_str()));
    let Some((at, row)) = candidates.next() else {
        return Slot::Empty;
    };
    if candidates.next().is_some() || row.get("plot").and_then(Value::as_u64) != Some(u64::from(def.plot)) {
        return Slot::Locked;
    }
    let matches = match row.get("path") {
        None | Some(Value::Null) => cat.accepts_default_path,
        Some(path) => *path == json!(def.path),
    };
    if matches { Slot::Editable(at) } else { Slot::Locked }
}

fn inspect(row: Option<&Value>, revision: Option<String>) -> Result<HotelDateEditorState> {
    let plan = Plan::parse(row)?;
    let saved = row.and_then(|row| row.get("tiers")).and_then(Value::as_array);
    let rows = saved.map_or(&[][..], Vec::as_slice);
    let mut owned = BTreeSet::new();
    let choices = catalog()?.iter().map(|cat| {
        let def = &cat.def;
        let (enabled, times, locked) = match slot(rows, cat) {
            Slot::Editable(at) => {
                owned.insert(at);
                (enabled(&rows[at]), times(&rows[at]), false)
            }
            Slot::Empty => (false, 5, false),
            Slot::Locked => (false, 5, true),
        };
        EditorChoice {
            id: &def.id, plot: def.plot, diamonds: def.dia, steps: def.steps,
            choices: &def.choices, default_enabled: def.default_enabled, enabled, times, locked,
        }
    }).collect();
    let mut retained_runs = 0;
    let mut retained_diamonds = 0;
    if saved.is_some() {
        let mut active = plan.tiers.iter();
        for (at, row) in rows.iter().enumerate() {
            if enabled(row) && times(row) > 0 {
                let tier = active.next().ok_or("原保存档位与执行配置不一致")?;
                if !owned.contains(&at) {
                    retained_runs += u32::from(tier.times);
                    retained_diamonds += u32::from(tier.times) * tier.diamonds;
                }
            }
        }
    }
    Ok(HotelDateEditorState {
        revision, mode: if saved.is_some() { Mode::Tiers } else { Mode::Single },
        choices, retained_rows: rows.len() - owned.len(), retained_runs, retained_diamonds,
        daily_limit: 5,
    })
}

impl Store {
    pub fn hotel_date_editor_state(&self, revision: Option<&str>) -> Result<HotelDateEditorState> {
        let raw = read(&self.path)?;
        if raw.as_deref().map(|bytes| digest(bytes)).as_deref() != revision {
            return Err("酒店約會设置已变化，请重新读取".into());
        }
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        let state = inspect(document.params.get("date"), revision.map(str::to_owned))?;
        if read(&self.path)?.as_deref().map(|bytes| digest(bytes)).as_deref() != revision {
            return Err("酒店約會设置已变化，请重新读取".into());
        }
        Ok(state)
    }

    pub fn save_hotel_date_tier_settings(&self, revision: Option<&str>, edit: DateTierEdit) -> Result<Snapshot> {
        self.update_if_changed(revision, |document| {
            let original = document.params.get("date");
            Plan::parse(original)?;
            let mut row = original.cloned().unwrap_or_else(|| json!({}));
            let changed = row.as_object_mut().ok_or("原酒店約會设置不是对象")?;
            match edit {
                DateTierEdit::Single => {
                    if !changed.get("tiers").is_some_and(Value::is_array) {
                        return Ok(false);
                    }
                    changed.remove("tiers");
                }
                DateTierEdit::Tiers { choices } => {
                    let catalog = catalog()?;
                    let mut desired = BTreeMap::new();
                    if choices.len() > catalog.len() {
                        return Err("酒店約會档位列表无效".into());
                    }
                    for choice in choices {
                        if choice.times > 10 || !catalog.iter().any(|cat| cat.def.id == choice.id)
                            || desired.insert(choice.id, (choice.enabled, choice.times)).is_some()
                        {
                            return Err("酒店約會档位或次数无效".into());
                        }
                    }
                    let mut rows = changed.get("tiers").and_then(Value::as_array).cloned().unwrap_or_default();
                    // Work against the saved list so a new tier cannot change another slot's identity.
                    let slots: Vec<_> = catalog.iter().map(|cat| slot(&rows, cat)).collect();
                    for (cat, slot) in catalog.iter().zip(slots) {
                        let Some((on, count)) = desired.get(&cat.def.id).copied() else { continue };
                        match slot {
                            Slot::Editable(at) => {
                                let saved = &mut rows[at];
                                if enabled(saved) != on { saved["enabled"] = json!(on); }
                                if times(saved) != count { saved["times"] = json!(count); }
                            }
                            Slot::Empty if on => rows.push(cat.def.saved(count)),
                            Slot::Empty => (),
                            Slot::Locked => return Err("该酒店約會档位与保留的旧档冲突，未保存".into()),
                        }
                    }
                    changed.insert("tiers".into(), Value::Array(rows));
                }
            }
            if original == Some(&row) {
                return Ok(false);
            }
            Plan::parse(Some(&row))?;
            document.params.insert("date".into(), row);
            Ok(true)
        }, || Ok(()))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn edit(value: Value) -> DateTierEdit {
        serde_json::from_value(value).unwrap()
    }

    fn read_date(store: &Store) -> Value {
        let raw = read(&store.path).unwrap().unwrap();
        decode(Some(&raw)).unwrap().params.remove("date").unwrap()
    }

    #[test]
    fn date125_explicit_empty_does_not_resume_single_or_activate_defaults() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("settings.protected");
        let store = Store::new(path.clone());
        let initial = store.save_task(None, "date", json!({"times":2,"plot":103})).unwrap();
        let bytes = fs::read(&path).unwrap();
        let state = store.hotel_date_editor_state(initial.revision.as_deref()).unwrap();
        assert!(matches!(state.mode, Mode::Single));
        assert!(state.choices.iter().all(|choice| !choice.enabled));
        assert_eq!(state.choices.iter().filter(|choice| choice.default_enabled)
            .map(|choice| choice.id).collect::<Vec<_>>(), ["103_200", "101_100"]);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let empty = store.save_hotel_date_tier_settings(initial.revision.as_deref(),
            edit(json!({"mode":"tiers","choices":[]}))).unwrap();
        let stored = read_date(&store);
        assert_eq!(stored["tiers"], json!([]));
        assert!(Plan::parse(Some(&stored)).unwrap().tiers.is_empty());
        let repeated = store.save_hotel_date_tier_settings(empty.revision.as_deref(),
            edit(json!({"mode":"tiers","choices":[]}))).unwrap();
        assert_eq!(repeated.revision, empty.revision);
        let single = store.save_hotel_date_tier_settings(empty.revision.as_deref(), DateTierEdit::Single).unwrap();
        let plan = Plan::parse(Some(&read_date(&store))).unwrap();
        assert_eq!(plan.tiers[0].times, 2);
        assert_eq!(plan.tiers[0].plot, 103);
        assert_eq!(single.selected, initial.selected);
    }

    #[test]
    fn date125_preserves_order_custom_paths_and_unknown_values() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path().join("settings.protected"));
        let definitions = catalog().unwrap();
        let mut custom = definitions[2].def.saved(2);
        custom["id"] = json!("old-custom");
        custom["future"] = json!(false);
        let repeated = definitions[1].def.saved(1);
        let mut known = definitions[0].def.saved(3);
        known["future"] = Value::Null;
        let seed = store.update(None, |doc| {
            doc.params.get_mut("date").unwrap()["tiers"] = json!([custom, repeated, known, repeated]);
            doc.params.get_mut("date").unwrap()["legacy"] = json!({"opaque":0});
            Ok(())
        }).unwrap();
        let before = read_date(&store);
        let state = store.hotel_date_editor_state(seed.revision.as_deref()).unwrap();
        assert_eq!((state.retained_rows, state.retained_runs, state.retained_diamonds), (3, 4, 600));
        assert!(state.choices[1].locked);
        let bytes = fs::read(&store.path).unwrap();
        assert!(store.save_hotel_date_tier_settings(seed.revision.as_deref(),
            edit(json!({"mode":"tiers","choices":[{"id":"104_200","enabled":true,"times":1}]}))).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), bytes);
        let next = store.save_hotel_date_tier_settings(seed.revision.as_deref(),
            edit(json!({"mode":"tiers","choices":[
                {"id":"103_200","enabled":false,"times":2},
                {"id":"103_100","enabled":true,"times":0}
            ]}))).unwrap();
        let after = read_date(&store);
        for i in [0, 1, 3] { assert_eq!(after["tiers"][i], before["tiers"][i]); }
        assert_eq!(after["legacy"], before["legacy"]);
        assert_eq!(after["tiers"][2]["future"], Value::Null);
        assert_eq!(after["tiers"][2]["path"], before["tiers"][2]["path"]);
        assert_eq!(after["tiers"][2]["enabled"], false);
        assert_eq!(after["tiers"][4]["times"], 0);
        assert_eq!(Plan::parse(Some(&after)).unwrap().tiers.len(), 3);
        assert!(store.hotel_date_editor_state(seed.revision.as_deref()).is_err());
        let frozen = fs::read(&store.path).unwrap();
        for choices in [
            json!([{"id":"not-in-catalog","enabled":true,"times":1}]),
            json!([{"id":"103_100","enabled":true,"times":11}]),
            json!([{"id":"103_100","enabled":true,"times":1},{"id":"103_100","enabled":true,"times":1}]),
        ] {
            assert!(store.save_hotel_date_tier_settings(next.revision.as_deref(),
                edit(json!({"mode":"tiers","choices":choices}))).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), frozen);
        }
        assert!(serde_json::from_value::<DateTierEdit>(json!({"mode":"tiers",
            "choices":[{"id":"103_100","enabled":true,"times":1,"path":[1]}]})).is_err());
        assert!(store.save_hotel_date_tier_settings(seed.revision.as_deref(), DateTierEdit::Single).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), frozen);
    }

    #[test]
    #[ignore = "compares actual original PyQt date dialog and tier table in isolation"]
    fn date125_matches_actual_original_catalog_and_saved_rows() {
        let reference = PathBuf::from(std::env::var_os("NVSHEN_DATE125_REFERENCE").unwrap());
        let expected: Value = serde_json::from_slice(&fs::read(reference.join("expected.json")).unwrap()).unwrap();
        let bundled: Value = serde_json::from_str(include_str!("hotel_date_tiers.json")).unwrap();
        assert_eq!(bundled, expected["catalog"]);
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path().join("settings.protected"));
        let initial = store.import_folder(None, &reference.join("legacy")).unwrap();
        let before = read_date(&store);
        let saved = store.save_hotel_date_tier_settings(initial.revision.as_deref(),
            edit(expected["edit"].clone())).unwrap();
        let row = read_date(&store);
        assert_eq!(row["tiers"], expected["values"]["tiers"]);
        for field in ["partner","skip","dry_run","times","plot","prefer_plot"] {
            assert_eq!(row.get(field), before.get(field), "{field}");
        }
        let source = reference.join("legacy").canonicalize().unwrap();
        let original = super::super::hotel_date::Original::capture(&store, saved.revision.as_deref(), Some(&source)).unwrap();
        let plan = original.plan();
        assert_eq!(plan.tiers.len(), 2);
        assert_eq!(plan.tiers.iter().map(|tier| (tier.times,tier.diamonds)).collect::<Vec<_>>(), [(3,200),(2,100)]);
        original.recheck().unwrap();
    }
}
