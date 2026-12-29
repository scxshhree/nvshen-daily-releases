//! Previously accounted Python debits are evidence only for *other* actions.
//! Never change a receipt, authorize its replay, or forgive a pending entry.
use super::{Connection, Error, Journal};
use std::collections::BTreeSet;

// A prior activation already charged at its maximum is unrelated to a new
// non-pass action. It is NOT expired and must never authorize another activation.
pub(crate) fn unrelated_daily_debits(db:&Connection,identity:&str,day:i64)->Result<BTreeSet<String>,Error>{
    let mut ids=archived_debits(db,identity,day)?;
    if !Journal::exists(db,"entries")? || !Journal::exists(db,"resolution_audit")? {return Ok(ids);}
    // Even at the start of this server day the audit must be over 24h old.
    // Only unrelated daily actions use this evidence; no dispatch is replayed.
    let mut dispatch=db.prepare("SELECT e.id FROM entries e JOIN resolution_audit a
        ON a.entry_id=e.id AND a.identity=e.identity AND a.reserved=e.reserved
        WHERE e.identity=?1 AND e.category='dispatch' AND e.state='accounted'
          AND e.reserved=30 AND e.spent=30 AND e.income=0
          AND e.day=(e.created+28800)/86400 AND e.day<?2
          AND e.created<=e.updated AND e.updated=a.created AND e.updated<(?2-1)*86400-28800
          AND a.original_state='pending' AND a.resolution='accounted'
          AND length(trim(a.evidence))>0").map_err(|_|Error::Storage)?;
    for id in dispatch.query_map(rusqlite::params![identity,day],|r|r.get::<_,String>(0)).map_err(|_|Error::Storage)? {
        ids.insert(id.map_err(|_|Error::Storage)?);
    }
    let mut sql=db.prepare("SELECT e.id FROM entries e JOIN resolution_audit a
        ON a.entry_id=e.id AND a.identity=e.identity AND a.reserved=e.reserved
        WHERE e.identity=?1 AND e.day<?2 AND e.category='pass' AND e.state='accounted'
          AND e.day=(e.created+28800)/86400 AND e.reserved BETWEEN 1 AND 150
          AND e.spent=e.reserved AND e.income=0 AND e.created<=e.updated AND e.updated=a.created
          AND (e.updated+28800)/86400<?2 AND a.original_state='pending' AND a.resolution='accounted'
          AND substr(a.evidence,1,23)='pass-activation-max-v1:' AND length(a.evidence)=87
          AND substr(a.evidence,24) NOT GLOB '*[^0-9a-f]*'").map_err(|_|Error::Storage)?;
    for id in sql.query_map(rusqlite::params![identity,day],|row|row.get::<_,String>(0)).map_err(|_|Error::Storage)? {
        ids.insert(id.map_err(|_|Error::Storage)?);
    }
    Ok(ids)
}

pub(crate) fn archived_debits(db: &Connection, identity: &str, day: i64) -> Result<BTreeSet<String>, Error> {
    let mut ids=BTreeSet::new();
    if !Journal::exists(db,"entries")? || !Journal::exists(db,"resolution_audit")? {return Ok(ids);}
    let sources = [
        ("historical_debit_archives", "a.category=e.category AND a.original_updated=e.updated AND length(trim(a.authority))>0"),
        ("expired_pass_archives", "e.category='pass' AND a.original_state='accounted' AND length(a.receipt_hash)=64 AND a.receipt_hash NOT GLOB '*[^0-9a-f]*'"),
        ("expired_dispatch_archives", "e.category='dispatch' AND e.reserved=30 AND a.original_updated=e.updated"),
    ];
    for (table,condition) in sources {
        if !Journal::exists(db,table)? {continue;}
        let sql=format!("SELECT e.id FROM main.entries e
          JOIN main.resolution_audit r ON r.entry_id=e.id AND r.identity=e.identity AND r.reserved=e.reserved
          JOIN main.{table} a ON a.id=e.id AND a.identity=e.identity AND a.day=e.day AND a.reserved=e.reserved
          WHERE e.identity=?1 AND e.day<?2 AND e.day=(e.created+28800)/86400
            AND e.category IN ('quickbattle','pass','dispatch','guildboss','stargod','other')
            AND e.state='accounted' AND e.reserved>0 AND e.spent=e.reserved AND e.income=0
            AND r.original_state='pending' AND r.resolution='accounted' AND length(trim(r.evidence))>0
            AND e.created<=r.created AND r.created<=e.updated AND e.updated<=a.archived_at
            AND ({condition})");
        let mut statement=db.prepare(&sql).map_err(|_|Error::Storage)?;
        let rows=statement.query_map(rusqlite::params![identity,day],|row|row.get::<_,String>(0)).map_err(|_|Error::Storage)?;
        for row in rows {ids.insert(row.map_err(|_|Error::Storage)?);}
    }
    Ok(ids)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labyrinth_archives_require_the_exact_audited_prior_day_charge() {
        let db=Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE entries(id,identity,day,category,reserved,spent,income,state,created,updated);
            CREATE TABLE resolution_audit(entry_id,identity,original_state,resolution,reserved,evidence,created);
            CREATE TABLE historical_debit_archives(id,identity,day,category,reserved,original_updated,archived_at,authority);
            INSERT INTO entries VALUES ('q','a',1,'quickbattle',50,50,0,'accounted',86400,86500);
            INSERT INTO historical_debit_archives VALUES ('q','a',1,'quickbattle',50,86500,86600,'archive');").unwrap();
        let clear=|day|archived_debits(&db,"a",day).unwrap().contains("q");
        assert!(!clear(2));
        db.execute_batch("INSERT INTO resolution_audit VALUES ('q','a','pending','accounted',50,'max',86500);").unwrap();
        assert!(clear(2));assert!(!clear(1));
        assert!(archived_debits(&db,"b",2).unwrap().is_empty());
        db.execute_batch("UPDATE historical_debit_archives SET reserved=20").unwrap();assert!(!clear(2));
        db.execute_batch("UPDATE historical_debit_archives SET reserved=50;UPDATE entries SET state='pending'").unwrap();assert!(!clear(2));
    }
}
