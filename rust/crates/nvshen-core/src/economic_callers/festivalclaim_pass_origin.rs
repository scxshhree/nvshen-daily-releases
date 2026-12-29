//! Only the exact original actclaim -> holiday-pass derived profile.
use super::*;
use crate::login::service::festivalclaim_scope::StageScope;
#[derive(Clone)]
pub(crate) enum PassSaved{Canonical(Original),Composite{scope:StageScope,options:crate::battlepass::Options,receipt:crate::pass_receipt_model::composite::CapturedOrigin}}
impl From<Original> for PassSaved{fn from(original:Original)->Self{Self::Canonical(original)}}
impl PassSaved{
    fn composite_options(scope:&StageScope)->Result<crate::battlepass::Options,String>{
        scope.current_owner()?;
        if scope.stage().route!=crate::festivalclaim::Route::BattlePass||scope.stage().child!=serde_json::json!({"claim":true,"unlock_profitable":false,"max_claim":50,"dry_run":scope.admission().options().dry}){return Err("外来复合招募战令设置".into());}
        crate::battlepass::Options::parse(Some(&scope.stage().child))
    }
    fn composite(scope:StageScope)->Result<Self,String>{
        let options=Self::composite_options(&scope)?;
        let receipt=crate::pass_receipt_model::composite::capture(&scope)?;
        Ok(Self::Composite{scope,options,receipt})
    }
    pub(super) fn options(&self)->&crate::battlepass::Options{match self{Self::Canonical(value)=>value.options(),Self::Composite{options,..}=>options}}
    pub(super) fn source(&self)->Option<&Path>{match self{Self::Canonical(value)=>value.source(),Self::Composite{scope,..}=>scope.admission().source()}}
    pub(super) fn recheck(&self)->Result<(),String>{match self{Self::Canonical(value)=>value.recheck(),Self::Composite{scope,options,receipt}=>{scope.current_owner()?;let expected=Self::composite_options(scope)?;if &expected!=options{return Err("复合战令原设置变化".into());}receipt.require_scope(scope)?;Ok(())}}}
    pub(super) fn evidence(&self)->serde_json::Value{match self{Self::Canonical(value)=>value.evidence(),Self::Composite{receipt,..}=>receipt.evidence()}}
    pub(super) fn activation_policy(&self,identity:&str)->Result<Option<crate::spending::Policy>,String>{match self{Self::Canonical(value)=>value.activation_policy(identity),Self::Composite{..}=>Ok(None)}}
    pub(super) fn allows_activation(&self,identity:Option<&str>)->bool{match self{Self::Canonical(value)=>value.allows_activation(identity),Self::Composite{..}=>false}}
    pub(super) fn stage(&self)->Option<&StageScope>{match self{Self::Canonical(_)=>None,Self::Composite{scope,..}=>Some(scope)}}
}
impl ExecutionAdmission{
    pub(crate) fn festivalclaim_pass_origin(&self,stage:StageScope,account:&str,channel:&str,role:&Role,session:&Session,scope:&RunScope,clock:&NativeTime)->Result<executor::RunAdmission,String>{
        stage.current(session)?;stage.require_execution(self)?;stage.require_account(account,channel,role)?;
        let workspace=stage.admission().workspace_source();
        if workspace.is_none(){self.festivalclaim_public_preflight(stage.account_guard(),account,channel,role)?;}
        let saved=PassSaved::composite(stage)?;let source=saved.source().ok_or("复合战令原来源缺失")?;
        let identity=crate::spending::identity(account,channel,role.rid,&role.server_id).map_err(|e|e.to_string())?;
        let mode=if saved.options().preview(){Mode::Preview}else{Mode::Execute};
        let legacy=PassGuard::acquire_holiday(source,&identity,role.rid,&role.server_id,mode,workspace.as_ref())?;
        let journal=Journal::for_role(&source.join("diamond_spending.sqlite3"),&identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
        journal.pass_preflight(role.rid,&role.server_id).map_err(|e|e.to_string())?;
        scope.selected_start(session,role).map_err(|e|e.to_string())?;clock.server_time(session).map_err(|e|e.to_string())?;
        let run=if saved.options().preview(){executor::RunAdmission::Preview(executor::PreviewAdmission::composite(self.clone(),saved,legacy,role.clone(),session.scope_nonce(),scope.clone(),clock.clone()))}
        else{let journal_custody=Arc::new(crate::settings::recruit::DeferredJournalCustody::capture(journal.pass_path())?);executor::RunAdmission::Execute(PassAdmission{owner:Arc::new(()),original:self.clone(),saved,legacy:Arc::new(Mutex::new(legacy)),account:account.into(),channel:channel.into(),identity,role:role.clone(),nonce:session.scope_nonce(),scope:scope.clone(),clock:clock.clone(),journal,journal_custody,run:uuid::Uuid::new_v4().simple().to_string(),entry:Entry::NativeHoliday,daily:None})};
        run.recheck()?;Ok(run)
    }
}
