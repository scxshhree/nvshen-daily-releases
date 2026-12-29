//! Typed task entry points. No frontend-supplied command numbers or effect flags.
use crate::{
    login::gateway::{valid_assets, Role},
    run_scope::{Constraints, RunScope},
    transport::Session,
};
use serde::Serialize;
#[cfg(test)]
use serde_json::json;
use serde_json::Value;
use tokio_util::sync::CancellationToken;
#[cfg(all(test,windows))]
#[path="recruit_entry180_fixture.rs"]
pub(crate) mod recruit_entry180_fixture;

pub const ENABLED: &[&str] = &[
    "resources",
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
    "vipgift",
    "gapscan",
    "bag",
    "friendenergy",
    "dramabox",
    "hallows",
    "shops",
    "hangji",
    "lucky",
    "eliteclaim",
    "actdaily",
    "actchest",
    "7goal",
    "7goallev",
    "vediolike",
    "pvp",
    "homepet",
    "ts",
    "festival",
    "orderact",
    "giftcode",
    "donate",
    "tower",
    "equipmake",
    "dailytask",
    "date",
    "fastcombat",
    "battlepass",
    "dispatch",
    "stonedun",
    "arena",
    "usegift",
    "guildboss",
    "guildbox",
    "crossarena",
    "interstellar",
    "labyrinth",
    "crossladder",
    "stargodup",
    "wish",
    "trial",
    "training",
    "exchange",
    "mallbuy",
    "mallbuy_daily",
    "arenateam",
    "arenamany",
    "practise",
    "primus",
    "heaven",
    "element",
    "bossrealm",
    "helper",
    "blackshop",
    "guildsecret",
    "gemrealm",
    "elitematch",
    "homeworld",
    "halidom",
    "yanfu",
    "act_weekly","act_biweekly","act_daily","act_perm","act_other","reset_daily","reset_2day","reset_3day","reset_weekly","reset_biweekly","reset_season",
    "recruit","endless2","sweep","festivalclaim","endless",
    "heavenruins",
    "actclaim",
    "starup",
    "chains","valentine","totem",
    // Preserve the historical fixture without registering it in shipped builds.
    #[cfg(test)]
    "guildrace",
    "guildwar",
    "actchain",
];

pub(crate) fn daily_task_ids() -> std::collections::BTreeSet<u32> {
    static DAILY_TASK_IDS: std::sync::OnceLock<std::collections::BTreeSet<u32>> =
        std::sync::OnceLock::new();
    DAILY_TASK_IDS
        .get_or_init(|| {
            let parsed = serde_json::from_str::<Value>(include_str!(
                "../../../data/task-reward-contract.json"
            ))
            .ok()
            .and_then(|value| {
                value
                    .get("dailyIds")
                    .cloned()
                    .and_then(|raw| serde_json::from_value::<std::collections::BTreeSet<u32>>(raw).ok())
            })
            .unwrap_or_default();
            debug_assert!(!parsed.is_empty(), "daily task contract dailyIds must not be empty");
            parsed
        })
        .clone()
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub role: Role,
    pub generation: u64,
    pub resources: Option<Resources>,
    pub results: Vec<crate::free_rewards::ResultSummary>,
    pub remaining: Vec<String>,
    pub stop_reason: Option<String>,
    pub history_error: Option<String>,
    pub history_id: Option<String>,
    pub inventory: Option<crate::inventory::Snapshot>,
    #[serde(skip)]
    pub(crate) recruit180:Vec<crate::login::service::RecruitNativeFacts180>,
}

#[derive(Clone)]
pub struct Admission {
    pub journal_path: std::path::PathBuf,
    pub legacy_source: Option<std::path::PathBuf>,
    pub params: std::collections::BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug)]
pub struct RewardOptions {
    pub dry: bool,
    pub enabled: bool,
    pub maximum: u8,
    pub claim_upto: u16,
    pub claim_chest: bool,
}
impl RewardOptions {
    pub fn read_only() -> Self {
        Self {
            dry: true,
            enabled: true,
            maximum: 0,
            claim_upto: 100,
            claim_chest: false,
        }
    }
    pub fn from_saved(task: &str, params: &Value) -> Result<Self, String> {
        if task=="gemrealm"{return Err("宝石秘境需要原保存角色及专用原生准入".into());}
        if task=="blackshop" {return Err("黑市需要原保存账号、参数和专用交易准入".into());}
        if task=="crossarena" {return Err("跨服竞技需要原保存账号、参数和专用交易准入".into());}
        if matches!(task,"chains"|"valentine"|"totem"){return Err("多玩法合集、假面舞會及萬靈圖譜需要原保存账号、参数和原生准入".into());}
        if matches!(task,"practise"|"primus"){return Err("試煉之塔及名人堂需要原保存账号、参数和原生战斗准入".into());}
        if matches!(task,"trial"|"training"){return Err("試煉之境及訓練營需要原保存账号、参数和原生战斗准入".into());}
        if matches!(task,"arenateam"|"arenamany"){return Err("合縱連橫及多人擂臺需要原保存账号、参数和原生战斗准入".into());}
        if matches!(task,"exchange"|"mallbuy"|"mallbuy_daily"){return Err("商店购买需要原保存账号、参数和专用交易准入".into());}
        if matches!(task,"guildrace"|"guildwar"){return Err("公會副本和公會戰需要原保存账号、参数和专用准入".into());}
        if matches!(task,"homeworld"|"halidom"|"yanfu"){return Err("家園、徽章和閻浮寶樹需要原保存账号、参数和专用准入".into());}
        if task=="crossladder" {return Err("跨服天梯需要原保存账号、参数和专用交易准入".into());}
        if task=="actchain"{return Err("一条龙需要原已保存账号与完整设置".into());}
        if ["actclaim","starup"].contains(&task){return Err("独立活动需原已保存账号与专用来源".into());}
        if crate::cycle_groups::KEYS.contains(&task){return Err("周期分组需要原保存账号和专用准入".into());}
        if task=="elitematch" {return Err("跨服天梯需要原保存账号、参数和专用交易准入".into());}
        if matches!(task,"stargodup"|"wish") {return Err("星神殿 / 模因祈願需要原保存账号、设置和原生交易准入".into());}
        if task=="interstellar"{return Err("星際開拓需要原保存账号、参数和原生探索准入".into());}
        if task=="labyrinth"{return Err("隕落迷宮需要原保存账号、参数和原生探索准入".into());}
        if task=="guildboss" {return Err("Guildboss requires its original saved account/settings admission".into());}
        if task=="heaven" {return Err("Heaven requires original saved account/settings admission".into());}
        if task=="guildsecret" {return Err("公會秘境需要完整原始保存账号和设置准入".into());}
        if task=="bossrealm" {return Err("BOSS秘境需要完整原始保存账号和设置准入".into());}
        if matches!(task,"endless"|"endless2") {return Err("Endless requires original saved account/settings admission".into());}
        if task=="heavenruins" {return Err("Ruins requires original saved account/settings admission".into());}
        if task=="guildbox" {return Err("公會寶箱需要完整原始账号与设置准入".into());}
        if task=="element" {return Err("Element requires original saved account/settings admission".into());}
        if task=="helper" {return Err("小助手需要原始已保存账号和设置".into());}
        if task=="usegift" {return Err("自選禮包需要原始已保存账号和设置".into());}
        if task=="sweep" {return Err("副本掃蕩需要原始已保存账号和设置".into());}
        if task=="actclaim" {return Err("首次免费祈願需要原始保存账号及原始活动范围".into());}
        if task=="festivalclaim" {return Err("活動總領獎需要原始已保存账号、完整子参数和专用生产者".into());}
        if task=="arena" {
            return Err("Arena requires its original saved account/settings admission".into());
        }
        if task=="recruit" {
            return Err("Recruit requires its original saved account/settings admission".into());
        }
        if task == "stonedun" {
            return Err("Daily dungeons require their original saved account/settings admission".into());
        }
        if task == "dispatch" {
            return Err("Dispatch requires its original saved-plan admission".into());
        }
        if task == "battlepass" {
            return Err("Battlepass requires its original saved settings admission".into());
        }
        if task == "fastcombat" {
            return Err("Quick battle requires its original saved settings admission".into());
        }
        if task == "date" {
            return Err("Hotel dating requires its original saved settings admission".into());
        }
        if task == "dailytask" {
            return daily_submission::Options::from_original(Some(params))
                .map(|options| options.reward_options());
        }
        if matches!(task, "tower" | "fx_tower") {
            return Err("Tower requires its original saved-options admission".into());
        }
        let params = params
            .as_object()
            .ok_or("奖励任务参数不完整，请先保存参数")?;
        let boolean = |key: &str| {
            params
                .get(key)
                .and_then(Value::as_bool)
                .ok_or("奖励任务开关必须为明确的布尔值")
        };
        let maximum = if [
            "mainquest",
            "feat",
            "fund",
            "hallows",
            "lucky",
            "eliteclaim",
            "7goal",
            "7goallev",
        ]
        .contains(&task)
        {
            params
                .get("max_claim")
                .and_then(Value::as_u64)
                .filter(|value| *value <= 50)
                .ok_or("任务奖励每轮领取上限必须为0至50")? as u8
        } else {
            50
        };
        Ok(Self {
            dry: boolean("dry_run")?
                || maximum == 0
                || task == "vipgift"
                || (task == "hallows" && !boolean("submit")?)
                || (["lucky", "eliteclaim"].contains(&task) && !boolean("claim")?),
            enabled: if task == "goldtouch" {
                boolean("do_base")?
            } else if task == "hallows" {
                boolean("submit")?
            } else if ["lucky", "eliteclaim"].contains(&task) {
                boolean("claim")?
            } else {
                true
            },
            maximum,
            claim_upto: if task == "actbox" {
                params
                    .get("claim_upto")
                    .and_then(Value::as_u64)
                    .filter(|value| [50, 100, 150, 200, 9999].contains(value))
                    .ok_or("活躍度寶箱最高领取档位无效")? as u16
            } else {
                100
            },
            claim_chest: task == "actdaily" && boolean("claim_chest")?,
        })
    }
    pub(crate) fn receipt_tasks<'a>(&self, task: &'a str) -> Vec<&'a str> {
        match task {
            "dailytask" => vec!["mainquest"],
            "actdaily" if self.claim_chest => vec!["mainquest", "actbox"],
            "actdaily" => vec!["mainquest"],
            "actchest" => vec!["actbox"],
            _ => vec![task],
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resources {
    pub role: Role,
    pub generation: u64,
    pub observed_at: String,
    pub server_time: u32,
    pub sequence: u64,
    pub query_sequence: u64,
    pub source: &'static str,
    pub kind: &'static str,
    pub fields: Vec<ResourceField>,
    #[serde(skip)]
    pub(crate) assets: Value,
}

#[derive(Debug, Serialize)]
pub struct ResourceField {
    pub key: String,
    pub label: String,
    pub value: u64,
}

#[derive(serde::Deserialize)]
struct Label {
    key: String,
    label: String,
}

fn cached_resource_labels() -> Result<&'static [Label], String> {
    static RESOURCE_LABELS: std::sync::OnceLock<Result<Vec<Label>, String>> =
        std::sync::OnceLock::new();
    match RESOURCE_LABELS.get_or_init(|| {
        serde_json::from_str::<Vec<Label>>(include_str!("../../../data/resource-fields.json"))
            .map_err(|_| "资源名称目录不可用".to_string())
    }) {
        Ok(rows) => Ok(rows.as_slice()),
        Err(message) => Err(message.clone()),
    }
}

pub(crate) fn resource_fields(value: &Value) -> Result<Vec<ResourceField>, String> {
    if !valid_assets(value) {
        return Err("资产推送缺失或不完整，未使用旧余额".into());
    }
    let labels = cached_resource_labels()?;
    Ok(labels
        .iter()
        .filter_map(|row| {
            value
                .get(&row.key)?
                .as_u64()
                .map(|value| ResourceField {
                    key: row.key.clone(),
                    label: row.label.clone(),
                    value,
                })
        })
        .collect())
}

pub(crate) async fn resources(
    session: &Session,
    role: Role,
    generation: u64,
    cancel: &CancellationToken,
) -> Result<Resources, String> {
    let clock = session
        .observe_resource_clock(cancel)
        .await
        .map_err(|e| format!("资源时间核验失败：{e}"))?;
    let started = clock
        .server_time(session)
        .map_err(|cause| cause.to_string())?;
    let scope = RunScope::new(session, &role, started)?;
    let constraints = Constraints::role_day();
    scope
        .prepare(session, &constraints, cancel)
        .await
        .map_err(|cause| format!("资源角色核验失败：{cause}"))?;
    let packet = session
        .latest_assets()
        .await
        .ok_or("本次连接没有资产推送，未使用旧连接余额")?;
    let assets = packet.data.ok_or("资源推送未确认")?;
    if !session.is_connected() || cancel.is_cancelled() {
        return Err("资源查询连接已变化，未使用旧余额".into());
    }
    let fields = resource_fields(&assets)?;
    let clock = session
        .observe_clock(cancel)
        .await
        .map_err(|cause| format!("资源末态时间核验失败：{cause}"))?;
    let guard = scope
        .prepare(session, &constraints, cancel)
        .await
        .map_err(|cause| format!("资源末态角色或服务日已变化：{cause}"))?;
    let server_time = u32::try_from(
        guard
            .publication_time(session, &clock, cancel)
            .map_err(|cause| cause.to_string())?,
    )
    .map_err(|_| "当前服务端时间未确认")?;
    Ok(Resources {
        role,
        generation,
        observed_at: chrono::Utc::now().to_rfc3339(),
        server_time,
        sequence: packet.sequence,
        query_sequence: clock.sequence(),
        source: "sessionPush",
        kind: "queried",
        fields,
        assets,
    })
}

pub use crate::economic_callers::{ExecutionAdmission, ManualSpendItem};
pub use crate::gemrealm::GemShortcut;
#[path = "daily_submission_options.rs"]
pub(crate) mod daily_submission;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::Codec;
    #[test]
    fn reward_options_use_only_explicit_saved_booleans_and_never_enable_invalid_imports() {
        assert!(
            !RewardOptions::from_saved("dailygift", &json!({"dry_run":false}))
                .unwrap()
                .dry
        );
        assert!(
            RewardOptions::from_saved("online", &json!({"dry_run":true}))
                .unwrap()
                .dry
        );
        assert!(
            !RewardOptions::from_saved("goldtouch", &json!({"dry_run":false,"do_base":false}))
                .unwrap()
                .enabled
        );
        for bad in [
            json!({}),
            json!({"dry_run":null}),
            json!({"dry_run":1}),
            json!({"dry_run":"false"}),
        ] {
            assert!(RewardOptions::from_saved("online", &bad).is_err());
        }
        assert!(RewardOptions::from_saved("goldtouch", &json!({"dry_run":false})).is_err());
        for task in ["mainquest", "feat", "fund", "hallows"] {
            for bad in [
                json!({"dry_run":false}),
                json!({"dry_run":false,"max_claim":true}),
                json!({"dry_run":false,"max_claim":51}),
                json!({"dry_run":false,"max_claim":-1}),
            ] {
                assert!(RewardOptions::from_saved(task, &bad).is_err());
            }
            assert_eq!(
                RewardOptions::from_saved(
                    task,
                    &json!({"dry_run":false,"max_claim":0,"submit":true}),
                )
                .unwrap()
                .maximum,
                0
            );
        }
        for (dry, submit, maximum, preview) in [
            (false, true, 24, false),
            (true, true, 24, true),
            (false, false, 24, true),
            (false, true, 0, true),
        ] {
            let options = RewardOptions::from_saved(
                "hallows",
                &json!({"dry_run":dry,"submit":submit,"max_claim":maximum}),
            )
            .unwrap();
            assert_eq!(options.dry, preview);
            assert_eq!(options.enabled, submit);
            assert_eq!(options.maximum, maximum);
        }
        for bad in [
            json!({"dry_run":false,"max_claim":24}),
            json!({"dry_run":false,"max_claim":24,"submit":1}),
            json!({"dry_run":false,"max_claim":24,"submit":"false"}),
        ] {
            assert!(RewardOptions::from_saved("hallows", &bad).is_err());
        }
        for (dry, claim, maximum, preview) in [
            (false, true, 10, false),
            (true, true, 10, true),
            (false, false, 10, true),
            (false, true, 0, true),
        ] {
            let options = RewardOptions::from_saved(
                "lucky",
                &json!({"dry_run":dry,"claim":claim,"max_claim":maximum}),
            )
            .unwrap();
            assert_eq!(options.dry, preview);
            assert_eq!(options.enabled, claim);
        }
        for bad in [
            json!({"dry_run":false,"max_claim":10}),
            json!({"dry_run":false,"max_claim":10,"claim":1}),
            json!({"dry_run":false,"max_claim":51,"claim":true}),
        ] {
            assert!(RewardOptions::from_saved("lucky", &bad).is_err());
        }
    }
    #[test]
    fn every_enabled_reward_has_editable_saved_parameters() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();
        for task in ENABLED {
            if [
                "resources",
                "gapscan",
                "bag",
                "friendenergy",
                "shops",
                "vediolike",
            ]
            .contains(task)
            {
                continue;
            }
            let spec = &contract["params"][task];
            let params: serde_json::Map<String, Value> = spec["fields"]
                .as_array()
                .unwrap_or_else(|| panic!("missing parameter editor for {task}"))
                .iter()
                .map(|field| {
                    (
                        field["name"].as_str().unwrap().into(),
                        field["default"].clone(),
                    )
                })
                .collect();
            let params = Value::Object(params);
            let valid = match *task {
                "festival" => crate::free_rewards::FestivalOptions::from_saved(&params).is_ok(),
                "orderact" => crate::free_rewards::NewOrderOptions::from_saved(&params).is_ok(),
                "giftcode" => crate::giftcode_sources::Options::from_saved(&params).is_ok(),
                "homepet" => crate::free_rewards::HomePetOptions::from_saved(&params).is_ok(),
                "pvp" => crate::free_rewards::PvpOptions::from_saved(&params).is_ok(),
                "donate" => crate::economic_options::DonationOptions::parse(Some(&params)).is_ok(),
                "tower" => crate::tower::TowerOptions::parse(Some(&params)).is_ok(),
                "equipmake" => crate::economic_options::ValidatedEquipmentRoots::bundled()
                    .and_then(|roots| {
                        crate::economic_options::EquipmentOptions::parse(Some(&params), &roots)
                    })
                    .is_ok(),
                "dailytask" => daily_submission::Options::from_original(Some(&params)).is_ok(),
                "fastcombat" => crate::quickbattle::Options::parse(Some(&params)).is_ok(),
                "battlepass" => crate::battlepass::Options::parse(Some(&params)).is_ok(),
                "stonedun" => crate::stonedun::StonedunOptions::parse_normalized(&params).is_ok(),
                "arena" => crate::economic_callers::arena235::ArenaOptions315::parse(&params).is_ok(),
                "guildboss" => crate::guildboss::Options::parse(&params).is_ok(),
                "heaven" => crate::heaven::Options::parse(Some(&params)).is_ok(),
                "bossrealm"=>crate::bossrealm::Options::parse(&params).is_ok(),
                "helper"=>crate::helper::Options::parse(Some(&params)).is_ok(),
                "blackshop"=>crate::blackshop::Options::parse(Some(&params)).is_ok(),
                "guildsecret"=>crate::guildsecret::Options::parse(&params).is_ok(),
                "heavenruins" => crate::heaven::Options::parse_for_route(Some(&params),crate::heaven::Route::Ruins).is_ok(),
                "guildbox" => crate::guildbox::Options::parse(Some(&params)).is_ok(),
                "crossarena"=>crate::crossarena::Options::parse(Some(&params)).is_ok(),
                "arenateam"|"arenamany"=>crate::arena_team::Task::parse(task).and_then(|kind|crate::arena_team::Options::parse(kind,Some(&params))).is_ok(),
                "gemrealm"=>crate::gemrealm::effective(&params,None).and_then(|effective|crate::gemrealm::Options::parse(crate::gemrealm::Task::Gem,Some(&effective))).is_ok(),
                "crossladder"=>crate::crossladder::Options::parse(Some(&params)).is_ok(),
                "chains"|"valentine"|"totem"=>crate::additional_play::Options::parse(crate::additional_play::Task::parse(task).unwrap(),Some(&params)).is_ok(),
                "actchain"=>crate::actchain::Options::parse(&serde_json::json!({"actchain":params})).is_ok(),
                "actclaim"|"starup"=>crate::activity_entries::Options::parse(task,Some(&params)).is_ok(),
                key if crate::cycle_groups::KEYS.contains(&key)=>crate::cycle_groups::Options::parse(key,Some(&params)).is_ok(),
                "elitematch"=>crate::elitematch::Options::parse(Some(&params)).is_ok(),
                "practise"|"primus"=>crate::practise_primus::Options::parse(crate::practise_primus::Task::parse(task).unwrap(),Some(&params)).is_ok(),
                "exchange"|"mallbuy"|"mallbuy_daily"=>crate::shop_purchase::Options::for_task(task,Some(&params)).is_ok(),
                "guildrace"|"guildwar"=>crate::guild_modes::Options::for_task(task,Some(&params)).is_ok(),
                "homeworld"|"halidom"|"yanfu"=>crate::home_progression::Options::for_task(task,Some(&params)).is_ok(),
                "trial"|"training"=>crate::trial_training::Task::parse(task).and_then(|kind|crate::trial_training::Options::parse(kind,Some(&params))).is_ok(),
                "stargodup"|"wish"=>crate::stargod_draw::Options::parse(task,Some(&params)).is_ok(),
                "interstellar" => crate::interstellar::Options::parse(Some(&params)).is_ok(),
                "labyrinth" => crate::labyrinth::Options::parse(Some(&params)).is_ok(),
                "element" => crate::element::Options::parse(Some(&params)).is_ok(),
                "usegift" => crate::usegift::Options::parse(Some(&params)).is_ok(),
                "sweep" => crate::story_sweep::Options::parse(Some(&params)).is_ok(),
                "recruit"=>crate::recruit_domain::RecruitOptions::parse(Some(&params)).is_ok(),
                "endless2"=>crate::endless2::Options::parse(Some(&params)).is_ok(),
                "endless"=>crate::endless2::Options::parse(None).is_ok(),
                "festivalclaim"=>crate::festivalclaim::Options::parse(&params,&json!({})).is_ok(),
                "dispatch" => crate::dispatch_execute::tests::plan(params.clone()).original_row()
                    == Some(&params),
                "date" => {
                    crate::free_rewards::hotel_date::rules::Plan::parse(Some(&params)).is_ok()
                }
                _ => RewardOptions::from_saved(task, &params).is_ok(),
            };
            assert!(valid, "{task}");
        }
    }
    #[test]
    fn daily_composite_uses_explicit_switch_and_canonical_receipt_dependencies() {
        for dry in [false, true] {
            for claim in [false, true] {
                let settings = RewardOptions::from_saved(
                    "actdaily",
                    &json!({"dry_run":dry,"claim_chest":claim}),
                )
                .unwrap();
                assert_eq!(settings.dry, dry);
                assert_eq!(settings.claim_chest, claim);
                assert_eq!(
                    settings.receipt_tasks("actdaily"),
                    if claim {
                        vec!["mainquest", "actbox"]
                    } else {
                        vec!["mainquest"]
                    }
                );
            }
        }
        for bad in [
            json!({"dry_run":false}),
            json!({"dry_run":false,"claim_chest":1}),
            json!({"dry_run":false,"claim_chest":"false"}),
        ] {
            assert!(RewardOptions::from_saved("actdaily", &bad).is_err());
        }
        let settings = RewardOptions::from_saved("actchest", &json!({"dry_run":false})).unwrap();
        assert_eq!(settings.receipt_tasks("actchest"), vec!["actbox"]);
    }
    #[test]
    fn seven_goal_and_elite_options_preserve_zero_limit_and_disabled_claims() {
        for task in ["7goal", "7goallev", "eliteclaim"] {
            for maximum in [0, 1, 50] {
                for claim in [false, true] {
                    let options = RewardOptions::from_saved(
                        task,
                        &json!({"dry_run":false,"max_claim":maximum,"claim":claim}),
                    )
                    .unwrap();
                    assert_eq!(options.maximum, maximum);
                    assert_eq!(options.dry, maximum == 0 || task == "eliteclaim" && !claim);
                }
            }
            for value in [json!(true), json!(-1), json!(51), json!("5"), json!(null)] {
                assert!(RewardOptions::from_saved(
                    task,
                    &json!({
                        "dry_run":false,"max_claim":value,"claim":true
                    })
                )
                .is_err());
            }
        }
        assert!(
            RewardOptions::from_saved("eliteclaim", &json!({"dry_run":false,"max_claim":5}))
                .is_err()
        );
    }
    use crate::codec;
    use std::sync::Arc;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };

    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 1,
        }
    }
    async fn wire(stream: &mut TcpStream) -> u16 {
        let len = stream.read_u32().await.unwrap() as usize;
        let mut bytes = vec![0; len];
        stream.read_exact(&mut bytes).await.unwrap();
        u16::from_be_bytes([bytes[0], bytes[1]])
    }
    fn reply(command: u16, value: Value) -> Vec<u8> {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        codec::frame(
            command,
            &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn resource_labels_preserve_zero_without_inventing_unknown_currency_names() {
        let rows =
            resource_fields(&json!({"lev":1,"coin":0,"activity":1,"future_currency":7})).unwrap();
        assert_eq!(rows.iter().find(|row| row.key == "coin").unwrap().value, 0);
        assert!(!rows.iter().any(|row| row.key == "future_currency"));
        for invalid in [
            json!({}),
            json!({"lev":true,"coin":1,"activity":1}),
            json!({"lev":1,"coin":-1,"activity":1}),
        ] {
            assert!(resource_fields(&invalid).is_err());
        }
    }

    #[tokio::test]
    async fn resources_reads_new_values_after_a_barrier_without_gameplay_writes() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(wire(&mut stream).await, 1197);
            assert_eq!(wire(&mut stream).await, 1199);
            let mut frames = reply(10302, json!({"lev":1,"coin":111,"activity":1}));
            frames.extend(reply(
                10301,
                json!({
                    "rid":7,"srv_id":"ns_300","name":"Fixture","lev":1
                }),
            ));
            for _ in 0..140 {
                frames.extend(reply(12741, json!({})));
            }
            frames.extend(reply(10305, json!({"assets":[{"label":1,"val":222}]})));
            frames.extend(reply(1199, json!({"time":1793621877})));
            stream.write_all(&frames).await.unwrap();
            let mut closed = [0];
            assert_eq!(stream.read(&mut closed).await.unwrap(), 0);
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let result = resources(&session, role(), 9, &cancel).await.unwrap();
        assert_eq!(result.assets["coin"], 222);
        assert_eq!(result.generation, 9);
        assert_eq!(result.role.rid, 7);
        assert_eq!(result.kind, "queried");
        assert_eq!(result.source, "sessionPush");
        assert!(result.query_sequence > result.sequence);
        assert!(session
            .cached()
            .await
            .iter()
            .all(|packet| packet.command != 10302));
        assert!(!serde_json::to_string(&result)
            .unwrap()
            .contains("\"assets\""));
        session.close().await;
        server.await.unwrap();
    }

    #[tokio::test]
    async fn cancelled_resources_never_returns_the_cached_snapshot() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            let mut byte = [0];
            assert_eq!(stream.read(&mut byte).await.unwrap(), 0);
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        cancel.cancel();
        assert!(resources(&session, role(), 1, &cancel).await.is_err());
        session.close().await;
        server.await.unwrap();
    }

    #[test]
    fn bundled_daily_task_ids_are_non_empty_and_cached() {
        let first = daily_task_ids();
        assert!(!first.is_empty());
        assert_eq!(first, daily_task_ids());
    }
}

#[cfg(test)]#[test]
fn current_appended_module_order_preserves_original_sixtynine_and_exact_current_tail(){
 const TAIL:&[&str]=&["homeworld","halidom","yanfu","act_weekly","act_biweekly","act_daily","act_perm","act_other","reset_daily","reset_2day","reset_3day","reset_weekly","reset_biweekly","reset_season","recruit","endless2","sweep","festivalclaim","endless","heavenruins","actclaim","starup","chains","valentine","totem","guildrace","guildwar","actchain"];
 assert_eq!(&ENABLED[69..],TAIL);assert_eq!(crate::status().unwrap().executable_task_keys,ENABLED);
}
