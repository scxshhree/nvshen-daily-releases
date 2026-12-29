//! A reconnect cannot reconstruct the original socket. Keep the accepted ACK,
//! current server counters and exact wallet delta as a separate kind of proof.
use super::*;
use crate::login::gateway::Role;
const CHECKED:&str="dispatch-paid-refresh-rechecked-v1";
const ASSIGNED:&str="dispatch-assignment-rechecked-v1";
fn checked_kind(action:&Action)->Option<&'static str>{
    match action {
        Action::FreeRefresh23804=>Some("dispatch-free-refresh-rechecked-v1"),
        Action::DiamondRefresh23804{gold:30}=>Some(CHECKED),
        Action::Assignment23802{..}=>Some(ASSIGNED),
        _=>None,
    }
}

#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Checked {
    kind:String, receipt_id:String, progress:progress::Progress,
    orders:Value, wallet:Value, checked_at:i64,
}

impl Checked {
    fn validate(&self, before:&Before, id:&str)->Result<(),String>{
        if Some(self.kind.as_str())!=checked_kind(&before.action) || self.receipt_id!=id
            || self.progress.costs.is_some() {
            return Err("原派遣应答与当前核对项目不符".into());
        }
        self.progress.validate(before)?;
        before.native.check_dispatch_result(&before.selection.settings,&self.orders,&self.wallet,self.checked_at)
    }
}

pub(super) fn validate_terminal(raw:&str,before:&Before,id:&str)->Result<(),String>{
    if raw.len()>LIMIT {return Err(error());}
    let checked:Checked=serde_json::from_str(raw).map_err(|_|error())?;
    if serde_json::to_string(&checked).map_err(|_|error())?!=raw {return Err(error());}
    checked.validate(before,id)
}

pub(crate) struct AcceptedDispatch {
    receipt: ReceiptOrigin, before:Before, progress:progress::Progress,
}

// Acknowledged prior-day orders are historical observations, not proof of
// a wallet movement. Never turn them into a new budget or a paid completion.
pub(super) fn past_nonpaid(before:&Before,progress:&progress::Progress,day:i64)->bool {
    before.native.day()>0 && before.native.day()<day && progress.costs.is_none()
        && match &before.action {
            Action::TicketRefresh23804{base_id:10002,quantity:1} => true,
            Action::Assignment23802{..} => progress.has_independent_list(),
            _=>false,
        }
}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct PastAccepted {
    receipt_id:String, observed_day:i64, progress:progress::Progress,
}
pub(super) fn validate_past(raw:&str,before:&Before,id:&str)->Result<(),String> {
    let row:PastAccepted=serde_json::from_str(raw).map_err(|_|error())?;
    if row.receipt_id!=id || row.observed_day>47482 || !past_nonpaid(before,&row.progress,row.observed_day)
        || serde_json::to_string(&row).map_err(|_|error())?!=raw {return Err(error());}
    row.progress.validate(before)
}
impl AcceptedDispatch {
    pub(crate) fn is_past_nonpaid(&self,day:i64)->bool {past_nonpaid(&self.before,&self.progress,day)}
    pub(crate) fn archive_past(self,day:i64)->Result<(),String>{
        let receipt=self.receipt;
        let previous=self.progress.raw(&self.before)?;
        let terminal=serde_json::to_string(&PastAccepted{
            receipt_id:receipt.id.clone(),observed_day:day,progress:self.progress,
        }).map_err(|_|error())?;
        if terminal.len()>LIMIT{return Err(error());}
        validate_past(&terminal,&self.before,&receipt.id)?;
        receipt.database(|db|{
            storage::schema(db,false)?;
            storage::role_fence(db,&receipt.role_key,Some(&receipt.id))?;
            storage::require_progress_row(db,&receipt,"attempted",Some(&previous))?;
            if db.execute("UPDATE dispatch_claim_receipts_v1 SET state='past_accepted',after_json=?,updated=max(updated,?)
                WHERE id=? AND state='attempted' AND after_json=? AND day=?",
                params![terminal,chrono::Utc::now().timestamp(),receipt.id,previous,receipt.day]).map_err(|_|error())?!=1{return Err(error());}
            storage::validate_role_rows(db,&receipt.role_key,None)
        })
    }
    pub(crate) fn matches_recorded(&self, id:uuid::Uuid, day:i64)->bool {
        self.receipt.day==day && self.has_costs()
            && uuid::Uuid::parse_str(&self.receipt.id).ok()==Some(id)
            && !matches!(self.before.action,Action::DiamondRefresh23804{..})
    }
    pub(crate) fn has_costs(&self)->bool{self.progress.costs.is_some()}
    pub(crate) fn finish_recorded(self)->Result<(),String>{
        let receipt=self.receipt;
        let previous=self.progress.raw(&self.before)?;
        receipt.database(|db|{
            storage::schema(db,false)?;
            Journal::check(db,&receipt.identity,"dispatch")?;
            storage::role_fence(db,&receipt.role_key,Some(&receipt.id))?;
            storage::require_progress_row(db,&receipt,"attempted",Some(&previous))?;
            let terminal=completion::Completed::recovered_nonpaid(&self.before,&receipt.id,self.progress)?;
            if db.execute("UPDATE dispatch_claim_receipts_v1 SET state='confirmed',after_json=?,updated=max(updated,?)
                WHERE id=? AND state='attempted' AND after_json=?",params![terminal,chrono::Utc::now().timestamp(),receipt.id,previous])
                .map_err(|_|error())?!=1{return Err(error());}
            storage::require_progress_row(db,&receipt,"confirmed",Some(&terminal))?;
            storage::validate_role_rows(db,&receipt.role_key,None)
        })
    }
    pub(crate) fn is_assignment(&self)->bool {matches!(self.before.action,Action::Assignment23802{..})}
    pub(crate) fn is_free_refresh(&self)->bool {matches!(self.before.action,Action::FreeRefresh23804)}
    pub(crate) fn settle(self,gate:&crate::spending::Gate,orders:Value,wallet:Value,at:i64)->Result<(),String>{
        let receipt=self.receipt;
        let previous=self.progress.raw(&self.before)?;
        let result=Checked{kind:checked_kind(&self.before.action).ok_or_else(error)?.into(),receipt_id:receipt.id.clone(),progress:self.progress,orders,wallet,checked_at:at};
        result.validate(&self.before,&receipt.id)?;
        let terminal=serde_json::to_string(&result).map_err(|_|error())?;
        if terminal.len()>LIMIT{return Err(error());}
        let binding=finance::binding(&receipt)?;
        // Stable across attempts to finish the second commit. The full
        // reconnect observation belongs in the original reward journal.
        let proof=json!({"kind":CHECKED,"binding":binding,"receiptId":receipt.id,"spent":30,
            "grantsReplay":false,"progressHash":format!("{:x}",Sha256::digest(previous.as_bytes()))}).to_string();
        receipt.database(|db|{
            storage::schema(db,false)?;
            storage::role_fence(db,&receipt.role_key,Some(&receipt.id))?;
            storage::require_progress_row(db,&receipt,"attempted",Some(&previous))?;
            if let Action::Assignment23802{order_id,..} = self.before.action {
                let list=crate::free_rewards::dispatch_claim_native::State::parse(result.orders.clone())?;
                let order=list.order_list.iter().find(|o|o.order_id==order_id).ok_or_else(error)?;
                completion::record_rechecked(&self.before,order)?;
            } else if matches!(self.before.action,Action::DiamondRefresh23804{gold:30}) {
                gate.settle_checked_refresh(&receipt.id,receipt.day,&binding,&proof).map_err(|e|e.to_string())?;
            }
            if db.execute("UPDATE dispatch_claim_receipts_v1 SET state='confirmed',after_json=?,updated=max(updated,?)
                WHERE id=? AND state='attempted' AND after_json=?",params![terminal,chrono::Utc::now().timestamp(),receipt.id,previous])
                .map_err(|_|error())?!=1 {return Err(error());}
            storage::require_progress_row(db,&receipt,"confirmed",Some(&terminal))
        })
    }
}

impl Journal {
    pub(crate) fn accepted_dispatch(&self,identity:&str,role:&Role,source:&Path,day:i64)->Result<Option<AcceptedDispatch>,String>{
        if !self.path.exists(){return Ok(None);}
        storage::checked_path(&self.path,true)?;
        let db=Connection::open_with_flags(&self.path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|error())?;
        if !db.table_exists(None,"dispatch_claim_receipts_v1").map_err(|_|error())? {return Ok(None);}
        let role_key=crate::legacy_giftcode::role_digest(role.rid,&role.server_id)?;
        let pending:Option<(String,String,String,String,i64)>=db.query_row(
            "SELECT id,cycle,before_json,after_json,day FROM dispatch_claim_receipts_v1
             WHERE identity=? AND role_key=? AND day<=? AND state='attempted' AND after_json IS NOT NULL",
            params![identity,role_key,day],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional().map_err(|_|error())?;
        let Some((id,cycle,raw,after,original_day))=pending else{return Ok(None)};
        if raw.len()>LIMIT {return Err(error());}
        let before:Before=serde_json::from_str(&raw).map_err(|_|error())?;
        let selected=&before.selection;
        if selected.source!=source || selected.journal!=self.path || selected.identity!=identity
            || selected.name!=role.name || selected.rid!=role.rid || selected.server!=role.server_id
            || before.native.day()!=original_day || before.raw()?!=raw || before.cycle()?!=cycle {
            return Err("派遣待核实记录与当前工作区或角色不符".into());
        }
        let progress=progress::Progress::parse(&after,&before)?;
        if progress.costs.is_some() {
            if matches!(before.action,Action::DiamondRefresh23804{..}) {return Ok(None);}
        } else if !past_nonpaid(&before,&progress,day) && (day!=original_day || checked_kind(&before.action).is_none()){return Ok(None);}
        check_role(&db,&role_key,Some(&id))?;
        let receipt=ReceiptOrigin{journal:self.clone(),id,role_key,identity:identity.into(),cycle,day:original_day,before:raw};
        Ok(Some(AcceptedDispatch{receipt,before,progress}))
    }
}
