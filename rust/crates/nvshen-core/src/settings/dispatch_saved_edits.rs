//! Private records of explicit settings saves; legacy inputs remain immutable.
use super::*;

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Saved {
    archive_sha256: String,
    row: Option<Value>,
    care: Value,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    legacy_preset_fields: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PresetOrigin {
    archive_sha256: String,
    fields: BTreeMap<String, String>,
}

fn archive_hash(archive: &BTreeMap<String, Value>) -> Result<String> {
    Ok(digest(&serde_json::to_vec(archive).map_err(|_| storage_error())?))
}

fn original_row(archive: &BTreeMap<String, Value>) -> Option<&Value> {
    archive.get("task_params.json").and_then(|params| params.get("dispatch"))
}

const LEGACY_PRESET_FIELDS: [&str; 2] = ["only_diamond", "max_refresh"];

fn matches_legacy_preset_field(
    archive: &BTreeMap<String, Value>,
    preset: &str,
    key: &str,
    value: &Value,
) -> bool {
    let valid = match key {
        "only_diamond" => value.is_boolean(),
        // Kept for round trips. Dispatch planning only consumes `refresh_max`.
        "max_refresh" => value.as_u64().is_some_and(|n| n <= 1000),
        _ => false,
    };
    valid && archive
        .get("daily_presets.json")
        .and_then(|v| v.get(preset))
        .and_then(|v| v.get("params"))
        .and_then(|v| v.get("dispatch"))
        .and_then(|v| v.get(key))
        == Some(value)
}

pub(super) fn uses_retained_archive(document: &Document) -> bool {
    document.stonedun_import.as_ref().is_some_and(|proof| {
        ["task_params.json", "unattended_settings.json"].into_iter().any(|name| {
            document.archive.contains_key(name) && !proof.config_was_present(name)
        })
    })
}

pub(super) fn matches_imported_care(
    archive: &BTreeMap<String, Value>,
    current_params: Option<&Value>,
    current_care: Option<&Value>,
    protected: &Value,
    retained_archive: bool,
) -> Result<bool> {
    if let Some(care) = current_care {
        Ok(care::validate(care)? == *protected)
    } else if let Some(params) = current_params {
        Ok(care::from_legacy_params(params)? == *protected)
    } else if retained_archive {
        // With neither file supplied, import leaves the prior profile alone.
        // It may have come from either prior input, in either import order.
        if let Some(previous) = archive.get("unattended_settings.json") {
            if care::validate(previous)? == *protected {
                return Ok(true);
            }
        }
        archive.get("task_params.json").map_or(Ok(false), |params| {
            Ok(care::from_legacy_params(params)? == *protected)
        })
    } else {
        Ok(care::defaults() == *protected)
    }
}

pub(super) fn validate(
    saved: &Saved,
    archive: &BTreeMap<String, Value>,
    row: Option<&Value>,
    care: &Value,
) -> Result<()> {
    if saved.archive_sha256 != archive_hash(archive)?
        || saved.row.as_ref() != row
        || &saved.care != care
        || care::validate(care)? != *care
    {
        return Err(
            "Saved dispatch edits differ from the protected archive or current values".into(),
        );
    }
    let original = original_row(archive);
    let defaults;
    let baseline = if original.is_some() {
        original
    } else {
        defaults = default_document();
        defaults.params.get("dispatch")
    };
    if saved.legacy_preset_fields.iter().any(|(key, preset)| {
        let previous = baseline.and_then(|v| v.get(key));
        row.and_then(|v| v.get(key)).is_none_or(|value| {
            previous == Some(value) || !matches_legacy_preset_field(archive, preset, key, value)
        })
    }) {
        return Err("Saved dispatch preset fields differ from the protected archive".into());
    }
    if original.is_some_and(|row| !row.is_object()) {
        if original != row {
            return Err("Original dispatch row is not an object".into());
        }
    }
    if original == row {
        return Ok(());
    }
    let protected = row
        .and_then(Value::as_object)
        .ok_or("Saved dispatch row is not an object")?;
    let baseline = baseline
        .and_then(Value::as_object)
        .ok_or("Original dispatch baseline is invalid")?;
    let specs = contract();
    let fields = specs["params"]["dispatch"]["fields"]
        .as_array()
        .ok_or("Dispatch editor is missing")?;
    for key in baseline.keys().chain(protected.keys()) {
        if baseline.get(key) == protected.get(key) {
            continue;
        }
        if saved.legacy_preset_fields.contains_key(key) {
            continue;
        }
        let field = fields
            .iter()
            .find(|field| field["name"].as_str() == Some(key));
        if field.is_none_or(|field| {
            protected
                .get(key)
                .is_none_or(|value| !validate_field(field, value))
        }) {
            return Err("Saved dispatch edits changed a hidden field or invalid parameter".into());
        }
    }
    Ok(())
}

pub(super) fn verify(document: &Document) -> Result<()> {
    if document.legacy_source.is_none() {
        return Ok(());
    }
    if let Some(saved) = &document.dispatch_saved_edits {
        return validate(
            saved,
            &document.archive,
            document.params.get("dispatch"),
            &document.care,
        );
    }
    if document.local_workspace.is_some() {
        // Recheck settings saved before local setup without requiring legacy provenance.
        return record(&mut document.clone());
    }
    let original = original_row(&document.archive);
    let current = document.params.get("dispatch");
    let source_config = |name| {
        document.stonedun_import.as_ref()
            .is_none_or(|proof| proof.config_was_present(name))
            .then(|| document.archive.get(name)).flatten()
    };
    if !(original == current
        || original.is_none() && current == default_document().params.get("dispatch"))
        || !matches_imported_care(
            &document.archive, source_config("task_params.json"),
            source_config("unattended_settings.json"), &document.care,
            uses_retained_archive(document),
        )?
    {
        return Err("Dispatch parameters changed without an explicit saved edit".into());
    }
    Ok(())
}

pub(super) fn record(document: &mut Document) -> Result<()> {
    record_with_preset(document, None)
}

pub(super) fn rebind_retained_import(
    document: &mut Document, saved: Option<Saved>, same_source_reread: bool,
) -> Result<()> {
    if let Some(mut saved) = saved {
        if same_source_reread {
            let current = document.params.get("dispatch");
            let baseline = original_row(&document.archive);
            saved.legacy_preset_fields.retain(|key, _| {
                let previous = saved.row.as_ref().and_then(|row| row.get(key));
                let value = current.and_then(|row| row.get(key));
                previous == value && baseline.and_then(|row| row.get(key)) != value
            });
            saved.row = current.cloned();
            saved.care = document.care.clone();
        }
        saved.archive_sha256 = archive_hash(&document.archive)?;
        // A replaced preset does not authorize its earlier hidden values.
        if validate(&saved, &document.archive, document.params.get("dispatch"), &document.care).is_ok() {
            document.dispatch_saved_edits = Some(saved);
        }
    }
    Ok(())
}

pub(super) fn capture_preset_origin(document: &Document) -> Result<Option<PresetOrigin>> {
    let Some(saved) = document.dispatch_saved_edits.as_ref()
        .filter(|saved| !saved.legacy_preset_fields.is_empty())
    else {
        return Ok(None);
    };
    verify(document)?;
    Ok(Some(PresetOrigin {
        archive_sha256: saved.archive_sha256.clone(),
        fields: saved.legacy_preset_fields.clone(),
    }))
}

pub(super) fn imported_preset_origin(
    document: &Document, key: &str, preset: &Preset,
) -> Result<Option<PresetOrigin>> {
    let fields: BTreeMap<_, _> = LEGACY_PRESET_FIELDS.into_iter().filter_map(|name| {
        let value = preset.params.get("dispatch")?.get(name)?;
        matches_legacy_preset_field(&document.archive, key, name, value)
            .then(|| (name.to_owned(), key.to_owned()))
    }).collect();
    if fields.is_empty() {
        return Ok(None);
    }
    Ok(Some(PresetOrigin { archive_sha256: archive_hash(&document.archive)?, fields }))
}

pub(super) fn record_preset(
    document: &mut Document,
    key: &str,
    previous: Option<&Value>,
) -> Result<()> {
    record_with_preset(document, Some((key, previous)))
}

fn record_with_preset(
    document: &mut Document,
    applied: Option<(&str, Option<&Value>)>,
) -> Result<()> {
    if document.legacy_source.is_none() {
        return Ok(());
    }
    let archive_sha256 = archive_hash(&document.archive)?;
    let mut legacy_preset_fields = document.dispatch_saved_edits.as_ref()
        .map(|saved| saved.legacy_preset_fields.clone())
        .unwrap_or_default();
    let row = document.params.get("dispatch");
    if let Some((preset, previous)) = applied {
        let from_saved = document.presets.get(preset)
            .and_then(|p| p.dispatch_origin.as_ref())
            .filter(|origin| origin.archive_sha256 == archive_sha256);
        let defaults = default_document();
        let baseline = original_row(&document.archive).or_else(|| defaults.params.get("dispatch"));
        for key in LEGACY_PRESET_FIELDS {
            let value = row.and_then(|v| v.get(key));
            if value == previous.and_then(|v| v.get(key)) {
                continue;
            }
            if value == baseline.and_then(|v| v.get(key)) {
                legacy_preset_fields.remove(key);
            } else {
                let origin = std::iter::once(preset)
                    .chain(from_saved.and_then(|origin| origin.fields.get(key)).map(String::as_str))
                    .find(|origin| value.is_some_and(|v| matches_legacy_preset_field(&document.archive, origin, key, v)))
                    .ok_or("派遣旧字段与原导入方案不一致，未套用")?;
                legacy_preset_fields.insert(key.into(), origin.into());
            }
        }
    }
    let saved = Saved {
        archive_sha256,
        row: row.cloned(),
        care: document.care.clone(),
        legacy_preset_fields,
    };
    validate(
        &saved,
        &document.archive,
        document.params.get("dispatch"),
        &document.care,
    )?;
    document.dispatch_saved_edits = Some(saved);
    Ok(())
}
