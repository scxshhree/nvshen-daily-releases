//! Durable data from the original capture; it cannot construct Original or custody.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};

const KIND: &str = "festivalclaim-pass-source-v1";
const MAX_ENCODED: usize = ((MAX_BYTES + 2) / 3) * 4;
const WORKSPACE_AGGREGATE: &str = "festivalclaim";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Body {
    #[serde(default,skip_serializing_if="Option::is_none")] entry:Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")] activity_selection:Option<Vec<u32>>,
    #[serde(default,skip_serializing_if="Option::is_none")] activity_preview:Option<bool>,
    #[serde(default,skip_serializing_if="Option::is_none")] group:Option<crate::cycle_groups::ActivityScope>,
    original_json: String,
    document_json: String,
    raw_protected_base64: String,
    raw_sources_base64: BTreeMap<String, Option<String>>,
    source_hashes: BTreeMap<String, Option<String>>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    kind: String,
    schema: u8,
    body: Body,
    body_sha256: String,
}

fn encoded<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let value = serde_json::to_value(value).map_err(|_| bad())?;
    serde_json::to_vec(&value).map_err(|_| bad())
}
fn decoded(raw: &str) -> Result<Vec<u8>> {
    if raw.len() > MAX_ENCODED { return Err(bad()); }
    let value = STANDARD.decode(raw).map_err(|_| bad())?;
    if value.len() > MAX_BYTES || STANDARD.encode(&value) != raw { return Err(bad()); }
    Ok(value)
}

fn matches_bundled_cadence(historical: &Value, bundled: Value) -> bool {
    let (Some(mut historical), Value::Object(mut bundled)) =
        (historical.as_object().cloned(), bundled)
    else {
        return false;
    };
    // Old receipts include a provenance label that did not affect classification.
    historical.remove("_generated");
    bundled.remove("_generated");
    historical == bundled
}

#[cfg(test)]
#[test]
fn historical_cadence_ignores_only_the_provenance_label() {
    let bundled = json!({"_generated":"Generic provenance","per_bid":{"7":{"period_days":7}}});
    let mut historical = bundled.clone();
    historical["_generated"] = json!("Old provenance");
    assert!(matches_bundled_cadence(&historical, bundled.clone()));
    historical["per_bid"]["7"]["period_days"] = json!(14);
    assert!(!matches_bundled_cadence(&historical, bundled));
}

impl Original {
    fn capture_pass_source(&self) -> Result<Snapshot> {
        self.current()?;
        let mut raw_sources_base64 = BTreeMap::new();
        let mut source_hashes = BTreeMap::new();
        for name in CONFIGS {
            let raw = self.0.configs.get(name).ok_or_else(bad)?.as_ref();
            source_hashes.insert(name.into(), raw.map(|file| digest(file.raw())));
            raw_sources_base64.insert(name.into(), raw.map(|file| STANDARD.encode(file.raw())));
        }
        let body = Body {entry:None,group:None,activity_selection:None,activity_preview:None,
            original_json: serde_json::to_string(&self.evidence()).map_err(|_| bad())?,
            document_json: serde_json::to_string(&self.0.document).map_err(|_| bad())?,
            raw_protected_base64: STANDARD.encode(self.0.protected.as_ref().ok_or_else(bad)?.raw()),
            raw_sources_base64,
            source_hashes,
        };
        Ok(Snapshot {
            kind: KIND.into(), schema: 1,
            body_sha256: digest(&encoded(&body)?), body,
        })
    }

    pub(crate) fn pass_receipt_snapshot(&self) -> Result<Value> {
        let mut snapshot = self.capture_pass_source()?;
        if self.is_local_workspace() {
            snapshot.body.entry = Some(WORKSPACE_AGGREGATE.into());
            snapshot.body_sha256 = digest(&encoded(&snapshot.body)?);
        }
        let value = serde_json::to_value(snapshot).map_err(|_| bad())?;
        replay(&value)?;
        self.current()?;
        Ok(value)
    }
}

/// Replays retained protected bytes through the original DPAPI and strict Document decoder.
/// No current file, scope, account or SQL authority is reconstructed.
pub(crate) fn replay(raw: &Value) -> Result<Value> {
    let value: Snapshot = serde_json::from_value(raw.clone()).map_err(|_| bad())?;
    if encoded(&value)? != encoded(raw)? || value.kind != KIND || value.schema != 1
        || value.body_sha256 != digest(&encoded(&value.body)?)
    { return Err(bad()); }
    let body = &value.body;
    let mut original: Value = serde_json::from_str(&body.original_json).map_err(|_| bad())?;
    let revision = original["settingsRevision"].as_str().filter(|text| {
        text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }).ok_or_else(bad)?;
    let protected = decoded(&body.raw_protected_base64)?;
    if protected.is_empty() || digest(&protected) != revision { return Err(bad()); }
    // The digest alone cannot bind an independently supplied Document. Use
    // the identical protected-byte -> DPAPI -> strict object -> Document chain
    // as Original::capture, then require its exact canonical Document text.
    let text = checked(std::str::from_utf8(&protected))?;
    let plain = checked(crate::migration_lineage::historical_unprotect(text))?;
    let document = checked(serde_json::from_value::<Document>(checked(source_files::object(&plain))?))?;
    let local = document.local_workspace.is_some();
    let workspace_aggregate = body.entry.as_deref() == Some(WORKSPACE_AGGREGATE);
    let absent_sources = body.raw_sources_base64.values().all(Option::is_none);
    if serde_json::to_string(&document).map_err(|_| bad())? != body.document_json
        || serde_json::to_string(&original).map_err(|_| bad())? != body.original_json
        || body.raw_sources_base64.len() != CONFIGS.len() || body.source_hashes.len() != CONFIGS.len()
        || CONFIGS.iter().any(|name| !body.raw_sources_base64.contains_key(*name) || !body.source_hashes.contains_key(*name))
        || absent_sources != local
        || (workspace_aggregate && !local)
        || (body.entry.is_some() && body.group.is_some())
    { return Err(bad()); }
    if local {
        if let Some(group) = &body.group {
            let bundled:Value = serde_json::from_str(include_str!("../cycle_groups_cadence.json")).map_err(|_|bad())?;
            if !crate::cycle_groups::activity(&group.options.key)
                || !matches_bundled_cadence(&group.cadence, bundled)
            {
                return Err(bad());
            }
        } else if !workspace_aggregate && body.entry.as_deref() != Some("actclaim") {
            return Err(bad());
        }
    }
    let mut sources = BTreeMap::new();
    for name in CONFIGS {
        let bytes = body.raw_sources_base64[name].as_ref().map(|raw| decoded(raw)).transpose()?;
        if bytes.as_ref().map(|raw| digest(raw)) != body.source_hashes[name] { return Err(bad()); }
        sources.insert(name, bytes);
    }
    let settings_path = original["settingsPath"].as_str().map(Path::new)
        .filter(|path| crate::migration_lineage::historical_absolute(path)).ok_or_else(bad)?;
    let source = document.legacy_source.as_ref().filter(|path| crate::migration_lineage::historical_absolute(path)).ok_or_else(bad)?;
    checked(source_files::verify_receipt_source_configs(&document, source, |name|
        Ok(sources[name].as_deref())))?;
    // This is the same pure view check used at the original protected capture.
    view(document.clone(), Some(revision.to_owned()))?;
    let tasks = serde_json::to_value(&document.params).map_err(|_| bad())?;
    let options = document.params.get("festivalclaim").cloned().unwrap_or(Value::Null);
    let mut expected = json!({
        "settingsPath": settings_path, "settingsRevision": revision,
        "source": source, "festivalclaim": options,
        "completeTaskRows": &tasks, "grantsWire": false,
    });
    let items = match sources["task_params.json"].as_ref() {
        Some(raw) => crate::festivalclaim::original_dictionary_items(raw, &tasks)?,
        None => json!({}),
    };
    if items.as_object().is_some_and(|rows| !rows.is_empty()) { expected["dictItemRows"] = items; }
    if encoded(&expected)? != encoded(&original)? { return Err(bad()); }
    // The aggregate tag uses the original top-level options, not a narrowed activity entry.
    if let Some(entry)=body.entry.as_ref().filter(|_| !workspace_aggregate) {
        original["activityEntry"]=json!(entry);
        if let Some(selection)=&body.activity_selection { original["activitySelection"]=json!(selection); }
        if let Some(preview)=body.activity_preview { original["activityPreview"]=json!(preview); }
        crate::activity_entries::Options::from_source(&original)?;
    } else if body.activity_selection.is_some()||body.activity_preview.is_some(){return Err(bad());}
    if let Some(group)=&body.group{group.require_source(&original)?;original["activityGroup"]=serde_json::to_value(group).map_err(|_|bad())?;}
    crate::festivalclaim::Options::from_source(&original)?;
    Ok(original)
}
impl Original{pub(crate) fn group_pass_receipt_snapshot(&self,group:&crate::cycle_groups::ActivityScope)->Result<Value>{let mut snapshot=self.capture_pass_source()?;group.require_source(&self.evidence())?;snapshot.body.group=Some(group.clone());snapshot.body_sha256=digest(&encoded(&snapshot.body)?);let value=serde_json::to_value(snapshot).map_err(|_|bad())?;let replayed=replay(&value)?;if replayed["activityGroup"]!=serde_json::to_value(group).map_err(|_|bad())?{return Err(bad());}self.current()?;Ok(value)}}
impl Original {
    pub(crate) fn entry_pass_receipt_snapshot(&self,entry:&Value)->Result<Value>{
        self.current()?;
        crate::activity_entries::Options::from_source(entry)?;
        let mut snapshot=self.capture_pass_source()?;
        snapshot.body.entry=Some(entry["activityEntry"].as_str().ok_or_else(bad)?.into());
        snapshot.body.activity_selection=entry.get("activitySelection").map(|row|serde_json::from_value(row.clone())).transpose().map_err(|_|bad())?;
        snapshot.body.activity_preview=entry.get("activityPreview").and_then(Value::as_bool);
        snapshot.body_sha256=digest(&encoded(&snapshot.body)?);
        let value=serde_json::to_value(snapshot).map_err(|_|bad())?;
        if encoded(&replay(&value)?)? != encoded(entry)? {return Err(bad());}
        self.current()?;
        Ok(value)
    }
}
