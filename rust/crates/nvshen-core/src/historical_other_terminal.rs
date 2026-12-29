//! Explicit abandonment of an old unknown operation. It proves no settlement.
use serde_json::{json,Value};
pub(crate) const DISPOSITION:&str="abandonedUnknownNotConfirmed";
fn bad()->String {"Historical administrative disposition is invalid".into()}
pub(crate) fn original(value:&Value)->Result<&Value,String> {
    let fields=value.as_object().ok_or_else(bad)?;
    if fields.len()!=7||!["disposition","settlementEstablished","replayAllowed","authority","recordedAt","originalSha256","original"].iter().all(|key|fields.contains_key(*key))
        ||value["disposition"]!=DISPOSITION||value["settlementEstablished"]!=false||value["replayAllowed"]!=false
        ||!matches!(value["authority"].as_str(),Some("user-authorized-2026-11-18"|"automatic-expired-2026-11-27"))
        ||value["recordedAt"].as_str().is_none_or(str::is_empty)
        ||value["originalSha256"].as_str().is_none_or(|v|v.len()!=64||!v.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)))
        ||value["original"].as_object().is_none_or(|v|v.is_empty()) {return Err(bad());}
    Ok(&value["original"])
}
pub(crate) fn archives(value:&Value)->Result<Vec<&Value>,String> {
    let Some(rows)=value.get("administrativeDispositions") else{return Ok(Vec::new());};
    let rows=rows.as_array().filter(|rows|!rows.is_empty()&&rows.len()<=1000).ok_or_else(bad)?;
    rows.iter().map(original).collect()
}
pub(crate) fn operation(value:&Value,key:&str,rid:u32,server:&str)->bool {
    if value[key]!=DISPOSITION{return false;}
    let Ok(previous)=original(&value["administrativeDisposition"]) else{return false;};
    if previous[key]!="pending"||previous["schema"]!=1||previous["identity"]!=json!([rid,server]) {return false;}
    let (Some(now),Some(old))=(value.as_object(),previous.as_object())else{return false;};
    now.iter().filter(|(name,_)|name.as_str()!=key&&name.as_str()!="administrativeDisposition")
        .eq(old.iter().filter(|(name,_)|name.as_str()!=key&&name.as_str()!="administrativeDisposition"))
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn ended()->Value {json!({"disposition":DISPOSITION,"settlementEstablished":false,"replayAllowed":false,"authority":"user-authorized-2026-11-18","recordedAt":"2026-11-18T00:00:00+08:00","originalSha256":"a".repeat(64),"original":{"schema":1,"identity":[7,"ns_300"],"state":"pending","operationId":"old","before":{"counter":1}}})}
    #[test]fn abandonment_never_claims_settlement_or_replay_and_binds_old_operation(){
        let terminal=ended();let mut value=terminal["original"].clone();value["state"]=json!(DISPOSITION);value["administrativeDisposition"]=terminal.clone();
        assert!(operation(&value,"state",7,"ns_300"));assert!(!operation(&value,"state",8,"ns_300"));
        for key in ["settlementEstablished","replayAllowed"] {let mut changed=value.clone();changed["administrativeDisposition"][key]=json!(true);assert!(!operation(&changed,"state",7,"ns_300"));}
        let mut changed=value.clone();changed["before"]["counter"]=json!(2);assert!(!operation(&changed,"state",7,"ns_300"));
        assert_eq!(value["operationId"],"old");assert_eq!(value["administrativeDisposition"]["original"]["state"],"pending");
    }
    #[test]fn archive_validates_each_terminal_without_converting_old_token(){
        let terminal=ended();let value=json!({"administrativeDispositions":[terminal]});assert_eq!(archives(&value).unwrap()[0]["state"],"pending");
        assert!(archives(&json!({"administrativeDispositions":[]})).is_err());
        assert!(archives(&json!({"administrativeDispositions":[{"disposition":DISPOSITION}]})).is_err());
    }
}
