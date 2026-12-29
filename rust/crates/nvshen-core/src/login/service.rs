use super::{
    auth::{AdmittedSourceGuard, AuthClient},
    directory::Directory,
    gateway::{self, Discovery, Role},
    Channel, Credentials, Error,
};
use crate::{
    policy::{
        license::LicenseGuard,
        version::{self, VerifiedPolicy},
    },
    transport::Session,
};
use serde::Serialize;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

// Independent development identity, not the Python release sequence or its artifact identity.

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub generation: u64,
    pub phase: String,
    pub roles: Vec<Role>,
    pub discovery_complete: bool,
    pub failed_servers: Vec<String>,
    pub selected: Option<Role>,
    pub assets: Option<Value>,
    pub connected: bool,
    pub account: Option<String>,
    pub channel: Option<Channel>,
    pub auto_reconnect: bool,
    pub activity_epoch: u64,
    pub inventory_epoch: u64,
    pub recovery: super::recovery::Snapshot,
}

/// Non-credential fingerprint of the idle foreground connection.
#[derive(Debug, PartialEq, Eq)]
pub struct ManualSpendingScope {
    generation: u64,
    account: String,
    channel: Channel,
    role: Role,
    nonce: crate::assets::SessionNonce,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum LicenseStatus {
    Enabled,
    Unavailable,
}

struct Context {
    credentials: Credentials,
    account: Zeroizing<String>,
    password: Zeroizing<String>,
    channel: Channel,
    account_guard: Option<crate::accounts::AccountGuard>,
    directory: Directory,
    discovery: Discovery,
    session: Option<Session>,
    selected: Option<Role>,
    assets: Option<Value>,
    activities: Option<crate::activities::Cache>,
    activity_details: std::collections::HashMap<u32, crate::activities::details::Cache>,
    generation: u64,
    _account_lease: super::lease::Lease,
    role_lease: Option<super::lease::Lease>,
    recovery: super::recovery::Recovery,
}

enum RoleQueryTarget {
    Unpinned(Option<String>),
    Pinned(Role),
}

fn login_stage_error(stage: &str, error: Error) -> String {
    match error {
        Error::Timeout | Error::Network | Error::Http(_) => format!("{stage}：{error}"),
        _ => error.to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn discover_pinned_role(
    client: &AuthClient,
    credentials: &Credentials,
    account: &str,
    channel: Channel,
    directory: &Directory,
    original: &Role,
    cancel: &CancellationToken,
    guard: Option<&crate::accounts::AccountGuard>,
    source: Option<&AdmittedSourceGuard>,
) -> Result<Discovery, String> {
    const MAX_GATEWAYS: usize = 6;
    let lookup = |server| {
        gateway::discover_admitted(
            credentials, account, channel, directory, &[], Some(server), cancel, guard, source,
        )
    };
    let mut discovery = Box::pin(lookup(original.server_id.as_str()))
        .await
        .map_err(|error| login_stage_error("核验角色", error))?;
    let mut incomplete = !discovery.complete;
    let mut failure = discovery.last_failure.take();
    discovery.retain_original(original);
    if !discovery.roles.is_empty() {
        return Ok(discovery);
    }

    // A merged shard may list the original role at a different gateway.
    let hints = match client.fetch_role_hints(directory, credentials, channel, cancel).await {
        Ok(hints) => hints,
        Err(error @ (Error::Cancelled | Error::AccountSource(_) | Error::AdmittedSource(_))) => {
            return Err(error.to_string());
        }
        Err(_) => {
            incomplete = true;
            Vec::new()
        }
    };
    for server in hints.iter().filter(|id| {
        id.as_str() != original.server_id && directory.servers.contains_key(id.as_str())
    }).take(MAX_GATEWAYS - 1) {
        let mut discovery = Box::pin(lookup(server.as_str()))
            .await
            .map_err(|error| login_stage_error("核验角色", error))?;
        incomplete |= !discovery.complete;
        discovery.retain_original(original);
        if !discovery.roles.is_empty() {
            return Ok(discovery);
        }
        if failure.is_none() {
            failure = discovery.last_failure;
        }
    }
    if let Some(failure) = failure {
        Err(format!("{failure}，未进入其他角色"))
    } else if incomplete {
        Err("部分区服未完成角色查询，未进入其他角色".into())
    } else {
        Err("本次未返回已绑定角色，未进入其他角色".into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(transparent)]
pub struct ForegroundRequestId(uuid::Uuid);

tokio::task_local! { static PAGE_REQUEST: ForegroundRequestId; }

impl ForegroundRequestId {
    pub async fn run<F: std::future::Future>(self, work: F) -> F::Output {
        PAGE_REQUEST.scope(self, work).await
    }
}

struct Operation {
    page_request: Option<ForegroundRequestId>,
    holy_refine:bool,
    blackshop_live:std::sync::Arc<AtomicBool>,
    shop_purchase_live:std::sync::Arc<AtomicBool>,
    guild_modes_live:std::sync::Arc<AtomicBool>,
    home_progression_live:std::sync::Arc<AtomicBool>,
    crossarena_live:std::sync::Arc<AtomicBool>,
    generation: u64,
    cancel: CancellationToken,
    automatic: bool,
    dispatch_read_live: std::sync::Arc<AtomicBool>,
    stonedun_read_live: std::sync::Arc<AtomicBool>,
    recruit_read_live: std::sync::Arc<AtomicBool>,
    arena235_live:std::sync::Arc<AtomicBool>,
    guildboss_live:std::sync::Arc<AtomicBool>,
    usegift_live:std::sync::Arc<AtomicBool>,
    helper_live:std::sync::Arc<AtomicBool>,
    interstellar_live:std::sync::Arc<AtomicBool>,
    heaven_live:std::sync::Arc<AtomicBool>,
    bossrealm_live:std::sync::Arc<AtomicBool>,
    guildsecret_live:std::sync::Arc<AtomicBool>,
    labyrinth_live:std::sync::Arc<AtomicBool>,
    endless2_live:std::sync::Arc<AtomicBool>,
    guildbox_live:std::sync::Arc<AtomicBool>,
    element_live:std::sync::Arc<AtomicBool>,
    story_sweep_live:std::sync::Arc<AtomicBool>,
    pyramid_live:std::sync::Arc<AtomicBool>,
    festivalclaim_live:std::sync::Arc<AtomicBool>,
}

impl Operation {
    fn new_live_pair(
        page_request: Option<ForegroundRequestId>,
        generation: u64,
        cancel: CancellationToken,
        automatic: bool,
    ) -> (Self, Self) {
        let dispatch_read_live = std::sync::Arc::new(AtomicBool::new(true));
        let stonedun_read_live = std::sync::Arc::new(AtomicBool::new(true));
        let recruit_read_live = std::sync::Arc::new(AtomicBool::new(true));
        let arena235_live = std::sync::Arc::new(AtomicBool::new(true));
        let guildboss_live = std::sync::Arc::new(AtomicBool::new(true));
        let usegift_live = std::sync::Arc::new(AtomicBool::new(true));
        let helper_live = std::sync::Arc::new(AtomicBool::new(true));
        let interstellar_live = std::sync::Arc::new(AtomicBool::new(true));
        let heaven_live = std::sync::Arc::new(AtomicBool::new(true));
        let bossrealm_live = std::sync::Arc::new(AtomicBool::new(true));
        let guildsecret_live = std::sync::Arc::new(AtomicBool::new(true));
        let labyrinth_live = std::sync::Arc::new(AtomicBool::new(true));
        let endless2_live = std::sync::Arc::new(AtomicBool::new(true));
        let guildbox_live = std::sync::Arc::new(AtomicBool::new(true));
        let element_live = std::sync::Arc::new(AtomicBool::new(true));
        let story_sweep_live = std::sync::Arc::new(AtomicBool::new(true));
        let pyramid_live = std::sync::Arc::new(AtomicBool::new(true));
        let blackshop_live = std::sync::Arc::new(AtomicBool::new(true));
        let shop_purchase_live = std::sync::Arc::new(AtomicBool::new(true));
        let guild_modes_live = std::sync::Arc::new(AtomicBool::new(true));
        let home_progression_live = std::sync::Arc::new(AtomicBool::new(true));
        let crossarena_live = std::sync::Arc::new(AtomicBool::new(true));
        let festivalclaim_live = std::sync::Arc::new(AtomicBool::new(true));
        let stored = Self {
            page_request,
            holy_refine: false,
            generation,
            cancel: cancel.clone(),
            automatic,
            dispatch_read_live: dispatch_read_live.clone(),
            stonedun_read_live: stonedun_read_live.clone(),
            recruit_read_live: recruit_read_live.clone(),
            arena235_live: arena235_live.clone(),
            guildboss_live: guildboss_live.clone(),
            usegift_live: usegift_live.clone(),
            helper_live: helper_live.clone(),
            interstellar_live: interstellar_live.clone(),
            heaven_live: heaven_live.clone(),
            bossrealm_live: bossrealm_live.clone(),
            guildsecret_live: guildsecret_live.clone(),
            labyrinth_live: labyrinth_live.clone(),
            endless2_live: endless2_live.clone(),
            guildbox_live: guildbox_live.clone(),
            element_live: element_live.clone(),
            story_sweep_live: story_sweep_live.clone(),
            pyramid_live: pyramid_live.clone(),
            blackshop_live: blackshop_live.clone(),
            shop_purchase_live: shop_purchase_live.clone(),
            guild_modes_live: guild_modes_live.clone(),
            home_progression_live: home_progression_live.clone(),
            crossarena_live: crossarena_live.clone(),
            festivalclaim_live: festivalclaim_live.clone(),
        };
        let owned = Self {
            page_request,
            holy_refine: false,
            generation,
            cancel,
            automatic,
            dispatch_read_live,
            stonedun_read_live,
            recruit_read_live,
            arena235_live,
            guildboss_live,
            usegift_live,
            helper_live,
            interstellar_live,
            heaven_live,
            bossrealm_live,
            guildsecret_live,
            labyrinth_live,
            endless2_live,
            guildbox_live,
            element_live,
            story_sweep_live,
            pyramid_live,
            blackshop_live,
            shop_purchase_live,
            guild_modes_live,
            home_progression_live,
            crossarena_live,
            festivalclaim_live,
        };
        (stored, owned)
    }

    fn mark_all_inactive(&self) {
        self.dispatch_read_live.store(false, Ordering::SeqCst);
        self.stonedun_read_live.store(false, Ordering::SeqCst);
        self.recruit_read_live.store(false, Ordering::SeqCst);
        self.arena235_live.store(false, Ordering::SeqCst);
        self.guildboss_live.store(false, Ordering::SeqCst);
        self.usegift_live.store(false, Ordering::SeqCst);
        self.helper_live.store(false, Ordering::SeqCst);
        self.interstellar_live.store(false, Ordering::SeqCst);
        self.heaven_live.store(false, Ordering::SeqCst);
        self.bossrealm_live.store(false, Ordering::SeqCst);
        self.guildsecret_live.store(false, Ordering::SeqCst);
        self.labyrinth_live.store(false, Ordering::SeqCst);
        self.endless2_live.store(false, Ordering::SeqCst);
        self.guildbox_live.store(false, Ordering::SeqCst);
        self.element_live.store(false, Ordering::SeqCst);
        self.story_sweep_live.store(false, Ordering::SeqCst);
        self.pyramid_live.store(false, Ordering::SeqCst);
        self.blackshop_live.store(false, Ordering::SeqCst);
        self.shop_purchase_live.store(false, Ordering::SeqCst);
        self.guild_modes_live.store(false, Ordering::SeqCst);
        self.home_progression_live.store(false, Ordering::SeqCst);
        self.crossarena_live.store(false, Ordering::SeqCst);
        self.festivalclaim_live.store(false, Ordering::SeqCst);
    }
}

/// One explicit foreground login. Background role ownership is added with the batch scheduler.
#[path="service/holy_refine_service.rs"]
mod holy_refine_service;
#[path = "service/role_lookup.rs"]
mod role_lookup;
pub use role_lookup::RoleLookupResult;
#[cfg(all(test,windows))]
#[path="service/holy_refine_tests.rs"]
mod holy_refine_tests;
pub struct LoginService {
    client: AuthClient,
    context: Mutex<Option<Context>>,
    operation: std::sync::Mutex<Option<Operation>>,
    generation: std::sync::Arc<AtomicU64>,
    phase: std::sync::Mutex<String>,
    license: Mutex<LicenseGuard>,
    version: Mutex<Option<VerifiedPolicy>>,
    lease_root: std::path::PathBuf,
    auto_reconnect: AtomicBool,
    recovery_held: AtomicBool,
    closing: AtomicBool,
    power_paused:AtomicBool,
    published: std::sync::Mutex<Option<(Snapshot, Option<crate::transport::Observer>)>>,
    activity_claim_confirmation: std::sync::Mutex<Option<activity_claim_preview::Confirmation>>,
    labyrinth_merchant_offer: std::sync::Mutex<Option<labyrinth_merchant::Offer>>,
    #[cfg(all(test, windows))]
    tower_batch_pause: Option<std::sync::Arc<tower_public_batch_tests::BatchPause>>,
}

fn check_account_source(
    guard: Option<&crate::accounts::AccountGuard>,
) -> Result<(), String> {
    guard.map_or(Ok(()), |guard| guard.recheck().map_err(|e| e.to_string()))
}

fn check_login_sources(
    account_guard: Option<&crate::accounts::AccountGuard>,
    source_guard: Option<&AdmittedSourceGuard>,
) -> Result<(), String> {
    check_account_source(account_guard)?;
    source_guard.map_or(Ok(()), AdmittedSourceGuard::recheck)
}

fn check_reward_dispatch(
    legacy: Option<&crate::legacy_admission::Guard>,
    identity: &str,
    key: &str,
    settings: crate::tasks::RewardOptions,
) -> Result<(), String> {
    if !settings.dry && settings.enabled {
        let guard = legacy.ok_or("旧版任务记录核验锁未持有")?;
        guard.check_task(identity, key)?;
        for task in settings.receipt_tasks(key) {
            guard.check_task(identity, task)?;
        }
    }
    Ok(())
}

fn check_reward_alias_dispatch(
    legacy:Option<&std::sync::Arc<crate::legacy_admission::RewardAliasGuards>>,
    identity:&str,key:&str,settings:crate::tasks::RewardOptions,
)->Result<(),String>{
    if !settings.dry&&settings.enabled{
        let held=legacy.ok_or("旧版任务记录别名核验锁未持有")?;
        held.check_task(identity,key)?;
        for task in settings.receipt_tasks(key){held.check_task(identity,task)?;}
    }Ok(())
}
fn require_reward_only(keys: &[String]) -> Result<(), String> {
    if keys.iter().any(|key|matches!(key.as_str(),"guildrace"|"guildwar")){return Err("公會副本和公會戰需要原保存账号及完整设置".into());}
    if keys.iter().any(|key|matches!(key.as_str(),"homeworld"|"halidom"|"yanfu")){return Err("家園、徽章和閻浮寶樹需要原保存账号及完整设置".into());}
    if keys.iter().any(|key|key=="blackshop") {return Err("黑市需要原始已保存账号与完整消费设置".into());}
    if keys.iter().any(|key|key=="crossarena") {return Err("跨服竞技需要原始已保存账号与完整设置".into());}
    if keys.iter().any(|key|matches!(key.as_str(),"chains"|"valentine"|"totem")){return Err("多玩法合集、假面舞會及萬靈圖譜需要原始保存账号与完整设置".into());}
    if keys.iter().any(|key|matches!(key.as_str(),"practise"|"primus")){return Err("試煉之塔及名人堂需要原始保存账号与完整设置".into());}
    if keys.iter().any(|key|matches!(key.as_str(),"trial"|"training")){return Err("試煉之境及訓練營需要原始已保存账号与完整设置".into());}
    if keys.iter().any(|key|matches!(key.as_str(),"arenateam"|"arenamany")){return Err("合縱連橫及多人擂臺需要原始已保存账号与完整设置".into());}
    if keys.iter().any(|key|key=="gemrealm"){return Err("宝石秘境需要原保存账号和设置".into());}
    if keys.iter().any(|key|key=="crossladder") {return Err("跨服天梯需要原始已保存账号与完整设置".into());}
    if keys.iter().any(|key|key=="actchain"){return Err("活跃一条龙需要原已保存账号及完整设置".into());}
    if keys.iter().any(|key|matches!(key.as_str(),"actclaim"|"starup")){return Err("独立活动需要原已保存账号和完整参数".into());}
    if keys.iter().any(|key|crate::cycle_groups::KEYS.contains(&key.as_str())){return Err("周期分组需要原已保存账号与完整参数".into());}
    if keys.iter().any(|key|key=="elitematch") {return Err("序列段位需要原始已保存账号与完整设置".into());}
    if keys.iter().any(|key|matches!(key.as_str(),"stargodup"|"wish")) {return Err("星神任务需要原始已保存账号与完整设置".into());}
    if keys.iter().any(|key|key=="interstellar"){return Err("星際開拓需要原始已保存账号与专用探索准入".into());}
    if keys.iter().any(|key|key=="festivalclaim") {return Err("活動總領獎需要原始已保存账号和完整设置".into());}
    if keys.iter().any(|key|key=="guildboss") {return Err("Guildboss requires its original saved account/settings admission".into());}
    if keys.iter().any(|key|key=="helper") {return Err("小助手需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="usegift") {return Err("自選禮包需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="heaven") {return Err("天界副本需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="guildsecret") {return Err("公會秘境需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="labyrinth"){return Err("隕落迷宮需要原始已保存账号与原生探索准入".into());}
    if keys.iter().any(|key|key=="bossrealm") {return Err("BOSS秘境需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="endless2") {return Err("無盡試煉需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="heavenruins") {return Err("遗迹探索需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="guildbox") {return Err("公會寶箱需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="element") {return Err("陣營秘境需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="sweep") {return Err("副本掃蕩需要原始已保存账号和设置".into());}
    if keys.iter().any(|key|key=="arena") {
        return Err("Arena requires its original saved account/settings admission".into());
    }
    if keys.iter().any(|key| key == "stonedun") {
        return Err("Daily dungeons require the original saved account/settings admission".into());
    }
    if keys.iter().any(|key| key == "dispatch") {
        return Err("Dispatch requires its original saved-plan admission".into());
    }
    if keys.iter().any(|key| key == "battlepass") {
        return Err("Battlepass requires its original saved settings admission".into());
    }
    if keys
        .iter()
        .any(|key| ["fastcombat", "fx_fast", "fx_fastcombat"].contains(&key.as_str()))
    {
        return Err("Quick battle requires its original saved settings admission".into());
    }
    if keys.iter().any(|key| key == "date") {
        return Err("Hotel dating requires its original saved settings admission".into());
    }
    if keys.iter().any(|key| key == "dailytask") {
        return Err("Daily submission requires its original saved settings admission".into());
    }
    if keys.iter().any(|key| {
        matches!(
            key.as_str(),
            "donate" | "equipmake" | "fx_guilddonate" | "fx_equip" | "tower" | "fx_tower"
        )
    }) {
        return Err("经济任务必须使用原始已保存参数入口".into());
    }
    Ok(())
}

#[cfg(all(test, windows))]
#[path = "service/tower/public_batch_tests.rs"]
#[rustfmt::skip]
mod tower_public_batch_tests;

#[cfg(all(test, windows))]
#[path = "service/account_origin30_tests.rs"]
pub(crate) mod account_origin30_tests;

pub(crate) fn select_economic_tasks(
    admission: &crate::economic_callers::ExecutionAdmission,
    keys: &[String],
) -> Result<crate::economic_callers::EconomicSelection, String> {
    admission.select(keys)
}

pub(crate) fn recheck_economic_before_native_reads(
    admission: &crate::economic_callers::ExecutionAdmission,
    selected: &crate::economic_callers::EconomicSelection,
    held: Option<&crate::economic_callers::EconomicWriteAdmission>,
    identity: &str,
    task: crate::legacy_admission::EconomicTask,
) -> Result<(), String> {
    let request = selected
        .request(task)
        .ok_or("Economic task was not selected")?;
    if !request.requests_mutation() {
        return admission.recheck_selected_settings(selected);
    }
    held.ok_or("The original economic admission lock is not held")?
        .recheck_before_native_reads(admission, selected, identity, task)
}

#[path = "service/donation.rs"]
mod donation;

#[path = "service/equipment_daily_selected.rs"]
mod equipment_daily_selected;
#[cfg(all(test, windows))]
#[path = "service/equipment_public36_tests.rs"]
mod equipment_public36_tests;

#[path = "service/daily_submission.rs"]
mod daily_submission;
#[path = "service/hotel_date_public38.rs"]
mod hotel_date_public38;
#[path = "service/tower.rs"]
mod tower;

impl LoginService {
    pub fn set_sdk_directory(&self, data: std::path::PathBuf) -> Result<(), String> {
        *self.client.sdk_root.write().map_err(|_| "渠道配置目录不可用")? = Some(data);
        Ok(())
    }

    pub fn new() -> Result<Self, String> {
        Self::with_lease_root(super::lease::default_root())
    }

    pub fn with_lease_root(lease_root: std::path::PathBuf) -> Result<Self, String> {
        Ok(Self {
            client: AuthClient::new().map_err(|e| e.to_string())?,
            context: Mutex::new(None),
            operation: std::sync::Mutex::new(None),
            generation: std::sync::Arc::new(AtomicU64::new(0)),
            phase: std::sync::Mutex::new("idle".into()),
            license: Mutex::new(LicenseGuard::default()),
            version: Mutex::new(None),
            lease_root,
            auto_reconnect: AtomicBool::new(true),
            recovery_held: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            power_paused:AtomicBool::new(false),
            published: std::sync::Mutex::new(None),
            activity_claim_confirmation: std::sync::Mutex::new(None),
            labyrinth_merchant_offer: std::sync::Mutex::new(None),
            #[cfg(all(test, windows))]
            tower_batch_pause: None,
        })
    }

    fn begin(&self) -> Result<Operation, String> {
        self.begin_kind(false)
    }

    fn begin_kind(&self, automatic: bool) -> Result<Operation, String> {
        self.begin_owned(automatic, None)
    }

    // Only the page IPC paths opt into scoped cancellation. A scheduler, login
    // or game task never inherits a page's stop handle.
    fn begin_page(&self) -> Result<Operation, String> {
        self.begin_owned(false, PAGE_REQUEST.try_with(|id| *id).ok())
    }

    fn begin_owned(&self, automatic: bool, page_request: Option<ForegroundRequestId>) -> Result<Operation, String> {
        self.begin_owned_if_current(automatic,page_request,None)
    }

    fn begin_owned_if_current(&self,automatic:bool,page_request:Option<ForegroundRequestId>,expected:Option<u64>)->Result<Operation,String>{
        self.begin_with_cancel(automatic, page_request, expected, None)
    }

    fn begin_with_cancel(&self, automatic: bool, page_request: Option<ForegroundRequestId>, expected: Option<u64>,
        parent_cancel: Option<&CancellationToken>,
    ) -> Result<Operation, String> {
        let mut current = self.operation.lock().map_err(|_| "登录状态不可用")?;
        if parent_cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err("批次已停止，未启动借用操作".into());
        }
        if expected.is_some_and(|expected|self.generation.load(Ordering::SeqCst)!=expected){
            return Err("日常准备期间已停止或会话已变化，未执行".into());
        }
        if self.power_paused.load(Ordering::SeqCst){return Err("系统电源暂停，等待原连接收尾后再执行".into());}
        if self.closing.load(Ordering::SeqCst) {
            return Err("程序正在收尾退出，未启动新操作".into());
        }
        if current.is_some() {
            return Err("另一个登录操作正在结束，请稍后重试".into());
        }
        let generation = match expected {
            Some(expected) => {
                let next = expected.wrapping_add(1);
                self.generation.compare_exchange(expected,next,Ordering::SeqCst,Ordering::SeqCst)
                    .map_err(|_| "日常准备期间已停止或会话已变化，未执行")?;
                next
            }
            None => self.generation.fetch_add(1, Ordering::SeqCst) + 1,
        };
        let cancel = parent_cancel.map(CancellationToken::child_token).unwrap_or_default();
        let (stored, owned) = Operation::new_live_pair(page_request, generation, cancel, automatic);
        *current = Some(stored);
        Ok(owned)
    }

    pub fn operation_revision(&self)->u64{self.generation.load(Ordering::SeqCst)}

    pub(crate) fn inspect_saved_foreground(
        &self, guard: &crate::accounts::AccountGuard, account: &str, channel: crate::login::Channel,
        binding: &crate::accounts::Binding,
    ) -> Result<Option<(Snapshot, u64)>, String> {
        let revision = self.operation_revision();
        let held = self.context.try_lock().map_err(|_| "前台连接正在操作")?;
        let Some(context) = held.as_ref() else { return Ok(None) };
        if !context.session.as_ref().is_some_and(Session::is_connected) {
            return Ok(None);
        }
        let role = context.selected.as_ref().ok_or("前台连接角色未确认")?;
        let same_account = context.account.as_str() == account && context.channel == channel;
        let same_role = role.rid == binding.rid && role.server_id == binding.server_id;
        if !same_account && !same_role {
            return Ok(None);
        }
        if !same_account || !same_role || role.name != binding.name || context.role_lease.is_none() {
            return Err("前台连接与已绑定角色不符".into());
        }
        let foreground_guard = context.account_guard.as_ref().ok_or("前台连接不是从已保存账号进入")?;
        let operation = self.operation.try_lock().map_err(|_| "前台连接正在操作")?;
        if operation.is_some() || self.closing.load(Ordering::SeqCst) || self.power_paused.load(Ordering::SeqCst)
            || !guard.same_saved_row(foreground_guard).map_err(|error| error.to_string())?
            || self.operation_revision() != revision
        {
            return Err("前台保存账号或操作已变化，未借用连接".into());
        }
        Ok(Some((Snapshot {
            generation: context.generation,
            selected: Some(role.clone()),
            connected: true,
            phase: "idle".into(),
            ..Snapshot::default()
        }, revision)))
    }

    pub fn manual_spending_scope(
        &self, expected: u64, generation: u64, rid: u32, server_id: &str,
    ) -> Result<ManualSpendingScope, String> {
        const CHANGED: &str = "当前角色或连接已变化，请重新确认消费";
        let operation = self.operation.lock().map_err(|_| CHANGED)?;
        if operation.is_some() || self.operation_revision() != expected
            || self.closing.load(Ordering::SeqCst) || self.power_paused.load(Ordering::SeqCst)
        {
            return Err(CHANGED.into());
        }
        let held = self.context.try_lock().map_err(|_| CHANGED)?;
        let context = held.as_ref().filter(|context| context.generation == generation).ok_or(CHANGED)?;
        let role = context.selected.as_ref()
            .filter(|role| role.rid == rid && role.server_id == server_id).ok_or(CHANGED)?;
        let session = context.session.as_ref().filter(|session| session.is_connected()).ok_or(CHANGED)?;
        Ok(ManualSpendingScope {
            generation,
            account: context.account.to_string(),
            channel: context.channel,
            role: role.clone(),
            nonce: session.scope_nonce(),
        })
    }

    fn phase(&self, value: &str) {
        if let Ok(mut phase) = self.phase.lock() {
            *phase = value.into();
        }
    }

    fn finish(&self, operation: &Operation) {
        operation.mark_all_inactive();
        if let Ok(mut current) = self.operation.lock() {
            if current
                .as_ref()
                .is_some_and(|op| op.generation == operation.generation)
            {
                *current = None;
            }
        }
        self.phase("idle");
    }

    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(current) = self.operation.lock() {
            if let Some(operation) = &*current {
                operation.cancel.cancel();
            }
        }
    }

    pub fn stop_foreground_request(&self, id: ForegroundRequestId) -> Result<bool, String> {
        let held = self.operation.lock().map_err(|_| "操作状态不可用")?;
        let Some(operation) = held.as_ref().filter(|op| op.page_request == Some(id)) else {return Ok(false)};
        operation.cancel.cancel();
        Ok(true)
    }

    fn active(&self, operation: &Operation) -> Result<(), String> {
        if operation.cancel.is_cancelled()
            || self.generation.load(Ordering::SeqCst) != operation.generation
        {
            return Err("已取消登录".into());
        }
        Ok(())
    }

    async fn check_policy(&self, operation: &Operation) -> Result<(), String> {
        self.check_policy_for(operation, None).await
    }

    async fn check_policy_for(
        &self,
        operation: &Operation,
        account_guard: Option<&crate::accounts::AccountGuard>,
    ) -> Result<(), String> {
        self.check_policy_admitted(operation, account_guard, None)
            .await
    }

    async fn check_policy_admitted(
        &self,
        operation: &Operation,
        account_guard: Option<&crate::accounts::AccountGuard>,
        source_guard: Option<&AdmittedSourceGuard>,
    ) -> Result<(), String> {
        let client = self.client.for_admitted_account(
            account_guard.cloned(), source_guard.cloned(),
        );
        self.phase("checkingPolicy");
        check_login_sources(account_guard, source_guard)?;
        let policy = version::fetch(&client, &operation.cancel).await;
        check_login_sources(account_guard, source_guard)?;
        let policy = policy?;
        let mut previous = self.version.lock().await;
        check_login_sources(account_guard, source_guard)?;
        if let Some(previous) = &*previous {
            policy.accept_after(previous).map_err(|e| e.to_string())?;
        }
        let required = policy.requires_update(crate::updater::build_sequence()?);
        *previous = Some(policy);
        if required {
            return Err("当前版本必须更新，未启动游戏连接".into());
        }
        let mut license = self.license.lock().await;
        check_login_sources(account_guard, source_guard)?;
        let refreshed = license.refresh(&client, &operation.cancel).await;
        check_login_sources(account_guard, source_guard)?;
        refreshed.map_err(|e| e.to_string())?;
        self.active(operation)
    }

    pub async fn license_status(&self) -> Result<LicenseStatus, String> {
        if self.closing.load(Ordering::SeqCst) {
            return Err("程序正在退出，未查询授权状态".into());
        }
        let mut license = self.license.try_lock().map_err(|_| "正在核对授权，请稍后查询")?;
        let available = license.refresh(&self.client, &CancellationToken::new()).await.is_ok();
        if self.closing.load(Ordering::SeqCst) {
            return Err("程序正在退出，已停止查看授权状态".into());
        }
        Ok(if available { LicenseStatus::Enabled } else { LicenseStatus::Unavailable })
    }

    pub async fn query_roles(
        &self,
        account: String,
        password: String,
        channel: Channel,
        target: Option<String>,
    ) -> Result<Snapshot, String> {
        let account = Zeroizing::new(account);
        let password = Zeroizing::new(password);
        self.query_roles_for(account, password, channel, RoleQueryTarget::Unpinned(target), None, None)
            .await
    }

    pub(crate) async fn query_selected_roles(
        &self,
        selected: crate::accounts::SelectedLogin,
    ) -> Result<Snapshot, String> {
        self.query_selected_roles_admitted(selected, None).await
    }

    pub async fn query_original_saved_roles(
        &self, selected: crate::accounts::SelectedLogin,
    ) -> Result<Snapshot, String> {
        self.query_selected_roles_scoped(selected, None, true).await
    }

    fn query_selected_roles_admitted(
        &self,
        selected: crate::accounts::SelectedLogin,
        source_guard: Option<AdmittedSourceGuard>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output=Result<Snapshot,String>>+Send+'_>> {
        self.query_selected_roles_scoped(selected, source_guard, false)
    }

    // The selected-account entry used to embed the full query future in three
    // additional async wrappers. Keep one original selected owner on the heap;
    // all admission, cancellation, protocol and cleanup stay in the same body.
    #[inline(never)]
    fn query_selected_roles_scoped(
        &self,
        selected: crate::accounts::SelectedLogin,
        source_guard: Option<AdmittedSourceGuard>,
        only_bound: bool,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output=Result<Snapshot,String>>+Send+'_>> {
        Box::pin(self.query_selected_roles_admitted_inner(selected,source_guard,only_bound))
    }
    async fn query_selected_roles_admitted_inner(
        &self,
        selected: crate::accounts::SelectedLogin,
        source_guard: Option<AdmittedSourceGuard>,
        only_bound: bool,
    ) -> Result<Snapshot, String> {
        selected.recheck().map_err(|e| e.to_string())?;
        let (login, account_guard) = selected.into_parts();
        let binding = login.binding.as_ref().ok_or("所选账号尚未绑定角色")?;
        let role = Role {
            rid: binding.rid,
            server_id: binding.server_id.clone(),
            name: binding.name.clone(),
            level: 0,
        };
        if let Some(guard) = &account_guard {
            guard
                .require_original(&login.account, login.channel.id(), &role)
                .map_err(|e| e.to_string())?;
        }
        if let Some(source) = &source_guard {
            source.require_original(
                &login.account, login.channel.id(), &role, account_guard.as_ref(),
            )?;
        }
        let target = if only_bound {
            RoleQueryTarget::Pinned(role)
        } else {
            RoleQueryTarget::Unpinned(Some(binding.server_id.clone()))
        };
        self.query_roles_for(
            login.account,
            login.password,
            login.channel,
            target,
            account_guard,
            source_guard,
        )
        .await
    }

    async fn query_roles_for(
        &self,
        account: Zeroizing<String>,
        password: Zeroizing<String>,
        channel: Channel,
        selection: RoleQueryTarget,
        account_guard: Option<crate::accounts::AccountGuard>,
        source_guard: Option<AdmittedSourceGuard>,
    ) -> Result<Snapshot, String> {
        super::validate_input(&account, &password).map_err(|e| e.to_string())?;
        let target = match &selection {
            RoleQueryTarget::Unpinned(server) => server.as_deref().filter(|s| !s.is_empty()),
            RoleQueryTarget::Pinned(role) => Some(role.server_id.as_str()),
        };
        if target.is_some_and(|s| !super::directory::valid_server_id(s)) {
            return Err("区服格式无效".into());
        }
        check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
        let operation = self.begin()?;
        let result: Result<(), String> = async {

            super::legacy_process::ensure_absent()?;
            let same_account = {
                let held = self.context.lock().await;
                check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
                self.active(&operation)?;
                if source_guard.is_some() && held.is_some() {
                    return Err("托管探测只能使用独立空连接".into());
                }
                held.as_ref().is_some_and(|old| old.account == account && old.channel == channel)
            };
            // A query on the same login must release its own account lease first.
            // A different login leaves the current role connected until discovery succeeds.
            if same_account {
                self.close_context().await;
            }

            check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
            let account_lease = super::lease::Lease::account(&self.lease_root, &account, channel)?;
            self.check_policy_admitted(
                &operation, account_guard.as_ref(), source_guard.as_ref(),
            )
            .await?;

            let client = self.client.for_admitted_account(
                account_guard.clone(), source_guard.clone(),
            );
            check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
            self.phase("authenticating");
            let credentials = client
                .authenticate(&account, &password, channel, &operation.cancel)
                .await
                .map_err(|error| login_stage_error("渠道登录", error))?;

            check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
            self.phase("loadingDirectory");
            let directory = client
                .prepare_directory(&credentials, channel, target, &operation.cancel)
                .await
                .map_err(|error| login_stage_error("读取区服目录", error))?;

            check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
            let hints = if target.is_none() {
                client
                    .fetch_role_hints(&directory, &credentials, channel, &operation.cancel)
                    .await
                    .map_err(|error| login_stage_error("查询角色区服线索", error))?
            } else {
                Vec::new()
            };
            check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
            if hints.is_empty() && target.is_none() {
                return Err("未查到角色区服线索，请指定区服后查询".into());
            }
            self.phase("queryingRoles");

            let discovery = match &selection {
                RoleQueryTarget::Pinned(role) => Box::pin(discover_pinned_role(
                    &client, &credentials, &account, channel, &directory, role,
                    &operation.cancel, account_guard.as_ref(), source_guard.as_ref(),
                )).await?,
                RoleQueryTarget::Unpinned(_) => Box::pin(gateway::discover_admitted(
                    &credentials, &account, channel, &directory, &hints, target,
                    &operation.cancel, account_guard.as_ref(), source_guard.as_ref(),
                )).await.map_err(|error| login_stage_error("核验角色", error))?,
            };

            check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
            self.active(&operation)?;
            if discovery.roles.is_empty() {
                return Err("本次查询未返回可核验角色，请核对区服".into());
            }
            let mut context = self.context.lock().await;
            self.active(&operation)?;
            check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
            if let Some(old) = context.take() {
                if let Some(session) = old.session {
                    session.close().await;
                }
            }
            self.active(&operation)?;
            check_login_sources(account_guard.as_ref(), source_guard.as_ref())?;
            *context = Some(Context {
                credentials,
                account,
                password,
                channel,
                account_guard,
                directory,
                discovery,
                session: None,
                selected: None,
                assets: None,
                activities: None,
                activity_details: Default::default(),
                generation: operation.generation,
                _account_lease: account_lease,
                role_lease: None,
                recovery: super::recovery::Recovery::default(),
            });
            self.recovery_held.store(false, Ordering::SeqCst);
            Ok(())
        }
        .await;
        self.finish(&operation);
        result?;
        Ok(self.snapshot().await)
    }

    pub async fn enter(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
    ) -> Result<Snapshot, String> {
        self.enter_admitted(generation, rid, server_id, None).await
    }

    #[inline(never)]
    fn enter_admitted(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        source_guard: Option<AdmittedSourceGuard>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output=Result<Snapshot,String>>+Send+'_>> {
        Box::pin(self.enter_admitted_inner(generation,rid,server_id,source_guard))
    }
    async fn enter_admitted_inner(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
        source_guard: Option<AdmittedSourceGuard>,
    ) -> Result<Snapshot, String> {
        if let Some(source) = &source_guard {
            source.recheck()?;
        }
        let operation = self.begin()?;
        let result = async {
            let mut context = self.context.lock().await;
            let context = context
                .as_mut()
                .filter(|c| c.generation == generation)
                .ok_or("角色列表已变化，请重新查询")?;
            let role = context
                .discovery
                .roles
                .iter()
                .find(|role| role.rid == rid && role.server_id == server_id)
                .cloned()
                .ok_or("角色不在本次查询列表中")?;
            check_login_sources(context.account_guard.as_ref(), source_guard.as_ref())?;
            if let Some(guard) = &context.account_guard {
                guard
                    .require_original(&context.account, context.channel.id(), &role)
                    .map_err(|e| e.to_string())?;
            }
            if let Some(source) = &source_guard {
                source.require_original(
                    &context.account, context.channel.id(), &role, context.account_guard.as_ref(),
                )?;
            }
            self.check_policy_admitted(
                &operation, context.account_guard.as_ref(), source_guard.as_ref(),
            )
            .await?;
            check_login_sources(context.account_guard.as_ref(), source_guard.as_ref())?;
            let now = chrono::Utc::now().timestamp();
            self.license
                .lock()
                .await
                .check(&context.account, &role, now)
                .map_err(|e| e.to_string())?;
            check_login_sources(context.account_guard.as_ref(), source_guard.as_ref())?;
            self.active(&operation)?;
            super::legacy_process::ensure_absent()?;
            // Preflight failures must leave the current role connected.
            let replacing_same_role = context.role_lease.is_some() && context.selected.as_ref()
                .is_some_and(|current| current.rid == role.rid && current.server_id == role.server_id);
            let target_lease = if replacing_same_role { None } else {
                Some(super::lease::Lease::role(&self.lease_root, role.rid, &role.server_id)?)
            };
            self.phase("enteringRole");
            if let Some(session) = context.session.take() {
                session.close().await;
            }
            context.role_lease = None;
            context.assets = None;
            context.activities = None;
            context.activity_details.clear();
            context.selected = None;
            check_login_sources(context.account_guard.as_ref(), source_guard.as_ref())?;
            self.active(&operation)?;
            let role_lease = match target_lease {
                Some(lease) => lease,
                None => super::lease::Lease::role(&self.lease_root, role.rid, &role.server_id)?,
            };
            super::legacy_process::ensure_absent()?;
            let (session, assets) = gateway::connect_role_admitted(
                &context.credentials,
                &context.account,
                context.channel,
                &context.directory,
                &context.discovery,
                &role,
                &operation.cancel,
                context.account_guard.as_ref(),
                source_guard.as_ref(),
            )
            .await
            .map_err(|e| e.to_string())?;
            if source_guard.is_some() {
                caretaker_connect::before_context_publication();
            }
            let checked = check_login_sources(context.account_guard.as_ref(), source_guard.as_ref())
                .and_then(|_| self.active(&operation));
            if let Err(error) = checked {
                if source_guard.is_some() {
                    session.close().await;
                }
                return Err(error);
            }
            context.session = Some(session);
            context.selected = Some(role);
            context.assets = Some(assets);
            context.role_lease = Some(role_lease);
            context.recovery = super::recovery::Recovery::default();
            Ok::<(), String>(())
        }
        .await;
        self.finish(&operation);
        result?;
        Ok(self.snapshot().await)
    }

    pub async fn disconnect(&self) {
        self.cancel();
        self.close_context().await;
    }

    pub fn begin_shutdown(&self) {
        self.closing.store(true, Ordering::SeqCst);
        self.recovery_held.store(true, Ordering::SeqCst);
        self.auto_reconnect.store(false, Ordering::SeqCst);
        self.cancel();
    }

    pub async fn shutdown(&self) {
        self.begin_shutdown();
        loop {
            let busy = self.operation.lock().map(|op| op.is_some()).unwrap_or(true);
            if !busy {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        self.close_context().await;
    }

    pub async fn run_resources(
        &self,
        generation: u64,
        rid: u32,
        server_id: String,
    ) -> Result<crate::tasks::Resources, String> {
        let operation = self.begin()?;
        let result = async {
            let mut context = self.context.lock().await;
            let context = context
                .as_mut()
                .filter(|c| c.generation == generation)
                .ok_or("连接已变化，请重新读取当前角色")?;
            let role = context
                .selected
                .as_ref()
                .filter(|r| r.rid == rid && r.server_id == server_id)
                .cloned()
                .ok_or("当前角色与任务请求不符，未执行")?;
            if context.role_lease.is_none()
                || !context.session.as_ref().is_some_and(Session::is_connected)
            {
                return Err("当前角色连接不可用，未自动登录或执行".into());
            }
            self.check_policy(&operation).await?;
            self.license
                .lock()
                .await
                .check(&context.account, &role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            self.phase("runningTask");
            context.assets = None;
            let result = crate::tasks::resources(
                context.session.as_ref().unwrap(),
                role,
                generation,
                &operation.cancel,
            )
            .await;
            self.active(&operation)?;
            match &result {
                Ok(value) => context.assets = Some(value.assets.clone()),
                Err(_) => context.assets = None,
            }
            result
        }
        .await;
        self.finish(&operation);
        result
    }

    pub async fn run_tasks(
        &self,
        keys: Vec<String>,
        generation: u64,
        rid: u32,
        server_id: String,
        admission: crate::tasks::Admission,
    ) -> Result<crate::tasks::Batch, String> {
        let keys=crate::cycle_groups::canonical_keys(keys);
        require_reward_only(&keys)?;
        self.run_tasks_inner(keys, generation, rid, server_id, admission, None,recruit_read_admission::Purpose::Manual,false,None,None)
            .await
    }

    pub async fn run_admitted_tasks(
        &self,
        keys: Vec<String>,
        generation: u64,
        rid: u32,
        server_id: String,
        execution: crate::tasks::ExecutionAdmission,
    ) -> Result<crate::tasks::Batch, String> {
        let keys=crate::cycle_groups::canonical_keys(keys);
        let reward = execution.reward_admission().clone();
        self.run_tasks_inner(keys, generation, rid, server_id, reward, Some(execution),recruit_read_admission::Purpose::Manual,false,None,None)
            .await
    }

    /// Normal desktop execution prepares source provenance in this same
    /// Operation/Context. The retained low-level compatibility route above
    /// remains unable to turn an unowned later lock into import provenance.
    pub async fn run_prepared_tasks(&self,keys:Vec<String>,generation:u64,rid:u32,server_id:String,execution:crate::tasks::ExecutionAdmission)->Result<crate::tasks::Batch,String> {
        self.run_prepared_tasks_after_preparation(keys,generation,rid,server_id,execution,None).await
    }

    pub async fn run_prepared_tasks_after_preparation(
        &self, keys:Vec<String>, generation:u64, rid:u32, server_id:String,
        execution:crate::tasks::ExecutionAdmission, expected:Option<u64>,
    )->Result<crate::tasks::Batch,String>{
        let keys=crate::cycle_groups::canonical_keys(keys);
        let reward=execution.reward_admission().clone();
        self.run_tasks_inner(keys,generation,rid,server_id,reward,Some(execution),recruit_read_admission::Purpose::Manual,true,expected,None).await
    }

    pub(crate) async fn run_scheduler_foreground(
        &self, keys: Vec<String>, generation: u64, revision: u64, role: Role,
        execution: crate::tasks::ExecutionAdmission, account_id: &str, cancel: CancellationToken,
    ) -> Result<crate::tasks::Batch, String> {
        execution.require_scheduler_foreground(account_id, &role)?;
        let reward = execution.reward_admission().clone();
        self.run_tasks_inner(keys, generation, role.rid, role.server_id,
            reward, Some(execution), recruit_read_admission::Purpose::Manual, true, Some(revision),
            Some(cancel)).await
    }

    pub async fn run_prepared_preset_after_preparation(
        &self, keys: Vec<String>, generation: u64, rid: u32, server_id: String,
        execution: crate::tasks::ExecutionAdmission, expected: u64,
    ) -> Result<crate::tasks::Batch, String> {
        let reward = execution.reward_admission().clone();
        Box::pin(self.run_tasks_dispatch_owned(
            keys, generation, rid, server_id, reward, Some(execution),
            recruit_read_admission::Purpose::Manual, true, Some(expected), None, true,
        )).await
    }

    // Selection cannot remove the other task branches from an async future's
    // layout. Public callers keep one boxed original dispatcher instead of
    // embedding every unselected branch through each wrapper on the main stack.
    #[inline(never)]
    fn run_tasks_inner(
        &self,
        keys: Vec<String>,
        generation: u64,
        rid: u32,
        server_id: String,
        admission: crate::tasks::Admission,
        execution: Option<crate::tasks::ExecutionAdmission>,
        recruit_purpose180:recruit_read_admission::Purpose,
        initialize_source:bool,
        expected:Option<u64>,
        parent_cancel:Option<CancellationToken>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output=Result<crate::tasks::Batch,String>>+Send+'_>> {
        Box::pin(self.run_tasks_dispatch_owned(keys,generation,rid,server_id,admission,execution,recruit_purpose180,initialize_source,expected,parent_cancel,false))
    }
    async fn run_tasks_dispatch_owned(
        &self,
        keys: Vec<String>,
        generation: u64,
        rid: u32,
        server_id: String,
        admission: crate::tasks::Admission,
        mut execution: Option<crate::tasks::ExecutionAdmission>,
        recruit_purpose180:recruit_read_admission::Purpose,
        initialize_source:bool,
        expected:Option<u64>,
        parent_cancel:Option<CancellationToken>,
        ordered_preset: bool,
    ) -> Result<crate::tasks::Batch, String> {
        if execution.as_ref().is_some_and(|admission| admission.gem_shortcut().is_some())
            && (recruit_purpose180 != recruit_read_admission::Purpose::Manual || keys != ["gemrealm"])
        {
            return Err("寶石專殺只允许当前角色单次手动执行".into());
        }
        if execution.as_ref().is_some_and(|admission| admission.gem_auto_occupy().is_some())
            && (recruit_purpose180 != recruit_read_admission::Purpose::Manual || keys != ["gemrealm"])
        {
            return Err("自动上宝石必须单独执行".into());
        }
        if execution.as_ref().is_some_and(|admission| admission.guildsecret_open_confirmation().is_some())
            && (recruit_purpose180 != recruit_read_admission::Purpose::Manual || keys != ["guildsecret"] || !initialize_source)
        {
            return Err("公会秘境共享活跃只允许当前角色单次手动确认".into());
        }
        if recruit_purpose180==recruit_read_admission::Purpose::Daily&&keys.iter().any(|key|key=="guildrace"){return Err("公會副本保留原手动入口，未加入自动日常".into());}
        let history_path = admission
            .journal_path
            .with_file_name("run-history-v1.sqlite3");
        let plan = if ordered_preset { crate::ordered_preset_plan(&keys)? } else { crate::plan(&keys)? };
        let runnable180=plan.runnable;
        #[cfg(all(test,windows))]
        let runnable180=runnable180 || crate::tasks::recruit_entry180_fixture::admitted(&keys);
        if !runnable180 {
            return Err(plan.reason.into());
        }
        let shop_options = if keys.iter().any(|key| key == "shops") {
            Some(crate::free_rewards::ShopOptions::from_saved(
                admission.params.get("shops").ok_or("缺少商店合集已保存参数")?,
            )?)
        } else { None };
        // Authorize each task kind once while retaining every ordered invocation.
        let preset_admission_keys = ordered_preset.then(|| {
            let mut seen = std::collections::HashSet::new();
            keys.iter().filter(|key| seen.insert((*key).clone())).cloned().collect::<Vec<_>>()
        });
        let economic_selection = match &execution {
            Some(original) => Some(select_economic_tasks(original, preset_admission_keys.as_deref().unwrap_or(&keys))?),
            None => {
                require_reward_only(&keys)?;
                None
            }
        };
        if keys.iter().any(|key| key == "tower") {
            execution
                .as_ref()
                .ok_or("Tower requires its original saved-options admission")?
                .tower_options()?;
        }
        if keys.iter().any(|key| key == "equipmake") {
            execution
                .as_ref()
                .ok_or("Original equipment settings unavailable")?
                .server_selected_equipment_daily_options(
                    economic_selection
                        .as_ref()
                        .ok_or("Original equipment selection unavailable")?,
                )?;
        }
        if keys.iter().any(|key| key == "date") {
            execution
                .as_ref()
                .ok_or("Original hotel-date admission is unavailable")?
                .hotel_date_options()?;
        }
        if keys.iter().any(|key| key == "fastcombat") {
            execution
                .as_ref()
                .ok_or("Original quick-battle admission is unavailable")?
                .quickbattle_options()?;
        }
        if keys.iter().any(|key| key == "battlepass") {
            execution
                .as_ref()
                .ok_or("Original battlepass admission is unavailable")?
                .battlepass_options()?;
        }
        if keys.iter().any(|key| key == "guildboss") {
            execution.as_ref().ok_or("Original guildboss admission missing")?.guildboss_options()?;
        }
        if keys.iter().any(|key|key=="helper") {execution.as_ref().ok_or("Original helper admission missing")?.helper_options()?;}
        if keys.iter().any(|key|key=="usegift") {execution.as_ref().ok_or("Original usegift admission missing")?.usegift_options()?;}
        if keys.iter().any(|key|key=="heaven") {execution.as_ref().ok_or("Original heaven admission missing")?.heaven_options()?;}
        if keys.iter().any(|key|key=="guildsecret") {execution.as_ref().ok_or("Original guildsecret admission missing")?.guildsecret_options()?;}
        if keys.iter().any(|key|key=="labyrinth"){execution.as_ref().ok_or("隕落迷宮原来源缺失")?.labyrinth_options()?;}
        if keys.iter().any(|key|key=="bossrealm") {execution.as_ref().ok_or("Original bossrealm admission missing")?.bossrealm_options()?;}
        if keys.iter().any(|key|key=="endless2") {execution.as_ref().ok_or("Original endless2 admission missing")?.endless2_options()?;}
        if keys.iter().any(|key|key=="heavenruins") {execution.as_ref().ok_or("Original ruins admission missing")?.heavenruins_options()?;}
        if keys.iter().any(|key|key=="guildbox") {execution.as_ref().ok_or("Original guildbox admission missing")?.guildbox_options()?;}
        if keys.iter().any(|key|key=="blackshop") {execution.as_ref().ok_or("Original blackshop admission missing")?.blackshop_options()?;}
        for task in ["exchange","mallbuy","mallbuy_daily"]{if keys.iter().any(|key|key==task){execution.as_ref().ok_or("Original shop purchase admission missing")?.shop_purchase_options(task)?;}}
        for task in ["guildrace","guildwar"]{if keys.iter().any(|key|key==task){execution.as_ref().ok_or("Original shop purchase admission missing")?.guild_modes_options(task)?;}}
        for task in ["homeworld","halidom","yanfu"]{if keys.iter().any(|key|key==task){execution.as_ref().ok_or("Original shop purchase admission missing")?.home_progression_options(task)?;}}
        if keys.iter().any(|key|key=="crossarena") {execution.as_ref().ok_or("Original crossarena admission missing")?.crossarena_options()?;}
        for task in["trial","training"]{if keys.iter().any(|key|key==task){execution.as_ref().ok_or("Original trial/training admission missing")?.trial_training_options(task)?;}}
        for task in["practise","primus"]{if keys.iter().any(|key|key==task){execution.as_ref().ok_or("Original practise/primus admission missing")?.practise_primus_options(task)?;}}
        for task in["chains","valentine","totem"]{if keys.iter().any(|key|key==task){execution.as_ref().ok_or("Original chains/valentine/totem admission missing")?.additional_play_options(task)?;}}
        for task in["arenateam","arenamany"]{if keys.iter().any(|key|key==task){execution.as_ref().ok_or("Original trial/training admission missing")?.arena_team_options(task)?;}}
        if keys.iter().any(|key|key=="gemrealm"){execution.as_ref().ok_or("Original gemrealm admission missing")?.gemrealm_options("gemrealm")?;}
        if keys.iter().any(|key|key=="crossladder") {execution.as_ref().ok_or("Original crossladder admission missing")?.crossladder_options()?;}
        if keys.iter().any(|key|key=="actchain"){execution.as_ref().ok_or("原一条龙完整来源缺失")?.actchain_options()?;}
        for key in keys.iter().filter(|key|matches!(key.as_str(),"actclaim"|"starup")){execution.as_ref().ok_or("原独立活动来源缺失")?.activity_entry_binding(key)?;}
        for key in keys.iter().filter(|key|crate::cycle_groups::KEYS.contains(&key.as_str())){execution.as_ref().ok_or("原周期准入缺失")?.cycle_groups_options(key)?;}
        if keys.iter().any(|key|key=="elitematch") {execution.as_ref().ok_or("Original elitematch admission missing")?.elitematch_options()?;}
        for task in keys.iter().filter(|key|matches!(key.as_str(),"stargodup"|"wish")){execution.as_ref().ok_or("Original star admission missing")?.stargod_draw_options(task)?;}
        if keys.iter().any(|key|key=="interstellar"){execution.as_ref().ok_or("星際開拓原来源缺失")?.interstellar_options()?;}
        if keys.iter().any(|key|key=="element") {execution.as_ref().ok_or("Original element admission missing")?.element_options()?;}
        if keys.iter().any(|key|key=="sweep") {execution.as_ref().ok_or("Original story admission missing")?.story_sweep_options()?;}

        if keys.iter().any(|key|key=="festivalclaim") {execution.as_ref().ok_or("原活动总领奖设置缺失")?.festivalclaim_options()?;}
        if keys.iter().any(|key| key == "arena") {
            execution.as_ref().ok_or("Original arena admission missing")?.arena315_options()?;
        }
        if keys.iter().any(|key| key == "stonedun") {
            execution.as_ref().ok_or("Original daily-dungeon admission missing")?
                .stonedun_options()?;
        }
        if keys.iter().any(|key|key=="recruit") {
            execution.as_ref().ok_or("Original recruit admission missing")?.recruit_options()?;
        }
        let selected_steps = crate::history::ExecutionSteps::default();
        let track_steps = recruit_purpose180 == recruit_read_admission::Purpose::Manual;
        if track_steps {
            execution = execution.map(|admission| selected_steps.observe(admission));
        }
        let full_approval = execution.as_ref().is_some_and(|e| e.full_approval());
        let operation = self.begin_with_cancel(false,None,expected,parent_cancel.as_ref())?;
        let result = crate::spending::scope_full_approval(full_approval, Box::pin(async {
            let mut context = self.context.lock().await;
            self.active(&operation)?;
            let context = context
                .as_mut()
                .filter(|c| c.generation == generation)
                .ok_or("任务连接已变化，请重新读取当前角色")?;
            let role = context
                .selected
                .as_ref()
                .filter(|r| r.rid == rid && r.server_id == server_id)
                .cloned()
                .ok_or("任务角色身份不符")?;
            if context.role_lease.is_none()
                || !context.session.as_ref().is_some_and(Session::is_connected)
            {
                return Err("任务连接不可用，未自动登录".into());
            }
            let mut options = std::collections::BTreeMap::new();
            let mut bag_options = None;
            let mut friend_options = None;
            let mut replay_options = None;
            let mut pvp_options = None;
            let mut homepet_options = None;
            let mut festival_options = None;
            let mut new_order_options = None;
            let mut gift_plan = None;
            let idle_headroom = if keys.iter().any(|key| key == "hangji") {
                match admission.params.get("hangji").and_then(|row| row.get("idle_headroom")) {
                    None => Some(2000),
                    Some(serde_json::Value::Null) => None,
                    Some(value) => Some(value.as_u64().filter(|amount| *amount <= 100_000)
                        .ok_or("掛機獎勵情报预留必须为0至100000")? as u32),
                }
            } else {
                None
            };
            for key in preset_admission_keys.as_deref().unwrap_or(&keys).iter().filter(|key| {
                !matches!(
                    key.as_str(),
                    "resources"
                        | "donate"
                        | "tower"
                        | "equipmake"
                        | "date"
                        | "fastcombat"
                        | "battlepass"
                        | "dispatch"
                        | "stonedun"
                        | "arena"
                        | "guildboss"
                        | "helper"
                        | "usegift"
                        | "heaven"
                        | "bossrealm"
                        | "guildsecret"
                        | "labyrinth"
                        | "endless2"
                        | "heavenruins"
                        | "guildbox"
                        | "blackshop"
                        | "exchange" | "mallbuy" | "mallbuy_daily"
                        | "guildrace" | "guildwar"
                        | "homeworld" | "halidom" | "yanfu"
                        | "interstellar"
                        | "crossarena"
                        | "crossladder"
                        | "elitematch" | "starup" | "actchain"
                        | "act_weekly"|"act_biweekly"|"act_daily"|"act_perm"|"act_other"|"reset_daily"|"reset_2day"|"reset_3day"|"reset_weekly"|"reset_biweekly"|"reset_season"
                        | "stargodup"
                        | "wish"
                        | "practise" | "primus" | "chains" | "valentine" | "totem"
                        | "trial"
                        | "training"
                        | "gemrealm"
                        | "arenateam" | "arenamany"
                        | "element"
                        | "actclaim"
                        | "festivalclaim"
                        | "sweep"
                        | "recruit"
                )
            }) {
                let value = if key=="goldtouch"&&execution.as_ref().is_some_and(|execution|execution.caretaker_exploration("goldtouch").is_ok_and(|owner|owner.is_some())){crate::tasks::RewardOptions{dry:false,enabled:true,..crate::tasks::RewardOptions::read_only()}}else if ["gapscan", "bag", "shops"].contains(&key.as_str()) {
                    if key == "bag" {
                        bag_options = Some(crate::inventory::Options::from_saved(
                            admission.params.get(key).ok_or("缺少背包已保存参数")?,
                        )?);
                    }
                    crate::tasks::RewardOptions::read_only()
                } else if key == "pvp" {
                    let options = crate::free_rewards::PvpOptions::from_saved(
                        admission.params.get(key).ok_or("缺少PVP總覽已保存参数")?,
                    )?;
                    pvp_options = Some(if full_approval {
                        options.for_full_approval()
                    } else {
                        options
                    });
                    crate::tasks::RewardOptions::read_only()
                } else if key == "giftcode" {
                    let settings = crate::giftcode_sources::Options::from_saved(
                        admission.params.get(key).ok_or("缺少禮包碼已保存参数")?,
                    )?;
                    let dry = if full_approval { false } else { settings.dry() };
                    let source = admission
                        .legacy_source
                        .clone()
                        .ok_or("请先导入旧版设置，禮包碼文件目录尚未确认")?;
                    gift_plan = Some(
                        tokio::task::spawn_blocking(move || {
                            crate::giftcode_sources::load_plan(&source, &settings)
                        })
                        .await
                        .map_err(|_| "禮包碼清单读取未完成")??,
                    );
                    crate::tasks::RewardOptions {
                        dry,
                        enabled: true,
                        ..crate::tasks::RewardOptions::read_only()
                    }
                } else if key == "festival" {
                    let settings = crate::free_rewards::FestivalOptions::from_saved(
                        admission
                            .params
                            .get(key)
                            .ok_or("缺少盛典活躍挑戰已保存参数")?,
                    )?;
                    festival_options = Some(settings);
                    crate::tasks::RewardOptions {
                        dry: settings.preview(),
                        enabled: settings.enabled(),
                        maximum: u8::try_from(settings.maximum()).map_err(|_| "盛典上限无效")?,
                        ..crate::tasks::RewardOptions::read_only()
                    }
                } else if key == "orderact" {
                    let settings = crate::free_rewards::NewOrderOptions::from_saved(
                        admission.params.get(key).ok_or("缺少英靈戰令已保存参数")?,
                    )?;
                    new_order_options = Some(settings);
                    crate::tasks::RewardOptions {
                        dry: settings.preview(),
                        enabled: settings.enabled(),
                        maximum: settings.maximum(),
                        ..crate::tasks::RewardOptions::read_only()
                    }
                } else if key == "homepet" {
                    let settings = crate::free_rewards::HomePetOptions::from_saved(
                        admission.params.get(key).ok_or("缺少萌寵已保存参数")?,
                    )?;
                    homepet_options = Some(settings);
                    crate::tasks::RewardOptions {
                        dry: settings.preview(),
                        enabled: settings.enabled(),
                        maximum: settings.maximum(),
                        ..crate::tasks::RewardOptions::read_only()
                    }
                } else if key == "friendenergy" {
                    let settings = crate::free_rewards::FriendOptions::from_saved(
                        admission.params.get(key).ok_or("缺少好友已保存参数")?,
                    )?;
                    friend_options = Some(settings);
                    crate::tasks::RewardOptions {
                        dry: settings.dry,
                        enabled: settings.enabled(),
                        ..crate::tasks::RewardOptions::read_only()
                    }
                } else if key == "vediolike" {
                    let settings = crate::free_rewards::ReplayOptions::from_saved(
                        admission.params.get(key).ok_or("缺少錄像館已保存参数")?,
                    )?;
                    replay_options = Some(settings);
                    crate::tasks::RewardOptions {
                        dry: settings.dry,
                        enabled: settings.enabled(),
                        ..crate::tasks::RewardOptions::read_only()
                    }
                } else {
                    let params = admission.params.get(key).ok_or("缺少任务已保存参数")?;
                    crate::tasks::RewardOptions::from_saved(key, params)?
                };
                if !full_approval && !value.dry && value.enabled && admission.legacy_source.is_none() {
                    return Err("请先导入旧版设置，以保留旧版任务暂停记录".into());
                }
                options.insert(key.clone(), value);
            }
            if initialize_source {
                self.active(&operation)?;super::legacy_process::ensure_absent()?;
                self.check_policy(&operation).await?;
                self.license.lock().await.check(&context.account,&role,chrono::Utc::now().timestamp()).map_err(|e|e.to_string())?;
                if let (Some(original),Some(guard))=(execution.as_mut(),context.account_guard.as_ref()) {
                    let source=original.clone();let source_guard=guard.clone();let account=context.account.to_string();
                    let channel=context.channel.id().to_owned();let selected_role=role.clone();let selected_keys=preset_admission_keys.clone().unwrap_or_else(||keys.clone());let cancel=operation.cancel.clone();
                    #[cfg(all(test,windows))]
                    let fixture_selection=crate::tasks::recruit_entry180_fixture::PreparationSelection::capture(&selected_keys);
                    *original=tokio::task::spawn_blocking(move || {
                        #[cfg(all(test,windows))]
                        let _fixture_scope=fixture_selection.enter();
                        source.prepare_source_roles(&selected_keys,vec![(source_guard,account,channel,selected_role)],cancel,false)
                    })
                        .await.map_err(|_|"原来源初始化未完成，原证据保留")??;
                    self.active(&operation)?;
                }
            }
            if !full_approval && keys.iter().any(|key| key == "date") {
                let original = execution
                    .as_ref()
                    .ok_or("Original hotel-date admission is unavailable")?
                    .clone();
                let account = context.account.to_string();
                let channel = context.channel.id().to_owned();
                let selected = role.clone();
                tokio::task::spawn_blocking(move || {
                    original.hotel_date_public_preflight(
                        &account,
                        &channel,
                        selected.rid,
                        &selected.server_id,
                    )
                })
                .await
                .map_err(|_| "Original hotel-date preflight did not finish")??;
                self.active(&operation)?;
            }
            if !full_approval && keys.iter().any(|key| key == "fastcombat") {
                let original = execution
                    .as_ref()
                    .ok_or("Original quick-battle admission missing")?
                    .clone();
                let account = context.account.to_string();
                let channel = context.channel.id().to_owned();
                let selected = role.clone();
                tokio::task::spawn_blocking(move || {
                    original.quickbattle_public_preflight(
                        &account,
                        &channel,
                        selected.rid,
                        &selected.server_id,
                    )
                })
                .await
                .map_err(|_| "Original quick-battle preflight did not finish")??;
                self.active(&operation)?;
            }
            if !full_approval && keys.iter().any(|key| key == "battlepass") {
                let original = execution
                    .as_ref()
                    .ok_or("Original battlepass admission missing")?
                    .clone();
                let account = context.account.to_string();
                let channel = context.channel.id().to_owned();
                let selected = role.clone();
                tokio::task::spawn_blocking(move || {
                    original.battlepass_public_preflight(
                        &account,
                        &channel,
                        selected.rid,
                        &selected.server_id,
                    )
                })
                .await
                .map_err(|_| "Original battlepass preflight did not finish")??;
                self.active(&operation)?;
            }
            if !full_approval && keys.iter().any(|key| key == "dispatch") {
                let original = execution
                    .as_ref()
                    .ok_or("Original dispatch admission is missing")?
                    .clone();
                let account = context.account.to_string();
                let channel = context.channel.id().to_owned();
                let selected = role.clone();
                tokio::task::spawn_blocking(move || {
                    original
                        .preflight_dispatch_read(
                            &account,
                            &channel,
                            &selected,
                            crate::dispatch_plan::Entry::Manual,
                        )?
                        .public_preflight()
                })
                .await
                .map_err(|_| "Original dispatch preflight did not finish")??;
                self.active(&operation)?;
            }
            super::legacy_process::ensure_absent()?;
            if !full_approval {
                self.check_policy(&operation).await?;
            }
            self.license
                .lock()
                .await
                .check(&context.account, &role, chrono::Utc::now().timestamp())
                .map_err(|e| e.to_string())?;
            self.phase("runningTask");
            let identity = crate::spending::identity(
                &context.account,
                context.channel.id(),
                role.rid,
                &role.server_id,
            )
            .map_err(|e| e.to_string())?;
            let journal = crate::receipts::Journal::new(&admission.journal_path);
            let legacy_runtime = admission.journal_path.with_file_name("caretaker.protected");
            let role_aliases=context.account_guard.as_ref().map(|guard|guard.reward_role_aliases(&context.account,context.channel.id(),&role).map_err(|error|error.to_string())).transpose()?;
            let legacy_identities=if let Some(aliases)=&role_aliases{aliases.identities()?.clone()}
                else{std::collections::BTreeSet::from([identity.clone()])};
            let legacy_folder = admission.legacy_source.clone();
            let legacy_identity = identity.clone();
            let legacy_options = options.clone();
            let legacy_rid = role.rid;
            let legacy_server = role.server_id.clone();
            let (journal,legacy, mut idle_guard) = tokio::task::spawn_blocking(move || crate::spending::run_with_full_approval(full_approval, || {
                let mut tasks=std::collections::BTreeSet::new();
                for(key,settings)in &legacy_options{if !settings.dry&&settings.enabled{
                    tasks.insert(key.clone());tasks.extend(settings.receipt_tasks(key).into_iter().map(str::to_owned));
                }}
                // A pure read/preview does not acquire or scan old alias guards.
                let legacy=if tasks.is_empty(){None}else{Some(crate::legacy_admission::RewardAliasGuards::capture(
                    legacy_folder.as_ref().ok_or("旧版免费任务来源缺失")?,legacy_identities,tasks,Some(&legacy_runtime))?)};
                let role_aliases=role_aliases.map(|aliases|match &legacy{
                    Some(guards)=>aliases.with_legacy_guards(guards.clone()),None=>Ok(aliases),
                }).transpose()?;
                let journal=match role_aliases{Some(aliases)=>journal.with_role_aliases(aliases)?,None=>journal};
                let mut idle = None;
                for (key, settings) in &legacy_options {
                    if !settings.dry && settings.enabled {
                        check_reward_alias_dispatch(legacy.as_ref(),&legacy_identity,key,*settings)?;
                        for task in settings.receipt_tasks(key) {journal.ensure_clear_with_approval(&legacy_identity, task, full_approval)?;}
                        if key == "hangji" {
                            idle = Some(crate::legacy_idle::Guard::acquire(
                                legacy_folder.as_ref().unwrap(),legacy_rid,&legacy_server,
                                journal.clone(),&legacy_identity,
                            )?);
                        }
                    }
                }
                Ok::<_, String>((journal,legacy, idle))
            }))
            .await
            .map_err(|_| "旧版任务记录核验未完成")??;
            if !full_approval && keys.iter().any(|key| key == "stonedun") {
                execution.as_ref().ok_or("Original daily-dungeon admission missing")?
                    .stonedun_public_preflight(
                        context.account_guard.as_ref().ok_or(
                            "Daily dungeons require the original saved account selection",
                        )?,
                        &context.account, context.channel.id(), &role,
                    )?;
            }
            let mut batch = crate::tasks::Batch {
                role: role.clone(),
                generation,
                resources: None,
                results: vec![],
                remaining: keys.clone(),
                stop_reason: None,
                history_error: None,
                history_id: None,
                inventory: None,
                recruit180:Vec::new(),
            };
            let multiple_tasks = keys.len() > 1;
            let dungeon_lobby = execution.as_ref().is_some_and(|original| original.endless2_is_lobby());
            for (task_index, key) in keys.into_iter().enumerate() {
                let mut stonedun_halt = false;
                let mut stonedun_incomplete = false;
                #[cfg(all(test, windows))]
                if let Some(pause) = &self.tower_batch_pause {
                    pause.before_task(&key).await;
                }
                if self.active(&operation).is_err() {
                    batch.stop_reason = Some("任务已停止，已确认结果保留".into());
                    break;
                }
                let result_start = batch.results.len();
                if let Some(observer) = execution.as_ref().filter(|_| track_steps) {
                    observer.report_task_step(&role, &key, ManualDailyPhase::Started, "开始执行", Some(task_index));
                }
                let producer_journal = (|| {
                    // Bind at this real producer boundary, before any own
                    // reserve/attempt. Earlier original economic tasks may
                    // have legitimately created their own physical ledger.
                    let reward=execution.as_ref().map(|original|original.reward_admission()).unwrap_or(&admission);
                    if reward.journal_path!=journal.path_for_daily(){return Err("原producer免费收据路径与保存准入不符".into());}
                    let journal=if context.account_guard.is_some(){journal.with_helper_source(reward.legacy_source.as_deref())?}else{journal.with_helper_original_role(reward.legacy_source.as_deref(),&identity,&role)?};
                    journal.with_guildsecret_cross(reward.legacy_source.as_deref())
                })();
                let step = match producer_journal {
                    Err(error) => Err(error),
                    Ok(_journal) if key=="bossrealm" => async {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original bossrealm admission missing")?;
                        if original.bossrealm_options()?.writes() {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.bossrealm_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;
                        batch.results.push(run.summary);Ok(())
                    }.await,
                    Ok(_journal) if key == "dispatch" => async {
                        let original = execution
                            .as_ref()
                            .ok_or("Original dispatch admission is missing")?;
                        // The composed invocation owns this same existence lock during its idle phase.
                        drop(idle_guard.take());
                        context.assets = None;
                        context.activities = None;
                        context.activity_details.clear();
                        batch.inventory = None;
                        let summary = self
                            .run_dispatch_composed_in_context(
                                context,
                                &operation,
                                original,
                                crate::dispatch_plan::Entry::Manual,
                            )
                            .await;
                        batch.results.push(summary);
                        Ok(())
                    }.await,
                    Ok(journal) => async {
                    if key=="guildboss" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original guildboss admission missing")?;
                        if !original.guildboss_options()?.non_consuming() {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.guildboss_task_boxed(context,&operation,original,None).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }

                    if key=="festivalclaim" {
                        stonedun_halt=true;stonedun_incomplete=true;let original=execution.as_ref().ok_or("原活动总领奖设置缺失")?;
                        if original.festivalclaim_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.festivalclaim_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="sweep" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original story sweep admission missing")?;
                        if original.story_sweep_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.story_sweep_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="interstellar" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("星際開拓原设置准入缺失")?;
                        if original.interstellar_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.interstellar_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="helper" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original helper admission missing")?;
                        if original.helper_options()?.writes() {context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.helper_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="usegift" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original usegift admission missing")?;
                        if original.usegift_options()?.writes() {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.usegift_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;
                        batch.results.push(run.summary);return Ok(());
                    }
                    if key=="heaven" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original heaven admission missing")?;
                        if original.heaven_options()?.writes() {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.heaven_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;
                        batch.results.push(run.summary);return Ok(());
                    }
                    if key=="heavenruins" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original heaven admission missing")?;
                        if original.heavenruins_options()?.writes() {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.heavenruins_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;
                        batch.results.push(run.summary);return Ok(());
                    }
                    if key=="labyrinth" {
                        stonedun_halt=true;stonedun_incomplete=true;let original=execution.as_ref().ok_or("隕落迷宮原设置准入缺失")?;
                        if original.labyrinth_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.labyrinth_task_boxed(context,&operation,original).await;stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="guildsecret" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original guildsecret admission missing")?;
                        if original.guildsecret_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.guildsecret_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="endless2" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original endless2 admission missing")?;
                        if original.endless2_options()?.writes() {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.endless2_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;
                        batch.results.push(run.summary);return Ok(());
                    }
                    if key=="crossarena" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original crossarena admission missing")?;
                        if original.crossarena_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.crossarena_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if matches!(key.as_str(),"trial"|"training") {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original trial/training admission missing")?;
                        if original.trial_training_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.trial_training_task_boxed(context,&operation,original,&key).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="gemrealm" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original gemrealm admission missing")?;
                        if original.gemrealm_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.gemrealm_task_boxed(context,&operation,original,&key).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if matches!(key.as_str(),"practise"|"primus") {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original practise/primus admission missing")?;
                        if original.practise_primus_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.practise_primus_task_boxed(context,&operation,original,&key).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if matches!(key.as_str(),"chains"|"valentine"|"totem") {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original practise/primus admission missing")?;
                        if original.additional_play_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.additional_play_task_boxed(context,&operation,original,&key).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if matches!(key.as_str(),"arenateam"|"arenamany") {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original trial/training admission missing")?;
                        if original.arena_team_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.arena_team_task_boxed(context,&operation,original,&key).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if matches!(key.as_str(),"stargodup"|"wish") {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original star admission missing")?;
                        if original.stargod_draw_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.stargod_draw_task_boxed(context,&operation,original,&key).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="crossladder" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original crossladder admission missing")?;
                        if original.crossladder_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.crossladder_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="pvp" && pvp_options.as_ref().is_some_and(|options|options.writes()) {let original=execution.as_ref().ok_or("原PVP完整来源缺失")?;context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;let run=self.pvp_task_boxed(context,&operation,original).await;stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());}
                    if key=="goldtouch"{if let Some(original)=execution.as_ref(){if let Some(owner)=original.caretaker_exploration("goldtouch")?{let run=self.run_periodic_gold(context,&operation,original,owner.clone()).await;stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());}}}
                    if key=="actchain"{let original=execution.as_ref().ok_or("原一条龙完整来源缺失")?;if original.actchain_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}let run=self.actchain_task_boxed(context,&operation,original).await;stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());}
                    if matches!(key.as_str(),"actclaim"|"starup"){let selected=if key=="starup"{"starup"}else{"actclaim"};let original=execution.as_ref().ok_or("独立活动完整来源缺失")?;if original.activity_entry_binding(selected)?.options().writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}let run=self.activity_entry_boxed(context,&operation,original,selected).await;stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());}
                    if crate::cycle_groups::KEYS.contains(&key.as_str()){
                        let selected=crate::cycle_groups::key(&key)?;let original=execution.as_ref().ok_or("原周期完整准入缺失")?;if original.cycle_groups_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.cycle_groups_task_boxed(context,&operation,original,selected).await;stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="elitematch" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original elitematch admission missing")?;
                        if original.elitematch_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.elitematch_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if matches!(key.as_str(),"exchange"|"mallbuy"|"mallbuy_daily"){
                        stonedun_halt=true;stonedun_incomplete=true;let original=execution.as_ref().ok_or("Original shop purchase admission missing")?;
                        if original.shop_purchase_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.shop_purchase_task_boxed(context,&operation,original,&key).await;stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if matches!(key.as_str(),"guildrace"|"guildwar"){
                        stonedun_halt=true;stonedun_incomplete=true;let original=execution.as_ref().ok_or("Original shop purchase admission missing")?;
                        if original.guild_modes_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.guild_modes_task_boxed(context,&operation,original,&key).await;stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if matches!(key.as_str(),"homeworld"|"halidom"|"yanfu"){
                        stonedun_halt=true;stonedun_incomplete=true;let original=execution.as_ref().ok_or("Original shop purchase admission missing")?;
                        if original.home_progression_options(&key)?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.home_progression_task_boxed(context,&operation,original,&key).await;stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="blackshop" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original blackshop admission missing")?;
                        if original.blackshop_options()?.writes(){context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;}
                        let run=self.blackshop_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;batch.results.push(run.summary);return Ok(());
                    }
                    if key=="guildbox" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original guildbox admission missing")?;
                        if original.guildbox_options()?.writes() {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.guildbox_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;
                        batch.results.push(run.summary);return Ok(());
                    }
                    if key=="element" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original element admission missing")?;
                        if original.element_options()?.writes() {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.element_task_boxed(context,&operation,original).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;
                        batch.results.push(run.summary);return Ok(());
                    }
                    if key=="arena" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original arena admission missing")?;
                        if !original.arena315_options()?.non_consuming() {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.arena315_task_boxed(context,&operation,original,None).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;
                        batch.results.push(run.summary);
                        return Ok(());
                    }
                    if key=="recruit" {
                        stonedun_halt=true;stonedun_incomplete=true;
                        let original=execution.as_ref().ok_or("Original recruit admission missing")?;
                        if original.recruit_options()?.normalized_values()["dry_run"]!=true {
                            context.assets=None;context.activities=None;context.activity_details.clear();batch.inventory=None;
                        }
                        let run=self.run_recruit_task_in_context180(context,&operation,original,recruit_purpose180).await;
                        stonedun_halt=run.halt;stonedun_incomplete=run.incomplete;
                        if let Some(native)=run.native {batch.recruit180.push(native);}
                        batch.results.push(run.summary);
                        return Ok(());
                    }
                    if key == "stonedun" {
                        stonedun_halt = true;
                        stonedun_incomplete = true;
                        let original = execution.as_ref()
                            .ok_or("Original daily-dungeon admission missing")?;
                        if !original.stonedun_options()?.non_consuming() {
                            context.assets = None;
                            context.activities = None;
                            context.activity_details.clear();
                            batch.inventory = None;
                        }
                        let run = self.run_stonedun_task_in_context(
                            context, &operation, original,
                        ).await;
                        stonedun_halt = run.halt;
                        stonedun_incomplete = run.incomplete;
                        batch.results.push(run.summary);
                        return Ok(());
                    }
                    let session = context.session.as_ref().unwrap();
                    if key == "resources" {
                        context.assets = None;
                        let resources = crate::tasks::resources(
                            session,
                            role.clone(),
                            generation,
                            &operation.cancel,
                        )
                        .await?;
                        context.assets = Some(resources.assets.clone());
                        batch.resources = Some(resources);
                        return Ok::<(), String>(());
                    }
                    if key == "bag" {
                        let snapshot = crate::inventory::query(
                            session,
                            role.clone(),
                            generation,
                            bag_options.ok_or("背包查询参数未确认")?,
                            &operation.cancel,
                        )
                        .await?;
                        let observations = snapshot
                            .pages
                            .iter()
                            .map(|page| crate::free_rewards::Observation {
                                label: page.label.into(),
                                state: crate::free_rewards::ObservationState::Info,
                                detail: format!(
                                    "{} 个实例，容量 {}，收到 {} 个分包",
                                    page.instances, page.capacity, page.packets
                                ),
                            })
                            .collect();
                        batch
                            .results
                            .push(crate::free_rewards::ResultSummary::queried(
                                "bag",
                                format!(
                                    "背包确认 {}/4 页，显示 {} 条道具记录",
                                    snapshot.pages.len(),
                                    snapshot.items.len()
                                ),
                                observations,
                            ));
                        batch.inventory = Some(snapshot);
                        return Ok(());
                    }
                    if key == "battlepass" {
                        let original = execution
                            .as_ref()
                            .ok_or("Original battlepass admission missing")?;
                        let preview = original.battlepass_options()?.preview();
                        if !preview {
                            context.assets = None;
                            context.activities = None;
                            context.activity_details.clear();
                            batch.inventory = None;
                        }
                        let mut summary = self
                            .run_battlepass_task(
                                &operation,
                                battlepass::TaskContext {
                                    session,
                                    expected: &role,
                                    original,
                                    account: &context.account,
                                    channel: context.channel.id(),
                                },
                            )
                            .await?;
                        if dungeon_lobby && summary.evidence.iter().any(|fact|
                            fact["kind"] == "battlepass-summary" && fact["pendingReceipt"] == true)
                        {
                            summary.evidence.push(serde_json::json!({"unknownWrite": true}));
                        }
                        batch.results.push(summary);
                        return Ok(());
                    }
                    if key == "fastcombat" {
                        let original = execution
                            .as_ref()
                            .ok_or("Original quick-battle admission missing")?;
                        let options = original.quickbattle_options()?;
                        let summary = self
                            .run_quickbattle_task(
                                &operation,
                                quickbattle::TaskContext {
                                    session,
                                    expected: &role,
                                    original,
                                    account: &context.account,
                                    channel: context.channel.id(),
                                    account_guard: context.account_guard.as_ref(),
                                },
                            )
                            .await?;
                        batch.results.push(summary);
                        if options.writes() {
                            context.activities = None;
                            context.activity_details.clear();
                        }
                        return Ok(());
                    }
                    if key == "tower" {
                        let original = execution.as_ref().ok_or("通天塔原始参数未确认")?;
                        let selected = economic_selection.as_ref().ok_or("通天塔原始选择未确认")?;
                        let options = original.tower_options()?;
                        let summary = self
                            .run_tower_task(
                                &operation,
                                tower::TaskContext {
                                    session,
                                    expected: &role,
                                    admission: original,
                                    selected,
                                    account: &context.account,
                                    channel: context.channel.id(),
                                },
                            )
                            .await?;
                        batch.results.push(summary);
                        if options.requires_native_queries()
                            && options.saved_values()["dry_run"] == false
                        {
                            context.activities = None;
                            context.activity_details.clear();
                        }
                        return Ok(());
                    }
                    if key == "equipmake" {
                        let original = execution
                            .as_ref()
                            .ok_or("Original equipment settings unavailable")?;
                        let selected = economic_selection
                            .as_ref()
                            .ok_or("Original equipment selection unavailable")?;
                        let summary = self
                            .run_selected_equipment_daily_task(
                                &operation,
                                equipment_daily_selected::TaskContext {
                                    session,
                                    expected: &role,
                                    original,
                                    selected,
                                    account: &context.account,
                                    channel: context.channel.id(),
                                },
                            )
                            .await?;
                        batch.results.push(summary);
                        context.activities = None;
                        context.activity_details.clear();
                        return Ok(());
                    }
                    if key == "date" {
                        let original = execution
                            .as_ref()
                            .ok_or("Original hotel-date admission is unavailable")?;
                        let plan = original.hotel_date_options()?;
                        let summary = self
                            .run_hotel_date_public_task(
                                &operation,
                                hotel_date_public38::Context {
                                    session,
                                    journal: &journal,
                                    original,
                                    account: &context.account,
                                    channel: context.channel.id(),
                                    role: &role,
                                },
                            )
                            .await?;
                        batch.results.push(summary);
                        if !plan.dry && !plan.tiers.is_empty() {
                            context.activities = None;
                            context.activity_details.clear();
                        }
                        return Ok(());
                    }
                    if key == "donate" {
                        let original = execution.as_ref().ok_or("公會捐獻原始参数未确认")?;
                        let selected = economic_selection
                            .as_ref()
                            .ok_or("公會捐獻原始选择未确认")?;
                        self.active(&operation)?;
                        let summary = self
                            .run_donation_task(
                                &operation, session, &role, original, selected, &identity,
                            )
                            .await?;
                        batch.results.push(summary);
                        if selected
                            .request(crate::legacy_admission::EconomicTask::Donation)
                            .is_some_and(|request| request.requests_mutation())
                        {
                            context.activities = None;
                            context.activity_details.clear();
                        }
                        return Ok(());
                    }
                    // Keep and recheck the same task's original economic fence.
                    // Its physical custody was captured before producer dispatch.
                    journal.recheck_helper_original_role(admission.legacy_source.as_deref(),&identity,&role)?;
                    let settings = options[&key];
                    if key == "dailytask" {
                        let original = execution
                            .as_ref()
                            .ok_or("Original dailytask admission is missing")?;
                        let summary = self
                            .run_daily_submission_alias(
                                &operation,
                                daily_submission::Context {
                                    session,
                                    journal: &journal,
                                    original,
                                    account: &context.account,
                                    channel: context.channel.id(),
                                    role: &role,
                                },
                            )
                            .await?;
                        batch.results.push(summary);
                        if !settings.dry && settings.enabled {
                            context.activities = None;
                            context.activity_details.clear();
                        }
                        return Ok(());
                    }
                    check_reward_alias_dispatch(legacy.as_ref(), &identity, &key, settings)?;
                    if !settings.dry && settings.enabled && key == "hangji" {
                        if idle_guard.is_none() {
                            let source = admission
                                .legacy_source
                                .clone()
                                .ok_or("Original idle source is missing")?;
                            let selected = role.clone();
                            let receipt = journal.clone();
                            let selected_identity = identity.clone();
                            idle_guard = Some(
                                tokio::task::spawn_blocking(move || {
                                    crate::legacy_idle::Guard::acquire(
                                        &source,
                                        selected.rid,
                                        &selected.server_id,
                                        receipt,
                                        &selected_identity,
                                    )
                                })
                                .await
                                .map_err(|_| "Original idle lock acquisition did not finish")??,
                            );
                        }
                        idle_guard
                            .as_ref()
                            .ok_or("掛機獎勵旧版执行锁未持有")?
                            .check(role.rid, &role.server_id)?;
                    }
                    let engine = crate::free_rewards::Engine::new(
                        session,
                        &journal,
                        &identity,
                        &operation.cancel,
                    )?
                    .with_full_approval(full_approval);
                    let summary = match key.as_str() {
                        "sign" => engine.sign(settings.dry, &role).await,
                        "mail" => engine.mail(settings.dry, &role).await,
                        "7day" => engine.login_rewards(settings.dry, &role).await,
                        "yueka" => engine.month_cards(settings.dry, &role).await,
                        "actbox" => {
                            engine
                                .chests(settings.dry, settings.claim_upto, &role)
                                .await
                        }
                        "actchest" => engine.activity_chests(settings.dry, &role).await,
                        "actdaily" => {
                            engine
                                .daily_activity(settings.dry, settings.claim_chest, &role)
                                .await
                        }
                        "fund" => engine.funds(settings.dry, settings.maximum, &role).await,
                        "dramabox" => engine.drama(settings.dry, &role).await,
                        "hallows" => {
                            engine
                                .hallows(settings.dry, settings.enabled, settings.maximum, &role)
                                .await
                        }
                        "vipgift" => engine.privilege_market().await,
                        "gapscan" => engine.gapscan().await,
                        "shops" => engine.shops_with_options(
                            shop_options.ok_or("商店合集参数未确认")?, &role, context.channel,
                        ).await,
                        "pvp" => {
                            engine
                                .pvp_overview(pvp_options.ok_or("PVP總覽参数未确认")?, &role)
                                .await
                        }
                        "homepet" => {
                            engine
                                .homepet(homepet_options.ok_or("萌寵参数未确认")?, &role)
                                .await
                        }
                        "giftcode" if settings.dry => crate::giftcode_sources::preview(
                            gift_plan.as_ref().ok_or("禮包碼清单未确认")?,
                        ),
                        "giftcode" => {
                            let source = admission
                                .legacy_source
                                .clone()
                                .ok_or("禮包碼旧版目录未确认")?;
                            let rid = role.rid;
                            let server = role.server_id.clone();
                            let mut guard = tokio::task::spawn_blocking(move || {
                                crate::legacy_giftcode::Guard::acquire(&source, rid, &server)
                            })
                            .await
                            .map_err(|_| "禮包碼旧版凭据核验未完成")??;
                            engine
                                .gift_codes(
                                    gift_plan.as_ref().ok_or("禮包碼清单未确认")?,
                                    &role,
                                    &mut guard,
                                )
                                .await
                        }
                        "festival" => {
                            let options = festival_options.ok_or("盛典活躍挑戰参数未确认")?;
                            if multiple_tasks {
                                engine.festival_in_batch(options, &role).await
                            } else {
                                engine.festival(options, &role).await
                            }
                        }
                        "orderact" => {
                            engine
                                .new_order(new_order_options.ok_or("英靈戰令参数未确认")?, &role)
                                .await
                        }
                        "ts" => {
                            engine
                                .theme_rewards(settings.dry, &role, context.channel)
                                .await
                        }
                        "hangji" => engine.idle(settings.dry, idle_headroom.is_some(), idle_headroom.unwrap_or(0), &role).await,
                        "lucky" => {
                            engine
                                .lucky(settings.dry, settings.enabled, settings.maximum, &role)
                                .await
                        }
                        "eliteclaim" => {
                            engine
                                .elite_ranks(
                                    settings.dry,
                                    settings.enabled,
                                    settings.maximum,
                                    &role,
                                )
                                .await
                        }
                        "7goal" | "7goallev" => {
                            engine
                                .seven_goals(
                                    settings.dry,
                                    settings.maximum,
                                    key == "7goallev",
                                    &role,
                                )
                                .await
                        }
                        "vediolike" => {
                            engine
                                .replays(replay_options.ok_or("錄像館参数未确认")?, &role)
                                .await
                        }
                        "friendenergy" => {
                            engine
                                .friends(friend_options.ok_or("好友任务参数未确认")?, &role)
                                .await
                        }
                        "mainquest" => {
                            engine
                                .task_rewards(settings.dry, settings.maximum, false, &role)
                                .await
                        }
                        "feat" => {
                            engine
                                .task_rewards(settings.dry, settings.maximum, true, &role)
                                .await
                        }
                        "dailygift" => engine.daily_gift(settings.dry, &role).await,
                        "online" => engine.online(settings.dry, &role).await,
                        "goldtouch" => {
                            engine
                                .point_gold(settings.dry, settings.enabled, &role)
                                .await
                        }
                        _ => return Err("未迁移任务不可执行".into()),
                    };
                    batch.results.push(summary);
                    if !settings.dry && settings.enabled {
                        context.activities = None;
                        context.activity_details.clear();
                    }
                    Ok(())
                }
                .await,
                };
                if let Err(cause) = step {
                    let task = crate::tasks::ENABLED
                        .iter()
                        .find(|task| **task == key)
                        .copied()
                        .ok_or("未迁移任务不可执行")?;
                    batch
                        .results
                        .push(crate::free_rewards::ResultSummary::failure(task, cause));
                }
                let verification = batch.results.get(result_start)
                    .and_then(crate::history::Verification::from_summary);
                let lobby_write_unknown = dungeon_lobby
                    && verification.as_ref().is_some_and(|proof| proof.write_result_unknown);
                let mut preset_needs_verification = false;
                if ordered_preset {
                    for row in &mut batch.results[result_start..] {
                        if crate::history::Verification::from_summary(row).is_some() {
                            row.kind = crate::free_rewards::Kind::Pending;
                            preset_needs_verification = true;
                        }
                    }
                }
                if lobby_write_unknown {
                    batch.results[result_start].kind = crate::free_rewards::Kind::Pending;
                }
                if (lobby_write_unknown || preset_needs_verification) && !full_approval {
                    batch.stop_reason = Some("本项请求结果待核实，后续任务未执行".into());
                }
                if let Some(observer) = execution.as_ref().filter(|_| track_steps) {
                    let resource_detail;
                    let (phase, detail) = if let Some(summary) = batch.results.get(result_start) {
                        let mut phase = ManualDailyPhase::from(&summary.kind);
                        if verification.is_some() {
                            phase = ManualDailyPhase::Pending;
                        } else if (phase == ManualDailyPhase::Completed
                            && (stonedun_incomplete || summary.remaining_rewards > 0))
                            || (phase == ManualDailyPhase::Pending && matches!(summary.task, "feat" | "fund" | "mainquest"))
                        {
                            phase = ManualDailyPhase::Deferred;
                        }
                        (phase, summary.detail.as_str())
                    } else if let Some(resources) = batch.resources.as_ref().filter(|_| key == "resources") {
                        resource_detail = format!("资源查询完成（{} 项）", resources.fields.len());
                        (ManualDailyPhase::Completed, resource_detail.as_str())
                    } else {
                        (ManualDailyPhase::Failed, "任务未返回结果")
                    };
                    observer.report_task_step(&role, &key, phase, detail, Some(task_index));
                }
                if (lobby_write_unknown || preset_needs_verification) && !full_approval {
                    break;
                }
                // Approval does not settle an interrupted exploration. Preserve the
                // current key and its untouched suffix for reconciliation.
                if full_approval && stonedun_halt && stonedun_incomplete
                    && matches!(key.as_str(), "interstellar" | "labyrinth" | "reset_2day")
                {
                    batch.stop_reason = batch.results.get(result_start).map(|r| r.detail.clone());
                    break;
                }
                if stonedun_halt && !full_approval {
                    if !stonedun_incomplete {
                        batch.remaining.remove(0);
                    }
                    break;
                }
                batch.remaining.remove(0);
                if let Some(summary) = batch
                    .results
                    .last()
                    .filter(|summary| summary.kind == crate::free_rewards::Kind::Failed)
                {
                    let still_connected = context
                        .session
                        .as_ref()
                        .is_some_and(|session| session.is_connected());
                    if !full_approval || !still_connected {
                        batch.stop_reason = Some(summary.detail.clone());
                        break;
                    }
                }
            }
            context.assets =
                if let Some(session) = context.session.as_ref().filter(|s| s.is_connected()) {
                    session
                        .latest_assets()
                        .await
                        .and_then(|packet| packet.data)
                        .filter(gateway::valid_assets)
                } else {
                    None
                };
            Ok(batch)
        }))
        .await;
        let mut result = result;
        if let Ok(batch) = &mut result {
            let mut record = crate::history::Record::from_batch(batch);
            let selected_steps = selected_steps.take();
            if !selected_steps.is_empty() {
                record.step_source = Some(crate::history::StepSource::SelectedTasks);
                record.steps = selected_steps;
            }
            let id = record.id.clone();
            let saved = tokio::task::spawn_blocking(move || {
                crate::history::Store::new(&history_path).append(&record)
            })
            .await;
            batch.history_error = match saved {
                Ok(Ok(())) => {
                    batch.history_id = Some(id);
                    None
                }
                Ok(Err(cause)) => Some(cause),
                Err(_) => Some("执行历史保存未完成，已确认领取凭据仍保留".into()),
            };
        }
        self.finish(&operation);
        result
    }

    async fn close_context(&self) {
        let mut context = self.context.lock().await;
        if let Some(current) = context.take() {
            if let Some(session) = &current.session {
                session.close().await;
            }
        }
    }

    pub async fn account_for_explicit_save(
        &self,
        generation: u64,
    ) -> Result<crate::accounts::NewAccount, String> {
        let context = self
            .context
            .try_lock()
            .map_err(|_| "登录操作未结束，请稍后保存")?;
        let context = context
            .as_ref()
            .filter(|c| c.generation == generation)
            .ok_or("本次登录资料已变化，请重新查询")?;
        if self
            .operation
            .lock()
            .map_err(|_| "登录状态不可用")?
            .is_some()
        {
            return Err("登录操作未结束，请稍后保存".into());
        }
        Ok(crate::accounts::NewAccount {
            account: context.account.to_string(),
            password: context.password.clone(),
            channel: context.channel,
            note: String::new(),
            enabled: true,
            binding: context
                .selected
                .as_ref()
                .map(crate::accounts::Binding::from),
        })
    }

    pub async fn verified_binding(
        &self,
        generation: u64,
        rid: u32,
        server_id: &str,
    ) -> Result<(String, Channel, crate::accounts::Binding), String> {
        if self
            .operation
            .lock()
            .map_err(|_| "登录状态不可用")?
            .is_some()
        {
            return Err("登录操作未结束，请稍后绑定".into());
        }
        let context = self
            .context
            .try_lock()
            .map_err(|_| "登录操作未结束，请稍后绑定")?;
        let context = context
            .as_ref()
            .filter(|c| c.generation == generation)
            .ok_or("本次角色列表已变化，请重新查询")?;
        let role = context
            .discovery
            .roles
            .iter()
            .find(|r| r.rid == rid && r.server_id == server_id)
            .ok_or("角色不在本次已核验列表中")?;
        Ok((context.account.to_string(), context.channel, role.into()))
    }

    pub async fn snapshot(&self) -> Snapshot {
        let phase = self
            .phase
            .lock()
            .map(|p| p.clone())
            .unwrap_or_else(|_| "unavailable".into());
        let auto_reconnect = self.auto_reconnect.load(Ordering::SeqCst);
        // Polling progress must not block behind an in-flight network operation.
        let Ok(context) = self.context.try_lock() else {
            if let Ok(published) = self.published.lock() {
                if let Some((snapshot, observer)) = &*published {
                    let mut snapshot = snapshot.clone();
                    snapshot.phase = phase;
                    snapshot.auto_reconnect = auto_reconnect;
                    snapshot.connected = observer
                        .as_ref()
                        .is_some_and(crate::transport::Observer::is_connected);
                    snapshot.activity_epoch = observer
                        .as_ref()
                        .map_or(0, crate::transport::Observer::activity_epoch);
                    snapshot.inventory_epoch = observer
                        .as_ref()
                        .map_or(0, crate::transport::Observer::inventory_epoch);
                    if !snapshot.connected {
                        snapshot.assets = None;
                    }
                    return snapshot;
                }
            }
            return Snapshot {
                phase,
                auto_reconnect,
                ..Snapshot::default()
            };
        };
        let Some(context) = &*context else {
            if let Ok(mut published) = self.published.lock() {
                *published = None;
            }
            return Snapshot {
                phase,
                auto_reconnect,
                ..Snapshot::default()
            };
        };
        let connected = context.session.as_ref().is_some_and(Session::is_connected);
        let snapshot = Snapshot {
            generation: context.generation,
            phase,
            roles: context.discovery.roles.clone(),
            discovery_complete: context.discovery.complete,
            failed_servers: context.discovery.failed_servers.clone(),
            selected: context.selected.clone(),
            assets: if connected {
                context.assets.clone()
            } else {
                None
            },
            connected,
            account: Some(context.account.to_string()),
            channel: Some(context.channel),
            auto_reconnect,
            activity_epoch: context.session.as_ref().map_or(0, Session::activity_epoch),
            inventory_epoch: context.session.as_ref().map_or(0, Session::inventory_epoch),
            recovery: context.recovery.snapshot(),
        };
        if let Ok(mut published) = self.published.lock() {
            *published = Some((
                snapshot.clone(),
                context.session.as_ref().map(Session::observer),
            ));
        }
        snapshot
    }
}

impl Drop for LoginService {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
#[path = "service/tests.rs"]
mod tests;

#[path = "service/dispatch_read_service.rs"]
pub(crate) mod dispatch_actor_read;
#[path = "service/stonedun_read_admission.rs"]
pub(crate) mod stonedun_read_admission;
#[path = "service/recruit_read_admission.rs"]
pub(crate) mod recruit_read_admission;
#[path="service/arena235_admission.rs"]
pub(crate) mod arena235;
#[path="service/guildboss_admission.rs"]
pub(crate) mod guildboss;
#[path="service/guildboss_service.rs"]
mod guildboss_service;
pub(crate) use guildboss_service::GuildbossNativeFacts;
pub(crate) use guildboss_service::DailyGuildbossFactsV8;
#[path="service/usegift_admission.rs"]
pub(crate) mod usegift;
#[path="service/helper_admission.rs"]
pub(crate) mod helper;
#[path="service/helper_service.rs"]
mod helper_service;
#[path="service/usegift_service.rs"]
mod usegift_service;
#[path="service/heaven_admission.rs"]
pub(crate) mod heaven;
#[path="service/heaven_service.rs"]
pub(crate) mod heaven_service;
#[path="service/bossrealm_admission.rs"]
pub(crate) mod bossrealm;
#[path="service/bossrealm_service.rs"]
pub(crate) mod bossrealm_service;
#[path="service/endless2_admission.rs"]
pub(crate) mod endless2;
#[path="service/endless2_service.rs"]
pub(crate) mod endless2_service;
#[path="service/guildbox_admission.rs"]
pub(crate) mod guildbox;
#[path="service/guildbox_service.rs"]
mod guildbox_service;
#[path="service/element_admission.rs"]
pub(crate) mod element;
#[path="service/element_service.rs"]
pub(crate) mod element_service;
#[path="service/story_sweep_admission.rs"]
pub(crate) mod story_sweep;
#[path="service/story_sweep_service.rs"]
mod story_sweep_service;
#[path="service/daily_complete_service.rs"]
mod daily_complete_service;
pub(crate) use daily_complete_service::CompleteDailyStepRun;
pub use daily_complete_service::{ManualDailyPhase, ManualDailyStep};
#[path="service/arena235_service.rs"]
mod arena235_service;
pub(crate) use arena235_service::ArenaNativeFacts315;
pub(crate) use arena235_service::DailyArenaFactsV8;
#[path="service/recruit_service180.rs"]
mod recruit_service180;
pub(crate) use recruit_service180::RecruitNativeFacts180;
pub(crate) use recruit_service180::DailyRecruitFactsV8;
#[path="service/recruit_caretaker190.rs"]
mod recruit_caretaker190;
#[path = "service/stonedun_service.rs"]
mod stonedun_service;
#[path = "service/dispatch_composition.rs"]
mod dispatch_composition;
pub(crate) use dispatch_composition::{DispatchFacts, DispatchRun};
#[path = "service/caretaker_dispatch.rs"]
mod caretaker_dispatch;
#[path = "service/caretaker_legacy_read.rs"]
mod caretaker_legacy_read;
pub use caretaker_legacy_read::{LegacyCareKind, LegacyCareRead};
#[path = "service/scheduler_clock.rs"]
mod scheduler_clock;
pub(crate) use scheduler_clock::SchedulerTime;
#[path = "service/caretaker_connect.rs"]
mod caretaker_connect;
#[cfg(all(test, windows))]
#[path = "service/caretaker32_fixture.rs"]
mod caretaker32_fixture;

#[path = "service/quickbattle.rs"]
mod quickbattle;

#[path = "service/battlepass.rs"]
mod battlepass;

#[path = "service/stargod_service.rs"]
pub(crate) mod stargod_service;

#[path = "service/stargod_window_public.rs"]
mod stargod_window_public;
#[cfg(all(test, windows))]
#[path = "service/stargod_public_tests.rs"]
mod stargod_public_tests;

#[path="service/pyramid_admission.rs"]
pub(crate) mod pyramid;
#[path="service/pyramid_service.rs"]
pub(crate) mod pyramid_service;

pub(crate) use battlepass::DailyBattlepassNativeV8;

#[path="service/dispatch_daily_v8.rs"]
pub(crate) mod dispatch_daily_v8;
#[path="service/festivalclaim_scope.rs"]
pub(crate) mod festivalclaim_scope;
#[path="service/festivalclaim_service.rs"]
mod festivalclaim_service;

#[path="service/blackshop_admission.rs"]
pub(crate) mod blackshop;
#[path="service/blackshop_service.rs"]
mod blackshop_service;
#[path="service/guildsecret_admission.rs"]
pub(crate) mod guildsecret;
#[path="service/guildsecret_service.rs"]
mod guildsecret_service;

#[path="service/interstellar_admission.rs"]pub(crate) mod interstellar;
#[path="service/interstellar_service.rs"]mod interstellar_service;

#[path="service/crossarena_admission.rs"]pub(crate) mod crossarena;
#[path="service/crossarena_service.rs"]mod crossarena_service;
#[path="service/labyrinth_admission.rs"]pub(crate) mod labyrinth;
#[path="service/labyrinth_service.rs"]mod labyrinth_service;
#[path="service/labyrinth_merchant.rs"]mod labyrinth_merchant;
pub use labyrinth_merchant::{LabyrinthMerchantPurchase,LabyrinthMerchantRow,LabyrinthMerchantSnapshot};
#[path="service/crossladder_admission.rs"]pub(crate) mod crossladder;
#[path="service/crossladder_service.rs"]mod crossladder_service;

#[path="service/trial_training_admission.rs"]pub(crate) mod trial_training;
#[path="service/trial_training_service.rs"]mod trial_training_service;

#[path="service/stargod_draw_admission.rs"]pub(crate) mod stargod_draw;
#[path="service/stargod_draw_service.rs"]mod stargod_draw_service;
#[path="service/shop_purchase_admission.rs"]pub(crate) mod shop_purchase;
#[path="service/shop_purchase_service.rs"]mod shop_purchase_service;

#[path="service/arena_team_admission.rs"]pub(crate) mod arena_team;
#[path="service/arena_team_service.rs"]mod arena_team_service;
#[path="service/practise_primus_admission.rs"]pub(crate) mod practise_primus;
#[path="service/practise_primus_service.rs"]mod practise_primus_service;

#[path="service/gemrealm_admission.rs"]pub(crate) mod gemrealm;
#[path="service/gemrealm_service.rs"]mod gemrealm_service;
#[path="service/elitematch_admission.rs"]pub(crate) mod elitematch;
#[path="service/elitematch_service.rs"]mod elitematch_service;

#[path="service/home_progression_admission.rs"]pub(crate) mod home_progression;
#[path="service/home_progression_service.rs"]mod home_progression_service;
#[path="service/cycle_groups_binding.rs"]pub(crate) mod cycle_groups_binding;
#[path="service/cycle_groups_service.rs"]mod cycle_groups_service;
#[path="service/activity_entries_binding.rs"]pub(crate) mod activity_entries_binding;
#[path="service/activity_entries_service.rs"]mod activity_entries_service;
#[path="service/activity_claim_preview.rs"]pub(crate) mod activity_claim_preview;
pub use activity_claim_preview::ClaimPreview;
pub use crate::festivalclaim::ManualActivityTier;
#[path="service/additional_play_admission.rs"]pub(crate) mod additional_play;
#[path="service/additional_play_service.rs"]mod additional_play_service;

#[path="service/guild_modes_admission.rs"]pub(crate) mod guild_modes;
#[path="service/guild_modes_service.rs"]mod guild_modes_service;
#[path="service/actchain_binding.rs"]pub(crate) mod actchain_binding;
#[path="service/actchain_children.rs"]mod actchain_children;
#[path="service/actchain_service.rs"]mod actchain_service;

#[path="service/pvp_service.rs"]
mod pvp_service;
#[path="service/complete_four.rs"]pub(crate) mod complete_four;
#[path="service/periodic_gold.rs"]pub(crate) mod periodic_gold;

#[path="service/power_lifecycle.rs"]
mod power_lifecycle;

#[path="service/formation_service.rs"]
mod formation_service;

#[path="service/public_profile_service.rs"]
mod public_profile_service;

#[path = "service/activities_service.rs"]
mod activities_service;

#[cfg(debug_assertions)]
#[path = "service/probes.rs"]
mod probes;

#[path = "service/recovery_service.rs"]
mod recovery_service;
