//! Same original native owner plus actual read-only SQLite rows; no retry producer.
use super::*;
use crate::transport::recruit_native_read::attempt193::{Attempt193,NativeOwner193};

pub(crate) struct AttemptObservation193 {
    phase:&'static str,
    pending:bool,
    wire_possible:bool,
}
impl AttemptObservation193 {
    pub(crate) fn phase(&self)->&'static str {self.phase}
    pub(crate) fn pending(&self)->bool {self.pending}
    pub(crate) fn wire_possible(&self)->bool {self.wire_possible}
}

impl Before {
    fn retained_attempt193(attempt:&Attempt193)->Result<Self,Error> {
        attempt.original().map_err(native_error)?;
        let value=match attempt.native() {
            NativeOwner193::Draw(owner)=>Self {
                schema:1,family:"draw".into(),journal:owner.journal_path().into(),
                account:owner.account().into(),channel:owner.channel().into(),rid:owner.rid(),server:owner.server().into(),
                run:owner.run_id().simple().to_string(),attempt:owner.attempt_id().simple().to_string(),
                timestamp:owner.timestamp(),day:owner.day().map_err(native_error)?,
                source:owner.source_evidence(),original_before:owner.before_evidence(),proposal:owner.proposal().evidence(),
                command:23201,request:owner.proposal().request_values(),
                body:Codec::bundled().map_err(|_|Error::Proof)?.encode(23201,&owner.proposal().request_values()).map_err(|_|Error::Proof)?,
                clock:Fact::capture(owner.clock_packet())?,wallet:owner.wallet_packet().map(Fact::capture).transpose()?,
                amount:match owner.proposal().consumption() {
                    Consumption::Free {..}|Consumption::OwnedItem {..}|Consumption::Friendship {..}=>0,
                    paid if paid.paid_total()==Some(220)=>220,
                    _=>return Err(Error::Proof),
                },policy:owner.policy().map(|policy|policy.evidence()),
            },
            NativeOwner193::Cleanup(owner)=>Self {
                schema:1,family:"cleanup".into(),journal:owner.journal_path().into(),
                account:owner.account().into(),channel:owner.channel().into(),rid:owner.rid(),server:owner.server().into(),
                run:owner.run_id().simple().to_string(),attempt:owner.attempt_id().simple().to_string(),
                timestamp:owner.timestamp().map_err(native_error)?,day:owner.day().map_err(native_error)?,
                source:owner.source_evidence().map_err(native_error)?,original_before:owner.before_evidence().map_err(native_error)?,
                proposal:owner.selection_evidence(),command:11076,request:owner.values(),
                body:Codec::bundled().map_err(|_|Error::Proof)?.encode(11076,&owner.values()).map_err(|_|Error::Proof)?,
                clock:Fact::capture(owner.clock_packet().map_err(native_error)?)?,wallet:Some(Fact::capture(owner.wallet_packet())?),
                amount:0,policy:None,
            },
        };
        value.validate()?;
        Ok(value)
    }
}

impl Journal {
    pub(crate) fn observe_native_attempt193(&self,attempt:&Attempt193)->Result<AttemptObservation193,Error> {
        let expected=Before::retained_attempt193(attempt)?;
        if self.path!=expected.journal || self.identity!=expected.identity()? {return Err(Error::Changed);}
        self.check_bound_role(expected.rid,&expected.server)?;
        attempt.journal_current().map_err(native_error)?;
        self.checked_paths()?;
        let mut db=Connection::open_with_flags(&self.path,OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|Error::Storage)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|Error::Storage)?;
        let read=db.transaction_with_behavior(TransactionBehavior::Deferred).map_err(|_|Error::Storage)?;
        Journal::schema(&read)?;
        let rows=scoped_rows(&read,self.role_owner.as_ref())?;
        let matching=rows.iter().find(|row|row.before.attempt==expected.attempt);
        let observed=if let Some(row)=matching {
            if *row.before!=expected {return Err(Error::Changed);}
            let phase=match row.state.as_str() {
                "reserved"=>"reserved","handed"=>"handed","wire_entered"=>"wire_entered",
                "ack"=>"ack","known"=>"known","complete"=>"complete","not_sent"=>"not_sent",
                _=>return Err(Error::Storage),
            };
            AttemptObservation193 {phase,pending:row.pending(),wire_possible:(row.wire.is_some() && phase!="not_sent")||attempt.wire_possible()}
        } else {
            if attempt.wire_possible() {return Err(Error::Changed);}
            AttemptObservation193 {phase:"absent",pending:false,wire_possible:false}
        };
        attempt.journal_current().map_err(native_error)?;
        self.checked_paths()?;
        read.rollback().map_err(|_|Error::Storage)?;
        attempt.original().map_err(native_error)?;
        attempt.journal_current().map_err(native_error)?;
        self.checked_paths()?;
        Ok(observed)
    }
}
