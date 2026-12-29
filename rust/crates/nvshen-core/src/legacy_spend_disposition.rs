//! Truthful administrative closure for original quick/stone/supplement attempts.
//! The retained original is evidence, never settlement or replay authority.
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::NaiveDate;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub(crate) const TERMINAL: &str = "abandonedUnknownNotConfirmed";
fn bad() -> String { "原消费行政终态、身份或原尝试证据不符，未重发".into() }
fn digest(raw: &[u8]) -> String { format!("{:x}", Sha256::digest(raw)) }

pub(crate) fn validate(receipt:&Value,module:&str,rid:u32,server:&str)->Result<Option<i64>,String>{
    let Some(rows)=receipt.get("administrativeTerminations") else{return Ok(None)};
    let rows=rows.as_array().filter(|rows|rows.len()<=10000).ok_or_else(bad)?;
    let mut latest=None;
    let mut keys=BTreeSet::new();
    for row in rows {
        if row["schema"]!=1||row["disposition"]!=TERMINAL||row["settlementEstablished"]!=false
            ||row["historicalReplayAllowed"]!=false||row["replayAllowed"]!=false
            ||row["module"]!=module||row["role"]!=json!([rid,server])
            ||row["resolvedAt"].as_u64().is_none_or(|at|at==0)
            ||row["reason"].as_str().is_none_or(str::is_empty){return Err(bad());}
        let encoded=row["originalBytesBase64"].as_str().ok_or_else(bad)?;
        if encoded.len()>256*1024*1024{return Err(bad());}
        let raw=STANDARD.decode(encoded).map_err(|_|bad())?;
        let old:Value=serde_json::from_slice(&raw).map_err(|_|bad())?;
        let hash=digest(&raw);
        let key=digest(format!("{module}:{hash}").as_bytes());
        if old!=row["originalReceipt"]||old["schema"]!=1||row["originalSha256"]!=hash
            ||row["operationKey"]!=key||!keys.insert(key){return Err(bad());}
        let role_key=if module=="stonedun"{"role"}else{"identity"};
        let identity=old[role_key].as_array().filter(|identity|identity.len()>=2).ok_or_else(bad)?;
        if identity[0]!=rid||identity[1]!=server{return Err(bad());}
        let day=if module=="activity-supplement"{
            if identity.len()!=4||identity[2]!=module||old["state"]!="pending"
                ||old["history"].as_array().is_none()||row["originalPending"]!=old{return Err(bad());}
            if receipt["state"]!=TERMINAL||receipt["settlementEstablished"]!=false
                ||receipt["historicalReplayAllowed"]!=false||receipt["replayAllowed"]!=false{return Err(bad());}
            for (name,value) in old.as_object().ok_or_else(bad)? {
                if name!="state"&&name!="administrativeTerminations"&&receipt.get(name)!=Some(value){return Err(bad());}
            }
            identity[3].as_i64().filter(|day|*day>=0).ok_or_else(bad)?
        }else if module=="quickbattle"||module=="stonedun"{
            if identity.len()!=2||!old["pending"].is_object()||row["originalPending"]!=old["pending"]
                ||old["pending"]["cost"]!=if module=="quickbattle"{50}else{100}{return Err(bad());}
            let prefix=old["confirmed"].as_array().ok_or_else(bad)?;
            if !receipt["confirmed"].as_array().ok_or_else(bad)?.starts_with(prefix){return Err(bad());}
            if module=="quickbattle"{
                let day=old["pending"]["day"].as_str().ok_or_else(bad)?;
                let parsed=NaiveDate::parse_from_str(day,"%Y-%m-%d").map_err(|_|bad())?;
                if parsed.format("%Y-%m-%d").to_string()!=day{return Err(bad());}
                parsed.signed_duration_since(NaiveDate::from_ymd_opt(1970,1,1).ok_or_else(bad)?).num_days()
            }else{old["pending"]["day"].as_i64().filter(|day|*day>=0).ok_or_else(bad)?}
        }else{return Err(bad());};
        latest=Some(latest.map_or(day,|previous:i64|previous.max(day)));
    }
    Ok(latest)
}

pub(crate) fn require_new_day(latest:Option<i64>,day:i64)->Result<(),String>{
    if day<0||latest.is_some_and(|previous|day<=previous){return Err("原日消费尝试已终止，禁止恢复或重放；须重新查询当前状态".into());}
    Ok(())
}

#[cfg(test)]
pub(crate) fn test_closed(old:&Value,module:&str)->Value{
    let bytes=serde_json::to_vec_pretty(old).unwrap();let hash=digest(&bytes);
    let role=if module=="stonedun"{old["role"].clone()}else{json!([old["identity"][0],old["identity"][1]])};
    let pending=if module=="activity-supplement"{old.clone()}else{old["pending"].clone()};
    let mut current=old.clone();
    if module=="activity-supplement"{current["state"]=json!(TERMINAL);current["settlementEstablished"]=json!(false);
        current["historicalReplayAllowed"]=json!(false);current["replayAllowed"]=json!(false);
    }else{current["pending"]=Value::Null;}
    current["administrativeTerminations"]=json!([{"schema":1,"disposition":TERMINAL,"settlementEstablished":false,
        "historicalReplayAllowed":false,"replayAllowed":false,"module":module,"role":role,
        "resolvedAt":1794931200u64,"reason":"user authorized historical closure","originalReceipt":old,
        "originalPending":pending,"originalBytesBase64":STANDARD.encode(bytes),"originalSha256":hash,
        "operationKey":digest(format!("{module}:{hash}").as_bytes())}]);current
}

#[cfg(test)]
mod tests{
    use super::*;
    fn closed(module:&str)->Value{
        let mut old=json!({"schema":1,"pending":{"day":20759,"cost":100,"unknown":[1,2]},"confirmed":[{"prefix":"kept"}]});
        old[if module=="stonedun"{"role"}else{"identity"}]=json!([7,"ns_300"]);
        if module=="quickbattle"{old["pending"]["day"]=json!("2026-11-01");old["pending"]["cost"]=json!(50);}
        let bytes=serde_json::to_vec(&old).unwrap();let hash=digest(&bytes);
        let mut current=old.clone();current["pending"]=Value::Null;
        current["administrativeTerminations"]=json!([{"schema":1,"disposition":TERMINAL,"settlementEstablished":false,
            "historicalReplayAllowed":false,"replayAllowed":false,"module":module,"role":[7,"ns_300"],
            "resolvedAt":1794931200u64,"reason":"user authorized historical closure","originalReceipt":old,
            "originalPending":old["pending"],"originalBytesBase64":STANDARD.encode(bytes),"originalSha256":hash,
            "operationKey":digest(format!("{module}:{hash}").as_bytes())}]);current
    }
    #[test]
    fn spend_disposition_preserves_prefix_and_blocks_original_day(){for module in ["quickbattle","stonedun"]{
        let receipt=closed(module);let day=validate(&receipt,module,7,"ns_300").unwrap().unwrap();
        assert!(require_new_day(Some(day),day).is_err());assert!(require_new_day(Some(day),day-1).is_err());
        assert!(require_new_day(Some(day),day+1).is_ok());assert_eq!(receipt["confirmed"][0]["prefix"],"kept");
        assert_eq!(receipt["administrativeTerminations"][0]["settlementEstablished"],false);
    }}
    #[test]
    fn spend_disposition_rejects_false_settlement_replay_rebinding_and_deleted_prefix(){
        for (key,value) in [("settlementEstablished",json!(true)),("replayAllowed",json!(true)),
            ("historicalReplayAllowed",json!(true)),("role",json!([8,"ns_300"])),("operationKey",json!("forged")),
            ("originalSha256",json!("forged")),("originalPending",json!({"day":20760}))]{
            let mut receipt=closed("stonedun");receipt["administrativeTerminations"][0][key]=value;
            assert!(validate(&receipt,"stonedun",7,"ns_300").is_err(),"{key}");
        }
        let mut receipt=closed("stonedun");receipt["confirmed"]=json!([]);assert!(validate(&receipt,"stonedun",7,"ns_300").is_err());
    }
}
