//! A later authenticated observation can reconcile a donation without replaying it.
use super::*;

pub(super) fn acknowledged(event:&Resolution)->bool {
    let Resolution::Unknown{evidence,..}=event else{return false};
    evidence["phase"]=="unknown-tail" && evidence["command"]==13524
        && matches!((evidence["wireCursor"].as_u64(),evidence["ackCursor"].as_u64()),(Some(w),Some(a)) if w>0 && a>w)
}

pub(super) fn validate(quote:&Quote, after:&Value, at:i64)->Result<(),Error>{
    let Action::DonateCoin{guild}=&quote.action else{return Err(Error::Proof)};
    if at<=quote.server_time || crate::spending::server_day(at).ok()!=Some(quote.day){return Err(Error::Proof);}
    let before=&quote.before;
    for sample in [before,after] {
        let role=&sample["business"]["role10301"]["data"];
        let panel=&sample["business"]["guild13518"]["data"];
        if role["rid"]!=quote.role.rid || role["srv_id"]!=quote.role.server || role["name"]!=quote.role.name
            || role["gid"]!=guild.id || role["gsrv_id"]!=guild.server || panel["gid"]!=guild.id || panel["gsrv_id"]!=guild.server {
            return Err(Error::Proof);
        }
        let coin=&sample["resources"]["coin"];
        if coin["sessionSha256"].as_str().is_none_or(|s|s.len()!=64) || !coin["lastInvalidation"].is_null()
            || coin["fullSequence"].as_u64().is_none_or(|v|v==0) || coin["coinSequence"]!=coin["fullSequence"]
            || coin["events"].as_array().is_none_or(|v|v.len()!=1 || v[0]["full"]!=true || v[0]["value"]!=coin["coin"] || v[0]["sequence"]!=coin["fullSequence"]) {return Err(Error::Proof);}
    }
    let old=&before["resources"]["coin"];let new=&after["resources"]["coin"];
    let start=old["coin"].as_u64().ok_or(Error::Proof)?;
    if old["sessionSha256"]==new["sessionSha256"] || start.checked_sub(20000).ok_or(Error::Proof)?!=new["coin"].as_u64().ok_or(Error::Proof)? {return Err(Error::Proof);}
    let mut expected=before["business"]["donation"]["protected"].clone();
    if expected["ownCounts"]!=json!([0,0,0]) {return Err(Error::Proof);}
    expected["ownCounts"]=json!([1,0,0]);
    if expected!=after["business"]["donation"]["protected"] {return Err(Error::Proof);}
    Ok(())
}
impl Journal {
    fn outstanding_donation(&self,db:&Connection,day:i64)->Result<Option<Record>,Error>{
        if !Self::exists(db,"economic_actions")? {return Ok(None);}
        let mut rows=Self::records_after_shared_history(db,&self.identity)?.into_iter()
            .filter(|r| r.quote.day==day && matches!(r.quote.action,Action::DonateCoin{..}) && r.state!=State::NotSent && r.state!=State::Rejected);
        let Some(row)=rows.next() else{return Ok(None)};
        if rows.next().is_some(){return Err(Error::Pending);}
        if row.state==State::Confirmed{return Ok(None);}
        self.check_bound_role(row.quote.role.rid,&row.quote.role.server)?;
        if row.state!=State::Attempted || !row.resolutions.last().is_some_and(acknowledged){return Err(Error::Pending);}
        Ok(Some(row))
    }
    pub(crate) fn donation_to_recheck(&self,day:i64)->Result<Option<String>,Error>{
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(None);}
        let db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        Ok(self.outstanding_donation(&db,day)?.map(|r|r.id))
    }
    pub(crate) fn verify_donation_login(&self,id:&str,day:i64,at:i64,observed:&crate::transport::DonationObservation,
        check:impl Fn()->Result<(),String>)->Result<(),Error>{
        let after=crate::donation::login_readback(observed).map_err(|_|Error::Proof)?;
        check().map_err(|_|Error::Changed)?;
        self.database(|db|{
            let mut row=self.outstanding_donation(db,day)?.filter(|r|r.id==id).ok_or(Error::Changed)?;
            let proof=TerminalProof::DonationReadback{binding:ProofBinding::new(&row.quote)?,after,at};
            row.resolutions.push(proof.resolution());
            history(&row.quote,State::Confirmed,Some(&proof),&row.resolutions)?;
            let terminal=evidence(&serde_json::to_value(&proof).map_err(|_|Error::Proof)?)?;
            let audit=encode(&row.resolutions,MAX_QUOTE)?;
            check().map_err(|_|Error::Changed)?;
            if db.execute("UPDATE economic_actions SET state='confirmed',after_json=?,resolution_json=?,updated=MAX(updated,?) WHERE id=? AND identity=? AND day=? AND state='attempted' AND after_json IS NULL AND quote_json=?",
                params![terminal,audit,chrono::Utc::now().timestamp(),id,self.identity,day,row.quote_json]).map_err(|_|Error::Storage)?!=1 {return Err(Error::Changed);}
            Self::records_after_shared_history(db,&self.identity)?;
            check().map_err(|_|Error::Changed)
        })
    }
}