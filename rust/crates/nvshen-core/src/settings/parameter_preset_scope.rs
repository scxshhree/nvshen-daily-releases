//! Task-filter presets share the single-task editor's write boundaries.
use super::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParameterPresetScope {
    pub settings: Snapshot,
    pub changed_tasks: usize,
}

pub(super) fn retired_parameter(task: &str, name: &str) -> bool {
    task == "guildrace" || (task == "guildboss" && name == "race_sweep")
}

pub(super) fn preset_key(name: &str) -> Result<(&str, String)> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control)
        || PARAMETER_PRESET_PREFIX.len() + name.len() > 256
    {
        return Err("参数预设名称无效".into());
    }
    Ok((name, format!("{PARAMETER_PRESET_PREFIX}{name}")))
}

pub(super) fn merge(
    document: &mut Document,
    name: &str,
    key: &str,
    task: &str,
    patch: &Map<String, Value>,
) -> Result<bool> {
    if patch.keys().all(|name| retired_parameter(task, name)) {
        return Ok(false);
    }
    let mut patch = patch.clone();
    patch.retain(|name, _| !retired_parameter(task, name));
    let preset = document.presets.entry(key.into()).or_insert_with(|| Preset {
        name: name.into(),
        tasks: Vec::new(),
        params: BTreeMap::new(),
        dispatch_origin: None,
    });
    if preset.name != name {
        return Err("参数预设名称与原记录不一致，未保存".into());
    }
    let row = preset.params.entry(task.into()).or_insert_with(|| json!({}))
        .as_object_mut().ok_or("原预设中的任务参数不是对象，未覆盖")?;
    if task == "guildboss" {
        patch.remove(guildboss::LOCAL_PAID);
    }
    if task == "tower" {
        tower_free::strip_preset_authority(&mut patch, document.local_workspace.is_some());
    }
    let values_changed = patch.iter().any(|(name, value)| row.get(name) != Some(value));
    if values_changed {
        row.extend(patch);
    }
    let task_added = !preset.tasks.iter().any(|key| key == task);
    if task_added {
        preset.tasks.push(task.into());
    }
    Ok(values_changed || task_added)
}

fn scope(tasks: &[String]) -> Result<Vec<(&str, &'static [Value])>> {
    let catalog = crate::tasks().map_err(|_| storage_error())?;
    let known: HashSet<_> = catalog.iter().map(|task| task.key.as_str()).collect();
    let mut seen = HashSet::new();
    if tasks.is_empty() || tasks.len() > known.len()
        || tasks.iter().any(|key| !known.contains(key.as_str()) || !seen.insert(key))
    {
        return Err("任务筛选范围无效，请重新选择".into());
    }
    let specs = contract();
    let rows = tasks.iter().filter_map(|key| {
        if key == "guildrace" {
            return None;
        }
        let fields = specs["params"].get(key)?["fields"].as_array()?;
        (!fields.is_empty()).then_some((key.as_str(), fields.as_slice()))
    }).collect::<Vec<_>>();
    if rows.is_empty() {
        return Err("当前筛选没有可配置任务".into());
    }
    Ok(rows)
}

fn current_row(document: &Document, task: &str, fields: &[Value]) -> Result<Map<String, Value>> {
    let saved = document.params.get(task);
    let helper = if task == "helper" {
        Some(crate::helper::Options::parse(saved)?.editable())
    } else {
        None
    };
    let row = helper.as_ref().or(saved)
        .map(|v| v.as_object().ok_or("旧任务参数不是对象，未修改任何任务"))
        .transpose()?;
    Ok(fields.iter().filter_map(|field| {
        let name = field["name"].as_str().unwrap();
        if retired_parameter(task, name) {
            return None;
        }
        let value = row.and_then(|r| r.get(name)).unwrap_or(&field["default"]);
        Some((name.into(), value.clone()))
    }).collect())
}

impl Store {
    pub fn reset_task_parameter_defaults(
        &self, revision: Option<&str>,
    ) -> Result<ParameterPresetScope> {
        let mut changed_tasks = 0;
        let settings = self.update_if_changed(revision, |document| {
            let mut edits = Vec::new();
            let local_defaults = document.legacy_source.is_none() || document.local_workspace.is_some();
            for (task, spec) in contract()["params"].as_object().unwrap() {
                let fields = spec["fields"].as_array().unwrap();
                if fields.is_empty() || task == "guildrace" {
                    continue;
                }
                let current = current_row(document, task, fields)?;
                let patch = Value::Object(fields.iter().filter_map(|field| {
                    let name = field["name"].as_str().unwrap();
                    if retired_parameter(task, name) {
                        return None;
                    }
                    let value = match (local_defaults, task.as_str(), name) {
                        (true, "battlepass", "unlock_profitable") | (true, "fastcombat", "buy_50") => Value::Bool(false),
                        (true, "labyrinth", "mora_bet") => json!(0),
                        _ => field["default"].clone(),
                    };
                    (current.get(name) != Some(&value)).then(|| (name.into(), value))
                }).collect());
                let (_, row) = task_patch(task, &patch).map_err(|error| format!("{task}：{error}"))?;
                if !row.is_empty() {
                    edits.push((task, fields, row.clone()));
                }
            }
            for (task, fields, patch) in &edits {
                Self::edit_task_values(document, task, fields, patch)
                    .map_err(|error| format!("{task}：{error}"))?;
                if task.as_str() == "battlepass" {
                    battlepass::record_workspace_activation(document, patch);
                }
            }
            for (task, _, _) in &edits {
                Self::validate_edited_task(document, task).map_err(|error| format!("{task}：{error}"))?;
            }
            changed_tasks = edits.len();
            Ok(changed_tasks > 0)
        }, || Ok(()))?;
        Ok(ParameterPresetScope { settings, changed_tasks })
    }

    pub fn save_parameter_preset_scope(
        &self, revision: Option<&str>, name: &str, tasks: &[String],
    ) -> Result<ParameterPresetScope> {
        let (name, key) = preset_key(name)?;
        let scope = scope(tasks)?;
        let mut changed_tasks = 0;
        let settings = self.update_if_changed(revision, |document| {
            for (task, fields) in scope {
                let patch = Value::Object(current_row(document, task, fields)?);
                let (_, row) = task_patch(task, &patch).map_err(|error| format!("{task}：{error}"))?;
                if merge(document, name, &key, task, row)? {
                    changed_tasks += 1;
                }
            }
            Ok(changed_tasks > 0)
        }, || Ok(()))?;
        Ok(ParameterPresetScope { settings, changed_tasks })
    }

    pub fn apply_parameter_preset_scope(
        &self, revision: Option<&str>, key: &str, tasks: &[String],
    ) -> Result<ParameterPresetScope> {
        let suffix = key.strip_prefix(PARAMETER_PRESET_PREFIX).ok_or("只能套用参数预设")?;
        let (name, canonical_key) = preset_key(suffix)?;
        if canonical_key != key {
            return Err("参数预设编号无效，请重新选择".into());
        }
        let scope = scope(tasks)?;
        let mut changed_tasks = 0;
        let settings = self.update_if_changed(revision, |document| {
            let preset = document.presets.get(key).ok_or("参数预设不存在，请重新选择")?;
            if preset.name != name {
                return Err("参数预设名称与原记录不一致，未套用".into());
            }
            let mut edits = Vec::new();
            for (task, fields) in scope {
                let Some(saved) = preset.params.get(task) else { continue };
                let row = saved.as_object().ok_or("原预设任务参数不是对象，未修改任何任务")?;
                let mut patch: Map<String, Value> = fields.iter().filter_map(|field| {
                    let name = field["name"].as_str().unwrap();
                    if retired_parameter(task, name) || (task == "guildboss" && name == guildboss::LOCAL_PAID) {
                        return None;
                    }
                    row.get(name).or_else(|| (task == "giftcode" && name == "read_directory_codes")
                        .then_some(&field["default"])).map(|value| (name.into(), value.clone()))
                }).collect();
                if task == "tower" {
                    tower_free::strip_preset_authority(&mut patch, document.local_workspace.is_some());
                }
                let patch = Value::Object(patch);
                let (_, row) = task_patch(task, &patch).map_err(|error| format!("{task}：{error}"))?;
                if row.is_empty() {
                    continue;
                }
                let current = current_row(document, task, fields)?;
                let changed: Map<_, _> = row.iter().filter(|(key, value)| current.get(*key) != Some(*value))
                    .map(|(key, value)| (key.clone(), value.clone())).collect();
                if !changed.is_empty() {
                    edits.push((task, fields, changed));
                }
            }
            for (task, fields, patch) in &edits {
                Self::edit_task_values(document, task, fields, patch)
                    .map_err(|error| format!("{task}：{error}"))?;
                if *task == "battlepass" && document.local_workspace.is_some()
                    && (patch.contains_key("unlock_profitable") || patch.contains_key("max_unlock_cost"))
                {
                    if let Some(row) = document.params.get_mut(*task).and_then(Value::as_object_mut) {
                        row.remove(battlepass::WORKSPACE_UNLOCK_CAP);
                    }
                }
            }
            for (task, _, _) in &edits {
                Self::validate_edited_task(document, task).map_err(|error| format!("{task}：{error}"))?;
            }
            changed_tasks = edits.len();
            Ok(changed_tasks > 0)
        }, || Ok(()))?;
        Ok(ParameterPresetScope { settings, changed_tasks })
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn raw(store: &Store) -> Document {
        let bytes = read(&store.path).unwrap().unwrap();
        decode(Some(&bytes)).unwrap()
    }

    fn keys(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).into()).collect()
    }

    fn imported(root: &Path) -> (Store, Snapshot) {
        let source = root.join("legacy");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"), br#"{
            "date":{"times":5,"opaque":null},"resources":{"show_zero":false},
            "dispatch":{"max_orders":2,"only_diamond":true,"opaque":{"flag":false}}
        }"#).unwrap();
        fs::write(source.join("task_param_presets.json"), br#"{
            "Shared":{"date":{"times":2,"opaque":1},"resources":{"show_zero":true},
                "dispatch":{"max_orders":3,"only_diamond":false}},
            "Invalid":{"date":{"times":true},"dispatch":{"max_orders":4}}
        }"#).unwrap();
        fs::write(source.join("gui_state.json"), br#"{"checked":["bag"]}"#).unwrap();
        let store = Store::new(root.join("settings.protected"));
        let baseline = store.import_folder(None, &source).unwrap();
        (store, baseline)
    }

    #[test]
    fn reset_task_parameter_defaults_restores_edited_fields_and_keeps_original_records() {
        let temp = tempfile::tempdir().unwrap();
        let (store, baseline) = imported(temp.path());
        let edited = store.save_task(baseline.revision.as_deref(), "date", json!({"times":2})).unwrap();
        let edited = store.save_task(edited.revision.as_deref(), "resources", json!({"show_zero":true})).unwrap();
        let before = raw(&store);
        let reset = store.reset_task_parameter_defaults(edited.revision.as_deref()).unwrap();
        let after = raw(&store);
        let defaults = view(default_document(), None).unwrap();
        for task in ["date", "resources", "dispatch"] {
            assert_eq!(reset.settings.params[task], defaults.params[task]);
        }
        assert_eq!(reset.changed_tasks, 3);
        assert_eq!(after.params["date"]["opaque"], before.params["date"]["opaque"]);
        assert_eq!(after.params["dispatch"]["only_diamond"], before.params["dispatch"]["only_diamond"]);
        assert_eq!(after.params["dispatch"]["opaque"], before.params["dispatch"]["opaque"]);
        assert_eq!(after.archive, before.archive);
        assert_eq!(after.care, before.care);
        assert_eq!(after.selected, before.selected);
        assert_eq!(after.workspace, before.workspace);
        assert_eq!(
            serde_json::to_value(&after.presets).unwrap(),
            serde_json::to_value(&before.presets).unwrap(),
        );
        dispatch_saved_edits::verify(&after).unwrap();

        let bytes = fs::read(&store.path).unwrap();
        let revision = reset.settings.revision.as_deref();
        assert!(store.reset_task_parameter_defaults(baseline.revision.as_deref()).is_err());
        let repeated = store.reset_task_parameter_defaults(revision).unwrap();
        assert_eq!(repeated.changed_tasks, 0);
        assert_eq!(repeated.settings.revision.as_deref(), revision);
        assert_eq!(fs::read(&store.path).unwrap(), bytes);
    }

    #[test]
    fn reset_task_parameter_defaults_keeps_unreadable_legacy_rows_and_aborts_atomically() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("legacy");
        fs::create_dir(&source).unwrap();
        let params = br#"{"bag":{"min_num":7},"date":5}"#;
        fs::write(source.join("task_params.json"), params).unwrap();
        let store = Store::new(temp.path().join("settings.protected"));
        let baseline = store.import_folder(None, &source).unwrap();
        let bytes = fs::read(&store.path).unwrap();
        assert!(store.reset_task_parameter_defaults(baseline.revision.as_deref()).is_err());
        assert_eq!(fs::read(&store.path).unwrap(), bytes);
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(), params);
    }

    #[test]
    fn retired_guild_parameters_survive_current_bulk_presets_and_reset() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        fs::create_dir(&source).unwrap();
        let original = br#"{
            "guildrace":{"frames":12,"allow_buy":false,"opaque":[1]},
            "guildboss":{"want":4,"race_sweep":true}
        }"#;
        fs::write(source.join("task_params.json"), original).unwrap();
        fs::write(source.join("task_param_presets.json"), br#"{
            "Guild":{"guildrace":{"frames":9},"guildboss":{"want":2,"race_sweep":false}}
        }"#).unwrap();
        fs::write(source.join("daily_presets.json"), br#"{
            "guild-day":{"name":"Guild day","tasks":["guildboss","guildrace"],
                         "params":{"guildboss":{"want":1,"race_sweep":false},"guildrace":{"frames":9}}}
        }"#).unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let initial = store.import_folder(None, &source).unwrap();
        let retired = raw(&store).params["guildrace"].clone();
        let daily = store.apply_preset_parameters(initial.revision.as_deref(), "guild-day").unwrap();
        assert_eq!(daily.params["guildboss"]["want"], 1);
        assert_eq!(daily.selected, initial.selected);
        assert_eq!(raw(&store).params["guildrace"], retired);
        assert_eq!(raw(&store).params["guildboss"]["race_sweep"], true);
        let keys = keys(&["guildrace", "guildboss"]);
        let applied = store.apply_parameter_preset_scope(
            daily.revision.as_deref(), "parameters:Guild", &keys,
        ).unwrap();
        assert_eq!(applied.changed_tasks, 1);
        assert_eq!(applied.settings.params["guildboss"]["want"], 2);
        assert_eq!(raw(&store).params["guildrace"], retired);
        assert_eq!(raw(&store).params["guildboss"]["race_sweep"], true);

        let saved = store.save_parameter_preset_scope(
            applied.settings.revision.as_deref(), "New", &keys,
        ).unwrap();
        let document = raw(&store);
        let new = &document.presets["parameters:New"];
        assert_eq!(new.tasks, ["guildboss"]);
        assert!(new.params["guildboss"].get("race_sweep").is_none());
        let reset = store.reset_task_parameter_defaults(saved.settings.revision.as_deref()).unwrap();
        assert_eq!(reset.settings.params["guildboss"]["want"], 3);
        assert_eq!(raw(&store).params["guildrace"], retired);
        assert_eq!(raw(&store).params["guildboss"]["race_sweep"], true);
        assert_eq!(
            raw(&store).presets["parameters:Guild"].params["guildboss"]["race_sweep"], false,
        );
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(), original);
    }

    #[test]
    fn preset124_apply_preserves_hidden_fields_selection_and_exact_noop_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let (store, baseline) = imported(temp.path());
        let scope = keys(&["date", "dispatch"]);
        let before = raw(&store);
        let applied = store.apply_parameter_preset_scope(baseline.revision.as_deref(), "parameters:Shared", &scope).unwrap();
        assert_eq!(applied.changed_tasks, 2);
        assert_eq!(applied.settings.selected, baseline.selected);
        assert_eq!(applied.settings.workspace, baseline.workspace);
        let after = raw(&store);
        assert_eq!(after.params["date"], json!({"times":2,"opaque":null}));
        assert_eq!(after.params["dispatch"], json!({"max_orders":3,"only_diamond":true,"opaque":{"flag":false}}));
        assert_eq!(after.params["resources"], before.params["resources"]);
        assert_eq!(after.archive, before.archive);
        assert_eq!(after.care, before.care);
        dispatch_saved_edits::verify(&after).unwrap();
        let exact = fs::read(&store.path).unwrap();
        let repeated = store.apply_parameter_preset_scope(applied.settings.revision.as_deref(), "parameters:Shared", &scope).unwrap();
        assert_eq!(repeated.changed_tasks, 0);
        assert_eq!(repeated.settings.revision, applied.settings.revision);
        assert_eq!(fs::read(&store.path).unwrap(), exact);
    }

    #[test]
    fn preset124_save_merges_only_current_task_form_values_without_changing_parameters() {
        let temp = tempfile::tempdir().unwrap();
        let (store, baseline) = imported(temp.path());
        let before = raw(&store);
        let saved = store.save_parameter_preset_scope(baseline.revision.as_deref(), " Shared ", &keys(&["date", "bag"])).unwrap();
        assert_eq!(saved.changed_tasks, 2);
        assert_eq!(saved.settings.selected, baseline.selected);
        let after = raw(&store);
        let preset = &after.presets["parameters:Shared"];
        assert_eq!(preset.params["date"]["times"], 5);
        assert_eq!(preset.params["date"]["opaque"], 1);
        assert_eq!(preset.params["resources"], before.presets["parameters:Shared"].params["resources"]);
        assert_eq!(preset.params["dispatch"], before.presets["parameters:Shared"].params["dispatch"]);
        assert_eq!(preset.params["bag"]["min_num"], 1);
        assert_eq!(after.params, before.params);
        let unchanged = store.save_parameter_preset_scope(saved.settings.revision.as_deref(), "Shared", &keys(&["date", "bag"])).unwrap();
        assert_eq!(unchanged.changed_tasks, 0);
        assert_eq!(unchanged.settings.revision, saved.settings.revision);
    }

    #[test]
    fn preset124_invalid_stale_or_non_parameter_scope_leaves_store_unchanged() {
        let temp = tempfile::tempdir().unwrap();
        let (store, baseline) = imported(temp.path());
        let bytes = fs::read(&store.path).unwrap();
        for (revision, key, tasks) in [
            (baseline.revision.as_deref(), "parameters:Invalid", keys(&["dispatch", "date"])),
            (None, "parameters:Shared", keys(&["date"])),
            (baseline.revision.as_deref(), "preset2", keys(&["date"])),
            (baseline.revision.as_deref(), "parameters: Shared", keys(&["date"])),
            (baseline.revision.as_deref(), "parameters:Shared", keys(&["date", "date"])),
            (baseline.revision.as_deref(), "parameters:Shared", keys(&["not-in-catalog"])),
        ] {
            assert!(store.apply_parameter_preset_scope(revision, key, &tasks).is_err());
            assert_eq!(fs::read(&store.path).unwrap(), bytes);
        }
    }

    #[test]
    #[ignore = "requires isolated real Python bulk preset comparison inputs"]
    fn preset124_matches_original_filtered_apply_and_save() {
        let reference = PathBuf::from(std::env::var_os("NVSHEN_PRESET124_REFERENCE").unwrap());
        let source = reference.join("native-source");
        let expected: Value = serde_json::from_slice(&fs::read(reference.join("expected.json")).unwrap()).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path().join("settings.protected"));
        let baseline = store.import_folder(None, &source).unwrap();
        let before = raw(&store);
        let applied = store.apply_parameter_preset_scope(
            baseline.revision.as_deref(), "parameters:Scope", &keys(&["date", "bag"])).unwrap();
        assert_eq!(applied.changed_tasks, 2);
        let after = raw(&store);
        for (task, row) in expected["apply"].as_object().unwrap() {
            for (key, value) in row.as_object().unwrap() {
                assert_eq!(after.params[task].get(key), Some(value), "{task}.{key}");
            }
        }
        assert_eq!(after.params["date"]["prefer_plot"], before.params["date"]["prefer_plot"]);
        assert_eq!(applied.settings.selected, baseline.selected);
        let saved = store.save_parameter_preset_scope(
            applied.settings.revision.as_deref(), "Scope", &keys(&["date", "resources"])).unwrap();
        assert_eq!(saved.changed_tasks, 2);
        let completed = raw(&store);
        let preset = &completed.presets["parameters:Scope"];
        for (task, row) in expected["saved"].as_object().unwrap() {
            for (key, value) in row.as_object().unwrap() {
                assert_eq!(preset.params[task].get(key), Some(value), "{task}.{key}");
            }
        }
        assert_eq!(preset.params["bag"], before.presets["parameters:Scope"].params["bag"]);
        assert_eq!(completed.params, after.params);
        assert_eq!(saved.settings.selected, baseline.selected);
    }
}
