//! The actual ordinary guarded socket boundary retains one real canonical owner.
use super::*;
use crate::{login::service::festivalclaim_scope::StageScope,run_scope::SendGuard,
    receipts::festivalclaim::{CompositeWriteOwner,CompositeSendLease}};
use std::sync::Arc;

// Preserve the original result and refusal branch; only native tests print it.
#[inline]
pub(in crate::transport) fn observed<T,E:std::fmt::Debug>(point:&'static str,result:Result<T,E>)->Result<T,E>{
    #[cfg(all(test,windows))]
    if let Err(error)=&result{eprintln!("[festivalclaim-wire-refusal] point={point} error={error:?}");}
    #[cfg(not(all(test,windows)))]
    let _=point;
    result
}
pub(in crate::transport) struct BoundWrite{scope:StageScope,guard:SendGuard,owner:Arc<CompositeWriteOwner>}
impl BoundWrite{
    pub(in crate::transport) fn capture(scope:StageScope,guard:SendGuard,codec:&Codec,command:u16,body:&[u8])->Result<Self,Cause>{
        let owner=observed("capture-handoff",scope.handoff_owner()).map_err(|_|Cause::ScopeChanged)?;
        if !owner.scope().same(&scope){return Err(Cause::ScopeChanged);}observed("capture-request",owner.require_request(codec,command,body)).map_err(|_|Cause::ScopeChanged)?;
        Ok(Self{scope,guard,owner})
    }
    pub(in crate::transport) fn proves_not_sent(&self)->bool{self.owner.proven_not_sent().is_ok()}
}
pub(in crate::transport) fn exclusive_command(command:u16)->bool{matches!(command,16604|25403|30804|29202|29203|29204|29212|30117|29392|29399|29397|29368|29302|29303)}
impl Actor{
    pub(in crate::transport) fn festivalclaim_before_send(&mut self,command:u16,body:&[u8])->Result<(),Failure>{
        match &self.festivalclaim_send{
            Some(bound)=>{observed("before-send-owner",bound.scope.current_owner()).map_err(|_|Failure::from(Cause::ScopeChanged))?;observed("before-send-request",bound.owner.require_request(&self.codec,command,body)).map_err(|_|Failure::from(Cause::ScopeChanged))},
            None if exclusive_command(command)=>Err(Cause::ScopeChanged.into()),None=>Ok(()),
        }
    }
    pub(in crate::transport) fn festivalclaim_socket_lease(&mut self,command:u16,body:&[u8])->Result<Option<CompositeSendLease>,Failure>{
        let Some(bound)=&self.festivalclaim_send else{return if exclusive_command(command){Err(Cause::ScopeChanged.into())}else{Ok(None)};};
        let scope=bound.scope.clone();let guard=bound.guard.clone();let owner=bound.owner.clone();
        observed("socket-scope",scope.current_owner()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        observed("socket-request",owner.require_request(&self.codec,command,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        observed("socket-guard",guard.recheck_recorded_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))).map_err(Failure::from)?;
        let lease=observed("socket-lease",owner.send_lease()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        // SQL waiting can consume a native deadline, change source/cancellation
        // or allow a late packet. Drain and recheck after that actual wait.
        self.drain_scope_input()?;
        observed("socket-cached",owner.require_cached(&self.cache,self.sequence,self.buffer.is_empty())).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        observed("socket-current",lease.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        observed("socket-guard",guard.recheck_recorded_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))).map_err(Failure::from)?;
        Ok(Some(lease))
    }
    pub(in crate::transport) fn festivalclaim_entering(&self,command:u16,body:&[u8])->Result<(),Failure>{
        if let Some(bound)=&self.festivalclaim_send{
            #[cfg(all(test,windows))]
            crate::receipts::festivalclaim::test_hooks::point("before-socket",&bound.scope);
            observed("enter-guard",bound.guard.recheck_recorded_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))).map_err(Failure::from)?;
            observed("before-send-request",bound.owner.require_request(&self.codec,command,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
            observed("enter-cas",bound.owner.socket_enter()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        }Ok(())
    }
    pub(in crate::transport) fn festivalclaim_written(&self)->Result<(),Failure>{
        if let Some(bound)=&self.festivalclaim_send{observed("written-cas",bound.owner.written()).map_err(|_|Failure::from(Cause::ScopeChanged))?;}Ok(())
    }
}

impl Actor{
    pub(in crate::transport) fn ordinary_free_socket_lease(&mut self,command:u16,body:&[u8])->Result<Option<crate::receipts::ordinary::OrdinarySendLease>,Failure>{
        let Some((guard,owner))=self.ordinary_free_send.as_ref().cloned()else{return Ok(None);};
        if self.festivalclaim_send.is_some(){return Err(Cause::ScopeChanged.into());}
        observed("ordinary-boundary",owner.require_boundary(&guard,&self.codec,command,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        let lease=observed("socket-lease",owner.send_lease()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        self.drain_scope_input()?;if !self.buffer.is_empty(){return Err(Cause::ScopeChanged.into());}
        observed("socket-current",lease.current()).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        observed("socket-guard",guard.recheck_recorded_current(&self.codec,self.session_nonce,self.latest_role.as_ref(),self.native_clock.as_ref(),self.activity_epoch.load(Ordering::SeqCst))).map_err(Failure::from)?;
        observed("ordinary-enter",owner.enter_socket(&guard,&self.codec,command,body)).map_err(|_|Failure::from(Cause::ScopeChanged))?;
        Ok(Some(lease))
    }
}
