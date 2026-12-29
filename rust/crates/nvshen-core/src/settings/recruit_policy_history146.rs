//! Recorded policy consistency only. Never constructs an original/live PolicyOrigin.
use super::*;

const POLICY_KEYS:&[&str]=&["kind","scope","rawSpending","effectivePolicy","policySha256",
    "settingsPath","settingsRevision","archiveSha256","careSha256","importedSource","grantsReservation","grantsDraw"];
const SELECTION_KEYS:&[&str]=&["settingsPath","settingsRevision","source","account","channel","identity","role","options"];

fn exact<'a>(value:&'a Value,keys:&[&str])->Result<&'a serde_json::Map<String,Value>> {
    let object=value.as_object().ok_or_else(invalid)?;
    if object.len()!=keys.len() || keys.iter().any(|key|!object.contains_key(*key)) {return Err(invalid());}
    Ok(object)
}
fn lower_hash(value:&Value)->Result<&str> {
    let value=value.as_str().ok_or_else(invalid)?;identity(value)?;Ok(value)
}
fn revision(value:&Value)->Result<Option<&str>> {
    if value.is_null() {Ok(None)}else{lower_hash(value).map(Some)}
}
fn absolute(value:&Value)->Result<PathBuf> {
    let raw=value.as_str().filter(|raw|!raw.is_empty()&&!raw.contains('\0')).ok_or_else(invalid)?;
    let path=PathBuf::from(raw);if !crate::migration_lineage::historical_absolute(&path){return Err(invalid());}Ok(path)
}
fn source(value:&Value)->Result<Option<PathBuf>> {
    if value.is_null(){Ok(None)}else{absolute(value).map(Some)}
}
fn kind(value:&Value)->Result<OriginKind> {
    match value.as_str(){Some("RawImport")=>Ok(OriginKind::RawImport),Some("ExplicitGuiSave")=>Ok(OriginKind::ExplicitGuiSave),_=>Err(invalid())}
}
fn scope(value:&Value,selected:&str)->Result<Scope> {
    let object=value.as_object().filter(|object|object.len()==1).ok_or_else(invalid)?;
    if object.get("global")==Some(&Value::Bool(true)) {return Ok(Scope::Global);}
    if let Some(role)=object.get("role").and_then(Value::as_str) {
        identity(role)?;if role==selected {return Ok(Scope::Role(role.into()));}
    }
    Err(invalid())
}

/// The returned Policy is historical data and carries no reservation or draw custody.
pub(crate) fn validate_historical_paid(evidence:&Value,selection:&Value,
    account:&str,channel:&str,rid:u32,server:&str)->Result<Policy> {
    exact(evidence,POLICY_KEYS)?;
    let selection_object=selection.as_object().ok_or_else(invalid)?;
    if !selection_object.contains_key("policySource") {
        return Err("Historical recruit attempt lacks original policy source proof; retained and fenced".into());
    }
    if selection_object.len()!=SELECTION_KEYS.len()+1
        || SELECTION_KEYS.iter().any(|key|!selection_object.contains_key(*key)) {return Err(invalid());}
    let expected=crate::spending::identity(account,channel,rid,server).map_err(|_|invalid())?;
    if selection["account"].as_str()!=Some(account) || selection["channel"].as_str()!=Some(channel)
        || selection["identity"].as_str()!=Some(expected.as_str()) {return Err(invalid());}
    let role=exact(&selection["role"],&["rid","server","name"])?;
    if role["rid"].as_u64()!=Some(u64::from(rid)) || role["server"].as_str()!=Some(server)
        || role["name"].as_str().is_none() {return Err(invalid());}
    crate::recruit_domain::RecruitOptions::parse(Some(&selection["options"])).map_err(|_|invalid())?;
    let original_kind=kind(&evidence["kind"])?;
    let original_scope=scope(&evidence["scope"],&expected)?;
    let settings=absolute(&evidence["settingsPath"])?;
    if settings!=absolute(&selection["settingsPath"])?
        || revision(&evidence["settingsRevision"])?!=revision(&selection["settingsRevision"])?
        || source(&evidence["importedSource"])?!=source(&selection["source"])?
        || original_kind==OriginKind::RawImport && evidence["importedSource"].is_null()
        || evidence["grantsReservation"]!=false || evidence["grantsDraw"]!=false {
        return Err(invalid());
    }
    lower_hash(&evidence["archiveSha256"])?;lower_hash(&evidence["careSha256"])?;
    let normalized=normalized_spending(&evidence["rawSpending"])?;
    let projected=explicit_policy(&evidence["rawSpending"],&normalized)?.ok_or_else(invalid)?;
    if projected.day_limit<220 || projected.categories["other"]<220 {return Err(invalid());}
    let stored:Policy=serde_json::from_value(evidence["effectivePolicy"].clone()).map_err(|_|invalid())?;
    stored.validate().map_err(|_|invalid())?;
    if serde_json::to_value(&stored).map_err(|_|invalid())?!=evidence["effectivePolicy"]
        || serde_json::to_value(&projected).map_err(|_|invalid())?!=evidence["effectivePolicy"]
        || lower_hash(&evidence["policySha256"])?!=digest_policy(&projected)? {
        return Err(invalid());
    }
    {
        let links=&selection["policySource"];
        exact(links,&["schema","archiveSha256","careSha256","selected"])?;
        if links["schema"].as_u64()!=Some(1) || links["archiveSha256"]!=evidence["archiveSha256"]
            || links["careSha256"]!=evidence["careSha256"] {return Err(invalid());}
        lower_hash(&links["archiveSha256"])?;lower_hash(&links["careSha256"])?;
        let chosen=&links["selected"];
        exact(chosen,&["kind","scope","rawSpending","policySha256"])?;
        if kind(&chosen["kind"])?!=original_kind || scope(&chosen["scope"],&expected)?!=original_scope
            || chosen["rawSpending"]!=evidence["rawSpending"] || chosen["policySha256"]!=evidence["policySha256"] {
            return Err(invalid());
        }
    }
    Ok(projected)
}

/// Output from the same retained Original.document, with no filesystem/current read.
pub(in crate::settings) fn original_selection_links(document:&Document,captured:&Captured,selected:&str)->Result<Value> {
    identity(selected)?;verify(document)?;
    let normalized=care::validate(&document.care)?;
    let selected=captured.select(selected)?.map(|origin| {
        let evidence=origin.evidence();json!({"kind":evidence["kind"],"scope":evidence["scope"],
            "rawSpending":evidence["rawSpending"],"policySha256":evidence["policySha256"]})
    });
    Ok(json!({"schema":1,"archiveSha256":archive_hash(document)?,"careSha256":hash(&normalized)?,"selected":selected}))
}
