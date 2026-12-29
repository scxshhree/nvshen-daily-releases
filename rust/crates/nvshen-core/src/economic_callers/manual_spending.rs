use super::ExecutionAdmission;
use crate::{helper, recruit_domain::RecruitOptions};
use serde::Serialize;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualSpendItem {
    pub key: String,
    pub estimated_diamonds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_vitality: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_boss_id: Option<u32>,
}

fn recruit_item(options: &RecruitOptions) -> Result<Option<ManualSpendItem>, String> {
    let estimate = options
        .manual_diamond_upper_bound()
        .map_err(|error| error.to_string())?;
    Ok(estimate
        .filter(|cost| *cost > 0)
        .map(|cost| ManualSpendItem {
            key: "recruit".into(),
            estimated_diamonds: Some(cost),
            guild_vitality: None,
            guild_boss_id: None,
        }))
}

fn helper_item(options: &helper::Options) -> Option<ManualSpendItem> {
    let paid_sweep = [
        "tower_sweep", "guild_dun_sweep", "dungeon_sweep_1", "dungeon_sweep_2",
        "dungeon_sweep_3", "dungeon_sweep_4", "dungeon_sweep_5",
    ].iter().any(|key| options.value(key).unwrap_or(0) > 0);
    (!options.dry_run() && (paid_sweep || !options.selected_paid_point_tiers().is_empty())).then(|| {
        ManualSpendItem {
            key: "helper".into(),
            // Remaining free attempts, paid limits and prices depend on the current role.
            estimated_diamonds: None,
            guild_vitality: None,
            guild_boss_id: None,
        }
    })
}

impl ExecutionAdmission {
    pub fn manual_foreground_spending(&self, keys:&[String], dungeon_lobby:bool)->Result<Vec<ManualSpendItem>,String> {
        if self.full_approval {
            return Ok(Vec::new());
        }
        let mut items=self.manual_spending(keys)?;
        if !dungeon_lobby && keys==["guildsecret"] {
            if let Some((boss,vitality))=self.guildsecret_foreground_quote()? {
                items.push(ManualSpendItem {
                    key:"guildsecret".into(), estimated_diamonds:None,
                    guild_boss_id:Some(boss), guild_vitality:Some(vitality),
                });
            }
        }
        Ok(items)
    }

    /// List the saved paid actions that require separate manual confirmation.
    /// This reads only settings and does not grant permission to reserve or spend.
    pub fn manual_spending(&self, keys: &[String]) -> Result<Vec<ManualSpendItem>, String> {
        if self.full_approval {
            return Ok(Vec::new());
        }
        let mut items = Vec::new();
        for key in keys {
            let item = match key.as_str() {
                "recruit" => recruit_item(&self.recruit_options()?)?,
                "helper" => {
                    let original = self.helper_original()?;
                    original.current()?;
                    helper_item(&helper::Options::from_saved(Some(original.options()))?)
                }
                _ => None,
            };
            items.extend(item);
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn manual_spending_recruit_uses_saved_high_draws_and_bundled_price() {
        for (saved, estimate) in [
            (json!({}), None),
            (json!({"allow_gold":true}), Some(220)),
            (
                json!({"allow_gold":true,"high_times":2,"normal_times":10}),
                Some(440),
            ),
            (
                json!({"allow_gold":true,"high_times":0,"normal_times":10,"friend_times":10}),
                None,
            ),
            (
                json!({"allow_gold":true,"high_times":2,"dry_run":true}),
                None,
            ),
            (json!({"free_only":false}), None),
        ] {
            let options = RecruitOptions::parse(Some(&saved)).unwrap();
            assert_eq!(
                recruit_item(&options)
                    .unwrap()
                    .map(|row| row.estimated_diamonds.unwrap()),
                estimate
            );
        }
        assert!(RecruitOptions::parse(Some(&json!({"allow_gold":"true"}))).is_err());
    }

    #[test]
    fn manual_spending_helper_respects_legacy_integer_switches_and_preview() {
        for (saved, paid) in [
            (json!({}), true),
            (json!({"dj_1":true}), false),
            (json!({"dj_2":0,"dj_3":false}), false),
            (json!({"dj_2":1}), true),
            (json!({"dj_3":true}), true),
            (json!({"tower_sweep":1}), true),
            (json!({"guild_dun_sweep":1}), true),
            (json!({"dungeon_sweep_5":1}), true),
            (json!({"fp_switch":true,"guild_donate":true,"egg_switch":true}), false),
            (json!({"dj_2":1,"dj_3":true,"tower_sweep":1,"dry_run":true}), false),
        ] {
            let options = helper::Options::from_saved(Some(&saved)).unwrap();
            let item = helper_item(&options);
            assert_eq!(item.is_some(), paid);
            if let Some(item) = item {
                assert_eq!(
                    serde_json::to_value(item).unwrap(),
                    json!({"key":"helper","estimatedDiamonds":null})
                );
            }
        }
        assert!(helper::Options::from_saved(Some(&json!({"dj_2":2}))).is_err());
    }

    #[test]
    fn guildsecret_manual_spending_is_scoped_to_one_local_foreground_task() {
        let root=tempfile::tempdir().unwrap();
        let store=crate::settings::Store::new(root.path().join("settings-v1.protected"));
        let saved=store.create_local_workspace(None).unwrap();
        let saved=store.save_task(saved.revision.as_deref(),"guildsecret",
            json!({"start":true,"boss_id":91001,"allow_guild_spend":true})).unwrap();
        let path=root.path().join("free-rewards-v1.sqlite3");
        let admission=ExecutionAdmission::load(&store,saved.revision.as_deref(),&path).unwrap();
        let keys=vec!["guildsecret".into()];
        assert!(admission.manual_spending(&keys).unwrap().is_empty());
        assert!(admission.manual_foreground_spending(&keys,true).unwrap().is_empty());
        assert!(admission.manual_foreground_spending(&["guildsecret".into(),"resources".into()],false).unwrap().is_empty());
        assert_eq!(serde_json::to_value(admission.manual_foreground_spending(&keys,false).unwrap()).unwrap(),
            json!([{"key":"guildsecret","estimatedDiamonds":null,"guildVitality":1500,"guildBossId":91001}]));
        assert!(admission.clone().for_confirmed_guildsecret_open(92001,1500).is_err());
        assert!(admission.clone().for_confirmed_guildsecret_open(91001,1).is_err());
        assert!(admission.clone().for_daily_dungeon_lobby().for_confirmed_guildsecret_open(91001,1500).is_err());
        assert!(!admission.guildsecret_options().unwrap().start);
        assert!(admission.clone().for_confirmed_guildsecret_open(91001,1500).unwrap().guildsecret_options().unwrap().start);
        let saved=store.save_task(saved.revision.as_deref(),"guildsecret",
            json!({"start":true,"boss_id":91001,"allow_guild_spend":false})).unwrap();
        assert!(admission.for_confirmed_guildsecret_open(91001,1500).is_err());
        let refused=ExecutionAdmission::load(&store,saved.revision.as_deref(),&path).unwrap();
        assert!(refused.manual_foreground_spending(&keys,false).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn guildsecret_imported_open_preference_is_not_applied_in_a_lobby_batch() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("task_params.json"), serde_json::to_vec(&json!({
            "guildsecret":{"start":true,"boss_id":91001,"allow_guild_spend":true,"claim":true}
        })).unwrap()).unwrap();
        let store = crate::settings::Store::new(root.path().join("settings-v1.protected"));
        let saved = store.import_folder(None, &source).unwrap();
        let admission = ExecutionAdmission::load(
            &store, saved.revision.as_deref(), &root.path().join("free-rewards-v1.sqlite3"),
        ).unwrap();
        assert!(admission.guildsecret_options().unwrap().start);
        let lobby = admission.for_daily_dungeon_lobby();
        let options = lobby.guildsecret_options().unwrap();
        assert!(!options.start);
        assert!(options.claim);
        assert_eq!(store.snapshot().unwrap().params["guildsecret"]["start"], json!(true));
    }
}
