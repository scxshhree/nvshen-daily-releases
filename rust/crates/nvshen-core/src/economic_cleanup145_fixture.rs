//! Test-only child of economic::recruit. Mutates actual produced history, never a live permit.
use super::*;

#[cfg(all(test,windows))]
pub(crate) fn coherent_omit_cleanup_wallet_update145(path:&std::path::Path)->Result<Value,Error> {
    let db=Connection::open(path).map_err(|_|Error::Storage)?;
    let (id,raw):(String,String)=db.query_row("SELECT id,before_json FROM recruit_cleanup_attempts_v1 WHERE state='wire_entered'",
        [],|row|Ok((row.get(0)?,row.get(1)?))).map_err(|_|Error::Storage)?;
    let mut before:Before=decode(&raw)?;
    let original=&mut before.original_before["rechecked"];
    let baseline=original["walletBase"].clone();
    let updates=original["walletUpdates"].as_array_mut().ok_or(Error::Storage)?;
    let index=updates.iter().rposition(|packet|packet["command"]==10305).ok_or(Error::Storage)?;
    if index+1!=updates.len() {return Err(Error::Storage);}
    let omitted=updates.remove(index);
    let mut projection=crate::assets::Snapshot::full(baseline["sequence"].as_u64().ok_or(Error::Storage)?,
        Some(baseline["data"].clone()));
    for packet in updates.iter() {
        let sequence=packet["sequence"].as_u64().ok_or(Error::Storage)?;
        match packet["command"].as_u64() {
            Some(10302)=>projection=crate::assets::Snapshot::full(sequence,Some(packet["data"].clone())),
            Some(10305)=>projection.apply(sequence,Some(&packet["data"])),_=>return Err(Error::Storage),
        }
    }
    original["wallet"]=projection.data.ok_or(Error::Storage)?;
    if !original["frames"].as_array().ok_or(Error::Storage)?.iter().any(|packet|packet==&omitted) {
        return Err(Error::Storage);
    }
    // Before's exact typed field order and every original phase header are retained.
    let before_json=encode(&before)?;let before_hash=before.hash()?;
    for column in ["handoff_json","wire_json","ack_json","known_json","terminal_json"] {
        let raw:Option<String>=db.query_row(&format!("SELECT {column} FROM recruit_cleanup_attempts_v1 WHERE id=?"),
            [&id],|row|row.get(0)).map_err(|_|Error::Storage)?;
        if let Some(raw)=raw {
            let mut phase:Phase=decode(&raw)?;phase.before_sha256=before_hash.clone();
            db.execute(&format!("UPDATE recruit_cleanup_attempts_v1 SET {column}=? WHERE id=?"),
                params![encode(&phase)?,id]).map_err(|_|Error::Storage)?;
        }
    }
    db.execute("UPDATE recruit_cleanup_attempts_v1 SET before_json=? WHERE id=?",params![before_json,id])
        .map_err(|_|Error::Storage)?;
    Ok(json!({"attempt":id,"omittedSequence":omitted["sequence"],"stillInFrames":true,"coherentlyResealed":true}))
}
