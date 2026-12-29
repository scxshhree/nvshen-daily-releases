//! Child of economic::recruit: same original database, schema and pending scanners.
use super::*;
use crate::transport::recruit_native_read::cleanup::{self as native,CleanupAck,CleanupCheck,
    CleanupKnown,CleanupOwner,CleanupPublication,CleanupPublicationCheck,CleanupUnsent,CleanupWire};

impl Before {
    fn from_cleanup(check:&mut CleanupCheck<'_>)->Result<Self,Error> {
        check.recheck().map_err(|e|{native_error(e)})?;
        let owner=check.owner();
        let before=Self {schema:1,family:"cleanup".into(),journal:owner.journal_path().into(),
            account:owner.account().into(),channel:owner.channel().into(),rid:owner.rid(),server:owner.server().into(),
            run:owner.run_id().simple().to_string(),attempt:owner.attempt_id().simple().to_string(),
            timestamp:owner.timestamp().map_err(native_error)?,day:owner.day().map_err(native_error)?,
            source:owner.source_evidence().map_err(native_error)?,original_before:owner.before_evidence().map_err(native_error)?,
            proposal:owner.selection_evidence(),command:11076,request:owner.values(),
            body:Codec::bundled().map_err(|_|Error::Proof)?.encode(11076,&owner.values()).map_err(|_|Error::Proof)?,
            clock:Fact::capture(owner.clock_packet().map_err(native_error)?)?,wallet:Some(Fact::capture(owner.wallet_packet())?),
            amount:0,policy:None};
        before.validate().map_err(|e|{e})?;
        check.recheck().map_err(|e|{native_error(e)})?;
        Ok(before)
    }
}

// Historical replay only: borrow the immutable large native record instead of
// cloning it into a second Value tree. This header uses exactly the original
// Before field serializers, omitting only the separately borrowed record.
#[derive(Serialize)]
struct CleanupReplayHeader<'a> {
    schema:u8,family:&'a str,journal:&'a std::path::Path,account:&'a str,channel:&'a str,rid:u32,server:&'a str,
    run:&'a str,attempt:&'a str,timestamp:i64,day:i64,source:&'a Value,proposal:&'a Value,
    command:u16,request:&'a Value,body:&'a [u8],clock:&'a Fact,wallet:Option<&'a Fact>,amount:u32,policy:Option<&'a Value>,
}
pub(super) fn cleanup_replay_header(before:&Before)->Result<Value,Error> {
    #[cfg(test)]
    let _deep_header=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.cleanup-header-value");
    serde_json::to_value(CleanupReplayHeader {schema:before.schema,family:&before.family,journal:&before.journal,
        account:&before.account,channel:&before.channel,rid:before.rid,server:&before.server,run:&before.run,attempt:&before.attempt,
        timestamp:before.timestamp,day:before.day,source:&before.source,proposal:&before.proposal,command:before.command,
        request:&before.request,body:&before.body,clock:&before.clock,wallet:before.wallet.as_ref(),amount:before.amount,policy:before.policy.as_ref()})
        .map_err(|_|Error::Storage)
}
pub(super) fn validate_before(before:&Before)->Result<(),Error> {
    native::validate_persisted_cleanup_record(&cleanup_replay_header(before)?,&before.original_before,
        None,None,None,None,None).map_err(|_|Error::Storage)
}
pub(super) fn validate_row(row:&Row)->Result<(),Error> {
    #[cfg(test)]
    let _deep_native_row=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.cleanup-native-replay");
    if row.before.family!="cleanup" || row.debit_id.is_some() {return Err(Error::Storage);}
    let phase=|phase:&Option<Phase>|phase.as_ref().map(serde_json::to_value).transpose().map_err(|_|Error::Storage);
    let handoff=phase(&row.handoff)?;let wire=phase(&row.wire)?;let ack=phase(&row.ack)?;let known=phase(&row.known)?;
    let complete=row.terminal.as_ref().filter(|terminal|terminal.phase=="complete")
        .map(serde_json::to_value).transpose().map_err(|_|Error::Storage)?;
    if let Some(terminal)=&row.terminal {
        if terminal.phase=="not_sent" && terminal.facts!=json!({"wireNeverEntered":true}) {return Err(Error::Storage);}
    }
    native::validate_persisted_cleanup_record(&cleanup_replay_header(&row.before)?,&row.before.original_before,
        handoff.as_ref(),wire.as_ref(),ack.as_ref(),known.as_ref(),complete.as_ref()).map_err(|_|Error::Storage)
}
impl Journal {
    pub(crate) fn expire_unwired_recruit(&self, now:i64, day:i64) -> Result<usize,Error> {
        self.checked_paths()?;
        if !self.path.try_exists().map_err(|_|Error::Storage)? {return Ok(0);}
        let owner=self.role_owner.as_ref().ok_or(Error::Proof)?;
        self.database(|db| {
            let mut count=0;
            for row in scoped_rows(db,Some(owner))? {
                let before=&row.before;
                let table=if before.family=="cleanup" && before.command==11076 {CLEANUP}
                    else if before.is_no_diamond_daily() && before.command==23201 {DRAW}
                    else {continue;};
                if before.amount!=0
                    || before.identity()?!=self.identity || !owner.matches_role(before.rid,&before.server)
                    || before.journal!=self.path || before.day>day || now.saturating_sub(before.timestamp)<600
                    || !matches!(row.state.as_str(),"reserved"|"handed") || row.debit_id.is_some()
                    || row.wire.is_some() || row.ack.is_some() || row.known.is_some() || row.terminal.is_some() {continue;}
                // The actor requires a committed wire_entered state before writing to the socket.
                let phase=Phase {attempt:before.attempt.clone(),before_sha256:before.hash()?,
                    request_sha256:digest(&before.body),phase:"not_sent".into(),facts:json!({"wireNeverEntered":true})};
                count+=db.execute(&format!("UPDATE {table} SET state='not_sent',terminal_json=?,
                    version=version+1,updated=MAX(updated,?) WHERE id=? AND identity=? AND state=? AND version=?
                    AND before_json=? AND wire_json IS NULL AND ack_json IS NULL AND known_json IS NULL
                    AND terminal_json IS NULL AND debit_id IS NULL AND updated<=?"),
                    params![encode(&phase)?,now,before.attempt,self.identity,row.state,row.version,row.before_json,now-600])
                    .map_err(|_|Error::Storage)?;
            }
            if count!=0 {scoped_rows(db,Some(owner))?;}
            Ok(count)
        })
    }
    pub(crate) fn reserve_recruit_cleanup(&self,check:&mut CleanupCheck<'_>,unsent:&CleanupUnsent)->Result<CleanupPermit,Error> {
        let before=Before::from_cleanup(check)?;
        let owner=check.owner().clone();
        if self.identity!=before.identity()? || self.path!=before.journal {return Err(Error::Changed);}
        self.check_bound_role(before.rid,&before.server)?;
        let before_json=encode(&before)?;
        let prepared_hash=before.hash()?; owner.bind_prepared_hash(&prepared_hash).map_err(native_error)?;
        #[cfg(all(test,windows))]
        native::test_sql_hook(native::SqlPoint::Reserve);
        let mut inserted=false;
        let outcome=self.recruit_database_with_connection(TransactionBehavior::Immediate,|original_db|{
            if !owner.same(check.owner()) {return Err(Error::Proof);}
            check.recheck_in(original_db).map_err(native_error)
        },|db|{
            let day=owner.budget_quote().free_daily_day().map_err(native_error)?;
            foreign_in(db,self,day).inspect_err(|e|eprintln!("伙伴清理：跨玩法检查 {day:?} {e}"))?;
            super::preflight::check_read_in(db,&owner.budget_quote()).inspect_err(|e|eprintln!("伙伴清理：预算检查 {e}"))?;
            let now=chrono::Utc::now().timestamp();
            db.execute("INSERT INTO recruit_cleanup_attempts_v1 VALUES
                (?,?,?,?,?,?,'reserved',NULL,NULL,NULL,NULL,NULL,NULL,0,?,?)",
                params![before.attempt,self.identity,before.role_key()?,before.day,before.run,before_json,now,now])
                .map_err(|_|Error::Storage)?;
            inserted=true;
            Ok(())
        });
        let mut permit=CleanupPermit {journal:self.clone(),owner,before,before_json,prepared_hash,version:0};
        if let Err(error)=outcome {
            // A post-commit check can fail after the reservation became durable.
            // not_sent checks the exact row and witness; a rollback leaves no row to update.
            if inserted && permit.owner.stale_unsent_reservation() && permit.not_sent(unsent).is_err() {
                eprintln!("伙伴清理：预约未能确认收尾，保留原始错误");
            }
            return Err(error);
        }
        Ok(permit)
    }
}
pub(crate) struct CleanupPermit {journal:Journal,owner:CleanupOwner,before:Before,before_json:String,prepared_hash:String,version:u32}
impl CleanupPermit {
    pub(crate) fn before_sha256(&self)->Result<String,Error> {Ok(self.prepared_hash.clone())}
    fn original(&self,owner:&CleanupOwner)->Result<(),Error> {
        if !self.owner.same(owner) || self.before.attempt!=owner.attempt_id().simple().to_string() {return Err(Error::Proof);}
        owner.original().map_err(native_error)
    }
    fn update(&mut self,final_write:bool,mut check:impl FnMut()->Result<(),Error>,
        change:impl FnOnce(&mut Row)->Result<(),Error>)->Result<(),Error> {
        self.update_with_connection(final_write,|_|check(),change)
    }
    fn update_with_connection(&mut self,final_write:bool,
        check:impl FnMut(Option<&Connection>)->Result<(),Error>,
        change:impl FnOnce(&mut Row)->Result<(),Error>)->Result<(),Error> {
        #[cfg(test)]
        let _deep_update=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.cleanup-update");
        let journal=self.journal.clone();let version=self.version;
        journal.recruit_database_with_rows(if final_write {TransactionBehavior::Exclusive}else{TransactionBehavior::Immediate},check,|db,validated|{
            self.owner.original().map_err(native_error)?;
            let mut row=validated.into_iter().find(|row|row.before.attempt==self.before.attempt).ok_or(Error::Changed)?;
            if row.before.family!="cleanup" || row.before_json!=self.before_json || row.version!=version || !row.pending() {
                return Err(Error::Changed);
            }
            change(&mut row)?;
            if row.wire.is_some() && row.ack.is_none() || row.state=="handed" {
                super::preflight::check_read_in(db,&self.owner.budget_quote())?;
            }
            let changed=db.execute("UPDATE recruit_cleanup_attempts_v1
                SET state=?,handoff_json=?,wire_json=?,ack_json=?,known_json=?,terminal_json=?,
                version=version+1,updated=MAX(updated,?)
                WHERE id=? AND identity=? AND before_json=? AND version=? AND terminal_json IS NULL",
                params![row.state,row.handoff.as_ref().map(encode).transpose()?,row.wire.as_ref().map(encode).transpose()?,
                    row.ack.as_ref().map(encode).transpose()?,row.known.as_ref().map(encode).transpose()?,
                    row.terminal.as_ref().map(encode).transpose()?,chrono::Utc::now().timestamp(),self.before.attempt,
                    journal.identity,self.before_json,version]).map_err(|_|Error::Storage)?;
            if changed!=1 {return Err(Error::Changed);}Ok(())
        })?;
        self.version=version.checked_add(1).ok_or(Error::Changed)?;
        Ok(())
    }
    pub(crate) fn handoff(&mut self,check:&mut CleanupCheck<'_>)->Result<(),Error> {
        self.original(check.owner())?;
        let owner=self.owner.clone();
        let phase=Phase {attempt:self.before.attempt.clone(),before_sha256:self.prepared_hash.clone(),
            request_sha256:digest(&self.before.body),phase:"handed".into(),facts:json!({"before1197":true})};
        #[cfg(all(test,windows))]
        native::test_sql_hook(native::SqlPoint::Handoff);
        self.update_with_connection(false,|original_db|{
            if !owner.same(check.owner()) {return Err(Error::Proof);}check.recheck_in(original_db).map_err(native_error)
        },|row|{
            if row.state!="reserved" {return Err(Error::Changed);}
            row.handoff=Some(phase);row.state="handed".into();Ok(())
        })
    }
    pub(crate) fn wire_entered(&mut self,witness:&CleanupWire)->Result<(),Error> {
        #[cfg(test)]
        let _deep_wire_entered=crate::transport::recruit_native_read::cleanup::cost_subspan("sql.cleanup-wire-entered");
        self.original(witness.original_owner())?;
        let phase=Phase::from_witness(witness.evidence().map_err(native_error)?,&self.before,"wire_entered")?;
        #[cfg(all(test,windows))]
        native::test_sql_hook(native::SqlPoint::Wire);
        self.update(false,||witness.check().map_err(native_error),|row|{
            if row.state!="handed" {return Err(Error::Changed);}
            row.wire=Some(phase);row.state="wire_entered".into();Ok(())
        })
    }
    pub(crate) fn ack(&mut self,witness:&CleanupAck)->Result<(),Error> {
        self.original(witness.original_owner())?;
        let phase=Phase::from_witness(witness.evidence().map_err(native_error)?,&self.before,"ack")?;
        self.update(false,||witness.check().map_err(native_error),|row|{
            if row.state!="wire_entered" {return Err(Error::Changed);}
            row.ack=Some(phase);row.state="ack".into();Ok(())
        })
    }
    pub(crate) fn known(&mut self,witness:&CleanupKnown)->Result<(),Error> {
        self.original(witness.original_owner())?;
        let phase=Phase::from_witness(witness.evidence().map_err(native_error)?,&self.before,"known")?;
        self.update(false,||witness.check().map_err(native_error),|row|{
            if row.state!="ack" {return Err(Error::Changed);}
            row.known=Some(phase);row.state="known".into();Ok(())
        })
    }
    pub(crate) fn finish(&mut self,witness:&CleanupPublication,check:&mut CleanupPublicationCheck<'_>)->Result<(),Error> {
        self.original(witness.original_owner())?;
        let phase=Phase::from_witness(witness.evidence().map_err(native_error)?,&self.before,"complete")?;
        #[cfg(all(test,windows))]
        native::test_sql_hook(native::SqlPoint::Final);
        self.update(true,||{witness.check().map_err(native_error)?;check.recheck(witness).map_err(native_error)},|row|{
            if row.state!="known" {return Err(Error::Changed);}
            row.terminal=Some(phase);row.state="complete".into();Ok(())
        })
    }
    pub(crate) fn not_sent(&mut self,witness:&CleanupUnsent)->Result<(),Error> {
        self.original(witness.original_owner())?;
        let phase=Phase::from_witness(witness.evidence().map_err(native_error)?,&self.before,"not_sent")?;
        self.update(false,||witness.check().map_err(native_error),|row|{
            if !["reserved","handed"].contains(&row.state.as_str()) || row.wire.is_some() || row.ack.is_some() || row.known.is_some() {
                return Err(Error::Proof);
            }
            row.terminal=Some(phase);row.state="not_sent".into();Ok(())
        })
    }
}

impl CleanupPermit {
    pub(crate) fn socket_current_in(&self,db:&Connection,owner:&CleanupOwner,floor:u64,serial:u64,body:&[u8],wire:&[u8])->Result<(),Error>{
        self.original(owner)?;self.journal.checked_paths()?;
        let values=scoped_rows(db,self.journal.role_owner.as_ref())?;let row=values.iter().find(|row|row.before.attempt==self.before.attempt).ok_or(Error::Changed)?;
        if row.before.family!="cleanup"||row.before_json!=self.before_json||row.before.as_ref()!=&self.before||row.version!=self.version||row.state!="wire_entered"||row.ack.is_some()||row.terminal.is_some(){return Err(Error::Changed);}
        let expected=Phase::from_witness(owner.socket_wire_evidence(floor,serial,body,wire).map_err(native_error)?,&self.before,"wire_entered")?;
        if row.wire.as_ref().map(encode).transpose()?.as_deref()!=Some(encode(&expected)?.as_str()){return Err(Error::Changed);}
        let free_day=owner.budget_quote().free_daily_day().map_err(native_error)?;
        super::foreign_cleanup_socket(db,&self.journal.ticket_draw_scope(free_day),owner)?;
        super::preflight::check_read_in(db,&owner.budget_quote()).inspect_err(|e|eprintln!("伙伴清理：预算检查 {e}"))?;
        self.owner.original().map_err(native_error)?;self.journal.checked_paths()
    }
}
