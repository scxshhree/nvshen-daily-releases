//! Caller/settings admission only; no task enablement, reservation or native send.
use crate::{
    economic::Journal,
    economic_options::{DonationOptions, EquipmentOptions},
    legacy_admission::{EconomicTask, Guard},
    settings::{EconomicAdmission, Store, TaskSource},
    tasks::Admission,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) mod hotel_date;
#[path = "economic_callers/stonedun_admission.rs"]
pub(crate) mod stonedun_admission;
#[path = "economic_callers/stonedun_funding_origin.rs"]
pub(crate) mod stonedun_origin06;
#[path = "economic_callers/stonedun_public_admission.rs"]
mod stonedun_public;
pub(crate) mod recruit;
#[path="economic_callers/arena235_execution.rs"]
pub(crate) mod arena235;
#[path="economic_callers/guildboss_execution.rs"]
mod guildboss;
#[path="economic_callers/usegift_execution.rs"]
mod usegift;
#[path="economic_callers/helper_execution.rs"]
mod helper;
#[path="economic_callers/heaven_execution.rs"]
mod heaven;
#[path="economic_callers/bossrealm_execution.rs"]
mod bossrealm;
#[path="economic_callers/endless2_execution.rs"]
mod endless2;
#[path="economic_callers/guildbox_execution.rs"]
mod guildbox;
#[path="economic_callers/element_execution.rs"]
mod element;
#[path="economic_callers/story_sweep_execution.rs"]
mod story_sweep;
#[path="economic_callers/daily_complete_execution.rs"]
mod daily_complete;
#[path="economic_callers/festivalclaim_execution.rs"]
mod festivalclaim;
pub(crate) mod source_initialization;
#[path="economic_callers/pyramid_execution.rs"]
mod pyramid;
#[path="economic_callers/blackshop_execution.rs"]
mod blackshop;
#[path = "economic_callers/manual_spending.rs"]
mod manual_spending;
pub use manual_spending::ManualSpendItem;

struct AdmissionOrigin {
    task_source: Option<crate::settings::TaskSource>,
    crossarena:Result<crate::settings::crossarena::Original,String>,
    crossladder:Result<crate::settings::crossladder::Original,String>,
    elitematch:Result<crate::settings::elitematch::Original,String>,
    stargod_draw:Result<crate::settings::stargod_draw::Original,String>,
    trial_training:Result<crate::settings::trial_training::Original,String>,
    practise_primus:Result<crate::settings::practise_primus::Original,String>,
    additional_play:Result<crate::settings::additional_play::Original,String>,
    gemrealm:Result<crate::settings::gemrealm::Original,String>,
    arena_team:Result<crate::settings::arena_team::Original,String>,
    interstellar:Result<crate::settings::interstellar::Original,String>,
    labyrinth:Result<crate::settings::labyrinth::Original,String>,
    blackshop:Result<crate::settings::blackshop::Original,String>,
    shop_purchase:Result<crate::settings::shop_purchase::Original,String>,
    guild_modes:Result<crate::settings::guild_modes::Original,String>,
    home_progression:Result<crate::settings::home_progression::Original,String>,
    store: Store,
    quickbattle: Result<crate::settings::quickbattle::Original, String>,
    hotel_date: Result<crate::settings::hotel_date::Original, String>,
    dispatch_plan: Result<crate::settings::dispatch_plan::Original, String>,
    battlepass: Result<crate::settings::battlepass::Original, String>,
    stonedun: Result<crate::settings::stonedun::Original, String>,
    recruit: Result<crate::settings::recruit::Original, String>,
    arena235:Result<crate::settings::arena235::Original,String>,
    guildboss:Result<crate::settings::guildboss::Original,String>,
    usegift:Result<crate::settings::usegift::Original,String>,
    helper:Result<crate::settings::helper::Original,String>,
    heaven:Result<crate::settings::heaven::Original,String>,
    bossrealm:Result<crate::settings::bossrealm::Original,String>,
    guildsecret:Result<crate::settings::guildsecret::Original,String>,
    endless2:Result<crate::settings::endless2::Original,String>,
    heavenruins:Result<crate::settings::heaven::Original,String>,
    guildbox:Result<crate::settings::guildbox::Original,String>,
    element:Result<crate::settings::element::Original,String>,
    story_sweep:Result<crate::settings::story_sweep::Original,String>,
    daily_complete:Result<crate::settings::daily_complete::Original,String>,
    pyramid:Result<crate::settings::pyramid::Original,String>,
    festivalclaim:Result<crate::settings::festivalclaim::Original,String>,
    cycle_groups:Result<crate::settings::cycle_groups::Original,String>,
}

#[cfg(test)]
pub(crate) mod guildwar_box;

pub(crate) struct TowerFundingAdmission {
    origin: Arc<AdmissionOrigin>,
    economic: EconomicAdmission,
    revision: Option<String>,
    source: PathBuf,
    identity: String,
    role: crate::login::gateway::Role,
    options: crate::tower::TowerOptions,
    policy: crate::spending::Policy,
    policy_hash: String,
    run: TowerRunAdmission,
    journal: Journal,
    budget: crate::spending::Gate,
}

impl ExecutionAdmission {
    #[cfg(test)]
    pub(crate) fn tower_funding(
        &self,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
    ) -> Result<TowerFundingAdmission, String> {
        let identity = crate::spending::identity(account, channel, role.rid, &role.server_id)
            .map_err(|error| error.to_string())?;
        self.recheck_settings()?;
        self.economic
            .first_tower_buy(self.revision.as_deref(), &identity)?;
        self.tower_run(account, channel, role)?.funding()
    }
}

impl TowerFundingAdmission {
    pub(crate) fn recheck(&self) -> Result<(), String> {
        self.origin
            .recheck_settings(self.revision.as_deref(), Some(&self.source))?;
        let (options, policy) = self
            .economic
            .first_tower_buy(self.revision.as_deref(), &self.identity)?;
        if options.saved_values() != self.options.saved_values()
            || serde_json::to_value(policy).map_err(|error| error.to_string())?
                != serde_json::to_value(&self.policy).map_err(|error| error.to_string())?
        {
            return Err("Original Tower settings or role policy changed".into());
        }
        self.run.recheck()
    }
    pub(crate) fn options(&self) -> &crate::tower::TowerOptions {
        &self.options
    }
    pub(crate) fn journal(&self) -> &Journal {
        &self.journal
    }
    pub(crate) fn budget(&self) -> &crate::spending::Gate {
        &self.budget
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn role(&self) -> &crate::login::gateway::Role {
        &self.role
    }
    pub(crate) fn revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }
    pub(crate) fn policy_hash(&self) -> &str {
        &self.policy_hash
    }
}

impl AdmissionOrigin {
    fn recheck_settings(
        &self,
        revision: Option<&str>,
        legacy_source: Option<&Path>,
    ) -> Result<(), String> {
        let source = self.store.recheck_execution_source(revision)?;
        if source.as_deref() != legacy_source {
            return Err("Original settings or legacy source changed".into());
        }
        Ok(())
    }
}

pub(crate) mod dispatch_claim;
#[derive(Clone)]
pub struct ExecutionAdmission {
    scheduler_dispatch:Option<Arc<SchedulerDispatch>>,
    daily_dungeon_lobby:bool,
    full_approval:bool,
    guildsecret_manual_open:Option<(u32,u32)>,
    gem_shortcut:Option<crate::gemrealm::GemShortcut>,
    gem_auto_occupy:Option<crate::gemrealm::AutoGemOccupation>,
    activity_claim_selection: Option<crate::login::service::activity_claim_preview::Selection>,
    complete_four:Option<Arc<crate::daily_complete::DailyStep>>,
    pvp_mode:Option<&'static str>,
    actchain_parent:Option<crate::login::service::actchain_binding::Binding>,actchain_rewards_only:bool,
    origin: Arc<AdmissionOrigin>,
    revision: Option<String>,
    reward: Admission,
    economic: EconomicAdmission,
    source_initialization:Option<Arc<crate::settings::source_initialization::ExecutionLease>>,
    manual_daily_batch_journals:Option<Arc<crate::settings::GuildsecretCrossOrigin>>,
    manual_daily_observer:Option<Arc<dyn Fn(crate::login::service::ManualDailyStep) + Send + Sync>>,
    exploration_owner:Option<Arc<crate::care::runtime_store::exploration::ExplorationRole>>,
}

struct SchedulerDispatch {id:String,attempt:String,targets:Vec<crate::scheduler::Target>}
impl ExecutionAdmission {
    pub fn full_approval(&self) -> bool {
        self.full_approval
    }
    pub fn with_full_approval(mut self, enabled: bool) -> Self {
        self.full_approval = enabled;
        self
    }
    pub(crate) fn for_scheduler(mut self,reservation:&crate::scheduler::Reservation)->Self{
        self.scheduler_dispatch=Some(Arc::new(SchedulerDispatch{id:reservation.id.clone(),attempt:reservation.attempt.clone(),targets:reservation.targets.clone()}));self
    }
    pub(crate) fn require_scheduler_foreground(
        &self, account_id: &str, role: &crate::login::gateway::Role,
    ) -> Result<(), String> {
        if self.scheduler_dispatch.as_ref().is_some_and(|job| {
            matches!(job.targets.as_slice(), [target] if target.account_id == account_id
                && target.rid == role.rid && target.server_id == role.server_id)
        }) {
            Ok(())
        } else {
            Err("原定时预约与前台角色不一致，未执行任务".into())
        }
    }
    pub fn load(
        store: &Store,
        expected: Option<&str>,
        free_journal: &Path,
    ) -> Result<Self, String> {
        if free_journal.file_name().and_then(|name| name.to_str())
            != Some("free-rewards-v1.sqlite3")
        {
            return Err("The reward journal path does not match its existing contract".into());
        }
        store.check_source_initialization_record(expected)?;
        let (saved, legacy_source, economic) = store.execution_admission(expected)?.into_parts();
        if !economic.matches_revision(saved.revision.as_deref()) {
            return Err("Economic settings do not belong to this saved snapshot".into());
        }
        let full_approval = saved.workspace.full_approval;
        let bindings = crate::settings::owned_role_bindings::Bindings::capture(store);
        Ok(Self {
            pvp_mode:None,
            scheduler_dispatch:None,
            daily_dungeon_lobby:false,
            full_approval,
            guildsecret_manual_open:None,
            gem_shortcut:None,
            gem_auto_occupy:None,
            activity_claim_selection:None,
            origin: Arc::new(AdmissionOrigin {
                task_source: saved.task_source,
                store: store.clone(),
                quickbattle: crate::settings::quickbattle::Original::capture(
                    store,
                    saved.revision.as_deref(),
                    legacy_source.as_deref(),
                ),
                // Preserve this admission's source bytes without blocking unrelated tasks.
                hotel_date: crate::settings::hotel_date::Original::capture(
                    store,
                    saved.revision.as_deref(),
                    legacy_source.as_deref(),
                ),
                dispatch_plan: crate::settings::dispatch_plan::Original::capture_at_load(
                    store,
                    saved.revision.as_deref(),
                    legacy_source.as_deref(),
                ),
                battlepass: crate::settings::battlepass::Original::capture(
                    store,
                    saved.revision.as_deref(),
                    legacy_source.as_deref(),
                ),
                stonedun: crate::settings::stonedun::Original::capture_at_load(
                    store,
                    saved.revision.as_deref(),
                    legacy_source.as_deref(),
                ),
                recruit: crate::settings::recruit::Original::capture_at_load(
                    store,
                    saved.revision.as_deref(),
                    legacy_source.as_deref(),
                ),
                arena235:crate::settings::arena235::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                guildboss:crate::settings::guildboss::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                usegift:crate::settings::usegift::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                helper:crate::settings::helper::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                interstellar:crate::settings::interstellar::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                labyrinth:crate::settings::labyrinth::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                heaven:crate::settings::heaven::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                bossrealm:crate::settings::bossrealm::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                guildsecret:crate::settings::guildsecret::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                endless2:crate::settings::endless2::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                heavenruins:crate::settings::heaven::Original::capture_route(store,saved.revision.as_deref(),legacy_source.as_deref(),crate::heaven::Route::Ruins),
                guildbox:crate::settings::guildbox::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                element:crate::settings::element::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                story_sweep:crate::settings::story_sweep::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                daily_complete:crate::settings::daily_complete::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                festivalclaim:crate::settings::festivalclaim::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                cycle_groups:crate::settings::cycle_groups::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                pyramid:if saved.task_source==Some(crate::settings::TaskSource::Local) {
                    crate::settings::pyramid::Original::capture_for_local_group(store,saved.revision.as_deref(),legacy_source.as_deref())
                }else{
                    crate::settings::pyramid::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref())
                },
                blackshop:crate::settings::blackshop::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                shop_purchase:crate::settings::shop_purchase::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                guild_modes:crate::settings::guild_modes::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                home_progression:crate::settings::home_progression::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                crossarena:crate::settings::crossarena::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                crossladder:bindings.clone().and_then(|roles|crate::settings::crossladder::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref(),roles)),
                elitematch:bindings.clone().and_then(|roles|crate::settings::elitematch::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref(),roles)),
                stargod_draw:crate::settings::stargod_draw::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                trial_training:crate::settings::trial_training::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                practise_primus:crate::settings::practise_primus::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                additional_play:crate::settings::additional_play::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref()),
                gemrealm:bindings.clone().and_then(|roles|crate::settings::gemrealm::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref(),roles)),
                arena_team:bindings.and_then(|roles|crate::settings::arena_team::Original::capture(store,saved.revision.as_deref(),legacy_source.as_deref(),roles)),
            }),
            revision: saved.revision,
            source_initialization:None,
            manual_daily_batch_journals:None,
            manual_daily_observer:None,
            exploration_owner:None,complete_four:None,actchain_parent:None,actchain_rewards_only:false,
            reward: Admission {
                journal_path: free_journal.into(),
                legacy_source,
                params: saved.params,
            },
            economic,
        })
    }

    pub(crate) fn reward_admission(&self) -> &Admission {
        &self.reward
    }

    pub fn spending_options(&self) -> crate::spending::Options {
        crate::spending::Options::default().for_full_approval(self.full_approval)
    }

    pub(crate) fn settings_revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }

    pub(crate) fn select(&self, keys: &[String]) -> Result<EconomicSelection, String> {
        if keys.len() > 1000 {
            return Err("Selected task count exceeds its existing bound".into());
        }
        self.recheck_settings()?;
        let mut tasks = BTreeMap::new();
        for key in keys {
            let request = match key.as_str() {
                "donate" => {
                    let options = self.economic.donation(self.revision.as_deref())?;
                    EconomicRequest::Donation(if self.full_approval {
                        options.for_full_approval()
                    } else {
                        options
                    })
                }
                "equipmake" => {
                    let options = self.economic.equipment(self.revision.as_deref())?;
                    EconomicRequest::Equipment(if self.full_approval {
                        options.for_full_approval()
                    } else {
                        options
                    })
                }
                "fx_guilddonate" | "fx_equip" => {
                    return Err(
                        "Fast economic aliases need their original-row settings adapter".into(),
                    );
                }
                _ => continue,
            };
            if tasks.insert(request.task(), request).is_some() {
                return Err("The same canonical economic task was selected twice".into());
            }
        }
        if !self.full_approval && self.origin.task_source.is_none() && tasks.values().any(EconomicRequest::requests_mutation) {
            return Err("Import the original settings before economic mutations".into());
        }
        self.recheck_settings()?;
        Ok(EconomicSelection {
            origin: Arc::clone(&self.origin),
            revision: self.revision.clone(),
            legacy_source: self.reward.legacy_source.clone(),
            tasks,daily_complete:None,
        })
    }

    fn check_selection(&self, selected: &EconomicSelection) -> Result<(), String> {
        if !Arc::ptr_eq(&selected.origin, &self.origin)
            || selected.revision != self.revision
            || selected.legacy_source != self.reward.legacy_source
            || !self.economic.matches_revision(self.revision.as_deref())
        {
            return Err("Economic selection belongs to another settings admission".into());
        }
        if let Some(step)=&selected.daily_complete {
            let request=self.daily_economic_request(step)?;
            if selected.tasks.len()!=1||selected.request(request.task())!=Some(&request) {
                return Err("Original DAILY economic options changed".into());
            }
        }
        Ok(())
    }

    pub(crate) fn recheck_settings(&self) -> Result<(), String> {
        if let Some(step)=&self.complete_four{step.read_current(step.nonce())?;}
        if let Some(lease)=&self.source_initialization {lease.current()?;}
        self.origin.recheck_settings(
            self.revision.as_deref(),
            self.reward.legacy_source.as_deref(),
        )
    }

    pub(crate) fn recheck_selected_settings(
        &self,
        selected: &EconomicSelection,
    ) -> Result<(), String> {
        self.check_selection(selected)?;
        self.recheck_settings()
    }

    fn original_economic_path(&self) -> Result<PathBuf, String> {
        let folder = self
            .reward
            .legacy_source
            .as_ref()
            .ok_or("Import the original settings before economic mutations")?;
        Ok(folder.join("diamond_spending.sqlite3"))
    }

    #[cfg(test)]
    pub(crate) fn prepare_economic(
        &self,
        selected: &EconomicSelection,
        identity: &str,
    ) -> Result<Option<EconomicWriteAdmission>, String> {
        self.prepare_economic_owned(selected, identity, None)
    }

    pub(crate) fn prepare_economic_for_role(
        &self,
        selected: &EconomicSelection,
        identity: &str,
        role: &crate::login::gateway::Role,
    ) -> Result<Option<EconomicWriteAdmission>, String> {
        self.prepare_economic_owned(selected, identity, Some(role))
    }

    fn prepare_economic_owned(
        &self,
        selected: &EconomicSelection,
        identity: &str,
        role: Option<&crate::login::gateway::Role>,
    ) -> Result<Option<EconomicWriteAdmission>, String> {
        self.check_selection(selected)?;
        self.recheck_settings()?;
        let writes: Vec<_> = selected
            .tasks
            .values()
            .filter(|request| request.requests_mutation())
            .map(EconomicRequest::task)
            .collect();
        let Some(first) = writes.first().copied() else {
            return Ok(None);
        };
        let source = self
            .reward
            .legacy_source
            .as_deref()
            .ok_or("Import the original settings before economic mutations")?;
        let fence = if self.origin.task_source == Some(TaskSource::Local) {
            if let Some(step) = &selected.daily_complete {
                if step.identity() != identity || role.is_none_or(|role|
                    step.rid() != role.rid || step.server() != role.server_id
                        || step.role_name() != role.name)
                {
                    return Err("本机经济操作不属于原日常角色".into());
                }
                // The already admitted step holds the original physical workspace lock.
                EconomicFence::LocalDaily(step.clone())
            } else {
                if role.is_none() {
                    return Err("本机经济操作缺少原角色".into());
                }
                let (guard, owner) = Guard::acquire_economic_workspace(source, identity, first)?;
                self.economic.check_local_workspace_owner(&owner)?;
                EconomicFence::LocalStandalone { guard, owner }
            }
        } else {
            EconomicFence::Legacy(Guard::acquire_economic(source, identity, first)?)
        };
        let path = self.original_economic_path()?;
        let journal = match role {
            Some(role) => Journal::for_role(
                &path, identity, role.rid, &role.server_id,
            ).map_err(|error| error.to_string())?,
            None => {
                #[cfg(test)]
                { Journal::new(&path, identity).map_err(|error| error.to_string())? }
                #[cfg(not(test))]
                { return Err("Original economic native role is missing".into()); }
            }
        };
        for task in &writes {
            fence.check(selected, identity, *task)?;
            journal
                .check_admission_with_approval(task.domain(), self.full_approval)
                .map_err(|error| error.to_string())?;
        }
        self.recheck_selected_settings(selected)?;
        Ok(Some(EconomicWriteAdmission {
            origin: Arc::clone(&self.origin),
            fence,
            journal,
            identity: identity.into(),
            revision: self.revision.clone(),
            legacy_source: self.reward.legacy_source.clone(),
            tasks: writes,
        }))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum EconomicRequest {
    Donation(DonationOptions),
    Equipment(EquipmentOptions),
}

impl EconomicRequest {
    pub(crate) fn task(&self) -> EconomicTask {
        match self {
            Self::Donation(_) => EconomicTask::Donation,
            Self::Equipment(_) => EconomicTask::EquipmentDaily,
        }
    }

    pub(crate) fn requests_mutation(&self) -> bool {
        match self {
            Self::Donation(options) => !options.is_read_only(),
            Self::Equipment(options) => !options.is_read_only(),
        }
    }

    #[cfg(test)]
    pub(crate) fn requires_inspection(&self) -> bool {
        match self {
            Self::Donation(options) => options.requires_inspection(),
            Self::Equipment(options) => options.requires_inspection(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct EconomicSelection {
    origin: Arc<AdmissionOrigin>,
    revision: Option<String>,
    legacy_source: Option<PathBuf>,
    tasks: BTreeMap<EconomicTask, EconomicRequest>,
    daily_complete:Option<Arc<crate::daily_complete::DailyStep>>,
}

impl EconomicSelection {
    pub(crate) fn request(&self, task: EconomicTask) -> Option<&EconomicRequest> {
        self.tasks.get(&task)
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }
}

enum EconomicFence {
    Legacy(Guard),
    LocalStandalone {
        guard: Guard,
        owner: crate::settings::recruit::LegacyCustody,
    },
    LocalDaily(Arc<crate::daily_complete::DailyStep>),
}
impl EconomicFence {
    fn check(&self, selected:&EconomicSelection, identity:&str, task: EconomicTask) -> Result<(), String> {
        match self {
            Self::Legacy(guard)=>guard.check_economic(identity,task),
            Self::LocalStandalone { guard, owner } => {
                owner.current()?;
                guard.check_economic(identity, task)
            }
            Self::LocalDaily(step) if step.identity()==identity
                &&selected.daily_complete.as_ref().is_some_and(|held|held.same(step))=>Ok(()),
            Self::LocalDaily(_)=>Err("本机经济操作的原日常步骤已变化".into()),
        }
    }
}

pub(crate) struct EconomicWriteAdmission {
    origin: Arc<AdmissionOrigin>,
    fence: EconomicFence,
    journal: Journal,
    identity: String,
    revision: Option<String>,
    legacy_source: Option<PathBuf>,
    tasks: Vec<EconomicTask>,
}

impl EconomicWriteAdmission {
    pub(crate) fn journal(&self) -> &Journal {
        &self.journal
    }

    fn recheck_settings(&self) -> Result<(), String> {
        self.origin
            .recheck_settings(self.revision.as_deref(), self.legacy_source.as_deref())
    }

    fn recheck_context(
        &self,
        admission: &ExecutionAdmission,
        selected: &EconomicSelection,
        identity: &str,
        task: EconomicTask,
    ) -> Result<(), String> {
        admission.check_selection(selected)?;
        if !Arc::ptr_eq(&self.origin, &admission.origin)
            || !Arc::ptr_eq(&self.origin, &selected.origin)
            || self.identity != identity
            || self.revision != admission.revision
            || self.legacy_source != admission.reward.legacy_source
            || !self.tasks.contains(&task)
            || !selected
                .request(task)
                .is_some_and(EconomicRequest::requests_mutation)
        {
            return Err("Held economic admission does not match this selected task".into());
        }
        self.recheck_settings()?;
        self.fence.check(selected, identity, task)?;
        self.recheck_settings()
    }

    pub(crate) fn recheck_before_reservation(
        &self,
        admission: &ExecutionAdmission,
        selected: &EconomicSelection,
        identity: &str,
        task: EconomicTask,
    ) -> Result<(), String> {
        self.recheck_context(admission, selected, identity, task)?;
        self.journal
            .check_admission_with_approval(task.domain(), admission.full_approval)
            .map_err(|error| error.to_string())?;
        self.recheck_settings()
    }

    // The journal's own reserve/prepare owns its row after initial clear admission.
    pub(crate) fn recheck_before_native_reads(
        &self,
        admission: &ExecutionAdmission,
        selected: &EconomicSelection,
        identity: &str,
        task: EconomicTask,
    ) -> Result<(), String> {
        self.recheck_context(admission, selected, identity, task)
    }
}

#[cfg(test)]
#[path = "economic_callers_tests.rs"]
mod tests;

#[path = "economic_callers/equipment_daily_selected_admission.rs"]
mod equipment_daily_selected;
pub(crate) use equipment_daily_selected::ServerSelectedDailyAdmission;

#[path = "tower_run_admission.rs"]
mod tower_run;
pub(crate) use tower_run::TowerRunAdmission;
#[path = "daily_submission_admission.rs"]
mod daily_submission;
pub(crate) use daily_submission::Admission as DailySubmissionAdmission;

#[path = "economic_callers/dispatch_plan_admission.rs"]
pub(crate) mod dispatch_plan;

pub(crate) mod quickbattle;

#[path = "economic_callers/pass_admission.rs"]
pub(crate) mod battlepass;

impl ExecutionAdmission{
    fn daily_economic_request(&self,step:&crate::daily_complete::DailyStep)->Result<EconomicRequest,String> {
        step.require_execution_origin(self)?;step.read_current(step.nonce())?;
        if !step.native_qualified()?{return Err("Foreign original DAILY economic step".into());}
        match step.key() {
            "donate"=>{
                let options=DonationOptions::parse(Some(step.parameters()?))?;
                if options!=self.economic.donation(self.revision.as_deref())? {
                    return Err("Original DAILY donation options changed".into());
                }
                Ok(EconomicRequest::Donation(options))
            }
            "equipmake"=>{
                let roots=crate::economic_options::ValidatedEquipmentRoots::bundled()?;
                Ok(EconomicRequest::Equipment(EquipmentOptions::parse(Some(step.parameters()?),&roots)?))
            }
            _=>Err("Foreign original DAILY economic step".into()),
        }
    }

    pub(crate) fn select_daily_economic_v8(&self,step:Arc<crate::daily_complete::DailyStep>)->Result<EconomicSelection,String>{
        let request=self.daily_economic_request(&step)?;
        let tasks=BTreeMap::from([(request.task(),request)]);
        self.recheck_settings()?;
        Ok(EconomicSelection{origin:self.origin.clone(),revision:self.revision.clone(),legacy_source:self.reward.legacy_source.clone(),tasks,daily_complete:Some(step)})
    }
}

#[path="economic_callers/guildsecret_execution.rs"]
mod guildsecret;
#[path="economic_callers/interstellar_execution.rs"]mod interstellar;
#[path="economic_callers/exploration_execution.rs"]mod exploration;

#[path="economic_callers/crossarena_execution.rs"]mod crossarena;

#[path="economic_callers/labyrinth_execution.rs"]mod labyrinth;
#[path="economic_callers/crossladder_execution.rs"]mod crossladder;

#[path="economic_callers/trial_training_execution.rs"]mod trial_training;

#[path="economic_callers/stargod_draw_execution.rs"]mod stargod_draw;
#[path="economic_callers/shop_purchase_execution.rs"]mod shop_purchase;

#[path="economic_callers/arena_team_execution.rs"]mod arena_team;
#[path="economic_callers/practise_primus_execution.rs"]mod practise_primus;

#[path="economic_callers/gemrealm_execution.rs"]mod gemrealm;
#[path="economic_callers/elitematch_execution.rs"]mod elitematch;

#[path="economic_callers/home_progression_execution.rs"]mod home_progression;
#[path="economic_callers/cycle_groups_execution.rs"]mod cycle_groups;
#[path="economic_callers/activity_entries_execution.rs"]mod activity_entries;
#[path="economic_callers/additional_play_execution.rs"]mod additional_play;

#[path="economic_callers/guild_modes_execution.rs"]mod guild_modes;
#[path="economic_callers/actchain_execution.rs"]mod actchain;

#[path="economic_callers/pvp_execution.rs"]
mod pvp_execution;
#[path="economic_callers/complete_four.rs"]mod complete_four;
