//! Additional methods of the original ExecutionAdmission, not a new capture.
use super::*;
impl ExecutionAdmission {
    pub(crate) fn recruit_caretaker_profile190(&self,profile:&serde_json::Value)->Result<(),String> {
        self.recheck_settings()?;
        if self.recruit_original()?.caretaker_profile190()!=profile {
            return Err("DAILY reservation profile differs from original protected settings".into());
        }
        Ok(())
    }
    pub(crate) fn recruit_same_origin180(&self,other:&Self)->Result<(),String> {
        if !self.recruit_original()?.same(other.recruit_original()?)
            || self.revision!=other.revision || self.reward.legacy_source!=other.reward.legacy_source {
            return Err("Recruit service result belongs to another original execution".into());
        }
        Ok(())
    }
    pub(crate) fn recruit_public_preflight180(&self,guard:&AccountGuard,account:&str,channel:&str,role:&Role)
        ->Result<(),String> {
        if self.recruit_needs_recheck(guard,account,channel,role)? {
            return Err("Original recruit attempt is unresolved; no replay".into());
        }
        Ok(())
    }

    pub(crate) fn recruit_needs_recheck(&self,guard:&AccountGuard,account:&str,channel:&str,role:&Role)
        ->Result<bool,String> {
        let admission=self.recruit_admission(guard,account,channel,role)?;
        let original=admission.original();
        let root=original.source().unwrap_or_else(||original.protected_path().parent().expect("original absolute settings parent"));
        let path=root.join("diamond_spending.sqlite3");
        let legacy=original.source().map(|source|crate::legacy_admission::PreflightGuard::capture(source,admission.identity(),"recruit"))
            .transpose()?;
        if original.is_local_workspace() {original.recheck_current()?;}
        let custody=crate::settings::recruit::JournalCustody::capture(&path)?;
        let journal=crate::economic::Journal::for_role(&path,admission.identity(),role.rid,&role.server_id)
            .map_err(|error|error.to_string())?;
        let pending = !journal.recruit_pending().map_err(|error|error.to_string())?.is_empty();
        if let Some(legacy)=legacy {legacy.check_task(admission.identity(),"recruit")?;}
        custody.current()?;
        self.recheck_recruit_admission(&admission,guard)?;
        Ok(pending)
    }
}
