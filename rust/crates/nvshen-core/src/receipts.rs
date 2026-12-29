//! Durable free-reward permits. Reserved or attempted operations survive process loss.
pub(crate) mod gift_codes;
use crate::{
    codec::Codec,
    transport::{Effect, Outcome, Packet, RequestSpec, Session},
};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub const TASKS: &[&str] = &[
    "sign",
    "mail",
    "dailygift",
    "online",
    "goldtouch",
    "mainquest",
    "feat",
    "7day",
    "yueka",
    "actbox",
    "fund",
    "friendenergy",
    "dramabox",
    "hallows",
    "hangji",
    "lucky",
    "eliteclaim",
    "7goal",
    "7goallev",
    "vediolike",
    "homepet",
    "ts",
    "orderact",
    "festival",
    "festivalclaim",
    "giftcode",
];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct FriendTarget {
    pub rid: u32,
    pub srv_id: String,
}
impl FriendTarget {
    pub(crate) fn valid(&self) -> bool {
        self.rid > 0
            && !self.srv_id.is_empty()
            && self.srv_id.len() <= 256
            && !self.srv_id.chars().any(char::is_control)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum FreeAction {
    Sign,
    MailAll,
    DailyTask(u32),
    Achievement(u32),
    LoginDay(u8),
    MonthCard(u8),
    ActivityChest(u16),
    Fund(u32),
    DailyGift,
    OnlineTier(u8),
    PointGold,
    FriendGive(Vec<FriendTarget>),
    FriendDraw(Vec<FriendTarget>),
    FriendAgree(Vec<FriendTarget>),
    DramaReward(u32),
    HallowsTask(u32),
    HallowsMagic(u32),
    IdleReward,
    LuckyReward(u32, u32),
    EliteRank(u32),
    SevenGoalTask(u8, u32),
    SevenGoalLevel(u8, u16),
    ReplayLike(crate::free_rewards::ReplayTarget),
    ReplayCollect(crate::free_rewards::ReplayTarget),
    HomePetEvent(u32),
    ThemeStar(u32, u32),
    ThemeGift(u32),
    NewOrderTask(crate::free_rewards::NewOrderTaskTarget),
    NewOrderLevel(crate::free_rewards::NewOrderLevelTarget),
    FestivalQuest(crate::free_rewards::FestivalTarget),
    GiftCode(crate::giftcode_sources::CanonicalCode),
    FestivalClaim(crate::festivalclaim::CanonicalClaim),
}
impl FreeAction {
    pub fn task(&self) -> &'static str {
        match self {
            Self::Sign => "sign",
            Self::MailAll => "mail",
            Self::DailyTask(_) => "mainquest",
            Self::Achievement(_) => "feat",
            Self::LoginDay(_) => "7day",
            Self::MonthCard(_) => "yueka",
            Self::ActivityChest(_) => "actbox",
            Self::Fund(_) => "fund",
            Self::DailyGift => "dailygift",
            Self::OnlineTier(_) => "online",
            Self::PointGold => "goldtouch",
            Self::FriendGive(_) | Self::FriendDraw(_) | Self::FriendAgree(_) => "friendenergy",
            Self::DramaReward(_) => "dramabox",
            Self::HallowsTask(_) | Self::HallowsMagic(_) => "hallows",
            Self::IdleReward => "hangji",
            Self::LuckyReward(_, _) => "lucky",
            Self::EliteRank(_) => "eliteclaim",
            Self::SevenGoalTask(_, _) => "7goal",
            Self::SevenGoalLevel(_, _) => "7goallev",
            Self::ReplayLike(_) | Self::ReplayCollect(_) => "vediolike",
            Self::HomePetEvent(_) => "homepet",
            Self::ThemeStar(_, _) | Self::ThemeGift(_) => "ts",
            Self::NewOrderTask(_) | Self::NewOrderLevel(_) => "orderact",
            Self::FestivalQuest(_) => "festival",
            Self::GiftCode(_) => "giftcode",
            Self::FestivalClaim(_) => "festivalclaim",
        }
    }
    pub fn command(&self) -> u16 {
        match self {
            Self::Sign => 14101,
            Self::MailAll => 10802,
            Self::DailyTask(_) => 10406,
            Self::Achievement(_) => 16402,
            Self::LoginDay(_) => 21101,
            Self::MonthCard(_) => 16706,
            Self::ActivityChest(_) => 20301,
            Self::Fund(_) => 24702,
            Self::DailyGift => 21009,
            Self::OnlineTier(_) => 10927,
            Self::PointGold => 23607,
            Self::FriendGive(_) | Self::FriendDraw(_) => 13317,
            Self::FriendAgree(_) => 13334,
            Self::DramaReward(_) => 13009,
            Self::HallowsTask(_) => 24122,
            Self::HallowsMagic(_) => 24130,
            Self::IdleReward => 13018,
            Self::LuckyReward(_, _) => 16640,
            Self::EliteRank(_) => 24915,
            Self::SevenGoalTask(_, _) => 13606,
            Self::SevenGoalLevel(_, _) => 13608,
            Self::ReplayLike(_) => 19903,
            Self::ReplayCollect(_) => 19904,
            Self::HomePetEvent(_) => 26106,
            Self::ThemeStar(_, _) => 30402,
            Self::ThemeGift(_) => 30417,
            Self::NewOrderTask(_) => 28702,
            Self::NewOrderLevel(_) => 28704,
            Self::FestivalQuest(_) => 24812,
            Self::GiftCode(_) => 10945,
            Self::FestivalClaim(target) => target.command(),
        }
    }
    fn values(&self) -> Result<Value, String> {
        match self {
            Self::FestivalClaim(target) => target.values(),
            Self::Sign => Ok(json!({})),
            Self::MailAll => Ok(json!({})),
            Self::DailyTask(id) if crate::tasks::daily_task_ids().contains(id) => {
                Ok(json!({"id":id}))
            }
            Self::Achievement(id) if *id > 0 => Ok(json!({"id":id})),
            Self::DailyTask(_) | Self::Achievement(_) => Err("任务奖励身份无效，未发送".into()),
            Self::LoginDay(day) if (1..=8).contains(day) => Ok(json!({"day":day})),
            Self::MonthCard(card) if (1..=2).contains(card) => Ok(json!({"card_type":card})),
            Self::LoginDay(_) | Self::MonthCard(_) => Err("登陆或月卡奖励身份无效，未发送".into()),
            Self::ActivityChest(tier) if [25, 50, 75, 100].contains(tier) => {
                Ok(json!({"activity":tier}))
            }
            Self::ActivityChest(_) => Err("活躍度寶箱档位无效，未发送".into()),
            Self::Fund(id) if *id > 0 => Ok(json!({"id":id})),
            Self::Fund(_) => Err("成長基金条目身份无效，未发送".into()),
            Self::DailyGift => Ok(json!({})),
            Self::OnlineTier(index) if (1..=12).contains(index) => Ok(json!({"time":index})),
            Self::OnlineTier(_) => Err("在线奖励档位无效，未发送".into()),
            Self::PointGold => Ok(json!({"id":1})),
            Self::DramaReward(id) if crate::free_rewards::valid_drama_reward(*id) => {
                Ok(json!({"id":id}))
            }
            Self::HallowsTask(id) if crate::free_rewards::valid_hallows_task(*id, false) => {
                Ok(json!({"id":id}))
            }
            Self::HallowsMagic(id) if crate::free_rewards::valid_hallows_task(*id, true) => {
                Ok(json!({"id":id}))
            }
            Self::DramaReward(_) | Self::HallowsTask(_) | Self::HallowsMagic(_) => {
                Err("奖励身份不在当前公开配置中，未发送".into())
            }
            Self::IdleReward => Ok(json!({})),
            Self::LuckyReward(page, id) if crate::free_rewards::valid_lucky_reward(*page, *id) => {
                Ok(json!({"type":page,"id":id}))
            }
            Self::LuckyReward(_, _) => Err("幸運轉盤进度奖励身份无效，未发送".into()),
            Self::EliteRank(level) if crate::free_rewards::valid_elite_rank(*level) => {
                Ok(json!({"lev":level}))
            }
            Self::EliteRank(_) => Err("精英賽领奖档位无效，未发送".into()),
            Self::SevenGoalTask(period, id)
                if crate::free_rewards::valid_seven_goal_task(*period, *id) =>
            {
                Ok(json!({"id":id}))
            }
            Self::SevenGoalLevel(period, id)
                if crate::free_rewards::valid_seven_goal_level(*period, *id) =>
            {
                Ok(json!({"id":id}))
            }
            Self::SevenGoalTask(_, _) | Self::SevenGoalLevel(_, _) => {
                Err("征戰日誌/魔盒秘密奖励周期或身份无效，未发送".into())
            }
            Self::ReplayLike(target) | Self::ReplayCollect(target) => {
                if !target.valid() {
                    return Err("錄像館目标身份无效，未发送".into());
                }
                let mut values = json!(target);
                if matches!(self, Self::ReplayCollect(_)) {
                    values["type"] = json!(1);
                }
                Ok(values)
            }
            Self::HomePetEvent(id) if *id > 0 => Ok(json!({"evt_id":id})),
            Self::HomePetEvent(_) => Err("萌寵事件身份无效，未发送".into()),
            Self::ThemeStar(group, star)
                if crate::free_rewards::valid_theme_group(*group) && (1..=255).contains(star) =>
            {
                Ok(json!({"group_id":group,"star":star}))
            }
            Self::ThemeGift(group) if crate::free_rewards::valid_theme_group(*group) => {
                Ok(json!({"group_id":group}))
            }
            Self::ThemeStar(_, _) | Self::ThemeGift(_) => {
                Err("主题免费奖励的组别或星级无效，未发送".into())
            }
            Self::NewOrderTask(target) if target.valid() => Ok(json!({"id":target.id()})),
            Self::NewOrderLevel(target) if target.valid() => Ok(json!({"id":target.id()})),
            Self::NewOrderTask(_) | Self::NewOrderLevel(_) => {
                Err("英靈戰令任务、档位或奖励轨道无效，未发送".into())
            }
            Self::FestivalQuest(target) => target.values(),
            Self::GiftCode(code) => Ok(json!({"card_id":code.as_str()})),
            Self::FriendGive(targets) | Self::FriendDraw(targets) | Self::FriendAgree(targets) => {
                let unique: std::collections::BTreeSet<_> = targets.iter().collect();
                if targets.is_empty()
                    || targets.len() > 10
                    || unique.len() != targets.len()
                    || targets.iter().any(|target| !target.valid())
                {
                    return Err("好友操作必须绑定1至10个不同的有效角色".into());
                }
                Ok(match self {
                    Self::FriendAgree(_) => json!({"role_ids":targets}),
                    Self::FriendGive(_) => json!({"code":0,"list":targets}),
                    _ => json!({"code":1,"list":targets}),
                })
            }
        }
    }
    fn key(&self) -> Result<String, String> {
        self.values()?;
        serde_json::to_string(&self).map_err(|_| "奖励动作无效".into())
    }
}

#[derive(Clone)]
pub struct Journal {
    path: PathBuf,
    daily:Option<std::sync::Arc<daily_complete::DailyTrack>>,
    composite:Option<std::sync::Arc<festivalclaim::CompositeTrack>>,
    role_aliases:Option<crate::accounts::RewardRoleAliases>,
    helper_economic:Option<std::sync::Arc<helper_boundary::EconomicFence>>,
    cross:Option<std::sync::Arc<crate::settings::GuildsecretCrossOrigin>>,
}
#[path="daily_receipt_track.rs"]
pub(crate) mod daily_complete;
#[path="receipts/festivalclaim_track.rs"]
pub(crate) mod festivalclaim;
pub(crate) mod guildwar_box;
pub struct Permit {
    journal: Journal,
    id: String,
    identity: String,
    action: FreeAction,
    day: i64,
    cycle:String,before:String,
    attempted: bool,
    handed_to_transport: bool,
    idle_result_custody:Option<std::sync::Arc<crate::settings::daily_complete::ReceiptJournalCustody>>,
    finished: bool,
}
pub(crate) mod dispatch_claim;
#[path="guildbox_legacy_receipts.rs"]
mod guildbox_legacy;
pub(crate) mod hotel_date;
pub struct PendingPoint {
    pub before: Value,
    pub day: i64,
    id: String,
    cycle: String,
}
#[path = "receipts_daily_submission.rs"]
mod daily_submission;
fn error() -> String {
    "奖励凭据不可用，原记录未重置".into()
}
fn identity_valid(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn proof(value: &Value) -> Result<String, String> {
    if !value.is_object() || value.as_object().is_some_and(|o| o.is_empty()) {
        return Err("奖励证据缺失".into());
    }
    let raw = serde_json::to_string(value).map_err(|_| error())?;
    if raw.len() > 1024 * 1024 {
        return Err("奖励证据过大".into());
    }
    Ok(raw)
}
impl Journal {
    pub(crate) fn path_for_daily(&self)->PathBuf{self.path.clone()}
    pub fn new(path: &Path) -> Self {
        Self { path: path.into(),daily:None,composite:None,role_aliases:None,helper_economic:None,cross:None }
    }
    fn database<T>(
        &self,
        operation: impl FnOnce(&Transaction<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let _pair=self.cross.as_ref().map(|origin|origin.lock()).transpose()?;
        if let Some(track)=&self.daily{track.ensure_present()?;}
        if let Some(track)=&self.composite{track.ensure_present()?;}
        if let Some(pair) = &_pair {
            if let Some(track) = &self.daily {
                // An established pair still checks both files and the lock, but
                // only creation needs to rebind the leaf to the DAILY owner.
                if pair.has_bound_receipts()? {
                    pair.current()?;
                } else {
                    pair.adopt_receipts_after_original_create(|| track.current())?;
                }
            } else if let Some(track) = &self.composite {
                pair.adopt_receipts_after_original_create(|| track.current())?;
            } else {
                pair.prepare_ordinary_receipts()?;
            }
        }
        if let Some(aliases)=&self.role_aliases{aliases.current()?;}
        crate::accounts::no_redirect(&self.path).map_err(|_| error())?;
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            crate::accounts::no_redirect(parent).map_err(|_| error())?;
            std::fs::create_dir_all(parent).map_err(|_| error())?;
        }
        let mut connection = Connection::open(&self.path).map_err(|_| error())?;
        connection
            .busy_timeout(crate::run_scope::live_window(5, 30))
            .map_err(|_| error())?;
        #[cfg(test)]
        hotel_date_fixture03::connection(&self.path, &connection)?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(|_| error())?;
        connection.execute_batch("CREATE TABLE IF NOT EXISTS free_reward_receipts (
            id TEXT PRIMARY KEY, identity TEXT NOT NULL, task TEXT NOT NULL, action TEXT NOT NULL,
            cycle TEXT NOT NULL, day INTEGER NOT NULL, state TEXT NOT NULL, before_json TEXT NOT NULL,
            after_json TEXT, created INTEGER NOT NULL, updated INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS free_reward_identity_task ON free_reward_receipts(identity,task);").map_err(|_|error())?;
        // The fixture hooks the real confirmation Connection only after schema
        // setup, so its busy observation belongs to BEGIN IMMEDIATE itself.
        #[cfg(test)]
        idle_confirm_wait_fixture::before_immediate(&self.path, &connection)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| error())?;
        if let Some(track)=&self.daily{track.current()?;}
        if let Some(track)=&self.composite{track.current()?;}
        if let Some(aliases)=&self.role_aliases{aliases.current()?;}
        let result = operation(&transaction)?;
        if let Some(track)=&self.daily{track.current()?;}
        if let Some(track)=&self.composite{track.current()?;}
        if let Some(aliases)=&self.role_aliases{aliases.current()?;}
        transaction.commit().map_err(|_| error())?;
        Ok(result)
    }
    fn validate_result_history_rows(db:&Connection,identity:&str)->Result<(),String>{
        let bad:i64=db.query_row("SELECT COUNT(*) FROM free_reward_receipts WHERE identity=? AND
            (state NOT IN ('reserved','attempted','confirmed','not_sent','rejected') OR length(action)=0 OR length(cycle)=0
             OR day<18518 OR before_json='' OR
             (state IN ('confirmed','not_sent','rejected') AND after_json IS NULL))",[identity],|r|r.get(0)).map_err(|_|error())?;
        if bad > 0 {
            return Err(error());
        }
        let mut statement=db.prepare("SELECT task,action,cycle,day,state,before_json,after_json FROM free_reward_receipts WHERE identity=?").map_err(|_|error())?;
        let mut rows = statement.query([identity]).map_err(|_| error())?;
        while let Some(row) = rows.next().map_err(|_| error())? {
            let task: String = row.get(0).map_err(|_| error())?;
            let action: FreeAction =
                serde_json::from_str(&row.get::<_, String>(1).map_err(|_| error())?)
                    .map_err(|_| error())?;
            let cycle: String = row.get(2).map_err(|_| error())?;
            let day: i64 = row.get(3).map_err(|_| error())?;
            let state: String = row.get(4).map_err(|_| error())?;
            let before: Value =
                serde_json::from_str(&row.get::<_, String>(5).map_err(|_| error())?)
                    .map_err(|_| error())?;
            let after: Option<String> = row.get(6).map_err(|_| error())?;
            if action.task() != task
                || action.values().is_err()
                || cycle.is_empty()
                || cycle.len() > 256
                || cycle.chars().any(char::is_control)
                || !(18518..=47482).contains(&day)
                || (["reserved", "attempted"].contains(&state.as_str()) && after.is_some())
            {
                return Err(error());
            }
            proof(&before)?;
            if let Some(raw) = after {
                proof(&serde_json::from_str::<Value>(&raw).map_err(|_| error())?)?;
            }
        }
        Ok(())
    }
    pub fn ensure_clear(&self, identity: &str, task: &str) -> Result<(), String> {
        self.ensure_tasks_clear(identity, &[task])
    }
    pub fn ensure_clear_with_approval(
        &self,
        identity: &str,
        task: &str,
        full_approval: bool,
    ) -> Result<(), String> {
        self.ensure_tasks_clear_with_approval(identity, &[task], full_approval)
    }
    pub(crate) fn ensure_tasks_clear(&self, identity: &str, tasks: &[&str]) -> Result<(), String> {
        self.ensure_tasks_clear_with_approval(identity, tasks, crate::spending::is_full_approval_active())
    }
    pub fn ensure_tasks_clear_with_approval(
        &self,
        identity: &str,
        tasks: &[&str],
        full_approval: bool,
    ) -> Result<(), String> {
        let full_approval = full_approval || crate::spending::is_full_approval_active();
        if !identity_valid(identity) || tasks.is_empty() || tasks.iter().any(|task| !TASKS.contains(task)) {
            return Err("奖励角色或任务身份无效".into());
        }
        if !self.path.exists() {
            crate::accounts::no_redirect(&self.path).map_err(|_| error())?;
            return Ok(());
        }
        let checked=self.database(|db| {
            for task in tasks {
                self.check_same_role_with_approval(db, identity, task, full_approval)?;
            }
            Ok(())
        });
        if checked.is_err(){if let Some(track)=&self.daily{track.historical.store(true,std::sync::atomic::Ordering::SeqCst);}if let Some(track)=&self.composite{track.historical_failure();}}checked
    }
    pub(crate) fn daily_claim_readback_needed(&self, identity:&str, day:i64) -> Result<bool,String> {
        if !identity_valid(identity) {return Err(error());}
        if !self.path.try_exists().map_err(|_|error())? {return Ok(false);}
        self.database(|db|db.query_row("SELECT EXISTS(SELECT 1 FROM free_reward_receipts
            WHERE identity=? AND day=? AND task='mainquest' AND cycle='daily' AND state IN ('attempted','reserved'))",
            params![identity,day],|r|r.get(0)).map_err(|_|error()))
    }
    // A daily task ID has a single claim per service day. A prior attempt may be
    // retired only if two fresh panels still show the exact original reward due.
    pub(crate) fn reconcile_ready_daily(&self,identity:&str,at:i64,now:i64,first:&Value,second:&Value)->Result<(),String>{
        let day=crate::spending::server_day(now).map_err(|_|error())?;
        if !identity_valid(identity) || now<at || crate::spending::server_day(at).ok()!=Some(day) || self.composite.is_some(){return Err(error());}
        self.database(|db|{
            Self::validate_result_history_rows(db,identity)?;
            let mut stmt=db.prepare("SELECT id,action,state,before_json,updated FROM free_reward_receipts
                WHERE identity=? AND day=? AND task='mainquest' AND cycle='daily' AND state IN ('attempted','reserved') AND after_json IS NULL").map_err(|_|error())?;
            let rows=stmt.query_map(params![identity,day],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?)))
                .map_err(|_|error())?.collect::<Result<Vec<_>,_>>().map_err(|_|error())?;
            drop(stmt);
            for (id,action,state,raw,updated) in rows {
                if updated<=0 || at.saturating_sub(updated)<180 {continue;}
                let Ok(FreeAction::DailyTask(task))=serde_json::from_str(&action) else{continue;};
                let before:Value=serde_json::from_str(&raw).map_err(|_|error())?;
                if before.get(ordinary::ORIGIN_KEY).is_some() || !crate::tasks::daily_task_ids().contains(&task) {continue;}
                let find=|panel:&Value|->Option<Value>{
                    let mut matches=panel["quest_list"].as_array()?.iter().filter(|v|v["id"]==task);
                    let row=matches.next()?;
                    (row["finish"]==1 && matches.next().is_none()).then(||row.clone())
                };
                let Some(selected)=find(&before) else{continue};
                if find(first).as_ref()!=Some(&selected) || find(second).as_ref()!=Some(&selected) {continue;}
                let terminal=if state=="reserved" {"not_sent"}else{"rejected"};
                let evidence=proof(&json!({"reason":"daily-claim-still-ready","originalState":state,"day":day,
                    "firstAt":at,"secondAt":now,"unchangedTask":selected}))?;
                if db.execute("UPDATE free_reward_receipts SET state=?,after_json=?,updated=MAX(updated,?)
                    WHERE id=? AND identity=? AND action=? AND day=? AND state=? AND before_json=? AND updated=? AND after_json IS NULL",
                    params![terminal,evidence,now,id,identity,action,day,state,raw,updated]).map_err(|_|error())?!=1 {return Err(error());}
            }
            Ok(())
        })
    }
    pub(crate) fn heal_mainquest_stale_or_confirmed(
        &self,
        identity: &str,
        current_day: i64,
        confirmed_daily_ids: &std::collections::BTreeSet<u32>,
    ) -> Result<usize, String> {
        if !identity_valid(identity) {
            return Err("奖励角色身份无效".into());
        }
        if !self.path.exists() {
            crate::accounts::no_redirect(&self.path).map_err(|_| error())?;
            return Ok(0);
        }
        self.database(|db| {
            let mut statement = db
                .prepare(
                    "SELECT id,action,day FROM free_reward_receipts
                WHERE identity=? AND task='mainquest' AND state='attempted'",
                )
                .map_err(|_| error())?;
            let rows = statement
                .query_map([identity], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })
                .map_err(|_| error())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| error())?;
            let now = chrono::Utc::now().timestamp();
            let mut healed = 0usize;
            for (id, action_raw, day) in rows {
                let Ok(FreeAction::DailyTask(task_id)) =
                    serde_json::from_str::<FreeAction>(&action_raw)
                else {
                    continue;
                };
                let stale_day = day < current_day;
                let server_confirmed = confirmed_daily_ids.contains(&task_id);
                if !stale_day && !server_confirmed {
                    continue;
                }
                let reason = if stale_day {
                    "self-healed-stale-server-day"
                } else {
                    "self-healed-server-finish-2"
                };
                let evidence = proof(&json!({
                    "healed": true,
                    "reason": reason,
                    "taskId": task_id,
                    "receiptDay": day,
                    "currentDay": current_day
                }))?;
                if db
                    .execute(
                        "UPDATE free_reward_receipts SET state='confirmed',after_json=?,updated=?
                    WHERE id=? AND identity=? AND task='mainquest' AND state='attempted'",
                        params![evidence, now, id, identity],
                    )
                    .map_err(|_| error())?
                    == 1
                {
                    healed += 1;
                }
            }
            Ok(healed)
        })
    }
    pub(crate) fn pending_point(&self, identity: &str) -> Result<Option<PendingPoint>, String> {
        if !identity_valid(identity) {
            return Err("奖励角色身份无效".into());
        }
        if !self.path.exists() {
            return Ok(None);
        }
        self.database(|db| {
            let mut statement = db
                .prepare(
                    "SELECT id,action,cycle,day,before_json,state FROM free_reward_receipts
                WHERE identity=? AND task='goldtouch' AND state IN ('reserved','attempted')",
                )
                .map_err(|_| error())?;
            let rows = statement
                .query_map([identity], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                })
                .map_err(|_| error())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| error())?;
            let Some((id, action, cycle, day, before, state)) = rows.first() else {
                return Ok(None);
            };
            if rows.len() != 1 || action != &FreeAction::PointGold.key()? || state != "attempted" {
                return Err("点金记录不是可独立核验的单次发送".into());
            }
            let before = serde_json::from_str(before).map_err(|_| error())?;
            proof(&before)?;
            Ok(Some(PendingPoint {
                id: id.clone(),
                before,
                day: *day,
                cycle: cycle.clone(),
            }))
        })
    }
    pub(crate) fn confirm_point_observation(
        &self,
        identity: &str,
        pending: &PendingPoint,
        after: &Value,
    ) -> Result<(), String> {
        let evidence = proof(after)?;
        self.database(|db| {
            let before=proof(&pending.before)?;
            let original:(String,String,String,i64)=db.query_row("SELECT state,before_json,cycle,day FROM free_reward_receipts WHERE id=? AND identity=? AND task='goldtouch' AND action=?",
                params![pending.id,identity,FreeAction::PointGold.key()?],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(|_|error())?;
            if original!=("attempted".into(),before,pending.cycle.clone(),pending.day) {return Err("原点金记录已变化，未应用核查结果".into());}
            db.execute_batch("CREATE TABLE IF NOT EXISTS free_reward_resolution (
                entry_id TEXT PRIMARY KEY,original_state TEXT NOT NULL,proof TEXT NOT NULL,created INTEGER NOT NULL);").map_err(|_|error())?;
            db.execute("INSERT INTO free_reward_resolution VALUES (?,'attempted',?,?)",params![pending.id,evidence,chrono::Utc::now().timestamp()]).map_err(|_|error())?;
            if db.execute("UPDATE free_reward_receipts SET state='confirmed',after_json=?,updated=? WHERE id=? AND identity=? AND state='attempted'",
                params![evidence,chrono::Utc::now().timestamp(),pending.id,identity]).map_err(|_|error())?!=1 {return Err("原点金记录已变化".into());}
            Ok(())
        })
    }
    fn check(db:&Transaction<'_>,identity:&str,task:&str)->Result<(),String>{Self::check_for_composite_send(db,identity,task,None)}
    fn check_for_composite_send(db:&Connection,identity:&str,task:&str,own:Option<&festivalclaim::CompositeWriteOwner>)->Result<(),String>{Self::check_for_sender(db,identity,task,own,None)}
    fn check_for_sender(db:&Connection,identity:&str,task:&str,own:Option<&festivalclaim::CompositeWriteOwner>,ordinary:Option<&ordinary::OrdinaryWriteOwner>)->Result<(),String>{
        let sign_day = ordinary.and_then(|owner| owner.sign_day());
        Self::check_for_day(db, identity, task, own, ordinary, sign_day)
    }
    fn check_for_day(db:&Connection,identity:&str,task:&str,own:Option<&festivalclaim::CompositeWriteOwner>,ordinary:Option<&ordinary::OrdinaryWriteOwner>,sign_day:Option<i64>)->Result<(),String>{
        if own.is_some()&&ordinary.is_some(){return Err(error());}
        let skip=if let Some(owner)=own{owner.skip_receipt(identity,task)?}else{ordinary.and_then(|owner|owner.skip_receipt(identity,task))};
        let bad:i64=db.query_row("SELECT COUNT(*) FROM free_reward_receipts WHERE identity=? AND
            (state NOT IN ('reserved','attempted','confirmed','not_sent','rejected') OR length(action)=0 OR length(cycle)=0
             OR day<18518 OR before_json='' OR
             (state IN ('confirmed','not_sent','rejected') AND after_json IS NULL))",[identity],|r|r.get(0)).map_err(|_|error())?;
        if bad > 0 {
            return Err(error());
        }
        let mut statement=db.prepare("SELECT task,action,cycle,day,state,before_json,after_json,id FROM free_reward_receipts WHERE identity=?").map_err(|_|error())?;
        let mut rows = statement.query([identity]).map_err(|_| error())?;
        while let Some(row) = rows.next().map_err(|_| error())? {
            let row_task: String = row.get(0).map_err(|_| error())?;
            let action_raw:String=row.get(1).map_err(|_|error())?;
            let action:FreeAction=serde_json::from_str(&action_raw).map_err(|_|error())?;
            if (own.is_some()||ordinary.is_some())&&action.key()?!=action_raw{return Err(error());}
            let cycle: String = row.get(2).map_err(|_| error())?;
            let day: i64 = row.get(3).map_err(|_| error())?;
            let state: String = row.get(4).map_err(|_| error())?;
            let before_raw:String=row.get(5).map_err(|_|error())?;
            let before:Value=serde_json::from_str(&before_raw).map_err(|_|error())?;
            let canonical_before = proof(&before)?;
            if (own.is_some()||ordinary.is_some())&&canonical_before!=before_raw{return Err(error());}
            let after: Option<String> = row.get(6).map_err(|_| error())?;
            if action.task() != row_task
                || action.values().is_err()
                || cycle.is_empty()
                || cycle.len() > 256
                || cycle.chars().any(char::is_control)
                || !(18518..=47482).contains(&day)
                || (["reserved", "attempted"].contains(&state.as_str()) && after.is_some())
            {
                return Err(error());
            }
            let row_id:String=row.get(7).map_err(|_|error())?;
            let composite_origin=ordinary::verify_origin(&row_id,identity,&action,&cycle,day,&before)?;
            if own.is_none()&&(composite_origin||matches!(action,FreeAction::FestivalClaim(_)))&&matches!(state.as_str(),"reserved"|"attempted"){
                return Err("该角色有原活动总领奖未确认操作，未进入其它免费生产者".into());
            }
            if let Some(raw)=after{let normalized=proof(&serde_json::from_str::<Value>(&raw).map_err(|_|error())?)?;if (own.is_some()||ordinary.is_some())&&normalized!=raw{return Err(error());}}
        }
        let pending: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM free_reward_receipts WHERE identity=? AND (?=1 OR task=?)
            AND state IN ('reserved','attempted') AND (? IS NULL OR id<>?)
            AND NOT (? IS NOT NULL AND task='sign' AND cycle='daily' AND day < ?)",
                params![identity,own.is_some(),task,skip,skip,sign_day,sign_day],
                |r| r.get(0),
            )
            .map_err(|_| error())?;
        if pending > 0 {
            return Err("该任务有未确认的奖励操作，未重复发送".into());
        }
        Ok(())
    }
    // A normal sign-in has no date argument and cannot redeem prior days.
    // Retain older unknown rows as-is. Same-day, future and non-daily rows
    // still fence both reservation and the last live check before sending.
    fn check_sign_day(&self,db:&Transaction<'_>,identity:&str,day:i64)->Result<(),String>{
        let mut ids = std::collections::BTreeSet::from([identity.to_owned()]);
        if let Some(aliases) = &self.role_aliases {
            aliases.current()?;
            let all = aliases.identities()?;
            if !all.contains(identity) { return Err(error()); }
            ids.extend(all.iter().cloned());
        }
        for id in ids {
            Self::check_for_day(db,&id,"sign",None,None,Some(day))?;
        }
        Ok(())
    }
    pub(crate) fn ensure_sign_day_clear(&self,identity:&str,server_time:i64)->Result<(),String>{
        if !identity_valid(identity) { return Err(error()); }
        let day=crate::spending::server_day(server_time).map_err(|e|e.to_string())?;
        let result=self.database(|db|self.check_sign_day(db,identity,day));
        if result.is_err(){
            if let Some(track)=&self.daily{track.historical.store(true,std::sync::atomic::Ordering::SeqCst);}
        }
        result
    }
    pub fn reserve(
        &self,
        identity: &str,
        action: FreeAction,
        cycle: &str,
        server_time: i64,
        before: &Value,
    ) -> Result<Permit, String> {
        if matches!(&action, FreeAction::GiftCode(_)) {
            return Err("禮包碼必须使用长期去重与旧版镜像凭据".into());
        }
        if !identity_valid(identity)
            || cycle.is_empty()
            || cycle.len() > 256
            || cycle.chars().any(char::is_control)
        {
            return Err("奖励角色或周期身份无效".into());
        }
        let action_key = action.key()?;
        let mut original_before=before.clone();
        let day = crate::spending::server_day(server_time).map_err(|e| e.to_string())?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        if let Some(track)=&self.composite{original_before=track.bind_origin(&id,identity,&action,cycle,day,&original_before)?;}else if original_before.get(ordinary::ORIGIN_KEY).is_some(){return Err("普通producer不能提供活动来源凭据".into());}
        let before=proof(&original_before)?;
        self.database(|db| {
            if action == FreeAction::Sign && cycle == "daily" && self.composite.is_none() {
                self.check_sign_day(db,identity,day)?;
            } else {
                self.check_same_role(db,identity,action.task())?;
            }
            let confirmed=self.confirmed_same_role(db,identity,&action_key,cycle,day)?;
            if confirmed>0 {return Err("本周期相同奖励已确认领取，未重复发送".into());}
            let now=chrono::Utc::now().timestamp();
            db.execute("INSERT INTO free_reward_receipts VALUES (?,?,?,?,?,?,'reserved',?,NULL,?,?)",
                params![id,identity,action.task(),action_key,cycle,day,before,now,now]).map_err(|_|error())?;
            Ok(())
        })?;
        if let Some(track)=&self.daily{track.reserve_committed(&id,identity,&action,cycle,day,&before)?;}
        if let Some(track)=&self.composite{track.reserve_committed(&id,identity,&action,cycle,day,&before)?;}
        let idle_result_custody=if matches!(&action,FreeAction::IdleReward)&&self.composite.is_none(){Some(std::sync::Arc::new(crate::settings::daily_complete::ReceiptJournalCustody::capture_existing(&self.path)?))}else{None};
        Ok(Permit {
            journal: self.clone(),
            id,
            identity: identity.into(),
            action,
            day,cycle:cycle.into(),before,
            attempted: false,
            handed_to_transport: false,
            idle_result_custody,
            finished: false,
        })
    }
}
#[derive(Debug)]
pub(crate) struct GuardedSendError {
    pub(crate) detail: String,
    pub(crate) not_sent: bool,
    pub(crate) not_sent_saved: bool,
}
impl From<GuardedSendError> for String {
    fn from(cause: GuardedSendError) -> Self {
        cause.detail
    }
}
impl Permit {
    fn idle_original_terminal_database<T>(&self,operation:impl FnOnce(&Transaction<'_>)->Result<T,String>)->Result<T,String>{
        if self.action!=FreeAction::IdleReward||self.journal.composite.is_some()||!self.attempted||self.finished{return Err("Original idle terminal owner missing".into());}
        let custody=self.idle_result_custody.as_ref().ok_or("Original idle receipt custody missing")?;custody.current()?;
        if let Some(aliases)=&self.journal.role_aliases{aliases.original()?;if !aliases.identities()?.contains(&self.identity){return Err(error());}}
        let mut connection=Connection::open_with_flags(&self.journal.path,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|error())?;connection.busy_timeout(crate::run_scope::live_window(5,30)).map_err(|_|error())?;connection.pragma_update(None,"synchronous","FULL").map_err(|_|error())?;
        custody.require_same_file(&connection.path().ok_or_else(error).map(std::path::Path::new)?)?;
        let transaction=connection.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|_|error())?;custody.current()?;if let Some(aliases)=&self.journal.role_aliases{aliases.original()?;}Journal::validate_result_history_rows(&transaction,&self.identity)?;let result=operation(&transaction)?;custody.current()?;if let Some(aliases)=&self.journal.role_aliases{aliases.original()?;}transaction.commit().map_err(|_|error())?;custody.current()?;Ok(result)
    }
    fn transition(&mut self, from: &str, to: &str, after: Option<String>) -> Result<(), String> {
        self.transition_with_transport_not_sent(from,to,after,None)
    }
    fn transition_with_transport_not_sent(&mut self,from:&str,to:&str,after:Option<String>,not_sent_owner:Option<&ordinary::OrdinaryWriteOwner>)->Result<(),String>{
        if self.finished {
            return Err("奖励凭据已经结束".into());
        }
        #[cfg(all(test,windows))]
        if to=="confirmed"{if let Some(track)=&self.journal.composite{festivalclaim::test_hooks::point("before-confirm-sql",track.scope());}}
        let update=|db:&Transaction<'_>| {
            if self.journal.composite.is_none(){
                let actual:(String,String,String,String,i64,String,String,Option<String>)=db.query_row("SELECT identity,task,action,cycle,day,before_json,state,after_json FROM free_reward_receipts WHERE id=?",[&self.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?))).map_err(|_|error())?;
                if actual!=(self.identity.clone(),self.action.task().into(),self.action.key()?,self.cycle.clone(),self.day,self.before.clone(),from.into(),None){return Err("普通奖励原canonical行变化，未覆盖原记录".into());}
            }
            if let Some(track)=&self.journal.composite{
                let owner=track.owner_for_entry(&self.id)?;owner.require_permit(&self.id,&self.identity,&self.action,self.day)?;
                owner.verify_canonical_row(db)?;
                if to!="not_sent"{for identity in track.scope().admission().aliases().identities()?{Journal::check_for_composite_send(db,identity,self.action.task(),Some(&owner))?;}}
            }
            let changed = db
                .execute(
                    "UPDATE free_reward_receipts SET state=?,after_json=?,updated=?
                WHERE id=? AND identity=? AND action=? AND state=? AND day=? AND task=?",
                    params![
                        to,
                        after.clone(),
                        chrono::Utc::now().timestamp(),
                        self.id,
                        self.identity,
                        self.action.key()?,
                        from,
                        self.day,
                        self.action.task()
                    ],
                )
                .map_err(|_| error())?;
            if changed != 1 {
                return Err("奖励凭据已变化，未继续操作".into());
            }
            Ok(())
        };
        if let Some(owner)=not_sent_owner{
            if from!="attempted"||to!="not_sent"||self.journal.composite.is_some()||self.journal.daily.is_some(){return Err(error());}
            owner.transport_not_sent_database(self,update)?;
        }else if to=="not_sent"&&self.journal.composite.is_some(){
            let track=self.journal.composite.as_ref().ok_or_else(error)?;let owner=track.owner_for_entry(&self.id)?;
            owner.require_permit(&self.id,&self.identity,&self.action,self.day)?;owner.proven_not_sent()?;
            self.journal.database_composite_not_sent(&owner,update)?;
        }else if self.action==FreeAction::IdleReward&&self.journal.composite.is_none()&&from=="attempted"&&matches!(to,"confirmed"|"rejected"|"not_sent"){
            // A queued request can still return the transport's sealed NotSent
            // outcome. Handoff alone does not prove a socket write occurred.
            if to!="not_sent"&&!self.handed_to_transport{return Err("Original idle terminal does not match its wire state".into());}self.idle_original_terminal_database(update)?;
        }else{self.journal.database(update)?;}
        self.finished = to != "attempted";
        #[cfg(all(test,windows))]
        if to=="confirmed"{if let Some(track)=&self.journal.composite{festivalclaim::test_hooks::point("confirmed-commit",track.scope());}}
        if let Some(track)=&self.journal.daily{track.transition_committed(&self.id,from,to,after.clone())?;}
        if let Some(track)=&self.journal.composite{track.transition_committed(&self.id,from,to,after.clone())?;}
        Ok(())
    }
    pub fn cancel_unsent(&mut self) -> Result<(), String> {
        if self.attempted {
            return Err("已经尝试发送，不能当作未发送取消".into());
        }
        self.transition(
            "reserved",
            "not_sent",
            Some(proof(&json!({"reason":"cancelled-before-send"}))?),
        )
    }
    pub(crate) fn prepare_send(&mut self, server_time: i64) -> Result<(), String> {
        if self.attempted
            || self.finished
            || crate::spending::server_day(server_time).map_err(|e| e.to_string())? != self.day
        {
            return Err("奖励许可已使用或服务器日期已变化".into());
        }
        let codec = Codec::bundled().map_err(|_| "协议目录不可用")?;
        let values = self.action.values()?;
        codec
            .encode(self.action.command(), &values)
            .map_err(|_| "奖励请求无效")?;
        self.transition("reserved", "attempted", None)?;
        self.attempted = true;
        Ok(())
    }
    pub(crate) fn cancel_prepared_unsent(&mut self) -> Result<(), String> {
        if !self.attempted || self.handed_to_transport || self.finished {
            return Err("奖励许可未准备或已经交给连接，不能作为未发送取消".into());
        }
        self.transition(
            "attempted",
            "not_sent",
            Some(proof(
                &json!({"reason":"live-prepared-cancelled-before-transport"}),
            )?),
        )
    }
    #[cfg(test)]
    pub(crate) async fn send_prepared(
        &mut self,
        session: &Session,
        server_time: i64,
        cancel: &CancellationToken,
    ) -> Result<Packet, String> {
        if !self.attempted || self.handed_to_transport || self.finished {
            return Err("奖励许可未准备或已经交给连接，未重复发送".into());
        }
        if crate::spending::server_day(server_time).map_err(|e| e.to_string())? != self.day {
            self.cancel_prepared_unsent()?;
            return Err("奖励许可服务器日期已变化，未发送".into());
        }
        let codec = Codec::bundled().map_err(|_| "协议目录不可用")?;
        let values = self.action.values()?;
        self.handed_to_transport = true;
        match session
            .request(
                codec,
                RequestSpec {
                    command: self.action.command(),
                    expected: self.action.command(),
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(6),
                },
                &values,
                cancel,
            )
            .await
        {
            Ok(packet) => Ok(packet),
            Err(cause) => {
                if cause.outcome == Outcome::NotSent {
                    self.transition(
                        "attempted",
                        "not_sent",
                        Some(proof(&json!({"reason":"transport-confirmed-not-sent"}))?),
                    )?;
                }
                Err(cause.to_string())
            }
        }
    }
    pub(crate) async fn send_prepared_guarded(
        &mut self,
        session: &Session,
        guard: &crate::run_scope::SendGuard,
        cancel: &CancellationToken,
    ) -> Result<Packet, GuardedSendError> {
        if !self.attempted || self.handed_to_transport || self.finished {
            return Err(GuardedSendError {
                detail: "奖励许可未准备或已经交给连接，未重复发送".into(),
                not_sent: false,
                not_sent_saved: false,
            });
        }
        if guard.service_day() != self.day
            || crate::spending::server_day(guard.server_time()).ok() != Some(self.day)
        {
            let mut detail = "奖励许可与当前服务器日期不符，未发送".to_string();
            let saved = self.cancel_prepared_unsent();
            if let Err(cause) = &saved {
                detail.push_str(&format!("；未发送凭据保存失败：{cause}"));
            }
            return Err(GuardedSendError {
                detail,
                not_sent: true,
                not_sent_saved: saved.is_ok(),
            });
        }
        // These failures occur synchronously before this Permit is handed to
        // Session. Preserve that definite local outcome in the original row,
        // including a source/account refusal while binding its actual owner.
        let prepared=(||{
            let codec=Codec::bundled().map_err(|_|"协议目录不可用".to_owned())?;
            let values=self.action.values()?;
            let bound_guard=if self.journal.composite.is_none(){guard.with_free_receipt_owner(ordinary::OrdinaryWriteOwner::capture(self)?).map_err(|cause|cause.to_string())?}else{guard.clone()};
            Ok::<_,String>((codec,values,bound_guard))
        })();
        let (codec,values,bound_guard)=match prepared{
            Ok(prepared)=>prepared,
            Err(mut detail)=>{
                let saved=self.cancel_prepared_unsent();
                if let Err(cause)=&saved{detail.push_str(&format!("；未发送凭据保存失败：{cause}"));}
                return Err(GuardedSendError{detail,not_sent:true,not_sent_saved:saved.is_ok()});
            },
        };
        self.handed_to_transport = true;
        match session
            .request_guarded(
                codec,
                RequestSpec {
                    command: self.action.command(),
                    expected: self.action.command(),
                    effect: Effect::Mutation,
                    timeout: Duration::from_secs(6),
                },
                &values,
                &bound_guard,
                cancel,
            )
            .await
        {
            Ok(packet) => {if let Some(track)=&self.journal.daily{track.observe(codec,&packet).map_err(|detail|GuardedSendError{detail,not_sent:false,not_sent_saved:false})?;}if let Some(track)=&self.journal.composite{track.observe(codec,&packet).map_err(|detail|GuardedSendError{detail,not_sent:false,not_sent_saved:false})?;}Ok(packet)},
            Err(cause) => {
                let not_sent = cause.outcome == Outcome::NotSent;
                let mut not_sent_saved = false;
                let mut detail = cause.to_string();
                if not_sent {
                    let after = proof(&json!({
                        "reason":"transport-confirmed-not-sent",
                        "wireScope":guard.evidence(),
                        "cause":cause.to_string()
                    }));
                    // Only this Session result is a sealed NotSent. Retain the
                    // exact owner passed in its original SendGuard so a foreign
                    // economic-leaf refusal can close the same free row.
                    let owner=if self.journal.daily.is_none(){bound_guard.free_receipt_owner()}else{None};
                    let saved = after.and_then(|after|self.transition_with_transport_not_sent("attempted","not_sent",Some(after),owner.as_deref()));
                    not_sent_saved = saved.is_ok();
                    if let Err(cause) = saved {
                        detail.push_str(&format!("；未发送凭据保存失败：{cause}"));
                    }
                    self.finished = true;
                }
                Err(GuardedSendError { detail, not_sent, not_sent_saved })
            }
        }
    }
    #[cfg(test)]
    pub async fn send(
        &mut self,
        session: &Session,
        server_time: i64,
        cancel: &CancellationToken,
    ) -> Result<Packet, String> {
        self.prepare_send(server_time)?;
        self.send_prepared(session, server_time, cancel).await
    }
    pub fn confirm(&mut self, after: &Value) -> Result<(), String> {
        if !self.attempted || !self.handed_to_transport {
            return Err("奖励尚未发送".into());
        }
        self.transition("attempted", "confirmed", Some(proof(after)?))
    }
    pub fn reject(&mut self, after: &Value) -> Result<(), String> {
        if !self.attempted || !self.handed_to_transport {
            return Err("奖励尚未发送".into());
        }
        self.transition("attempted", "rejected", Some(proof(after)?))
    }
}
// No Drop cleanup: even a reserved operation remains fenced after process loss.

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1793621877;
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    #[test]
    fn sign_day_preserves_old_attempts_and_stops_current_or_future_replays() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("free-rewards-v1.sqlite3");
        let journal = Journal::new(&path);
        let id = identity();
        let before = json!({"day":7,"status":0});
        let mut old = journal.reserve(&id, FreeAction::Sign, "daily", NOW, &before).unwrap();
        old.prepare_send(NOW).unwrap();
        assert!(journal.ensure_sign_day_clear(&id,NOW).is_err());
        assert!(journal.ensure_sign_day_clear(&id,NOW-86400).is_err());
        assert!(journal.reserve(&id,FreeAction::Sign,"daily",NOW,&before).is_err());
        let tomorrow = NOW + 86400;
        journal.ensure_sign_day_clear(&id,tomorrow).unwrap();
        let mut new = journal.reserve(&id,FreeAction::Sign,"daily",tomorrow,&before).unwrap();
        assert!(journal.ensure_sign_day_clear(&id,tomorrow).is_err());
        new.prepare_send(tomorrow).unwrap();
        let owner = ordinary::OrdinaryWriteOwner::capture(&new).unwrap();
        let db = Connection::open(&path).unwrap();
        Journal::check_for_sender(&db,&id,"sign",None,Some(&owner)).unwrap();
        assert_eq!(db.query_row("SELECT count(*) FROM free_reward_receipts WHERE state='attempted' AND after_json IS NULL", [], |r|r.get::<_,i64>(0)).unwrap(),2);
        assert!(journal.ensure_clear(&id,"sign").is_err());
    }
    #[test]
    fn homepet_actions_bind_a_positive_native_event_instance_only() {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for id in [1, u32::MAX] {
            let action = FreeAction::HomePetEvent(id);
            assert_eq!(action.task(), "homepet");
            assert_eq!(action.command(), 26106);
            let values = action.values().unwrap();
            assert_eq!(values, json!({"evt_id":id}));
            assert_eq!(
                codec.encode(26106, &values).unwrap(),
                codec.encode(action.command(), &values).unwrap()
            );
        }
        assert!(FreeAction::HomePetEvent(0).values().is_err());
        assert_ne!(
            FreeAction::HomePetEvent(1).key().unwrap(),
            FreeAction::HomePetEvent(2).key().unwrap()
        );
    }
    #[test]
    fn public_reward_ids_are_validated_and_overlapping_hallows_ids_stay_distinct() {
        for action in [
            FreeAction::DramaReward(1),
            FreeAction::DramaReward(72),
            FreeAction::HallowsTask(101),
            FreeAction::HallowsMagic(101),
        ] {
            assert!(action.values().is_ok());
            let serialized = action.key().unwrap();
            assert_eq!(
                serde_json::from_str::<FreeAction>(&serialized).unwrap(),
                action
            );
        }
        assert_eq!(FreeAction::DramaReward(1).command(), 13009);
        assert_eq!(FreeAction::HallowsTask(101).command(), 24122);
        assert_eq!(FreeAction::HallowsMagic(101).command(), 24130);
        assert_ne!(
            FreeAction::HallowsTask(101).key().unwrap(),
            FreeAction::HallowsMagic(101).key().unwrap()
        );
        for id in [0, 73, u32::MAX] {
            assert!(FreeAction::DramaReward(id).values().is_err());
        }
        for id in [0, u32::MAX] {
            assert!(FreeAction::HallowsTask(id).values().is_err());
            assert!(FreeAction::HallowsMagic(id).values().is_err());
        }
    }
    #[test]
    fn new_actions_keep_native_payloads_and_distinct_namespaces() {
        let target = crate::free_rewards::ReplayTarget {
            id: 27,
            srv_id: "ns_300".into(),
            combat_type: 31,
        };
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        for (action, command, values) in [
            (FreeAction::SevenGoalTask(2, 211), 13606, json!({"id":211})),
            (FreeAction::SevenGoalLevel(2, 1), 13608, json!({"id":1})),
            (FreeAction::EliteRank(2), 24915, json!({"lev":2})),
            (
                FreeAction::ReplayLike(target.clone()),
                19903,
                json!({"id":27,"srv_id":"ns_300","combat_type":31}),
            ),
            (
                FreeAction::ReplayCollect(target),
                19904,
                json!({"id":27,"srv_id":"ns_300","combat_type":31,"type":1}),
            ),
        ] {
            assert_eq!(action.command(), command);
            assert_eq!(action.values().unwrap(), values);
            assert!(codec.encode(command, &values).is_ok());
            assert_eq!(
                serde_json::from_str::<FreeAction>(&action.key().unwrap()).unwrap(),
                action
            );
        }
        for action in [
            FreeAction::SevenGoalTask(0, 211),
            FreeAction::SevenGoalTask(2, 0),
            FreeAction::SevenGoalLevel(0, 1),
            FreeAction::SevenGoalLevel(2, u16::MAX),
            FreeAction::EliteRank(1),
            FreeAction::EliteRank(u32::MAX),
            FreeAction::ReplayLike(crate::free_rewards::ReplayTarget {
                id: 0,
                srv_id: "ns_300".into(),
                combat_type: 31,
            }),
            FreeAction::ReplayCollect(crate::free_rewards::ReplayTarget {
                id: 1,
                srv_id: "".into(),
                combat_type: 31,
            }),
        ] {
            assert!(action.values().is_err(), "{action:?}");
        }
    }
    #[test]
    fn pending_survives_restart_and_new_day_but_does_not_block_unrelated_rewards() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let permit = journal
            .reserve(
                &identity(),
                FreeAction::DailyGift,
                "daily",
                NOW,
                &json!({"status":0}),
            )
            .unwrap();
        drop(permit);
        let reopened = Journal::new(&path);
        assert!(reopened
            .reserve(
                &identity(),
                FreeAction::DailyGift,
                "daily",
                NOW + 86400,
                &json!({"status":0})
            )
            .is_err());
        assert!(reopened.ensure_clear(&identity(), "dailygift").is_err());
        assert!(reopened.ensure_clear(&identity(), "goldtouch").is_ok());
    }
    #[test]
    fn cancellation_preserves_audit_and_invalid_inputs_do_not_create_a_store() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        assert!(journal.ensure_clear(&identity(), "dailygift").is_ok());
        assert!(!path.exists());
        assert!(journal
            .reserve(
                &identity(),
                FreeAction::OnlineTier(13),
                "daily",
                NOW,
                &json!({"status":0})
            )
            .is_err());
        assert!(journal
            .reserve(&identity(), FreeAction::DailyGift, "daily", NOW, &json!({}))
            .is_err());
        assert!(!path.exists());
        let mut permit = journal
            .reserve(
                &identity(),
                FreeAction::DailyGift,
                "daily",
                NOW,
                &json!({"status":0}),
            )
            .unwrap();
        assert!(permit.confirm(&json!({"status":1})).is_err());
        permit.cancel_unsent().unwrap();
        assert!(permit.cancel_unsent().is_err());
        assert!(journal.ensure_clear(&identity(), "dailygift").is_ok());
        let db = Connection::open(path).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM free_reward_receipts WHERE state='not_sent'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }
    #[test]
    fn concurrent_reservations_cannot_issue_two_permits() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let attempts = (0..2)
            .map(|_| {
                let journal = journal.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    journal
                        .reserve(
                            &identity(),
                            FreeAction::PointGold,
                            "refresh-1-used-0",
                            NOW,
                            &json!({"num":0}),
                        )
                        .is_ok()
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(
            attempts
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .filter(|ok| *ok)
                .count(),
            1
        );
        // The first successful permit is deliberately dropped without cancellation.
        assert!(journal.ensure_clear(&identity(), "online").is_ok());
    }

    #[test]
    fn prepared_live_permit_can_cancel_only_before_transport_handoff() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
        let mut permit = journal
            .reserve(
                &identity(),
                FreeAction::DailyGift,
                "prepared-cancel",
                NOW,
                &json!({"status":0}),
            )
            .unwrap();
        assert!(permit.cancel_prepared_unsent().is_err());
        permit.prepare_send(NOW).unwrap();
        assert!(permit.prepare_send(NOW).is_err());
        assert!(permit.cancel_unsent().is_err());
        assert!(permit.confirm(&json!({"status":1})).is_err());
        assert!(permit.reject(&json!({"code":0})).is_err());
        assert!(journal.ensure_clear(&identity(), "dailygift").is_err());
        permit.cancel_prepared_unsent().unwrap();
        assert!(permit.cancel_prepared_unsent().is_err());
        assert!(journal.ensure_clear(&identity(), "dailygift").is_ok());
        let db = Connection::open(&journal.path).unwrap();
        let (state, after): (String, String) = db
            .query_row(
                "SELECT state,after_json FROM free_reward_receipts WHERE id=?",
                [&permit.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, "not_sent");
        assert_eq!(
            serde_json::from_str::<Value>(&after).unwrap()["reason"],
            "live-prepared-cancelled-before-transport"
        );
    }

    #[test]
    fn crashed_prepared_permit_stays_attempted_across_restart_and_day() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let before = json!({"status":0,"synthetic":"prepared-crash"});
        let mut permit = journal
            .reserve(
                &identity(),
                FreeAction::DailyGift,
                "prepared-crash",
                NOW,
                &before,
            )
            .unwrap();
        permit.prepare_send(NOW).unwrap();
        drop(permit);
        let reopened = Journal::new(&path);
        assert!(reopened.ensure_clear(&identity(), "dailygift").is_err());
        assert!(reopened
            .reserve(
                &identity(),
                FreeAction::DailyGift,
                "next-cycle",
                NOW + 86400,
                &json!({"status":0}),
            )
            .is_err());
        let db = Connection::open(path).unwrap();
        let (state, raw, after): (String, String, Option<String>) = db
            .query_row(
                "SELECT state,before_json,after_json FROM free_reward_receipts",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(state, "attempted");
        assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), before);
        assert!(after.is_none());
    }

    async fn send_fixture(
        journal: &Journal,
        acknowledge: bool,
        cancel_before: bool,
    ) -> (Permit, Result<Packet, String>) {
        use std::sync::Arc;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            if cancel_before {
                let mut byte = [0];
                assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
                return;
            }
            for expected in [1197, 23607] {
                let len = stream.read_u32().await.unwrap();
                let mut bytes = vec![0; len as usize];
                stream.read_exact(&mut bytes).await.unwrap();
                assert_eq!(u16::from_be_bytes([bytes[0], bytes[1]]), expected);
                if expected == 23607 {
                    assert_eq!(&bytes[2..], &[1]);
                }
            }
            if acknowledge {
                let codec = Codec::new(crate::PROTOCOL).unwrap();
                let body = crate::codec::encode_fields(
                    &codec.schema.recv["23607"],
                    &json!({"code":1,"id":1}),
                    0,
                )
                .unwrap();
                stream
                    .write_all(&crate::codec::frame(23607, &body).unwrap())
                    .await
                    .unwrap();
                let mut byte = [0];
                assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
            }
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        if cancel_before {
            cancel.cancel();
        }
        let mut permit = journal
            .reserve(
                &identity(),
                FreeAction::PointGold,
                "refresh-1-used-0",
                NOW,
                &json!({"num":0}),
            )
            .unwrap();
        let result = permit.send(&session, NOW, &cancel).await;
        session.close().await;
        server.await.unwrap();
        (permit, result)
    }
    #[tokio::test]
    async fn acknowledgment_alone_is_not_confirmation_and_permission_is_single_use() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
        let (mut permit, result) = send_fixture(&journal, true, false).await;
        assert!(result.is_ok());
        assert!(journal.ensure_clear(&identity(), "goldtouch").is_err());
        assert!(permit.cancel_unsent().is_err());
        assert!(permit.cancel_prepared_unsent().is_err());
        permit.confirm(&json!({"num":1,"ackId":1})).unwrap();
        assert!(journal.ensure_clear(&identity(), "goldtouch").is_ok());
        assert!(permit.confirm(&json!({"num":1})).is_err());
        assert!(journal
            .reserve(
                &identity(),
                FreeAction::PointGold,
                "refresh-1-used-0",
                NOW,
                &json!({"num":0})
            )
            .is_err());
        assert!(journal
            .reserve(
                &identity(),
                FreeAction::PointGold,
                "refresh-1-used-1",
                NOW,
                &json!({"num":1})
            )
            .is_ok());
    }
    #[tokio::test]
    async fn readonly_resolution_keeps_original_attempt_and_an_independent_audit() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let (permit, result) = send_fixture(&journal, true, false).await;
        assert!(result.is_ok());
        drop(permit);
        let pending = journal.pending_point(&identity()).unwrap().unwrap();
        assert_eq!(pending.before, json!({"num":0}));
        journal
            .confirm_point_observation(
                &identity(),
                &pending,
                &json!({"first":{"num":1},"second":{"num":1}}),
            )
            .unwrap();
        assert!(journal.pending_point(&identity()).unwrap().is_none());
        assert!(journal
            .confirm_point_observation(&identity(), &pending, &json!({"first":{"num":1}}))
            .is_err());
        let db = Connection::open(path).unwrap();
        assert_eq!(
            db.query_row(
                "SELECT COUNT(*) FROM free_reward_resolution WHERE original_state='attempted'",
                [],
                |r| r.get::<_, usize>(0)
            )
            .unwrap(),
            1
        );
        assert_eq!(
            db.query_row("SELECT before_json FROM free_reward_receipts", [], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
            "{\"num\":0}"
        );
    }
    #[tokio::test]
    async fn eof_after_send_remains_blocked_and_definite_not_sent_keeps_an_audit() {
        for cancelled in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("receipts.sqlite3");
            let journal = Journal::new(&path);
            let (permit, result) = send_fixture(&journal, false, cancelled).await;
            assert!(result.is_err());
            drop(permit);
            assert_eq!(
                Journal::new(&path)
                    .ensure_clear(&identity(), "goldtouch")
                    .is_ok(),
                cancelled
            );
            let db = Connection::open(path).unwrap();
            let state: String = db
                .query_row("SELECT state FROM free_reward_receipts", [], |r| r.get(0))
                .unwrap();
            assert_eq!(state, if cancelled { "not_sent" } else { "attempted" });
        }
    }
    #[tokio::test]
    async fn guarded_permit_refusal_and_native_handoff_keep_distinct_durable_states() {
        use std::sync::Arc;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        for (changed_role, fail_not_sent_save, refresh_at_handoff) in [
            (false, false, false), (true, false, false), (true, true, false), (false, false, true),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let journal = Journal::new(&folder.path().join("receipts.sqlite3"));
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let codec = Codec::new(crate::PROTOCOL).unwrap();
                let mut role: Value = codec.schema.recv["10301"]
                    .iter()
                    .map(|field| {
                        (
                            field.name.clone(),
                            match field.kind.as_str() {
                                "string" => json!(""),
                                "array" => json!([]),
                                _ => json!(0),
                            },
                        )
                    })
                    .collect();
                role["rid"] = json!(7);
                role["srv_id"] = json!("ns_300");
                role["name"] = json!("Guard Fixture");
                let frame = |command: u16, value: &Value| {
                    crate::codec::frame(
                        command,
                        &crate::codec::encode_fields(
                            &codec.schema.recv[&command.to_string()],
                            value,
                            0,
                        )
                        .unwrap(),
                    )
                    .unwrap()
                };
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
                stream.read_exact(&mut preamble).await.unwrap();
                let mut calls = vec![];
                let mut clock_requests = 0;
                while let Ok(size) = stream.read_u32().await {
                    let mut bytes = vec![0; size as usize];
                    stream.read_exact(&mut bytes).await.unwrap();
                    let command = u16::from_be_bytes([bytes[0], bytes[1]]);
                    calls.push(command);
                    let reply = match command {
                        1197 => continue,
                        1199 => {
                            stream.write_all(&frame(10301, &role)).await.unwrap();
                            clock_requests += 1;
                            json!({"time":if refresh_at_handoff && clock_requests > 1 {NOW + 6} else {NOW}})
                        }
                        21008 => {
                            role["rid"] = json!(8);
                            let mut bytes = frame(21008, &json!({"status":0}));
                            bytes.extend(frame(10301, &role));
                            stream.write_all(&bytes).await.unwrap();
                            continue;
                        }
                        23607 => {
                            assert!(!changed_role, "guarded refusal must precede mutation");
                            assert_eq!(&bytes[2..], &[1]);
                            json!({"code":1,"id":1})
                        }
                        _ => panic!("unexpected guarded-permit command {command}"),
                    };
                    stream.write_all(&frame(command, &reply)).await.unwrap();
                }
                calls
            });
            let cancel = CancellationToken::new();
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let session = Session::connect(
                address,
                Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
                &cancel,
            )
            .await
            .unwrap();
            session
                .request(
                    &codec,
                    RequestSpec {
                        command: 1199,
                        expected: 1199,
                        effect: Effect::ReadOnly,
                        timeout: Duration::from_secs(2),
                    },
                    &json!({}),
                    &cancel,
                )
                .await
                .unwrap();
            let role = crate::login::gateway::Role {
                rid: 7,
                server_id: "ns_300".into(),
                name: "Guard Fixture".into(),
                level: 1,
            };
            let scope = crate::run_scope::RunScope::new(&session, &role, NOW).unwrap();
            let guard = scope
                .prepare(
                    &session,
                    &crate::run_scope::Constraints::role_day(),
                    &cancel,
                )
                .await
                .unwrap();
            let mut permit = journal
                .reserve(
                    &identity(),
                    FreeAction::PointGold,
                    "guarded-fixture",
                    NOW,
                    &json!({"num":0}),
                )
                .unwrap();
            permit.prepare_send(NOW).unwrap();
            if fail_not_sent_save {
                Connection::open(&journal.path)
                    .unwrap()
                    .execute_batch(
                        "CREATE TRIGGER refuse_not_sent BEFORE UPDATE ON free_reward_receipts
                         WHEN NEW.state='not_sent'
                         BEGIN SELECT RAISE(ABORT,'fixture not-sent save refused'); END;",
                    )
                    .unwrap();
            }
            if changed_role {
                session
                    .request(
                        &codec,
                        RequestSpec {
                            command: 21008,
                            expected: 21008,
                            effect: Effect::ReadOnly,
                            timeout: Duration::from_secs(2),
                        },
                        &json!({}),
                        &cancel,
                    )
                    .await
                    .unwrap();
            }
            if refresh_at_handoff {
                tokio::time::pause();
                tokio::time::advance(Duration::from_secs(6)).await;
                tokio::time::resume();
            }
            let result = permit
                .send_prepared_guarded(&session, &guard, &cancel)
                .await;
            if changed_role {
                assert!(result.unwrap_err().not_sent);
                assert!(permit.confirm(&json!({"num":1})).is_err());
                assert!(permit.reject(&json!({"code":0})).is_err());
                assert!(permit
                    .send_prepared_guarded(&session, &guard, &cancel)
                    .await
                    .is_err());
                assert_eq!(
                    journal.ensure_clear(&identity(), "goldtouch").is_ok(),
                    !fail_not_sent_save
                );
            } else {
                assert!(result.is_ok(), "{result:?}");
                assert!(journal.ensure_clear(&identity(), "goldtouch").is_err());
                assert!(permit
                    .send_prepared_guarded(&session, &guard, &cancel)
                    .await
                    .is_err());
                permit.confirm(&json!({"num":1})).unwrap();
            }
            session.close().await;
            let calls = server.await.unwrap();
            let database = Connection::open(&journal.path).unwrap();
            let (state, before, after): (String, String, Option<String>) = database
                .query_row(
                    "SELECT state,before_json,after_json FROM free_reward_receipts",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .unwrap();
            assert_eq!(before, "{\"num\":0}");
            assert_eq!(
                state,
                if fail_not_sent_save {
                    "attempted"
                } else if changed_role {
                    "not_sent"
                } else {
                    "confirmed"
                }
            );
            assert_eq!(
                calls.iter().filter(|command| **command == 23607).count(),
                usize::from(!changed_role)
            );
            if refresh_at_handoff {
                assert_eq!(calls, [1197, 1199, 1197, 1199, 1197, 23607]);
            } else if changed_role {
                assert_eq!(calls, [1197, 1199, 1197, 21008]);
                if fail_not_sent_save {
                    assert!(after.is_none());
                } else {
                    assert!(
                        serde_json::from_str::<Value>(&after.unwrap()).unwrap()["wireScope"]
                            .is_object()
                    );
                }
            }
        }
    }
    #[test]
    fn corrupt_receipts_are_not_reset_or_interpreted_as_empty() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("receipts.sqlite3");
        let journal = Journal::new(&path);
        let mut permit = journal
            .reserve(
                &identity(),
                FreeAction::DailyGift,
                "daily",
                NOW,
                &json!({"status":0}),
            )
            .unwrap();
        permit.cancel_unsent().unwrap();
        Connection::open(&path)
            .unwrap()
            .execute("UPDATE free_reward_receipts SET state='broken'", [])
            .unwrap();
        assert!(journal.ensure_clear(&identity(), "dailygift").is_err());
        assert!(journal
            .reserve(
                &identity(),
                FreeAction::DailyGift,
                "daily",
                NOW + 86400,
                &json!({"status":0})
            )
            .is_err());
        assert_eq!(
            Connection::open(path)
                .unwrap()
                .query_row("SELECT state FROM free_reward_receipts", [], |r| r
                    .get::<_, String>(0))
                .unwrap(),
            "broken"
        );
    }
}

#[cfg(test)]
#[path = "receipts/hotel_date_fixture03.rs"]
pub(crate) mod hotel_date_fixture03;

pub(crate) struct IdleTerminalInput{
    journal:Journal,id:String,identity:String,action:String,cycle:String,day:i64,before:String,nonce:crate::assets::SessionNonce,
    custody:std::sync::Arc<crate::settings::daily_complete::FreeJournalCustody>,
}
pub(crate) struct ConfirmedIdleTerminal{original:IdleTerminalInput,after:String}
impl Permit{
    pub(crate) fn original_idle_terminal_input(&self,before:&Value,cycle:&str,nonce:crate::assets::SessionNonce,custody:std::sync::Arc<crate::settings::daily_complete::FreeJournalCustody>)->Result<IdleTerminalInput,String>{
        if self.action!=FreeAction::IdleReward||self.journal.composite.is_some()||self.attempted||self.handed_to_transport||self.finished||custody.path()!=self.journal.path{return Err("Foreign original idle receipt input".into());}custody.current()?;
        // Historical idle result custody never grants a new wire Permit. Its
        // original same-row/free-file checks must survive a later legitimate
        // first economic DB creation by another original DAILY producer.
        let input=IdleTerminalInput{journal:Journal{path:self.journal.path.clone(),daily:None,composite:None,role_aliases:self.journal.role_aliases.clone(),cross:None,helper_economic:self.journal.helper_economic.clone()},id:self.id.clone(),identity:self.identity.clone(),action:self.action.key()?,cycle:cycle.into(),day:self.day,before:proof(before)?,nonce,custody};
        input.require_row("reserved",None)?;Ok(input)
    }
    pub(crate) fn confirm_idle_terminal_original(
        &mut self,
        input: IdleTerminalInput,
        after: &Value,
    ) -> Result<std::sync::Arc<ConfirmedIdleTerminal>, String> {
        if self.finished || !self.attempted || !self.handed_to_transport
            || self.action != FreeAction::IdleReward || self.id != input.id
            || self.identity != input.identity || self.action.key()? != input.action
            || self.day != input.day || self.journal.path != input.journal.path
        {
            return Err("Original idle permit has no exact attempted owner".into());
        }
        let after = proof(after)?;
        let before: Value = serde_json::from_str(&input.before).map_err(|_| error())?;
        crate::free_rewards::validate_idle_terminal_raw(&before, &serde_json::from_str(&after).map_err(|_| error())?)?;
        {
            #[cfg(test)]
            let _entry = idle_confirm_wait_fixture::enter(&self.journal.path)?;
            self.journal.database(|db| {
                #[cfg(test)]
                idle_confirm_wait_fixture::locked(&self.journal.path, db)?;
                // This is the Connection holding the actual IMMEDIATE transaction.
                // Read original custody and raw fields before writing any terminal.
                input.require_row_locked(db, "attempted", None)?;
                let changed = db.execute(
                    "UPDATE free_reward_receipts SET state='confirmed',after_json=?,updated=?
                     WHERE id=? AND identity=? AND action=? AND task='hangji'
                     AND cycle=? AND day=? AND before_json=? AND state='attempted' AND after_json IS NULL",
                    params![after, chrono::Utc::now().timestamp(), input.id,
                        input.identity, input.action, input.cycle, input.day, input.before],
                ).map_err(|_| error())?;
                if changed != 1 {
                    return Err("Original idle attempted row changed; not confirmed".into());
                }
                // Keep the original physical file bound through COMMIT as well.
                input.require_custody()
            })?;
        }
        self.finished = true;
        if let Some(track) = &self.journal.daily {
            track.transition_committed(&self.id, "attempted", "confirmed", Some(after.clone()))?;
        }
        let terminal = std::sync::Arc::new(ConfirmedIdleTerminal { original: input, after });
        terminal.require_original()?;
        Ok(terminal)
    }
}
impl IdleTerminalInput{
    fn require_custody(&self) -> Result<(), String> {
        if self.custody.path() != self.journal.path {
            return Err("Idle original journal changed".into());
        }
        self.custody.current()
    }
    fn require_row_locked(&self, db: &Connection, state: &str, after: Option<&str>) -> Result<(), String> {
        if db.is_autocommit() {
            return Err("Original idle comparison requires the held transaction".into());
        }
        self.require_custody()?;
        Journal::validate_result_history_rows(db, &self.identity)?;
        let row: (String, String, String, String, String, i64, String, String, Option<String>) = db.query_row(
            "SELECT id,identity,action,task,cycle,day,before_json,state,after_json FROM free_reward_receipts WHERE id=?",
            [&self.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?, row.get(8)?)),
        ).map_err(|_| error())?;
        if row != (self.id.clone(), self.identity.clone(), self.action.clone(), "hangji".into(),
            self.cycle.clone(), self.day, self.before.clone(), state.into(), after.map(str::to_owned))
        {
            return Err("Original idle terminal whole row changed".into());
        }
        self.require_custody()
    }
    fn require_row(&self, state: &str, after: Option<&str>) -> Result<(), String> {
        self.require_custody()?;
        self.journal.database(|db| self.require_row_locked(db, state, after))?;
        self.require_custody()
    }
}
impl ConfirmedIdleTerminal{
    pub(crate) fn require_original(&self)->Result<(),String>{
        let before:Value=serde_json::from_str(&self.original.before).map_err(|_|error())?;let after:Value=serde_json::from_str(&self.after).map_err(|_|error())?;
        crate::free_rewards::validate_idle_terminal_raw(&before,&after)?;self.original.require_row("confirmed",Some(&self.after))
    }
    pub(crate) fn identity(&self)->&str{&self.original.identity}
    pub(crate) fn nonce(&self)->crate::assets::SessionNonce{self.original.nonce}
}

#[path="receipts/free_journal_replacement.rs"]
pub(crate) mod replacement;

#[cfg(test)]
#[path="receipts/idle_confirm_wait_fixture.rs"]
pub(crate) mod idle_confirm_wait_fixture;

impl Journal{
    pub(crate) fn replacement_guard_for_settings(settings:&Path)->Result<Option<FreeRewardReplacementGuard>,String>{
        crate::settings::Store::new(settings.to_owned()).reward_replacement_fence()
    }
    fn validate_composite_schema(db:&Connection)->Result<(),String>{
        let normalize=|sql:&str|sql.split_whitespace().collect::<String>().to_ascii_uppercase().replace("IFNOTEXISTS","");
        let objects=db.prepare("SELECT name,type,sql FROM sqlite_master WHERE name='free_reward_receipts' COLLATE NOCASE").map_err(|_|error())?
            .query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?))).map_err(|_|error())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;
        const TABLE:&str="CREATE TABLE free_reward_receipts (id TEXT PRIMARY KEY, identity TEXT NOT NULL, task TEXT NOT NULL, action TEXT NOT NULL,cycle TEXT NOT NULL, day INTEGER NOT NULL, state TEXT NOT NULL, before_json TEXT NOT NULL,after_json TEXT, created INTEGER NOT NULL, updated INTEGER NOT NULL)";
        if objects.len()!=1||objects[0].0!="free_reward_receipts"||objects[0].1!="table"||normalize(&objects[0].2)!=normalize(TABLE){return Err(error());}
        let triggers:u32=db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND tbl_name='free_reward_receipts'",[],|row|row.get(0)).map_err(|_|error())?;
        let indexes=db.prepare("PRAGMA index_list(free_reward_receipts)").map_err(|_|error())?.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,bool>(2)?,row.get::<_,String>(3)?,row.get::<_,bool>(4)?))).map_err(|_|error())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;
        let expected=[("sqlite_autoindex_free_reward_receipts_1".into(),true,"pk".into(),false),("free_reward_identity_task".into(),false,"c".into(),false)];
        if triggers!=0||indexes.len()!=expected.len()||expected.iter().any(|row|!indexes.contains(row)){return Err(error());}
        let sql:String=db.query_row("SELECT sql FROM sqlite_master WHERE type='index' AND name='free_reward_identity_task'",[],|row|row.get(0)).map_err(|_|error())?;
        if normalize(&sql)!=normalize("CREATE INDEX free_reward_identity_task ON free_reward_receipts(identity,task)"){return Err(error());}Ok(())
    }
    fn check_connection_for_composite_send(db:&Connection,identity:&str,task:&str,own:Option<&festivalclaim::CompositeWriteOwner>)->Result<(),String>{Self::check_for_composite_send(db,identity,task,own)}
    pub(crate) fn with_role_aliases(&self,aliases:crate::accounts::RewardRoleAliases)->Result<Self,String>{
        aliases.current()?;if self.role_aliases.is_some(){return Err("重复奖励角色alias绑定".into());}
        Ok(Self{path:self.path.clone(),daily:self.daily.clone(),composite:self.composite.clone(),role_aliases:Some(aliases),helper_economic:self.helper_economic.clone(),cross:self.cross.clone()})
    }
    pub(crate) fn with_composite(&self,track:std::sync::Arc<festivalclaim::CompositeTrack>)->Result<Self,String>{
        if self.daily.is_some()||self.composite.is_some()||track.path()!=self.path{return Err("奖励journal已有原步骤所有者或路径不一致".into());}
        track.current()?;track.bind_cross(self.cross.clone())?;let aliases=track.scope().admission().aliases().clone();aliases.current()?;
        Ok(Self{path:self.path.clone(),daily:None,composite:Some(track),role_aliases:Some(aliases),cross:self.cross.clone(),helper_economic:self.helper_economic.clone()})
    }
    fn check_same_role(&self,db:&Transaction<'_>,identity:&str,task:&str)->Result<(),String>{
        self.check_same_role_with_approval(db, identity, task, false)
    }
    fn check_same_role_with_approval(&self,db:&Transaction<'_>,identity:&str,task:&str,full_approval:bool)->Result<(),String>{
        if full_approval {
            Self::validate_result_history_rows(db, identity)?;
            if let Some(aliases)=&self.role_aliases{aliases.current()?;let identities=aliases.identities()?;
                if !identities.contains(identity){return Err("奖励角色不属于原账号库同角色排除范围".into());}
                for alias in identities{if alias!=identity{Self::validate_result_history_rows(db, alias)?;}}
            }
            return Ok(());
        }
        Self::check(db,identity,task)?;
        if let Some(aliases)=&self.role_aliases{aliases.current()?;let identities=aliases.identities()?;
            if !identities.contains(identity){return Err("奖励角色不属于原账号库同角色排除范围".into());}
            for alias in identities{if alias!=identity{Self::check(db,alias,task)?;}}
        }Ok(())
    }
    fn confirmed_same_role(&self,db:&Transaction<'_>,identity:&str,action:&str,cycle:&str,day:i64)->Result<i64,String>{
        let mut identities=std::collections::BTreeSet::from([identity.to_owned()]);
        if let Some(aliases)=&self.role_aliases{aliases.current()?;identities.extend(aliases.identities()?.iter().cloned());}
        let mut result=0i64;for identity in identities{
            let count:i64=db.query_row("SELECT COUNT(*) FROM free_reward_receipts WHERE identity=? AND action=? AND cycle=? AND day=? AND state='confirmed'",
                params![identity,action,cycle,day],|row|row.get(0)).map_err(|_|error())?;result=result.checked_add(count).ok_or_else(error)?;
        }Ok(result)
    }
    fn database_composite_not_sent<T>(&self,owner:&festivalclaim::CompositeWriteOwner,operation:impl FnOnce(&Transaction<'_>)->Result<T,String>)->Result<T,String>{
        let track=self.composite.as_ref().ok_or("原活动结果track缺失")?;track.result_custody(owner)?;
        crate::accounts::no_redirect(&self.path).map_err(|_|error())?;
        let mut db=Connection::open_with_flags(&self.path,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|error())?;
        db.busy_timeout(crate::run_scope::live_window(5, 30)).map_err(|_|error())?;db.pragma_update(None,"synchronous","FULL").map_err(|_|error())?;
        let tx=db.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|_|error())?;track.result_custody(owner)?;owner.verify_canonical_row(&tx)?;
        let result=operation(&tx)?;track.result_custody(owner)?;tx.commit().map_err(|_|error())?;Ok(result)
    }
}

pub(crate) type FreeRewardReplacementGuard= replacement::Fence;

impl Journal{
    pub(crate) fn replacement_identity_for_settings(settings:&Path)->Result<Value,String>{
        let settings=std::path::absolute(settings).map_err(|_|error())?;let parent=settings.parent().ok_or_else(error)?;
        crate::accounts::no_redirect(parent).map_err(|_|error())?;
        if !parent.try_exists().map_err(|_|error())?{return Ok(json!({"parentExists":false,"path":parent.join("free-rewards-v1.sqlite3")}));}
        crate::settings::daily_complete::FreeJournalCustody::capture(&parent.join("free-rewards-v1.sqlite3"))?.physical_identity()
    }
}

#[path="receipts/ordinary_free_owner.rs"]pub(crate) mod ordinary;

#[path="receipts/helper_boundary.rs"]pub(crate) mod helper_boundary;

#[path="receipts/blackshop_fence.rs"]
pub(crate) mod blackshop_fence;

#[cfg(all(test,windows))]
#[path="receipts/blackshop_r3_sql_observer.rs"]
pub(crate) mod blackshop_r3_sql_observer;
#[path="receipts/guildsecret_cross.rs"]mod guildsecret_cross;

#[path="receipts/interstellar_cross.rs"]mod interstellar_cross;
#[path="receipts/shop_purchase_fence.rs"]pub(crate) mod shop_purchase_fence;

#[path="receipts/home_progression_fence.rs"]pub(crate) mod home_progression_fence;

#[path="receipts/guild_modes_fence.rs"]pub(crate) mod guild_modes_fence;
pub(crate) struct PointGoldTerminal{journal:Journal,id:String,identity:String,cycle:String,day:i64,before:String,after:String,nonce:crate::assets::SessionNonce}
impl Permit{pub(crate) fn point_gold_terminal(&self,nonce:crate::assets::SessionNonce)->Result<PointGoldTerminal,String>{if self.action!=FreeAction::PointGold||!self.finished{return Err("Original free point-gold permit not confirmed".into());}let after=self.journal.database(|db|{Journal::validate_result_history_rows(db,&self.identity)?;db.query_row("SELECT after_json FROM free_reward_receipts WHERE id=? AND identity=? AND state='confirmed'",params![self.id,self.identity],|r|r.get::<_,String>(0)).map_err(|_|error())})?;let value=PointGoldTerminal{journal:self.journal.clone(),id:self.id.clone(),identity:self.identity.clone(),cycle:self.cycle.clone(),day:self.day,before:self.before.clone(),after,nonce};value.proof(&self.identity,nonce)?;Ok(value)}}
impl PointGoldTerminal{pub(crate) fn proof(&self,identity:&str,nonce:crate::assets::SessionNonce)->Result<Value,String>{if self.identity!=identity||self.nonce!=nonce{return Err("Foreign original point-gold terminal".into());}self.journal.database(|db|{Journal::validate_result_history_rows(db,identity)?;let row:(String,String,String,i64,String,String,String)=db.query_row("SELECT task,action,cycle,day,state,before_json,after_json FROM free_reward_receipts WHERE id=? AND identity=?",params![self.id,identity],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).map_err(|_|error())?;if row!=("goldtouch".into(),serde_json::to_string(&FreeAction::PointGold).map_err(|_|error())?,self.cycle.clone(),self.day,"confirmed".into(),self.before.clone(),self.after.clone()){return Err(error());}serde_json::from_str(&self.after).map_err(|_|error())})}}


pub(crate) fn validate_transfer_database(db:&Transaction<'_>)->Result<(),String>{
 replacement::validate_transfer(db)?;guildwar_box::validate_transfer(db)?;hotel_date::validate_transfer(db)?;gift_codes::validate_transfer(db)?;Ok(())
}
