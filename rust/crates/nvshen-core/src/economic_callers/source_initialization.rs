//! Local initialization is bound to this SAME original selection/request. It
//! grants neither a native sender nor budget, reservation, result or replay.
use super::*;
use crate::{accounts::{AccountGuard,BatchSelection},login::gateway::Role};
use tokio_util::sync::CancellationToken;

pub(crate) struct Request {
    execution:ExecutionAdmission,
    roles:Vec<(AccountGuard,String,String,Role)>,
    keys:Vec<String>,
    cancel:CancellationToken,
}
impl Request {
    pub(crate) fn binding_digest(&self)->Result<String,String> {
        self.current()?;
        let roles=self.roles.iter().map(|(_,account,channel,role)|(account,channel,role.rid,&role.server_id,&role.name)).collect::<Vec<_>>();
        let bytes=serde_json::to_vec(&("original-source-initialization-request-v1",self.execution.settings_revision(),&self.keys,roles)).map_err(|e|e.to_string())?;
        use sha2::Digest;Ok(format!("{:x}",sha2::Sha256::digest(bytes)))
    }
    pub(crate) fn current(&self)->Result<(),String> {
        if self.cancel.is_cancelled() || self.keys.is_empty() || self.roles.is_empty() {return Err("原来源初始化请求已停止或缺少拥有者".into());}
        if self.roles.len()>1000 {return Err("来源角色范围过大".into());}
        self.execution.recheck_settings()?;
        // Reuse the original load's already-retained protected/source/config
        // custody. A matching current JSON/revision is not a replacement owner.
        self.execution.story_sweep_original()?.current()?;
        let mut accounts=std::collections::BTreeSet::new();let mut roles=std::collections::BTreeSet::new();
        for(guard,account,channel,role)in &self.roles {
            if !accounts.insert((account,channel))||!roles.insert((role.rid,&role.server_id)) {return Err("来源初始化角色或账号重复".into());}
            guard.require_original(account,channel,role).map_err(|e|e.to_string())?;
            guard.recheck().map_err(|e|e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(all(test,windows))]
#[path="source_initialization_tests.rs"]
mod tests;

impl ExecutionAdmission {
    fn source_writes_for(&self,keys:&[String],roles:&[(String,String,Role)],maintenance:bool)->Result<bool,String> {
        if keys.is_empty() || keys.len()>1000 {return Err("来源初始化没有原任务选择".into());}
        let plan=crate::plan(keys)?;let runnable=plan.runnable;
        #[cfg(all(test,windows))]
        let runnable=runnable||crate::tasks::recruit_entry180_fixture::admitted(keys);
        if !runnable {return Err(plan.reason.into());}
        let local_daily=maintenance&&self.origin.task_source==Some(crate::settings::TaskSource::Local)
            &&keys.iter().any(|key|matches!(key.as_str(),"donate"|"equipmake"));
        if local_daily {self.daily_complete_original()?.current()?;}
        let mut writes=false;
        for key in keys {
            writes|=match key.as_str() {
                "resources"|"gapscan"|"shops"=>false,
                "bag"=>{crate::inventory::Options::from_saved(self.reward.params.get(key).ok_or("缺少背包已保存参数")?)?;false},
                "pvp"=>crate::free_rewards::PvpOptions::from_saved(self.reward.params.get(key).ok_or("缺少PVP已保存参数")?)?.writes(),
                "giftcode"=>{
                    let options=crate::giftcode_sources::Options::from_saved(self.reward.params.get(key).ok_or("缺少禮包碼已保存参数")?)?;
                    let source=self.reward.legacy_source.as_deref().ok_or("禮包碼原文件目录未确认")?;
                    crate::giftcode_sources::load_plan(source,&options)?;!options.dry()
                },
                "festival"=>{let options=crate::free_rewards::FestivalOptions::from_saved(self.reward.params.get(key).ok_or("缺少盛典已保存参数")?)?;!options.preview()&&options.enabled()},
                "orderact"=>{let options=crate::free_rewards::NewOrderOptions::from_saved(self.reward.params.get(key).ok_or("缺少英靈戰令已保存参数")?)?;!options.preview()&&options.enabled()},
                "homepet"=>{let options=crate::free_rewards::HomePetOptions::from_saved(self.reward.params.get(key).ok_or("缺少萌寵已保存参数")?)?;!options.preview()&&options.enabled()},
                "friendenergy"=>{let options=crate::free_rewards::FriendOptions::from_saved(self.reward.params.get(key).ok_or("缺少好友已保存参数")?)?;!options.dry&&options.enabled()},
                "vediolike"=>{let options=crate::free_rewards::ReplayOptions::from_saved(self.reward.params.get(key).ok_or("缺少錄像館已保存参数")?)?;!options.dry&&options.enabled()},
                "goldtouch" if maintenance=>true,
                "guildboss"=>!(if maintenance {self.guildboss_daily_options()?}else{self.guildboss_options()?}).non_consuming(),
                "arena"=>!(if maintenance {self.arena315_daily_options()?}else{self.arena315_options()?}).non_consuming(),
                "interstellar"=>maintenance||self.interstellar_options()?.writes(),
                "gemrealm"=>maintenance||self.gemrealm_options(key)?.writes(),
                "trial"|"training"=>self.trial_training_options(key)?.writes(),
                "arenateam"|"arenamany"=>self.arena_team_options(key)?.writes(),
                "practise"|"primus"=>self.practise_primus_options(key)?.writes(),
                "chains"|"valentine"|"totem"=>self.additional_play_options(key)?.writes(),
                "crossarena"=>self.crossarena_options()?.writes(),
                "crossladder"=>self.crossladder_options()?.writes(),
                "elitematch"=>self.elitematch_options()?.writes(),
                "actchain"=>self.actchain_options()?.writes(),
                "actclaim" if maintenance=>self.pyramid_complete_options()?.writes(),
                "actclaim"|"starup"=>self.activity_entry_binding(key)?.options().writes(),
                key if crate::cycle_groups::KEYS.contains(&key)=>self.cycle_groups_options(key)?.writes(),
                "stargodup"|"wish"=>self.stargod_draw_options(key)?.writes(),
                "exchange"|"mallbuy"|"mallbuy_daily"=>self.shop_purchase_options(key)?.writes(),
                "guildrace" if maintenance=>return Err("公會副本仅限手动".into()),
                "guildrace"|"guildwar"=>self.guild_modes_options(key)?.writes(),
                "homeworld"|"halidom"|"yanfu"=>self.home_progression_options(key)?.writes(),
                "labyrinth"=>maintenance||self.labyrinth_options()?.writes(),
                "helper"=>self.helper_options()?.writes(),
                "guildbox"=>self.guildbox_options()?.writes(),
                "guildsecret"=>self.guildsecret_options()?.writes(),
                "element"=>if maintenance {self.element_complete_options()?.writes()}else{self.element_options()?.writes()},
                "festivalclaim"=>self.festivalclaim_options()?.writes(),

                "heaven"=>if maintenance {self.heaven_complete_options()?.writes()}else{self.heaven_options()?.writes()},
                "bossrealm"=>if maintenance{self.bossrealm_complete_options()?.writes()}else{self.bossrealm_options()?.writes()},
                "endless2"=>if maintenance {self.endless2_complete_options()?.writes()}else{self.endless2_options()?.writes()},
                "heavenruins"=>self.heavenruins_options()?.writes(),
                "usegift"=>self.usegift_options()?.writes(),
                "sweep"=>self.story_sweep_options()?.writes(),
                "stonedun"=>!self.stonedun_options()?.non_consuming(),
                "date"=>{let options=self.hotel_date_options()?;!options.dry&&!options.tiers.is_empty()},
                "fastcombat"=>self.quickbattle_options()?.writes(),
                "blackshop"=>self.blackshop_options()?.writes(),
                "battlepass"=>!self.battlepass_options()?.preview(),
                "tower"=>{let value=self.tower_options()?.saved_values();value["dry_run"]!=true&&value["times"].as_u64().is_some_and(|v|v>0)},
                "recruit"=>{
                    let value=self.recruit_options()?.normalized_values();
                    value["dry_run"]!=true && ["high_times","normal_times","friend_times"].iter().any(|key|value[key].as_u64().is_some_and(|v|v>0))
                },
                "dispatch"=>{
                    let entry=if maintenance {crate::dispatch_plan::Entry::Maintenance}else{crate::dispatch_plan::Entry::Manual};
                    let mut needed=false;
                    for(account,channel,role)in roles {
                        let prepared=self.preflight_dispatch_read(account,channel,role,entry)?;
                        let plan=prepared.preflight_plan();let phase=plan.phases();
                        needed|=!plan.options().dry && (phase.prepare_idle||phase.maintenance_idle||phase.claim||phase.assign||phase.refresh);
                    }
                    needed
                },
                "donate" if local_daily=>!self.economic.donation(self.revision.as_deref())?.is_read_only(),
                "equipmake" if local_daily=>true,
                "donate"|"equipmake"=>{
                    let selection=self.select(std::slice::from_ref(key))?;
                    selection.tasks.values().any(EconomicRequest::requests_mutation)
                },
                _=>{
                    let params=self.reward.params.get(key).ok_or("原任务参数缺失")?;
                    let options=crate::tasks::RewardOptions::from_saved(key,params)?;
                    !options.dry&&options.enabled
                },
            };
        }
        Ok(writes)
    }
    fn prepared_existing_source(&self,keys:&[String],roles:&[(String,String,Role)],cancel:&CancellationToken,maintenance:bool)->Result<Option<Self>,String> {
        self.recheck_settings()?;
        if !self.source_writes_for(keys,roles,maintenance)? || self.reward.legacy_source.is_none() {return Ok(Some(self.clone()));}
        if cancel.is_cancelled() {return Err("原来源初始化请求已停止".into());}
        if let Some(lease)=&self.source_initialization {lease.current()?;return Ok(Some(self.clone()));}
        if let Some(lease)=self.origin.store.existing_source_execution(self.revision.as_deref()).map_err(|error|{
            #[cfg(test)] eprintln!("[source-initialization-refusal] point=existing-execution error={error}");
            error
        })? {
            let mut prepared=self.clone();prepared.source_initialization=Some(lease);prepared.recheck_settings()?;
            if cancel.is_cancelled() {return Err("原来源初始化请求已停止".into());}
            return Ok(Some(prepared));
        }
        Ok(None)
    }
    pub(crate) fn prepare_source_roles(&self,keys:&[String],roles:Vec<(AccountGuard,String,String,Role)>,cancel:CancellationToken,maintenance:bool)->Result<Self,String> {
        let described=roles.iter().map(|(_,account,channel,role)|(account.clone(),channel.clone(),role.clone())).collect::<Vec<_>>();
        if let Some(prepared)=self.prepared_existing_source(keys,&described,&cancel,maintenance)? {return Ok(prepared);}
        let request=Request {execution:self.clone(),roles,keys:keys.to_vec(),cancel};request.current().map_err(|error|{
            #[cfg(test)] eprintln!("[source-initialization-refusal] point=initial-request error={error}");
            error
        })?;
        let lease=self.origin.store.prepare_source_lock(self.revision.as_deref(),&request).map_err(|error|{
            #[cfg(test)] eprintln!("[source-initialization-refusal] point=prepare-lock error={error}");
            error
        })?;
        let mut prepared=self.clone();prepared.source_initialization=Some(lease);prepared.recheck_settings().map_err(|error|{
            #[cfg(test)] eprintln!("[source-initialization-refusal] point=prepared-settings error={error}");
            error
        })?;Ok(prepared)
    }
    fn prepare_selection_source(&self,selection:&BatchSelection,keys:&[String],cancel:CancellationToken,maintenance:bool)->Result<Self,String> {
        selection.recheck().map_err(|e|e.to_string())?;
        let described=selection.iter().map(|(summary,account)| {
            let role=summary.primary_role.as_ref().ok_or("来源初始化角色未绑定")?;
            Ok((account.account.to_string(),account.channel.id().to_owned(),Role {rid:role.rid,server_id:role.server_id.clone(),name:role.name.clone(),level:0}))
        }).collect::<Result<Vec<_>,String>>()?;
        if let Some(prepared)=self.prepared_existing_source(keys,&described,&cancel,maintenance)? {selection.recheck().map_err(|e|e.to_string())?;return Ok(prepared);}
        let roles=selection.iter().zip(described).map(|((summary,_),(account,channel,role))| {
            let guard=selection.guard_for(&summary.id).map_err(|e|e.to_string())?.ok_or("来源初始化缺少原保存账号拥有者")?;
            Ok((guard,account,channel,role))
        }).collect::<Result<Vec<_>,String>>()?;
        self.prepare_source_roles(keys,roles,cancel,maintenance)
    }
    pub(crate) fn prepare_batch_source(&self,selection:&BatchSelection,keys:&[String],cancel:CancellationToken)->Result<Self,String> {
        self.prepare_selection_source(selection,keys,cancel,false)
    }

    pub(crate) fn prepare_selected_reward_journals(&self, keys: &[String]) -> Result<(), String> {
        let Some(source) = self.reward.legacy_source.as_deref() else { return Ok(()) };
        let reward_keys: Vec<_> = keys.iter().filter(|key| {
            crate::receipts::TASKS.contains(&key.as_str()) || matches!(key.as_str(), "actdaily" | "actchest")
        }).cloned().collect();
        if reward_keys.is_empty() || !self.source_writes_for(&reward_keys, &[], false)? {
            return Ok(());
        }
        self.recheck_settings()?;
        crate::login::legacy_process::ensure_absent()?;
        // Concurrent producers must bind the same initial pair, not race to create it.
        crate::receipts::Journal::new(&self.reward.journal_path)
            .with_guildsecret_cross(Some(source))?.prepare_batch_journals()?;
        self.recheck_settings()
    }
    /// Commit controlled creation before a real caretaker probe, then release
    /// only this temporary preparation lease. Probe's original revision/current
    /// checks remain live; an actual plan reacquires the full lease below.
    pub(crate) fn prepare_caretaker_probe_source(&self,selection:&BatchSelection,profile:&serde_json::Value,cancel:CancellationToken)->Result<Self,String> {
        let prepared=self.prepare_caretaker_source(selection,profile,cancel)?;
        prepared.recheck_settings()?;drop(prepared);self.recheck_settings()?;Ok(self.clone())
    }
    pub(crate) fn prepare_caretaker_source(&self,selection:&BatchSelection,profile:&serde_json::Value,cancel:CancellationToken)->Result<Self,String> {
        selection.recheck().map_err(|e|e.to_string())?;
        let saved=self.origin.store.snapshot()?;
        if saved.revision!=self.revision||saved.care!=*profile {return Err("原托管方案已变化，未初始化来源".into());}
        let mut keys=Vec::new();
        for(summary,account)in selection.iter() {
            let role=summary.primary_role.as_ref().ok_or("托管来源角色未绑定")?;
            let identity=crate::spending::identity(&account.account,account.channel.id(),role.rid,&role.server_id).map_err(|e|e.to_string())?;
            let effective=crate::care::for_identity(profile,&identity)?;
            if effective["goldtouch"]["enabled"]==true&&!keys.iter().any(|key|key=="goldtouch"){keys.push("goldtouch".into());}
            if effective["gem"]["enabled"]==true&&!keys.iter().any(|key|key=="gemrealm"){keys.push("gemrealm".into());}
            if effective["exploration"]["enabled"]==true {
                for kind in ["interstellar","labyrinth"] {
                    if effective["exploration"][kind]==true&&!keys.iter().any(|key|key==kind){keys.push(kind.into());}
                }
            }
            if effective["daily"]["enabled"]==true {
                for key in crate::care::planner::daily_coverage().0 {if !keys.iter().any(|value|value==&key) {keys.push(key);}}
            }
            if (effective["dispatch"]["enabled"]==true||effective["dispatch"]["idle_enabled"]==true)&&!keys.iter().any(|key|key=="dispatch") {keys.push("dispatch".into());}
        }
        if keys.is_empty() {return Ok(self.clone());}
        self.prepare_selection_source(selection,&keys,cancel,true)
    }
}
