//! Original account-document alias set is exclusion data, never send authority.
use super::*;
use std::collections::BTreeSet;
#[derive(Clone)]
pub(crate) struct RewardRoleAliases{guard:AccountGuard,account:String,channel:String,role:Role,identities:BTreeSet<String>,custody:Custody,legacy:Option<std::sync::Arc<crate::legacy_admission::RewardAliasGuards>>}
impl AccountGuard{
    pub(crate) fn reward_role_aliases(&self,account:&str,channel:&str,role:&Role)->Result<RewardRoleAliases,Error>{
        self.require_original(account,channel,role)?;let custody=self.recruit_source_custody(account,channel,role)?;
        self.recheck()?;
        // These are the immutable summaries parsed when the owning original
        // full account document was selected. Only selected rows grant login/send
        // authority; this full summary set only excludes pending role aliases.
        // The same physical SHA recheck above
        // binds every alias without reparsing accounts or resolving credentials.
        let mut identities=BTreeSet::new();for row in &self.origin.role_alias_rows{
            if row.primary_role.as_ref().is_some_and(|binding|binding.rid==role.rid&&binding.server_id==role.server_id){
                identities.insert(crate::spending::identity(&row.account,row.channel.id(),role.rid,&role.server_id).map_err(|_|Error::Invalid)?);
            }
        }
        let identity=crate::spending::identity(account,channel,role.rid,&role.server_id).map_err(|_|Error::Invalid)?;
        if !identities.contains(&identity){return Err(Error::Changed);}self.recheck()?;custody.check_current().map_err(|_|Error::Changed)?;
        Ok(RewardRoleAliases{guard:self.clone(),account:account.into(),channel:channel.into(),role:role.clone(),identities,custody,legacy:None})
    }
}
impl RewardRoleAliases{
    pub(crate) fn with_legacy_guards(mut self,guards:std::sync::Arc<crate::legacy_admission::RewardAliasGuards>)->Result<Self,String>{
        if self.legacy.is_some(){return Err("重复原免费旧别名围栏".into());}
        guards.require_identities(&self.identities)?;guards.current()?;self.legacy=Some(guards);self.current()?;Ok(self)
    }
    pub(crate) fn current(&self)->Result<(),String>{
        self.original()?;
        // The original selection matched this capture to the account revision.
        self.custody.check_current()?;
        if let Some(legacy)=&self.legacy{legacy.current()?;}
        Ok(())
    }
    pub(crate) fn original(&self)->Result<(),String>{self.guard.require_original(&self.account,&self.channel,&self.role).map_err(|error|error.to_string())?;self.custody.check_result_custody()}
    pub(crate) fn identities(&self)->Result<&BTreeSet<String>,String>{self.original()?;Ok(&self.identities)}
}

impl RewardRoleAliases{pub(crate) fn receipt_role(&self)->Result<(u32,&str),String>{self.original()?;Ok((self.role.rid,&self.role.server_id))}}
