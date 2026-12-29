//! The original sealed Pass Flight may share25231 only while Heaven is absent.
use super::*;
#[derive(Clone,Copy,PartialEq,Eq)]enum Stage{Prepared,Encoded,Entering,Written}
pub(super) struct Shared25231{body:Vec<u8>,wire:Option<Vec<u8>>,stage:Stage}
impl Actor{
    fn shared25231_current(&self,body:&[u8])->Result<SendGuard,Failure>{
        if self.heaven.is_some()||!self.buffer.is_empty()||self.stop.is_cancelled(){#[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-current-environment-refused",body);return Err(Cause::ScopeChanged.into());}
        let flight=self.pass_receipts.flight.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if flight.cancel.is_cancelled()||flight.invalid||flight.ack.is_some()||flight.state.is_some()||flight.target.stored.query!=25219
            ||!flight.step.matches(&flight.target)||flight.step.fact.frame.command!=25219
            ||!flight.wire.matches(&flight.target,flight.step.index,&flight.step.fact)
            ||flight.wire.wire().cursor!=self.sequence||!Arc::ptr_eq(&flight.target.actor,&self.diagnostic)
        {#[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-current-owner-cursor-refused",body);return Err(Cause::ScopeChanged.into());}
        let action=flight.target.stored.target_for(&flight.step.fact,flight.step.index).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        if action.command()!=25231||self.codec.encode(25231,action.values()).map_err(|_|Failure::from(Cause::InvalidPacket))?!=body{#[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-current-action-body-refused",body);return Err(Cause::ScopeChanged.into());}
        let guard=self.pass_receipt_current_guard(&flight.target,&flight.cancel).map_err(|_detail|{#[cfg(all(test,windows))]{self.pass_boundary_diag_r2("shared-current-guard-refused",body);eprintln!("PASS_BOUNDARY_R2 guard_detail={_detail}");}Failure::from(Cause::ScopeChanged)})?;
        let context=&flight.step.observation.context;
        if self.role_sequence.load(Ordering::SeqCst)!=context.role.sequence
            ||self.activity_epoch.load(Ordering::SeqCst)!=context.activity_epoch
            ||self.latest_role.as_ref().is_none_or(|role|!same_packet(role,&context.role))
            ||guard.server_time()<flight.wire.wire().now
        {#[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-current-context-refused",body);return Err(Cause::ScopeChanged.into());}Ok(guard)
    }
    /// The already-prepared sealed Pass Flight owns this exact shared frame.
    /// Recheck native lineage now; never derive this authority from wall time.
    pub(in crate::transport) fn pass_shared_signing_time25231(&mut self,command:u16,body:&[u8])->Result<Option<u32>,Failure>{
        if command!=25231||self.heaven.is_some(){return Ok(None);}
        #[cfg(all(test,windows))]signature_case_before_encoding_r3(self,body);
        let guard=self.shared25231_current(body)?;
        let flight=self.pass_receipts.flight.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let proof=flight.shared25231.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if proof.stage!=Stage::Prepared||proof.body!=body||proof.wire.is_some(){return Err(Cause::ScopeChanged.into());}
        let now=guard.server_time();
        if now<flight.wire.wire().now||now>=flight.wire.wire().now.checked_add(9).ok_or_else(||Failure::from(Cause::ScopeChanged))?{return Err(Cause::ScopeChanged.into());}
        let time=u32::try_from(now).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]{let original=flight.wire.wire().now;signature_case_native_time_r3(self,now,original,time);}
        Ok(Some(time))
    }
    pub(in crate::transport) fn pass_shared_heaven_before25231(&mut self,body:&[u8])->Result<Option<crate::accounts::SendPermit>,Failure>{
        #[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-before-enter",body);
        #[cfg(all(test,windows))]fault_point25231(self);
        self.drain_scope_input()?;let guard=self.shared25231_current(body)?;
        if self.pass_receipts.flight.as_ref().is_none_or(|flight|flight.shared25231.is_some()){return Err(Cause::ScopeChanged.into());}
        self.pass_receipts.flight.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?.shared25231=Some(Shared25231{body:body.to_vec(),wire:None,stage:Stage::Prepared});
        #[cfg(all(test,windows))]FAULT_BODY25231.with(|slot|{if slot.replace(false){self.pass_receipts.flight.as_mut().unwrap().shared25231.as_mut().unwrap().body.push(0);}});
        guard.account_send_permit().map_err(Failure::from)
    }
    pub(in crate::transport) fn pass_shared_heaven_sending25231(&mut self,body:&[u8],wire:&[u8],floor:u64)->Result<(),Failure>{
        #[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-sending-enter",body);
        self.shared25231_current(body)?;
        let(index,at)=crate::usegift::outbound(&self.codec,25231,wire,body).map_err(|_|Failure::from(Cause::ScopeChanged))?.ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let flight=self.pass_receipts.flight.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        let proof=flight.shared25231.as_mut().ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if floor!=self.sequence||index!=self.index||i64::from(at)<flight.wire.wire().now||i64::from(at)>=flight.wire.wire().now.checked_add(9).ok_or_else(||Failure::from(Cause::ScopeChanged))?
            ||proof.body!=body||proof.wire.is_some()||proof.stage!=Stage::Prepared{ #[cfg(all(test,windows))] eprintln!("PASS_ENCODED_R3 floor={} cursor={} wire_index={} actor_index={} signed_at={} original_wire_now={} body_equal={} wire_present={} prepared={}",floor,self.sequence,index,self.index,at,flight.wire.wire().now,proof.body==body,proof.wire.is_some(),proof.stage==Stage::Prepared); return Err(Cause::ScopeChanged.into());}
        proof.wire=Some(wire.to_vec());proof.stage=Stage::Encoded;Ok(())
    }
    pub(in crate::transport) fn pass_shared_heaven_socket25231(&mut self)->Result<(),Failure>{
        let body=self.pass_receipts.flight.as_ref().and_then(|flight|flight.shared25231.as_ref()).map(|proof|proof.body.clone()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-socket-before-drain",&body);
        self.drain_scope_input()?;
        #[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-socket-after-drain",&body);
        self.shared25231_current(&body)?;
        let proof=self.pass_receipts.flight.as_mut().and_then(|flight|flight.shared25231.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if proof.stage!=Stage::Encoded||proof.wire.is_none(){return Err(Cause::ScopeChanged.into());}proof.stage=Stage::Entering;Ok(())
    }
    pub(in crate::transport) fn pass_shared_heaven_final25231(&self,body:&[u8])->Result<(),Failure>{
        #[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-final-enter",body);
        let guard=self.shared25231_current(body)?;
        let proof=self.pass_receipts.flight.as_ref().and_then(|flight|flight.shared25231.as_ref()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if proof.stage!=Stage::Entering||proof.body!=body||proof.wire.is_none(){return Err(Cause::ScopeChanged.into());}
        let(index,at)=crate::usegift::outbound(&self.codec,25231,proof.wire.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?,body).map_err(|_|Failure::from(Cause::ScopeChanged))?.ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        if index!=self.index||guard.server_time()>=i64::from(at)+9{return Err(Cause::ScopeChanged.into());}Ok(())
    }
    pub(in crate::transport) fn pass_shared_manual_sql25231(&mut self,command:u16,body:&[u8])->Result<Option<crate::economic::battlepass::PassSocketGuardV8>,Failure>{
        if command!=25231||self.heaven.is_some()||self.pass_receipts.daily_v8.is_some(){return Ok(None);}
        self.pass_shared_heaven_final25231(body)?;
        #[cfg(all(test,windows))]crate::economic::battlepass::review_v8::point("shared-manual-socket25231");
        let lease=self.pass_receipts.flight.as_ref().ok_or_else(||Failure::from(Cause::ScopeChanged))?.wire.socket_guard_v8().map_err(|_|Failure::from(Cause::ScopeChanged))?;
        self.drain_scope_input()?;self.pass_shared_heaven_final25231(body)?;Ok(Some(lease))
    }
    pub(in crate::transport) fn pass_shared_heaven_written25231(&mut self)->Result<(),Failure>{
        let body=self.pass_receipts.flight.as_ref().and_then(|flight|flight.shared25231.as_ref()).map(|proof|proof.body.clone()).ok_or_else(||Failure::from(Cause::ScopeChanged))?;
        #[cfg(all(test,windows))]self.pass_boundary_diag_r2("shared-written-enter",&body);
        self.pass_shared_heaven_final25231(&body)?;
        self.pass_receipts.flight.as_mut().and_then(|flight|flight.shared25231.as_mut()).ok_or_else(||Failure::from(Cause::ScopeChanged))?.stage=Stage::Written;Ok(())
    }
    pub(in crate::transport) fn pass_refuse_active_heaven_conflict25231(&self,command:u16)->Result<(),Failure>{
        if command==25231&&self.heaven.is_some()&&self.pass_receipts.flight.is_some(){return Err(Cause::ScopeChanged.into());}Ok(())
    }
}
#[cfg(all(test,windows))]
thread_local!{static FAULT25231:std::cell::RefCell<Option<u8>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
thread_local!{static FAULT_BODY25231:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
#[cfg(all(test,windows))]
pub(crate) fn arm_fault25231(fault:u8){FAULT25231.with(|slot|assert!(slot.borrow_mut().replace(fault).is_none()));}
#[cfg(all(test,windows))]
fn fault_point25231(actor:&mut Actor){let fault=FAULT25231.with(|slot|slot.borrow_mut().take());if let Some(fault)=fault{
    let flight=actor.pass_receipts.flight.as_mut().unwrap();match fault{
        1=>flight.step.fact.frame.data["foreign_body"]=json!(true),
        2=>flight.target.owner=Arc::new(()),
        3=>{let point=actor.session_nonce;actor.session_nonce=crate::assets::SessionNonce::generate();assert_ne!(actor.session_nonce,point);},
        4=>FAULT_BODY25231.with(|slot|slot.set(true)),
        _=>panic!("unknown shared25231 negative fixture"),
    }
}}

#[cfg(all(test,windows))]
impl Actor{
 pub(in crate::transport) fn pass_boundary_diag_r2(&self,point:&'static str,body:&[u8]){
  let Some(flight)=self.pass_receipts.flight.as_ref()else{eprintln!("PASS_BOUNDARY_R2 point={point}; flight=false; cursor={}; buffered={}; heaven={}; daily={}; stopped={}",self.sequence,self.buffer.len(),self.heaven.is_some(),self.pass_receipts.daily_v8.is_some(),self.stop.is_cancelled());return;};
  let stage=flight.shared25231.as_ref().map(|proof|match proof.stage{Stage::Prepared=>"Prepared",Stage::Encoded=>"Encoded",Stage::Entering=>"Entering",Stage::Written=>"Written"});
  let context=&flight.step.observation.context;
  eprintln!("PASS_BOUNDARY_R2 point={point}; flight=true; cursor={}; wire_cursor={}; cursor_equal={}; query={}; index={}; body_len={}; shared_stage={stage:?}; shared_wire={}; shared_body_equal={}; cancelled={}; invalid={}; ack={}; state={}; heaven={}; daily={}; buffered={}; same_before={}; same_wire_owner={}; same_actor={}; role_sequence_equal={}; role_frame_equal={}; epoch_equal={}; native_age_ms={:?}; wire_now={}",self.sequence,flight.wire.wire().cursor,flight.wire.wire().cursor==self.sequence,flight.target.stored.query,flight.step.index,body.len(),flight.shared25231.as_ref().is_some_and(|proof|proof.wire.is_some()),flight.shared25231.as_ref().is_none_or(|proof|proof.body==body),flight.cancel.is_cancelled(),flight.invalid,flight.ack.is_some(),flight.state.is_some(),self.heaven.is_some(),self.pass_receipts.daily_v8.is_some(),self.buffer.len(),flight.step.matches(&flight.target),flight.wire.matches(&flight.target,flight.step.index,&flight.step.fact),Arc::ptr_eq(&flight.target.actor,&self.diagnostic),self.role_sequence.load(Ordering::SeqCst)==context.role.sequence,self.latest_role.as_ref().is_some_and(|role|same_packet(role,&context.role)),self.activity_epoch.load(Ordering::SeqCst)==context.activity_epoch,self.native_clock.as_ref().map(|clock|clock.original_sampled_at().elapsed().as_millis()),flight.wire.wire().now);
 }
}

#[cfg(all(test,windows))]
#[derive(Clone,Default)]
pub(crate) struct SignatureProbeR3{pub(crate) entered:bool,pub(crate) original_now:Option<i64>,pub(crate) native_now:Option<i64>,pub(crate) legacy_now:Option<i64>,pub(crate) encoded_now:Option<u32>,pub(crate) peer_times:Vec<u32>,pub(crate) old_wire_rejected:bool}
#[cfg(all(test,windows))]
struct SignatureCaseR3{kind:u8,entered:bool,saved_time_diff:Option<i64>,probe:Arc<std::sync::Mutex<SignatureProbeR3>>}
#[cfg(all(test,windows))]
thread_local!{static SIGNATURE_CASE_R3:std::cell::RefCell<Option<SignatureCaseR3>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]
pub(crate) fn arm_signature_case_r3(kind:u8){SIGNATURE_CASE_R3.with(|slot|assert!(slot.borrow_mut().replace(SignatureCaseR3{kind,entered:false,saved_time_diff:None,probe:Arc::new(std::sync::Mutex::new(SignatureProbeR3::default()))}).is_none()));}
#[cfg(all(test,windows))]
pub(crate) fn finish_signature_case_r3()->SignatureProbeR3{let case=SIGNATURE_CASE_R3.with(|slot|slot.borrow_mut().take()).expect("original signature fixture must be armed");let result=case.probe.lock().unwrap().clone();result}
#[cfg(all(test,windows))]
fn signature_case_before_encoding_r3(actor:&mut Actor,body:&[u8]){
 let case=SIGNATURE_CASE_R3.with(|slot|{let mut slot=slot.borrow_mut();let case=slot.as_mut()?;if case.entered{return None;}case.entered=true;Some((case.kind,case.probe.clone()))});let Some((kind,probe))=case else{return;};probe.lock().unwrap().entered=true;
 match kind{
  1=>{SIGNATURE_CASE_R3.with(|slot|slot.borrow_mut().as_mut().unwrap().saved_time_diff=Some(actor.time_diff));let original=actor.pass_receipts.flight.as_ref().unwrap().wire.wire().now;actor.time_diff=original.checked_sub(60).and_then(|value|value.checked_sub(epoch())).unwrap();},
  2=>actor.pass_receipts.flight.as_mut().unwrap().shared25231.as_mut().unwrap().stage=Stage::Encoded,
  3=>actor.pass_receipts.flight.as_mut().unwrap().shared25231.as_mut().unwrap().body.push(0),
  4=>actor.session_nonce=crate::assets::SessionNonce::generate(),
  5=>{
   let old=actor.pass_receipts.flight.as_ref().unwrap().wire.wire().now.checked_sub(1).and_then(|value|u32::try_from(value).ok()).unwrap();
   let signature=actor.codec.encode(1197,&signing_fields(25231,actor.index,old)).unwrap();let mut wire=crate::codec::frame(1197,&signature).unwrap();wire.extend(crate::codec::frame(25231,body).unwrap());let floor=actor.sequence;
   actor.shared25231_current(body).unwrap();let proof=actor.pass_receipts.flight.as_ref().unwrap().shared25231.as_ref().unwrap();assert!(proof.stage==Stage::Prepared&&proof.body==body&&proof.wire.is_none());assert_eq!(crate::usegift::outbound(&actor.codec,25231,&wire,body).unwrap(),Some((actor.index,old)));
   assert!(actor.heaven_sending(25231,body,&wire,floor).is_err());probe.lock().unwrap().old_wire_rejected=true;
  },
  6=>std::thread::sleep(Duration::from_secs(10)),
  _=>panic!("unknown real signature boundary fixture"),
 }
}
#[cfg(all(test,windows))]
fn signature_case_native_time_r3(actor:&mut Actor,now:i64,original:i64,encoded:u32){SIGNATURE_CASE_R3.with(|slot|{if let Some(case)=slot.borrow_mut().as_mut(){let mut probe=case.probe.lock().unwrap();probe.native_now=Some(now);probe.original_now=Some(original);probe.legacy_now=epoch().checked_add(actor.time_diff);probe.encoded_now=Some(encoded);if let Some(saved)=case.saved_time_diff.take(){actor.time_diff=saved;}}});}
#[cfg(all(test,windows))]
pub(crate) fn signature_peer_received_r3(value:&Value){SIGNATURE_CASE_R3.with(|slot|{if let Some(case)=slot.borrow().as_ref(){let index=value["idx"].as_u64().and_then(|v|u32::try_from(v).ok()).unwrap();if value["code"]==25231u16.wrapping_add(((u64::from(index)+5)%16)as u16){let time=value["time"].as_u64().and_then(|v|u32::try_from(v).ok()).unwrap();assert_eq!(value,&signing_fields(25231,index,time));case.probe.lock().unwrap().peer_times.push(time);}}});}
