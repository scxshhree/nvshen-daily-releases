#![recursion_limit = "256"]

pub mod accounts;
pub mod shop_editor;
pub(crate) mod diagnostic_redaction;
pub(crate) mod embedded_json;
pub mod diagnostics;
pub mod shop_catalog;
pub mod public_profile;
pub mod formation;
pub mod holy_refine;
pub mod migration;
pub mod activities;
pub mod assets;
pub mod batch;
pub mod scheduler;
pub mod care;
pub mod codec;
pub mod credentials;
pub mod diamond_ledger;
pub(crate) mod migration_lineage;
pub(crate) mod donation;
pub(crate) mod economic;
pub(crate) mod arena235_domain;
pub(crate) mod guildboss;
mod historical_other_terminal;
pub(crate) mod usegift;
pub(crate) mod helper;
pub(crate) mod daily_complete;
pub(crate) mod heaven;
pub(crate) mod bossrealm;
pub(crate) mod guildsecret;
pub(crate) mod endless2;
pub(crate) mod guildbox;
pub(crate) mod guildbox_statistics;
#[cfg(test)]
mod guildbox_registration_tests;
pub(crate) mod element;
#[cfg(test)]
mod element_registration_tests;
pub(crate) mod story_sweep;
pub(crate) mod pyramid;
pub(crate) mod blackshop;
#[cfg(test)]
mod blackshop_registration_tests;
pub(crate) mod festivalclaim;
#[cfg(test)]
mod festivalclaim_registration_tests;
pub(crate) mod pyramid_daily;
pub(crate) mod economic_callers;
pub(crate) mod economic_options;
pub(crate) mod economic_resources;
pub(crate) mod equipment_daily_selected;
pub(crate) mod equipment_planner;
pub mod free_rewards;
pub mod giftcode_sources;
pub mod history;
pub mod inventory;
pub mod legacy_admission;
#[cfg(windows)]
pub mod legacy_attach;
pub mod legacy_giftcode;
pub mod legacy_history;
pub mod legacy_idle;
mod legacy_tower;
pub mod literal;
pub mod login;
pub mod policy;
pub(crate) mod quickbattle;
pub mod receipts;
mod recruit_domain;
pub(crate) mod run_scope;
pub mod settings;
pub mod settings_backup;
pub(crate) mod pvp;
pub mod spending;
pub mod tasks;
mod stonedun;
mod tower;
pub mod transport;
pub mod stargod;
pub mod updater;

#[cfg(test)]
#[path = "tower_public_registration_tests.rs"]
#[rustfmt::skip]
mod tower_public_registration_tests;
#[cfg(test)]
#[path = "date_public38_registration_tests.rs"]
mod date_public38_registration_tests;
#[cfg(test)]
#[path = "equipment_public36_registration_tests.rs"]
mod equipment_public36_registration_tests;
#[cfg(test)]
#[path = "stonedun_public42_tests.rs"]
mod stonedun_public42_registration_tests;

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::OnceLock;

pub const PROTOCOL: &str = include_str!("../../../data/protos.json");
pub const CATALOG: &str = include_str!("../../../data/tasks.json");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSpec {
    pub key: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub selected_by_default: bool,
}

fn cached_catalog() -> &'static Result<Vec<TaskSpec>, String> {
    static CATALOG_CACHE: OnceLock<Result<Vec<TaskSpec>, String>> = OnceLock::new();
    CATALOG_CACHE.get_or_init(|| {
        serde_json::from_str::<Vec<TaskSpec>>(CATALOG)
            .map_err(<serde_json::Error as serde::de::Error>::custom)
            .map_err(|e| e.to_string())
    })
}

pub fn tasks() -> Result<Vec<TaskSpec>, String> {
    cached_catalog().clone()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreStatus {
    pub version: &'static str,
    pub transport: &'static str,
    pub send_protocols: usize,
    pub receive_protocols: usize,
    pub tasks: usize,
    pub executable_tasks: usize,
    pub executable_task_keys: &'static [&'static str],
    pub codec_verified: bool,
    pub manual_daily: bool,
    pub daily_plus: bool,
    pub gem_shortcut: bool,
    pub gem_auto_occupy: bool,
}

pub fn status() -> Result<CoreStatus, String> {
    let codec = codec::Codec::bundled().map_err(|e| e.to_string())?;
    let body = codec
        .encode(1199, &serde_json::json!({}))
        .map_err(|e| e.to_string())?;
    let packet = codec::frame(1199, &body).map_err(|e| e.to_string())?;
    let decoded = codec::parse_frame(&packet).map_err(|e| e.to_string())?;
    let task_count = cached_catalog().as_ref().map(|items| items.len()).map_err(|e| e.clone())?;
    Ok(CoreStatus {
        version: env!("CARGO_PKG_VERSION"),
        transport: "offline",
        send_protocols: codec.schema.send.len(),
        receive_protocols: codec.schema.recv.len(),
        tasks: task_count,
        executable_tasks: tasks::ENABLED.len(),
        executable_task_keys: tasks::ENABLED,
        codec_verified: decoded.0 == 1199 && decoded.1 == body,
        manual_daily: true,
        daily_plus: tasks::ENABLED.contains(&"reset_2day"),
        gem_shortcut: tasks::ENABLED.contains(&"gemrealm"),
        gem_auto_occupy: tasks::ENABLED.contains(&"gemrealm"),
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub selected: usize,
    pub runnable: bool,
    pub reason: &'static str,
}

pub fn plan(keys: &[String]) -> Result<Plan, String> {
    let keys = crate::cycle_groups::canonical_keys(keys.to_vec());
    checked_plan(&keys, false)
}

pub fn ordered_preset_plan(keys: &[String]) -> Result<Plan, String> {
    if keys.len() > 1000 || keys.iter().any(|key| key == "guildrace") {
        return Err("预设清单包含无效或仅限手动执行的任务".into());
    }
    checked_plan(keys, true)
}

fn checked_plan(keys: &[String], ordered_preset: bool) -> Result<Plan, String> {
    let catalog = cached_catalog().as_ref().map_err(Clone::clone)?;
    let known: HashSet<_> = catalog.iter().map(|t| t.key.as_str()).collect();
    let unique: HashSet<_> = keys.iter().map(String::as_str).collect();
    if (!ordered_preset && unique.len() != keys.len()) || keys.iter().any(|k| !known.contains(k.as_str())) {
        return Err("任务选择无效，请刷新任务目录".into());
    }
    Ok(Plan {
        selected: keys.len(),
        runnable: !keys.is_empty()
            && keys
                .iter()
                .all(|key| tasks::ENABLED.contains(&key.as_str())),
        reason: if keys.is_empty() {
            "没有选择任务"
        } else if keys
            .iter()
            .all(|key| tasks::ENABLED.contains(&key.as_str()))
        {
            "当前所选均已迁移，执行时仍需核验当前连接"
        } else if unique.contains("guildrace") {
            "旧公会副本入口已停用，普通挑战和扫荡请使用公会 Boss"
        } else {
            "所选包含尚未迁移的任务，整批未执行"
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_matches_unique_real_tasks() {
        let list = tasks().unwrap();
        assert!(!list.is_empty());
        assert_eq!(
            list.len(),
            list.iter().map(|t| &t.key).collect::<HashSet<_>>().len()
        );
        assert!(list.iter().any(|t| t.key == "interstellar"));
    }

    #[test]
    fn public_plans_follow_the_complete_catalog_and_reject_invalid_keys() {
        assert!(plan(&["recruit".into()]).unwrap().runnable);
        assert!(plan(&["mail".into()]).unwrap().runnable);
        assert!(plan(&["sign".into()]).unwrap().runnable);
        assert!(plan(&["resources".into()]).unwrap().runnable);
        assert!(
            plan(&["resources".into(), "recruit".into()])
                .unwrap()
                .runnable
        );
        assert!(!plan(&[]).unwrap().runnable);
        assert!(plan(&["unknown".into()]).is_err());
        let key = tasks().unwrap()[0].key.clone();
        assert!(plan(&[key.clone(), key]).is_err());
        assert!(plan(&["pvp".into()]).unwrap().runnable);
        assert!(plan(&["donate".into()]).unwrap().runnable);
        assert!(
            plan(&["resources".into(), "donate".into()])
                .unwrap()
                .runnable
        );
        assert!(plan(&["donate".into(), "recruit".into()]).unwrap().runnable);
        assert!(
            plan(&["donate".into(), "equipmake".into()])
                .unwrap()
                .runnable
        );
        for alias in ["fx_guilddonate", "fx_equip"] {
            assert!(plan(&["donate".into(), alias.into()]).map_or(true, |plan| !plan.runnable));
        }
        assert!(
            !tasks()
                .unwrap()
                .iter()
                .find(|row| row.key == "donate")
                .unwrap()
                .selected_by_default
        );
        for task in ["festival", "orderact", "giftcode"] {
            assert!(plan(&[task.into()]).unwrap().runnable);
        }
        let original_prefix = [
            "resources","sign","mail","dailygift","online","goldtouch","mainquest",
            "feat","7day","yueka","actbox","fund","vipgift","gapscan",
            "bag","friendenergy","dramabox","hallows","shops","hangji","lucky",
            "eliteclaim","actdaily","actchest","7goal","7goallev","vediolike","pvp",
            "homepet","ts","festival","orderact","giftcode","donate","tower",
            "equipmake","dailytask","date","fastcombat","battlepass","dispatch","stonedun",
            "arena","usegift","guildboss","guildbox","crossarena","interstellar","labyrinth",
            "crossladder",
        ];
        let migrated_tail = [
            "stargodup","wish","trial","training","exchange","mallbuy","mallbuy_daily",
            "arenateam","arenamany","practise","primus","heaven","element","bossrealm",
            "helper","blackshop","guildsecret","gemrealm","elitematch","homeworld","halidom",
            "yanfu","act_weekly","act_biweekly","act_daily","act_perm","act_other","reset_daily",
            "reset_2day","reset_3day","reset_weekly","reset_biweekly","reset_season","recruit","endless2",
            "sweep","festivalclaim","endless","heavenruins","actclaim","starup","chains",
            "valentine","totem","guildrace","guildwar","actchain",
        ];
        let catalog = tasks().unwrap();
        let state = status().unwrap();
        let enabled: HashSet<_> = state.executable_task_keys.iter().copied().collect();
        assert_eq!(enabled.len(), state.executable_task_keys.len());
        assert_eq!(state.executable_tasks, original_prefix.len() + migrated_tail.len());
        assert_eq!(state.executable_tasks, catalog.len());
        assert!(state.executable_task_keys.starts_with(&original_prefix));
        assert_eq!(&state.executable_task_keys[original_prefix.len()..], migrated_tail.as_slice());
        assert!(catalog.iter().all(|task| enabled.contains(task.key.as_str())));
        assert!(plan(&catalog.into_iter().map(|task| task.key).collect::<Vec<_>>()).unwrap().runnable);
    }
}

#[cfg(test)]
mod equipment;

#[cfg(test)]
#[rustfmt::skip]
pub(crate) mod equipment_native;

pub(crate) mod dispatch_plan;
pub use dispatch_plan::catalog as dispatch_catalog;

pub(crate) mod dispatch_execute;

#[cfg(test)]
mod quickbattle_public39_registration_tests;
#[cfg(all(test,windows))]
mod usegift_public_registration_tests;
#[cfg(all(test,windows))]
mod story_sweep_entry_tests;
#[cfg(all(test,windows))]
mod guildboss_public_registration_tests;

pub(crate) mod battlepass;

pub(crate) mod pass_receipt_model;

#[cfg(test)]
mod battlepass_public40_registration_tests;

#[cfg(test)]
#[path="heaven_registration_tests.rs"]
mod heaven_registration_tests;

#[cfg(test)]
#[path="endless2_registration_tests.rs"]
mod endless2_registration_tests;

#[cfg(all(test,windows))]
#[path="helper_registration_tests.rs"]
mod helper_registration_tests;

#[cfg(test)]
#[path="interstellar_activation_tests.rs"]
mod interstellar_activation_tests;

pub(crate) mod interstellar;
#[cfg(test)]
mod interstellar_registration_tests;

#[path="crossarena.rs"]pub(crate) mod crossarena;

pub(crate) mod labyrinth;
#[cfg(test)]
mod labyrinth_registration_tests;
#[path="crossladder.rs"]pub(crate) mod crossladder;

#[path="trial_training.rs"]pub(crate) mod trial_training;

#[path="stargod_draw.rs"]pub(crate) mod stargod_draw;
#[path="shop_purchase.rs"]pub(crate) mod shop_purchase;

#[path="arena_team.rs"]pub(crate) mod arena_team;
#[path="practise_primus.rs"]pub(crate) mod practise_primus;

#[path="gemrealm.rs"]pub(crate) mod gemrealm;
pub use gemrealm::AutoGemOccupation;
#[path="elitematch.rs"]pub(crate) mod elitematch;

#[path="home_progression.rs"]pub(crate) mod home_progression;
#[path="cycle_groups.rs"]pub(crate) mod cycle_groups;
#[path="activity_entries.rs"]pub(crate) mod activity_entries;
#[path="additional_play.rs"]pub(crate) mod additional_play;

#[path="guild_modes.rs"]pub(crate) mod guild_modes;
#[path="actchain.rs"]pub(crate) mod actchain;
#[path="daily_four.rs"]pub(crate) mod daily_four;
