//! Child of the SAME original recruit read selection; no source/account recapture.
use super::*;
use crate::{accounts::SendPermit,run_scope::stonedun_clock::StonedunControlGuard,
    settings::recruit_policy::PolicyOrigin};
use std::path::{Path,PathBuf};

impl ReadAdmission {
    pub(crate) fn options(&self)->&crate::recruit_domain::RecruitOptions {
        self.0.manual_daily_options.as_ref().unwrap_or_else(||self.0.saved.options())
    }
    pub(crate) fn account(&self)->&str {self.0.saved.account()}
    pub(crate) fn channel(&self)->&str {self.0.saved.channel()}
    pub(crate) fn identity(&self)->&str {self.0.saved.identity()}
    pub(crate) fn original_policy(&self)->Result<Option<PolicyOrigin>,String> {
        self.check_result_custody()?;
        self.0.saved.original_policy_origin()
    }
    pub(crate) fn check_policy(&self,policy:&PolicyOrigin)->Result<(),String> {
        self.0.saved.recheck_policy_origin(policy)
    }
    pub(crate) fn journal_path(&self)->Result<PathBuf,String> {
        self.check_result_custody()?;
        let root=self.0.saved.original().source().unwrap_or_else(||
            self.0.saved.original().protected_path().parent().expect("captured absolute settings parent"));
        Ok(root.join("diamond_spending.sqlite3"))
    }
    pub(crate) fn source_folder(&self)->Option<&Path> {self.0.saved.original().source()}
    pub(crate) fn recruit_source_lock(&self)->Result<Option<crate::legacy_admission::recruit::RecruitGuard>,String> {
        crate::legacy_admission::recruit::RecruitGuard::acquire_bound(self.0.saved.original(),self.identity())
    }
    pub(crate) fn source_evidence(&self)->Result<Value,String> {
        self.check_result_custody()?;
        Ok(serde_json::json!({"settingsPath":self.0.saved.original().protected_path(),
            "settingsRevision":self.0.saved.original().revision(),"source":self.source_folder(),
            "account":self.account(),"channel":self.channel(),"identity":self.identity(),
            "role":{"rid":self.role().rid,"server":self.role().server_id,"name":self.role().name},
            "options":self.options().original_values(),
            "policySource":self.0.saved.original().historical_policy_links(self.identity())?}))
    }
    pub(crate) fn account_send_permit(&self)->Result<SendPermit,String> {
        self.recheck()?;
        self.0.account.send_permit().map_err(|error|error.to_string())
    }
    // Only immediately after the SAME cleanup owner's full current check.
    // The real account lock and its original post-lock Guard::recheck remain.
    pub(crate) fn cleanup_account_permit_after_current213(&self)->Result<SendPermit,String> {
        self.check_live()?;
        self.0.account.require_original(self.account(),self.channel(),self.role())
            .map_err(|error|error.to_string())?;
        self.0.account.send_permit().map_err(|error|error.to_string())
    }
    pub(crate) fn check_control_actor(&self,codec:&crate::codec::Codec,nonce:SessionNonce,
        role:Option<&Packet>,native:Option<&NativeClock>,epoch:u64)
        ->Result<(StonedunControlGuard,NativeTime),Cause> {
        self.recheck().map_err(|_|Cause::ScopeChanged)?;
        let result=self.check_control_actor_buffered(codec,nonce,role,native,epoch)?;
        self.recheck().map_err(|_|Cause::ScopeChanged)?;
        result.0.server_time()?;
        self.check_daily_clock190(result.0.server_time()?)?;
        Ok(result)
    }
    // Synchronous native state only; callers must retain full CURRENT endpoints.
    pub(crate) fn check_control_actor_buffered(&self,codec:&crate::codec::Codec,nonce:SessionNonce,
        role:Option<&Packet>,native:Option<&NativeClock>,epoch:u64)
        ->Result<(StonedunControlGuard,NativeTime),Cause> {
        self.check_buffered_live().map_err(|_|Cause::ScopeChanged)?;
        let result=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?
            .check_control_actor(codec,nonce,role,native,epoch)?;
        self.check_buffered_live().map_err(|_|Cause::ScopeChanged)?;
        result.0.server_time()?;
        Ok(result)
    }
    pub(crate) fn result_live(&self)->Result<(),String> {
        self.check_buffered_live()?;self.check_result_custody()?;self.check_live()
    }
    pub(crate) fn result_clock_precheck(&self,codec:&crate::codec::Codec,nonce:SessionNonce,
        role:Option<&Packet>)->Result<(),Cause> {
        self.check_buffered_live().map_err(|_|Cause::ScopeChanged)?;
        self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?.clock_query_precheck(codec,nonce,role)?;
        self.result_live().map_err(|_|Cause::ScopeChanged)
    }
    pub(crate) fn original_result_actor(&self,codec:&crate::codec::Codec,nonce:SessionNonce,
        role:Option<&Packet>,native:Option<&NativeClock>,epoch:u64)
        ->Result<(StonedunResultGuard,NativeTime),Cause> {
        self.check_buffered_live().map_err(|_|Cause::ScopeChanged)?;
        let result=self.0.clock.lock().map_err(|_|Cause::ScopeChanged)?
            .check_result_actor(codec,nonce,role,native,epoch)?;
        self.check_daily_clock190(result.0.server_time()?)?;
        self.result_live().map_err(|_|Cause::ScopeChanged)?;
        result.0.server_time()?;
        Ok(result)
    }
}
