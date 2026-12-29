//! Exclusion only: original physical journals remain locked until socket write.
//! No Entry, permit, clock, action or terminal fact is constructed here.
use super::*;
use crate::accounts::RewardRoleAliases;
use std::sync::Arc;

pub(crate) struct EconomicFence {custody:crate::settings::recruit::DeferredJournalCustody,aliases:Option<RewardRoleAliases>,roles:Vec<crate::economic::role_owner::RoleOwner>}
pub(crate) struct EconomicLease {fence:Arc<EconomicFence>,db:Connection}
impl EconomicFence {
    pub(crate) fn capture(source:&Path,aliases:RewardRoleAliases)->Result<Arc<Self>,String>{
        aliases.current()?;let custody=crate::settings::recruit::DeferredJournalCustody::capture(&source.join("diamond_spending.sqlite3"))?;
        let(rid,server)=aliases.receipt_role()?;let roles=aliases.identities()?.iter().map(|identity|crate::economic::role_owner::RoleOwner::capture(identity,rid,server).map_err(|e|e.to_string())).collect::<Result<Vec<_>,_>>()?;
        let value=Arc::new(Self{custody,aliases:Some(aliases),roles});value.current()?;Ok(value)
    }
    fn capture_original_role(source:&Path,identity:&str,role:&crate::login::gateway::Role)->Result<Arc<Self>,String>{
        let custody=crate::settings::recruit::DeferredJournalCustody::capture(&source.join("diamond_spending.sqlite3"))?;
        let owner=crate::economic::role_owner::RoleOwner::capture(identity,role.rid,&role.server_id).map_err(|e|e.to_string())?;
        let value=Arc::new(Self{custody,aliases:None,roles:vec![owner]});value.current()?;Ok(value)
    }
    fn current(&self)->Result<(),String>{if let Some(aliases)=&self.aliases{aliases.current()?;}self.custody.current()}
    pub(in crate::receipts) fn blackshop_current(&self)->Result<(),String>{self.reward_current(None)}
    pub(in crate::receipts) fn reward_current(&self,day:Option<i64>)->Result<(),String>{
        self.current()?;
        if self.custody.existed_originally(){
            let db=Connection::open_with_flags(self.custody.path(),rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|error())?;
            db.busy_timeout(Duration::from_secs(5)).map_err(|_|error())?;
            self.blackshop_in(&db,day)?;
        }
        self.current()
    }
    fn blackshop_in(&self,db:&Connection,day:Option<i64>)->Result<(),String>{
        self.current()?;
        for owner in &self.roles{
            crate::economic::blackshop::check_role_pending(db,owner).map_err(|cause|if cause==crate::economic::Error::Pending{"原黑市交易待核实，未发送同角色其它生产者".to_owned()}else{cause.to_string()})?;
            crate::economic::crossarena::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::crossladder::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::elitematch::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::gemrealm::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::arena_team::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::shop_purchase::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::guild_modes::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::home_progression::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::stargod_draw::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::trial_training::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::practise_primus::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;crate::economic::additional_play::check_role_pending(db,owner).map_err(|cause|cause.to_string())?;
            match day {Some(day)=>crate::economic::interstellar::check_daily_reward_scope(db,owner,day,false),None=>crate::economic::interstellar::check_role_pending(db,owner)}.map_err(|cause|cause.to_string())?;
            match day {Some(day)=>crate::economic::labyrinth::check_daily_reward_scope(db,owner,day,false),None=>crate::economic::labyrinth::check_role_pending(db,owner)}.map_err(|cause|cause.to_string())?;
        }
        self.current()
    }
    pub(in crate::receipts) fn prepare_guildsecret_economic(&self,pair:&crate::settings::GuildsecretCrossLock)->Result<(),String>{
        self.current()?;if self.custody.path()!=pair.origin().economic_path(){return Err(error());}
        self.custody.ensure_present()?;self.current()?;
        pair.adopt_economic_after_original_create(&self.custody)?;self.current()?;
        #[cfg(all(test,windows))]test_point("free-helper-before-sql",self.custody.path());
        Ok(())
    }
    #[cfg(all(test,windows))]
    pub(in crate::receipts) fn guildsecret_final_sql_point(&self){test_point("free-helper-attached-before-sql",self.custody.path());}
    pub(in crate::receipts) fn guildsecret_attached_current(&self,db:&Connection,pair:&crate::settings::GuildsecretCrossLock)->Result<(),String>{self.reward_attached_current(db,pair,None)}
    pub(in crate::receipts) fn reward_attached_current(&self,db:&Connection,pair:&crate::settings::GuildsecretCrossLock,day:Option<i64>)->Result<(),String>{
        self.current()?;pair.current()?;if self.custody.path()!=pair.origin().economic_path()||db.is_autocommit(){return Err(error());}
        for owner in &self.roles{match day {Some(day)=>crate::economic::labyrinth::check_daily_reward_scope(db,owner,day,true),None=>crate::economic::labyrinth::check_attached_role(db,owner)}.map_err(|cause|cause.to_string())?;crate::economic::crossarena::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::crossladder::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::elitematch::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::gemrealm::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::arena_team::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::shop_purchase::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::guild_modes::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::home_progression::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::stargod_draw::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::trial_training::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::practise_primus::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::additional_play::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;match day {Some(day)=>crate::economic::interstellar::check_daily_reward_scope(db,owner,day,true),None=>crate::economic::interstellar::check_attached_role(db,owner)}.map_err(|cause|cause.to_string())?;crate::economic::helper::check_role_pending_attached(db,owner).map_err(|cause|cause.to_string())?;crate::economic::blackshop::check_role_pending_attached(db,owner).map_err(|cause|if cause==crate::economic::Error::Pending{"原黑市交易待核实，未发送同角色其它生产者".to_owned()}else{cause.to_string()})?;}
        self.current()?;pair.current()
    }
    pub(crate) fn lease(self:&Arc<Self>)->Result<EconomicLease,String>{
        self.current()?;self.custody.ensure_present()?;self.current()?;
        #[cfg(all(test,windows))]test_point("free-helper-before-sql",self.custody.path());
        let db=Connection::open_with_flags(self.custody.path(),rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|error())?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|error())?;db.execute_batch("BEGIN IMMEDIATE").map_err(|_|error())?;
        let lease=EconomicLease{fence:self.clone(),db};lease.current()?;Ok(lease)
    }
}
impl EconomicLease {
    pub(in crate::receipts) fn blackshop_current(&self)->Result<(),String>{self.current()?;self.fence.blackshop_in(&self.db,None)}
    pub(crate) fn current(&self)->Result<(),String>{
        self.fence.current()?;
        for owner in &self.fence.roles {
            crate::economic::helper::check_role_pending(&self.db,owner).map_err(|e|e.to_string())?;
            crate::economic::interstellar::check_role_pending(&self.db,owner).map_err(|e|e.to_string())?;
        }
        self.fence.current()
    }
}
impl Drop for EconomicLease {fn drop(&mut self){let _=self.db.execute_batch("ROLLBACK");}}

pub(crate) struct FreeFence {custody:crate::settings::daily_complete::FreeJournalCustody,aliases:RewardRoleAliases}
pub(crate) struct FreeLease {fence:Arc<FreeFence>,db:Connection,pair:Option<crate::settings::GuildsecretCrossLock>}
impl FreeFence {
    pub(crate) fn prepare_guildsecret_economic(&self,economic:&crate::settings::recruit::DeferredJournalCustody)->Result<(),String>{
        self.current()?;economic.current()?;
        let origin=crate::settings::GuildsecretCrossOrigin::capture(economic.path(),self.custody.path())?;
        #[cfg(all(test,windows))]test_point("helper-economic-before-pair",economic.path());
        let pair=origin.lock()?;economic.ensure_present()?;
        pair.adopt_economic_after_original_create(economic)?;self.current()?;pair.current()
    }
    pub(crate) fn lease_with_guildsecret_pair(self:&Arc<Self>,economic:&crate::settings::recruit::DeferredJournalCustody)->Result<FreeLease,String>{
        self.current()?;economic.current()?;
        let origin=crate::settings::GuildsecretCrossOrigin::capture(economic.path(),self.custody.path())?;let pair=origin.lock()?;
        self.custody.ensure_present()?;self.current()?;
        pair.adopt_receipts_after_original_create(||self.custody.current())?;
        #[cfg(all(test,windows))]test_point("helper-free-before-sql",self.custody.path());
        let db=Connection::open_with_flags(self.custody.path(),rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|error())?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|error())?;db.execute_batch("BEGIN IMMEDIATE").map_err(|_|error())?;
        let lease=FreeLease{fence:self.clone(),db,pair:Some(pair)};lease.current()?;Ok(lease)
    }
    pub(crate) fn capture(path:&Path,aliases:RewardRoleAliases)->Result<Arc<Self>,String>{
        aliases.current()?;let custody=crate::settings::daily_complete::FreeJournalCustody::capture(path)?;
        let value=Arc::new(Self{custody,aliases});value.current()?;Ok(value)
    }
    fn current(&self)->Result<(),String>{self.aliases.current()?;self.custody.current()}
    pub(crate) fn lease(self:&Arc<Self>)->Result<FreeLease,String>{
        self.current()?;self.custody.ensure_present()?;self.current()?;
        #[cfg(all(test,windows))]test_point("helper-free-before-sql",self.custody.path());
        let db=Connection::open_with_flags(self.custody.path(),rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|error())?;
        db.busy_timeout(Duration::from_secs(5)).map_err(|_|error())?;db.execute_batch("BEGIN IMMEDIATE").map_err(|_|error())?;
        let lease=FreeLease{fence:self.clone(),db,pair:None};lease.current()?;Ok(lease)
    }
}
impl FreeLease {
    pub(crate) fn current(&self)->Result<(),String>{
        if let Some(pair)=&self.pair{pair.current()?;}self.fence.current()?;
        let present:bool=self.db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts' COLLATE NOCASE)",[],|r|r.get(0)).map_err(|_|error())?;
        if present {
            Journal::validate_composite_schema(&self.db)?;
            let mut aliases=self.fence.aliases.identities()?.clone();let(rid,server)=self.fence.aliases.receipt_role()?;
            aliases.insert(crate::legacy_giftcode::role_digest(rid,server)?);
            for identity in aliases {
                Journal::check_for_sender(&self.db,&identity,"helper",None,None)?;
                let pending:bool=self.db.query_row("SELECT EXISTS(SELECT 1 FROM free_reward_receipts WHERE identity=? AND state IN ('reserved','attempted'))",[identity],|r|r.get(0)).map_err(|_|error())?;
                if pending{return Err("该角色原免费生产者尚待核实，未进入小助手socket".into());}
            }
        }
        self.fence.current()?;if let Some(pair)=&self.pair{pair.current()?;}Ok(())
    }
}
impl Drop for FreeLease {fn drop(&mut self){let _=self.db.execute_batch("ROLLBACK");}}

impl Journal {
    // Recheck the fence captured at this same task's actual producer boundary.
    // A second capture would either reject the existing fence or retarget it.
    pub(crate) fn recheck_helper_original_role(&self,source:Option<&Path>,identity:&str,role:&crate::login::gateway::Role)->Result<(),String>{
        match(source,&self.helper_economic){
            (None,None)=>Ok(()),
            (Some(source),Some(fence))=>{
                if fence.custody.path()!=source.join("diamond_spending.sqlite3")
                    ||!fence.roles.iter().any(|owner|owner.identity()==identity&&owner.matches_role(role.rid,&role.server_id)){return Err(error());}
                fence.blackshop_current()
            },
            _=>Err(error()),
        }
    }
    pub(crate) fn with_helper_source(&self,source:Option<&Path>)->Result<Self,String>{
        let Some(source)=source else{return Ok(self.clone());};
        if self.helper_economic.is_some(){return Err(error());}
        let aliases=self.role_aliases.as_ref().ok_or("原免费producer缺少已保存角色排他身份")?;
        let mut value=self.clone();value.helper_economic=Some(EconomicFence::capture(source,aliases.clone())?);Ok(value)
    }
    // The old temporary-account producer keeps its original login contract.
    // Its same original Context role still excludes helper aliases by RID/server;
    // this does not manufacture an AccountGuard or grant a new sender.
    pub(crate) fn with_helper_original_role(&self,source:Option<&Path>,identity:&str,role:&crate::login::gateway::Role)->Result<Self,String>{
        let Some(source)=source else{return Ok(self.clone());};if self.helper_economic.is_some()||self.role_aliases.is_some(){return Err(error());}
        let mut value=self.clone();value.helper_economic=Some(EconomicFence::capture_original_role(source,identity,role)?);Ok(value)
    }
}

#[cfg(all(test,windows))]type Hook=(&'static str,Box<dyn FnOnce(&Path)>);
#[cfg(all(test,windows))]thread_local!{static HOOK:std::cell::RefCell<Option<Hook>>=const{std::cell::RefCell::new(None)};}
#[cfg(all(test,windows))]pub(crate) fn set_test_hook(point:&'static str,hook:Box<dyn FnOnce(&Path)>){HOOK.with(|s|assert!(s.borrow_mut().replace((point,hook)).is_none()));}
#[cfg(all(test,windows))]fn test_point(point:&'static str,path:&Path){let hook=HOOK.with(|s|{let mut held=s.borrow_mut();if held.as_ref().is_some_and(|(p,_)|*p==point){held.take()}else{None}});if let Some((_,hook))=hook{hook(path);}}
#[cfg(all(test,windows))]thread_local!{static PARTIAL:std::cell::Cell<Option<u16>>=const{std::cell::Cell::new(None)};}
#[cfg(all(test,windows))]pub(crate) fn partial_next(command:u16){assert!([14101,24812,29622].contains(&command));PARTIAL.with(|s|assert!(s.replace(Some(command)).is_none()));}
#[cfg(all(test,windows))]pub(crate) fn take_partial(command:u16,bytes:&[u8])->Option<usize>{PARTIAL.with(|s|{if s.get()==Some(command){s.set(None);assert!(bytes.len()>=6);Some(bytes.len()-1)}else{None}})}
#[cfg(all(test,windows))]thread_local!{static WRITTEN:std::cell::RefCell<Vec<(u16,usize,usize)>>=const{std::cell::RefCell::new(Vec::new())};}
#[cfg(all(test,windows))]pub(crate) fn partial_written(command:u16,prefix:usize,total:usize){assert!(prefix>0&&prefix<total);WRITTEN.with(|s|s.borrow_mut().push((command,prefix,total)));}
#[cfg(all(test,windows))]pub(crate) fn take_partial_written()->Vec<(u16,usize,usize)>{WRITTEN.with(|s|std::mem::take(&mut *s.borrow_mut()))}
#[cfg(all(test,windows))]pub(crate) fn reset_test_hooks(){HOOK.with(|s|{s.borrow_mut().take();});PARTIAL.with(|s|s.set(None));WRITTEN.with(|s|s.borrow_mut().clear());}


