//! Original protected rows and their private source, never the projected GUI defaults.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    GuildBoxPart,
    DispatchOnly,
    DispatchFirstPart,
    SavedPlanPart,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) enabled: bool,
    pub(crate) dry: bool,
}
fn boolean(row: &Map<String, Value>, key: &str, default: bool) -> Result<bool> {
    row.get(key).map_or(Ok(default), |value| {
        value
            .as_bool()
            .ok_or_else(|| format!("Invalid dispatch option {key}"))
    })
}
fn bounded(row: &Map<String, Value>, key: &str, default: u64, maximum: u64) -> Result<u64> {
    row.get(key).map_or(Ok(default), |value| {
        value
            .as_u64()
            .filter(|value| *value <= maximum)
            .ok_or_else(|| format!("Invalid dispatch option {key}"))
    })
}
pub(crate) fn options(entry: Entry, value: &Value) -> Result<Options> {
    if entry == Entry::SavedPlanPart {
        let object = value
            .as_object()
            .ok_or("Saved claim source is not an object")?;
        if object.len() != 2
            || !object.contains_key("settings")
            || !object.contains_key("savedPlan")
        {
            return Err("Saved claim source fields changed".into());
        }
        let plan = crate::dispatch_plan::receipt_replay::replay_saved(
            &value["settings"],
            &value["savedPlan"],
        )?;
        return Ok(Options {
            enabled: plan.phases().claim,
            dry: plan.options().dry,
        });
    }
    let row = value
        .as_object()
        .ok_or("Original dispatch/guildbox row is not an object")?;
    let dry = boolean(row, "dry_run", false)?;
    if entry == Entry::GuildBoxPart {
        for key in ["claim_war", "claim_voyage", "add_buff", "buy_count"] {
            boolean(row, key, key.starts_with("claim_"))?;
        }
        if !dry && (boolean(row, "add_buff", false)? || boolean(row, "buy_count", false)?) {
            return Err(
                "The closed guildbox reward phase cannot perform buffs or purchases".into(),
            );
        }
        return Ok(Options {
            enabled: boolean(row, "claim_voyage", true)?,
            dry,
        });
    }
    for key in [
        "only_diamond",
        "auto_refresh",
        "claim_first",
        "refresh_first",
        "stop_on_coin",
        "auto_speedup",
        "claim_only",
        "unlimited",
    ] {
        boolean(
            row,
            key,
            matches!(key, "only_diamond" | "claim_first" | "stop_on_coin"),
        )?;
    }
    if row.contains_key("maintenance") {
        return Err("Mixed caretaker dispatch is not a claim-only admission".into());
    }
    let maximum = bounded(row, "max_orders", 3, 100)?;
    bounded(row, "quality_min", 2, 5)?;
    bounded(row, "refresh_max", 8, 1000)?;
    bounded(row, "idle_headroom", 2000, 100000)?;
    for (key, allowed) in [
        (
            "pick_mode",
            &["default", "auto", "all", "white", "black"][..],
        ),
        ("prefer", &["power_asc", "power_desc", "star_asc"][..]),
    ] {
        if row
            .get(key)
            .is_some_and(|value| value.as_str().is_none_or(|value| !allowed.contains(&value)))
        {
            return Err(format!("Invalid original dispatch {key}"));
        }
    }
    for key in ["want_ids", "task_ids", "block_ids"] {
        if let Some(value) = row.get(key) {
            if !value.is_null() && value.as_str().is_none() && value.as_array().is_none() {
                return Err(format!("Invalid original dispatch filter {key}"));
            }
            if let Some(values) = value.as_array() {
                if values.iter().any(|value| {
                    value
                        .as_u64()
                        .is_none_or(|value| value == 0 || value > u64::from(u32::MAX))
                }) {
                    return Err(format!("Invalid original dispatch IDs {key}"));
                }
            }
            if let Some(text) = value.as_str() {
                for part in text
                    .split([',', ' ', '\u{ff0c}'])
                    .filter(|part| !part.is_empty())
                {
                    if part.parse::<u32>().ok().is_none_or(|id| id == 0) {
                        return Err(format!("Invalid original dispatch IDs {key}"));
                    }
                }
            }
        }
    }
    let only = boolean(row, "claim_only", false)?;
    match entry {
        Entry::DispatchOnly if !only => {
            Err("Whole dispatch is not implemented by a claim-only consumer".into())
        }
        Entry::DispatchOnly => Ok(Options { enabled: true, dry }),
        Entry::DispatchFirstPart if only => {
            Err("Use the original explicit claim-only route".into())
        }
        Entry::DispatchFirstPart => Ok(Options {
            enabled: maximum > 0 && boolean(row, "claim_first", true)?,
            dry,
        }),
        Entry::GuildBoxPart => unreachable!(),
        Entry::SavedPlanPart => unreachable!(),
    }
}

#[derive(Clone)]
pub(crate) struct Admission {
    store: Store,
    revision: String,
    source: PathBuf,
    source_pin: String,
    row: Value,
    entry: Entry,
    options: Options,
    saved: Option<crate::settings::dispatch_plan::Original>,
}
impl Admission {
    pub(crate) fn check_result_custody(&self) -> Result<()> {
        if options(self.entry, &self.row)? != self.options {
            return Err("Original claim result options changed".into());
        }
        if let Some(saved) = &self.saved {
            if self.entry != Entry::SavedPlanPart
                || saved.source() != self.source
                || saved.revision() != self.revision
                || saved.retained_receipt_snapshot()? != self.row["settings"]
            {
                return Err("Original saved-plan claim result changed".into());
            }
            return Ok(());
        }
        TowerPaidOrigin::check_source(&self.source)?;
        let source = read(&self.source.join("task_params.json"))?
            .ok_or("Original task settings disappeared")?;
        if digest(&source) != self.source_pin {
            return Err("Original dispatch source bytes changed".into());
        }
        Ok(())
    }
    pub(crate) fn options(&self) -> &Options {
        &self.options
    }
    pub(crate) fn entry(&self) -> Entry {
        self.entry
    }
    pub(crate) fn folder(&self) -> &Path {
        &self.source
    }
    pub(crate) fn caretaker_store_path(&self) -> PathBuf {
        self.store.path.with_file_name("caretaker.protected")
    }
    pub(crate) fn workspace_origin(&self) -> Option<&crate::settings::dispatch_plan::Original> {
        self.saved.as_ref().and_then(crate::settings::dispatch_plan::Original::workspace_origin)
    }
    pub(crate) fn recheck(&self) -> Result<()> {
        if let Some(saved) = &self.saved {
            saved.recheck()?;
            if self.entry != Entry::SavedPlanPart
                || saved.source() != self.source
                || saved.revision() != self.revision
                || saved.receipt_snapshot()? != self.row["settings"]
                || options(self.entry, &self.row)? != self.options
            {
                return Err("The original saved-plan claim source changed".into());
            }
            return Ok(());
        }
        let raw = read(&self.store.path)?.ok_or("Original protected settings disappeared")?;
        if digest(&raw) != self.revision {
            return Err("Dispatch protected revision changed".into());
        }
        let document = decode(Some(&raw))?;
        if document.legacy_source.as_ref() != Some(&self.source)
            || document.params.get(self.key()) != Some(&self.row)
            || options(self.entry, &self.row)? != self.options
        {
            return Err("Dispatch original row or private source changed".into());
        }
        TowerPaidOrigin::check_source(&self.source)?;
        let source = read(&self.source.join("task_params.json"))?
            .ok_or("Original task settings disappeared")?;
        if digest(&source) != self.source_pin {
            return Err("Original dispatch source bytes changed".into());
        }
        let original: Value =
            serde_json::from_slice(source.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&source))
                .map_err(|_| "Original dispatch settings invalid")?;
        if document.archive.get("task_params.json") != Some(&original) {
            return Err("Dispatch protected archive changed".into());
        }
        Ok(())
    }
    fn key(&self) -> &'static str {
        if self.entry == Entry::GuildBoxPart {
            "guildbox"
        } else {
            "dispatch"
        }
    }
    pub(crate) fn evidence(&self) -> Value {
        json!({"settingsRevision":self.revision,"sourceSha256":self.source_pin,
            "entry":format!("{:?}",self.entry),"originalRow":self.row})
    }
}
impl Store {
    pub(crate) fn dispatch_claim_admission(
        &self,
        expected: Option<&str>,
        entry: Entry,
    ) -> Result<Admission> {
        let raw = read(&self.path)?.ok_or("Import original settings before dispatch claims")?;
        let revision = digest(&raw);
        if Some(revision.as_str()) != expected {
            return Err("Dispatch saved revision changed".into());
        }
        let document = decode(Some(&raw))?;
        let source = document
            .legacy_source
            .as_ref()
            .ok_or("Dispatch private legacy source missing")?;
        TowerPaidOrigin::check_source(source)?;
        let original =
            read(&source.join("task_params.json"))?.ok_or("Original dispatch settings missing")?;
        let bytes = original
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(&original);
        let value: Value =
            serde_json::from_slice(bytes).map_err(|_| "Original task settings invalid")?;
        if document.archive.get("task_params.json") != Some(&value) {
            return Err("Dispatch source differs from its protected original archive".into());
        }
        let key = if entry == Entry::GuildBoxPart {
            "guildbox"
        } else {
            "dispatch"
        };
        let original_row = value
            .get(key)
            .ok_or("Original dispatch/guildbox row missing")?;
        options(entry, original_row)?;
        let row = document
            .params
            .get(key)
            .ok_or("Protected dispatch/guildbox row missing")?;
        let selected = options(entry, row)?;
        if original_row != row {
            return Err("Dispatch original protected row differs from its source".into());
        }
        let admission = Admission {
            store: self.clone(),
            revision,
            source: source.clone(),
            source_pin: digest(&original),
            row: row.clone(),
            entry,
            options: selected,
            saved: None,
        };
        admission.recheck()?;
        Ok(admission)
    }
}

impl Admission {
    pub(crate) fn from_saved_plan(
        original: &crate::settings::dispatch_plan::Original,
        plan: &crate::dispatch_plan::Plan,
    ) -> Result<Self> {
        let row = json!({"settings":original.receipt_snapshot()?,"savedPlan":plan.evidence()});
        let options = options(Entry::SavedPlanPart, &row)?;
        let admission = Self {
            store: original.claim_store(),
            revision: original.revision().into(),
            source: original.source().to_owned(),
            source_pin: digest(
                &read(&original.source().join("task_params.json"))?.unwrap_or_default(),
            ),
            row,
            entry: Entry::SavedPlanPart,
            options,
            saved: Some(original.clone()),
        };
        admission.recheck()?;
        Ok(admission)
    }
}

#[cfg(test)]
pub(crate) fn fixture_admission(root: &Path, row: Value, entry: Entry) -> Result<Admission> {
    let source = root.join("source");
    fs::create_dir_all(&source).map_err(|_| storage_error())?;
    let source = source.canonicalize().map_err(|_| storage_error())?;
    let key = if entry == Entry::GuildBoxPart {
        "guildbox"
    } else {
        "dispatch"
    };
    let params = json!({(key):row});
    fs::write(
        source.join("task_params.json"),
        serde_json::to_vec(&params).map_err(|_| storage_error())?,
    )
    .map_err(|_| storage_error())?;
    let store = Store::new(root.join("settings.protected"));
    let saved = store.update(None, |document| {
        document.legacy_source = Some(source);
        document
            .archive
            .insert("task_params.json".into(), params.clone());
        document.params.insert(key.into(), row);
        Ok(())
    })?;
    store.dispatch_claim_admission(saved.revision.as_deref(), entry)
}
#[cfg(test)]
pub(crate) fn fixture_execution(
    admission: &Admission,
    journal: &Path,
) -> Result<crate::economic_callers::ExecutionAdmission> {
    crate::economic_callers::ExecutionAdmission::load(
        &admission.store,
        Some(&admission.revision),
        journal,
    )
}

#[cfg(test)]
#[path = "dispatch_claim_tests.rs"]
mod tests;
